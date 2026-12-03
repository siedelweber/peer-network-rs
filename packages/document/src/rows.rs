//! Checked reference-pair rows over typed storage or a validated borrowed item.

use crate::ResourceFailure;
use crate::binding::{FieldError, PredicateFailure, PredicateWork, RowCause, RowCheckError, ShapeCause, ShapeKind};
use crate::internal::budget::AllocationLedger;
use pn_cbor_serde::decode::view::ItemCursor;

type Pair = ([u8; 32], [u8; 32]);

/// Canonical array head and two reference contributions in one pair row.
#[doc(hidden)]
pub const ROW_WIRE_WIDTH: usize = 1 + 2 * crate::publication::reference_contribution_width();
/// Row extent plus the two cell visits charged by a borrowed traversal.
#[doc(hidden)]
pub const ROW_TRAVERSAL_WORK: usize = ROW_WIRE_WIDTH + 2;

#[derive(Clone, Copy, Debug)]
enum RowSource<'a> {
    Typed(&'a [Pair]),
    Encoded(ItemCursor<'a>),
}

/// A checked row collection borrowed for one declared predicate.
#[derive(Clone, Copy, Debug)]
pub struct Rows<'a> {
    source: RowSource<'a>,
    count: usize,
}

fn extent(cursor: ItemCursor<'_>) -> usize {
    let (start, end) = cursor.range();
    end - start
}

fn head(cursor: ItemCursor<'_>) -> pn_cbor_serde::decode::Head {
    cursor
        .head()
        .unwrap_or_else(|_| unreachable!("complete canonical validation established the row head"))
}

fn children(cursor: ItemCursor<'_>) -> pn_cbor_serde::decode::view::ChildCursors<'_> {
    cursor
        .children()
        .unwrap_or_else(|_| unreachable!("the checked array has child cursors"))
}

fn next<'a>(children: &mut pn_cbor_serde::decode::view::ChildCursors<'a>) -> ItemCursor<'a> {
    children
        .next()
        .unwrap_or_else(|| unreachable!("the checked array head supplies its child"))
        .unwrap_or_else(|_| unreachable!("complete canonical validation established the child cursor"))
}

fn row_error(field: usize, row: usize, cell: Option<usize>, offset: usize, kind: ShapeKind) -> RowCheckError {
    RowCheckError::Fields(FieldError::Rows(RowCause {
        field,
        row,
        cell,
        offset: Some(offset),
        kind,
    }))
}

/// Check a typed pair slice before a generated declaration uses it.
///
/// # Errors
/// Returns a work refusal when the supplied validation allowance cannot cover the pairs.
#[doc(hidden)]
pub fn checked_reference_pairs<'a>(pairs: &'a [Pair], work: &mut PredicateWork) -> Result<Rows<'a>, ResourceFailure> {
    work.admit_item_depth(if pairs.is_empty() { 3 } else { 4 })?;
    let cells = pairs.len().checked_mul(2).ok_or(ResourceFailure::Representation)?;
    work.charge_field(cells)?;
    Ok(Rows {
        source: RowSource::Typed(pairs),
        count: pairs.len(),
    })
}

