//! Debug-only evidence for a fixed declared envelope.

use crate::{
    AssignmentEvidenceError, CaseEvidence, CaseSpec, Coordinate, NamespaceLabel, NamespaceLiteral, Operation, Registry,
    StampRelation, Version,
};
use pn_cbor_serde::Profile;
use pn_cddl_serde::{CommentPosition, CommentValue};
use pn_document::__private::{
    BindingEvidence, BindingSpec, EvidenceFailure, FixedMembership, assert_fixed_evidence, fixed_membership_with_usage,
    inspect_envelope_binding,
};
use pn_document::InstanceLimits;
use pn_document::internal::limits::ReadLimits;
use std::sync::OnceLock;

/// A checked binding held for one declaring type's lifetime.
#[doc(hidden)]
#[derive(Debug)]
pub struct EnvelopeEvidenceCell(OnceLock<Result<BindingEvidence, EnvelopeEvidenceFailure>>);

impl EnvelopeEvidenceCell {
    /// Make the uninitialized cell stored beside one declaration.
    #[must_use]
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }
}

impl Default for EnvelopeEvidenceCell {
    fn default() -> Self {
        Self::new()
    }
}

/// Fixed operands for one declaration's debug-only evidence acquisition.
#[doc(hidden)]
#[derive(Debug)]
pub struct EnvelopeEvidenceSpec<'a, C, O> {
    /// Structural binding written by the declaration.
    pub binding: &'a BindingSpec,
    /// Declared body profile.
    pub profile: Profile,
    /// Checked namespace spelling.
    pub namespace: NamespaceLiteral,
    /// Nominal major of this declaration.
    pub major: u64,
    /// The declaration's compiled nominal-major relation.
    pub stamp_relation: StampRelation,
    /// Its single case and offered stamp.
    pub case: &'a CaseSpec<C>,
    /// Its fixed read and write operation.
    pub operation: &'a O,
    /// Held schema providers.
    pub schemas: &'a [CaseEvidence<C>],
    /// Held assignment provider.
    pub assignment: fn() -> Result<&'static Registry, AssignmentEvidenceError>,
    /// Debug evaluation limits.
    pub limits: &'a ReadLimits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EnvelopeEvidenceFailure {
    Structural(EvidenceFailure),
    SchemaProvider,
    MissingHeader,
    DuplicateDirective,
    UnknownDirective,
    BadDirective,
    Namespace,
    Major,
    AssignmentProvider,
    Assignment,
    DuplicateCase,
    RuleAssociation,
    Operation,
}

fn parse_stamp(arguments: &[String]) -> Option<Version> {
    let [major, minor, patch] = arguments else { return None };
    let decimal = |text: &str| {
        (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) && (text == "0" || !text.starts_with('0')))
            .then(|| text.parse::<u64>().ok())
            .flatten()
    };
    Some(Version::new(decimal(major)?, decimal(minor)?, decimal(patch)?))
}

