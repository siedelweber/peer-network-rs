//! Bounded membership over a validated byte cursor.
//! The syntax is checked before membership so unsupported definitions never
//! become a negative verdict about an input.

use std::collections::{HashMap, HashSet};

use super::{
    FiniteArrayWalk, FiniteAtom, FiniteMapAccess, finite_array_walk, finite_byte_length, finite_byte_map_member, finite_literal,
    finite_map_walk, finite_primitive, finite_range,
};
use super::{PreparedTheory, control};
use crate::internal::budget::{AllocationLedger, ResourceFailure};
use crate::internal::limits::{EvalLimits, EvalUsage};
use pn_cbor_serde::DecodeError;
use pn_cbor_serde::decode::view::{ChildCursors, ItemCursor, ValidatedView};
use pn_cddl_serde::ast::{
    Group, GroupEntryKind, MemberKeyKind, OccurKind, Operator, RuleBody, Type, Type1, Type2, Type2Kind, ValueKind,
};
use pn_cddl_serde::resolve::{ResolvedRule, RuleTable};

/// A definition outside the deliberately finite structural profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefinitionFailure {
    Unsupported { offset: usize },
    Cyclic { offset: usize },
    MissingRoot,
}

/// The first structural cause, with a bounded path of array positions or map keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeCause {
    pub depth: usize,
    pub rule_offset: usize,
    pub byte_offset: Option<usize>,
    pub kind: ShapeKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Type,
    Count,
    MissingKey,
    UnknownKey,
    Literal,
    Range,
    ByteWidth,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShapeFailure {
    Cause(ShapeCause),
    Resource(ResourceFailure),
    Work,
    Decoder,
}

/// A checked subset of a held theory, without a second parsed theory.
#[derive(Debug)]
pub struct BorrowedTheory<'t> {
    theory: &'t PreparedTheory,
    maximum_depth: usize,
}

/// Storage for the path used by membership, reserved before the input is read.
#[derive(Debug)]
pub struct EvalWorkspace {
    path: Vec<u64>,
    first_path: Vec<u64>,
    first_kind: Option<ShapeKind>,
    first_rule_offset: usize,
    first_byte_offset: Option<usize>,
    rule_offset: usize,
    byte_offset: Option<usize>,
    capacity: usize,
    allocation_calls: usize,
    allocation_bytes: usize,
}

impl EvalWorkspace {
    pub fn reserve(theory: &BorrowedTheory<'_>, ledger: &mut AllocationLedger) -> Result<Self, ResourceFailure> {
        let mut path = Vec::new();
        let mut first_path = Vec::new();
        let before_calls = ledger.usage().allocation_calls;
        let before_bytes = ledger.usage().allocation_bytes;
        ledger.reserve(&mut path, theory.maximum_depth)?;
        ledger.reserve(&mut first_path, theory.maximum_depth)?;
        Ok(Self {
            path,
            first_path,
            first_kind: None,
            first_rule_offset: 0,
            first_byte_offset: None,
            rule_offset: 0,
            byte_offset: None,
            capacity: theory.maximum_depth,
            allocation_calls: ledger.usage().allocation_calls - before_calls,
            allocation_bytes: ledger.usage().allocation_bytes - before_bytes,
        })
    }

    fn enter(&mut self, part: u64) -> Result<(), ResourceFailure> {
        if self.path.len() >= self.capacity || self.path.len() >= self.path.capacity() {
            return Err(ResourceFailure::Limit);
        }
        self.path.push(part);
        Ok(())
    }

    fn leave(&mut self) {
        self.path.pop();
    }

    fn cause(&mut self, kind: ShapeKind) -> ShapeFailure {
        if self.first_kind.is_none() && self.first_path.capacity() >= self.path.len() {
            self.first_path.extend_from_slice(&self.path);
            self.first_kind = Some(kind);
            self.first_rule_offset = self.rule_offset;
            self.first_byte_offset = self.byte_offset;
        }
        ShapeFailure::Cause(ShapeCause {
            depth: self.path.len(),
            rule_offset: self.rule_offset,
            byte_offset: self.byte_offset,
            kind,
        })
    }

    fn finish(&mut self, failure: ShapeFailure) -> ShapeFailure {
        match failure {
            ShapeFailure::Cause(mut cause) => {
                cause.depth = self.first_path.len();
                cause.kind = self.first_kind.take().unwrap_or(cause.kind);
                cause.rule_offset = self.first_rule_offset;
                cause.byte_offset = self.first_byte_offset;
                ShapeFailure::Cause(cause)
            }
            other => other,
        }
    }

    /// The first mismatch path, retained until the next evaluation.
    // Justified: only the private membership tests inspect the path until a document family's reader retains its workspace.
    #[allow(dead_code)]
    #[must_use]
    pub fn cause_path(&self) -> &[u64] {
        &self.first_path
    }
}

pub fn prepare_borrowed(theory: &PreparedTheory) -> Result<BorrowedTheory<'_>, DefinitionFailure> {
    let root = super::root_map(theory.ast()).ok_or(DefinitionFailure::MissingRoot)?;
    let mut rules = HashMap::new();
    let depth = check_group(root, theory.rules(), &mut rules, true)?;
    Ok(BorrowedTheory {
        theory,
        maximum_depth: depth.max(1),
    })
}

