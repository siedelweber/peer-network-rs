//! Pure act-profile projections and comparison with supplied recorded anchors.
//! No matching result authenticates its anchor or generates entropy.
//! (´def:profile:scope´)

mod projection;
pub mod v3;

use pn_hash::{DefaultHasher, Hasher};
use pn_interchange::{Array, Bytes, EncodingUsage, Negative, Text, Value};
use pn_records::{ActId, CandidateLeg, Layout, PublicReference, Role};

/// Ordinary dependency material for commitment computation.
/// Its list is opened publicly only after a successful explicit opening check.
/// (´def:profile:private-inputs´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyIds(pub Vec<ActId>);

/// Content-free representation or binding refusal.
/// (´def:profile:scope´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    #[error("unsupported act-profile representation")]
    Representation,
    #[error("act-profile bound exceeded")]
    Bound,
    #[error("unsupported commitment recipe")]
    Recipe,
    #[error("supplied opening differs from supplied recorded commitment")]
    Mismatch,
}

fn text(s: &str) -> Value {
    Value::Text(Text::from(s.to_owned()))
}
fn array(v: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(Array::new(v))
}
fn identifier(id: &ActId) -> Value {
    array([text("act"), text(&id.author), Value::Unsigned(id.sequence), text(&id.family)])
}
fn bytes(v: impl Into<Vec<u8>>) -> Value {
    Value::Bytes(Bytes::from(v.into()))
}
fn address(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("pn-devnet-v1/") else {
        return false;
    };
    let Some((run, target)) = rest.split_once('/') else {
        return false;
    };
    [run, target]
        .iter()
        .all(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}
fn valid_id(id: &ActId) -> bool {
    address(&id.author) && schema(&id.family).is_some()
}
fn schema(family: &str) -> Option<(Layout, &'static [(&'static str, bool)])> {
    use Layout::{Binary as B, Paired as P};
    Some(match family {
        "Registration" | "Withdraw" | "Rescind" | "Leave" => (B, &[]),
        "Publish" | "Owner" => (B, &[("attachment", false)]),
        "Opinion" => (B, &[("polarity", false), ("reaction", false)]),
        "Affinity" => (B, &[("association", false), ("attraction", false)]),
        "Join Request" => (B, &[("formality", false), ("urgency", false)]),
        "Accept" | "Ratify" => (B, &[("comfort", false), ("equity", false)]),
        "Participant" => (
            P,
            &[("continuity", true), ("interactivity", false), ("responsibility", false)],
        ),
        "Invitation" => (P, &[("formality", false), ("relevance", true), ("urgency", false)]),
        "De-invite" => (P, &[]),
        "Tag" => (P, &[("confidence", true), ("relevance", false)]),
        "Review" | "Reference" => (P, &[("effort", false), ("enthusiasm", false)]),
        "Bid" => (P, &[("generosity", false), ("urgency", true)]),
        "Send" => (P, &[("importance", false)]),
        _ => return None,
    })
}
fn reference(r: &PublicReference) -> Result<Value, ProfileError> {
    Ok(match r {
        PublicReference::Act(id) if valid_id(id) => identifier(id),
        PublicReference::Edge(edge) if valid_id(&edge.act) => {
            array([text("record"), identifier(&edge.act), text(role(edge.role))])
        }
        PublicReference::Minted(id) if valid_id(id) => array([text("mint"), identifier(id)]),
        PublicReference::Named { namespace, name }
            if ((namespace == "addr" || namespace == "prof") && address(name))
                || (namespace == "name" && !name.is_empty() && name.len() <= 1024) =>
        {
            array([text("named"), text(namespace), text(name)])
        }
        _ => return Err(ProfileError::Representation),
    })
}
fn role(role: Role) -> &'static str {
    match role {
        Role::Binary => "binary",
        Role::A => "A",
        Role::T => "T",
    }
}

fn hash_with_limits(
    recipe: &str,
    tag: &str,
    fields: Vec<Value>,
    encoded_value_limit: usize,
    allocation_limit: usize,
) -> Result<Vec<u8>, ProfileError> {
    let value = array([text(tag), array(fields)]);
    let mut usage = EncodingUsage::default();
    let bytes = value
        .to_canonical_bytes_budgeted(allocation_limit, &mut usage, |_| Ok(()))
        .map_err(|_| ProfileError::Bound)?;
    if bytes.len() > encoded_value_limit {
        return Err(ProfileError::Bound);
    }
    let mut h = DefaultHasher::new();
    h.write(recipe.as_bytes());
    h.write(&[0]);
    h.write(&bytes);
    Ok(h.finish().to_vec())
}