fn header(schema: &pn_cddl_serde::Schema, rules: &[pn_document::BodyRule]) -> Result<(String, Version), EnvelopeEvidenceFailure> {
    let mut marker = false;
    let mut namespace = None;
    let mut stamp = None;
    let mut last_rule = None;
    let mut rule_index = 0;
    let mut next_directive = 0;
    for comment in schema.comments() {
        let CommentValue::Directive { name, arguments } = &comment.value else {
            continue;
        };
        if comment.position != CommentPosition::BeforeRule(0) {
            return Err(EnvelopeEvidenceFailure::BadDirective);
        }
        match name.as_str() {
            "@pn-envelope" if !marker && arguments.as_slice() == ["1"] && next_directive == 0 => {
                marker = true;
                next_directive = 1;
            }
            "@pn-envelope" if marker => return Err(EnvelopeEvidenceFailure::DuplicateDirective),
            "@pn-namespace" if namespace.is_none() && arguments.len() == 1 && next_directive == 1 => {
                let Some(value) = arguments[0].strip_prefix('"').and_then(|v| v.strip_suffix('"')) else {
                    return Err(EnvelopeEvidenceFailure::BadDirective);
                };
                namespace = Some(value.to_owned());
                next_directive = 2;
            }
            "@pn-namespace" if namespace.is_some() => return Err(EnvelopeEvidenceFailure::DuplicateDirective),
            "@pn-version" if stamp.is_none() && next_directive == 2 => {
                stamp = Some(parse_stamp(arguments).ok_or(EnvelopeEvidenceFailure::BadDirective)?);
                next_directive = 3;
            }
            "@pn-version" if stamp.is_some() => return Err(EnvelopeEvidenceFailure::DuplicateDirective),
            "@pn-instance-rule"
                if next_directive == 3
                    && arguments.len() == 1
                    && last_rule.as_ref().is_none_or(|last: &String| last < &arguments[0]) =>
            {
                if rules.get(rule_index).is_none_or(|rule| rule.label != arguments[0]) {
                    return Err(EnvelopeEvidenceFailure::RuleAssociation);
                }
                last_rule = Some(arguments[0].clone());
                rule_index += 1;
            }
            "@pn-instance-rule" => return Err(EnvelopeEvidenceFailure::RuleAssociation),
            "@pn-envelope" | "@pn-namespace" | "@pn-version" => return Err(EnvelopeEvidenceFailure::BadDirective),
            _ => return Err(EnvelopeEvidenceFailure::UnknownDirective),
        }
    }
    if !marker {
        return Err(EnvelopeEvidenceFailure::MissingHeader);
    }
    if rule_index != rules.len() {
        return Err(EnvelopeEvidenceFailure::RuleAssociation);
    }
    Ok((
        namespace.ok_or(EnvelopeEvidenceFailure::MissingHeader)?,
        stamp.ok_or(EnvelopeEvidenceFailure::MissingHeader)?,
    ))
}

fn collect<C: Copy + Eq, O: Operation<C>>(
    inputs: &EnvelopeEvidenceSpec<'_, C, O>,
) -> Result<BindingEvidence, EnvelopeEvidenceFailure> {
    let EnvelopeEvidenceSpec {
        binding: spec,
        profile,
        namespace,
        major,
        stamp_relation,
        case,
        operation,
        schemas,
        assignment,
        limits,
    } = inputs;
    if schemas.len() != 1 || schemas[0].case != case.case {
        return Err(EnvelopeEvidenceFailure::DuplicateCase);
    }
    if operation.read_cases() != [case.case] || operation.write_cases() != [case.case] {
        return Err(EnvelopeEvidenceFailure::Operation);
    }
    let schema = (schemas[0].schema)().map_err(|_| EnvelopeEvidenceFailure::SchemaProvider)?;
    let (found_namespace, found_stamp) = header(schema, spec.rules)?;
    if found_namespace != namespace.as_str() {
        return Err(EnvelopeEvidenceFailure::Namespace);
    }
    if !crate::declaration::declared_pair_accepts(*major, found_stamp, *stamp_relation) {
        return Err(EnvelopeEvidenceFailure::Major);
    }
    if found_stamp != case.stamp {
        return Err(EnvelopeEvidenceFailure::Major);
    }
    let label = NamespaceLabel::parse(namespace.as_str()).map_err(|_| EnvelopeEvidenceFailure::Namespace)?;
    let registry = assignment().map_err(|_| EnvelopeEvidenceFailure::AssignmentProvider)?;
    if registry
        .theory(&Coordinate::new(label, found_stamp.major(), found_stamp.minor()))
        .is_none()
    {
        return Err(EnvelopeEvidenceFailure::Assignment);
    }
    inspect_envelope_binding(
        spec,
        profile,
        schema,
        limits,
        namespace.as_str(),
        found_stamp.major(),
        found_stamp.minor(),
    )
    .map_err(EnvelopeEvidenceFailure::Structural)
}

#[tracing::instrument(
    name = "rule:observe:spans",
    skip_all,
    fields(
        execution_owner = "ENVELOPE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "declaration_evidence::initialize"
    )
)]
fn initialize<C: Copy + Eq, O: Operation<C>>(
    inputs: &EnvelopeEvidenceSpec<'_, C, O>,
) -> Result<BindingEvidence, EnvelopeEvidenceFailure> {
    collect(inputs)
}

