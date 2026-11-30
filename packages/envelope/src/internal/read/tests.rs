use super::*;
use crate::internal::descriptor::{AtomSpec, CaseSpec, FieldPlace, FieldSpec, MinorSpec};
use crate::{Coordinate, Theory};
use std::sync::LazyLock;

const SOURCE: &str = "e = {0 => \"com.example\", 1 => [1, 0, uint], 2 => bstr .size 2}";
const INPUT: &[u8] = b"\xa3\x00\x6bcom.example\x01\x83\x01\x00\x00\x02\x42\xab\xcd";
static LABEL: LazyLock<NamespaceLabel> = LazyLock::new(|| NamespaceLabel::parse("com.example").expect("a namespace"));
static FIELDS: [FieldSpec; 1] = [FieldSpec {
    name: "payload",
    place: FieldPlace {
        body_position: None,
        content_key: Some(2),
    },
    atom: AtomSpec { kind: 2, bound: 2 },
    introduced_minor: 0,
}];
static MINORS: [MinorSpec; 1] = [MinorSpec {
    minor: 0,
    fields: &FIELDS,
}];
static MINORS_WITH_MISSING: [MinorSpec; 2] = [
    MinorSpec {
        minor: 0,
        fields: &FIELDS,
    },
    MinorSpec { minor: 1, fields: &[] },
];
static CASES: [CaseSpec; 1] = [CaseSpec {
    name: "V0",
    version: Version::new(1, 0, 0),
}];
static READ_CASES: [Version; 1] = [Version::new(1, 0, 0)];
static DESCRIPTOR: LazyLock<Descriptor> = LazyLock::new(|| Descriptor {
    namespace: &LABEL,
    major: 1,
    minors: &MINORS,
    cases: &CASES,
});
static DESCRIPTOR_WITH_MISSING: LazyLock<Descriptor> = LazyLock::new(|| Descriptor {
    namespace: &LABEL,
    major: 1,
    minors: &MINORS_WITH_MISSING,
    cases: &CASES,
});
static MISSING_OPERATION: LazyLock<OperationSpec> = LazyLock::new(|| OperationSpec {
    name: "Read",
    owner: &DESCRIPTOR_WITH_MISSING,
    write_cases: &[],
    read_cases: &READ_CASES,
});
static OPERATION: LazyLock<OperationSpec> = LazyLock::new(|| OperationSpec {
    name: "Read",
    owner: &DESCRIPTOR,
    write_cases: &[],
    read_cases: &READ_CASES,
});
static HELD: LazyLock<Registry> = LazyLock::new(|| {
    let mut held = Registry::new();
    held.acquire(
        Coordinate::new(LABEL.clone(), 1, 0),
        Theory::parse(SOURCE).expect("held syntax"),
    )
    .expect("held assignment");
    held
});
static EMPTY_HELD: LazyLock<Registry> = LazyLock::new(Registry::new);
static OTHER_DESCRIPTOR: LazyLock<Descriptor> = LazyLock::new(|| Descriptor {
    namespace: &LABEL,
    major: 1,
    minors: &MINORS,
    cases: &CASES,
});
static FOREIGN_OPERATION: LazyLock<OperationSpec> = LazyLock::new(|| OperationSpec {
    name: "Read",
    owner: &OTHER_DESCRIPTOR,
    write_cases: &[],
    read_cases: &READ_CASES,
});

fn policy() -> DocumentReadPolicy {
    DocumentReadPolicy::new(&DESCRIPTOR, &HELD, &OPERATION, None, true).expect("matching policy")
}

struct MockStages {
    first: Stage,
    second: Stage,
    reached: Vec<Stage>,
}

impl MockStages {
    fn fails(&mut self, stage: Stage) -> bool {
        self.reached.push(stage);
        stage == self.first || stage == self.second
    }
}