fn author_blinding_value_format(id: &ActId, author_blinding_value: &[u8]) -> Result<(), ProfileError> {
    let bytes = author_blinding_value;
    if bytes.len() != 40 || bytes[..8] != id.sequence.to_be_bytes() {
        return Err(ProfileError::Representation);
    }
    Ok(())
}
fn host_blinding_value_format(host_blinding_value: &[u8]) -> Result<(), ProfileError> {
    if host_blinding_value.len() != 48 {
        return Err(ProfileError::Representation);
    }
    Ok(())
}
fn payload_length(payload: &[u8]) -> Result<usize, ProfileError> {
    let len = payload.len();
    if len > 65_536 {
        return Err(ProfileError::Bound);
    }
    Ok(len)
}

fn dependencies(list: &DependencyIds, forbidden: Option<&ActId>) -> Result<(Value, usize), ProfileError> {
    let ids = &list.0;
    if ids.len() > 1024 {
        return Err(ProfileError::Bound);
    }
    if ids.iter().any(|id| !valid_id(id) || forbidden == Some(id)) || ids.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(ProfileError::Representation);
    }
    let values: Vec<_> = ids.iter().map(identifier).collect();
    let value = array(values);
    // Fixed-length authors and the closed family vocabulary imply fewer than
    // 262144 canonical bytes at the independent 1024-identifier count bound.
    Ok((value, ids.len()))
}

fn publish(digest: &[u8]) -> Result<[u8; 32], ProfileError> {
    digest.try_into().map_err(|_| ProfileError::Representation)
}

// Every i64 is a CBOR integer: the negative argument is -1 minus the value.
fn signed_i64(value: i64) -> Value {
    if value >= 0 {
        Value::Unsigned(value.cast_unsigned())
    } else {
        Value::Negative(Negative::from_argument((-1 - value).cast_unsigned()))
    }
}

fn quantities_projection(
    quantities: &[(String, pn_records::Quantity)],
    coordinates: &[(&str, bool)],
) -> Result<Value, ProfileError> {
    let mut expected = Vec::new();
    for &(name, nonnegative) in coordinates {
        let denominator = format!("{name}.denominator");
        let numerator = format!("{name}.numerator");
        let d = quantities
            .iter()
            .find(|(key, _)| key == &denominator)
            .ok_or(ProfileError::Representation)?
            .1
            .value;
        let n = quantities
            .iter()
            .find(|(key, _)| key == &numerator)
            .ok_or(ProfileError::Representation)?
            .1
            .value;
        if d <= 0 || i128::from(n).abs() > i128::from(d) || (nonnegative && n < 0) {
            return Err(ProfileError::Representation);
        }
        expected.extend([denominator, numerator]);
    }
    expected.sort();
    if quantities.len() != expected.len()
        || quantities
            .iter()
            .zip(&expected)
            .any(|((key, q), want)| key != want || q.unit != "one" || q.vintage != 0)
    {
        return Err(ProfileError::Representation);
    }
    let values = quantities
        .iter()
        .map(|(name, q)| array([text(name), signed_i64(q.value), text(&q.unit), Value::Unsigned(q.vintage)]));
    Ok(array(values))
}

fn license_projection(
    id: &ActId,
    legs: &[CandidateLeg],
    license: Option<&pn_records::LicenseQualifiers>,
) -> Result<Value, ProfileError> {
    let own_mint = legs.iter().any(|leg| leg.target == PublicReference::Minted(id.clone()));
    if license.is_some() != (id.family == "Publish" && own_mint) {
        return Err(ProfileError::Representation);
    }
    let license = match license {
        None => Value::Null,
        Some(license) => {
            let mut degrees = Vec::new();
            for d in [license.attribution, license.provenance] {
                if d.denominator <= 0 || d.numerator < 0 || d.numerator > d.denominator {
                    return Err(ProfileError::Representation);
                }
                degrees.push(array([
                    Value::Unsigned(d.numerator.unsigned_abs()),
                    Value::Unsigned(d.denominator.unsigned_abs()),
                ]));
            }
            array(degrees)
        }
    };
    Ok(license)
}

