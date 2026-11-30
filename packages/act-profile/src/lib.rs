//! Pure act-profile projections and comparison with supplied recorded anchors.
//! No matching result authenticates its anchor or generates entropy.
//! (´def:profile:scope´)

mod projection;
pub mod v2;
pub mod v3;
pub use projection::body_from_projection;

use pn_interchange::{Array, Bytes, EncodingUsage, Negative, Text, Value};
use pn_records::commitments::{ContentCommitment, DependencyCommitment, ProposalCommitment};
use pn_records::{ActId, CandidateLeg, Layout, PublicReference, Role, StructuralBody};
use sha2::{Digest, Sha256};

/// Permanent proposal recipe, including its two unpublished intermediates.
/// (´def:profile:recipes´)
pub const PROPOSAL_RECIPE: &str = "pn-act-profile/act-proposal/v1";
/// Permanent content recipe.
/// (´def:profile:recipes´)
pub const CONTENT_RECIPE: &str = "pn-act-profile/act-content/v1";
/// Permanent dependency recipe.
/// (´def:profile:recipes´)
pub const DEPENDENCY_RECIPE: &str = "pn-act-profile/act-dependency/v1";

/// Original authored carriage request, never inferred from later removal.
/// (´def:profile:body´)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentRequest {
    FullEmpty,
    Full,
    Reduced,
}
/// Original authored dependency request.
/// (´def:profile:body´)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependencyRequest {
    FullEmpty,
    Full,
    Tombstoned,
}

/// Public authored fields; no opening projection or host-attached field occurs.
/// Structural equality preserves every authored integer pair exactly.
/// (´def:profile:body´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposalBody {
    pub id: ActId,
    pub body: StructuralBody,
    pub legs: Vec<CandidateLeg>,
    pub protocol_references: Vec<PublicReference>,
    pub content: ContentRequest,
    pub dependency: DependencyRequest,
}

/// Ordinary dependency material for commitment computation.
/// Its list is opened publicly only after a successful explicit opening check.
/// (´def:profile:private-inputs´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyIds(pub Vec<ActId>);

/// Content-free representation or binding refusal.
/// (´def:profile:scope´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    #[error("unsupported act-profile representation")]
    Representation,
    #[error("act-profile bound exceeded")]
    Bound,
    #[error("unsupported commitment recipe")]
    Recipe,
    #[error("supplied opening differs from supplied recorded commitment")]
    Mismatch,
}

fn text(s: &str) -> Value {
    Value::Text(Text::from(s.to_owned()))
}
fn array(v: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(Array::new(v))
}
fn identifier(id: &ActId) -> Value {
    array([text("act"), text(&id.author), Value::Unsigned(id.sequence), text(&id.family)])
}
fn public(v: Value) -> Value {
    v
}
fn bytes(v: impl Into<Vec<u8>>) -> Value {
    Value::Bytes(Bytes::from(v.into()))
}
fn address(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("pn-devnet-v1/") else {
        return false;
    };
    let Some((run, target)) = rest.split_once('/') else {
        return false;
    };
    [run, target]
        .iter()
        .all(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}
fn valid_id(id: &ActId) -> bool {
    address(&id.author) && schema(&id.family).is_some()
}
fn schema(family: &str) -> Option<(Layout, &'static [(&'static str, bool)])> {
    use Layout::{Binary as B, Paired as P};
    Some(match family {
        "Registration" | "Withdraw" | "Rescind" | "Leave" => (B, &[]),
        "Publish" | "Owner" => (B, &[("attachment", false)]),
        "Opinion" => (B, &[("polarity", false), ("reaction", false)]),
        "Affinity" => (B, &[("association", false), ("attraction", false)]),
        "Join Request" => (B, &[("formality", false), ("urgency", false)]),
        "Accept" | "Ratify" => (B, &[("comfort", false), ("equity", false)]),
        "Participant" => (
            P,
            &[("continuity", true), ("interactivity", false), ("responsibility", false)],
        ),
        "Invitation" => (P, &[("formality", false), ("relevance", true), ("urgency", false)]),
        "De-invite" => (P, &[]),
        "Tag" => (P, &[("confidence", true), ("relevance", false)]),
        "Review" | "Reference" => (P, &[("effort", false), ("enthusiasm", false)]),
        "Bid" => (P, &[("generosity", false), ("urgency", true)]),
        "Send" => (P, &[("importance", false)]),
        _ => return None,
    })
}
fn reference(r: &PublicReference) -> Result<Value, ProfileError> {
    Ok(match r {
        PublicReference::Act(id) if valid_id(id) => identifier(id),
        PublicReference::Edge(edge) if valid_id(&edge.act) => {
            array([text("record"), identifier(&edge.act), text(role(edge.role))])
        }
        PublicReference::Minted(id) if valid_id(id) => array([text("mint"), identifier(id)]),
        PublicReference::Named { namespace, name }
            if ((namespace == "addr" || namespace == "prof") && address(name))
                || (namespace == "name" && !name.is_empty() && name.len() <= 1024) =>
        {
            array([text("named"), text(namespace), text(name)])
        }
        _ => return Err(ProfileError::Representation),
    })
}
fn role(role: Role) -> &'static str {
    match role {
        Role::Binary => "binary",
        Role::A => "A",
        Role::T => "T",
    }
}

