//! Debug-only evidence for a fixed one-case declaration.

use crate::binding::SchemaEvidenceError;
use crate::binding::{BindingSpec, FieldKind, FieldPlace, InstanceLimits, RowCollection};
use crate::evaluation::borrowed::{EvalWorkspace, ShapeFailure, prepare_borrowed, satisfies_view, size_bounds, unsigned_literal};
use crate::evaluation::{PreparedTheory, prepare_syntax};
use crate::internal::budget::AllocationLedger;
use crate::internal::limits::{EvalLimits, EvalUsage, ReadLimits};
use pn_cbor_serde::decode::{CanonicalUsage, view::validate_view};
use pn_cbor_serde::{Profile, Repr};
use pn_cddl_serde::ast::{self, GroupEntryKind, OccurKind, Operator, RuleBody, Type2Kind};
use pn_cddl_serde::{CommentValue, RuleTable, Schema, parse, resolve};
#[cfg(test)]
use std::fmt;
use std::sync::OnceLock;

/// The immutable schema and limits of one compiled declaration.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct EvidenceSpec {
    /// A declaration-local, fixed provider with no caller or host input.
    pub schema: fn() -> Result<&'static Schema, SchemaEvidenceError>,
    /// Bounds of the debug correspondence and membership evidence.
    pub limits: ReadLimits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EvidenceStage {
    Description,
    Correspondence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EvidenceCause {
    Schema,
    Layout,
    Rule,
    Mismatch,
    Unsupported,
    Resource,
}

/// A retained debug inability or disagreement, with its failed stage.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvidenceFailure {
    stage: EvidenceStage,
    cause: EvidenceCause,
}

/// Checked schema and evaluator of one fixed declaration.
#[doc(hidden)]
#[derive(Debug)]
pub struct BindingEvidence {
    prepared: PreparedTheory,
}

/// A declaration-local cell with no release representation.
#[doc(hidden)]
#[derive(Debug)]
pub struct EvidenceCell(OnceLock<Result<BindingEvidence, EvidenceFailure>>);

impl EvidenceCell {
    /// Create an empty static evidence cell.
    #[must_use]
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }
}

impl Default for EvidenceCell {
    fn default() -> Self {
        Self::new()
    }
}

fn failure(stage: EvidenceStage, cause: EvidenceCause) -> EvidenceFailure {
    EvidenceFailure { stage, cause }
}

fn charge(work: &mut usize, limit: usize) -> Result<(), EvidenceFailure> {
    *work = work
        .checked_add(1)
        .ok_or_else(|| failure(EvidenceStage::Description, EvidenceCause::Resource))?;
    if *work > limit {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Resource));
    }
    Ok(())
}

fn check_description(spec: &BindingSpec, profile: &Profile, limit: usize) -> Result<usize, EvidenceFailure> {
    if spec.repr != profile.repr() || spec.fields.is_empty() {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
    }
    let mut work = 0;
    let mut last_key = None;
    for field in spec.fields {
        charge(&mut work, limit)?;
        match (spec.repr, field.place) {
            (Repr::Map, FieldPlace::Key(key)) if last_key.is_none_or(|last| key > last) => last_key = Some(key),
            _ => return Err(failure(EvidenceStage::Description, EvidenceCause::Layout)),
        }
        if matches!(field.kind, FieldKind::Unsigned { min, max } if min > max) {
            return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
        }
    }
    for rule in spec.rules {
        charge(&mut work, limit)?;
        if rule.fields.iter().any(|field| *field >= spec.fields.len()) {
            return Err(failure(EvidenceStage::Description, EvidenceCause::Rule));
        }
    }
    Ok(work)
}

fn scalar_name(value: &ast::Type2, wanted: &str) -> bool {
    matches!(&value.kind, Type2Kind::Typename { name, args: None } if name.text == wanted)
}

fn field_corresponds(value: &ast::Type, kind: FieldKind) -> Option<bool> {
    let [only] = value.choices.as_slice() else { return None };
    field_choice_corresponds(only, kind)
}

fn field_choice_corresponds(only: &ast::Type1, kind: FieldKind) -> Option<bool> {
    match kind {
        FieldKind::Unsigned { min, max } => {
            let operation = only.operation.as_ref()?;
            if !matches!(operation.operator, Operator::RangeInclusive) {
                return None;
            }
            Some(unsigned_literal(&only.target)? == min && unsigned_literal(&operation.operand)? == max)
        }
        FieldKind::Boolean => Some(only.operation.is_none() && scalar_name(&only.target, "bool")),
        FieldKind::Bytes { .. } | FieldKind::Reference => {
            let width = match kind {
                FieldKind::Bytes { width } => width,
                FieldKind::Reference => 32,
                _ => return None,
            };
            let operation = only.operation.as_ref()?;
            if !scalar_name(&only.target, "bstr")
                || !matches!(&operation.operator, Operator::Control(name) if name.text == "size")
            {
                return None;
            }
            let (low, high) = size_bounds(&operation.operand)?;
            Some(low == width as u64 && high == width as u64)
        }
        FieldKind::Text { max_bytes } => {
            let operation = only.operation.as_ref()?;
            if !scalar_name(&only.target, "tstr")
                || !matches!(&operation.operator, Operator::Control(name) if name.text == "size")
            {
                return None;
            }
            let (low, high) = size_bounds(&operation.operand)?;
            Some(low == 0 && high == max_bytes as u64)
        }
        FieldKind::Rows(_) | FieldKind::Sequence(_) => None,
    }
}

fn field_choice_corresponds_resolved(only: &ast::Type1, kind: FieldKind, rules: &RuleTable, depth: usize) -> Option<bool> {
    if depth == 0 {
        return None;
    }
    if let Some(result) = field_choice_corresponds(only, kind) {
        return Some(result);
    }
    if only.operation.is_some() {
        return None;
    }
    let Type2Kind::Typename { name, args: None } = &only.target.kind else {
        return None;
    };
    let rule = rules.get(&name.text)?;
    if !rule.params().is_empty() {
        return None;
    }
    let RuleBody::Type(next) = rule.body() else { return None };
    field_corresponds_resolved(next, kind, rules, depth - 1)
}

