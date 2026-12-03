//! Supplied key-document opening preparation; no authority verdict is made here.

use pn_act_authentication::key_document::{WitnessKeyBindingError, bind_witness_key};
use pn_document::InstanceLimits;
use pn_domain_types::{DeclaredReadError, KeyDoc, KeyDocumentName, WitnessedAct};

/// One advertised name and its supplied complete document bytes.
#[derive(Clone, Copy, Debug)]
pub struct NamedKeyOpening<'a> {
    pub advertised: KeyDocumentName,
    pub bytes: &'a [u8],
}

/// The caller's acquisition result; an empty complete set is still missing evidence.
#[derive(Clone, Copy, Debug)]
pub enum KeyOpeningSupply<'a> {
    Complete(&'a [NamedKeyOpening<'a>]),
    Unavailable,
}

/// Caller-owned allowances for one preparation.
#[derive(Clone, Copy, Debug)]
pub struct KeyPreparationLimits {
    pub document: InstanceLimits,
    pub candidates: usize,
    pub total_bytes: usize,
}

/// A checked singleton operand and its retained comparison evidence.
#[derive(Debug)]
pub struct PreparedKeyAuthority {
    act: [u8; 32],
    author: [u8; 32],
    names: [[u8; 32]; 1],
    opening: KeyDoc,
}

impl PreparedKeyAuthority {
    #[must_use]
    pub fn act_identity(&self) -> &[u8; 32] {
        &self.act
    }
    #[must_use]
    pub fn author(&self) -> &[u8; 32] {
        &self.author
    }
    #[must_use]
    pub fn key_names(&self) -> &[[u8; 32]; 1] {
        &self.names
    }
    #[must_use]
    pub fn opening(&self) -> &KeyDoc {
        &self.opening
    }
}

/// Closed refusal of one supplied batch, with index where a candidate caused it.
#[derive(Debug)]
pub enum KeyPreparationError {
    Missing,
    CandidateLimit,
    ByteLimit,
    Document { index: usize, cause: DeclaredReadError },
    AdvertisedName { index: usize },
    Binding { index: usize, cause: WitnessKeyBindingError },
    NameConflict { index: usize },
    OpeningConflict { index: usize },
}

fn compare_openings(
    first_name: &[u8; 32],
    first_bytes: &[u8],
    name: &[u8; 32],
    bytes: &[u8],
    index: usize,
) -> Result<(), KeyPreparationError> {
    if first_name == name {
        if first_bytes != bytes {
            return Err(KeyPreparationError::NameConflict { index });
        }
    } else {
        return Err(KeyPreparationError::OpeningConflict { index });
    }
    Ok(())
}

fn aggregate_bytes(lengths: impl IntoIterator<Item = usize>) -> Result<usize, KeyPreparationError> {
    lengths.into_iter().try_fold(0usize, |total, length| {
        total.checked_add(length).ok_or(KeyPreparationError::ByteLimit)
    })
}

