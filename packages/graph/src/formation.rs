//! Scoped complete-act formation; unsupported families refuse as whole acts.
//! (´def:formation:affinity´)

use petgraph::stable_graph::StableDiGraph;
use pn_records::{
    ActId, EdgeId, Layout, PublicReference, Role, SettlementReferences, StructuralBody, ValidatedAct, ValidatedHistory,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::registration::{self, FamilyError, GroundedNode, RegistrationError, RegistrationProjection, RegistrationVerifier};

/// Historical local reconstruction from immutable closure history and its declared approval contract; this is not authentication-free successor closure conformance.
pub mod closure;

/// Borrowed geometry of one act; removal and approval remain with its caller.
pub(super) struct StructuralView<'a> {
    id: &'a ActId,
    body: &'a StructuralBody,
    legs: Vec<LegView<'a>>,
    references: &'a [PublicReference],
    metadata: crate::metadata::ActMetadata,
}

pub(super) struct LegView<'a> {
    id: &'a EdgeId,
    source: &'a PublicReference,
    target: &'a PublicReference,
}

impl LegView<'_> {
    pub(super) fn id(&self) -> &EdgeId {
        self.id
    }

    pub(super) fn source(&self) -> &PublicReference {
        self.source
    }

    pub(super) fn target(&self) -> &PublicReference {
        self.target
    }
}

impl<'a> StructuralView<'a> {
    pub(super) fn from_act(act: &'a ValidatedAct) -> Self {
        Self {
            id: act.id(),
            body: act.body(),
            legs: act
                .legs()
                .iter()
                .map(|leg| LegView {
                    id: leg.id(),
                    source: leg.source(),
                    target: leg.target(),
                })
                .collect(),
            references: act.protocol_references(),
            metadata: crate::metadata::ActMetadata::from_act(act),
        }
    }

    pub(super) fn id(&self) -> &ActId {
        self.id
    }

    pub(super) fn body(&self) -> &StructuralBody {
        self.body
    }

    pub(super) fn legs(&self) -> &[LegView<'a>] {
        &self.legs
    }

    pub(super) fn protocol_references(&self) -> &[PublicReference] {
        self.references
    }

    pub(super) fn metadata(&self) -> crate::metadata::ActMetadata {
        self.metadata
    }
}

/// Disjoint grounded, public-name and minted node constructors in this scope.
/// Type names are exact strings; no normalization or new identity is invented.
/// (´def:formation:affinity´)
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Node {
    /// Existing Actor/Profile constructors, shared with Registration.
    Grounded(GroundedNode),
    /// The public string commons constructor name(s), interpreted as Type.
    Type(String),
    /// Content minted by a Publish act; the family is fixed by this variant.
    Content {
        /// Genesis act author, never a host attachment.
        author: String,
        /// Genesis act's author-local sequence.
        sequence: u64,
    },
    /// Item minted by a Owner act; the family is fixed by this variant.
    Item {
        /// Genesis act author, never a host attachment.
        author: String,
        /// Genesis act's author-local sequence.
        sequence: u64,
    },
    /// Chat minted by a Participant act; the family is fixed by this variant.
    Chat {
        /// Genesis act author, never a host attachment.
        author: String,
        /// Genesis act's author-local sequence.
        sequence: u64,
    },
    /// Comment minted by a Review act; the family is fixed by this variant.
    Comment {
        /// Genesis act author, never a host attachment.
        author: String,
        /// Genesis act's author-local sequence.
        sequence: u64,
    },
    /// Message minted by a Send act; the family is fixed by this variant.
    Message {
        /// Genesis act author, never a host attachment.
        author: String,
        /// Genesis act's author-local sequence.
        sequence: u64,
    },
    /// Offer minted by a Bid act; the family is fixed by this variant.
    Offer {
        /// Genesis act author, never a host attachment.
        author: String,
        /// Genesis act's author-local sequence.
        sequence: u64,
    },
}

/// An exact bounded carrier for a signed unit-interval coordinate.
/// Construction and deserialization do not establish validity; formation checks
/// a positive denominator and absolute numerator no greater than denominator.
/// (´def:formation:affinity´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coordinate {
    /// Authored integer numerator, retained without rounding.
    pub numerator: i64,
    /// Authored positive integer denominator, retained without normalization.
    pub denominator: i64,
}

crate::metadata::projection! {
    /// Complete Affinity binary weight; coordinates remain distinct directional roles.
    /// (´def:formation:affinity´)
    pub struct AffinityProjection {
        before {
            /// Author atom shared with the initiating Actor endpoint.
            pub author: String,
            /// Author-local sequence, never host order.
            pub sequence: u64,
        }
        after {
            /// Association occupies the directional role `p_d`.
            pub association: Coordinate,
            /// Attraction occupies the intensity role `p_i`.
            pub attraction: Coordinate,
        }
    }
}

crate::metadata::projection! {
    /// Complete Opinion binary weight; coordinates remain distinct directional roles.
    /// (´def:formation:opinion´)
    pub struct OpinionProjection {
        before {
            /// Author atom shared with the initiating Actor endpoint.
            pub author: String,
            /// Author-local sequence, never host order.
            pub sequence: u64,
        }
        after {
            /// Polarity occupies the directional role `p_d`.
            pub polarity: Coordinate,
            /// Reaction occupies the intensity role `p_i`.
            pub reaction: Coordinate,
        }
    }
}

crate::metadata::projection! {
    /// Complete Join Request binary weight; coordinates remain distinct directional roles.
    /// (´def:formation:join-request´)
    pub struct JoinRequestProjection {
        before {
            /// Author atom shared with the initiating Actor endpoint.
            pub author: String,
            /// Author-local sequence, never host order.
            pub sequence: u64,
        }
        after {
            /// Urgency occupies the directional role `p_d`.
            pub urgency: Coordinate,
            /// Formality occupies the intensity role `p_i`.
            pub formality: Coordinate,
        }
    }
}

