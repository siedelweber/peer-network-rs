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

/// A checked flat sequence borrowed from typed storage or canonical bytes.
#[derive(Clone, Copy, Debug)]
pub struct Sequence<'a, const N: usize> {
    typed: Option<&'a [[u8; N]]>,
    body: Option<ItemCursor<'a>>,
    count: usize,
}

/// Sequential words of one checked flat sequence.
#[derive(Debug)]
pub struct SequenceWords<'a, const N: usize> {
    source: SequenceWordSource<'a, N>,
}

#[derive(Debug)]
enum SequenceWordSource<'a, const N: usize> {
    Typed(std::slice::Iter<'a, [u8; N]>),
    Encoded(pn_cbor_serde::decode::view::ChildCursors<'a>),
}

impl<'a, const N: usize> Iterator for SequenceWords<'a, N> {
    type Item = &'a [u8; N];

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.source {
            SequenceWordSource::Typed(words) => words.next(),
            SequenceWordSource::Encoded(words) => words.next().map(|item| {
                let item = item.unwrap_or_else(|_| unreachable!("checked sequence child"));
                item.payload()
                    .unwrap_or_else(|_| unreachable!("checked sequence payload"))
                    .try_into()
                    .unwrap_or_else(|_| unreachable!("checked sequence word width"))
            }),
        }
    }
}

impl<const N: usize> Sequence<'_, N> {
    /// Number of checked words.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Whether the checked sequence is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }
}

impl<'a, const N: usize> Sequence<'a, N> {
    /// Iterate over the already checked words in encoded order.
    #[must_use]
    pub fn words(self) -> SequenceWords<'a, N> {
        if let Some(words) = self.typed {
            SequenceWords {
                source: SequenceWordSource::Typed(words.iter()),
            }
        } else {
            SequenceWords {
                source: SequenceWordSource::Encoded(children(
                    self.body.unwrap_or_else(|| unreachable!("checked sequence source")),
                )),
            }
        }
    }
}

fn sequence_work<const N: usize>(count: usize) -> Result<usize, ResourceFailure> {
    let order = count
        .saturating_sub(1)
        .checked_mul(N.checked_add(1).ok_or(ResourceFailure::Representation)?)
        .ok_or(ResourceFailure::Representation)?;
    count.checked_add(order).ok_or(ResourceFailure::Representation)
}

/// Check a typed flat sequence without changing its order or capacity.
///
/// # Errors
/// Returns an indexed constraint or resource refusal.
#[doc(hidden)]
pub fn checked_sequence<'a, const N: usize>(
    words: &'a [[u8; N]],
    nonempty: bool,
    field: usize,
    work: &mut PredicateWork,
) -> Result<Sequence<'a, N>, RowCheckError> {
    work.admit_item_depth(3).map_err(RowCheckError::Resource)?;
    work.charge_field(sequence_work::<N>(words.len()).map_err(RowCheckError::Resource)?)
        .map_err(RowCheckError::Resource)?;
    if nonempty && words.is_empty() {
        return Err(row_error(field, 0, None, 0, ShapeKind::Empty));
    }
    for (index, pair) in words.windows(2).enumerate() {
        if pair[0] >= pair[1] {
            return Err(RowCheckError::Fields(FieldError::Rows(RowCause {
                field,
                row: index + 1,
                cell: Some(0),
                offset: None,
                kind: ShapeKind::Order,
            })));
        }
    }
    Ok(Sequence {
        typed: Some(words),
        body: None,
        count: words.len(),
    })
}