fn hash(recipe: &str, tag: &str, fields: Vec<Value>) -> Result<Vec<u8>, ProfileError> {
    hash_with_limits(recipe, tag, fields, 2_097_152, 2_097_152)
}

fn hash_with_limits(
    recipe: &str,
    tag: &str,
    fields: Vec<Value>,
    encoded_value_limit: usize,
    allocation_limit: usize,
) -> Result<Vec<u8>, ProfileError> {
    let value = array([text(tag), array(fields)]);
    let mut usage = EncodingUsage::default();
    let bytes = value
        .to_canonical_bytes_budgeted(allocation_limit, &mut usage, |_| Ok(()))
        .map_err(|_| ProfileError::Bound)?;
    if bytes.len() > encoded_value_limit {
        return Err(ProfileError::Bound);
    }
    let mut h = Sha256::new();
    h.update(recipe.as_bytes());
    h.update([0]);
    h.update(bytes);
    Ok(h.finalize().to_vec())
}

fn author_blinding_value_format(id: &ActId, author_blinding_value: &[u8]) -> Result<(), ProfileError> {
    let bytes = author_blinding_value;
    if bytes.len() != 40 || bytes[..8] != id.sequence.to_be_bytes() {
        return Err(ProfileError::Representation);
    }
    Ok(())
}
fn host_blinding_value_format(host_blinding_value: &[u8]) -> Result<(), ProfileError> {
    if host_blinding_value.len() != 48 {
        return Err(ProfileError::Representation);
    }
    Ok(())
}
fn payload_length(payload: &[u8]) -> Result<usize, ProfileError> {
    let len = payload.len();
    if len > 65_536 {
        return Err(ProfileError::Bound);
    }
    Ok(len)
}

fn dependencies(list: &DependencyIds, forbidden: Option<&ActId>) -> Result<(Value, usize), ProfileError> {
    let ids = &list.0;
    if ids.len() > 1024 {
        return Err(ProfileError::Bound);
    }
    if ids.iter().any(|id| !valid_id(id) || forbidden == Some(id)) || ids.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(ProfileError::Representation);
    }
    let values: Vec<_> = ids.iter().map(identifier).collect();
    let value = array(values);
    // Fixed-length authors and the closed family vocabulary imply fewer than
    // 262144 canonical bytes at the independent 1024-identifier count bound.
    Ok((value, ids.len()))
}

fn publish(digest: &[u8]) -> Result<[u8; 32], ProfileError> {
    digest.try_into().map_err(|_| ProfileError::Representation)
}

fn proposal_anchor(p: &ProposalCommitment) -> Result<Value, ProfileError> {
    if p.recipe != PROPOSAL_RECIPE {
        return Err(ProfileError::Recipe);
    }
    Ok(public(Value::Bytes(Bytes::from(p.bytes.to_vec()))))
}