fn field_corresponds_resolved(value: &ast::Type, kind: FieldKind, rules: &RuleTable, depth: usize) -> Option<bool> {
    if depth == 0 {
        return None;
    }
    if let Some(result) = field_corresponds(value, kind) {
        return Some(result);
    }
    let [only] = value.choices.as_slice() else { return None };
    if only.operation.is_some() {
        return None;
    }
    let Type2Kind::Typename { name, args: None } = &only.target.kind else {
        return None;
    };
    let rule = rules.get(&name.text)?;
    if !rule.params().is_empty() {
        return None;
    }
    let RuleBody::Type(next) = rule.body() else { return None };
    field_corresponds_resolved(next, kind, rules, depth - 1)
}

fn row_body_corresponds(
    row_spec: &crate::binding::RowSpec,
    array: &ast::GroupChoice,
    schema: &Schema,
    depth: usize,
) -> Result<bool, EvidenceFailure> {
    if row_spec.collection != RowCollection::Arrays || row_spec.cells != [FieldKind::Reference, FieldKind::Reference] {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
    }
    let [entry] = array.entries.as_slice() else { return Ok(false) };
    let Some(occur) = &entry.occur else { return Ok(false) };
    if !matches!(occur.kind, OccurKind::Bounded { min: None, max: None }) {
        return Ok(false);
    }
    let GroupEntryKind::Member { value, .. } = &entry.kind else {
        return Ok(false);
    };
    let [value] = value.choices.as_slice() else { return Ok(false) };
    let Type2Kind::Array(pair) = &value.target.kind else {
        return Ok(false);
    };
    let [pair] = pair.choices.as_slice() else { return Ok(false) };
    let [first, second] = pair.entries.as_slice() else {
        return Ok(false);
    };
    for cell in [first, second] {
        if cell.occur.is_some() {
            return Ok(false);
        }
        let GroupEntryKind::Member { value, .. } = &cell.kind else {
            return Ok(false);
        };
        if field_corresponds_resolved(value, FieldKind::Reference, schema.shape().rules(), depth) != Some(true) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn sequence_body_corresponds(
    sequence: &crate::binding::SequenceSpec,
    array: &ast::GroupChoice,
    schema: &Schema,
    depth: usize,
) -> Result<bool, EvidenceFailure> {
    if !sequence.ascending
        || !sequence.distinct
        || sequence.cell != sequence.wire_cell
        || !matches!(sequence.cell, FieldKind::Bytes { .. } | FieldKind::Reference)
    {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
    }
    let [entry] = array.entries.as_slice() else { return Ok(false) };
    let Some(occur) = &entry.occur else { return Ok(false) };
    let occurrence = if sequence.nonempty {
        matches!(occur.kind, OccurKind::OneOrMore)
    } else {
        matches!(occur.kind, OccurKind::Bounded { min: None, max: None })
    };
    if !occurrence {
        return Ok(false);
    }
    let GroupEntryKind::Member { key: None, value } = &entry.kind else {
        return Ok(false);
    };
    Ok(field_corresponds_resolved(value, sequence.cell, schema.shape().rules(), depth) == Some(true))
}

fn map_body_group<'a>(body: &'a ast::Type, rules: &'a RuleTable, depth: usize) -> Option<&'a ast::Group> {
    if depth == 0 {
        return None;
    }
    let [only] = body.choices.as_slice() else { return None };
    if only.operation.is_some() {
        return None;
    }
    match &only.target.kind {
        Type2Kind::Map(group) => Some(group),
        Type2Kind::Typename { name, args: None } => {
            let rule = rules.get(&name.text)?;
            if !rule.params().is_empty() {
                return None;
            }
            let RuleBody::Type(next) = rule.body() else { return None };
            map_body_group(next, rules, depth - 1)
        }
        _ => None,
    }
}

fn map_body_corresponds(
    row_spec: &crate::binding::RowSpec,
    body: &ast::Type,
    schema: &Schema,
    depth: usize,
) -> Result<bool, EvidenceFailure> {
    let [FieldKind::Bytes { width: key_width }, FieldKind::Bytes { width: value_width }] = row_spec.cells else {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
    };
    if row_spec.collection != RowCollection::Maps {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
    }
    let rules = schema.shape().rules();
    let Some(map) = map_body_group(body, rules, depth) else {
        return Ok(false);
    };
    let [choice] = map.choices.as_slice() else { return Ok(false) };
    let [entry] = choice.entries.as_slice() else {
        return Ok(false);
    };
    if !matches!(
        entry.occur.as_ref().map(|occur| &occur.kind),
        Some(OccurKind::Bounded { min: None, max: None })
    ) {
        return Ok(false);
    }
    let GroupEntryKind::Member { key: Some(key), value } = &entry.kind else {
        return Ok(false);
    };
    let ast::MemberKeyKind::Type { key, cut: false } = &key.kind else {
        return Ok(false);
    };
    Ok(
        field_choice_corresponds_resolved(key, FieldKind::Bytes { width: *key_width }, rules, depth) == Some(true)
            && field_corresponds_resolved(value, FieldKind::Bytes { width: *value_width }, rules, depth) == Some(true),
    )
}

fn envelope_body_corresponds(spec: &BindingSpec, schema: &Schema, limit: usize) -> Result<bool, EvidenceFailure> {
    if spec.repr != Repr::Array || spec.fields.is_empty() {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
    }
    let mut work = 0;
    let rows = matches!(
        spec.fields,
        [crate::binding::FieldSpec {
            place: FieldPlace::WholeBody,
            kind: FieldKind::Rows(_) | FieldKind::Sequence(_)
        }]
    );
    for (index, field) in spec.fields.iter().enumerate() {
        charge(&mut work, limit)?;
        if (!rows && field.place != FieldPlace::Body(index))
            || matches!(field.kind, FieldKind::Unsigned { min, max } if min > max)
        {
            return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
        }
    }
    let Some(root) = schema.shape().ast().rules.first() else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    let RuleBody::Type(root) = &root.body else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    let [root] = root.choices.as_slice() else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    let Type2Kind::Map(map) = &root.target.kind else {
        return Ok(false);
    };
    let [map] = map.choices.as_slice() else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    if map.entries.len() != 3 {
        return Ok(false);
    }
    for (index, entry) in map.entries.iter().enumerate() {
        charge(&mut work, limit)?;
        if entry.occur.is_some() || ast::entry_key(entry) != u64::try_from(index).ok() {
            return Ok(false);
        }
    }
    let GroupEntryKind::Member { value: body, .. } = &map.entries[2].kind else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    if rows
        && let FieldKind::Rows(row_spec) = spec.fields[0].kind
        && row_spec.collection == RowCollection::Maps
    {
        return map_body_corresponds(row_spec, body, schema, limit.saturating_sub(work));
    }
    let [body] = body.choices.as_slice() else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    let Type2Kind::Array(array) = &body.target.kind else {
        return Ok(false);
    };
    let [array] = array.choices.as_slice() else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    if rows {
        if let FieldKind::Sequence(sequence) = spec.fields[0].kind {
            return sequence_body_corresponds(sequence, array, schema, limit.saturating_sub(work));
        }
        let FieldKind::Rows(row_spec) = spec.fields[0].kind else {
            return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
        };
        return row_body_corresponds(row_spec, array, schema, limit.saturating_sub(work));
    }
    if array.entries.len() != spec.fields.len() {
        return Ok(false);
    }
    for (entry, field) in array.entries.iter().zip(spec.fields) {
        charge(&mut work, limit)?;
        if entry.occur.is_some() {
            return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
        }
        let GroupEntryKind::Member { value, .. } = &entry.kind else {
            return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
        };
        match field_corresponds_resolved(value, field.kind, schema.shape().rules(), limit.saturating_sub(work)) {
            Some(true) => {}
            Some(false) => return Ok(false),
            None => return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported)),
        }
    }
    Ok(true)
}