fn check_group(
    group: &Group,
    table: &RuleTable,
    rules: &mut HashMap<String, Option<usize>>,
    keyed: bool,
) -> Result<usize, DefinitionFailure> {
    let [choice] = group.choices.as_slice() else {
        return Err(DefinitionFailure::Unsupported {
            offset: group.span.start,
        });
    };
    if keyed && let Some((key, value)) = finite_byte_map_member(group, table) {
        return Ok(2 + check_choice(key, table, rules)?.max(check_type(value, table, rules)?));
    }
    let mut maximum = 0;
    let mut keys = HashSet::new();
    for entry in &choice.entries {
        let GroupEntryKind::Member { key, value } = &entry.kind else {
            return Err(DefinitionFailure::Unsupported {
                offset: entry.span.start,
            });
        };
        if keyed && key.is_none() || !keyed && key.is_some() {
            return Err(DefinitionFailure::Unsupported {
                offset: entry.span.start,
            });
        }
        if let Some(key) = key {
            let MemberKeyKind::Type { key, .. } = &key.kind else {
                return Err(DefinitionFailure::Unsupported { offset: key.span.start });
            };
            let Some(number) = unsigned_literal(&key.target) else {
                return Err(DefinitionFailure::Unsupported { offset: key.span.start });
            };
            if key.operation.is_some() {
                return Err(DefinitionFailure::Unsupported { offset: key.span.start });
            }
            if !keys.insert(number) {
                return Err(DefinitionFailure::Unsupported { offset: key.span.start });
            }
            if !matches!(
                entry.occur.as_ref().map(|occur| &occur.kind),
                None | Some(OccurKind::Optional)
            ) {
                return Err(DefinitionFailure::Unsupported {
                    offset: entry.span.start,
                });
            }
        } else if entry.occur.is_some() && choice.entries.len() != 1 {
            // The borrowed mode admits the one-entry repeated array, whose
            // greedy walk is shared with the owned mode below.
            return Err(DefinitionFailure::Unsupported {
                offset: entry.span.start,
            });
        }
        maximum = maximum.max(1 + check_type(value, table, rules)?);
    }
    Ok(maximum)
}

fn check_type(ty: &Type, table: &RuleTable, rules: &mut HashMap<String, Option<usize>>) -> Result<usize, DefinitionFailure> {
    let mut maximum = 0;
    if ty.choices.len() > 1 {
        let mut tags = HashSet::new();
        for choice in &ty.choices {
            let Type2Kind::Array(group) = &choice.target.kind else {
                return Err(DefinitionFailure::Unsupported {
                    offset: choice.span.start,
                });
            };
            if choice.operation.is_some() {
                return Err(DefinitionFailure::Unsupported {
                    offset: choice.span.start,
                });
            }
            let Some(tag) = enum_tuple_tag(group) else {
                return Err(DefinitionFailure::Unsupported {
                    offset: choice.span.start,
                });
            };
            if !tags.insert(tag) {
                return Err(DefinitionFailure::Unsupported {
                    offset: choice.span.start,
                });
            }
        }
    }
    for choice in &ty.choices {
        maximum = maximum.max(check_choice(choice, table, rules)?);
    }
    Ok(maximum)
}

fn enum_tuple_tag(group: &Group) -> Option<u64> {
    let [choice] = group.choices.as_slice() else { return None };
    let GroupEntryKind::Member { key: None, value } = &choice.entries.first()?.kind else {
        return None;
    };
    let [only] = value.choices.as_slice() else { return None };
    (only.operation.is_none()).then(|| unsigned_literal(&only.target)).flatten()
}

fn check_choice(ty: &Type1, table: &RuleTable, rules: &mut HashMap<String, Option<usize>>) -> Result<usize, DefinitionFailure> {
    if let Some(operation) = &ty.operation {
        let admissible = match &operation.operator {
            Operator::RangeInclusive | Operator::RangeExclusive => {
                unsigned_literal(&ty.target).is_some() && unsigned_literal(&operation.operand).is_some()
            }
            Operator::Control(name) if name.text == "size" => {
                matches!(&ty.target.kind, Type2Kind::Typename { name, args: None } if name.text == "bstr" || name.text == "tstr")
                    && size_bounds(&operation.operand).is_some()
            }
            Operator::Control(_) => false,
        };
        return admissible
            .then_some(0)
            .ok_or(DefinitionFailure::Unsupported { offset: ty.span.start });
    }
    match &ty.target.kind {
        Type2Kind::Value(value) => match &value.kind {
            ValueKind::Number(number) if matches!(control::number_literal(number), Some(control::Num::Int(n)) if n >= 0) => Ok(0),
            ValueKind::Text(raw) if !raw.contains('\\') => Ok(0),
            _ => Err(DefinitionFailure::Unsupported { offset: ty.span.start }),
        },
        Type2Kind::Typename { name, args: None } => {
            if table.get(&name.text).is_some_and(ResolvedRule::is_from_prelude)
                && matches!(name.text.as_str(), "uint" | "bool" | "bstr" | "tstr")
            {
                return Ok(0);
            }
            let rule = table
                .get(&name.text)
                .ok_or(DefinitionFailure::Unsupported { offset: name.span.start })?;
            if rule.is_from_prelude() {
                return Err(DefinitionFailure::Unsupported { offset: name.span.start });
            }
            let RuleBody::Type(inner) = rule.body() else {
                return Err(DefinitionFailure::Unsupported { offset: name.span.start });
            };
            if let Some(cached) = rules.get(name.text.as_str()) {
                return cached.ok_or(DefinitionFailure::Cyclic { offset: name.span.start });
            }
            rules.insert(name.text.clone(), None);
            let depth = check_type(inner, table, rules)?;
            rules.insert(name.text.clone(), Some(depth));
            Ok(depth)
        }
        Type2Kind::Parenthesized(inner) => check_type(inner, table, rules),
        Type2Kind::Array(group) => Ok(1 + check_group(group, table, rules, false)?),
        Type2Kind::Map(group) => Ok(1 + check_group(group, table, rules, true)?),
        _ => Err(DefinitionFailure::Unsupported { offset: ty.span.start }),
    }
}

pub(crate) fn unsigned_literal(ty: &Type2) -> Option<u64> {
    let Type2Kind::Value(value) = &ty.kind else { return None };
    let ValueKind::Number(number) = &value.kind else { return None };
    let Some(control::Num::Int(number)) = control::number_literal(number) else {
        return None;
    };
    u64::try_from(number).ok()
}

/// A finite size control names an exact width or an inclusive range.
pub(crate) fn size_bounds(operand: &Type2) -> Option<(u64, u64)> {
    if let Some(width) = unsigned_literal(operand) {
        return Some((width, width));
    }
    let Type2Kind::Parenthesized(inner) = &operand.kind else {
        return None;
    };
    let [only] = inner.choices.as_slice() else { return None };
    let operation = only.operation.as_ref()?;
    if !matches!(operation.operator, Operator::RangeInclusive) {
        return None;
    }
    let low = unsigned_literal(&only.target)?;
    let high = unsigned_literal(&operation.operand)?;
    (low <= high).then_some((low, high))
}

