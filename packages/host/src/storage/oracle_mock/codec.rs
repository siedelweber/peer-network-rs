//! Canonical complete-content position encoding and private address.
//! (´[PEERNETWORK-def:identity:mock-position]´)

use super::fold::{CanonicalChanges, CanonicalIncrement, CanonicalReplacement, CanonicalRow, CanonicalTotal, Failure};
use super::meter::Meter;
use pn_hash::{Blake3Hasher, Hasher};
use pn_oracle_consumer::{InputRefusal, Interpretation, PositionId, ScopeId, Unable, Word};

pub(super) struct DecodedPosition {
    pub(super) parent: Option<PositionId>,
    pub(super) word: Word,
    pub(super) changes: CanonicalChanges,
}

pub(super) const POSITION_DOMAIN: &[u8] = b"PN-oracle-mock-position-v0\0";
pub(super) const POSITION_RECIPE: &str = "pn-host/oracle-mock-position/v0";

fn length_word(bytes: &[u8]) -> Result<usize, Failure> {
    4_usize
        .checked_add(bytes.len())
        .ok_or(Failure::Refused(InputRefusal::BoundExceeded))
}

fn length_sets(sets: &[Vec<Word>]) -> Result<usize, Failure> {
    sets.iter().try_fold(4_usize, |total, set| {
        let body = set
            .len()
            .checked_mul(32)
            .and_then(|length| length.checked_add(4))
            .ok_or(Failure::Refused(InputRefusal::BoundExceeded))?;
        total.checked_add(body).ok_or(Failure::Refused(InputRefusal::BoundExceeded))
    })
}

fn length_row(row: &CanonicalRow) -> Result<usize, Failure> {
    32_usize
        .checked_add(length_sets(&row.keys)?)
        .ok_or(Failure::Refused(InputRefusal::BoundExceeded))
}

fn length_total(row: &CanonicalTotal) -> Result<usize, Failure> {
    32_usize
        .checked_add(length_word(&row.amount)?)
        .ok_or(Failure::Refused(InputRefusal::BoundExceeded))
}

fn total_length(changes: &CanonicalChanges, parent: Option<PositionId>) -> Result<usize, Failure> {
    let parent_len = usize::from(parent.is_some()) * 32;
    let mut total = POSITION_DOMAIN.len() + 32 + 32 + 1 + parent_len + 32 + 16;
    for row in &changes.new_rows {
        total = total
            .checked_add(length_row(row)?)
            .ok_or(Failure::Refused(InputRefusal::BoundExceeded))?;
    }
    for row in &changes.new_totals {
        total = total
            .checked_add(length_total(row)?)
            .ok_or(Failure::Refused(InputRefusal::BoundExceeded))?;
    }
    for item in &changes.increments {
        total = total
            .checked_add(32 + length_word(&item.amount)?)
            .ok_or(Failure::Refused(InputRefusal::BoundExceeded))?;
    }
    for item in &changes.replacements {
        total = total
            .checked_add(32 + length_sets(&item.keys)?)
            .ok_or(Failure::Refused(InputRefusal::BoundExceeded))?;
    }
    if total > 65_536 {
        return Err(Failure::Refused(InputRefusal::BoundExceeded));
    }
    Ok(total)
}

fn count(buffer: &mut Vec<u8>, count: usize) -> Result<(), Failure> {
    let value = u32::try_from(count).map_err(|_| Failure::Refused(InputRefusal::BoundExceeded))?;
    buffer.extend_from_slice(&value.to_be_bytes());
    Ok(())
}

fn bytes(buffer: &mut Vec<u8>, value: &[u8]) -> Result<(), Failure> {
    count(buffer, value.len())?;
    buffer.extend_from_slice(value);
    Ok(())
}

fn sets(buffer: &mut Vec<u8>, value: &[Vec<Word>]) -> Result<(), Failure> {
    count(buffer, value.len())?;
    for set in value {
        count(buffer, set.len())?;
        for word in set {
            buffer.extend_from_slice(&word.0);
        }
    }
    Ok(())
}