fn envelope_header_corresponds(schema: &Schema, namespace: &str, major: u64, minor: u64) -> bool {
    let Some(root) = schema.shape().ast().rules.first() else {
        return false;
    };
    let RuleBody::Type(root) = &root.body else { return false };
    let [root] = root.choices.as_slice() else { return false };
    let Type2Kind::Map(map) = &root.target.kind else {
        return false;
    };
    let [map] = map.choices.as_slice() else { return false };
    let [namespace_entry, version_entry, _] = map.entries.as_slice() else {
        return false;
    };
    let GroupEntryKind::Member {
        value: namespace_value, ..
    } = &namespace_entry.kind
    else {
        return false;
    };
    let [namespace_value] = namespace_value.choices.as_slice() else {
        return false;
    };
    if namespace_value.operation.is_some() {
        return false;
    }
    let Type2Kind::Value(value) = &namespace_value.target.kind else {
        return false;
    };
    let ast::ValueKind::Text(raw) = &value.kind else {
        return false;
    };
    if ast::unescape_text(raw, value.span).ok().as_deref() != Some(namespace) {
        return false;
    }
    let GroupEntryKind::Member {
        value: version_value, ..
    } = &version_entry.kind
    else {
        return false;
    };
    let [version_value] = version_value.choices.as_slice() else {
        return false;
    };
    if version_value.operation.is_some() {
        return false;
    }
    let Type2Kind::Array(array) = &version_value.target.kind else {
        return false;
    };
    let [array] = array.choices.as_slice() else { return false };
    let [major_entry, minor_entry, patch_entry] = array.entries.as_slice() else {
        return false;
    };
    let component = |entry: &ast::GroupEntry| -> Option<u64> {
        if entry.occur.is_some() {
            return None;
        }
        let GroupEntryKind::Member { key: None, value } = &entry.kind else {
            return None;
        };
        let [value] = value.choices.as_slice() else { return None };
        if value.operation.is_some() {
            return None;
        }
        unsigned_literal(&value.target)
    };
    if component(major_entry) != Some(major) || component(minor_entry) != Some(minor) {
        return false;
    }
    if patch_entry.occur.is_some() {
        return false;
    }
    let GroupEntryKind::Member { key: None, value: patch } = &patch_entry.kind else {
        return false;
    };
    let [patch] = patch.choices.as_slice() else { return false };
    if patch.operation.is_some() {
        return false;
    }
    matches!(&patch.target.kind, Type2Kind::Typename { name, args: None } if name.text == "uint")
}

fn declaration_corresponds(spec: &BindingSpec, schema: &Schema, limit: usize) -> Result<bool, EvidenceFailure> {
    let mut declared_rules = schema.comments().iter().filter_map(|comment| {
        if let CommentValue::Directive { name, arguments } = &comment.value
            && name == "@pn-instance-rule"
        {
            Some(arguments.as_slice())
        } else {
            None
        }
    });
    for rule in spec.rules {
        let Some(arguments) = declared_rules.next() else {
            return Ok(false);
        };
        let [label] = arguments else {
            return Err(failure(EvidenceStage::Description, EvidenceCause::Rule));
        };
        if label != rule.label {
            return Ok(false);
        }
    }
    if declared_rules.next().is_some() {
        return Ok(false);
    }
    let [root] = schema.shape().ast().rules.as_slice() else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    let RuleBody::Type(root) = &root.body else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    let [root] = root.choices.as_slice() else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    if root.operation.is_some() {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    }
    let (Type2Kind::Map(group), Repr::Map) = (&root.target.kind, spec.repr) else {
        return Ok(false);
    };
    let [choice] = group.choices.as_slice() else {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
    };
    if choice.entries.len() != spec.fields.len() {
        return Ok(false);
    }
    let mut work = 0;
    for (entry, field) in choice.entries.iter().zip(spec.fields) {
        charge(&mut work, limit).map_err(|_| failure(EvidenceStage::Correspondence, EvidenceCause::Resource))?;
        if entry.occur.is_some() {
            return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
        }
        let GroupEntryKind::Member { key, value } = &entry.kind else {
            return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported));
        };
        let key_matches =
            matches!((field.place, key), (FieldPlace::Key(wanted), Some(_)) if ast::entry_key(entry) == Some(wanted));
        if !key_matches {
            return Ok(false);
        }
        match field_corresponds(value, field.kind) {
            Some(true) => {}
            Some(false) => return Ok(false),
            None => return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported)),
        }
    }
    Ok(true)
}

