//! Closed selection-target encoding, with canonical stored decoding.
//! (´[PEERNETWORK-schema:storage:mock-state]´)

use super::fold::Failure;
use super::meter::Meter;
use pn_oracle_consumer::{FailedRequirement, InputRefusal, PositionId, Target, Unable};

fn valid_requirement(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && value.is_ascii()
}

/// Normalize caller input before checking a nonempty failed set.
pub(super) fn encode(value: &Target, meter: &mut Meter) -> Result<Vec<u8>, Failure> {
    match value {
        Target::Empty => {
            let mut result = meter.vector::<u8>(1)?;
            result.push(0);
            Ok(result)
        }
        Target::Position(position) => {
            let mut result = meter.vector::<u8>(33)?;
            result.push(1);
            result.extend_from_slice(&position.0);
            Ok(result)
        }
        Target::Error { failed, preceding } => {
            if failed
                .iter()
                .any(|entry| !valid_requirement(&entry.0) && entry.0.len() <= 128)
            {
                return Err(Failure::Refused(InputRefusal::InvalidError));
            }
            if failed.iter().any(|entry| entry.0.len() > 128) {
                return Err(Failure::Refused(InputRefusal::BoundExceeded));
            }
            let mut sorted = meter.vector::<&str>(failed.len())?;
            sorted.extend(failed.iter().map(|entry| entry.0.as_str()));
            let mut index = meter.vector::<usize>(sorted.len())?;
            index.extend(0..sorted.len());
            // This fixed bound permits an explicit, charged comparison sort.
            for i in 1..index.len() {
                let mut j = i;
                while j > 0 {
                    meter.work(
                        u64::try_from(sorted[index[j - 1]].len() + sorted[index[j]].len())
                            .map_err(|_| Unable::UsageNotRepresentable)?,
                    )?;
                    if sorted[index[j - 1]] <= sorted[index[j]] {
                        break;
                    }
                    index.swap(j - 1, j);
                    j -= 1;
                }
            }
            let unique = index
                .iter()
                .enumerate()
                .filter(|(i, item)| *i == 0 || sorted[index[*i - 1]] != sorted[**item])
                .count();
            if unique == 0 {
                return Err(Failure::Refused(InputRefusal::InvalidError));
            }
            if unique > 32 {
                return Err(Failure::Refused(InputRefusal::BoundExceeded));
            }
            let length = index
                .iter()
                .enumerate()
                .filter(|(i, item)| *i == 0 || sorted[index[*i - 1]] != sorted[**item])
                .try_fold(6_usize + usize::from(preceding.is_some()) * 32, |size, (_, item)| {
                    size.checked_add(4 + sorted[*item].len())
                })
                .ok_or(Failure::Refused(InputRefusal::BoundExceeded))?;
            if length > 8192 {
                return Err(Failure::Refused(InputRefusal::BoundExceeded));
            }
            let mut result = meter.vector::<u8>(length)?;
            result.push(2);
            if let Some(position) = preceding {
                result.push(1);
                result.extend_from_slice(&position.0);
            } else {
                result.push(0);
            }
            result.extend_from_slice(
                &u32::try_from(unique)
                    .map_err(|_| Failure::Refused(InputRefusal::BoundExceeded))?
                    .to_be_bytes(),
            );
            for (i, item) in index.iter().enumerate() {
                if i > 0 && sorted[index[i - 1]] == sorted[*item] {
                    continue;
                }
                let entry = sorted[*item].as_bytes();
                result.extend_from_slice(
                    &u32::try_from(entry.len())
                        .map_err(|_| Failure::Refused(InputRefusal::BoundExceeded))?
                        .to_be_bytes(),
                );
                result.extend_from_slice(entry);
            }
            Ok(result)
        }
    }
}

/// Decode exactly one stored canonical target, without normalizing it.
pub(super) fn decode(bytes: &[u8], meter: &mut Meter) -> Result<Target, Unable> {
    if bytes.is_empty() || bytes.len() > 8192 {
        return Err(Unable::CorruptHistory);
    }
    meter.work(u64::try_from(bytes.len()).map_err(|_| Unable::UsageNotRepresentable)?)?;
    match bytes[0] {
        0 if bytes.len() == 1 => Ok(Target::Empty),
        1 if bytes.len() == 33 => Ok(Target::Position(PositionId(
            bytes[1..].try_into().map_err(|_| Unable::CorruptHistory)?,
        ))),
        2 => {
            let (preceding, mut offset) = match bytes.get(1) {
                Some(0) => (None, 2),
                Some(1) if bytes.len() >= 34 => (
                    Some(PositionId(bytes[2..34].try_into().map_err(|_| Unable::CorruptHistory)?)),
                    34,
                ),
                _ => return Err(Unable::CorruptHistory),
            };
            let end = offset + 4;
            let count: [u8; 4] = bytes
                .get(offset..end)
                .ok_or(Unable::CorruptHistory)?
                .try_into()
                .map_err(|_| Unable::CorruptHistory)?;
            offset = end;
            let count = u32::from_be_bytes(count);
            if !(1..=32).contains(&count) {
                return Err(Unable::CorruptHistory);
            }
            let mut failed = meter.vector::<FailedRequirement>(count as usize)?;
            for _ in 0..count {
                let end = offset.checked_add(4).ok_or(Unable::CorruptHistory)?;
                let length: [u8; 4] = bytes
                    .get(offset..end)
                    .ok_or(Unable::CorruptHistory)?
                    .try_into()
                    .map_err(|_| Unable::CorruptHistory)?;
                offset = end;
                let length = usize::try_from(u32::from_be_bytes(length)).map_err(|_| Unable::CorruptHistory)?;
                let end = offset.checked_add(length).ok_or(Unable::CorruptHistory)?;
                let source = bytes.get(offset..end).ok_or(Unable::CorruptHistory)?;
                let entry = std::str::from_utf8(source).map_err(|_| Unable::CorruptHistory)?;
                if !valid_requirement(entry) || failed.last().is_some_and(|last| last.0.as_str() >= entry) {
                    return Err(Unable::CorruptHistory);
                }
                let mut value = String::new();
                meter.allocation(u64::try_from(length).map_err(|_| Unable::UsageNotRepresentable)?)?;
                value.reserve_exact(length);
                value.push_str(entry);
                failed.push(FailedRequirement(value));
                offset = end;
            }
            if offset != bytes.len() {
                return Err(Unable::CorruptHistory);
            }
            Ok(Target::Error { failed, preceding })
        }
        _ => Err(Unable::CorruptHistory),
    }
}