// Every i64 is a CBOR integer: the negative argument is -1 minus the value.
fn signed_i64(value: i64) -> Value {
    if value >= 0 {
        Value::Unsigned(value.cast_unsigned())
    } else {
        Value::Negative(Negative::from_argument((-1 - value).cast_unsigned()))
    }
}

fn quantities_projection(
    quantities: &[(String, pn_records::Quantity)],
    coordinates: &[(&str, bool)],
) -> Result<Value, ProfileError> {
    let mut expected = Vec::new();
    for &(name, nonnegative) in coordinates {
        let denominator = format!("{name}.denominator");
        let numerator = format!("{name}.numerator");
        let d = quantities
            .iter()
            .find(|(key, _)| key == &denominator)
            .ok_or(ProfileError::Representation)?
            .1
            .value;
        let n = quantities
            .iter()
            .find(|(key, _)| key == &numerator)
            .ok_or(ProfileError::Representation)?
            .1
            .value;
        if d <= 0 || i128::from(n).abs() > i128::from(d) || (nonnegative && n < 0) {
            return Err(ProfileError::Representation);
        }
        expected.extend([denominator, numerator]);
    }
    expected.sort();
    if quantities.len() != expected.len()
        || quantities
            .iter()
            .zip(&expected)
            .any(|((key, q), want)| key != want || q.unit != "one" || q.vintage != 0)
    {
        return Err(ProfileError::Representation);
    }
    let values = quantities
        .iter()
        .map(|(name, q)| array([text(name), signed_i64(q.value), text(&q.unit), Value::Unsigned(q.vintage)]));
    Ok(array(values))
}

fn license_projection(
    id: &ActId,
    legs: &[CandidateLeg],
    license: Option<&pn_records::LicenseQualifiers>,
) -> Result<Value, ProfileError> {
    let own_mint = legs.iter().any(|leg| leg.target == PublicReference::Minted(id.clone()));
    if license.is_some() != (id.family == "Publish" && own_mint) {
        return Err(ProfileError::Representation);
    }
    let license = match license {
        None => Value::Null,
        Some(license) => {
            let mut degrees = Vec::new();
            for d in [license.attribution, license.provenance] {
                if d.denominator <= 0 || d.numerator < 0 || d.numerator > d.denominator {
                    return Err(ProfileError::Representation);
                }
                degrees.push(array([
                    Value::Unsigned(d.numerator.unsigned_abs()),
                    Value::Unsigned(d.denominator.unsigned_abs()),
                ]));
            }
            array(degrees)
        }
    };
    Ok(license)
}

