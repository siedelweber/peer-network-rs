//! mod:module:label
//!
//! Namespace labels: the ABNF scanner and the tree relation it enables.
//!
//! The grammar is a hand-written byte scanner, and deliberately so:
//! the signed exception for a regular-expression engine is scoped to the
//! `.regexp` operator, not to this crate, so the tokenizing rule stands
//! unamended everywhere else in it.
//!
//! ```abnf
//! namespace-label = atom 1*( "." atom )
//! atom            = alnum [ *( alnum / "-" ) alnum ]
//! alnum           = %x30-39 / %x61-7A        ; 0-9 / a-z
//! ```
//!
//! The ABNF is normative for shape; the length bound of 255 bytes comes
//! from the Grammar's own sentence rather than from the ABNF, which says
//! nothing about it. Every admitted character is printable ASCII, so a
//! label's byte length and character length are the same number.

use std::fmt;
use std::str::FromStr;

use crate::error::LabelError;

/// The greatest number of bytes a namespace label occupies. Because the
/// alphabet is ASCII, this is equally its greatest character count.
pub(crate) const MAX_LABEL_BYTES: usize = 255;

/// A located refusal from the shared namespace-label scanner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LabelScanError {
    /// The spelling has fewer than two atoms.
    TooFewAtoms,
    /// An atom has no characters.
    EmptyAtom {
        /// Character position of the empty atom.
        position: usize,
    },
    /// A byte begins a character outside the label alphabet.
    BadCharacter {
        /// Character position of the offending scalar.
        position: usize,
    },
    /// An atom begins or ends with a hyphen.
    HyphenAtEdge {
        /// Character position where the atom begins.
        position: usize,
    },
    /// The spelling exceeds the byte bound.
    TooLong {
        /// Offered length in bytes.
        length: usize,
    },
}

/// A namespace label: two or more dot-separated atoms over `a`–`z` and
/// `0`–`9`, hyphens interior only, at most 255 bytes.
///
/// Reading atoms left to right descends a rooted tree, and authority over
/// a prefix confers authority over its subtree — which is why
/// [`is_prefix_of`](NamespaceLabel::is_prefix_of) compares atoms rather
/// than bytes.
///
/// ```
/// use pn_envelope::NamespaceLabel;
///
/// let label = NamespaceLabel::parse("com.example.thing").expect("a label");
/// assert_eq!(label.as_str(), "com.example.thing");
/// assert_eq!(label.atoms().collect::<Vec<_>>(), ["com", "example", "thing"]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamespaceLabel(Box<str>);

impl NamespaceLabel {
    /// Scan a string against the ABNF, refusing anything outside it.
    ///
    /// The length bound is checked before the characters are, so an
    /// over-long string is [`LabelError::TooLong`] whatever else is wrong
    /// with it; the character scan then runs left to right and reports the
    /// first fault it meets, with the atom count checked last.
    ///
    /// ```
    /// use pn_envelope::{LabelError, NamespaceLabel};
    ///
    /// assert!(NamespaceLabel::parse("a.b").is_ok());
    ///
    /// let err = NamespaceLabel::parse("solo").expect_err("one atom is not a label");
    /// assert!(matches!(err, LabelError::TooFewAtoms));
    /// ```
    ///
    /// # Errors
    /// Returns a label error when the spelling violates the namespace grammar or its byte-length bound.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "label::NamespaceLabel::parse"
        ),
        ret
    )]
    pub fn parse(s: &str) -> Result<NamespaceLabel, LabelError> {
        scan_label(s).map_err(|error| map_scan_error(s, error))?;
        Ok(NamespaceLabel(Box::from(s)))
    }

    /// The label as a string slice.
    ///
    /// ```
    /// use pn_envelope::NamespaceLabel;
    ///
    /// let label = NamespaceLabel::parse("org.pn").expect("a label");
    /// assert_eq!(label.as_str(), "org.pn");
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "label::NamespaceLabel::as_str"
        ),
        ret
    )]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The atoms, left to right: the descent of the rooted tree.
    ///
    /// ```
    /// use pn_envelope::NamespaceLabel;
    ///
    /// let label = NamespaceLabel::parse("org.pn.feed").expect("a label");
    /// assert_eq!(label.atoms().count(), 3);
    /// assert_eq!(label.atoms().next(), Some("org"));
    /// ```
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "label::NamespaceLabel::atoms"
        ),
        ret
    )]
    pub fn atoms(&self) -> impl Iterator<Item = &str> + '_ {
        self.0.split('.')
    }

    /// The label with its last atom removed, when two or more remain.
    ///
    /// A two-atom label has no parent that is itself a label: the root is
    /// not one, since every label stands strictly below it.
    ///
    /// ```
    /// use pn_envelope::NamespaceLabel;
    ///
    /// let label = NamespaceLabel::parse("org.pn.feed").expect("a label");
    /// assert_eq!(label.parent().as_ref().map(NamespaceLabel::as_str), Some("org.pn"));
    ///
    /// let two = NamespaceLabel::parse("org.pn").expect("a label");
    /// assert_eq!(two.parent(), None);
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "label::NamespaceLabel::parent"
        ),
        ret
    )]
    pub fn parent(&self) -> Option<NamespaceLabel> {
        let (head, _) = self.0.rsplit_once('.')?;
        head.contains('.').then(|| NamespaceLabel(Box::from(head)))
    }

    /// Whether authority over `self` confers authority over `other`.
    ///
    /// The relation is atom-wise and reflexive: `com.exa` is not a prefix
    /// of `com.example`, and every label is a prefix of itself.
    ///
    /// ```
    /// use pn_envelope::NamespaceLabel;
    ///
    /// let parent = NamespaceLabel::parse("com.example").expect("a label");
    /// let child = NamespaceLabel::parse("com.example.thing").expect("a label");
    /// let neighbour = NamespaceLabel::parse("com.exa").expect("a label");
    ///
    /// assert!(parent.is_prefix_of(&child));
    /// assert!(parent.is_prefix_of(&parent));
    /// assert!(!neighbour.is_prefix_of(&child));
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "label::NamespaceLabel::is_prefix_of"
        ),
        ret
    )]
    pub fn is_prefix_of(&self, other: &NamespaceLabel) -> bool {
        let mut theirs = other.atoms();
        let mut ours = self.atoms();
        ours.all(|atom| theirs.next() == Some(atom))
    }
}