/// Inspect fixed evidence without asserting, for a larger declaration's own cell.
///
/// # Errors
///
/// Returns the stage and cause of unavailable, unsupported, or disagreeing evidence.
#[doc(hidden)]
#[tracing::instrument(
    name = "rule:observe:spans",
    skip(spec, profile, evidence),
    fields(
        execution_owner = "DOCMODEL",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "inspect_fixed_binding"
    ),
    ret
)]
pub fn inspect_fixed_binding(
    spec: &BindingSpec,
    profile: &Profile,
    evidence: &EvidenceSpec,
) -> Result<BindingEvidence, EvidenceFailure> {
    let schema = (evidence.schema)().map_err(|_| failure(EvidenceStage::Description, EvidenceCause::Schema))?;
    let source = schema.shape().rules_text();
    if source.len() > evidence.limits.schema.source_bytes {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Resource));
    }
    let remaining =
        evidence.limits.schema.evaluation.work - check_description(spec, profile, evidence.limits.schema.evaluation.work)?;
    if !declaration_corresponds(spec, schema, remaining)? {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Mismatch));
    }
    let syntax = parse::parse(source).map_err(|_| failure(EvidenceStage::Correspondence, EvidenceCause::Schema))?;
    let resolved = resolve::resolve(syntax).map_err(|_| failure(EvidenceStage::Correspondence, EvidenceCause::Schema))?;
    let prepared = prepare_syntax(resolved).map_err(|_| failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported))?;
    prepare_borrowed(&prepared).map_err(|_| failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported))?;
    Ok(BindingEvidence { prepared })
}

/// Prepare the same evaluator for a fixed envelope whose body is one array.
///
/// # Errors
/// Returns the stage and cause of unavailable, unsupported, or disagreeing evidence.
#[doc(hidden)]
pub fn inspect_envelope_binding(
    spec: &BindingSpec,
    profile: &Profile,
    schema: &Schema,
    limits: &ReadLimits,
    namespace: &str,
    major: u64,
    minor: u64,
) -> Result<BindingEvidence, EvidenceFailure> {
    if spec.repr != profile.repr() {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
    }
    if let [
        crate::binding::FieldSpec {
            place: FieldPlace::WholeBody,
            kind: FieldKind::Sequence(sequence),
        },
    ] = spec.fields
    {
        let pn_cbor_serde::Layout::Sequence(child) = profile.layout() else {
            return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
        };
        if !matches!(child().layout(), pn_cbor_serde::Layout::Scalar)
            || sequence.cell != sequence.wire_cell
            || !sequence.ascending
            || !sequence.distinct
            || !matches!(sequence.cell, FieldKind::Bytes { .. } | FieldKind::Reference)
            || !matches!(spec.rules, [rule] if rule.label == sequence.rule && rule.fields == [0])
        {
            return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
        }
    }
    if let [
        crate::binding::FieldSpec {
            place: FieldPlace::WholeBody,
            kind: FieldKind::Rows(rows),
        },
    ] = spec.fields
        && rows.collection == RowCollection::Maps
    {
        let pn_cbor_serde::Layout::Map { key, value } = profile.layout() else {
            return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
        };
        if !matches!(key().layout(), pn_cbor_serde::Layout::Scalar) || !matches!(value().layout(), pn_cbor_serde::Layout::Scalar)
        {
            return Err(failure(EvidenceStage::Description, EvidenceCause::Layout));
        }
    }
    let source = schema.shape().rules_text();
    if source.len() > limits.schema.source_bytes {
        return Err(failure(EvidenceStage::Description, EvidenceCause::Resource));
    }
    if !envelope_header_corresponds(schema, namespace, major, minor) {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Mismatch));
    }
    if !envelope_body_corresponds(spec, schema, limits.schema.evaluation.work)? {
        return Err(failure(EvidenceStage::Correspondence, EvidenceCause::Mismatch));
    }
    let syntax = parse::parse(source).map_err(|_| failure(EvidenceStage::Correspondence, EvidenceCause::Schema))?;
    let resolved = resolve::resolve(syntax).map_err(|_| failure(EvidenceStage::Correspondence, EvidenceCause::Schema))?;
    let prepared = prepare_syntax(resolved).map_err(|_| failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported))?;
    prepare_borrowed(&prepared).map_err(|_| failure(EvidenceStage::Correspondence, EvidenceCause::Unsupported))?;
    Ok(BindingEvidence { prepared })
}

/// The completed result of bounded fixed-schema membership.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixedMembership {
    /// The complete document satisfies the fixed schema.
    Holds,
    /// The complete document mismatches the fixed schema.
    Mismatch,
    /// The debug check could not finish within its allowance.
    Unable,
}

/// Evaluate completed canonical bytes under the existing prepared theory engine.
#[doc(hidden)]
fn membership_outcome(
    bytes: &[u8],
    limits: &InstanceLimits,
    binding: &BindingEvidence,
    evaluation_usage: &mut EvalUsage,
) -> Result<(), EvidenceCause> {
    let mut usage = CanonicalUsage::default();
    let view = validate_view(bytes, limits.canonical_allocation_bytes, &mut usage);
    view.map_err(|_| EvidenceCause::Resource).and_then(|view| {
        let borrowed = prepare_borrowed(&binding.prepared).map_err(|_| EvidenceCause::Unsupported)?;
        let mut ledger = AllocationLedger::new(limits.canonical_allocation_bytes);
        let mut workspace = EvalWorkspace::reserve(&borrowed, &mut ledger).map_err(|_| EvidenceCause::Resource)?;
        let evaluation = EvalLimits {
            scratch_bytes: limits.canonical_allocation_bytes,
            work: limits.validation_work,
        };
        satisfies_view(&borrowed, view, &mut workspace, evaluation, evaluation_usage).map_err(|failure| match failure {
            ShapeFailure::Cause(_) => EvidenceCause::Mismatch,
            ShapeFailure::Resource(_) | ShapeFailure::Work | ShapeFailure::Decoder => EvidenceCause::Resource,
        })
    })
}