#[derive(Clone, Copy)]
enum NodeKind<'a> {
    Unsigned(u64),
    Bool,
    Bytes(&'a [u8]),
    Text(&'a str),
    Array(usize),
    Map(usize),
    Other,
}

impl<'a> From<NodeKind<'a>> for FiniteAtom<'a> {
    fn from(kind: NodeKind<'a>) -> Self {
        match kind {
            NodeKind::Unsigned(number) => Self::Unsigned(number),
            NodeKind::Bool => Self::Bool,
            NodeKind::Bytes(bytes) => Self::Bytes(bytes),
            NodeKind::Text(text) => Self::Text(text),
            NodeKind::Array(_) | NodeKind::Map(_) | NodeKind::Other => Self::Other,
        }
    }
}

trait Node<'a>: Copy {
    type Children: Iterator<Item = Result<Self, DecodeError>>;
    fn kind(self) -> Result<NodeKind<'a>, DecodeError>;
    fn child(self, index: usize) -> Result<Option<(Self, usize)>, DecodeError>;
    fn children(self) -> Result<Self::Children, DecodeError>;
    fn extent(self) -> usize;
    fn is_text(self) -> Result<bool, DecodeError>;
    fn byte_offset(self) -> Option<usize>;
}

#[cfg(test)]
thread_local! {
    static CURSOR_CALLS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

impl<'a> Node<'a> for ItemCursor<'a> {
    type Children = ChildCursors<'a>;

    fn extent(self) -> usize {
        self.range().1 - self.range().0
    }

    fn is_text(self) -> Result<bool, DecodeError> {
        Ok(self.head()?.major == 3)
    }

    fn children(self) -> Result<Self::Children, DecodeError> {
        #[cfg(test)]
        CURSOR_CALLS.with(|calls| {
            let (children, indexed) = calls.get();
            calls.set((children + 1, indexed));
        });
        self.children()
    }

    fn byte_offset(self) -> Option<usize> {
        Some(self.range().0)
    }

    fn kind(self) -> Result<NodeKind<'a>, DecodeError> {
        let head = self.head()?;
        Ok(match (head.major, head.additional) {
            (0, _) => NodeKind::Unsigned(head.argument),
            (2, _) => NodeKind::Bytes(self.payload()?),
            (3, _) => NodeKind::Text(
                std::str::from_utf8(self.payload()?).map_err(|_| DecodeError::IllFormed { offset: self.range().0 })?,
            ),
            (4, _) => {
                NodeKind::Array(usize::try_from(head.argument).map_err(|_| DecodeError::IllFormed { offset: self.range().0 })?)
            }
            (5, _) => {
                NodeKind::Map(usize::try_from(head.argument).map_err(|_| DecodeError::IllFormed { offset: self.range().0 })?)
            }
            (7, 20 | 21) => NodeKind::Bool,
            _ => NodeKind::Other,
        })
    }

    fn child(self, index: usize) -> Result<Option<(Self, usize)>, DecodeError> {
        #[cfg(test)]
        CURSOR_CALLS.with(|calls| {
            let (children, indexed) = calls.get();
            calls.set((children, indexed + 1));
        });
        self.child_at(index)
    }
}

struct Matcher<'w> {
    workspace: &'w mut EvalWorkspace,
    limits: EvalLimits,
    usage: &'w mut EvalUsage,
}

struct BorrowedFiniteMap<'m, 'w, 'n, N: Node<'n>> {
    matcher: &'m mut Matcher<'w>,
    node: N,
    table: &'m RuleTable,
    key_offset: Option<usize>,
    lifetime: std::marker::PhantomData<&'n ()>,
}

impl<'t, 'n, N: Node<'n>> FiniteMapAccess<'t> for BorrowedFiniteMap<'_, '_, 'n, N> {
    type Error = ShapeFailure;

    fn key(&mut self, index: usize) -> Result<Option<u64>, Self::Error> {
        let position = index.checked_mul(2).ok_or(ShapeFailure::Work)?;
        let child = self
            .matcher
            .child(self.node, position)?
            .ok_or_else(|| self.matcher.workspace.cause(ShapeKind::Count))?;
        self.key_offset = child.byte_offset();
        match self.matcher.kind(child)? {
            NodeKind::Unsigned(number) => Ok(Some(number)),
            _ => Ok(None),
        }
    }

    fn value(&mut self, index: usize, key: u64, ty: &'t Type) -> Result<(), Self::Error> {
        let position = index
            .checked_mul(2)
            .and_then(|index| index.checked_add(1))
            .ok_or(ShapeFailure::Work)?;
        let child = self
            .matcher
            .child(self.node, position)?
            .ok_or_else(|| self.matcher.workspace.cause(ShapeKind::Count))?;
        self.matcher.workspace.enter(key).map_err(ShapeFailure::Resource)?;
        let result = self.matcher.matches(child, ty, self.table);
        self.matcher.workspace.leave();
        result
    }

    fn missing(&mut self, key: u64, _: &'t Type) -> Result<(), Self::Error> {
        self.matcher.workspace.byte_offset = self.node.byte_offset();
        self.matcher.workspace.enter(key).map_err(ShapeFailure::Resource)?;
        let cause = self.matcher.workspace.cause(ShapeKind::MissingKey);
        self.matcher.workspace.leave();
        Err(cause)
    }

    fn unknown(&mut self, _: usize, key: Option<u64>) -> Result<(), Self::Error> {
        let Some(key) = key else {
            return Err(self.matcher.workspace.cause(ShapeKind::Type));
        };
        self.matcher.workspace.byte_offset = self.key_offset;
        self.matcher.workspace.enter(key).map_err(ShapeFailure::Resource)?;
        let cause = self.matcher.workspace.cause(ShapeKind::UnknownKey);
        self.matcher.workspace.leave();
        Err(cause)
    }

    fn checked_entry(&mut self) -> Result<(), Self::Error> {
        self.matcher.tick(1)
    }
}