/// ```
/// use pn_envelope::NamespaceLabel;
///
/// let label: NamespaceLabel = "com.example".parse().expect("a label");
/// assert_eq!(label.as_str(), "com.example");
/// ```
impl FromStr for NamespaceLabel {
    type Err = LabelError;

    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "label::<NamespaceLabel as FromStr>::from_str"
        ),
        ret
    )]
    fn from_str(s: &str) -> Result<NamespaceLabel, LabelError> {
        NamespaceLabel::parse(s)
    }
}

/// ```
/// use pn_envelope::NamespaceLabel;
///
/// let label = NamespaceLabel::parse("com.example").expect("a label");
/// assert_eq!(label.to_string(), "com.example");
/// ```
impl fmt::Display for NamespaceLabel {
    /// Justified: Formatting supplies the public representation to the enclosing observation boundary and must not recursively create another observation.
    /// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// ```
/// use pn_envelope::NamespaceLabel;
///
/// let label = NamespaceLabel::parse("com.example").expect("a label");
/// let borrowed: &str = label.as_ref();
/// assert_eq!(borrowed, "com.example");
/// ```
impl AsRef<str> for NamespaceLabel {
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "label::<NamespaceLabel as AsRef < str >>::as_ref"
        ),
        ret
    )]
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// ```
/// use pn_envelope::NamespaceLabel;
///
/// let label = NamespaceLabel::try_from("com.example").expect("a label");
/// assert_eq!(label.as_str(), "com.example");
/// ```
impl TryFrom<&str> for NamespaceLabel {
    type Error = LabelError;

    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "label::<NamespaceLabel as TryFrom < & str >>::try_from"
        ),
        ret
    )]
    fn try_from(s: &str) -> Result<NamespaceLabel, LabelError> {
        NamespaceLabel::parse(s)
    }
}

/// Scan the namespace-label grammar with the same decision in const and runtime calls.
///
/// # Errors
/// Returns the first grammar refusal, with the position of a bad character.
pub(crate) const fn scan_label(s: &str) -> Result<(), LabelScanError> {
    if s.len() > MAX_LABEL_BYTES {
        return Err(LabelScanError::TooLong { length: s.len() });
    }

    let mut atoms = 1usize;
    let mut atom_start = 0usize;
    let mut atom_len = 0usize;
    let mut last_is_hyphen = false;
    let mut position = 0usize;
    let mut remaining = s.as_bytes();

    while let Some((first, rest)) = remaining.split_first() {
        match *first {
            b'.' => {
                match close_atom(atom_start, atom_len, last_is_hyphen) {
                    Ok(()) => {}
                    Err(error) => return Err(error),
                }
                atoms += 1;
                atom_start = position + 1;
                atom_len = 0;
                last_is_hyphen = false;
            }
            b'a'..=b'z' | b'0'..=b'9' => {
                atom_len += 1;
                last_is_hyphen = false;
            }
            b'-' => {
                if atom_len == 0 {
                    return Err(LabelScanError::HyphenAtEdge { position: atom_start });
                }
                atom_len += 1;
                last_is_hyphen = true;
            }
            _ => return Err(LabelScanError::BadCharacter { position }),
        }
        position += 1;
        remaining = rest;
    }
    match close_atom(atom_start, atom_len, last_is_hyphen) {
        Ok(()) => {}
        Err(error) => return Err(error),
    }

    if atoms < 2 {
        return Err(LabelScanError::TooFewAtoms);
    }
    Ok(())
}