/// Check every row and cell of a canonical borrowed array before any predicate sees it.
///
/// # Errors
/// Returns its first shape or resource refusal.
#[doc(hidden)]
pub fn borrowed_reference_pairs<'a>(
    body: ItemCursor<'a>,
    field: usize,
    work: &mut PredicateWork,
) -> Result<Rows<'a>, RowCheckError> {
    let body_head = head(body);
    if body_head.major != 4 {
        return Err(RowCheckError::Fields(FieldError::Shape(ShapeCause {
            field: Some(field),
            offset: Some(body.range().0),
            kind: ShapeKind::Type,
        })));
    }
    let count = usize::try_from(body_head.argument).map_err(|_| RowCheckError::Resource(ResourceFailure::Representation))?;
    work.admit_item_depth(if count == 0 { 3 } else { 4 })
        .map_err(RowCheckError::Resource)?;
    work.charge_field(extent(body)).map_err(RowCheckError::Resource)?;
    let mut rows = children(body);
    for row_index in 0..count {
        let row = next(&mut rows);
        work.charge_field(extent(row)).map_err(RowCheckError::Resource)?;
        let row_head = head(row);
        if row_head.major != 4 {
            return Err(row_error(field, row_index, None, row.range().0, ShapeKind::Type));
        }
        if row_head.argument != 2 {
            return Err(row_error(field, row_index, None, row.range().0, ShapeKind::Count));
        }
        let mut cells = children(row);
        for cell_index in 0..2 {
            let cell = next(&mut cells);
            work.charge_field(1).map_err(RowCheckError::Resource)?;
            let cell_head = head(cell);
            if cell_head.major != 2 {
                return Err(row_error(field, row_index, Some(cell_index), cell.range().0, ShapeKind::Type));
            }
            let payload = cell
                .payload()
                .unwrap_or_else(|_| unreachable!("validated byte string has a payload"));
            if payload.len() != 32 {
                return Err(row_error(
                    field,
                    row_index,
                    Some(cell_index),
                    cell.range().0,
                    ShapeKind::ByteWidth,
                ));
            }
        }
    }
    Ok(Rows {
        source: RowSource::Encoded(body),
        count,
    })
}

fn first_cell(row: ItemCursor<'_>) -> &[u8; 32] {
    let mut cells = children(row);
    let cell = next(&mut cells);
    let payload = cell
        .payload()
        .unwrap_or_else(|_| unreachable!("validated reference cell has a payload"));
    payload
        .try_into()
        .unwrap_or_else(|_| unreachable!("the complete row shape check established 32 bytes"))
}

fn sift(words: &mut [&[u8; 32]], mut root: usize, len: usize) {
    while root < len / 2 {
        let left = root * 2 + 1;
        let right = left + 1;
        let child = if right < len && words[right] > words[left] {
            right
        } else {
            left
        };
        if words[root] >= words[child] {
            break;
        }
        words.swap(root, child);
        root = child;
    }
}

fn sort_bounded(words: &mut [&[u8; 32]]) {
    let len = words.len();
    if len < 2 {
        return;
    }
    for root in (0..len / 2).rev() {
        sift(words, root, len);
    }
    for end in (1..len).rev() {
        words.swap(0, end);
        sift(words, 0, end);
    }
}

impl Rows<'_> {
    /// Check first-reference uniqueness without changing the authored row order.
    ///
    /// # Errors
    /// Returns Work or Resource before sorting when either allowance is insufficient.
    pub fn unique_first_references(self, work: &mut PredicateWork) -> Result<bool, PredicateFailure> {
        let n = self.count;
        let log = if n < 2 {
            0
        } else {
            usize::BITS as usize - 1 - n.leading_zeros() as usize
        };
        let heap_work = n
            .checked_mul(log)
            .and_then(|value| value.checked_mul(132))
            .and_then(|value| n.checked_mul(36).and_then(|tail| value.checked_add(tail)))
            .ok_or(PredicateFailure::Resource(ResourceFailure::Representation))?;
        work.charge(heap_work)?;
        match self.source {
            RowSource::Typed(_) => {
                work.charge(
                    n.checked_mul(2)
                        .ok_or(PredicateFailure::Resource(ResourceFailure::Representation))?,
                )?;
            }
            RowSource::Encoded(body) => {
                let per_row = n
                    .checked_mul(ROW_TRAVERSAL_WORK)
                    .ok_or(PredicateFailure::Resource(ResourceFailure::Representation))?;
                work.charge(
                    extent(body)
                        .checked_add(per_row)
                        .ok_or(PredicateFailure::Resource(ResourceFailure::Representation))?,
                )?;
            }
        }
        let mut keys = Vec::new();
        work.reserve_scratch(&mut keys, n).map_err(PredicateFailure::Resource)?;
        match self.source {
            RowSource::Typed(pairs) => keys.extend(pairs.iter().map(|pair| &pair.0)),
            RowSource::Encoded(body) => keys.extend(
                children(body).map(|row| first_cell(row.unwrap_or_else(|_| unreachable!("validated row remains readable")))),
            ),
        }
        sort_bounded(&mut keys);
        Ok(keys.windows(2).all(|pair| pair[0] != pair[1]))
    }
}