/// Evaluate completed canonical bytes under the existing prepared theory engine.
#[doc(hidden)]
#[must_use]
pub fn fixed_membership(bytes: &[u8], limits: &InstanceLimits, binding: &BindingEvidence) -> FixedMembership {
    fixed_membership_with_usage(bytes, limits, binding).0
}

/// Evaluate fixed membership and expose its admitted evaluator usage to the debug observer.
#[doc(hidden)]
#[must_use]
pub fn fixed_membership_with_usage(
    bytes: &[u8],
    limits: &InstanceLimits,
    binding: &BindingEvidence,
) -> (FixedMembership, EvalUsage) {
    let mut usage = EvalUsage::default();
    let result = match membership_outcome(bytes, limits, binding, &mut usage) {
        Ok(()) => FixedMembership::Holds,
        Err(EvidenceCause::Mismatch) => FixedMembership::Mismatch,
        Err(_) => FixedMembership::Unable,
    };
    (result, usage)
}

/// Assert a cached fixed declaration before a constructor or reader examines caller input.
#[doc(hidden)]
pub fn assert_fixed_binding(spec: &BindingSpec, profile: &Profile, evidence: &EvidenceSpec, cell: &EvidenceCell) {
    let result = cell.0.get_or_init(|| inspect_fixed_binding(spec, profile, evidence));
    assert_fixed_evidence(result);
}

/// Assert an already cached result after its cell has completed initialization.
#[doc(hidden)]
pub fn assert_fixed_evidence(result: &Result<BindingEvidence, EvidenceFailure>) {
    match result {
        Ok(_) => {}
        Err(EvidenceFailure {
            stage: EvidenceStage::Description,
            cause,
        }) => {
            // (´[PEERNETWORK-inv:xchg:schema-description]´) A failed description is never accepted as fixed evidence.
            debug_assert!(false, "inv:xchg:schema-description: fixed evidence incomplete: {cause:?}");
        }
        Err(EvidenceFailure {
            stage: EvidenceStage::Correspondence,
            cause,
        }) => {
            // (´[PEERNETWORK-inv:xchg:declaration-correspondence]´) Inability and mismatch cannot establish correspondence.
            debug_assert!(
                false,
                "inv:xchg:declaration-correspondence: fixed evidence incomplete: {cause:?}"
            );
        }
    }
}