const fn close_atom(start: usize, len: usize, last_is_hyphen: bool) -> Result<(), LabelScanError> {
    if len == 0 {
        return Err(LabelScanError::EmptyAtom { position: start });
    }
    if last_is_hyphen {
        return Err(LabelScanError::HyphenAtEdge { position: start });
    }
    Ok(())
}

fn map_scan_error(s: &str, error: LabelScanError) -> LabelError {
    match error {
        LabelScanError::TooFewAtoms => LabelError::TooFewAtoms,
        LabelScanError::EmptyAtom { position } => LabelError::EmptyAtom { position },
        LabelScanError::BadCharacter { position } => {
            // The scanner stops at its first bad byte. Every preceding byte was ASCII, so
            // position is also the byte offset, and it starts a scalar in this valid UTF-8 str.
            // A missing scalar is unreachable by construction
            // (´[PEERNETWORK-req:output:release-failure-return]´).
            let Some(found) = s.get(position..).and_then(|tail| tail.chars().next()) else {
                unreachable!("the first bad byte of a str starts a scalar");
            };
            LabelError::BadCharacter { position, found }
        }
        LabelScanError::HyphenAtEdge { position } => LabelError::HyphenAtEdge { position },
        LabelScanError::TooLong { length } => LabelError::TooLong { length },
    }
}

#[cfg(test)]
mod tests {
    use super::{LabelError, LabelScanError, NamespaceLabel, scan_label};

    /// Const evaluation and runtime parsing accept the same admitted spelling.
    /// ´test:unit:const-label-valid´
    #[test]
    fn const_label_valid() {
        const VALID: Result<(), LabelScanError> = scan_label("com.example");
        const INVALID: Result<(), LabelScanError> = scan_label("solo");
        assert_eq!(VALID, Ok(()));
        assert_eq!(INVALID, Err(LabelScanError::TooFewAtoms));
        assert_eq!(
            NamespaceLabel::parse("com.example").expect("valid label").as_str(),
            "com.example"
        );
    }

    /// The const scanner locates the first bad byte and the runtime error retains its scalar.
    /// ´test:unit:non-ascii-label-reports-found´
    #[test]
    fn non_ascii_label_reports_found() {
        const SCANNED: Result<(), LabelScanError> = scan_label("com.ä");
        assert_eq!(SCANNED, Err(LabelScanError::BadCharacter { position: 4 }));
        assert!(matches!(
            NamespaceLabel::parse("com.ä"),
            Err(LabelError::BadCharacter {
                position: 4, found: 'ä'
            })
        ));
        for (spelling, found) in [("com.€", '€'), ("com.😀", '😀')] {
            assert_eq!(scan_label(spelling), Err(LabelScanError::BadCharacter { position: 4 }));
            assert!(matches!(
                NamespaceLabel::parse(spelling),
                Err(LabelError::BadCharacter { position: 4, found: actual }) if actual == found
            ));
        }
    }

    /// Length wins over a bad byte; an edge hyphen wins over a later bad byte.
    /// ´test:unit:scanner-precedence´
    #[test]
    fn scanner_precedence() {
        const OVER: &str = concat!(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            ".B"
        );
        const OVER_RESULT: Result<(), LabelScanError> = scan_label(OVER);
        const EDGE_RESULT: Result<(), LabelScanError> = scan_label("a-.B");
        assert_eq!(OVER_RESULT, Err(LabelScanError::TooLong { length: OVER.len() }));
        assert!(matches!(NamespaceLabel::parse(OVER), Err(LabelError::TooLong { length }) if length == OVER.len()));
        assert_eq!(EDGE_RESULT, Err(LabelScanError::HyphenAtEdge { position: 0 }));
        assert!(matches!(
            NamespaceLabel::parse("a-.B"),
            Err(LabelError::HyphenAtEdge { position: 0 })
        ));
    }
}