crate::metadata::projection! {
    /// Complete Leave control weight; both parameter roles are fixed at one.
    /// (´def:formation:leave´)
    pub struct LeaveProjection {
        before {
            /// Author atom shared with the initiating Actor endpoint.
            pub author: String,
            /// Author-local sequence, never host order.
            pub sequence: u64,
        }
        after {}
    }
}

crate::metadata::projection! {
    /// Complete Withdraw control weight; both parameter roles are fixed at one.
    /// (´def:formation:withdraw´)
    pub struct WithdrawProjection {
        before {
            /// Author atom shared with the initiating Actor endpoint.
            pub author: String,
            /// Author-local sequence, never host order.
            pub sequence: u64,
        }
        after {}
    }
}

crate::metadata::projection! {
    /// Complete Rescind control weight; both parameter roles are fixed at one.
    /// (´def:formation:rescind´)
    pub struct RescindProjection {
        before {
            /// Author atom shared with the initiating Actor endpoint.
            pub author: String,
            /// Author-local sequence, never host order.
            pub sequence: u64,
        }
        after {}
    }
}

/// Exact Content genesis pair, retained structurally for typed revalidation.
/// No license interpretation participates in formation or geometry.
/// (´def:formation:publish´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LicenseQualifiers {
    /// Attribution degree a in the nonnegative unit interval.
    pub attribution: Coordinate,
    /// Provenance degree o in the nonnegative unit interval.
    pub provenance: Coordinate,
}

crate::metadata::projection! {
    /// Complete scoped Publish weight, retaining immutable license qualifiers.
    /// (´def:formation:publish´)
    pub struct PublishProjection {
        before {
            /// Author atom shared with the initiating Actor endpoint.
            pub author: String,
            /// Author-local act sequence.
            pub sequence: u64,
        }
        after {
            /// Authored directional coordinate; intensity is fixed at one.
            pub attachment: Coordinate,
            /// Pair fixed only on a self-minting Content genesis act.
            pub license: Option<LicenseQualifiers>,
        }
    }
}

crate::metadata::projection! {
    /// Complete scoped Owner weight, with no license or protocol-reference field.
    /// (´def:formation:owner´)
    pub struct OwnerProjection {
        before {
            /// Author atom shared with the initiating Actor endpoint.
            pub author: String,
            /// Author-local act sequence.
            pub sequence: u64,
        }
        after {
            /// Authored directional coordinate; intensity is fixed at one.
            pub attachment: Coordinate,
        }
    }
}

/// Constructor role of a Participant edge, derived from one complete act.
/// (´def:formation:participant´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParticipantRole {
    /// Initiating Actor to origin Chat.
    A,
    /// Origin Chat to destination Chat.
    T,
}

crate::metadata::projection! {
    /// Complete Participant tuple shared by its two role-addressed projections.
    /// (´def:formation:participant´)
    pub struct ParticipantProjection {
        before {
            /// Initiating author shared by both legs.
            pub author: String,
            /// Author-local act sequence shared by both legs.
            pub sequence: u64,
            /// A or T constructor role, never a separately authored identity.
            pub role: ParticipantRole,
        }
        after {
            /// Signed A-leg directional coordinate.
            pub interactivity: Coordinate,
            /// Signed A-leg intensity coordinate.
            pub responsibility: Coordinate,
            /// Nonnegative T-leg directional coordinate; intensity is fixed at one.
            pub continuity: Coordinate,
        }
    }
}

/// Constructor role of a Review edge, derived from one complete act.
/// (´def:formation:review´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewRole {
    /// Initiating Actor to reviewed passive node.
    A,
    /// Reviewed passive node to Comment.
    T,
}

crate::metadata::projection! {
    /// Complete Review tuple shared by both role-addressed projections.
    /// (´def:formation:review´)
    pub struct ReviewProjection {
        before {
            /// Initiating author shared by both legs.
            pub author: String,
            /// Author-local act sequence shared by both legs.
            pub sequence: u64,
            /// A or T constructor role, never a separately authored identity.
            pub role: ReviewRole,
        }
        after {
            /// Signed enthusiasm, directional on A and intensity on T.
            pub enthusiasm: Coordinate,
            /// Signed effort, intensity on A and directional on T.
            pub effort: Coordinate,
        }
    }
}

/// Constructor role of a Tag edge, derived from one complete act.
/// (´def:formation:tag´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagRole {
    /// Initiating Actor to taged passive node.
    A,
    /// Tagged passive node to Type.
    T,
}

crate::metadata::projection! {
    /// Complete Tag tuple shared by both role-addressed projections.
    /// (´def:formation:tag´)
    pub struct TagProjection {
        before {
            /// Initiating author shared by both legs.
            pub author: String,
            /// Author-local act sequence shared by both legs.
            pub sequence: u64,
            /// A or T constructor role, never a separately authored identity.
            pub role: TagRole,
        }
        after {
            /// Signed relevance, directional on A and intensity on T.
            pub relevance: Coordinate,
            /// Nonnegative confidence, intensity on A and directional on T.
            pub confidence: Coordinate,
        }
    }
}

/// Constructor role of a Reference edge, derived from one complete act.
/// (´def:formation:reference´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReferenceRole {
    /// Initiating Actor to anchoring artifact.
    A,
    /// Anchoring artifact to passive target.
    T,
}

crate::metadata::projection! {
    /// Complete Reference tuple shared by both role-addressed projections.
    /// (´def:formation:reference´)
    pub struct ReferenceProjection {
        before {
            /// Initiating author shared by both legs.
            pub author: String,
            /// Author-local act sequence shared by both legs.
            pub sequence: u64,
            /// A or T constructor role, never a separately authored identity.
            pub role: ReferenceRole,
        }
        after {
            /// Signed effort, directional on A and intensity on T.
            pub effort: Coordinate,
            /// Signed enthusiasm, intensity on A and directional on T.
            pub enthusiasm: Coordinate,
        }
    }
}

/// Constructor role of a Invitation edge, derived from one complete act.
/// (´def:formation:invitation´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvitationRole {
    /// Initiating Actor to Chat.
    A,
    /// Chat to invitee Profile.
    T,
}