/// Check the declaration's held metadata once before touching caller input.
#[doc(hidden)]
pub fn assert_envelope_evidence<C: Copy + Eq, O: Operation<C>>(
    cell: &EnvelopeEvidenceCell,
    inputs: &EnvelopeEvidenceSpec<'_, C, O>,
) {
    let result = cell.0.get_or_init(|| initialize(inputs));
    match result {
        Ok(_) => {}
        Err(EnvelopeEvidenceFailure::Structural(failure)) => assert_fixed_evidence(&Err(*failure)),
        Err(EnvelopeEvidenceFailure::RuleAssociation) => {
            // (´[PEERNETWORK-inv:xchg:declaration-correspondence]´) An incomplete fixed binding cannot establish correspondence.
            debug_assert!(
                false,
                "inv:xchg:declaration-correspondence: envelope binding incomplete: {result:?}"
            );
        }
        Err(_) => {
            // (´[PEERNETWORK-inv:xchg:declared-envelope-pair]´) The held case, schema, and assignment must name one declared pair.
            debug_assert!(
                false,
                "inv:xchg:declared-envelope-pair: fixed evidence incomplete: {result:?}"
            );
        }
    }
}

/// Check completed canonical bytes under the held schema in debug builds.
#[doc(hidden)]
pub fn assert_envelope_membership(bytes: &[u8], limits: &InstanceLimits, cell: &EnvelopeEvidenceCell) {
    let Some(Ok(binding)) = cell.0.get() else {
        // (´[PEERNETWORK-inv:xchg:document-description]´) Membership cannot be claimed before fixed evidence exists.
        debug_assert!(false, "inv:xchg:document-description: envelope evidence missing");
        return;
    };
    let (membership, evaluation_usage) = fixed_membership_with_usage(bytes, limits, binding);
    match membership {
        FixedMembership::Holds => tracing::event!(
            tracing::Level::DEBUG,
            execution_owner = "ENVELOPE",
            source_item = "assert_envelope_membership",
            outcome = "accepted",
            evaluation_work = evaluation_usage.work,
            evaluation_scratch_bytes = evaluation_usage.allocation_bytes,
            evaluation_allocation_calls = evaluation_usage.allocation_calls
        ),
        FixedMembership::Mismatch => {
            // (´[PEERNETWORK-inv:xchg:document-description]´) A sealed envelope satisfies its held schema.
            debug_assert!(false, "inv:xchg:document-description: sealed envelope mismatch");
        }
        FixedMembership::Unable => tracing::event!(
            tracing::Level::DEBUG,
            execution_owner = "ENVELOPE",
            source_item = "assert_envelope_membership",
            outcome = "skipped",
            evaluation_work = evaluation_usage.work,
            evaluation_scratch_bytes = evaluation_usage.allocation_bytes,
            evaluation_allocation_calls = evaluation_usage.allocation_calls
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{EnvelopeEvidenceCell, EnvelopeEvidenceSpec, assert_envelope_evidence, assert_envelope_membership};
    use crate::{
        AssignmentEvidenceError, CaseEvidence, CaseSpec, Coordinate, NamespaceLabel, NamespaceLiteral, Operation, Registry,
        Theory, Version,
    };
    use pn_cbor_serde::{Mode, NonePolicy, Profile, Repr};
    use pn_cddl_serde::{Schema, SchemaLimits, parse_schema};
    use pn_document::__private::{BindingSpec, FieldKind, FieldPlace, FieldSpec, SchemaEvidenceError};
    use pn_document::InstanceLimits;
    use pn_document::internal::limits::{EvalLimits, ReadLimits, SchemaLimits as EvidenceSchemaLimits};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static UNAVAILABLE_CALLS: AtomicUsize = AtomicUsize::new(0);
    static ABSENT_CALLS: AtomicUsize = AtomicUsize::new(0);

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Case {
        Base,
    }
    struct Policy;
    impl Operation<Case> for Policy {
        fn read_cases(&self) -> &[Case] {
            &[Case::Base]
        }
        fn write_cases(&self) -> &[Case] {
            &[Case::Base]
        }
    }
    const CASE: CaseSpec<Case> = CaseSpec {
        case: Case::Base,
        stamp: Version::new(0, 0, 0),
    };
    const LIMITS: ReadLimits = ReadLimits {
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
    };
    static BINDING: BindingSpec = BindingSpec {
        fields: &[FieldSpec {
            place: FieldPlace::Body(0),
            kind: FieldKind::Boolean,
        }],
        rules: &[],
        repr: Repr::Array,
    };

    fn schema_with(namespace: &str) -> Schema {
        let limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let text = format!(
            "; @pn-envelope 1\n; @pn-namespace \"{namespace}\"\n; @pn-version 0 0 0\nroot = {{0 => \"com.example\", 1 => [0, 0, uint], 2 => [bool]}}"
        );
        parse_schema(&text, limits)
            .expect("fixed schema parses")
            .into_builder(limits)
            .expect("fixed schema builder")
            .finish()
            .expect("fixed schema resolves")
    }
    fn wrong_schema() -> Result<&'static Schema, SchemaEvidenceError> {
        static CELL: OnceLock<Schema> = OnceLock::new();
        let _ = CELL.get_or_init(|| schema_with("com.other"));
        CELL.get().ok_or(SchemaEvidenceError::Provider)
    }
    fn right_schema() -> Result<&'static Schema, SchemaEvidenceError> {
        static CELL: OnceLock<Schema> = OnceLock::new();
        let _ = CELL.get_or_init(|| schema_with("com.example"));
        CELL.get().ok_or(SchemaEvidenceError::Provider)
    }
    fn extra_rule_schema() -> Result<&'static Schema, SchemaEvidenceError> {
        static CELL: OnceLock<Schema> = OnceLock::new();
        let limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let _ = CELL.get_or_init(|| parse_schema(
            "; @pn-envelope 1\n; @pn-namespace \"com.example\"\n; @pn-version 0 0 0\n; @pn-instance-rule rule:identity:common-document-reading\nroot = {0 => \"com.example\", 1 => [0, 0, uint], 2 => [bool]}",
            limits).expect("extra rule syntax").into_builder(limits).expect("extra rule builder")
            .finish().expect("extra rule schema"));
        CELL.get().ok_or(SchemaEvidenceError::Provider)
    }
    fn wrong_body_schema() -> Result<&'static Schema, SchemaEvidenceError> {
        static CELL: OnceLock<Schema> = OnceLock::new();
        let limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let text = "; @pn-envelope 1\n; @pn-namespace \"com.example\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example\", 1 => [0, 0, uint], 2 => [uint]}";
        let _ = CELL.get_or_init(|| {
            parse_schema(text, limits)
                .expect("fixed schema parses")
                .into_builder(limits)
                .expect("fixed schema builder")
                .finish()
                .expect("fixed schema resolves")
        });
        CELL.get().ok_or(SchemaEvidenceError::Provider)
    }
    fn available() -> Result<&'static Registry, AssignmentEvidenceError> {
        static CELL: OnceLock<Registry> = OnceLock::new();
        let _ = CELL.get_or_init(|| {
            let source = "e = {0 => \"com.example\", 1 => [0, 0, uint], 2 => [bool]}";
            let theory = Theory::parse(source).expect("assignable theory");
            let label = NamespaceLabel::parse("com.example").expect("valid namespace");
            let mut registry = Registry::new();
            registry
                .acquire(Coordinate::new(label, 0, 0), theory)
                .expect("held assignment");
            registry
        });
        CELL.get().ok_or(AssignmentEvidenceError::Unavailable)
    }
    fn unavailable() -> Result<&'static Registry, AssignmentEvidenceError> {
        UNAVAILABLE_CALLS.fetch_add(1, Ordering::SeqCst);
        Err(AssignmentEvidenceError::Unavailable)
    }
    fn absent() -> Result<&'static Registry, AssignmentEvidenceError> {
        static CELL: OnceLock<Registry> = OnceLock::new();
        ABSENT_CALLS.fetch_add(1, Ordering::SeqCst);
        let _ = CELL.get_or_init(Registry::new);
        CELL.get().ok_or(AssignmentEvidenceError::Unavailable)
    }
    fn profile() -> Profile {
        Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit)
    }
    fn check(
        cell: &EnvelopeEvidenceCell,
        schema: fn() -> Result<&'static Schema, SchemaEvidenceError>,
        assignment: fn() -> Result<&'static Registry, AssignmentEvidenceError>,
    ) {
        let schemas = [CaseEvidence {
            case: Case::Base,
            schema,
        }];
        let namespace = NamespaceLiteral::checked("com.example").expect("valid literal");
        assert_envelope_evidence(
            cell,
            &EnvelopeEvidenceSpec {
                binding: &BINDING,
                profile: profile(),
                namespace,
                major: 0,
                stamp_relation: crate::StampRelation::SameMajor,
                case: &CASE,
                operation: &Policy,
                schemas: &schemas,
                assignment,
                limits: &LIMITS,
            },
        );
    }

    #[test]
    #[should_panic(expected = "inv:xchg:declaration-correspondence: envelope binding incomplete")]
    /// ´test:unit:unexpected-rule-reaches-first-use-assertion´
    fn unexpected_rule_reaches_first_use_assertion() {
        check(&EnvelopeEvidenceCell::new(), extra_rule_schema, available);
    }

    #[test]
    /// ´test:unit:fixed-pair-disagreement´
    fn fixed_pair_disagreement() {
        let cell = EnvelopeEvidenceCell::new();
        let panic = std::panic::catch_unwind(|| check(&cell, wrong_schema, available)).expect_err("wrong namespace asserts");
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied());
        assert!(message.is_some_and(|text| text.contains("inv:xchg:declared-envelope-pair") && text.contains("Namespace")));
    }

    #[test]
    /// ´test:unit:lazy-pair-evidence´
    fn lazy_pair_evidence() {
        for (assignment, calls) in [
            (
                unavailable as fn() -> Result<&'static Registry, AssignmentEvidenceError>,
                &UNAVAILABLE_CALLS,
            ),
            (
                absent as fn() -> Result<&'static Registry, AssignmentEvidenceError>,
                &ABSENT_CALLS,
            ),
        ] {
            let before = calls.load(Ordering::SeqCst);
            let cell = EnvelopeEvidenceCell::new();
            for _ in 0..2 {
                let panic =
                    std::panic::catch_unwind(|| check(&cell, right_schema, assignment)).expect_err("missing assignment asserts");
                let message = panic
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| panic.downcast_ref::<&str>().copied());
                assert!(message.is_some_and(|text| text.contains("inv:xchg:declared-envelope-pair")));
            }
            assert_eq!(calls.load(Ordering::SeqCst) - before, 1);
        }
    }

    #[test]
    /// ´test:unit:envelope-correspondence-asserts´
    fn envelope_correspondence_asserts() {
        let cell = EnvelopeEvidenceCell::new();
        let panic = std::panic::catch_unwind(|| check(&cell, wrong_body_schema, available)).expect_err("body mismatch asserts");
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied());
        assert!(message.is_some_and(|text| text.contains("inv:xchg:declaration-correspondence")));
    }

    #[test]
    /// ´test:unit:envelope-membership-asserts´
    fn envelope_membership_asserts() {
        let cell = EnvelopeEvidenceCell::new();
        check(&cell, right_schema, available);
        let limits = InstanceLimits::new(
            4096,
            4096,
            4096,
            4096,
            4096,
            4096,
            16,
            pn_cbor_serde::Limits {
                bytes: 4096,
                items: 4096,
                depth: 16,
                scratch: 4096,
                work: 4096,
            },
        );
        let wrong_body = [
            0xa3, 0x00, 0x6b, b'c', b'o', b'm', b'.', b'e', b'x', b'a', b'm', b'p', b'l', b'e', 0x01, 0x83, 0, 0, 0, 0x02, 0x81,
            0x01,
        ];
        let panic = std::panic::catch_unwind(|| assert_envelope_membership(&wrong_body, &limits, &cell))
            .expect_err("body mismatch asserts");
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied());
        assert!(message.is_some_and(|text| text.contains("inv:xchg:document-description")));
    }
}