/// Encode the public version-one proposal body through its sole admitted projection.
/// # Errors
/// Refuses unsupported shapes and the profile's component and byte bounds.
/// # Panics
/// Panics only if an i64 fails to fit the interchange integer domain, which its
/// constructor's declared range cannot arrange.
/// (´def:profile:body´)
#[tracing::instrument(
    name = "def:profile:body",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "ACTPROFILE",
        claim_label = "def:profile:body",
        source_item = "body_projection"
    ),
    ret
)]
pub fn body_projection(input: &ProposalBody) -> Result<Value, ProfileError> {
    let ProposalBody {
        id,
        body,
        legs,
        protocol_references,
        content,
        dependency,
    } = input;
    let StructuralBody {
        settlement,
        license,
        asserted_parents,
        layout,
        quantities,
    } = body;
    if !valid_id(id) || !protocol_references.is_empty() {
        return Err(ProfileError::Representation);
    }
    let (shape, coordinates) = schema(&id.family).ok_or(ProfileError::Representation)?;
    if *layout != shape || asserted_parents.len() > 1024 || quantities.len() > 6 {
        return Err(ProfileError::Bound);
    }
    if asserted_parents.iter().any(|parent| !valid_id(parent) || parent == id)
        || asserted_parents.windows(2).any(|p| p[0] >= p[1])
    {
        return Err(ProfileError::Representation);
    }
    let roles: &[Role] = match layout {
        Layout::Binary => &[Role::Binary],
        Layout::Paired => &[Role::A, Role::T],
    };
    if legs.len() != roles.len()
        || legs
            .iter()
            .zip(roles)
            .any(|(leg, role)| leg.id.act != *id || leg.id.role != *role || leg.removal.is_some())
    {
        return Err(ProfileError::Representation);
    }
    if legs[0].source
        != (PublicReference::Named {
            namespace: "addr".into(),
            name: id.author.clone(),
        })
        || (*layout == Layout::Paired && legs[0].target != legs[1].source)
    {
        return Err(ProfileError::Representation);
    }
    let values = quantities_projection(quantities, coordinates)?;
    let license = license_projection(id, legs, license.as_ref())?;
    let settlement = match (id.family.as_str(), settlement) {
        ("Accept", Some(pn_records::SettlementReferences::Accept { settles })) if valid_id(settles) => {
            array([text("Accept"), identifier(settles)])
        }
        ("Ratify", Some(pn_records::SettlementReferences::Ratify { settles, accepts }))
            if valid_id(settles) && valid_id(accepts) =>
        {
            array([text("Ratify"), identifier(settles), identifier(accepts)])
        }
        ("Accept" | "Ratify", _) => return Err(ProfileError::Representation),
        (_, None) => Value::Null,
        _ => return Err(ProfileError::Representation),
    };
    let legs = legs
        .iter()
        .map(|leg| {
            Ok(array([
                text(role(leg.id.role)),
                reference(&leg.source)?,
                reference(&leg.target)?,
            ]))
        })
        .collect::<Result<Vec<_>, ProfileError>>()?;
    let value = array([
        identifier(id),
        text(match layout {
            Layout::Binary => "binary",
            Layout::Paired => "paired",
        }),
        array(legs),
        values,
        license,
        array(asserted_parents.iter().map(identifier)),
        array([]),
        settlement,
        text(match content {
            ContentRequest::FullEmpty => "full-empty",
            ContentRequest::Full => "full",
            ContentRequest::Reduced => "reduced",
        }),
        text(match dependency {
            DependencyRequest::FullEmpty => "full-empty",
            DependencyRequest::Full => "full",
            DependencyRequest::Tombstoned => "tombstoned",
        }),
    ]);
    if value.canonical_len() > 1_048_576 {
        return Err(ProfileError::Bound);
    }
    Ok(value)
}

/// Compute the Actor proposal from ordinary domain inputs and pre-digests.
/// Authored integer pairs are committed exactly, never reduced as rationals.
/// # Errors
/// Refuses profile shape, request/opening disagreement, bounds or author blinding-value format.
/// # Panics
/// Panics only if an i64 fails to fit the interchange integer domain, which its
/// constructor's declared range cannot arrange.
/// (´def:profile:recipes´)
#[tracing::instrument(
    name = "amend:decomposition:act-profile",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "ROOT",
        claim_label = "amend:decomposition:act-profile",
        source_item = "proposal_commitment"
    ),
    ret
)]
pub fn proposal_commitment(
    body: &ProposalBody,
    author_proposal_blinding_value: &[u8],
    payload: &[u8],
    list: &DependencyIds,
) -> Result<ProposalCommitment, ProfileError> {
    let projected = body_projection(body)?;
    author_blinding_value_format(&body.id, author_proposal_blinding_value)?;
    let ylen = payload_length(payload)?;
    let (d, dlen) = dependencies(list, Some(&body.id))?;
    if matches!(body.content, ContentRequest::FullEmpty) && ylen != 0
        || matches!(body.content, ContentRequest::Full) && ylen == 0
        || matches!(body.dependency, DependencyRequest::FullEmpty) && dlen != 0
        || matches!(body.dependency, DependencyRequest::Full) && dlen == 0
    {
        return Err(ProfileError::Representation);
    }
    let content = hash(
        PROPOSAL_RECIPE,
        "PN-content-pre-v1",
        vec![
            public(identifier(&body.id)),
            bytes(author_proposal_blinding_value),
            bytes(payload),
        ],
    )?;
    let dependency = hash(
        PROPOSAL_RECIPE,
        "PN-dependency-pre-v1",
        vec![public(identifier(&body.id)), bytes(author_proposal_blinding_value), d],
    )?;
    let result = hash(
        PROPOSAL_RECIPE,
        "PN-act-proposal-v1",
        vec![public(projected), bytes(content), bytes(dependency)],
    )?;
    Ok(ProposalCommitment {
        recipe: PROPOSAL_RECIPE.into(),
        bytes: publish(&result)?,
    })
}