/// Read, name and bind every supplied candidate before emitting one authority operand.
/// # Errors
/// Refuses absence, allowances, invalid candidates, mismatched names or keys, and ambiguous openings.
#[tracing::instrument(
    name = "rule:identity:witness-key-binding",
    fields(
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:identity:witness-key-binding",
        operation = "prepare-key-authority",
        source_item = "key_authority::prepare_key_authority"
    ),
    ret
)]
pub fn prepare_key_authority(
    witness: &WitnessedAct<'_, '_>,
    supply: KeyOpeningSupply<'_>,
    limits: KeyPreparationLimits,
) -> Result<PreparedKeyAuthority, KeyPreparationError> {
    let rows = match supply {
        KeyOpeningSupply::Unavailable | KeyOpeningSupply::Complete([]) => return Err(KeyPreparationError::Missing),
        KeyOpeningSupply::Complete(rows) => rows,
    };
    if rows.len() > limits.candidates {
        return Err(KeyPreparationError::CandidateLimit);
    }
    let total = aggregate_bytes(rows.iter().map(|row| row.bytes.len()))?;
    if total > limits.total_bytes {
        return Err(KeyPreparationError::ByteLimit);
    }
    let mut first: Option<KeyDoc> = None;
    for (index, row) in rows.iter().enumerate() {
        let doc = KeyDoc::read(row.bytes, limits.document).map_err(|cause| KeyPreparationError::Document { index, cause })?;
        if doc.name() != &row.advertised {
            return Err(KeyPreparationError::AdvertisedName { index });
        }
        bind_witness_key(&doc, witness).map_err(|cause| KeyPreparationError::Binding { index, cause })?;
        if let Some(known) = &first {
            compare_openings(
                known.name().as_bytes(),
                known.bytes().as_ref(),
                doc.name().as_bytes(),
                doc.bytes().as_ref(),
                index,
            )?;
        } else {
            first = Some(doc);
        }
    }
    let opening = first.ok_or(KeyPreparationError::Missing)?;
    Ok(PreparedKeyAuthority {
        act: *witness.act().name().as_bytes(),
        author: *witness.act().author(),
        names: [*opening.name().as_bytes()],
        opening,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pn_document::__private::pn_cbor_serde::Limits as CodecLimits;
    use pn_domain_types::{ActDoc, WitnessedActDoc};

    fn limits() -> KeyPreparationLimits {
        KeyPreparationLimits {
            document: InstanceLimits::new(
                4096,
                8_388_608,
                8_388_608,
                4096,
                8_388_608,
                1_048_576,
                32,
                CodecLimits {
                    bytes: 4096,
                    items: 128,
                    depth: 32,
                    scratch: 128,
                    work: 1_048_576,
                },
            ),
            candidates: 2,
            total_bytes: 208,
        }
    }

    fn decode(text: &str) -> Vec<u8> {
        text.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }
    fn word(text: &str) -> [u8; 32] {
        decode(text).try_into().unwrap()
    }

    fn act() -> ActDoc {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../domain-types/tests/common-documents.json")).unwrap();
        let row = fixture["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["label"] == "act-a")
            .unwrap();
        let words: Vec<_> = row["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| word(value.as_str().unwrap()))
            .collect();
        ActDoc::try_new(
            words[0],
            words[1],
            words[2],
            words[3],
            words[4],
            words[5],
            words[6],
            limits().document,
        )
        .unwrap()
    }

    fn opening() -> (Vec<u8>, KeyDocumentName) {
        let row: serde_json::Value = serde_json::from_str(include_str!("../../domain-types/tests/key-documents.json")).unwrap();
        (
            decode(row["canonical"].as_str().unwrap()),
            KeyDocumentName::from_bytes(word(row["name"].as_str().unwrap())),
        )
    }

    fn opening_b() -> (Vec<u8>, KeyDocumentName) {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../act-authentication/tests/key-tweak-vectors.json")).unwrap();
        let row = &fixture["cases"][1];
        assert_eq!(row["case"], "B");
        (
            decode(row["document"].as_str().unwrap()),
            KeyDocumentName::from_bytes(word(row["name"].as_str().unwrap())),
        )
    }

    fn witness(act: &ActDoc) -> WitnessedActDoc {
        WitnessedActDoc::try_new(
            *act.name(),
            word("bc8da0198ba22317e5ab779d27d501f4819a071bd6f233134a23973a5161925b"),
            [0; 32],
            [0; 32],
            limits().document,
        )
        .unwrap()
    }

    /// Strict supplied order yields one operand or its first indexed refusal.
    /// ´claim:host:key-authority-preparation´
    /// ´test:unit:preparation´
    #[test]
    fn preparation() {
        let act = act();
        let witness_doc = witness(&act);
        let witness = witness_doc.open(&act).unwrap();
        let (bytes, name) = opening();
        let row = NamedKeyOpening {
            advertised: name,
            bytes: &bytes,
        };
        let result = prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[row]), limits()).unwrap();
        assert_eq!(result.act_identity(), act.name().as_bytes());
        assert_eq!(result.author(), act.author());
        assert_eq!(result.key_names(), &[*name.as_bytes()]);
        assert_eq!(result.opening().bytes().as_ref(), bytes);
        assert!(matches!(
            prepare_key_authority(&witness, KeyOpeningSupply::Unavailable, limits()),
            Err(KeyPreparationError::Missing)
        ));
        assert!(matches!(
            prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[]), limits()),
            Err(KeyPreparationError::Missing)
        ));
        let wrong_name = NamedKeyOpening {
            advertised: KeyDocumentName::from_bytes([0; 32]),
            bytes: &bytes,
        };
        assert!(matches!(
            prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[wrong_name]), limits()),
            Err(KeyPreparationError::AdvertisedName { index: 0 })
        ));
        let invalid = NamedKeyOpening {
            advertised: name,
            bytes: &[0],
        };
        assert!(matches!(
            prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[row, invalid]), limits()),
            Err(KeyPreparationError::Document { index: 1, .. })
        ));
        let (other_bytes, other_name) = opening_b();
        let other = NamedKeyOpening {
            advertised: other_name,
            bytes: &other_bytes,
        };
        assert!(matches!(
            prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[other]), limits()),
            Err(KeyPreparationError::Binding {
                index: 0,
                cause: WitnessKeyBindingError::WitnessKeyMismatch
            })
        ));
        assert!(matches!(
            prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[row, other]), limits()),
            Err(KeyPreparationError::Binding {
                index: 1,
                cause: WitnessKeyBindingError::WitnessKeyMismatch
            })
        ));
        assert!(prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[row, row]), limits()).is_ok());
        assert!(matches!(
            compare_openings(&[1; 32], &[1], &[1; 32], &[2], 1),
            Err(KeyPreparationError::NameConflict { index: 1 })
        ));
        assert!(matches!(
            compare_openings(&[1; 32], &[1], &[2; 32], &[2], 1),
            Err(KeyPreparationError::OpeningConflict { index: 1 })
        ));
    }

    /// All allowances are admitted before any candidate is materialized.
    /// ´claim:host:key-authority-limits´
    /// ´test:unit:preparation-limits´
    #[test]
    fn preparation_limits() {
        let act = act();
        let witness_doc = witness(&act);
        let witness = witness_doc.open(&act).unwrap();
        let invalid = NamedKeyOpening {
            advertised: KeyDocumentName::from_bytes([0; 32]),
            bytes: &[0],
        };
        let mut bound = limits();
        bound.candidates = 0;
        assert!(matches!(
            prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[invalid]), bound),
            Err(KeyPreparationError::CandidateLimit)
        ));
        bound = limits();
        bound.total_bytes = 0;
        assert!(matches!(
            prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[invalid]), bound),
            Err(KeyPreparationError::ByteLimit)
        ));
        assert!(matches!(
            aggregate_bytes([usize::MAX, 1]),
            Err(KeyPreparationError::ByteLimit)
        ));
    }
}