/// Encode the complete normalized position and return its private digest.
/// (´[PEERNETWORK-def:identity:mock-position]´)
pub(super) fn encode(
    scope: ScopeId,
    interpretation: Interpretation,
    parent: Option<PositionId>,
    word: Word,
    changes: &CanonicalChanges,
    meter: &mut Meter,
) -> Result<(PositionId, Vec<u8>), Failure> {
    debug_assert_eq!(POSITION_RECIPE, "pn-host/oracle-mock-position/v0");
    let total = total_length(changes, parent)?;
    meter.work(u64::try_from(total).map_err(|_| Unable::UsageNotRepresentable)?)?;
    let mut buffer = meter.vector::<u8>(total)?;
    buffer.extend_from_slice(POSITION_DOMAIN);
    buffer.extend_from_slice(&scope.0);
    buffer.extend_from_slice(&interpretation.0);
    if let Some(position) = parent {
        buffer.push(1);
        buffer.extend_from_slice(&position.0);
    } else {
        buffer.push(0);
    }
    buffer.extend_from_slice(&word.0);
    count(&mut buffer, changes.new_rows.len())?;
    for row in &changes.new_rows {
        buffer.extend_from_slice(&row.actor.0);
        sets(&mut buffer, &row.keys)?;
    }
    count(&mut buffer, changes.new_totals.len())?;
    for row in &changes.new_totals {
        buffer.extend_from_slice(&row.target.0);
        bytes(&mut buffer, &row.amount)?;
    }
    count(&mut buffer, changes.increments.len())?;
    for item in &changes.increments {
        buffer.extend_from_slice(&item.target.0);
        bytes(&mut buffer, &item.amount)?;
    }
    count(&mut buffer, changes.replacements.len())?;
    for item in &changes.replacements {
        buffer.extend_from_slice(&item.actor.0);
        sets(&mut buffer, &item.keys)?;
    }
    if buffer.len() != total {
        return Err(Failure::Unable(Unable::CorruptHistory));
    }
    let mut hasher = Blake3Hasher::new();
    hasher.write(&buffer);
    Ok((PositionId(hasher.finish()), buffer))
}

pub(super) fn digest(bytes: &[u8]) -> PositionId {
    let mut hasher = Blake3Hasher::new();
    hasher.write(bytes);
    PositionId(hasher.finish())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}
impl<'a> Cursor<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], Unable> {
        let end = self.offset.checked_add(length).ok_or(Unable::CorruptHistory)?;
        let value = self.bytes.get(self.offset..end).ok_or(Unable::CorruptHistory)?;
        self.offset = end;
        Ok(value)
    }

    fn count(&mut self) -> Result<usize, Unable> {
        let raw: [u8; 4] = self.take(4)?.try_into().map_err(|_| Unable::CorruptHistory)?;
        usize::try_from(u32::from_be_bytes(raw)).map_err(|_| Unable::CorruptHistory)
    }

    fn identifier(&mut self) -> Result<[u8; 32], Unable> {
        self.take(32)?.try_into().map_err(|_| Unable::CorruptHistory)
    }

    fn magnitude(&mut self, meter: &mut Meter) -> Result<Vec<u8>, Unable> {
        let length = self.count()?;
        if length == 0 || length > 4096 {
            return Err(Unable::CorruptHistory);
        }
        let source = self.take(length)?;
        if length > 1 && source[0] == 0 {
            return Err(Unable::CorruptHistory);
        }
        meter.work(u64::try_from(length).map_err(|_| Unable::UsageNotRepresentable)?)?;
        let mut result = meter.vector::<u8>(length)?;
        result.extend_from_slice(source);
        Ok(result)
    }

    fn sets(&mut self, meter: &mut Meter) -> Result<Vec<Vec<Word>>, Unable> {
        let count = self.count()?;
        if count > 256 {
            return Err(Unable::CorruptHistory);
        }
        let mut result = meter.vector::<Vec<Word>>(count)?;
        for _ in 0..count {
            let words = self.count()?;
            if words == 0 || words > 4096 {
                return Err(Unable::CorruptHistory);
            }
            let mut set = meter.vector::<Word>(words)?;
            for _ in 0..words {
                meter.work(32)?;
                let word = Word(self.identifier()?);
                if set.last().is_some_and(|last| last >= &word) {
                    return Err(Unable::CorruptHistory);
                }
                set.push(word);
            }
            if result.last().is_some_and(|last| last >= &set) {
                return Err(Unable::CorruptHistory);
            }
            result.push(set);
        }
        Ok(result)
    }
}