/// Proposal digest produced by this profile from its body and supplied openings.
/// The private field admits no supplied digest, and makes no entropy claim.
/// (´def:profile:recipes´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputedProposalCommitment(ProposalCommitment);
impl ComputedProposalCommitment {
    /// Borrow the public commitment for recording; provenance is not retained by a copy.
    /// (´def:profile:recipes´)
    #[must_use]
    #[tracing::instrument(
        name = "def:profile:recipes",
        fields(
            execution_owner = "ACTPROFILE",
            claim_owner = "ACTPROFILE",
            claim_label = "def:profile:recipes",
            source_item = "ComputedProposalCommitment::as_recorded"
        ),
        ret
    )]
    pub fn as_recorded(&self) -> &ProposalCommitment {
        &self.0
    }
}

/// Compute P and retain the fact that the profile computed it from these openings.
/// # Errors
/// Preserves the proposal recipe's representation and bound refusals.
/// # Panics
/// Panics only if an i64 does not fit the wider interchange integer domain.
/// (´def:profile:recipes´)
#[tracing::instrument(
    name = "amend:decomposition:act-profile",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "ROOT",
        claim_label = "amend:decomposition:act-profile",
        source_item = "computed_proposal_commitment"
    ),
    ret
)]
pub fn computed_proposal_commitment(
    body: &ProposalBody,
    author_proposal_blinding_value: &[u8],
    payload: &[u8],
    list: &DependencyIds,
) -> Result<ComputedProposalCommitment, ProfileError> {
    proposal_commitment(body, author_proposal_blinding_value, payload, list).map(ComputedProposalCommitment)
}

/// Compute the content residue from supplied opening material.
/// No authenticity, producer authority or entropy follows from this computation.
/// (´def:profile:recipes´)
/// # Errors
/// Refuses unsupported identity/recipe, host blinding-value format and payload bounds.
#[tracing::instrument(
    name = "amend:decomposition:act-profile",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "ROOT",
        claim_label = "amend:decomposition:act-profile",
        source_item = "content_commitment"
    ),
    ret
)]
pub fn content_commitment(
    id: &ActId,
    p: &ProposalCommitment,
    host_content_blinding_value: &[u8],
    payload: &[u8],
) -> Result<ContentCommitment, ProfileError> {
    if !valid_id(id) {
        return Err(ProfileError::Representation);
    }
    host_blinding_value_format(host_content_blinding_value)?;
    payload_length(payload)?;
    let digest = hash(
        CONTENT_RECIPE,
        "PN-content-v1",
        vec![
            public(identifier(id)),
            proposal_anchor(p)?,
            bytes(host_content_blinding_value),
            bytes(payload),
        ],
    )?;
    Ok(ContentCommitment {
        recipe: CONTENT_RECIPE.into(),
        bytes: publish(&digest)?,
    })
}

