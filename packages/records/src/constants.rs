//! Declaration payloads joined to the already validated opaque edition history.
//! (´def:declarations:constants-edition´)
use crate::DeclarationContent;
use crate::numerics::{Floor, Literal, Numeraire};
use crate::{DeclarationId, ValidatedRecords, ValidationError, select_effective_declaration};
use pn_hash::{Blake3Hasher, Hasher};
use std::collections::BTreeSet;

/// Permanent recipe identifier for the validated marker-policy commitment.
/// (´def:burn:marker-policy´)
pub const MARKER_POLICY_RECIPE: &str = "pn-records/marker-policy/v0";

/// Explicit host-only marker placement; accumulator extension remains open.
/// (´rule:burn:live-marker-settlement´)
pub const HOST_MARKER_POLICY_RECIPE: &str = "pn-records/host-marker-policy/v0";

/// Bind the marker/policy payload to the declaration effective at its genesis.
/// The identity is the name within this fixed namespace; editions use canonical decimal spelling.
/// (´def:burn:marker-policy´)
/// # Errors
/// Refuses invalid policy content, absent effective declarations, and mismatched identity,
/// edition, publication time or complete content digest. Other declaration families need no marker payload.
#[tracing::instrument(
    name = "sig:design:records",
    fields(
        execution_owner = "RECORDS",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:records",
        operation = "bind-marker-policy",
        source_item = "constants::bind_marker_policy"
    ),
    ret
)]
pub fn bind_marker_policy(
    records: &ValidatedRecords,
    input: crate::burn::PolicyInput,
    burn: &crate::burn::ValidatedBurn,
) -> Result<crate::burn::ValidatedPolicy, crate::burn::BurnError> {
    let result = (|| {
        let declaration = select_effective_declaration(records, "marker", "policy", input.genesis_at)?;
        let host = matches!(&declaration.content, DeclarationContent::MarkerPolicy { recipe, .. } if recipe == HOST_MARKER_POLICY_RECIPE);
        let validated = if host {
            crate::burn::validate_policy_placement(input.clone(), burn, false)?
        } else {
            crate::burn::validate_policy(input.clone(), burn)?
        };
        let mut deployments = records
            .declarations
            .iter()
            .filter(|d| d.id.namespace == "deployment" && d.id.name == "genesis");
        let deployment = deployments.next().ok_or(crate::burn::BurnError::DeploymentBinding)?;
        let DeclarationContent::Deployment { genesis_at } = deployment.content else {
            return Err(crate::burn::BurnError::DeploymentBinding);
        };
        if deployments.next().is_some()
            || deployment.announced_at > genesis_at
            || deployment.effective_at > genesis_at
            || input.genesis_at != genesis_at
        {
            return Err(crate::burn::BurnError::DeploymentBinding);
        }
        if input.identity != declaration.id.name
            || input.edition != declaration.id.edition.to_string()
            || input.published_at != declaration.announced_at
        {
            return Err(crate::burn::BurnError::PolicyBinding);
        }
        if let DeclarationContent::MarkerPolicy { recipe, .. } = &declaration.content
            && recipe != MARKER_POLICY_RECIPE
            && recipe != HOST_MARKER_POLICY_RECIPE
        {
            return Err(crate::burn::BurnError::UnsupportedPolicyRecipe);
        }
        if declaration.content
            != (DeclarationContent::MarkerPolicy {
                recipe: if host {
                    HOST_MARKER_POLICY_RECIPE
                } else {
                    MARKER_POLICY_RECIPE
                }
                .into(),
                digest: marker_policy_digest(&input),
            })
        {
            return Err(crate::burn::BurnError::PolicyDigest);
        }
        Ok(validated)
    })();
    if result.is_err() {
        super::refused();
    }
    result
}

/// Validate a complete policy before producing its inseparable recipe and digest declaration.
/// (´def:burn:marker-policy´)
/// # Errors
/// Returns the policy validation cause without producing publication content for invalid input.
#[tracing::instrument(
    name = "sig:design:records",
    fields(
        execution_owner = "RECORDS",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:records",
        operation = "digest-marker-policy",
        source_item = "constants::marker_policy_declaration"
    ),
    ret
)]
pub fn marker_policy_declaration(
    input: &crate::burn::PolicyInput,
    burn: &crate::burn::ValidatedBurn,
) -> Result<DeclarationContent, crate::burn::BurnError> {
    let result = crate::burn::validate_policy(input.clone(), burn).map(|_| DeclarationContent::MarkerPolicy {
        recipe: MARKER_POLICY_RECIPE.into(),
        digest: marker_policy_digest(input),
    });
    if result.is_err() {
        super::refused();
    }
    result
}