/// Check a canonical flat array's width and adjacent payload order.
///
/// # Errors
/// Returns the first indexed shape, constraint or resource refusal.
#[doc(hidden)]
pub fn borrowed_sequence<'a, const N: usize>(
    body: ItemCursor<'a>,
    nonempty: bool,
    field: usize,
    work: &mut PredicateWork,
) -> Result<Sequence<'a, N>, RowCheckError> {
    let body_head = head(body);
    if body_head.major != 4 {
        return Err(RowCheckError::Fields(FieldError::Shape(ShapeCause {
            field: Some(field),
            offset: Some(body.range().0),
            kind: ShapeKind::Type,
        })));
    }
    let count = usize::try_from(body_head.argument).map_err(|_| RowCheckError::Resource(ResourceFailure::Representation))?;
    let charge = extent(body)
        .checked_add(sequence_work::<N>(count).map_err(RowCheckError::Resource)?)
        .ok_or(RowCheckError::Resource(ResourceFailure::Representation))?;
    work.admit_item_depth(3).map_err(RowCheckError::Resource)?;
    work.charge_field(charge).map_err(RowCheckError::Resource)?;
    if nonempty && count == 0 {
        return Err(row_error(field, 0, None, body.range().0, ShapeKind::Empty));
    }
    let mut previous: Option<&[u8]> = None;
    for (index, item) in children(body).enumerate() {
        let item = item.unwrap_or_else(|_| unreachable!("validated sequence child"));
        if head(item).major != 2 {
            return Err(row_error(field, index, Some(0), item.range().0, ShapeKind::Type));
        }
        let payload = item
            .payload()
            .unwrap_or_else(|_| unreachable!("validated sequence byte payload"));
        if payload.len() != N {
            return Err(row_error(field, index, Some(0), item.range().0, ShapeKind::ByteWidth));
        }
        if previous.is_some_and(|prior| prior >= payload) {
            return Err(row_error(field, index, Some(0), item.range().0, ShapeKind::Order));
        }
        previous = Some(payload);
    }
    Ok(Sequence {
        typed: None,
        body: Some(body),
        count,
    })
}