/// Check completed canonical bytes against the fixed prepared schema in debug builds.
#[doc(hidden)]
pub fn assert_fixed_membership(bytes: &[u8], limits: &InstanceLimits, cell: &EvidenceCell) {
    let binding = match cell.0.get() {
        Some(Ok(binding)) => binding,
        Some(result) => {
            assert_fixed_evidence(result);
            return;
        }
        None => {
            // (´[PEERNETWORK-inv:xchg:document-description]´) Membership cannot be claimed before fixed evidence exists.
            debug_assert!(
                false,
                "inv:xchg:document-description: fixed evidence incomplete: absent binding"
            );
            return;
        }
    };
    let mut evaluation_usage = EvalUsage::default();
    match membership_outcome(bytes, limits, binding, &mut evaluation_usage) {
        Ok(()) => tracing::event!(
            tracing::Level::DEBUG,
            execution_owner = "DOCMODEL",
            source_item = "assert_fixed_membership",
            outcome = "accepted",
            evaluation_work = evaluation_usage.work,
            evaluation_scratch_bytes = evaluation_usage.allocation_bytes,
            evaluation_allocation_calls = evaluation_usage.allocation_calls
        ),
        Err(EvidenceCause::Mismatch) => {
            // (´[PEERNETWORK-inv:xchg:document-description]´) A completed document must satisfy its fixed schema.
            debug_assert!(false, "inv:xchg:document-description: fixed byte membership differs");
        }
        Err(cause) => {
            tracing::event!(
                tracing::Level::DEBUG,
                execution_owner = "DOCMODEL",
                source_item = "assert_fixed_membership",
                outcome = "skipped",
                ?cause,
                evaluation_work = evaluation_usage.work,
                evaluation_scratch_bytes = evaluation_usage.allocation_bytes,
                evaluation_allocation_calls = evaluation_usage.allocation_calls
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::{FieldKind, FieldPlace, FieldSpec, RowCollection, RowSpec};

    /// ´test:unit:rows-correspondence´
    #[test]
    fn rows_correspondence() {
        static CELLS: [FieldKind; 2] = [FieldKind::Reference, FieldKind::Reference];
        static ROW: RowSpec = RowSpec {
            collection: RowCollection::Arrays,
            cells: &CELLS,
        };
        static MOVED_FIELDS: [FieldSpec; 1] = [FieldSpec {
            place: FieldPlace::Body(0),
            kind: FieldKind::Rows(&ROW),
        }];
        static FIELDS: [FieldSpec; 1] = [FieldSpec {
            place: FieldPlace::WholeBody,
            kind: FieldKind::Rows(&ROW),
        }];
        static RULES: [crate::binding::BodyRule; 1] = [crate::binding::BodyRule {
            label: "rule:identity:common-document-reading",
            fields: &[0],
        }];
        let spec = BindingSpec {
            fields: &FIELDS,
            rules: &RULES,
            repr: Repr::Array,
        };
        let limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let parse = |text| {
            parse_schema(text, limits)
                .expect("row schema syntax")
                .into_builder(limits)
                .expect("row schema builder")
                .finish()
                .expect("row schema resolves")
        };
        let source = "; @pn-envelope 1\n; @pn-namespace \"com.example\"\n; @pn-version 0 0 0\n; @pn-instance-rule rule:identity:common-document-reading\nroot = {0 => \"com.example\", 1 => [0, 0, uint], 2 => [* [first, second]]}\nfirst = bstr .size 32\nsecond = bstr .size 32\n";
        let schema = parse(source);
        assert!(envelope_body_corresponds(&spec, &schema, 4096).expect("finite rows"));
        let bad_arity = parse(&source.replace("[* [first, second]]", "[* [first]]"));
        assert!(!envelope_body_corresponds(&spec, &bad_arity, 4096).expect("finite mismatch"));
        let moved = BindingSpec {
            fields: &MOVED_FIELDS,
            rules: &RULES,
            repr: Repr::Array,
        };
        assert!(envelope_body_corresponds(&moved, &schema, 4096).is_err());
    }

    /// ´test:unit:byte-map-correspondence-negatives´
    #[test]
    fn byte_map_correspondence_negatives() {
        static CELLS: [FieldKind; 2] = [FieldKind::Bytes { width: 1 }, FieldKind::Bytes { width: 2 }];
        static ROW: RowSpec = RowSpec {
            collection: RowCollection::Maps,
            cells: &CELLS,
        };
        static FIELDS: [FieldSpec; 1] = [FieldSpec {
            place: FieldPlace::WholeBody,
            kind: FieldKind::Rows(&ROW),
        }];
        let spec = BindingSpec {
            fields: &FIELDS,
            rules: &[],
            repr: Repr::Array,
        };
        let limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let parse = |text| {
            parse_schema(text, limits)
                .expect("map syntax")
                .into_builder(limits)
                .expect("map builder")
                .finish()
                .expect("map resolves")
        };
        let source = "; @pn-envelope 1\n; @pn-namespace \"com.example\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example\", 1 => [0, 0, uint], 2 => body}\nbody = {* key => val}\nkey = key-bytes\nval = val-bytes\nkey-bytes = bstr .size 1\nval-bytes = bstr .size 2\n";
        assert!(envelope_body_corresponds(&spec, &parse(source), 4096).expect("aliased map"));
        let mutants = [
            source.replace("{* key => val}", "[* key, val]"),
            source.replace("{* key => val}", "{+ key => val}"),
            source.replace("bstr .size 1", "bstr .size 2"),
            source.replace("bstr .size 2", "bstr .size 1"),
            source.replace("2 => body", "2 => [body]"),
        ];
        for mutant in &mutants {
            assert!(!envelope_body_corresponds(&spec, &parse(mutant), 4096).expect("finite mutant"));
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "inv:xchg:declaration-correspondence: fixed evidence incomplete: Mismatch")]
    /// ´test:unit:byte-map-correspondence-assertion-mutant´
    fn byte_map_correspondence_assertion_mutant() {
        static CELLS: [FieldKind; 2] = [FieldKind::Bytes { width: 1 }, FieldKind::Bytes { width: 2 }];
        static ROW: RowSpec = RowSpec {
            collection: RowCollection::Maps,
            cells: &CELLS,
        };
        static FIELDS: [FieldSpec; 1] = [FieldSpec {
            place: FieldPlace::WholeBody,
            kind: FieldKind::Rows(&ROW),
        }];
        static SCALAR: pn_cbor_serde::Layout = pn_cbor_serde::Layout::Scalar;
        static MAP: pn_cbor_serde::Layout = pn_cbor_serde::Layout::Map {
            key: scalar_profile,
            value: scalar_profile,
        };
        fn scalar_profile() -> Profile {
            Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &SCALAR).expect("scalar layout")
        }
        let spec = BindingSpec {
            fields: &FIELDS,
            rules: &[],
            repr: Repr::Array,
        };
        let schema_limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let schema = parse_schema("; @pn-envelope 1\n; @pn-namespace \"com.example\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example\", 1 => [0, 0, uint], 2 => {* key => val}}\nkey = bstr .size 2\nval = bstr .size 1\n",
            schema_limits).expect("mutant syntax").into_builder(schema_limits).expect("mutant builder")
            .finish().expect("mutant schema");
        let profile = Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &MAP).expect("map layout");
        let result = inspect_envelope_binding(&spec, &profile, &schema, &limits(), "com.example", 0, 0);
        assert_fixed_evidence(&result);
    }

    #[cfg(debug_assertions)]
    #[test]
    /// ´test:unit:byte-map-first-use-mutant-table´
    fn byte_map_first_use_mutant_table() {
        static CELLS: [FieldKind; 2] = [FieldKind::Bytes { width: 1 }, FieldKind::Bytes { width: 2 }];
        static ROW: RowSpec = RowSpec {
            collection: RowCollection::Maps,
            cells: &CELLS,
        };
        static FIELDS: [FieldSpec; 1] = [FieldSpec {
            place: FieldPlace::WholeBody,
            kind: FieldKind::Rows(&ROW),
        }];
        static MOVED: [FieldSpec; 1] = [FieldSpec {
            place: FieldPlace::Body(0),
            kind: FieldKind::Rows(&ROW),
        }];
        static SCALAR: pn_cbor_serde::Layout = pn_cbor_serde::Layout::Scalar;
        static MAP: pn_cbor_serde::Layout = pn_cbor_serde::Layout::Map {
            key: scalar_profile,
            value: scalar_profile,
        };
        fn scalar_profile() -> Profile {
            Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &SCALAR).expect("scalar layout")
        }
        let profile = Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &MAP).expect("map layout");
        let schema_limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let source = "; @pn-envelope 1\n; @pn-namespace \"com.example\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example\", 1 => [0, 0, uint], 2 => {* key => val}}\nkey = bstr .size 1\nval = bstr .size 2\n";
        let mutations = [
            ("collection", source.replace("{* key => val}", "[* key, val]"), &FIELDS[..]),
            ("occurrence", source.replace("{* key => val}", "{+ key => val}"), &FIELDS[..]),
            ("width", source.replace("bstr .size 1", "bstr .size 3"), &FIELDS[..]),
            ("placement", source.to_owned(), &MOVED[..]),
        ];
        for (fault, text, fields) in &mutations {
            let schema = parse_schema(text, schema_limits)
                .expect("mutant syntax")
                .into_builder(schema_limits)
                .expect("mutant builder")
                .finish()
                .expect("mutant schema");
            let spec = BindingSpec {
                fields,
                rules: &[],
                repr: Repr::Array,
            };
            let result = inspect_envelope_binding(&spec, &profile, &schema, &limits(), "com.example", 0, 0);
            assert!(result.is_err(), "{fault}");
            assert!(
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| assert_fixed_evidence(&result))).is_err(),
                "{fault} reaches labelled assertion"
            );
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "inv:xchg:declaration-correspondence: fixed evidence incomplete: Mismatch")]
    /// ´test:unit:rows-correspondence-assertion-mutant´
    fn rows_correspondence_assertion_mutant() {
        static CELLS: [FieldKind; 2] = [FieldKind::Reference, FieldKind::Reference];
        static ROW: RowSpec = RowSpec {
            collection: RowCollection::Arrays,
            cells: &CELLS,
        };
        static FIELDS: [FieldSpec; 1] = [FieldSpec {
            place: FieldPlace::WholeBody,
            kind: FieldKind::Rows(&ROW),
        }];
        let schema_limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let schema = parse_schema(
            "; @pn-envelope 1\n; @pn-namespace \"com.example\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example\", 1 => [0, 0, uint], 2 => [* [first]]}\nfirst = bstr .size 32\n",
            schema_limits,
        )
        .expect("mutant syntax")
        .into_builder(schema_limits)
        .expect("mutant builder")
        .finish()
        .expect("mutant resolves");
        let spec = BindingSpec {
            fields: &FIELDS,
            rules: &[],
            repr: Repr::Array,
        };
        let result = inspect_envelope_binding(
            &spec,
            &Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit),
            &schema,
            &limits(),
            "com.example",
            0,
            0,
        );
        assert_fixed_evidence(&result);
    }
    use crate::internal::limits::{EvalLimits, SchemaLimits as EvidenceSchemaLimits};
    use pn_cbor_serde::{Mode, NonePolicy};
    use pn_cddl_serde::{SchemaLimits, parse_schema};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Default)]
    struct MembershipCounts {
        accepted: AtomicUsize,
        skipped: AtomicUsize,
    }

    struct MembershipObserver(Arc<MembershipCounts>);

    #[derive(Default)]
    struct MembershipFields {
        source: String,
        outcome: String,
    }

    impl tracing::field::Visit for MembershipFields {
        fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn fmt::Debug) {}
        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            match field.name() {
                "source_item" => self.source = value.into(),
                "outcome" => self.outcome = value.into(),
                _ => {}
            }
        }
    }

    impl tracing::Subscriber for MembershipObserver {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut fields = MembershipFields::default();
            event.record(&mut fields);
            if fields.source == "assert_fixed_membership" {
                match fields.outcome.as_str() {
                    "accepted" => {
                        self.0.accepted.fetch_add(1, Ordering::SeqCst);
                    }
                    "skipped" => {
                        self.0.skipped.fetch_add(1, Ordering::SeqCst);
                    }
                    _ => {}
                }
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    static FIELDS: [FieldSpec; 1] = [FieldSpec {
        place: FieldPlace::Key(2),
        kind: FieldKind::Unsigned { min: 0, max: 99 },
    }];
    static SPEC: BindingSpec = BindingSpec {
        fields: &FIELDS,
        rules: &[],
        repr: Repr::Map,
    };
    static PROVIDER_CALLS: AtomicUsize = AtomicUsize::new(0);

    fn schema() -> &'static Schema {
        static SCHEMA: OnceLock<Schema> = OnceLock::new();
        SCHEMA.get_or_init(|| {
            let limits = SchemaLimits {
                source_bytes: 4096,
                output_bytes: 4096,
                allocation_bytes: 4 * 1024 * 1024,
                work: 4096,
                depth: 16,
            };
            parse_schema("root = {2 => 0..99}", limits)
                .expect("fixed syntax")
                .into_builder(limits)
                .expect("fixed builder")
                .finish()
                .expect("fixed resolution")
        })
    }

    fn failing_provider() -> Result<&'static Schema, SchemaEvidenceError> {
        PROVIDER_CALLS.fetch_add(1, Ordering::Relaxed);
        Err(SchemaEvidenceError::Provider)
    }

    fn limits() -> ReadLimits {
        ReadLimits {
            input_bytes: 4096,
            canonical_allocation_bytes: 4096,
            evaluation: EvalLimits {
                scratch_bytes: 4096,
                work: 4096,
            },
            typed_allocation_bytes: 4096,
            output_bytes: 4096,
            schema: EvidenceSchemaLimits {
                source_bytes: 4096,
                output_bytes: 4096,
                allocation_bytes: 4 * 1024 * 1024,
                evaluation: EvalLimits {
                    scratch_bytes: 4096,
                    work: 4096,
                },
            },
        }
    }

    fn profile() -> Profile {
        Profile::new(Mode::Canonical, Repr::Map, NonePolicy::Explicit)
    }

    fn instance_limits() -> InstanceLimits {
        InstanceLimits {
            input_bytes: 4096,
            canonical_allocation_bytes: 4096,
            typed_bytes: 4096,
            output_bytes: 4096,
            scratch_bytes: 4096,
            validation_work: 4096,
            depth: 16,
            codec: pn_cbor_serde::Limits {
                bytes: 4096,
                items: 4096,
                depth: 16,
                scratch: 16,
                work: 4096,
            },
        }
    }

    /// ´test:unit:altered-bound-correspondence´
    #[test]
    #[should_panic(expected = "inv:xchg:declaration-correspondence: fixed evidence incomplete: Mismatch")]
    fn altered_bound_correspondence() {
        let checked = schema();
        assert!(declaration_corresponds(&SPEC, checked, 8).expect("finite comparison"));
        let narrower = BindingSpec {
            fields: &[FieldSpec {
                place: FieldPlace::Key(2),
                kind: FieldKind::Unsigned { min: 0, max: 98 },
            }],
            rules: &[],
            repr: Repr::Map,
        };
        let evidence = EvidenceSpec {
            schema: || Ok(schema()),
            limits: limits(),
        };
        let result = inspect_fixed_binding(&narrower, &profile(), &evidence);
        assert_fixed_evidence(&result);
    }

    /// ´test:unit:invalid-binding-description´
    #[test]
    #[should_panic(expected = "inv:xchg:schema-description: fixed evidence incomplete")]
    fn invalid_binding_description() {
        let evidence = EvidenceSpec {
            schema: || Ok(schema()),
            limits: limits(),
        };
        let invalid = BindingSpec {
            fields: &[],
            rules: &[],
            repr: Repr::Map,
        };
        let cell = EvidenceCell::new();
        assert_fixed_binding(&invalid, &profile(), &evidence, &cell);
    }

    /// ´test:unit:lazy-evidence-cached´
    #[test]
    fn lazy_evidence_cached() {
        PROVIDER_CALLS.store(0, Ordering::Relaxed);
        let evidence = EvidenceSpec {
            schema: failing_provider,
            limits: limits(),
        };
        let cell = EvidenceCell::new();
        assert_eq!(PROVIDER_CALLS.load(Ordering::Relaxed), 0);
        for _ in 0..2 {
            let caught = std::panic::catch_unwind(|| assert_fixed_binding(&SPEC, &profile(), &evidence, &cell));
            let payload = caught.expect_err("provider failure asserts");
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied());
            assert!(message.is_some_and(|text| text.contains("inv:xchg:schema-description")));
        }
        assert_eq!(PROVIDER_CALLS.load(Ordering::Relaxed), 1);
        PROVIDER_CALLS.store(0, Ordering::Relaxed);
        let success = EvidenceSpec {
            schema: || {
                PROVIDER_CALLS.fetch_add(1, Ordering::Relaxed);
                Ok(schema())
            },
            limits: limits(),
        };
        let success_cell = EvidenceCell::new();
        assert_fixed_binding(&SPEC, &profile(), &success, &success_cell);
        assert_fixed_binding(&SPEC, &profile(), &success, &success_cell);
        assert_eq!(PROVIDER_CALLS.load(Ordering::Relaxed), 1);
    }

    /// ´test:unit:evidence-unable´
    #[test]
    #[should_panic(expected = "inv:xchg:declaration-correspondence: fixed evidence incomplete: Resource")]
    fn evidence_unable() {
        let checked = schema();
        assert!(declaration_corresponds(&SPEC, checked, 8).expect("enough work"));
        let mut bounded = limits();
        bounded.schema.evaluation.work = 1;
        let evidence = EvidenceSpec {
            schema: || Ok(schema()),
            limits: bounded,
        };
        let result = inspect_fixed_binding(&SPEC, &profile(), &evidence);
        assert_fixed_evidence(&result);
    }

    /// ´test:unit:bypassed-field-membership´
    #[test]
    #[should_panic(expected = "inv:xchg:document-description: fixed byte membership differs")]
    fn bypassed_field_membership() {
        let evidence = EvidenceSpec {
            schema: || Ok(schema()),
            limits: limits(),
        };
        let cell = EvidenceCell::new();
        assert_fixed_binding(&SPEC, &profile(), &evidence, &cell);
        let limits = instance_limits();
        assert_fixed_membership(&[0xa1, 0x02, 0x18, 99], &limits, &cell);
        assert_fixed_membership(&[0xa1, 0x02, 0x18, 100], &limits, &cell);
    }

    /// ´test:unit:declaration-size-agreement´
    #[test]
    fn declaration_size_agreement() {
        static TEXT_FIELDS: [FieldSpec; 1] = [FieldSpec {
            place: FieldPlace::Key(2),
            kind: FieldKind::Text { max_bytes: 3 },
        }];
        static TEXT_SPEC: BindingSpec = BindingSpec {
            fields: &TEXT_FIELDS,
            rules: &[],
            repr: Repr::Map,
        };
        fn text_schema() -> &'static Schema {
            static SCHEMA: OnceLock<Schema> = OnceLock::new();
            SCHEMA.get_or_init(|| {
                let limits = SchemaLimits {
                    source_bytes: 4096,
                    output_bytes: 4096,
                    allocation_bytes: 4 * 1024 * 1024,
                    work: 4096,
                    depth: 16,
                };
                parse_schema("root = {2 => tstr .size (0..3)}", limits)
                    .expect("fixed syntax")
                    .into_builder(limits)
                    .expect("fixed builder")
                    .finish()
                    .expect("fixed resolution")
            })
        }
        let evidence = EvidenceSpec {
            schema: || Ok(text_schema()),
            limits: limits(),
        };
        let cell = EvidenceCell::new();
        assert_fixed_binding(&TEXT_SPEC, &profile(), &evidence, &cell);
        for bytes in [&b"\xa1\x02\x60"[..], &b"\xa1\x02\x63abc"[..]] {
            assert_fixed_membership(bytes, &instance_limits(), &cell);
        }
        let outside = std::panic::catch_unwind(|| {
            assert_fixed_membership(b"\xa1\x02\x64abcd", &instance_limits(), &cell);
        });
        assert!(outside.is_err());
    }

    /// ´test:unit:membership-inability-skips´
    #[test]
    fn membership_inability_skips() {
        if std::env::var_os("PN_DOCUMENT_MEMBERSHIP_CHILD").is_none() {
            // A scoped subscriber can race another test's first registration of this callsite.
            let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
                .args(["--exact", "evidence::tests::membership_inability_skips", "--nocapture"])
                .env("PN_DOCUMENT_MEMBERSHIP_CHILD", "1")
                .output()
                .expect("isolated observer child");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }
        let evidence = EvidenceSpec {
            schema: || Ok(schema()),
            limits: limits(),
        };
        let cell = EvidenceCell::new();
        assert_fixed_binding(&SPEC, &profile(), &evidence, &cell);
        let mut bounded = instance_limits();
        bounded.canonical_allocation_bytes = 0;
        let counts = Arc::new(MembershipCounts::default());
        tracing::subscriber::with_default(MembershipObserver(counts.clone()), || {
            assert_fixed_membership(&[0xa1, 0x02, 0x18, 99], &instance_limits(), &cell);
            assert_fixed_membership(&[0xa1, 0x02, 0x18, 99], &bounded, &cell);
        });
        assert_eq!(counts.accepted.load(Ordering::SeqCst), 1);
        assert_eq!(counts.skipped.load(Ordering::SeqCst), 1);
    }
}