/// Compute the internal, versioned BLAKE3 commitment to every policy field under pn-records/marker-policy/v0.
/// (´def:burn:marker-policy´)
/// This raw recomputation helper is not a publication producer; use `marker_policy_declaration` to validate and carry the recipe.
/// This is not a protocol document encoding. Fixed field order, u64 big-endian lengths,
/// UTF-8 strings and explicit enum tags make the framing unambiguous.
#[must_use]
#[tracing::instrument(
    name = "sig:design:records",
    fields(
        execution_owner = "RECORDS",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:records",
        operation = "digest-marker-policy",
        source_item = "constants::marker_policy_digest"
    ),
    ret
)]
pub fn marker_policy_digest(input: &crate::burn::PolicyInput) -> [u8; 32] {
    use crate::burn::{CandidateRule, Encoding};
    let crate::burn::PolicyInput {
        identity,
        edition,
        sequence,
        initial_marker,
        placement_procedure,
        cadence,
        verification_profile,
        published_at,
        genesis_at,
        stability_buffer,
        open_placement,
        encoding,
        candidate_rule,
    } = input;
    let mut digest = Blake3Hasher::new();
    digest.write(MARKER_POLICY_RECIPE.as_bytes());
    digest.write(&[0]);
    for text in [
        identity,
        edition,
        sequence,
        initial_marker,
        placement_procedure,
        cadence,
        verification_profile,
    ] {
        digest.write(&(text.len() as u64).to_be_bytes());
        digest.write(text.as_bytes());
    }
    for value in [published_at, genesis_at, stability_buffer] {
        digest.write(&value.to_be_bytes());
    }
    digest.write(&[u8::from(*open_placement)]);
    digest.write(&[match encoding {
        Encoding::CompleteList => 0,
        Encoding::PublicCommitment => 1,
        Encoding::WholePrefixAcceptAll => 2,
    }]);
    digest.write(&[match candidate_rule {
        CandidateRule::FirstValidInHistoryOrder => 0,
        CandidateRule::UniquePerIndex => 1,
    }]);
    digest.finish()
}

/// A retained source definition, distinct from computed values and rounded displays.
/// (´def:declarations:constants-edition´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstantDefinition {
    /// Original exact literal; the source spelling is retained.
    Literal { name: String, value: Literal },
    /// Exact symbolic definition and its public source label; no approximate evaluation is asserted.
    Expression {
        name: String,
        expression: String,
        source_label: String,
    },
}

/// Public content for the numeric/constants declaration family; binding validates that family's complete edition set.
/// (´def:declarations:constants-edition´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditionInput {
    /// The previously validated announcement/effective edition identity.
    pub id: DeclarationId,
    /// Explicit floor selection; no default or epoch override.
    pub floor: Floor,
    /// Explicit structural coordinate system.
    pub numeraire: Numeraire,
    /// Public formula edition identifier.
    pub formula_edition: String,
    /// Public controller edition identifier; evaluation belongs to the schedules bite.
    pub controller_edition: String,
    /// Original constant definitions; names are unique within this edition.
    pub constants: Vec<ConstantDefinition>,
    /// Names of explicitly permitted future overrides; the structural floor is excluded.
    pub permitted_overrides: Vec<String>,
    /// Public domain profiles.
    pub domain_profiles: Vec<String>,
    /// Declared exact comparison/refinement procedure identity.
    pub numerical_procedure: String,
    /// Public authentication realization, not secret credentials.
    pub authentication_realization: String,
    /// Public publication profile identity.
    pub publication_profile: String,
}

/// Checked payload, retaining the declaration's definitions rather than a current-price lookup.
/// (´def:declarations:constants-edition´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstantsEdition {
    input: EditionInput,
    floor_source: ConstantDefinition,
}

/// Payload history attached to one immutable validated declaration snapshot.
/// (´def:declarations:constants-edition´)
#[derive(Debug)]
pub struct ConstantsHistory<'a> {
    records: &'a ValidatedRecords,
    editions: Vec<ConstantsEdition>,
}