crate::metadata::projection! {
    /// Complete Invitation tuple shared by both role-addressed projections.
    /// (´def:formation:invitation´)
    pub struct InvitationProjection {
        before {
            /// Initiating author shared by both legs.
            pub author: String,
            /// Author-local act sequence shared by both legs.
            pub sequence: u64,
            /// A or T constructor role, never a separately authored identity.
            pub role: InvitationRole,
        }
        after {
            /// Signed urgency, directional on A.
            pub urgency: Coordinate,
            /// Signed formality, intensity on A.
            pub formality: Coordinate,
            /// Nonnegative relevance, directional on T; T intensity is fixed at one.
            pub relevance: Coordinate,
        }
    }
}

/// Constructor role of a Deinvite edge, derived from one complete act.
/// (´def:formation:deinvite´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeinviteRole {
    /// Initiating Actor to Chat.
    A,
    /// Chat to departing Profile.
    T,
}

crate::metadata::projection! {
    /// Complete Deinvite tuple shared by both role-addressed projections.
    /// (´def:formation:deinvite´)
    pub struct DeinviteProjection {
        before {
            /// Initiating author shared by both legs.
            pub author: String,
            /// Author-local act sequence shared by both legs.
            pub sequence: u64,
            /// A or T constructor role, never a separately authored identity.
            pub role: DeinviteRole,
        }
        after {}
    }
}

/// Constructor role of a Send edge, derived from one complete act.
/// (´def:formation:send´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SendRole {
    /// Initiating Actor to Chat.
    A,
    /// Chat to Message.
    T,
}

crate::metadata::projection! {
    /// Complete Send tuple shared by both role-addressed projections.
    /// (´def:formation:send´)
    pub struct SendProjection {
        before {
            /// Initiating author shared by both legs.
            pub author: String,
            /// Author-local act sequence shared by both legs.
            pub sequence: u64,
            /// A or T constructor role, never a separately authored identity.
            pub role: SendRole,
        }
        after {
            /// Signed importance, directional on A and intensity on T.
            pub importance: Coordinate,
        }
    }
}

/// Constructor role of a Bid edge, derived from one complete act.
/// (´def:formation:bid´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BidRole {
    /// Initiating Actor to Item.
    A,
    /// Item to Offer.
    T,
}

crate::metadata::projection! {
    /// Complete Bid tuple shared by both role-addressed projections.
    /// (´def:formation:bid´)
    pub struct BidProjection {
        before {
            /// Initiating author shared by both legs.
            pub author: String,
            /// Author-local act sequence shared by both legs.
            pub sequence: u64,
            /// A or T constructor role, never a separately authored identity.
            pub role: BidRole,
        }
        after {
            /// Signed generosity, directional on A and intensity on T.
            pub generosity: Coordinate,
            /// Nonnegative urgency, intensity on A and directional on T.
            pub urgency: Coordinate,
        }
    }
}

/// Distinct supported families, preserving each complete authored projection.
/// (´def:formation:affinity´)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Projection {
    /// Seller consent with typed Bid metadata.
    Accept(AcceptProjection),
    /// Buyer confirmation with typed Bid and exact Accept metadata.
    Ratify(RatifyProjection),
    /// Existing Registration projection, with its fixed coordinate roles.
    Registration(RegistrationProjection),
    /// Affinity projection, with both required authored coordinates.
    Affinity(AffinityProjection),
    /// Publish projection, with its required authored coordinate and qualifiers.
    Publish(PublishProjection),
    /// Owner projection; structural formation confers no title.
    Owner(OwnerProjection),
    /// Both Participant legs retain the same full tuple and act metadata.
    Participant(ParticipantProjection),
    /// Review retains the full tuple on both author-fixed legs.
    Review(ReviewProjection),
    /// Send retains importance and shared metadata on both legs.
    Send(SendProjection),
    /// Bid creates one fresh Offer with both role-addressed projections.
    Bid(BidProjection),
    /// Opinion retains signed polarity and reaction toward any passive node.
    Opinion(OpinionProjection),
    /// Join Request is a Chat proposal, without a membership effect.
    JoinRequest(JoinRequestProjection),
    /// Leave is unconditional Chat dissociation, with fixed control parameters.
    Leave(LeaveProjection),
    /// Withdraw retains an authored Offer cancellation record.
    Withdraw(WithdrawProjection),
    /// Rescind retains an authored Offer consent-retraction record.
    Rescind(RescindProjection),
    /// Tag classifies a Taggable passive node with a public Type.
    Tag(TagProjection),
    /// Reference cites a passive target through an author-fixed artifact.
    Reference(ReferenceProjection),
    /// Invitation proposes Chat participation to a Profile.
    Invitation(InvitationProjection),
    /// De-invite records unconditional Chat dissociation toward a Profile.
    Deinvite(DeinviteProjection),
}

/// Structural settles target identity, never a node or an edge key.
/// The asserted family is retained without a binding verdict or byte encoding.
/// (´def:formation:settlement´)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BidIdentity {
    /// Authored actor atom.
    pub author: String,
    /// Author-local act sequence.
    pub sequence: u64,
    /// Retained target family; recognition checks the expected settlement family.
    pub family: String,
}

/// Structural accepts target identity, never a node or an edge key.
/// The asserted family is retained without a binding verdict or byte encoding.
/// (´def:formation:settlement´)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptIdentity {
    /// Authored actor atom.
    pub author: String,
    /// Author-local act sequence.
    pub sequence: u64,
    /// Retained target family; recognition checks the expected settlement family.
    pub family: String,
}

crate::metadata::projection! {
    /// Complete Accept binary projection and non-incidence settlement metadata.
    /// (´def:formation:settlement´)
    pub struct AcceptProjection {
        before {
            /// Initiating author, equal to the source Actor.
            pub author: String,
            /// Author-local sequence.
            pub sequence: u64,
        }
        after {
            /// Signed comfort, the directional parameter.
            pub comfort: Coordinate,
            /// Signed equity, the intensity parameter.
            pub equity: Coordinate,
            /// Asserted Bid target; metadata adds no Offer incidence.
            pub settles: BidIdentity,
        }
    }
}