/// Reserve and copy pairs only after the immutable candidate's shape and patch have passed.
///
/// # Errors
/// Returns the first allocation or retained-capacity refusal.
#[doc(hidden)]
pub fn materialize_reference_pairs(
    rows: Rows<'_>,
    ledger: &mut AllocationLedger,
    base_typed: usize,
    typed_limit: usize,
) -> Result<Vec<Pair>, ResourceFailure> {
    let requested = rows
        .count
        .checked_mul(std::mem::size_of::<Pair>())
        .ok_or(ResourceFailure::Representation)?;
    if base_typed.checked_add(requested).ok_or(ResourceFailure::Representation)? > typed_limit {
        return Err(ResourceFailure::Limit);
    }
    let mut output = Vec::new();
    ledger.reserve(&mut output, rows.count)?;
    match rows.source {
        RowSource::Typed(pairs) => output.extend_from_slice(pairs),
        RowSource::Encoded(body) => {
            for row in children(body) {
                let row = row.unwrap_or_else(|_| unreachable!("validated row remains readable after patch"));
                let mut cells = children(row);
                let first = first_cell_from(next(&mut cells));
                let second = first_cell_from(next(&mut cells));
                output.push((*first, *second));
            }
        }
    }
    let retained = output
        .capacity()
        .checked_mul(std::mem::size_of::<Pair>())
        .ok_or(ResourceFailure::Representation)?;
    if base_typed.checked_add(retained).ok_or(ResourceFailure::Representation)? > typed_limit {
        return Err(ResourceFailure::Limit);
    }
    Ok(output)
}

fn first_cell_from(cell: ItemCursor<'_>) -> &[u8; 32] {
    let payload = cell
        .payload()
        .unwrap_or_else(|_| unreachable!("validated reference cell has a payload"));
    payload
        .try_into()
        .unwrap_or_else(|_| unreachable!("the complete row shape check established 32 bytes"))
}

/// A complete borrowed canonical byte map whose cell widths were checked.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct CheckedByteMap<'a, const K: usize, const V: usize> {
    body: ItemCursor<'a>,
    count: usize,
}

/// Check the supplied typed sequence and its strict encoded key order.
///
/// # Errors
/// Returns a row order or resource refusal before publication.
#[doc(hidden)]
pub fn checked_byte_map<const K: usize, const V: usize>(
    entries: &[([u8; K], [u8; V])],
    field: usize,
    work: &mut PredicateWork,
) -> Result<(), RowCheckError> {
    work.admit_item_depth(3).map_err(RowCheckError::Resource)?;
    let cells = entries
        .len()
        .checked_mul(2)
        .ok_or(RowCheckError::Resource(ResourceFailure::Representation))?;
    let comparisons = entries
        .len()
        .saturating_sub(1)
        .checked_mul(
            K.checked_add(1)
                .ok_or(RowCheckError::Resource(ResourceFailure::Representation))?,
        )
        .ok_or(RowCheckError::Resource(ResourceFailure::Representation))?;
    work.charge_field(
        cells
            .checked_add(comparisons)
            .ok_or(RowCheckError::Resource(ResourceFailure::Representation))?,
    )
    .map_err(RowCheckError::Resource)?;
    for (row, adjacent) in entries.windows(2).enumerate() {
        if adjacent[0].0 >= adjacent[1].0 {
            return Err(RowCheckError::Fields(FieldError::Rows(RowCause {
                field,
                row: row + 1,
                cell: Some(0),
                offset: None,
                kind: ShapeKind::Order,
            })));
        }
    }
    Ok(())
}