/// Exhaustive unpublished declaration-content refusals.
/// (´def:declarations:constants-edition´)
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConstantsError {
    /// Selection still follows the original validated announcement/effective contract.
    #[error("declaration selection: {0}")]
    Selection(#[from] ValidationError),
    /// Every validated numeric/constants identity has exactly one payload and no foreign payload.
    #[error("missing, duplicate or foreign edition payload")]
    EditionSet,
    /// Required public identities and source definitions cannot be empty or duplicated.
    #[error("empty or duplicate constant definition or profile")]
    Definition,
    /// The floor is a structural change, never a permitted epoch override.
    #[error("invalid override permission")]
    Override,
}

/// Bind each numeric/constants payload exactly once to that family's immutable validated edition set.
/// (´def:declarations:constants-edition´)
///
/// # Errors
/// Refuses foreign, missing or duplicate editions, malformed definitions and floor overrides.
#[tracing::instrument(
    name = "sig:design:records",
    fields(
        execution_owner = "RECORDS",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:records",
        operation = "bind-constants",
        source_item = "constants::bind_constants"
    ),
    ret
)]
pub fn bind_constants(records: &ValidatedRecords, inputs: Vec<EditionInput>) -> Result<ConstantsHistory<'_>, ConstantsError> {
    let result = bind(records, inputs);
    if result.is_err() {
        super::refused();
    }
    result
}

fn bind(records: &ValidatedRecords, inputs: Vec<EditionInput>) -> Result<ConstantsHistory<'_>, ConstantsError> {
    let expected: BTreeSet<_> = records
        .declarations
        .iter()
        .filter(|d| d.id.namespace == "numeric" && d.id.name == "constants")
        .map(|d| &d.id)
        .collect();
    let actual: BTreeSet<_> = inputs.iter().map(|d| &d.id).collect();
    if expected != actual || inputs.len() != actual.len() {
        return Err(ConstantsError::EditionSet);
    }
    let mut editions = Vec::with_capacity(inputs.len());
    for input in inputs {
        if [
            &input.formula_edition,
            &input.controller_edition,
            &input.numerical_procedure,
            &input.authentication_realization,
            &input.publication_profile,
        ]
        .iter()
        .any(|s| s.is_empty())
            || input.domain_profiles.is_empty()
            || input.domain_profiles.iter().any(String::is_empty)
            || input.domain_profiles.iter().collect::<BTreeSet<_>>().len() != input.domain_profiles.len()
        {
            return Err(ConstantsError::Definition);
        }
        let mut names = BTreeSet::new();
        for constant in &input.constants {
            let name = match constant {
                ConstantDefinition::Literal { name, .. } => name,
                ConstantDefinition::Expression {
                    name,
                    expression,
                    source_label,
                } => {
                    if expression.is_empty() || source_label.is_empty() {
                        return Err(ConstantsError::Definition);
                    }
                    name
                }
            };
            if name.is_empty() || name == "structural-floor" || !names.insert(name.as_str()) {
                return Err(ConstantsError::Definition);
            }
        }
        let overrides: BTreeSet<_> = input.permitted_overrides.iter().map(String::as_str).collect();
        if overrides.len() != input.permitted_overrides.len() || !overrides.is_subset(&names) {
            return Err(ConstantsError::Override);
        }
        let floor_source = match input.floor {
            Floor::RationalThreeThirtySevenths => ConstantDefinition::Expression {
                name: "structural-floor".into(),
                expression: "3/37".into(),
                source_label: "case:epoch:safety-wall-floor-rational-floor".into(),
            },
            Floor::RidgeImage => ConstantDefinition::Expression {
                name: "structural-floor".into(),
                expression: "p_ridge/(1-p_ridge); p_ridge is the defining ridge real".into(),
                source_label: "case:epoch:safety-wall-floor-ridge-floor".into(),
            },
        };
        editions.push(ConstantsEdition { input, floor_source });
    }
    Ok(ConstantsHistory { records, editions })
}

impl ConstantsHistory<'_> {
    /// Resolve old boundaries through bite 1's selection, then return that edition's own constants.
    /// (´def:declarations:constants-edition´)
    ///
    /// # Errors
    /// Refuses a missing effective edition or a malformed selection key through the original typed cause.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "resolve-constants",
            source_item = "constants::ConstantsHistory < '_ >::resolve"
        ),
        ret
    )]
    pub fn resolve(&self, namespace: &str, name: &str, boundary: u64) -> Result<&ConstantsEdition, ConstantsError> {
        let result = (|| {
            if namespace != "numeric" || name != "constants" {
                return Err(ConstantsError::EditionSet);
            }
            let declaration = select_effective_declaration(self.records, namespace, name, boundary)?;
            self.editions
                .iter()
                .find(|e| e.input.id == declaration.id)
                .ok_or(ConstantsError::EditionSet)
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl ConstantsEdition {
    /// Borrow all retained public declaration content; no mutable access is exposed.
    /// (´def:declarations:constants-edition´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn content(&self) -> &EditionInput {
        &self.input
    }

    /// Borrow the exact chosen floor definition and source, never a rounded evaluation.
    /// (´def:declarations:constants-edition´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn floor_source(&self) -> &ConstantDefinition {
        &self.floor_source
    }
}