impl Matcher<'_> {
    fn tick(&mut self, amount: usize) -> Result<(), ShapeFailure> {
        self.usage.work = self.usage.work.checked_add(amount).ok_or(ShapeFailure::Work)?;
        if self.usage.work > self.limits.work {
            return Err(ShapeFailure::Work);
        }
        Ok(())
    }

    fn child<'a, N: Node<'a>>(&mut self, node: N, index: usize) -> Result<Option<N>, ShapeFailure> {
        self.tick(node.extent())?;
        let child = node.child(index).map_err(|_| ShapeFailure::Decoder)?;
        Ok(child.map(|(node, _)| node))
    }

    fn kind<'a, N: Node<'a>>(&mut self, node: N) -> Result<NodeKind<'a>, ShapeFailure> {
        if node.is_text().map_err(|_| ShapeFailure::Decoder)? {
            self.tick(node.extent())?;
        }
        node.kind().map_err(|_| ShapeFailure::Decoder)
    }

    fn matches<'a, N: Node<'a>>(&mut self, node: N, ty: &Type, table: &RuleTable) -> Result<(), ShapeFailure> {
        self.workspace.rule_offset = ty.span.start;
        self.workspace.byte_offset = node.byte_offset();
        self.tick(1)?;
        let had_cause = self.workspace.first_kind.is_some();
        let mut first = None;
        for choice in &ty.choices {
            match self.choice(node, choice, table) {
                Ok(()) => {
                    if !had_cause {
                        self.workspace.first_kind = None;
                        self.workspace.first_path.clear();
                        self.workspace.first_byte_offset = None;
                    }
                    return Ok(());
                }
                Err(ShapeFailure::Cause(cause)) => {
                    if first.is_none() {
                        first = Some(ShapeFailure::Cause(cause));
                    }
                }
                Err(other) => return Err(other),
            }
        }
        Err(first.unwrap_or_else(|| self.workspace.cause(ShapeKind::Type)))
    }

    fn choice<'a, N: Node<'a>>(&mut self, node: N, ty: &Type1, table: &RuleTable) -> Result<(), ShapeFailure> {
        self.workspace.rule_offset = ty.span.start;
        self.workspace.byte_offset = node.byte_offset();
        if let Some(operation) = &ty.operation {
            let kind = self.kind(node)?;
            return match &operation.operator {
                Operator::RangeInclusive | Operator::RangeExclusive => {
                    let NodeKind::Unsigned(value) = kind else {
                        return Err(self.workspace.cause(ShapeKind::Type));
                    };
                    let (Some(low), Some(high)) = (unsigned_literal(&ty.target), unsigned_literal(&operation.operand)) else {
                        return Err(self.workspace.cause(ShapeKind::Type));
                    };
                    let admitted = finite_range(
                        FiniteAtom::Unsigned(value),
                        low,
                        high,
                        matches!(operation.operator, Operator::RangeInclusive),
                    );
                    admitted.then_some(()).ok_or_else(|| self.workspace.cause(ShapeKind::Range))
                }
                Operator::Control(name) if name.text == "size" => {
                    self.type2(node, &ty.target, table)?;
                    let (Some(length), Some((low, high))) = (finite_byte_length(kind.into()), size_bounds(&operation.operand))
                    else {
                        return Err(self.workspace.cause(ShapeKind::Type));
                    };
                    finite_range(FiniteAtom::Unsigned(length), low, high, true)
                        .then_some(())
                        .ok_or_else(|| self.workspace.cause(ShapeKind::ByteWidth))
                }
                Operator::Control(_) => Err(self.workspace.cause(ShapeKind::Type)),
            };
        }
        self.type2(node, &ty.target, table)
    }

    fn type2<'a, N: Node<'a>>(&mut self, node: N, ty: &Type2, table: &RuleTable) -> Result<(), ShapeFailure> {
        self.workspace.rule_offset = ty.span.start;
        self.workspace.byte_offset = node.byte_offset();
        let kind = self.kind(node)?;
        match &ty.kind {
            Type2Kind::Value(value) => {
                let admitted = finite_literal(value, kind.into()).unwrap_or(false);
                admitted.then_some(()).ok_or_else(|| self.workspace.cause(ShapeKind::Literal))
            }
            // Agrees with the owned rule reference only because preparation admits own,
            // non-generic, type-bodied, acyclic rules; widen both together.
            Type2Kind::Typename { name, args: None } => {
                if table.get(&name.text).is_some_and(ResolvedRule::is_from_prelude)
                    && let Some(matches) = finite_primitive(&name.text, kind.into())
                {
                    return matches.then_some(()).ok_or_else(|| self.workspace.cause(ShapeKind::Type));
                }
                let rule = table.get(&name.text).ok_or_else(|| self.workspace.cause(ShapeKind::Type))?;
                let RuleBody::Type(inner) = rule.body() else {
                    return Err(self.workspace.cause(ShapeKind::Type));
                };
                self.matches(node, inner, table)
            }
            Type2Kind::Parenthesized(inner) => self.matches(node, inner, table),
            Type2Kind::Array(group) => {
                let NodeKind::Array(length) = kind else {
                    return Err(self.workspace.cause(ShapeKind::Type));
                };
                self.array(node, length, group, table)
            }
            Type2Kind::Map(group) => {
                let NodeKind::Map(length) = kind else {
                    return Err(self.workspace.cause(ShapeKind::Type));
                };
                self.map(node, length, group, table)
            }
            _ => Err(self.workspace.cause(ShapeKind::Type)),
        }
    }

    fn array<'a, N: Node<'a>>(&mut self, node: N, length: usize, group: &Group, table: &RuleTable) -> Result<(), ShapeFailure> {
        self.workspace.rule_offset = group.span.start;
        self.workspace.byte_offset = node.byte_offset();
        self.tick(node.extent())?;
        let mut children = node.children().map_err(|_| ShapeFailure::Decoder)?;
        match finite_array_walk(group, length, |index, value| {
            let child = children
                .next()
                .ok_or_else(|| self.workspace.cause(ShapeKind::Count))?
                .map_err(|_| ShapeFailure::Decoder)?;
            self.workspace
                .enter(u64::try_from(index).map_err(|_| ShapeFailure::Work)?)
                .map_err(ShapeFailure::Resource)?;
            let result = self.matches(child, value, table);
            self.workspace.leave();
            result
        }) {
            FiniteArrayWalk::Holds => Ok(()),
            FiniteArrayWalk::Count => Err(self.workspace.cause(ShapeKind::Count)),
            FiniteArrayWalk::Unsupported => Err(self.workspace.cause(ShapeKind::Type)),
            FiniteArrayWalk::Failed(failure) => Err(failure),
        }
    }

    fn map<'a, N: Node<'a>>(&mut self, node: N, length: usize, group: &Group, table: &RuleTable) -> Result<(), ShapeFailure> {
        self.workspace.rule_offset = group.span.start;
        self.workspace.byte_offset = node.byte_offset();
        if let Some((key_type, value_type)) = finite_byte_map_member(group, table) {
            self.tick(node.extent())?;
            let mut children = node.children().map_err(|_| ShapeFailure::Decoder)?;
            for index in 0..length {
                self.tick(1)?;
                self.workspace
                    .enter(u64::try_from(index).map_err(|_| ShapeFailure::Work)?)
                    .map_err(ShapeFailure::Resource)?;
                for cell in 0..2 {
                    self.tick(1)?;
                    let child = children
                        .next()
                        .ok_or_else(|| self.workspace.cause(ShapeKind::Count))?
                        .map_err(|_| ShapeFailure::Decoder)?;
                    self.workspace.enter(cell).map_err(ShapeFailure::Resource)?;
                    let result = if cell == 0 {
                        self.choice(child, key_type, table)
                    } else {
                        self.matches(child, value_type, table)
                    };
                    self.workspace.leave();
                    if let Err(failure) = result {
                        self.workspace.leave();
                        return Err(failure);
                    }
                }
                self.workspace.leave();
            }
            return Ok(());
        }
        let mut access = BorrowedFiniteMap {
            matcher: self,
            node,
            table,
            key_offset: None,
            lifetime: std::marker::PhantomData,
        };
        finite_map_walk(group, length, &mut access).ok_or_else(|| access.matcher.workspace.cause(ShapeKind::Type))?
    }
}