impl ReadStages for MockStages {
    fn prerequisites(&mut self) -> Result<(), PrerequisiteFailure> {
        (!self.fails(Stage::Prerequisites))
            .then_some(())
            .ok_or(PrerequisiteFailure::UnsupportedOperation)
    }
    fn input(&mut self, _: usize) -> Result<(), ResourceReason> {
        (!self.fails(Stage::Input)).then_some(()).ok_or(ResourceReason::Input)
    }
    fn canonical(&mut self, _: usize) -> Result<(), DecodeError> {
        (!self.fails(Stage::Canonical))
            .then_some(())
            .ok_or(DecodeError::IllFormed { offset: 0 })
    }
    fn header(&mut self) -> Result<(), HeaderFault> {
        (!self.fails(Stage::Header)).then_some(()).ok_or(HeaderFault::Version)
    }
    fn minor(&mut self) -> Result<(), SelectionFault> {
        (!self.fails(Stage::Minor))
            .then_some(())
            .ok_or(SelectionFault::UnofferedMinor)
    }
    fn shape(&mut self, _: ValidatedView<'_>, _: &Theory, _: EvalLimits) -> Result<(), ShapeFailure> {
        (!self.fails(Stage::Shape)).then_some(()).ok_or(ShapeFailure::Work)
    }
    fn instance(&mut self, _: Version) -> Result<(), InstanceFault> {
        (!self.fails(Stage::Instance))
            .then_some(())
            .ok_or(InstanceFault { name: "sample", key: 2 })
    }
    fn patch(&mut self, _: Version) -> Result<(), Version> {
        (!self.fails(Stage::Patch)).then_some(()).ok_or(Version::new(1, 0, 1))
    }
    fn materialize(&mut self, _: ValidatedView<'_>, _: Version, _: usize) -> Result<(), ResourceFailure> {
        (!self.fails(Stage::Materialize)).then_some(()).ok_or(ResourceFailure::Limit)
    }
    fn seal(&mut self, _: Version, _: usize, _: SchemaLimits) -> Result<(), ResourceFailure> {
        (!self.fails(Stage::Sealed)).then_some(()).ok_or(ResourceFailure::Limit)
    }
}

fn limits() -> ReadLimits {
    ReadLimits {
        input_bytes: 64,
        canonical_allocation_bytes: 4096,
        evaluation: EvalLimits {
            scratch_bytes: 64,
            work: 4096,
        },
        typed_allocation_bytes: 64,
        output_bytes: 64,
        schema: SchemaLimits {
            source_bytes: 64,
            output_bytes: 64,
            allocation_bytes: 64,
            evaluation: EvalLimits {
                scratch_bytes: 64,
                work: 64,
            },
        },
    }
}

