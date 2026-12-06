//! Shared canonical-value readers for the selected profile projection.
use super::ProfileError;
use pn_interchange::Value;
use pn_records::{ActId, EdgeId, LicenseDegree, PublicReference, Role};

pub(super) fn items(v: &Value) -> Result<&[Value], ProfileError> {
    match v {
        Value::Array(a) => Ok(a.as_slice()),
        _ => Err(ProfileError::Representation),
    }
}
pub(super) fn string(v: &Value) -> Result<&str, ProfileError> {
    match v {
        Value::Text(t) => Ok(t.as_str()),
        _ => Err(ProfileError::Representation),
    }
}
pub(super) fn unsigned(v: &Value) -> Result<u64, ProfileError> {
    match v {
        Value::Unsigned(n) => Ok(*n),
        _ => Err(ProfileError::Representation),
    }
}
pub(super) fn signed(v: &Value) -> Result<i64, ProfileError> {
    let n = match v {
        Value::Unsigned(n) => i128::from(*n),
        Value::Negative(n) => n.get(),
        _ => return Err(ProfileError::Representation),
    };
    n.try_into().map_err(|_| ProfileError::Representation)
}
pub(super) fn id(v: &Value) -> Result<ActId, ProfileError> {
    let [tag, author, sequence, family] = items(v)? else {
        return Err(ProfileError::Representation);
    };
    if string(tag)? != "act" {
        return Err(ProfileError::Representation);
    }
    Ok(ActId {
        author: string(author)?.into(),
        sequence: unsigned(sequence)?,
        family: string(family)?.into(),
    })
}
pub(super) fn rrole(v: &Value) -> Result<Role, ProfileError> {
    match string(v)? {
        "binary" => Ok(Role::Binary),
        "A" => Ok(Role::A),
        "T" => Ok(Role::T),
        _ => Err(ProfileError::Representation),
    }
}
pub(super) fn rref(v: &Value) -> Result<PublicReference, ProfileError> {
    let a = items(v)?;
    match a {
        [tag, ..] if string(tag)? == "act" => Ok(PublicReference::Act(id(v)?)),
        [tag, value] if string(tag)? == "mint" => Ok(PublicReference::Minted(id(value)?)),
        [tag, value, role] if string(tag)? == "record" => Ok(PublicReference::Edge(EdgeId {
            act: id(value)?,
            role: rrole(role)?,
        })),
        [tag, namespace, name] if string(tag)? == "named" => Ok(PublicReference::Named {
            namespace: string(namespace)?.into(),
            name: string(name)?.into(),
        }),
        _ => Err(ProfileError::Representation),
    }
}
pub(super) fn degree(v: &Value) -> Result<LicenseDegree, ProfileError> {
    let [n, d] = items(v)? else {
        return Err(ProfileError::Representation);
    };
    Ok(LicenseDegree {
        numerator: signed(n)?,
        denominator: signed(d)?,
    })
}