crate::metadata::projection! {
    /// Complete Ratify binary projection and non-incidence settlement metadata.
    /// (´def:formation:settlement´)
    pub struct RatifyProjection {
        before {
            /// Initiating author, equal to the source Actor.
            pub author: String,
            /// Author-local sequence.
            pub sequence: u64,
        }
        after {
            /// Signed comfort, the directional parameter.
            pub comfort: Coordinate,
            /// Signed equity, the intensity parameter.
            pub equity: Coordinate,
            /// Asserted Bid target; metadata adds no Offer incidence.
            pub settles: BidIdentity,
            /// Asserted exact Accept target; recognition checks same-Bid binding.
            pub accepts: AcceptIdentity,
        }
    }
}

/// Direct diagnostic backend, requiring revalidation after mutation or decoding.
/// (´def:formation:affinity´)
pub type FormationGraph = StableDiGraph<Node, Projection>;

/// One typed edge projection; complete acts return the entire ordered vector.
/// (´def:formation:affinity´)
pub type CompleteProjection = (Node, Node, Projection);

/// Project a supported family with complete approval and removal checks.
/// The history supplies exact referenced acts; their complete formation, approval
/// and removals are checked through the same operations before projection.
/// (´[PEERNETWORK-alg:design:formation]´)
///
/// # Errors
/// Refuses unsupported families, wrong incidence or coordinate carriage, failed
/// approval and unauthorized removal. This does not decide geometry or title.
#[tracing::instrument(
    name = "alg:design:formation",
    fields(
        execution_owner = "GRAPH",
        claim_owner = "PEERNETWORK",
        claim_label = "alg:design:formation",
        source_item = "formation::project_complete_act"
    ),
    ret
)]
pub fn project_complete_act(
    act: &ValidatedAct,
    history: &ValidatedHistory,
    verifier: &impl RegistrationVerifier,
) -> Result<Vec<CompleteProjection>, RegistrationError> {
    let acts = formation_context(history);
    let result = checked_project(act, &acts, verifier, false).and_then(|projection| {
        registration::authorize_removals(&[act], verifier)?;
        Ok(projection)
    });
    if result.is_err() {
        tracing::event!(tracing::Level::TRACE, outcome = "refusal");
    }
    result
}

/// Reconstruct the complete supplied history of supported families together.
/// Shared Registration machinery fixes indices and verifies chronological removals;
/// no unsupported or invalid later act can publish a partial graph.
/// (´[PEERNETWORK-alg:design:formation]´)
///
/// # Errors
/// Refuses unsupported formation, duplicate published positions or backend capacity.
#[tracing::instrument(
    name = "alg:design:formation",
    fields(
        execution_owner = "GRAPH",
        claim_owner = "PEERNETWORK",
        claim_label = "alg:design:formation",
        source_item = "formation::reconstruct"
    ),
    ret
)]
pub fn reconstruct(
    history: &ValidatedHistory,
    verifier: &impl RegistrationVerifier,
) -> Result<FormationGraph, RegistrationError> {
    let acts = formation_context(history);
    let result = registration::reconstruct_with(history, verifier, |act| checked_project(act, &acts, verifier, false));
    if result.is_err() {
        tracing::event!(tracing::Level::TRACE, outcome = "refusal");
    }
    result
}

/// Reconstruct finalized projections while retaining public-parent placement faults.
/// This checks family structure, approval and removal authority, not candidate
/// admission. Missing or misplaced settlement targets remain actor-to-actor acts.
/// (´[PEERNETWORK-alg:design:formation]´)
///
/// # Errors
/// Refuses malformed projections, unauthorized records, ambiguous positions or capacity.
#[tracing::instrument(
    name = "alg:design:formation",
    fields(
        execution_owner = "GRAPH",
        claim_owner = "PEERNETWORK",
        claim_label = "alg:design:formation",
        source_item = "formation::reconstruct_replay"
    ),
    ret
)]
pub fn reconstruct_replay(
    history: &ValidatedHistory,
    verifier: &impl RegistrationVerifier,
) -> Result<FormationGraph, RegistrationError> {
    let acts = formation_context(history);
    let result = registration::reconstruct_with(history, verifier, |act| checked_project(act, &acts, verifier, true));
    if result.is_err() {
        tracing::event!(tracing::Level::TRACE, outcome = "refusal");
    }
    result
}

/// Reconstruct and compare every typed live index, weight and endpoint.
/// Serde bytes never establish binding replay equality or canonical publication.
/// (´[PEERNETWORK-alg:design:formation]´)
///
/// # Errors
/// Returns reconstruction refusals or `GraphMismatch` for partial or altered state.
#[tracing::instrument(
    name = "alg:design:formation",
    fields(
        execution_owner = "GRAPH",
        claim_owner = "PEERNETWORK",
        claim_label = "alg:design:formation",
        source_item = "formation::validate_formation"
    ),
    ret
)]
pub fn validate_formation(
    graph: &FormationGraph,
    history: &ValidatedHistory,
    verifier: &impl RegistrationVerifier,
) -> Result<(), RegistrationError> {
    let acts = formation_context(history);
    let result = registration::reconstruct_with(history, verifier, |act| checked_project(act, &acts, verifier, false))
        .and_then(|expected| registration::compare_graph(graph, &expected));
    if result.is_err() {
        tracing::event!(tracing::Level::TRACE, outcome = "refusal");
    }
    result
}

fn formation_context(history: &ValidatedHistory) -> BTreeMap<&ActId, &ValidatedAct> {
    history.acts().iter().map(|act| (act.id(), act)).collect()
}