/// Supplied material for one complete dependency opening.
/// Opening publication is explicit and does not restore retained carriage.
/// (´def:profile:matching´)
#[derive(Debug)]
pub struct DependencyOpening {
    pub act: ActId,
    pub host_dependency_blinding_value: Vec<u8>,
    pub dependencies: DependencyIds,
}

/// A pure checker for externally supplied tombstone openings.
/// It reads anchors from the exact retained act passed by records.
/// (´def:profile:matching´)
#[derive(Debug)]
pub struct DependencyOpenings(pub Vec<DependencyOpening>);

impl pn_records::commitments::DependencyOpener for DependencyOpenings {
    /// Justified: This target roster is public opening metadata and inherits the enclosing replay operation.
    fn targets(&self) -> Vec<ActId> {
        self.0.iter().map(|opening| opening.act.clone()).collect()
    }

    #[tracing::instrument(
        name = "amend:decomposition:act-profile",
        fields(
            execution_owner = "ACTPROFILE",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:decomposition:act-profile",
            source_item = "<DependencyOpenings as pn_records :: commitments :: DependencyOpener>::open"
        ),
        ret
    )]
    fn open(&self, act: &pn_records::ValidatedAct) -> Result<Vec<ActId>, pn_records::commitments::OpeningError> {
        use pn_records::commitments::OpeningError as E;
        let anchor = act.commitments().ok_or(E::Anchor)?;
        let supplied = self.0.iter().find(|opening| &opening.act == act.id()).ok_or(E::Target)?;
        let comparison = v3::dependencies_match_supplied_commitment(&anchor.proposal, &anchor.dependency, Some(supplied))
            .map_err(|e| match e {
                v3::ProfileError::Dependency => E::Mismatch,
                v3::ProfileError::Recipe => E::Anchor,
                _ => E::Representation,
            })?;
        if comparison == v3::OpeningComparison::Unavailable {
            return Err(E::Representation);
        }
        Ok(publish_opened_dependencies(&supplied.dependencies))
    }
}

fn publish_opened_dependencies(ids: &DependencyIds) -> Vec<ActId> {
    ids.0.clone()
}

/// Render one aggregate payload through the ordinary canonical Value encoder.
/// Empty paired legs use the single distinguished zero-length aggregate.
/// The recipe itself treats the resulting bytes opaquely.
/// (´def:profile:payload´)
/// # Errors
/// Refuses a mismatched family/layout or payload bounds, including framing bytes.
#[tracing::instrument(
    name = "amend:decomposition:act-profile",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "PEERNETWORK",
        claim_label = "amend:decomposition:act-profile",
        source_item = "render_payload"
    ),
    ret
)]
pub fn render_payload(family: &str, a: &[u8], t: Option<&[u8]>) -> Result<Vec<u8>, ProfileError> {
    let (layout, _) = schema(family).ok_or(ProfileError::Representation)?;
    let alen = payload_length(a)?;
    match (layout, t) {
        (Layout::Binary, None) => Ok(a.to_vec()),
        (Layout::Paired, Some(t)) => {
            let tlen = payload_length(t)?;
            if matches!(family, "Invitation" | "De-invite" | "Tag" | "Reference") && tlen != 0 {
                return Err(ProfileError::Representation);
            }
            if alen == 0 && tlen == 0 {
                return Ok(Vec::new());
            }
            if alen + tlen > 65_536 {
                return Err(ProfileError::Bound);
            }
            let mut usage = EncodingUsage::default();
            let encoded = array([bytes(a), bytes(t)])
                .to_canonical_bytes_budgeted(65_563, &mut usage, |_| Ok(()))
                .map_err(|_| ProfileError::Bound)?;
            payload_buffer(&encoded)
        }
        _ => Err(ProfileError::Representation),
    }
}

fn payload_buffer(encoded: &[u8]) -> Result<Vec<u8>, ProfileError> {
    if encoded.len() > 65_536 {
        return Err(ProfileError::Bound);
    }
    Ok(encoded.to_vec())
}

#[cfg(test)]
mod tests;