/// ´test:unit:read-stage-precedence´
#[test]
fn read_stage_precedence() {
    let pairs = [
        (Stage::Prerequisites, Stage::Input),
        (Stage::Input, Stage::Canonical),
        (Stage::Canonical, Stage::Header),
        (Stage::Header, Stage::Shape),
        (Stage::Minor, Stage::Shape),
        (Stage::Shape, Stage::Patch),
        (Stage::Patch, Stage::Materialize),
    ];
    for (first, second) in pairs {
        let mut mock = MockStages {
            first,
            second,
            reached: Vec::new(),
        };
        assert!(drive_read(&policy(), Some(INPUT), &mut mock, limits()).is_err());
        assert_eq!(mock.reached.last(), Some(&first));
        assert!(!mock.reached.contains(&second));
    }

    let passing = || MockStages {
        first: Stage::Sealed,
        second: Stage::Sealed,
        reached: Vec::new(),
    };
    let unsupported = DocumentReadPolicy::new(&DESCRIPTOR, &HELD, &OPERATION, None, false).expect("checked policy");
    assert!(matches!(
        drive_read(&unsupported, Some(INPUT), &mut passing(), limits()),
        Err(ReadFailure::Prerequisite(PrerequisiteFailure::UnsupportedOperation))
    ));
    assert!(matches!(
        drive_read(&policy(), None, &mut passing(), limits()),
        Err(ReadFailure::Prerequisite(PrerequisiteFailure::MissingBytes))
    ));
    let mut short = limits();
    short.input_bytes = 22;
    assert!(matches!(
        drive_read(&policy(), Some(INPUT), &mut passing(), short),
        Err(ReadFailure::Budget(ResourceReason::Input))
    ));
    let mut wrong_namespace = INPUT.to_vec();
    wrong_namespace[13] = b'f';
    assert!(matches!(
        drive_read(&policy(), Some(&wrong_namespace), &mut passing(), limits()),
        Err(ReadFailure::Selection(SelectionFault::Namespace))
    ));
    let mut unassigned = INPUT.to_vec();
    unassigned[17] = 1;
    assert!(matches!(
        drive_read(&policy(), Some(&unassigned), &mut passing(), limits()),
        Err(ReadFailure::Selection(SelectionFault::UnassignedMinor))
    ));
    let mut unoffered_patch = INPUT.to_vec();
    unoffered_patch[18] = 1;
    assert!(matches!(
        drive_read(&policy(), Some(&unoffered_patch), &mut passing(), limits()),
        Err(ReadFailure::Patch(version)) if version == Version::new(1, 0, 1)
    ));
    let mut malformed_shape = unoffered_patch;
    malformed_shape[20] = 0x41;
    malformed_shape.pop();
    assert!(matches!(
        drive_read(&policy(), Some(&malformed_shape), &mut passing(), limits()),
        Err(ReadFailure::Shape(_))
    ));
    assert!(matches!(
        DocumentReadPolicy::new(&DESCRIPTOR, &HELD, &FOREIGN_OPERATION, None, true),
        Err(DefinitionFailure::Unsupported { .. })
    ));
    assert!(matches!(
        DocumentReadPolicy::new(&DESCRIPTOR, &EMPTY_HELD, &OPERATION, None, true),
        Err(DefinitionFailure::MissingRoot)
    ));
    assert!(matches!(
        DocumentReadPolicy::new(&DESCRIPTOR_WITH_MISSING, &HELD, &MISSING_OPERATION, None, true),
        Err(DefinitionFailure::MissingRoot)
    ));
}

/// The moved reader preserves the distinct scratch and work causes for one bounded input.
/// ´test:unit:moved-budget-cause´
#[test]
fn moved_budget_cause() {
    let mut passing = MockStages {
        first: Stage::Sealed,
        second: Stage::Sealed,
        reached: Vec::new(),
    };
    let mut no_scratch = limits();
    no_scratch.evaluation.scratch_bytes = 0;
    assert!(matches!(
        drive_read(&policy(), Some(INPUT), &mut passing, no_scratch),
        Err(ReadFailure::Budget(ResourceReason::EvaluatorStorage))
    ));
    let mut no_work = limits();
    no_work.evaluation.work = 1;
    assert!(matches!(
        drive_read(&policy(), Some(INPUT), &mut passing, no_work),
        Err(ReadFailure::Budget(ResourceReason::EvaluatorWork))
    ));
}

/// ´test:unit:canonical-tail-precedes-header´
#[test]
fn canonical_tail_precedes_header() {
    let mut wrong_header = INPUT.to_vec();
    let end_of_label = 3 + b"com.example".len() - 1;
    wrong_header[end_of_label] = b'y';
    wrong_header.push(0x00);
    let mut mock = MockStages {
        first: Stage::Sealed,
        second: Stage::Sealed,
        reached: Vec::new(),
    };
    let refusal = drive_read(&policy(), Some(&wrong_header), &mut mock, limits());
    assert!(matches!(
        refusal,
        Err(ReadFailure::Canonical(DecodeError::TrailingBytes { .. }))
    ));
    assert!(!mock.reached.contains(&Stage::Header));
}

/// ´test:unit:premature-materialization-panics´
#[test]
#[should_panic(expected = "inv:xchg:document-stage: read stage order")]
fn premature_materialization_panics() {
    let mut driver = StageDriver::new();
    driver
        .advance(Stage::Materialize)
        .expect("the mock skips the required shape and patch checks");
}
