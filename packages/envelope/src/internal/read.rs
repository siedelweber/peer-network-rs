//! Ordered stages and typed refusals for exact structural reading.
//!
//! This driver owns the order and selected-theory membership. A document
//! family supplies the remaining stage work when its materialization exists.

use super::descriptor::{Descriptor, OperationSpec};
use crate::decode::CanonicalUsage;
use crate::decode::view::{ValidatedView, validate_view};
use crate::error::DecodeError;
use crate::registry::Registry;
use crate::theory::Theory;
use crate::{NamespaceLabel, Version};
use pn_document::evaluation::borrowed::{
    BorrowedTheory, DefinitionFailure, EvalWorkspace, ShapeFailure, prepare_borrowed, satisfies_view,
};
use pn_document::internal::budget::{AllocationLedger, ResourceFailure};
use pn_document::internal::limits::{EvalLimits, EvalUsage, ReadLimits, SchemaLimits};

/// The order in which a byte read may gain authority to seal a value.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    /// Validate fixed operation prerequisites.
    Prerequisites,
    /// Admit input bytes.
    Input,
    /// Complete canonical validation.
    Canonical,
    /// Read the envelope header.
    Header,
    /// Select a held minor.
    Minor,
    /// Validate the complete borrowed shape.
    Shape,
    /// Evaluate instance predicates.
    Instance,
    /// Select the exact patch.
    Patch,
    /// Materialize owned fields.
    Materialize,
    /// Publish a complete result.
    Sealed,
}

/// No stage may skip an earlier check or move backward.
#[doc(hidden)]
#[must_use]
pub const fn stage_allows(current: Stage, next: Stage) -> bool {
    (next as u8) == (current as u8) + 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrerequisiteFailure {
    UnsupportedOperation,
    MissingBytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResourceReason {
    Input,
    CanonicalAllocation,
    EvaluatorWork,
    EvaluatorStorage,
    Reservation,
    Representation,
    TypedAllocation,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeaderFault {
    Map,
    Key,
    Namespace,
    Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectionFault {
    Namespace,
    UnheldMajor,
    UnassignedMinor,
    UnofferedMinor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InstanceFault {
    pub(crate) name: &'static str,
    pub(crate) key: u64,
}

impl std::fmt::Display for InstanceFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at key {}", self.name, self.key)
    }
}

/// The refusal belongs to the first stage that did not complete.
#[derive(Debug)]
pub(crate) enum ReadFailure {
    Prerequisite(PrerequisiteFailure),
    Budget(ResourceReason),
    Canonical(DecodeError),
    Header(HeaderFault),
    Selection(SelectionFault),
    Shape(ShapeFailure),
    Instance(InstanceFault),
    Patch(Version),
    InternalDefect,
}

impl std::fmt::Display for ReadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Prerequisite(cause) => write!(f, "prerequisite {cause:?}"),
            Self::Budget(cause) => write!(f, "resource {cause:?}"),
            Self::Canonical(cause) => write!(f, "canonical {cause}"),
            Self::Header(cause) => write!(f, "header {cause:?}"),
            Self::Selection(cause) => write!(f, "selection {cause:?}"),
            Self::Shape(cause) => write!(f, "shape {cause:?}"),
            Self::Instance(cause) => write!(f, "instance {cause}"),
            Self::Patch(version) => write!(f, "patch {}.{}.{}", version.major(), version.minor(), version.patch()),
            Self::InternalDefect => f.write_str("internal stage-order defect"),
        }
    }
}