/// Reserve once and copy the checked flat words after patch selection.
///
/// # Errors
/// Returns an allocation or actual-capacity refusal.
#[doc(hidden)]
pub fn materialize_sequence<const N: usize>(
    candidate: Sequence<'_, N>,
    ledger: &mut AllocationLedger,
    base_typed: usize,
    typed_limit: usize,
) -> Result<Vec<[u8; N]>, ResourceFailure> {
    let requested = candidate
        .count
        .checked_mul(std::mem::size_of::<[u8; N]>())
        .ok_or(ResourceFailure::Representation)?;
    if base_typed.checked_add(requested).ok_or(ResourceFailure::Representation)? > typed_limit {
        return Err(ResourceFailure::Limit);
    }
    let mut output = Vec::new();
    ledger.reserve(&mut output, candidate.count)?;
    let retained = output
        .capacity()
        .checked_mul(std::mem::size_of::<[u8; N]>())
        .ok_or(ResourceFailure::Representation)?;
    if base_typed.checked_add(retained).ok_or(ResourceFailure::Representation)? > typed_limit {
        return Err(ResourceFailure::Limit);
    }
    if let Some(words) = candidate.typed {
        output.extend_from_slice(words);
    } else if let Some(body) = candidate.body {
        for item in children(body) {
            let item = item.unwrap_or_else(|_| unreachable!("checked sequence child"));
            let payload = item.payload().unwrap_or_else(|_| unreachable!("checked sequence payload"));
            output.push(payload.try_into().unwrap_or_else(|_| unreachable!("checked sequence width")));
        }
    }
    Ok(output)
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
mod sequence_tests {
    use super::*;
    use pn_cbor_serde::decode::{CanonicalUsage, view::validate_view};
    use pn_cbor_serde::test_support;

    /// ´test:unit:sequence-allocation-refusal´
    #[test]
    fn sequence_allocation_refusal() {
        let bytes = [0x81, 0x41, 1];
        let mut usage = CanonicalUsage::default();
        let view = validate_view(&bytes, 4096, &mut usage).expect("canonical one-word sequence");
        let mut work = PredicateWork::new(16, 3);
        let candidate = borrowed_sequence::<1>(view.root().expect("root"), false, 0, &mut work).expect("checked sequence");
        let mut ledger = AllocationLedger::new(4096);
        test_support::clear();
        test_support::fail_next();
        let result = materialize_sequence(candidate, &mut ledger, 0, 4096);
        assert!(matches!(result, Err(ResourceFailure::Allocation)), "no sequence escapes");
        assert_eq!(
            test_support::calls().len(),
            1,
            "the sequence reservation reached the fault seam"
        );
    }

    /// ´test:unit:borrowed-words-and-order´
    #[test]
    fn borrowed_words_and_order() {
        let bytes = [0x82, 0x41, 1, 0x41, 2];
        let mut usage = CanonicalUsage::default();
        let view = validate_view(&bytes, 4096, &mut usage).expect("canonical array");
        let root = view.root().expect("root");
        let mut work = PredicateWork::new(100, 3);
        let sequence = borrowed_sequence::<1>(root, true, 0, &mut work).expect("checked sequence");
        assert_eq!(sequence.len(), 2);
        assert_eq!(sequence.words().copied().collect::<Vec<_>>(), vec![[1], [2]]);
        let mut work = PredicateWork::new(8, 3);
        assert!(
            borrowed_sequence::<1>(root, true, 0, &mut work).is_err(),
            "extent plus visits and adjacent work is precharged"
        );
        let mut work = PredicateWork::new(9, 3);
        assert!(borrowed_sequence::<1>(root, true, 0, &mut work).is_ok());
    }

    /// ´test:unit:zero-width-and-empty´
    #[test]
    fn zero_width_and_empty() {
        let mut work = PredicateWork::new(10, 3);
        assert!(checked_sequence::<0>(&[[]], true, 0, &mut work).is_ok());
        let mut work = PredicateWork::new(10, 3);
        assert!(matches!(
            checked_sequence::<0>(&[[], []], true, 0, &mut work),
            Err(RowCheckError::Fields(FieldError::Rows(RowCause {
                kind: ShapeKind::Order,
                ..
            })))
        ));
        let mut work = PredicateWork::new(0, 3);
        assert!(checked_sequence::<0>(&[], false, 0, &mut work).is_ok());
    }

    /// ´test:unit:sequence-validation-work-overflow´
    #[test]
    fn sequence_validation_work_overflow() {
        const TOO_MANY: usize = usize::MAX / 2 + 2;
        let words: &[[u8; 0]] = &[[0; 0]; TOO_MANY];
        let mut work = PredicateWork::new(usize::MAX, 3);
        assert!(matches!(
            checked_sequence::<0>(words, false, 0, &mut work),
            Err(RowCheckError::Resource(ResourceFailure::Representation))
        ));
    }

    /// ´test:unit:linear-work-and-reservation´
    #[test]
    fn linear_work_and_reservation() {
        for count in [1_usize, 24, 256, 1024] {
            let words = (0..count)
                .map(|index| u16::try_from(index).expect("index").to_be_bytes())
                .collect::<Vec<_>>();
            let work_needed = count + count.saturating_sub(1) * 3;
            let mut at = PredicateWork::new(work_needed, 3);
            assert!(checked_sequence::<2>(&words, false, 0, &mut at).is_ok());
            let mut below = PredicateWork::new(work_needed - 1, 3);
            assert!(matches!(
                checked_sequence::<2>(&words, false, 0, &mut below),
                Err(RowCheckError::Resource(ResourceFailure::Limit))
            ));
        }
        let bytes = [0x82, 0x41, 1, 0x41, 2];
        let mut usage = CanonicalUsage::default();
        let view = validate_view(&bytes, 4096, &mut usage).expect("canonical array");
        let mut work = PredicateWork::new(9, 3);
        let candidate = borrowed_sequence::<1>(view.root().expect("root"), false, 0, &mut work).expect("checked sequence");
        let mut insufficient = AllocationLedger::new(1);
        assert!(matches!(
            materialize_sequence(candidate, &mut insufficient, 0, 2),
            Err(ResourceFailure::Limit)
        ));
        let mut enough = AllocationLedger::new(2);
        test_support::clear();
        assert!(matches!(
            materialize_sequence(candidate, &mut enough, 0, 1),
            Err(ResourceFailure::Limit)
        ));
        assert!(test_support::calls().is_empty(), "typed precheck precedes reservation");
        let output = materialize_sequence(candidate, &mut enough, 0, 2).expect("exact reservation");
        assert_eq!(output, vec![[1], [2]]);
        assert!(output.capacity() <= 2);
    }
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
