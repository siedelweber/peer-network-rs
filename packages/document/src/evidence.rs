//! Debug-only evidence for a fixed one-case declaration.

use crate::binding::{BindingSpec, FieldKind, FieldPlace, InstanceLimits};
use crate::evaluation::borrowed::{EvalWorkspace, ShapeFailure, prepare_borrowed, satisfies_view, size_bounds, unsigned_literal};
use crate::evaluation::{PreparedTheory, prepare_syntax};
use crate::internal::budget::AllocationLedger;
use crate::internal::limits::{EvalLimits, EvalUsage, ReadLimits};
use pn_cbor_serde::decode::{CanonicalUsage, view::validate_view};
use pn_cbor_serde::{Profile, Repr};
use pn_cddl_serde::ast::{self, GroupEntryKind, Operator, RuleBody, Type2Kind};
use pn_cddl_serde::{CommentValue, Schema, parse, resolve};
use std::fmt;
use std::sync::OnceLock;

/// A fixed schema provider could not supply its checked value.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaEvidenceError {
    Provider,
}

impl fmt::Display for SchemaEvidenceError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("fixed schema provider refused")
    }
}
impl std::error::Error for SchemaEvidenceError {}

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
    }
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
        claim_owner = "ROOT",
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
            // (´[ROOT-inv:xchg:schema-description]´) A failed description is never accepted as fixed evidence.
            debug_assert!(false, "inv:xchg:schema-description: fixed evidence incomplete: {cause:?}");
        }
        Err(EvidenceFailure {
            stage: EvidenceStage::Correspondence,
            cause,
        }) => {
            // (´[ROOT-inv:xchg:declaration-correspondence]´) Inability and mismatch cannot establish correspondence.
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
            // (´[ROOT-inv:xchg:document-description]´) Membership cannot be claimed before fixed evidence exists.
            debug_assert!(
                false,
                "inv:xchg:document-description: fixed evidence incomplete: absent binding"
            );
            return;
        }
    };
    let mut usage = CanonicalUsage::default();
    let view = validate_view(bytes, limits.canonical_allocation_bytes, &mut usage);
    let outcome = view.map_err(|_| EvidenceCause::Resource).and_then(|view| {
        let borrowed = prepare_borrowed(&binding.prepared).map_err(|_| EvidenceCause::Unsupported)?;
        let mut ledger = AllocationLedger::new(limits.canonical_allocation_bytes);
        let mut workspace = EvalWorkspace::reserve(&borrowed, &mut ledger).map_err(|_| EvidenceCause::Resource)?;
        let mut usage = EvalUsage::default();
        let evaluation = EvalLimits {
            scratch_bytes: limits.canonical_allocation_bytes,
            work: limits.validation_work,
        };
        satisfies_view(&borrowed, view, &mut workspace, evaluation, &mut usage).map_err(|failure| match failure {
            ShapeFailure::Cause(_) => EvidenceCause::Mismatch,
            ShapeFailure::Resource(_) | ShapeFailure::Work | ShapeFailure::Decoder => EvidenceCause::Resource,
        })
    });
    match outcome {
        Ok(()) => tracing::event!(
            tracing::Level::DEBUG,
            execution_owner = "DOCMODEL",
            source_item = "assert_fixed_membership",
            outcome = "accepted"
        ),
        Err(EvidenceCause::Mismatch) => {
            // (´[ROOT-inv:xchg:document-description]´) A completed document must satisfy its fixed schema.
            debug_assert!(false, "inv:xchg:document-description: fixed byte membership differs");
        }
        Err(cause) => {
            tracing::event!(
                tracing::Level::DEBUG,
                execution_owner = "DOCMODEL",
                source_item = "assert_fixed_membership",
                outcome = "skipped",
                ?cause
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::{FieldKind, FieldPlace, FieldSpec};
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
