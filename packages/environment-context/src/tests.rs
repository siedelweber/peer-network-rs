use std::fmt;

use serde_core::Serialize;

use crate::{ENVIRONMENT_WITHHELD, EnvironmentSelection};

struct Explodes;

impl fmt::Debug for Explodes {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        panic!("the inner formatter ran")
    }
}

impl Serialize for Explodes {
    fn serialize<S: serde_core::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        panic!("the inner serializer ran")
    }
}

/// A denied carrier does not ask its inner value to format or serialize.
/// ´test:unit:denied-never-formats-or-serializes-inner´
#[test]
fn denied_never_formats_or_serializes_inner() {
    let denied = EnvironmentSelection::denied().value(Explodes);
    assert_eq!(format!("{denied:?}"), ENVIRONMENT_WITHHELD);
    assert_eq!(serde_json::to_string(&denied).unwrap(), format!("\"{ENVIRONMENT_WITHHELD}\""));

    let allowed = EnvironmentSelection::allowed_for_test().value(Explodes);
    assert!(std::panic::catch_unwind(|| format!("{allowed:?}")).is_err());
    assert!(std::panic::catch_unwind(|| serde_json::to_string(&allowed)).is_err());
}