/// Check the complete map shape in key-before-value order over a validated view.
///
/// # Errors
/// Returns the first cell shape or resource refusal.
#[doc(hidden)]
pub fn borrowed_byte_map<'a, const K: usize, const V: usize>(
    body: ItemCursor<'a>,
    field: usize,
    work: &mut PredicateWork,
) -> Result<CheckedByteMap<'a, K, V>, RowCheckError> {
    let body_head = head(body);
    if body_head.major != 5 {
        return Err(RowCheckError::Fields(FieldError::Shape(ShapeCause {
            field: Some(field),
            offset: Some(body.range().0),
            kind: ShapeKind::Type,
        })));
    }
    let count = usize::try_from(body_head.argument).map_err(|_| RowCheckError::Resource(ResourceFailure::Representation))?;
    count
        .checked_mul(2)
        .ok_or(RowCheckError::Resource(ResourceFailure::Representation))?;
    work.admit_item_depth(3).map_err(RowCheckError::Resource)?;
    work.charge_field(extent(body)).map_err(RowCheckError::Resource)?;
    let mut cells = children(body);
    for row in 0..count {
        for (cell, width) in [(0, K), (1, V)] {
            work.charge_field(1).map_err(RowCheckError::Resource)?;
            let item = next(&mut cells);
            let cell_head = head(item);
            if cell_head.major != 2 {
                return Err(row_error(field, row, Some(cell), item.range().0, ShapeKind::Type));
            }
            let payload = item
                .payload()
                .unwrap_or_else(|_| unreachable!("validated byte cell has a payload"));
            if payload.len() != width {
                return Err(row_error(field, row, Some(cell), item.range().0, ShapeKind::ByteWidth));
            }
        }
    }
    Ok(CheckedByteMap { body, count })
}

/// A retained vector of fixed-width byte key/value pairs.
#[doc(hidden)]
pub type ByteMapPairs<const K: usize, const V: usize> = Vec<([u8; K], [u8; V])>;

/// Reserve once and copy the checked map into retained typed storage.
///
/// # Errors
/// Returns an allocation or capacity refusal before a sealed value escapes.
#[doc(hidden)]
pub fn materialize_byte_map<const K: usize, const V: usize>(
    candidate: CheckedByteMap<'_, K, V>,
    ledger: &mut AllocationLedger,
    base_typed: usize,
    typed_limit: usize,
) -> Result<ByteMapPairs<K, V>, ResourceFailure> {
    let requested = candidate
        .count
        .checked_mul(std::mem::size_of::<([u8; K], [u8; V])>())
        .ok_or(ResourceFailure::Representation)?;
    if base_typed.checked_add(requested).ok_or(ResourceFailure::Representation)? > typed_limit {
        return Err(ResourceFailure::Limit);
    }
    let mut output = Vec::new();
    ledger.reserve(&mut output, candidate.count)?;
    let mut cells = children(candidate.body);
    for _ in 0..candidate.count {
        let key = next(&mut cells)
            .payload()
            .unwrap_or_else(|_| unreachable!("checked map key payload"));
        let value = next(&mut cells)
            .payload()
            .unwrap_or_else(|_| unreachable!("checked map value payload"));
        output.push((
            key.try_into().unwrap_or_else(|_| unreachable!("checked map key width")),
            value.try_into().unwrap_or_else(|_| unreachable!("checked map value width")),
        ));
    }
    let retained = output
        .capacity()
        .checked_mul(std::mem::size_of::<([u8; K], [u8; V])>())
        .ok_or(ResourceFailure::Representation)?;
    if base_typed.checked_add(retained).ok_or(ResourceFailure::Representation)? > typed_limit {
        return Err(ResourceFailure::Limit);
    }
    Ok(output)
}

#[cfg(test)]
mod byte_map_tests {
    use super::*;
    use pn_cbor_serde::decode::{CanonicalUsage, view::validate_view};
    use pn_cbor_serde::test_support;

    /// ´test:unit:collection-allocation-refusal´
    #[test]
    fn collection_allocation_refusal() {
        let bytes = [0xa1, 0x41, 0x01, 0x41, 0x02];
        let mut usage = CanonicalUsage::default();
        let view = validate_view(&bytes, 4096, &mut usage).expect("canonical one-entry map");
        let candidate = CheckedByteMap {
            body: view.root().expect("validated root"),
            count: 1,
        };
        let mut ledger = AllocationLedger::new(4096);
        test_support::clear();
        test_support::fail_next();
        let result = materialize_byte_map::<1, 1>(candidate, &mut ledger, 0, 4096);
        assert!(matches!(result, Err(ResourceFailure::Allocation)), "no collection escapes");
        assert_eq!(
            test_support::calls().len(),
            1,
            "the collection reservation reached the fault seam"
        );
    }
}