pub fn satisfies_view(
    theory: &BorrowedTheory<'_>,
    value: ValidatedView<'_>,
    workspace: &mut EvalWorkspace,
    limits: EvalLimits,
    usage: &mut EvalUsage,
) -> Result<(), ShapeFailure> {
    workspace.path.clear();
    workspace.first_path.clear();
    workspace.first_kind = None;
    workspace.first_byte_offset = None;
    if workspace.first_path.capacity() < workspace.capacity {
        return Err(ShapeFailure::Resource(ResourceFailure::Limit));
    }
    usage.allocation_calls = workspace.allocation_calls;
    usage.allocation_bytes = workspace.allocation_bytes;
    usage.work = 0;
    let reserved_bytes = workspace
        .capacity
        .checked_mul(2)
        .and_then(|size| size.checked_mul(std::mem::size_of::<u64>()))
        .ok_or(ShapeFailure::Resource(ResourceFailure::Representation))?;
    if reserved_bytes > limits.scratch_bytes {
        return Err(ShapeFailure::Resource(ResourceFailure::Limit));
    }
    let root = super::root_map(theory.theory.ast()).ok_or_else(|| workspace.cause(ShapeKind::Type))?;
    let mut matcher = Matcher {
        workspace,
        limits,
        usage,
    };
    matcher.tick(value.bytes().len())?;
    let node = value.root().map_err(|_| ShapeFailure::Decoder)?;
    let NodeKind::Map(length) = node.kind().map_err(|_| ShapeFailure::Decoder)? else {
        let failure = matcher.workspace.cause(ShapeKind::Type);
        return Err(matcher.workspace.finish(failure));
    };
    let result = matcher.map(node, length, root, theory.theory.rules());
    result.map_err(|failure| matcher.workspace.finish(failure))
}

#[cfg(test)]
mod tests {
    use super::super::{Evaluation as Satisfaction, PreparedTheory, judge_map, prepare_syntax};
    use super::*;
    use pn_cbor_serde::Value;
    use pn_cbor_serde::decode::CanonicalUsage;
    use std::fmt::Write as _;

    fn prepared_theory(source: &str) -> Result<PreparedTheory, String> {
        let ast = pn_cddl_serde::parse::parse(source).map_err(|error| error.to_string())?;
        let resolved = pn_cddl_serde::resolve::resolve(ast).map_err(|error| error.to_string())?;
        prepare_syntax(resolved).map_err(|error| error.to_string())
    }

    trait Holds {
        fn holds(&self) -> bool;
    }

    impl Holds for Satisfaction {
        fn holds(&self) -> bool {
            matches!(self, Satisfaction::Holds)
        }
    }

    const INPUT: &[u8] = b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x42\xab\xcd";
    const THEORY: &str = "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => word}\nword = bstr .size 2";

