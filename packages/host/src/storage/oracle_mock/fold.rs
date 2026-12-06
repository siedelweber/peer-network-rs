//! Deterministic bounded normalization and position folding.
//! (´[PEERNETWORK-proto:storage:mock-operations]´)

use super::meter::Meter;
use pn_oracle_consumer::{Actor, Amount, Changes, Increment, InputRefusal, KeySet, Replacement, Row, Unable, Word};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Refused(InputRefusal),
    Unable(Unable),
}
impl From<Unable> for Failure {
    fn from(value: Unable) -> Self {
        Self::Unable(value)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct CanonicalRow {
    pub(super) actor: Actor,
    pub(super) gross: Vec<u8>,
    pub(super) keys: Vec<Vec<Word>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct CanonicalIncrement {
    pub(super) actor: Actor,
    pub(super) amount: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct CanonicalReplacement {
    pub(super) actor: Actor,
    pub(super) keys: Vec<Vec<Word>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct CanonicalChanges {
    pub(super) new_rows: Vec<CanonicalRow>,
    pub(super) increments: Vec<CanonicalIncrement>,
    pub(super) replacements: Vec<CanonicalReplacement>,
}

fn cmp_bytes(left: &[u8], right: &[u8]) -> (Ordering, u64) {
    let mut visited = 0;
    for (a, b) in left.iter().zip(right) {
        visited += 1;
        let order = a.cmp(b);
        if order != Ordering::Equal {
            return (order, visited);
        }
    }
    (left.len().cmp(&right.len()), visited + 1)
}

fn cmp_actor(left: Actor, right: Actor) -> (Ordering, u64) {
    cmp_bytes(&left.0, &right.0)
}

fn find_actor<'a, T, F>(items: &'a [T], actor: Actor, key: F, meter: &mut Meter) -> Result<Option<&'a T>, Unable>
where
    F: Fn(&T) -> Actor,
{
    let (mut low, mut high) = (0, items.len());
    while low < high {
        let middle = low + (high - low) / 2;
        let (order, charge) = cmp_actor(key(&items[middle]), actor);
        meter.work(charge)?;
        match order {
            Ordering::Less => low = middle + 1,
            Ordering::Greater => high = middle,
            Ordering::Equal => return Ok(Some(&items[middle])),
        }
    }
    Ok(None)
}

fn cmp_words(left: &[Word], right: &[Word]) -> (Ordering, u64) {
    let mut visited = 0;
    for (a, b) in left.iter().zip(right) {
        let (order, cost) = cmp_bytes(&a.0, &b.0);
        visited += cost;
        if order != Ordering::Equal {
            return (order, visited);
        }
    }
    (left.len().cmp(&right.len()), visited + 1)
}

fn ordered_indices<T, F>(items: &[T], meter: &mut Meter, compare: F) -> Result<Vec<usize>, Unable>
where
    F: Fn(&T, &T) -> (Ordering, u64),
{
    let count = items.len();
    let mut order = meter.vector::<usize>(count)?;
    order.extend(0..count);
    let mut scratch = meter.vector::<usize>(count)?;
    scratch.resize(count, 0);
    let mut width = 1_usize;
    while width < count {
        let mut start = 0_usize;
        while start < count {
            let middle = start.saturating_add(width).min(count);
            let end = middle.saturating_add(width).min(count);
            let (mut left, mut right) = (start, middle);
            for destination in &mut scratch[start..end] {
                let take_left = if left == middle {
                    false
                } else if right == end {
                    true
                } else {
                    let (ordering, cost) = compare(&items[order[left]], &items[order[right]]);
                    meter.work(cost)?;
                    ordering != Ordering::Greater
                };
                if take_left {
                    *destination = order[left];
                    left += 1;
                } else {
                    *destination = order[right];
                    right += 1;
                }
            }
            start = end;
        }
        std::mem::swap(&mut order, &mut scratch);
        width = width.saturating_mul(2);
    }
    Ok(order)
}

fn copy_bytes(bytes: &[u8], meter: &mut Meter) -> Result<Vec<u8>, Failure> {
    meter.work(u64::try_from(bytes.len()).map_err(|_| Unable::AllowanceSpent)?)?;
    let mut result = meter.vector::<u8>(bytes.len())?;
    result.extend_from_slice(bytes);
    Ok(result)
}

fn normalize_words(words: &[Word], meter: &mut Meter) -> Result<Vec<Word>, Failure> {
    if words.is_empty() {
        return Err(Failure::Refused(InputRefusal::InvalidKeySet));
    }
    let indices = ordered_indices(words, meter, |a, b| cmp_bytes(&a.0, &b.0))?;
    let mut result = meter.vector::<Word>(words.len())?;
    for index in indices {
        let word = words[index];
        if result.last() != Some(&word) {
            result.push(word);
        }
    }
    if result.len() > 4096 {
        return Err(Failure::Refused(InputRefusal::BoundExceeded));
    }
    Ok(result)
}

fn normalize_sets(sets: &[KeySet], meter: &mut Meter) -> Result<Vec<Vec<Word>>, Failure> {
    let mut normalized = meter.vector::<Vec<Word>>(sets.len())?;
    for set in sets {
        normalized.push(normalize_words(&set.0, meter)?);
    }
    let order = ordered_indices(&normalized, meter, |left, right| cmp_words(left, right))?;
    let mut result = meter.vector::<Vec<Word>>(sets.len())?;
    for index in order {
        let current = &normalized[index];
        if result.last().is_none_or(|previous| previous != current) {
            let mut copied = meter.vector::<Word>(current.len())?;
            copied.extend_from_slice(current);
            result.push(copied);
        }
    }
    if result.len() > 256 {
        return Err(Failure::Refused(InputRefusal::BoundExceeded));
    }
    Ok(result)
}

fn normalized_rows(rows: &[Row], meter: &mut Meter) -> Result<Vec<CanonicalRow>, Failure> {
    let order = ordered_indices(rows, meter, |a, b| cmp_actor(a.actor, b.actor))?;
    let mut result = meter.vector::<CanonicalRow>(rows.len())?;
    for index in order {
        let row = &rows[index];
        if result.last().is_some_and(|previous| previous.actor == row.actor) {
            return Err(Failure::Refused(InputRefusal::DuplicateActor));
        }
        if row.gross.as_bytes().len() > 4096 {
            return Err(Failure::Refused(InputRefusal::BoundExceeded));
        }
        result.push(CanonicalRow {
            actor: row.actor,
            gross: copy_bytes(row.gross.as_bytes(), meter)?,
            keys: normalize_sets(&row.keys, meter)?,
        });
    }
    Ok(result)
}

fn normalized_increments(increments: &[Increment], meter: &mut Meter) -> Result<Vec<CanonicalIncrement>, Failure> {
    let order = ordered_indices(increments, meter, |a, b| cmp_actor(a.actor, b.actor))?;
    let mut result = meter.vector::<CanonicalIncrement>(increments.len())?;
    for index in order {
        let increment = &increments[index];
        if result.last().is_some_and(|previous| previous.actor == increment.actor) {
            return Err(Failure::Refused(InputRefusal::DuplicateActor));
        }
        if increment.amount.as_bytes() == [0] {
            return Err(Failure::Refused(InputRefusal::InvalidAmount));
        }
        if increment.amount.as_bytes().len() > 4096 {
            return Err(Failure::Refused(InputRefusal::BoundExceeded));
        }
        result.push(CanonicalIncrement {
            actor: increment.actor,
            amount: copy_bytes(increment.amount.as_bytes(), meter)?,
        });
    }
    Ok(result)
}

fn normalized_replacements(replacements: &[Replacement], meter: &mut Meter) -> Result<Vec<CanonicalReplacement>, Failure> {
    let order = ordered_indices(replacements, meter, |a, b| cmp_actor(a.actor, b.actor))?;
    let mut result = meter.vector::<CanonicalReplacement>(replacements.len())?;
    for index in order {
        let replacement = &replacements[index];
        if result.last().is_some_and(|previous| previous.actor == replacement.actor) {
            return Err(Failure::Refused(InputRefusal::DuplicateActor));
        }
        result.push(CanonicalReplacement {
            actor: replacement.actor,
            keys: normalize_sets(&replacement.keys, meter)?,
        });
    }
    Ok(result)
}

pub(super) fn normalize(changes: &Changes, meter: &mut Meter) -> Result<CanonicalChanges, Failure> {
    let new_rows = normalized_rows(&changes.new_rows, meter)?;
    let increments = normalized_increments(&changes.increments, meter)?;
    let replacements = normalized_replacements(&changes.replacements, meter)?;
    if new_rows.len() > 4096 || increments.len() > 4096 || replacements.len() > 4096 {
        return Err(Failure::Refused(InputRefusal::BoundExceeded));
    }
    Ok(CanonicalChanges {
        new_rows,
        increments,
        replacements,
    })
}

/// Remove replacement effects that equal the parent's complete grouped sets.
pub(super) fn remove_noop_replacements(
    parent: &[CanonicalRow],
    mut changes: CanonicalChanges,
    meter: &mut Meter,
) -> Result<CanonicalChanges, Failure> {
    let mut retained = meter.vector::<CanonicalReplacement>(changes.replacements.len())?;
    for replacement in changes.replacements {
        meter.work(u64::try_from(parent.len()).map_err(|_| Unable::AllowanceSpent)?)?;
        let Some(row) = parent.iter().find(|row| row.actor == replacement.actor) else {
            return Err(Failure::Refused(InputRefusal::InvalidChanges));
        };
        if row.keys != replacement.keys {
            retained.push(replacement);
        }
    }
    changes.replacements = retained;
    Ok(changes)
}

fn sum(left: &[u8], right: &[u8], meter: &mut Meter) -> Result<Vec<u8>, Failure> {
    let width = left.len().max(right.len());
    if width > 4096 {
        return Err(Failure::Refused(InputRefusal::BoundExceeded));
    }
    meter.work(u64::try_from(width).map_err(|_| Unable::AllowanceSpent)?)?;
    let mut result = meter.vector::<u8>(width + 1)?;
    result.resize(width + 1, 0);
    let mut carry = 0_u16;
    for index in 0..width {
        let a = left.get(left.len().wrapping_sub(index + 1)).copied().unwrap_or(0);
        let b = right.get(right.len().wrapping_sub(index + 1)).copied().unwrap_or(0);
        let value = u16::from(a) + u16::from(b) + carry;
        result[width - index] = value.to_be_bytes()[1];
        carry = value >> 8;
    }
    result[0] = carry.to_be_bytes()[1];
    if carry == 0 {
        result.remove(0);
    }
    if result.len() > 4096 {
        return Err(Failure::Refused(InputRefusal::BoundExceeded));
    }
    Ok(result)
}

pub(super) fn apply(
    parent: &[CanonicalRow],
    changes: &CanonicalChanges,
    meter: &mut Meter,
) -> Result<Vec<CanonicalRow>, Failure> {
    let count = parent
        .len()
        .checked_add(changes.new_rows.len())
        .ok_or(Failure::Refused(InputRefusal::BoundExceeded))?;
    if count > 4096 {
        return Err(Failure::Refused(InputRefusal::BoundExceeded));
    }
    let mut result = meter.vector::<CanonicalRow>(count)?;
    let (mut old, mut new) = (0, 0);
    while old < parent.len() || new < changes.new_rows.len() {
        let take_new = if old == parent.len() {
            true
        } else if new == changes.new_rows.len() {
            false
        } else {
            let (order, cost) = cmp_actor(parent[old].actor, changes.new_rows[new].actor);
            meter.work(cost)?;
            if order == Ordering::Equal {
                return Err(Failure::Refused(InputRefusal::DuplicateActor));
            }
            order == Ordering::Greater
        };
        let source = if take_new {
            let item = &changes.new_rows[new];
            new += 1;
            item
        } else {
            let item = &parent[old];
            old += 1;
            item
        };
        let increment = find_actor(&changes.increments, source.actor, |item| item.actor, meter)?;
        let replacement = find_actor(&changes.replacements, source.actor, |item| item.actor, meter)?;
        if take_new && (increment.is_some() || replacement.is_some()) {
            return Err(Failure::Refused(InputRefusal::InvalidChanges));
        }
        let gross = if let Some(item) = increment {
            sum(&source.gross, &item.amount, meter)?
        } else {
            copy_bytes(&source.gross, meter)?
        };
        let selected = replacement.map_or(source.keys.as_slice(), |item| item.keys.as_slice());
        let mut keys = meter.vector::<Vec<Word>>(selected.len())?;
        for set in selected {
            let mut copied = meter.vector::<Word>(set.len())?;
            copied.extend_from_slice(set);
            keys.push(copied);
        }
        result.push(CanonicalRow {
            actor: source.actor,
            gross,
            keys,
        });
    }
    for item in &changes.increments {
        if find_actor(parent, item.actor, |row| row.actor, meter)?.is_none() {
            return Err(Failure::Refused(InputRefusal::InvalidChanges));
        }
    }
    for item in &changes.replacements {
        if find_actor(parent, item.actor, |row| row.actor, meter)?.is_none() {
            return Err(Failure::Refused(InputRefusal::InvalidChanges));
        }
    }
    Ok(result)
}

pub(super) fn amount(bytes: &[u8]) -> Result<Amount, Failure> {
    Amount::from_be_bytes(bytes).map_err(|error| match error {
        pn_oracle_consumer::ValueError::Input(cause) => Failure::Refused(cause),
        pn_oracle_consumer::ValueError::Allocation => Failure::Unable(Unable::Allocation),
    })
}