fn checked_project(
    act: &ValidatedAct,
    acts: &BTreeMap<&ActId, &ValidatedAct>,
    verifier: &impl RegistrationVerifier,
    replay: bool,
) -> Result<Vec<CompleteProjection>, RegistrationError> {
    if acts.get(act.id()).copied() != Some(act) {
        return Err(RegistrationError::Incidence);
    }
    if !replay
        && act
            .body()
            .causal_parents()
            .into_iter()
            .any(|parent| acts.get(parent).is_none_or(|parent| parent.position() >= act.position()))
    {
        return Err(RegistrationError::Incidence);
    }
    if let Some(references) = &act.body().settlement {
        let (SettlementReferences::Accept { settles } | SettlementReferences::Ratify { settles, .. }) = references;
        settlement_target(settles, act.position(), acts, verifier, replay)?;
        if let SettlementReferences::Ratify { accepts, .. } = references {
            settlement_target(accepts, act.position(), acts, verifier, replay)?;
        }
    }
    let view = StructuralView::from_act(act);
    project(&view, &|| verifier.approval(act)).map_err(crate::widen_family_error)
}

fn settlement_target(
    id: &ActId,
    before: pn_records::Position,
    acts: &BTreeMap<&ActId, &ValidatedAct>,
    verifier: &impl RegistrationVerifier,
    replay: bool,
) -> Result<(), RegistrationError> {
    let target = acts.get(id).copied();
    if replay && target.is_none_or(|target| target.position() >= before) {
        return Ok(());
    }
    let target = target.ok_or(RegistrationError::Incidence)?;
    if target.position() >= before {
        return Err(RegistrationError::Incidence);
    }
    checked_project(target, acts, verifier, replay)?;
    registration::authorize_removals(&[target], verifier)?;
    Ok(())
}