    fn run_with_path<'a>(theory: &'a BorrowedTheory<'a>, bytes: &[u8], work: usize) -> (Result<(), ShapeFailure>, Vec<u64>) {
        let mut canonical = CanonicalUsage::default();
        let view = pn_cbor_serde::decode::view::validate_view(bytes, 4096, &mut canonical).expect("canonical fixture");
        let mut ledger = AllocationLedger::new(4096);
        let mut workspace = EvalWorkspace::reserve(theory, &mut ledger).expect("reserved evaluator");
        let mut usage = EvalUsage::default();
        let result = satisfies_view(
            theory,
            view,
            &mut workspace,
            EvalLimits {
                scratch_bytes: 4096,
                work,
            },
            &mut usage,
        );
        (result, workspace.cause_path().to_vec())
    }

    fn run<'a>(theory: &'a BorrowedTheory<'a>, bytes: &[u8], work: usize) -> Result<(), ShapeFailure> {
        run_with_path(theory, bytes, work).0
    }

    const AGREEMENT_CASES: [(&str, &[u8], bool); 16] = [
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => bool}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\xf5",
            true,
        ),
        ("e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => bool}", INPUT, false),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => 1..3}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x02",
            true,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => tstr .size 2}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x62ok",
            true,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => tstr .size 2}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x61o",
            false,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => bstr .size 2}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x62ab",
            false,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => tstr .size 2}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x42ab",
            false,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => 1..3}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x04",
            false,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => [1, uint]}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x82\x01\x07",
            true,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => [1, uint]}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x81\x01",
            false,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => bstr .size 2, ? 3 => bool}",
            b"\xa4\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x42\xab\xcd\x03\xf5",
            true,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => bstr .size 2, ? 3 => bool}",
            INPUT,
            true,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => flag}\nflag = bool",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\xf5",
            true,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => flag}\nflag = bool",
            INPUT,
            false,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => ([1, uint] / [2, tstr])}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x82\x02\x62ok",
            true,
        ),
        (
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => ([1, uint] / [2, tstr])}",
            b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x82\x02\x07",
            false,
        ),
    ];

    /// ´test:unit:borrowed-membership-agrees´
    #[test]
    fn borrowed_membership_agrees() {
        let theory = prepared_theory(THEORY).expect("held syntax");
        let prepared = prepare_borrowed(&theory).expect("finite syntax");
        let document = Value::from_canonical_bytes(INPUT).expect("document");
        assert!(matches!(judge_map(&document, &theory), Satisfaction::Holds));
        assert!(run(&prepared, INPUT, 4096).is_ok());

        let mut wrong = INPUT.to_vec();
        *wrong.last_mut().expect("payload") = 0xce;
        let wrong_document = Value::from_canonical_bytes(&wrong).expect("canonical document");
        assert_eq!(
            judge_map(&wrong_document, &theory).holds(),
            run(&prepared, &wrong, 4096).is_ok()
        );

        for (source, bytes, expected) in AGREEMENT_CASES {
            let theory = prepared_theory(source).expect("held syntax");
            let prepared = prepare_borrowed(&theory).expect("finite subset");
            let document = Value::from_canonical_bytes(bytes).expect("fixture document");
            assert_eq!(run(&prepared, bytes, 4096).is_ok(), expected, "borrowed membership: {source}");
            assert_eq!(judge_map(&document, &theory).holds(), expected, "owned membership: {source}");
        }

        // Shared aliases are prepared once per rule, not once per path through them.
        let mut shared = String::from("e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => a1}\n");
        for index in 1..30 {
            writeln!(shared, "a{index} = [a{}, a{}]", index + 1, index + 1).expect("string write");
        }
        shared.push_str("a30 = uint");
        let shared_theory = prepared_theory(&shared).expect("shared aliases resolve");
        let shared_bytes = b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x00";
        let shared_document = Value::from_canonical_bytes(shared_bytes).expect("canonical fixture");
        assert!(!judge_map(&shared_document, &shared_theory).holds());
        let shared_prepared = prepare_borrowed(&shared_theory).expect("finite shared aliases");
        assert!(run(&shared_prepared, shared_bytes, 4096).is_err());
        let shared_array = b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x82\x00\x00";
        let shared_array_document = Value::from_canonical_bytes(shared_array).expect("canonical fixture");
        assert!(!judge_map(&shared_array_document, &shared_theory).holds());
        assert!(run(&shared_prepared, shared_array, 4096).is_err());
    }

    /// ´test:unit:repeated-array-membership-agrees´
    #[test]
    fn repeated_array_membership_agrees() {
        let body = [
            (b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x80".as_slice(), true),
            (b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x81\x01".as_slice(), true),
            (
                b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x83\x01\x02\x03".as_slice(),
                true,
            ),
            (
                b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x83\x01\xf4\x03".as_slice(),
                false,
            ),
        ];
        let theory = prepared_theory("e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => [* uint]}").expect("repeated theory");
        let prepared = prepare_borrowed(&theory).expect("repeated shape is supported");
        for (bytes, expected) in body {
            let owned = Value::from_canonical_bytes(bytes).expect("canonical fixture");
            assert_eq!(judge_map(&owned, &theory).holds(), expected);
            assert_eq!(run(&prepared, bytes, 4096).is_ok(), expected);
        }
        let bounded = prepared_theory("e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => [1*2 uint]}").expect("bounded theory");
        let prepared_bounded = prepare_borrowed(&bounded).expect("bounded occurrence");
        let three = body[2].0;
        let owned = Value::from_canonical_bytes(three).expect("canonical fixture");
        assert_eq!(
            judge_map(&owned, &bounded).holds(),
            run(&prepared_bounded, three, 4096).is_ok()
        );
        assert!(!judge_map(&owned, &bounded).holds());
        assert!(matches!(
            run(&prepared, body[2].0, 0),
            Err(ShapeFailure::Resource(_) | ShapeFailure::Work)
        ));
    }

    /// ´test:unit:repeated-byte-map-membership-agrees´
    #[test]
    fn repeated_byte_map_membership_agrees() {
        let theory = prepared_theory("e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => body}\nbody = {* key => val}\nkey = bstr .size 1\nval = bstr .size 2")
            .expect("aliased repeated byte map theory");
        let prepared = prepare_borrowed(&theory).expect("repeated byte map is supported");
        let prefix = b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02";
        for (body, expected) in [
            (b"\xa0".as_slice(), true),
            (b"\xa1\x41\x01\x42\x00\x00".as_slice(), true),
            (b"\xa2\x41\x01\x42\x00\x00\x41\x02\x42\x00\x00".as_slice(), true),
            (b"\xa1\x42\x00\x01\x42\x00\x00".as_slice(), false),
            (b"\xa1\x41\x01\x41\x00".as_slice(), false),
        ] {
            let mut bytes = prefix.to_vec();
            bytes.extend_from_slice(body);
            let owned = Value::from_canonical_bytes(&bytes).expect("canonical map fixture");
            assert_eq!(judge_map(&owned, &theory).holds(), expected, "owned {body:?}");
            assert_eq!(run(&prepared, &bytes, 10_000).is_ok(), expected, "borrowed {body:?}");
        }
        for source in [
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => {+ bstr .size 1 => bstr .size 2}}",
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => {* uint => bstr .size 2}}",
        ] {
            let theory = prepared_theory(source).expect("valid unsupported theory");
            assert!(matches!(
                prepare_borrowed(&theory),
                Err(DefinitionFailure::Unsupported { .. })
            ));
        }
    }

    /// ´test:unit:advancing-cursors-after-precharge´
    #[test]
    fn advancing_cursors_after_precharge() {
        let array = prepared_theory("e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => [* uint]}").expect("array theory");
        let array = prepare_borrowed(&array).expect("array preparation");
        let array_bytes = b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x83\x01\x02\x03";
        CURSOR_CALLS.with(|calls| calls.set((0, 0)));
        assert!(matches!(run(&array, array_bytes, 0), Err(ShapeFailure::Work)));
        CURSOR_CALLS.with(|calls| assert_eq!(calls.get(), (0, 0), "no child traversal after root precharge refusal"));
        CURSOR_CALLS.with(|calls| calls.set((0, 0)));
        assert!(run(&array, array_bytes, 10_000).is_ok());
        CURSOR_CALLS.with(|calls| assert_eq!(calls.get().0, 2, "stamp and body each open one advancing iterator"));
        let map = prepared_theory("e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => {* bstr .size 1 => bstr .size 2}}")
            .expect("map theory");
        let map = prepare_borrowed(&map).expect("map preparation");
        let map_bytes = b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\xa2\x41\x01\x42\x00\x00\x41\x02\x42\x00\x00";
        CURSOR_CALLS.with(|calls| calls.set((0, 0)));
        assert!(run(&map, map_bytes, 10_000).is_ok());
        CURSOR_CALLS.with(|calls| assert_eq!(calls.get().0, 2, "stamp and map each open one advancing iterator"));
        for (prepared, bytes) in [(&array, array_bytes.as_slice()), (&map, map_bytes.as_slice())] {
            let mut low = 0;
            let mut high = 10_000;
            while low < high {
                let middle = low + (high - low) / 2;
                CURSOR_CALLS.with(|calls| calls.set((0, 0)));
                let _ = run(prepared, bytes, middle);
                if CURSOR_CALLS.with(|calls| calls.get().0) >= 2 {
                    high = middle;
                } else {
                    low = middle + 1;
                }
            }
            assert!(low > 0);
            CURSOR_CALLS.with(|calls| calls.set((0, 0)));
            assert!(matches!(run(prepared, bytes, low - 1), Err(ShapeFailure::Work)));
            let before = CURSOR_CALLS.with(std::cell::Cell::get);
            assert_eq!(before.0, 1, "body container is not opened after its extent precharge refuses");
            CURSOR_CALLS.with(|calls| calls.set((0, 0)));
            let _ = run(prepared, bytes, low);
            let after = CURSOR_CALLS.with(std::cell::Cell::get);
            assert_eq!(after.0, 2, "one more work unit opens the body cursor");
            assert_eq!(before.1, after.1, "the body extent charge adds no indexed lookup");
        }
    }

    /// ´test:unit:byte-map-workspace-and-linear-growth´
    #[test]
    fn byte_map_workspace_and_linear_growth() {
        let theory = prepared_theory("e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => {* bstr .size 2 => bstr .size 2}}")
            .expect("fixed-width map theory");
        let theory = prepare_borrowed(&theory).expect("fixed-width map preparation");
        let mut work = Vec::new();
        for count in [24_usize, 256, 1024] {
            let mut bytes = b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02".to_vec();
            if count == 24 {
                bytes.extend_from_slice(&[0xb8, 24]);
            } else {
                bytes.extend_from_slice(&[
                    0xb9,
                    u8::try_from(count >> 8).expect("count high"),
                    u8::try_from(count & 255).expect("count low"),
                ]);
            }
            for ordinal in 0..count {
                bytes.push(0x42);
                bytes.extend_from_slice(&u16::try_from(ordinal).expect("key ordinal").to_be_bytes());
                bytes.extend_from_slice(&[0x42, 0, 0]);
            }
            let mut canonical = CanonicalUsage::default();
            let view = pn_cbor_serde::decode::view::validate_view(&bytes, 4096, &mut canonical).expect("canonical map");
            let mut ledger = AllocationLedger::new(4096);
            let mut workspace = EvalWorkspace::reserve(&theory, &mut ledger).expect("map workspace");
            let mut usage = EvalUsage::default();
            let scratch = workspace.capacity * 2 * std::mem::size_of::<u64>();
            assert!(
                satisfies_view(
                    &theory,
                    view,
                    &mut workspace,
                    EvalLimits {
                        scratch_bytes: scratch,
                        work: 100_000
                    },
                    &mut usage
                )
                .is_ok()
            );
            assert_eq!(usage.allocation_bytes, scratch);
            let mut short = EvalUsage::default();
            assert!(matches!(
                satisfies_view(
                    &theory,
                    view,
                    &mut workspace,
                    EvalLimits {
                        scratch_bytes: scratch - 1,
                        work: 100_000
                    },
                    &mut short
                ),
                Err(ShapeFailure::Resource(ResourceFailure::Limit))
            ));
            work.push(usage.work);
        }
        assert!(work[0] < work[1] && work[1] < work[2]);
        assert!(work[1] < work[0] * 12, "24 to 256 bounded growth");
        assert!(work[2] < work[1] * 5, "256 to 1024 bounded growth");
    }

    /// ´test:unit:unsupported-definition-refuses´
    #[test]
    fn unsupported_definition_refuses() {
        for source in [
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => any}",
            "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => tstr .regexp \"x\"}",
        ] {
            let theory = prepared_theory(source).expect("generic theory permits the construct");
            assert!(
                matches!(prepare_borrowed(&theory), Err(DefinitionFailure::Unsupported { .. })),
                "{source}"
            );
        }
        let cyclic = "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => a}\na = [b]\nb = [a]";
        let theory = prepared_theory(cyclic).expect("recursion through arrays resolves");
        let closing = cyclic.rfind("[a]").expect("closing reference") + 1;
        assert!(matches!(prepare_borrowed(&theory), Err(DefinitionFailure::Cyclic { offset }) if offset == closing));
    }

    /// ´test:unit:structured-shape-causes´
    #[test]
    fn structured_shape_causes() {
        let theory = prepared_theory(THEORY).expect("held syntax");
        let prepared = prepare_borrowed(&theory).expect("finite syntax");
        let mut wrong = INPUT.to_vec();
        let last = wrong.last_mut().expect("payload");
        *last = 0;
        let result = run(&prepared, &wrong, 4096);
        assert!(result.is_ok(), "the byte width remains two regardless of the payload");
        wrong.truncate(wrong.len() - 1);
        let byte_head = wrong.len() - 2;
        wrong[byte_head] = 0x41;
        let (result, path) = run_with_path(&prepared, &wrong, 4096);
        let failure = result.expect_err("one byte violates the fixed width");
        assert!(
            matches!(
                failure,
                ShapeFailure::Cause(ShapeCause {
                    kind: ShapeKind::ByteWidth,
                    depth: 1,
                    byte_offset: Some(20),
                    ..
                })
            ) && path == [2]
        );

        let cases: [(&str, &[u8], ShapeKind, u64); 3] = [
            (
                "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => [1, uint]}",
                b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x81\x01",
                ShapeKind::Count,
                2,
            ),
            (
                THEORY,
                b"\xa4\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x42\xab\xcd\x04\xf5",
                ShapeKind::UnknownKey,
                4,
            ),
            (
                "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => bstr .size 2, ? 3 => bool}",
                b"\xa4\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x42\xab\xcd\x03\x40",
                ShapeKind::Type,
                3,
            ),
        ];
        for (source, bytes, kind, key) in cases {
            let theory = prepared_theory(source).expect("held syntax");
            let prepared = prepare_borrowed(&theory).expect("finite subset");
            let (result, path) = run_with_path(&prepared, bytes, 4096);
            assert!(
                matches!(result, Err(ShapeFailure::Cause(ShapeCause { kind: actual, depth: 1, byte_offset: Some(_), .. })) if actual == kind)
                    && path == [key]
            );
        }
    }

    /// ´test:unit:evaluation-inability-is-not-mismatch´
    #[test]
    fn evaluation_inability_is_not_mismatch() {
        let theory = prepared_theory(THEORY).expect("held syntax");
        let prepared = prepare_borrowed(&theory).expect("finite syntax");
        assert_eq!(run(&prepared, INPUT, 1), Err(ShapeFailure::Work));
        let mut canonical = CanonicalUsage::default();
        let view = pn_cbor_serde::decode::view::validate_view(INPUT, 4096, &mut canonical).expect("canonical fixture");
        let mut ledger = AllocationLedger::new(4096);
        let mut workspace = EvalWorkspace::reserve(&prepared, &mut ledger).expect("reserved evaluator");
        let mut usage = EvalUsage::default();
        assert_eq!(
            satisfies_view(
                &prepared,
                view,
                &mut workspace,
                EvalLimits {
                    scratch_bytes: 0,
                    work: 4096
                },
                &mut usage
            ),
            Err(ShapeFailure::Resource(ResourceFailure::Limit))
        );
        let ample = EvalLimits {
            scratch_bytes: 4096,
            work: 4096,
        };
        satisfies_view(&prepared, view, &mut workspace, ample, &mut usage).expect("first bounded evaluation");
        let first_work = usage.work;
        satisfies_view(&prepared, view, &mut workspace, ample, &mut usage).expect("repeated bounded evaluation");
        assert_eq!(usage.work, first_work);
        let mut mismatch = INPUT.to_vec();
        mismatch[20] = 0x41;
        mismatch.pop();
        let mut mismatch_usage = CanonicalUsage::default();
        let mismatch_view =
            pn_cbor_serde::decode::view::validate_view(&mismatch, 4096, &mut mismatch_usage).expect("canonical mismatch");
        assert!(matches!(
            satisfies_view(&prepared, mismatch_view, &mut workspace, ample, &mut usage),
            Err(ShapeFailure::Cause(ShapeCause {
                kind: ShapeKind::ByteWidth,
                ..
            }))
        ));
        assert_eq!(workspace.cause_path(), [2]);
        satisfies_view(&prepared, view, &mut workspace, ample, &mut usage).expect("workspace remains reusable");
        let empty: &[u64] = &[];
        assert_eq!(workspace.cause_path(), empty);
        pn_cbor_serde::test_support::clear();
        pn_cbor_serde::test_support::fail_next();
        let mut refused_ledger = AllocationLedger::new(4096);
        assert!(matches!(
            EvalWorkspace::reserve(&prepared, &mut refused_ledger),
            Err(ResourceFailure::Allocation)
        ));
        assert_eq!(refused_ledger.usage().allocation_calls, 1);
        pn_cbor_serde::test_support::clear();
    }

    /// ´test:unit:size-interval-boundaries´
    #[test]
    fn size_interval_boundaries() {
        for (source, values) in [
            (
                "e = {2 => bstr .size (1..3)}",
                [
                    &b"\xa1\x02\x40"[..],
                    &b"\xa1\x02\x41a"[..],
                    &b"\xa1\x02\x43abc"[..],
                    &b"\xa1\x02\x44abcd"[..],
                ],
            ),
            (
                "e = {2 => tstr .size (1..3)}",
                [
                    &b"\xa1\x02\x60"[..],
                    &b"\xa1\x02\x61a"[..],
                    &b"\xa1\x02\x63abc"[..],
                    &b"\xa1\x02\x64abcd"[..],
                ],
            ),
        ] {
            let theory = prepared_theory(source).expect("finite theory");
            let borrowed = prepare_borrowed(&theory).expect("bounded size is supported");
            for (index, bytes) in values.into_iter().enumerate() {
                let expected = index == 1 || index == 2;
                let owned = Value::from_canonical_bytes(bytes).expect("canonical value");
                assert_eq!(judge_map(&owned, &theory).holds(), expected, "owned {source} {index}");
                assert_eq!(run(&borrowed, bytes, 4096).is_ok(), expected, "borrowed {source} {index}");
            }
        }
    }
}