/// Compute the dependency residue, independently of finalized placement.
/// An absent, self or later opened target is not a malformed identifier list.
/// (´def:profile:recipes´)
/// # Errors
/// Refuses unsupported recipe, malformed input or count/byte bounds.
#[tracing::instrument(
    name = "amend:decomposition:act-profile",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "ROOT",
        claim_label = "amend:decomposition:act-profile",
        source_item = "dependency_commitment"
    ),
    ret
)]
pub fn dependency_commitment(
    id: &ActId,
    p: &ProposalCommitment,
    host_dependency_blinding_value: &[u8],
    list: &DependencyIds,
) -> Result<DependencyCommitment, ProfileError> {
    if !valid_id(id) {
        return Err(ProfileError::Representation);
    }
    host_blinding_value_format(host_dependency_blinding_value)?;
    let (list, _) = dependencies(list, None)?;
    let digest = hash(
        DEPENDENCY_RECIPE,
        "PN-dependency-v1",
        vec![
            public(identifier(id)),
            proposal_anchor(p)?,
            bytes(host_dependency_blinding_value),
            list,
        ],
    )?;
    Ok(DependencyCommitment {
        recipe: DEPENDENCY_RECIPE.into(),
        bytes: publish(&digest)?,
    })
}

/// Establish only equality to this supplied recorded content commitment.
/// Replacing both anchor and opening can still match; authenticity is separate.
/// (´def:profile:matching´)
/// # Errors
/// Refuses malformed inputs, unsupported recipes and unequal residues.
#[tracing::instrument(
    name = "amend:decomposition:act-profile",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "ROOT",
        claim_label = "amend:decomposition:act-profile",
        source_item = "content_matches_supplied_commitment"
    ),
    ret
)]
pub fn content_matches_supplied_commitment(
    id: &ActId,
    p: &ProposalCommitment,
    recorded: &ContentCommitment,
    host_content_blinding_value: &[u8],
    payload: &[u8],
) -> Result<(), ProfileError> {
    if recorded.recipe != CONTENT_RECIPE {
        return Err(ProfileError::Recipe);
    }
    if content_commitment(id, p, host_content_blinding_value, payload)? != *recorded {
        return Err(ProfileError::Mismatch);
    }
    Ok(())
}

/// Establish only equality to this supplied recorded dependency commitment.
/// The result does not authenticate P, the residue or finalized inclusion.
/// (´def:profile:matching´)
/// # Errors
/// Refuses malformed inputs, unsupported recipes and unequal residues.
#[tracing::instrument(
    name = "amend:decomposition:act-profile",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "ROOT",
        claim_label = "amend:decomposition:act-profile",
        source_item = "dependencies_match_supplied_commitment"
    ),
    ret
)]
pub fn dependencies_match_supplied_commitment(
    id: &ActId,
    p: &ProposalCommitment,
    recorded: &DependencyCommitment,
    host_dependency_blinding_value: &[u8],
    list: &DependencyIds,
) -> Result<(), ProfileError> {
    if recorded.recipe != DEPENDENCY_RECIPE {
        return Err(ProfileError::Recipe);
    }
    if dependency_commitment(id, p, host_dependency_blinding_value, list)? != *recorded {
        return Err(ProfileError::Mismatch);
    }
    Ok(())
}

/// Establish only equality to the supplied Actor-proposal residue.
/// # Errors
/// Refuses malformed input, unsupported recipe or a mismatching residue.
/// # Panics
/// Panics only if an i64 does not fit interchange's wider integer domain.
/// (´def:profile:matching´)
#[tracing::instrument(
    name = "amend:decomposition:act-profile",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "ROOT",
        claim_label = "amend:decomposition:act-profile",
        source_item = "proposal_matches_supplied_commitment"
    ),
    ret
)]
pub fn proposal_matches_supplied_commitment(
    body: &ProposalBody,
    recorded: &ProposalCommitment,
    author_proposal_blinding_value: &[u8],
    payload: &[u8],
    list: &DependencyIds,
) -> Result<(), ProfileError> {
    if recorded.recipe != PROPOSAL_RECIPE {
        return Err(ProfileError::Recipe);
    }
    if proposal_commitment(body, author_proposal_blinding_value, payload, list)? != *recorded {
        return Err(ProfileError::Mismatch);
    }
    Ok(())
}