fn settlement(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<CompleteProjection, FamilyError> {
    let [leg] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let PublicReference::Named { namespace, name } = leg.target() else {
        return Err(FamilyError::Incidence);
    };
    if namespace != "addr"
        || act.body().layout != Layout::Binary
        || leg.id().role != Role::Binary
        || leg.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || act.body().quantities.len() != 4
        || !act.protocol_references().is_empty()
    {
        return Err(FamilyError::Incidence);
    }
    let comfort = coordinate(act, "comfort.numerator", "comfort.denominator")?;
    let equity = coordinate(act, "equity.numerator", "equity.denominator")?;
    let edge = match &act.body().settlement {
        Some(SettlementReferences::Accept { settles }) if act.id().family == "Accept" => Projection::Accept(AcceptProjection {
            author: act.id().author.clone(),
            sequence: act.id().sequence,
            metadata: act.metadata(),
            comfort,
            equity,
            settles: BidIdentity {
                author: settles.author.clone(),
                sequence: settles.sequence,
                family: settles.family.clone(),
            },
        }),
        Some(SettlementReferences::Ratify { settles, accepts }) if act.id().family == "Ratify" => {
            Projection::Ratify(RatifyProjection {
                author: act.id().author.clone(),
                sequence: act.id().sequence,
                metadata: act.metadata(),
                comfort,
                equity,
                settles: BidIdentity {
                    author: settles.author.clone(),
                    sequence: settles.sequence,
                    family: settles.family.clone(),
                },
                accepts: AcceptIdentity {
                    author: accepts.author.clone(),
                    sequence: accepts.sequence,
                    family: accepts.family.clone(),
                },
            })
        }
        _ => return Err(FamilyError::Incidence),
    };
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    Ok((
        Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
        Node::Grounded(GroundedNode::Actor(name.clone())),
        edge,
    ))
}

fn project(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<Vec<CompleteProjection>, FamilyError> {
    if act.id().family == "De-invite" {
        deinvite(act, approval)
    } else if act.id().family == "Invitation" {
        invitation(act, approval)
    } else if act.id().family == "Reference" {
        reference(act, approval)
    } else if act.id().family == "Tag" {
        tag(act, approval)
    } else if act.id().family == "Participant" {
        participant(act, approval)
    } else if act.id().family == "Review" {
        review(act, approval)
    } else if act.id().family == "Send" {
        send(act, approval)
    } else if act.id().family == "Bid" {
        bid(act, approval)
    } else {
        binary(act, approval).map(|projection| vec![projection])
    }
}

fn binary(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<CompleteProjection, FamilyError> {
    if matches!(act.id().family.as_str(), "Accept" | "Ratify") {
        return settlement(act, approval);
    }
    if act.id().family == "Registration" {
        return registration::project_structural(act, approval)
            .map(|(source, target, edge)| (Node::Grounded(source), Node::Grounded(target), Projection::Registration(edge)));
    }
    if act.id().family == "Publish" {
        return publish(act, approval);
    }
    if act.id().family == "Rescind" {
        return rescind(act, approval);
    }
    if act.id().family == "Withdraw" {
        return withdraw(act, approval);
    }
    if act.id().family == "Leave" {
        return leave(act, approval);
    }
    if act.id().family == "Join Request" {
        return join_request(act, approval);
    }
    if act.id().family == "Opinion" {
        return opinion(act, approval);
    }
    if act.id().family == "Owner" {
        return owner(act, approval);
    }
    if act.id().family != "Affinity" {
        return Err(FamilyError::UnsupportedFamily);
    }
    let [leg] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let PublicReference::Named { namespace, name } = leg.target() else {
        return Err(FamilyError::Incidence);
    };
    if act.body().layout != Layout::Binary
        || leg.id().role != Role::Binary
        || leg.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || namespace != "name"
        || act.body().quantities.len() != 4
        || !act.protocol_references().is_empty()
    {
        return Err(FamilyError::Incidence);
    }
    let association = coordinate(act, "association.numerator", "association.denominator")?;
    let attraction = coordinate(act, "attraction.numerator", "attraction.denominator")?;
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    Ok((
        Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
        Node::Type(name.clone()),
        Projection::Affinity(AffinityProjection {
            author: act.id().author.clone(),
            sequence: act.id().sequence,
            metadata: act.metadata(),
            association,
            attraction,
        }),
    ))
}

fn publish(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<CompleteProjection, FamilyError> {
    let [leg] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let PublicReference::Minted(genesis) = leg.target() else {
        return Err(FamilyError::Incidence);
    };
    if act.body().layout != Layout::Binary
        || leg.id().role != Role::Binary
        || leg.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || genesis.family != "Publish"
        || act.body().quantities.len() != 2
    {
        return Err(FamilyError::Incidence);
    }
    let attachment = coordinate(act, "attachment.numerator", "attachment.denominator")?;
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    Ok((
        Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
        Node::Content {
            author: genesis.author.clone(),
            sequence: genesis.sequence,
        },
        Projection::Publish(PublishProjection {
            author: act.id().author.clone(),
            sequence: act.id().sequence,
            metadata: act.metadata(),
            attachment,
            license: act.body().license.map(|pair| LicenseQualifiers {
                attribution: Coordinate {
                    numerator: pair.attribution.numerator,
                    denominator: pair.attribution.denominator,
                },
                provenance: Coordinate {
                    numerator: pair.provenance.numerator,
                    denominator: pair.provenance.denominator,
                },
            }),
        }),
    ))
}

fn owner(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<CompleteProjection, FamilyError> {
    let [leg] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let PublicReference::Minted(genesis) = leg.target() else {
        return Err(FamilyError::Incidence);
    };
    if act.body().layout != Layout::Binary
        || leg.id().role != Role::Binary
        || leg.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || genesis.family != "Owner"
        || act.body().quantities.len() != 2
    {
        return Err(FamilyError::Incidence);
    }
    let attachment = coordinate(act, "attachment.numerator", "attachment.denominator")?;
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    Ok((
        Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
        Node::Item {
            author: genesis.author.clone(),
            sequence: genesis.sequence,
        },
        Projection::Owner(OwnerProjection {
            author: act.id().author.clone(),
            sequence: act.id().sequence,
            metadata: act.metadata(),
            attachment,
        }),
    ))
}

fn coordinate(act: &StructuralView<'_>, numerator: &str, denominator: &str) -> Result<Coordinate, FamilyError> {
    let field = |key| {
        act.body()
            .quantities
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
            .filter(|value| value.unit == "one" && value.vintage == 0)
            .map(|value| value.value)
            .ok_or(FamilyError::Incidence)
    };
    let result = Coordinate {
        numerator: field(numerator)?,
        denominator: field(denominator)?,
    };
    if result.denominator <= 0 || result.numerator.unsigned_abs() > result.denominator.unsigned_abs() {
        return Err(FamilyError::Incidence);
    }
    Ok(result)
}

fn participant(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<Vec<CompleteProjection>, FamilyError> {
    let [first, second] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let (a, t) = match (first.id().role, second.id().role) {
        (Role::A, Role::T) => (first, second),
        (Role::T, Role::A) => (second, first),
        _ => return Err(FamilyError::Incidence),
    };
    if act.body().layout != Layout::Paired
        || a.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || a.target() != t.source()
        || act.body().quantities.len() != 6
    {
        return Err(FamilyError::Incidence);
    }
    let origin = chat(a.target())?;
    let destination = chat(t.target())?;
    let interactivity = coordinate(act, "interactivity.numerator", "interactivity.denominator")?;
    let responsibility = coordinate(act, "responsibility.numerator", "responsibility.denominator")?;
    let continuity = coordinate(act, "continuity.numerator", "continuity.denominator")?;
    if continuity.numerator < 0 {
        return Err(FamilyError::Incidence);
    }
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    let a_weight = ParticipantProjection {
        author: act.id().author.clone(),
        sequence: act.id().sequence,
        role: ParticipantRole::A,
        metadata: act.metadata(),
        interactivity,
        responsibility,
        continuity,
    };
    let t_weight = ParticipantProjection {
        role: ParticipantRole::T,
        ..a_weight.clone()
    };
    Ok(vec![
        (
            Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
            origin.clone(),
            Projection::Participant(a_weight),
        ),
        (origin, destination, Projection::Participant(t_weight)),
    ])
}

fn chat(reference: &PublicReference) -> Result<Node, FamilyError> {
    match reference {
        PublicReference::Minted(genesis) if genesis.family == "Participant" => Ok(Node::Chat {
            author: genesis.author.clone(),
            sequence: genesis.sequence,
        }),
        _ => Err(FamilyError::Incidence),
    }
}

fn review(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<Vec<CompleteProjection>, FamilyError> {
    let [first, second] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let (a, t) = match (first.id().role, second.id().role) {
        (Role::A, Role::T) => (first, second),
        (Role::T, Role::A) => (second, first),
        _ => return Err(FamilyError::Incidence),
    };
    if act.body().layout != Layout::Paired
        || a.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || a.target() != t.source()
        || act.body().quantities.len() != 4
    {
        return Err(FamilyError::Incidence);
    }
    let middle = passive(a.target())?;
    let target = passive(t.target())?;
    if !matches!(target, Node::Comment { .. }) {
        return Err(FamilyError::Incidence);
    }
    let enthusiasm = coordinate(act, "enthusiasm.numerator", "enthusiasm.denominator")?;
    let effort = coordinate(act, "effort.numerator", "effort.denominator")?;
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    let a_weight = ReviewProjection {
        author: act.id().author.clone(),
        sequence: act.id().sequence,
        role: ReviewRole::A,
        metadata: act.metadata(),
        enthusiasm,
        effort,
    };
    let t_weight = ReviewProjection {
        role: ReviewRole::T,
        ..a_weight.clone()
    };
    Ok(vec![
        (
            Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
            middle.clone(),
            Projection::Review(a_weight),
        ),
        (middle, target, Projection::Review(t_weight)),
    ])
}

fn passive(reference: &PublicReference) -> Result<Node, FamilyError> {
    match reference {
        PublicReference::Named { namespace, name } if namespace == "prof" => {
            Ok(Node::Grounded(GroundedNode::Profile(name.clone())))
        }
        PublicReference::Named { namespace, name } if namespace == "name" => Ok(Node::Type(name.clone())),
        PublicReference::Minted(genesis) => {
            let author = genesis.author.clone();
            let sequence = genesis.sequence;
            match genesis.family.as_str() {
                "Publish" => Ok(Node::Content { author, sequence }),
                "Owner" => Ok(Node::Item { author, sequence }),
                "Participant" => Ok(Node::Chat { author, sequence }),
                "Review" => Ok(Node::Comment { author, sequence }),
                "Send" => Ok(Node::Message { author, sequence }),
                "Bid" => Ok(Node::Offer { author, sequence }),
                _ => Err(FamilyError::Incidence),
            }
        }
        _ => Err(FamilyError::Incidence),
    }
}

fn send(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<Vec<CompleteProjection>, FamilyError> {
    let [first, second] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let (a, t) = match (first.id().role, second.id().role) {
        (Role::A, Role::T) => (first, second),
        (Role::T, Role::A) => (second, first),
        _ => return Err(FamilyError::Incidence),
    };
    if act.body().layout != Layout::Paired
        || a.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || a.target() != t.source()
        || act.body().quantities.len() != 2
    {
        return Err(FamilyError::Incidence);
    }
    let middle = chat(a.target())?;
    let target = passive(t.target())?;
    if !matches!(target, Node::Message { .. }) {
        return Err(FamilyError::Incidence);
    }
    let importance = coordinate(act, "importance.numerator", "importance.denominator")?;
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    let a_weight = SendProjection {
        author: act.id().author.clone(),
        sequence: act.id().sequence,
        role: SendRole::A,
        metadata: act.metadata(),
        importance,
    };
    let t_weight = SendProjection {
        role: SendRole::T,
        ..a_weight.clone()
    };
    Ok(vec![
        (
            Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
            middle.clone(),
            Projection::Send(a_weight),
        ),
        (middle, target, Projection::Send(t_weight)),
    ])
}

fn bid(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<Vec<CompleteProjection>, FamilyError> {
    let [first, second] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let (a, t) = match (first.id().role, second.id().role) {
        (Role::A, Role::T) => (first, second),
        (Role::T, Role::A) => (second, first),
        _ => return Err(FamilyError::Incidence),
    };
    if act.body().layout != Layout::Paired
        || a.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || a.target() != t.source()
        || act.body().quantities.len() != 4
    {
        return Err(FamilyError::Incidence);
    }
    let middle = passive(a.target())?;
    let target = passive(t.target())?;
    if !matches!(middle, Node::Item { .. })
        || !matches!(target, Node::Offer { .. })
        || t.target() != &PublicReference::Minted(act.id().clone())
    {
        return Err(FamilyError::Incidence);
    }
    let generosity = coordinate(act, "generosity.numerator", "generosity.denominator")?;
    let urgency = coordinate(act, "urgency.numerator", "urgency.denominator")?;
    if urgency.numerator < 0 || !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    let a_weight = BidProjection {
        author: act.id().author.clone(),
        sequence: act.id().sequence,
        role: BidRole::A,
        metadata: act.metadata(),
        generosity,
        urgency,
    };
    let t_weight = BidProjection {
        role: BidRole::T,
        ..a_weight.clone()
    };
    Ok(vec![
        (
            Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
            middle.clone(),
            Projection::Bid(a_weight),
        ),
        (middle, target, Projection::Bid(t_weight)),
    ])
}

fn opinion(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<CompleteProjection, FamilyError> {
    let [leg] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let target = passive(leg.target())?;
    if act.body().layout != Layout::Binary
        || leg.id().role != Role::Binary
        || leg.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || act.body().quantities.len() != 4
    {
        return Err(FamilyError::Incidence);
    }
    let polarity = coordinate(act, "polarity.numerator", "polarity.denominator")?;
    let reaction = coordinate(act, "reaction.numerator", "reaction.denominator")?;
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    Ok((
        Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
        target,
        Projection::Opinion(OpinionProjection {
            author: act.id().author.clone(),
            sequence: act.id().sequence,
            metadata: act.metadata(),
            polarity,
            reaction,
        }),
    ))
}

fn join_request(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<CompleteProjection, FamilyError> {
    let [leg] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let target = chat(leg.target())?;
    if act.body().layout != Layout::Binary
        || leg.id().role != Role::Binary
        || leg.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || act.body().quantities.len() != 4
    {
        return Err(FamilyError::Incidence);
    }
    let urgency = coordinate(act, "urgency.numerator", "urgency.denominator")?;
    let formality = coordinate(act, "formality.numerator", "formality.denominator")?;
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    Ok((
        Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
        target,
        Projection::JoinRequest(JoinRequestProjection {
            author: act.id().author.clone(),
            sequence: act.id().sequence,
            metadata: act.metadata(),
            urgency,
            formality,
        }),
    ))
}

fn tag(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<Vec<CompleteProjection>, FamilyError> {
    let [first, second] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let (a, t) = match (first.id().role, second.id().role) {
        (Role::A, Role::T) => (first, second),
        (Role::T, Role::A) => (second, first),
        _ => return Err(FamilyError::Incidence),
    };
    if act.body().layout != Layout::Paired
        || a.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || a.target() != t.source()
        || act.body().quantities.len() != 4
    {
        return Err(FamilyError::Incidence);
    }
    let middle = passive(a.target())?;
    let target = passive(t.target())?;
    if matches!(middle, Node::Offer { .. }) || !matches!(target, Node::Type(_)) {
        return Err(FamilyError::Incidence);
    }
    let relevance = coordinate(act, "relevance.numerator", "relevance.denominator")?;
    let confidence = coordinate(act, "confidence.numerator", "confidence.denominator")?;
    if confidence.numerator < 0 || !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    let a_weight = TagProjection {
        author: act.id().author.clone(),
        sequence: act.id().sequence,
        role: TagRole::A,
        metadata: act.metadata(),
        relevance,
        confidence,
    };
    let t_weight = TagProjection {
        role: TagRole::T,
        ..a_weight.clone()
    };
    Ok(vec![
        (
            Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
            middle.clone(),
            Projection::Tag(a_weight),
        ),
        (middle, target, Projection::Tag(t_weight)),
    ])
}

fn leave(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<CompleteProjection, FamilyError> {
    let [leg] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let target = chat(leg.target())?;
    if act.body().layout != Layout::Binary
        || leg.id().role != Role::Binary
        || leg.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || !act.body().quantities.is_empty()
    {
        return Err(FamilyError::Incidence);
    }
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    Ok((
        Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
        target,
        Projection::Leave(LeaveProjection {
            author: act.id().author.clone(),
            sequence: act.id().sequence,
            metadata: act.metadata(),
        }),
    ))
}

fn reference(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<Vec<CompleteProjection>, FamilyError> {
    let [first, second] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let (a, t) = match (first.id().role, second.id().role) {
        (Role::A, Role::T) => (first, second),
        (Role::T, Role::A) => (second, first),
        _ => return Err(FamilyError::Incidence),
    };
    if act.body().layout != Layout::Paired
        || a.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || a.target() != t.source()
        || act.body().quantities.len() != 4
    {
        return Err(FamilyError::Incidence);
    }
    let middle = passive(a.target())?;
    let target = passive(t.target())?;
    let effort = coordinate(act, "effort.numerator", "effort.denominator")?;
    let enthusiasm = coordinate(act, "enthusiasm.numerator", "enthusiasm.denominator")?;
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    let a_weight = ReferenceProjection {
        author: act.id().author.clone(),
        sequence: act.id().sequence,
        role: ReferenceRole::A,
        metadata: act.metadata(),
        effort,
        enthusiasm,
    };
    let t_weight = ReferenceProjection {
        role: ReferenceRole::T,
        ..a_weight.clone()
    };
    Ok(vec![
        (
            Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
            middle.clone(),
            Projection::Reference(a_weight),
        ),
        (middle, target, Projection::Reference(t_weight)),
    ])
}

fn invitation(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<Vec<CompleteProjection>, FamilyError> {
    let [first, second] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let (a, t) = match (first.id().role, second.id().role) {
        (Role::A, Role::T) => (first, second),
        (Role::T, Role::A) => (second, first),
        _ => return Err(FamilyError::Incidence),
    };
    if act.body().layout != Layout::Paired
        || a.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || a.target() != t.source()
        || act.body().quantities.len() != 6
    {
        return Err(FamilyError::Incidence);
    }
    let middle = chat(a.target())?;
    let target = passive(t.target())?;
    if !matches!(target, Node::Grounded(GroundedNode::Profile(_))) {
        return Err(FamilyError::Incidence);
    }
    let urgency = coordinate(act, "urgency.numerator", "urgency.denominator")?;
    let formality = coordinate(act, "formality.numerator", "formality.denominator")?;
    let relevance = coordinate(act, "relevance.numerator", "relevance.denominator")?;
    if relevance.numerator < 0 || !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    let a_weight = InvitationProjection {
        author: act.id().author.clone(),
        sequence: act.id().sequence,
        role: InvitationRole::A,
        metadata: act.metadata(),
        urgency,
        formality,
        relevance,
    };
    let t_weight = InvitationProjection {
        role: InvitationRole::T,
        ..a_weight.clone()
    };
    Ok(vec![
        (
            Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
            middle.clone(),
            Projection::Invitation(a_weight),
        ),
        (middle, target, Projection::Invitation(t_weight)),
    ])
}

fn deinvite(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<Vec<CompleteProjection>, FamilyError> {
    let [first, second] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let (a, t) = match (first.id().role, second.id().role) {
        (Role::A, Role::T) => (first, second),
        (Role::T, Role::A) => (second, first),
        _ => return Err(FamilyError::Incidence),
    };
    if act.body().layout != Layout::Paired
        || a.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || a.target() != t.source()
        || !act.body().quantities.is_empty()
    {
        return Err(FamilyError::Incidence);
    }
    let middle = chat(a.target())?;
    let target = passive(t.target())?;
    if !matches!(target, Node::Grounded(GroundedNode::Profile(_))) {
        return Err(FamilyError::Incidence);
    }
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    let a_weight = DeinviteProjection {
        author: act.id().author.clone(),
        sequence: act.id().sequence,
        role: DeinviteRole::A,
        metadata: act.metadata(),
    };
    let t_weight = DeinviteProjection {
        role: DeinviteRole::T,
        ..a_weight.clone()
    };
    Ok(vec![
        (
            Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
            middle.clone(),
            Projection::Deinvite(a_weight),
        ),
        (middle, target, Projection::Deinvite(t_weight)),
    ])
}

fn withdraw(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<CompleteProjection, FamilyError> {
    let [leg] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let target = passive(leg.target())?;
    if !matches!(target, Node::Offer { .. }) {
        return Err(FamilyError::Incidence);
    }
    if act.body().layout != Layout::Binary
        || leg.id().role != Role::Binary
        || leg.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || !act.body().quantities.is_empty()
    {
        return Err(FamilyError::Incidence);
    }
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    Ok((
        Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
        target,
        Projection::Withdraw(WithdrawProjection {
            author: act.id().author.clone(),
            sequence: act.id().sequence,
            metadata: act.metadata(),
        }),
    ))
}

fn rescind(act: &StructuralView<'_>, approval: &impl Fn() -> bool) -> Result<CompleteProjection, FamilyError> {
    let [leg] = act.legs() else {
        return Err(FamilyError::Incidence);
    };
    let target = passive(leg.target())?;
    if !matches!(target, Node::Offer { .. }) {
        return Err(FamilyError::Incidence);
    }
    if act.body().layout != Layout::Binary
        || leg.id().role != Role::Binary
        || leg.source()
            != &(PublicReference::Named {
                namespace: "addr".into(),
                name: act.id().author.clone(),
            })
        || !act.body().quantities.is_empty()
    {
        return Err(FamilyError::Incidence);
    }
    if !act.protocol_references().is_empty() {
        return Err(FamilyError::Incidence);
    }
    if !approval() {
        return Err(FamilyError::Unapproved);
    }
    Ok((
        Node::Grounded(GroundedNode::Actor(act.id().author.clone())),
        target,
        Projection::Rescind(RescindProjection {
            author: act.id().author.clone(),
            sequence: act.id().sequence,
            metadata: act.metadata(),
        }),
    ))
}