/// A checked operation/descriptor pairing and the exact cases it offers.
pub(crate) struct DocumentReadPolicy {
    namespace: &'static NamespaceLabel,
    major: u64,
    offered_minors: &'static [super::descriptor::MinorSpec],
    offered_cases: &'static [super::descriptor::CaseSpec],
    operation: &'static OperationSpec,
    protocol_bytes: Option<usize>,
    caller_supported: bool,
    held: &'static Registry,
    prepared: Vec<(u64, BorrowedTheory<'static>)>,
}

impl DocumentReadPolicy {
    pub(crate) const fn namespace(&self) -> &'static NamespaceLabel {
        self.namespace
    }
    pub(crate) const fn major(&self) -> u64 {
        self.major
    }
    pub(crate) const fn offered_minors(&self) -> &'static [super::descriptor::MinorSpec] {
        self.offered_minors
    }
    pub(crate) const fn offered_cases(&self) -> &'static [super::descriptor::CaseSpec] {
        self.offered_cases
    }
    pub(crate) const fn operation(&self) -> &'static OperationSpec {
        self.operation
    }
    pub(crate) const fn protocol_bytes(&self) -> Option<usize> {
        self.protocol_bytes
    }
    pub(crate) const fn caller_supported(&self) -> bool {
        self.caller_supported
    }

    // Justified: only the staged reader tests create a policy until the first document family provides a library caller.
    #[allow(dead_code)]
    pub(crate) fn new(
        descriptor: &'static Descriptor,
        held: &'static Registry,
        operation: &'static OperationSpec,
        protocol_bytes: Option<usize>,
        caller_supported: bool,
    ) -> Result<Self, DefinitionFailure> {
        if !std::ptr::eq(operation.owner, descriptor) || operation.read_cases.is_empty() || operation.name.is_empty() {
            return Err(DefinitionFailure::Unsupported { offset: 0 });
        }
        for minor in descriptor.minors {
            for (index, field) in minor.fields.iter().enumerate() {
                let place_is_unique = field.place.body_position.is_some() != field.place.content_key.is_some();
                let atom_is_bounded = field.atom.kind <= 3 && (field.atom.kind >= 2 || field.atom.bound == 0);
                if field.name.is_empty() || !place_is_unique || !atom_is_bounded || field.introduced_minor > minor.minor {
                    return Err(DefinitionFailure::Unsupported { offset: index });
                }
                if minor.fields[..index].iter().any(|earlier| earlier.place == field.place) {
                    return Err(DefinitionFailure::Unsupported { offset: index });
                }
            }
        }
        for (index, case) in descriptor.cases.iter().enumerate() {
            if case.name.is_empty()
                || case.version.major() != descriptor.major
                || !descriptor.minors.iter().any(|minor| minor.minor == case.version.minor())
                || descriptor.cases[..index]
                    .iter()
                    .any(|earlier| earlier.name == case.name || earlier.version == case.version)
            {
                return Err(DefinitionFailure::Unsupported { offset: index });
            }
        }
        let holding = held
            .holding(descriptor.namespace, descriptor.major)
            .ok_or(DefinitionFailure::MissingRoot)?;
        let mut prepared = Vec::new();
        for minor in descriptor.minors {
            let theory = holding.theory(minor.minor).ok_or(DefinitionFailure::MissingRoot)?;
            prepared.push((minor.minor, prepare_borrowed(&theory.prepared)?));
        }
        for version in operation.read_cases.iter().chain(operation.write_cases) {
            if version.major() != descriptor.major || !descriptor.cases.iter().any(|case| case.version == *version) {
                return Err(DefinitionFailure::Unsupported { offset: 0 });
            }
        }
        Ok(Self {
            namespace: descriptor.namespace,
            major: descriptor.major,
            offered_minors: descriptor.minors,
            offered_cases: descriptor.cases,
            operation,
            protocol_bytes,
            caller_supported,
            held,
            prepared,
        })
    }

    pub(crate) fn allows_patch(&self, version: Version) -> bool {
        self.offered_cases().iter().any(|case| case.version == version) && self.operation().read_cases.contains(&version)
    }
}

struct Header<'a> {
    namespace: &'a str,
    version: Version,
}