/// Supplied material for one complete dependency opening.
/// Opening publication is explicit and does not restore retained carriage.
/// (´def:profile:matching´)
#[derive(Debug)]
pub struct DependencyOpening {
    pub act: ActId,
    pub host_dependency_blinding_value: Vec<u8>,
    pub dependencies: DependencyIds,
}

/// A pure checker for externally supplied tombstone openings.
/// It reads anchors from the exact retained act passed by records.
/// (´def:profile:matching´)
#[derive(Debug)]
pub struct DependencyOpenings(pub Vec<DependencyOpening>);

impl pn_records::commitments::DependencyOpener for DependencyOpenings {
    /// Justified: This target roster is public opening metadata and inherits the enclosing replay operation.
    fn targets(&self) -> Vec<ActId> {
        self.0.iter().map(|opening| opening.act.clone()).collect()
    }

    #[tracing::instrument(
        name = "amend:decomposition:act-profile",
        fields(
            execution_owner = "ACTPROFILE",
            claim_owner = "ROOT",
            claim_label = "amend:decomposition:act-profile",
            source_item = "<DependencyOpenings as pn_records :: commitments :: DependencyOpener>::open"
        ),
        ret
    )]
    fn open(&self, act: &pn_records::ValidatedAct) -> Result<Vec<ActId>, pn_records::commitments::OpeningError> {
        use pn_records::commitments::OpeningError as E;
        let anchor = act.commitments().ok_or(E::Anchor)?;
        let supplied = self.0.iter().find(|opening| &opening.act == act.id()).ok_or(E::Target)?;
        dependencies_match_supplied_commitment(
            act.id(),
            &anchor.proposal,
            &anchor.dependency,
            &supplied.host_dependency_blinding_value,
            &supplied.dependencies,
        )
        .map_err(|e| match e {
            ProfileError::Mismatch => E::Mismatch,
            ProfileError::Recipe => E::Anchor,
            _ => E::Representation,
        })?;
        Ok(publish_opened_dependencies(&supplied.dependencies))
    }
}

fn publish_opened_dependencies(ids: &DependencyIds) -> Vec<ActId> {
    ids.0.clone()
}

/// Render one aggregate payload through the ordinary canonical Value encoder.
/// Empty paired legs use the single distinguished zero-length aggregate.
/// The recipe itself treats the resulting bytes opaquely.
/// (´def:profile:payload´)
/// # Errors
/// Refuses a mismatched family/layout or payload bounds, including framing bytes.
#[tracing::instrument(
    name = "amend:decomposition:act-profile",
    fields(
        execution_owner = "ACTPROFILE",
        claim_owner = "ROOT",
        claim_label = "amend:decomposition:act-profile",
        source_item = "render_payload"
    ),
    ret
)]
pub fn render_payload(family: &str, a: &[u8], t: Option<&[u8]>) -> Result<Vec<u8>, ProfileError> {
    let (layout, _) = schema(family).ok_or(ProfileError::Representation)?;
    let alen = payload_length(a)?;
    match (layout, t) {
        (Layout::Binary, None) => Ok(a.to_vec()),
        (Layout::Paired, Some(t)) => {
            let tlen = payload_length(t)?;
            if matches!(family, "Invitation" | "De-invite" | "Tag" | "Reference") && tlen != 0 {
                return Err(ProfileError::Representation);
            }
            if alen == 0 && tlen == 0 {
                return Ok(Vec::new());
            }
            if alen + tlen > 65_536 {
                return Err(ProfileError::Bound);
            }
            let mut usage = EncodingUsage::default();
            let encoded = array([bytes(a), bytes(t)])
                .to_canonical_bytes_budgeted(65_563, &mut usage, |_| Ok(()))
                .map_err(|_| ProfileError::Bound)?;
            payload_buffer(&encoded)
        }
        _ => Err(ProfileError::Representation),
    }
}

fn payload_buffer(encoded: &[u8]) -> Result<Vec<u8>, ProfileError> {
    if encoded.len() > 65_536 {
        return Err(ProfileError::Bound);
    }
    Ok(encoded.to_vec())
}

#[cfg(test)]
mod tests;