/// Decode stored complete bytes without repair, checking scope and canonical order.
/// (´[PEERNETWORK-def:identity:mock-position]´)
pub(super) fn decode(
    bytes: &[u8],
    scope: ScopeId,
    interpretation: Interpretation,
    meter: &mut Meter,
) -> Result<DecodedPosition, Unable> {
    if bytes.len() > 65_536 {
        return Err(Unable::CorruptHistory);
    }
    let mut cursor = Cursor { bytes, offset: 0 };
    if cursor.take(POSITION_DOMAIN.len())? != POSITION_DOMAIN
        || cursor.identifier()? != scope.0
        || cursor.identifier()? != interpretation.0
    {
        return Err(Unable::CorruptHistory);
    }
    let parent = match cursor.take(1)? {
        [0] => None,
        [1] => Some(PositionId(cursor.identifier()?)),
        _ => return Err(Unable::CorruptHistory),
    };
    let word = Word(cursor.identifier()?);
    if parent.is_none() != (word.0 == [0; 32]) {
        return Err(Unable::CorruptHistory);
    }
    let count = cursor.count()?;
    if count > 4096 {
        return Err(Unable::CorruptHistory);
    }
    let mut new_rows = meter.vector::<CanonicalRow>(count)?;
    for _ in 0..count {
        let actor = pn_oracle_consumer::Actor(cursor.identifier()?);
        if new_rows.last().is_some_and(|row| row.actor >= actor) {
            return Err(Unable::CorruptHistory);
        }
        let keys = cursor.sets(meter)?;
        new_rows.push(CanonicalRow { actor, keys });
    }
    let count = cursor.count()?;
    if count > 4096 {
        return Err(Unable::CorruptHistory);
    }
    let mut new_totals = meter.vector::<CanonicalTotal>(count)?;
    for _ in 0..count {
        let target = pn_oracle_consumer::OpaqueTarget(cursor.identifier()?);
        if new_totals.last().is_some_and(|row| row.target >= target) {
            return Err(Unable::CorruptHistory);
        }
        let amount = cursor.magnitude(meter)?;
        if amount == [0] {
            return Err(Unable::CorruptHistory);
        }
        new_totals.push(CanonicalTotal { target, amount });
    }
    let count = cursor.count()?;
    if count > 4096 {
        return Err(Unable::CorruptHistory);
    }
    let mut increments = meter.vector::<CanonicalIncrement>(count)?;
    for _ in 0..count {
        let target = pn_oracle_consumer::OpaqueTarget(cursor.identifier()?);
        if increments.last().is_some_and(|item| item.target >= target) {
            return Err(Unable::CorruptHistory);
        }
        let amount = cursor.magnitude(meter)?;
        if amount == [0] {
            return Err(Unable::CorruptHistory);
        }
        increments.push(CanonicalIncrement { target, amount });
    }
    let count = cursor.count()?;
    if count > 4096 {
        return Err(Unable::CorruptHistory);
    }
    let mut replacements = meter.vector::<CanonicalReplacement>(count)?;
    for _ in 0..count {
        let actor = pn_oracle_consumer::Actor(cursor.identifier()?);
        if replacements.last().is_some_and(|item| item.actor >= actor) {
            return Err(Unable::CorruptHistory);
        }
        replacements.push(CanonicalReplacement {
            actor,
            keys: cursor.sets(meter)?,
        });
    }
    if cursor.offset != bytes.len() {
        return Err(Unable::CorruptHistory);
    }
    Ok(DecodedPosition {
        parent,
        word,
        changes: CanonicalChanges {
            new_rows,
            new_totals,
            increments,
            replacements,
        },
    })
}