fn header_item(view: ValidatedView<'_>) -> Result<Header<'_>, HeaderFault> {
    let root = view.root().map_err(|_| HeaderFault::Map)?;
    let head = root.head().map_err(|_| HeaderFault::Map)?;
    if head.major != 5 {
        return Err(HeaderFault::Map);
    }
    let mut namespace = None;
    let mut version = None;
    let mut children = root.children().map_err(|_| HeaderFault::Map)?;
    for _ in 0..head.argument {
        let key = children.next().ok_or(HeaderFault::Key)?.map_err(|_| HeaderFault::Key)?;
        let value = children.next().ok_or(HeaderFault::Key)?.map_err(|_| HeaderFault::Key)?;
        let key_head = key.head().map_err(|_| HeaderFault::Key)?;
        if key_head.major != 0 {
            continue;
        }
        match key_head.argument {
            0 => {
                if value.head().map_err(|_| HeaderFault::Namespace)?.major != 3 {
                    return Err(HeaderFault::Namespace);
                }
                let text = std::str::from_utf8(value.payload().map_err(|_| HeaderFault::Namespace)?)
                    .map_err(|_| HeaderFault::Namespace)?;
                namespace = Some(text);
            }
            1 => {
                let head = value.head().map_err(|_| HeaderFault::Version)?;
                if head.major != 4 || head.argument != 3 {
                    return Err(HeaderFault::Version);
                }
                let mut parts = value.children().map_err(|_| HeaderFault::Version)?;
                let mut number = || -> Result<u64, HeaderFault> {
                    let child = parts.next().ok_or(HeaderFault::Version)?.map_err(|_| HeaderFault::Version)?;
                    let head = child.head().map_err(|_| HeaderFault::Version)?;
                    (head.major == 0).then_some(head.argument).ok_or(HeaderFault::Version)
                };
                version = Some(Version::new(number()?, number()?, number()?));
            }
            _ => {}
        }
        if namespace.is_some() && version.is_some() {
            break;
        }
    }
    Ok(Header {
        namespace: namespace.ok_or(HeaderFault::Key)?,
        version: version.ok_or(HeaderFault::Key)?,
    })
}

fn selected_theory(policy: &DocumentReadPolicy, header: &Header<'_>) -> Result<&'static Theory, SelectionFault> {
    if header.namespace != policy.namespace().as_str() {
        return Err(SelectionFault::Namespace);
    }
    let holding = policy
        .held
        .holding(policy.namespace(), header.version.major())
        .ok_or(SelectionFault::UnheldMajor)?;
    let theory = holding
        .theory(header.version.minor())
        .ok_or(SelectionFault::UnassignedMinor)?;
    if header.version.major() != policy.major()
        || !policy
            .offered_minors()
            .iter()
            .any(|minor| minor.minor == header.version.minor())
        || !policy
            .operation()
            .read_cases
            .iter()
            .any(|case| case.minor() == header.version.minor())
    {
        return Err(SelectionFault::UnofferedMinor);
    }
    Ok(theory)
}

/// A family supplies its checks at each boundary after the driver's own work.
pub(crate) trait ReadStages {
    fn prerequisites(&mut self) -> Result<(), PrerequisiteFailure>;
    fn input(&mut self, ceiling: usize) -> Result<(), ResourceReason>;
    fn canonical(&mut self, allocation_ceiling: usize) -> Result<(), DecodeError>;
    fn header(&mut self) -> Result<(), HeaderFault>;
    fn minor(&mut self) -> Result<(), SelectionFault>;
    fn shape(&mut self, view: ValidatedView<'_>, theory: &Theory, limits: EvalLimits) -> Result<(), ShapeFailure>;
    fn instance(&mut self, version: Version) -> Result<(), InstanceFault>;
    fn patch(&mut self, version: Version) -> Result<(), Version>;
    fn materialize(
        &mut self,
        view: ValidatedView<'_>,
        version: Version,
        allocation_ceiling: usize,
    ) -> Result<(), ResourceFailure>;
    fn seal(&mut self, version: Version, output_ceiling: usize, schema: SchemaLimits) -> Result<(), ResourceFailure>;
}

struct StageDriver {
    current: Stage,
}

impl StageDriver {
    const fn new() -> Self {
        Self {
            current: Stage::Prerequisites,
        }
    }

    fn advance(&mut self, next: Stage) -> Result<(), ReadFailure> {
        // (´[PEERNETWORK-inv:xchg:document-stage]´) A read cannot seal after skipping an earlier stage.
        debug_assert!(stage_allows(self.current, next), "inv:xchg:document-stage: read stage order");
        if !stage_allows(self.current, next) {
            return Err(ReadFailure::InternalDefect);
        }
        self.current = next;
        Ok(())
    }

    fn seal(&mut self) -> Result<(), ReadFailure> {
        self.advance(Stage::Sealed)
    }
}

/// Run the one precedence chain before lending a materialized value.
// Justified: only the stage-order tests call this driver until a document family's reader supplies the stage work.
#[allow(dead_code)]
pub(crate) fn drive_read(
    policy: &DocumentReadPolicy,
    input: Option<&[u8]>,
    steps: &mut impl ReadStages,
    limits: ReadLimits,
) -> Result<(), ReadFailure> {
    let mut driver = StageDriver::new();
    if !policy.caller_supported() {
        return Err(ReadFailure::Prerequisite(PrerequisiteFailure::UnsupportedOperation));
    }
    let input = input.ok_or(ReadFailure::Prerequisite(PrerequisiteFailure::MissingBytes))?;
    steps.prerequisites().map_err(ReadFailure::Prerequisite)?;
    driver.advance(Stage::Input)?;
    if input.len() > limits.input_bytes || policy.protocol_bytes().is_some_and(|limit| input.len() > limit) {
        return Err(ReadFailure::Budget(ResourceReason::Input));
    }
    steps.input(limits.input_bytes).map_err(ReadFailure::Budget)?;
    driver.advance(Stage::Canonical)?;
    let mut canonical_usage = CanonicalUsage::default();
    let view = validate_view(input, limits.canonical_allocation_bytes, &mut canonical_usage).map_err(|error| match error {
        DecodeError::CanonicalLimit { .. } | DecodeError::CanonicalAllocation { .. } => {
            ReadFailure::Budget(ResourceReason::CanonicalAllocation)
        }
        other => ReadFailure::Canonical(other),
    })?;
    steps
        .canonical(limits.canonical_allocation_bytes)
        .map_err(ReadFailure::Canonical)?;
    driver.advance(Stage::Header)?;
    let header = header_item(view).map_err(ReadFailure::Header)?;
    steps.header().map_err(ReadFailure::Header)?;
    driver.advance(Stage::Minor)?;
    let theory = selected_theory(policy, &header).map_err(ReadFailure::Selection)?;
    steps.minor().map_err(ReadFailure::Selection)?;
    driver.advance(Stage::Shape)?;
    let prepared = policy
        .prepared
        .iter()
        .find(|(minor, _)| *minor == header.version.minor())
        .map(|(_, prepared)| prepared)
        .ok_or(ReadFailure::InternalDefect)?;
    let mut ledger = AllocationLedger::new(limits.evaluation.scratch_bytes);
    let mut workspace = EvalWorkspace::reserve(prepared, &mut ledger).map_err(|failure| match failure {
        ResourceFailure::Representation => ReadFailure::Budget(ResourceReason::Representation),
        ResourceFailure::Reservation => ReadFailure::Budget(ResourceReason::Reservation),
        ResourceFailure::Limit | ResourceFailure::Allocation => ReadFailure::Budget(ResourceReason::EvaluatorStorage),
    })?;
    let mut usage = EvalUsage::default();
    satisfies_view(prepared, view, &mut workspace, limits.evaluation, &mut usage).map_err(shape_refusal)?;
    steps.shape(view, theory, limits.evaluation).map_err(shape_refusal)?;
    driver.advance(Stage::Instance)?;
    steps.instance(header.version).map_err(ReadFailure::Instance)?;
    driver.advance(Stage::Patch)?;
    if !policy.allows_patch(header.version) {
        return Err(ReadFailure::Patch(header.version));
    }
    steps.patch(header.version).map_err(ReadFailure::Patch)?;
    driver.advance(Stage::Materialize)?;
    steps
        .materialize(view, header.version, limits.typed_allocation_bytes)
        .map_err(|failure| match failure {
            ResourceFailure::Representation => ReadFailure::Budget(ResourceReason::Representation),
            ResourceFailure::Reservation => ReadFailure::Budget(ResourceReason::Reservation),
            ResourceFailure::Limit | ResourceFailure::Allocation => ReadFailure::Budget(ResourceReason::TypedAllocation),
        })?;
    steps
        .seal(header.version, limits.output_bytes, limits.schema)
        .map_err(|_| ReadFailure::Budget(ResourceReason::Output))?;
    driver.seal()
}

fn shape_refusal(failure: ShapeFailure) -> ReadFailure {
    match failure {
        ShapeFailure::Work => ReadFailure::Budget(ResourceReason::EvaluatorWork),
        ShapeFailure::Resource(ResourceFailure::Representation) => ReadFailure::Budget(ResourceReason::Representation),
        ShapeFailure::Resource(ResourceFailure::Reservation) => ReadFailure::Budget(ResourceReason::Reservation),
        ShapeFailure::Resource(_) => ReadFailure::Budget(ResourceReason::EvaluatorStorage),
        other => ReadFailure::Shape(other),
    }
}

#[cfg(test)]
mod tests;
