//! Compile-time namespace spelling for a fixed declared document.

use crate::label::{LabelScanError, scan_label};

/// A checked static namespace label.
///
/// An invalid spelling cannot satisfy a declaration's const check:
///
/// ```compile_fail,E0308
/// use pn_envelope::{LabelScanError, NamespaceLiteral};
/// const LABEL: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.é");
/// const _: [(); 1] = [(); LABEL.is_ok() as usize];
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamespaceLiteral {
    value: &'static str,
}

impl NamespaceLiteral {
    /// Check the same grammar used by runtime namespace parsing.
    ///
    /// # Errors
    /// Returns the first scanner refusal, including its byte position.
    pub const fn checked(value: &'static str) -> Result<Self, LabelScanError> {
        match scan_label(value) {
            Ok(()) => Ok(Self { value }),
            Err(error) => Err(error),
        }
    }

    /// Borrow the checked spelling.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        self.value
    }
}

/// The namespace marker owned by a document family.
pub trait Namespace {
    /// Its grammar-checked, compile-time spelling.
    const LABEL: Result<NamespaceLiteral, LabelScanError>;
}

/// One nominal major represented by a family-owned marker.
///
/// A second declaration for the same marker type and major has no second implementation:
///
/// ```compile_fail,E0119
/// use pn_envelope::{DeclaredDocument, LabelScanError, Namespace, NamespaceLiteral};
/// struct Family;
/// impl Namespace for Family {
///     const LABEL: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.example");
/// }
/// impl DeclaredDocument<0> for Family {}
/// impl DeclaredDocument<0> for Family {}
/// ```
///
/// A downstream crate cannot declare a namespace marker owned by another crate:
///
/// ```compile_fail,E0117
/// use pn_envelope::DeclaredDocument;
/// impl DeclaredDocument<0> for String {}
/// ```
pub trait DeclaredDocument<const MAJOR: u64>: Namespace {}

#[cfg(test)]
mod tests {
    use super::{LabelScanError, NamespaceLiteral};

    const GOOD: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.example.act");

    #[test]
    /// ´test:unit:const-and-runtime-scanners-agree´
    fn const_and_runtime_scanners_agree() {
        assert_eq!(GOOD.unwrap().as_str(), "org.example.act");
        assert_eq!(
            NamespaceLiteral::checked("org.é"),
            Err(LabelScanError::BadCharacter { position: 4 })
        );
    }
}
