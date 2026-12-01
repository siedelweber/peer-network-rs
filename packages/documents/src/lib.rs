//! Deterministic document generation over validated, committed datasets.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

mod census;
mod envelope;
pub mod installation;
mod numbers;
mod registry;
mod rendering;
mod workspace;

/// Install the panic hook shared by the command and its subprocess probe.
/// Justified: This executable bootstrap or termination adapter surrounds installation and handoff to the labelled command boundary; pre-installation control records remain direct and process termination fabricates no completion.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn install_panic_hook() {
    cli_common::install_json_panic_hook("documents");
}

/// Failure before a complete verdict can be produced.
pub type Error = Box<dyn std::error::Error + Send + Sync>;
/// A document operation or a named refusal.
pub type Result<T> = std::result::Result<T, Error>;

/// The requested operation.
#[derive(Clone, Copy, Debug)]
pub enum Operation {
    /// Generate datasets, optionally comparing without writes.
    Generate { check: bool },
    /// Compare or refresh rendered documents using committed datasets.
    Render { check: bool },
    /// Aggregate comparison retained as the test oracle for the two check modes.
    Check,
    /// Describe template and dataset dependencies.
    Census,
}

/// One template's rendered output and observed dataset dependencies.
#[derive(Debug, Serialize)]
pub struct Rendering {
    /// Repository-relative template path.
    pub template: String,
    /// Repository-relative document path.
    pub document: String,
    /// Namespaces read during rendering, in sorted order.
    pub datasets: Vec<String>,
}

/// A stable category of document drift.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// A generated dataset differs from its input projection.
    StaleDataset,
    /// A rendered document differs from its template result.
    StaleDocument,
    /// A committed dataset has no input projection.
    OrphanDataset,
    /// A template has no supported output path.
    UnrenderedTemplate,
}

/// One machine-readable finding with a repository-relative path.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// Stable diagnostic category.
    pub kind: FindingKind,
    /// Repository-relative affected path.
    pub path: String,
}

fn at<T>(path: &Path, result: std::io::Result<T>) -> Result<T> {
    result.map_err(|error| format!("{}: {error}", path.display()).into())
}

#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCUMENTS",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "read"
    ),
    ret
)]
fn read(path: &Path) -> Result<String> {
    at(path, fs::read_to_string(path))
}

/// A complete machine-readable verdict.
#[derive(Debug, Default, Serialize)]
pub struct Report {
    /// Files that differed, including files refreshed by this operation.
    pub findings: Vec<Finding>,
    /// Templates with the documents and datasets they render.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<Rendering>,
    /// Dataset namespaces and their repository-relative paths.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub datasets: BTreeMap<String, String>,
    /// Templates that cannot map to a text output.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unrendered_templates: Vec<String>,
    /// Dataset paths not read by any executed template.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread_datasets: Vec<String>,
}

fn files(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    if !directory.exists() {
        return Ok(found);
    }
    for entry in at(directory, fs::read_dir(directory))? {
        let entry = at(directory, entry)?;
        let kind = at(&entry.path(), entry.file_type())?;
        if kind.is_symlink() {
            return Err(format!("symlink is not a document input: {}", entry.path().display()).into());
        }
        if kind.is_dir() {
            found.extend(files(&entry.path())?);
        } else if kind.is_file() {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

fn relative(root: &Path, path: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(root)?
        .to_str()
        .ok_or("non-UTF-8 document path")?
        .replace('\\', "/"))
}

#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCUMENTS",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "compare"
    ),
    ret
)]
fn compare(path: &Path, bytes: &[u8], write: bool) -> Result<bool> {
    match fs::read(path) {
        Ok(current) if current == bytes => return Ok(false),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("{}: {error}", path.display()).into()),
    }
    if write {
        cli_common::publish_batch(&[cli_common::PublicationAsset {
            role: "document output",
            path,
            bytes,
        }])
        .map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(true)
}

#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCUMENTS",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "generate"
    ),
    ret
)]
fn generate(root: &Path, write: bool) -> Result<Vec<Finding>> {
    let mut projections = Vec::new();
    let mut namespaces = BTreeSet::new();
    let mut numeric_input = None;
    let input_root = root.join("docs/inputs");
    let families = ["claim-obligations", "harness-registry", "linter-owners"];
    let mut inputs = Vec::new();
    for entry in at(&input_root, fs::read_dir(&input_root))? {
        let entry = at(&input_root, entry)?;
        let path = entry.path();
        if at(&path, entry.file_type())?.is_symlink() {
            return Err(format!("symlink is not a document input: {}", path.display()).into());
        }
        if families.iter().any(|name| entry.file_name() == *name) {
            inputs.push(path.join("schema.toml"));
        } else if at(&path, entry.file_type())?.is_dir() {
            inputs.extend(files(&path)?);
        } else {
            inputs.push(path);
        }
    }
    inputs.sort();
    let requested: Vec<_> = families
        .iter()
        .copied()
        .filter(|name| inputs.contains(&input_root.join(name).join("schema.toml")))
        .collect();
    let mut fragments = fragment_datasets(root, &requested)?;
    for path in inputs {
        if path.extension().is_none_or(|ext| ext != "toml") {
            return Err(format!("input carrier: expected TOML: {}", path.display()).into());
        }
        let family = families.iter().find(|name| path == input_root.join(name).join("schema.toml"));
        let mut dataset = if let Some(family) = family {
            fragments
                .remove(*family)
                .ok_or("fragment loader omitted a requested family")?
        } else {
            envelope::input(&read(&path)?).map_err(|error| format!("{}: {error}", path.display()))?
        };
        numbers::project(&mut dataset)?;
        if dataset.namespace == numbers::NAMESPACE {
            numeric_input = Some(dataset.clone());
        }
        if !namespaces.insert(dataset.namespace.clone()) {
            return Err(format!("duplicate dataset: {}", dataset.namespace).into());
        }
        let destination = root.join("docs/datasets").join(format!("{}.json", dataset.namespace));
        projections.push((destination, envelope::bytes(&dataset)?));
    }
    if let Some(dataset) = numeric_input {
        let carrier = projections
            .iter()
            .find(|(path, _)| {
                path.file_name()
                    .is_some_and(|name| name == "org.peer-network.design.constants.json")
            })
            .map(|(_, bytes)| std::str::from_utf8(bytes))
            .transpose()?;
        let mut requested = BTreeSet::new();
        for path in files(&root.join("packages"))? {
            if path.extension().is_some_and(|extension| extension == "rs") {
                let source = read(&path)?;
                for rest in source.split("DesignConstantId::").skip(1) {
                    let variant: String = rest
                        .chars()
                        .take_while(|letter| letter.is_ascii_alphanumeric() || *letter == '_')
                        .collect();
                    if !variant.is_empty() {
                        requested.insert(variant);
                    }
                }
            }
        }
        let constants = numbers::constants(carrier, &requested)?;
        projections.push((
            root.join("packages/documents/src/design_constants.rs"),
            constants.into_bytes(),
        ));
        projections.extend(package_pins(root, &dataset)?);
    }
    let expected: BTreeSet<_> = projections.iter().map(|(path, _)| path.clone()).collect();
    let mut findings = Vec::new();
    for path in files(&root.join("docs/datasets"))? {
        if !expected.contains(&path) {
            findings.push(Finding {
                kind: FindingKind::OrphanDataset,
                path: relative(root, &path)?,
            });
        }
    }
    for (path, bytes) in projections {
        if compare(&path, &bytes, write)? {
            findings.push(Finding {
                kind: FindingKind::StaleDataset,
                path: relative(root, &path)?,
            });
        }
    }
    Ok(findings)
}

#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCUMENTS",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "fragment_datasets"
    ),
    ret
)]
fn fragment_datasets(root: &Path, families: &[&str]) -> Result<BTreeMap<String, envelope::Dataset>> {
    if families.is_empty() {
        return Ok(BTreeMap::new());
    }
    let output = std::process::Command::new("python3")
        .arg("-B")
        .arg(root.join("ci/registry_fragments.py"))
        .arg(root)
        .args(families)
        .output()?;
    if !output.status.success() {
        return Err(format!("fragment loader: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    let text = std::str::from_utf8(&output.stdout)?;
    let values: Vec<_> = text.lines().collect();
    if values.len() != families.len() {
        return Err("fragment loader returned a different envelope count".into());
    }
    families
        .iter()
        .zip(values)
        .map(|(family, value)| Ok(((*family).to_owned(), envelope::json(value)?)))
        .collect()
}

#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCUMENTS",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "package_pins"
    ),
    ret
)]
fn package_pins(root: &Path, dataset: &envelope::Dataset) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut projections = Vec::new();
    let variants: BTreeMap<_, _> = dataset
        .rows
        .iter()
        .map(|row| {
            let id = row["id"].as_str().ok_or("number: absent id")?;
            let variant: String = id
                .strip_prefix("num:")
                .unwrap_or(id)
                .split([':', '-'])
                .map(|word| {
                    let mut letters = word.chars();
                    letters
                        .next()
                        .map_or_else(String::new, |first| first.to_ascii_uppercase().to_string() + letters.as_str())
                })
                .collect();
            Ok((variant, row.clone()))
        })
        .collect::<Result<_>>()?;
    if variants.len() != dataset.rows.len() {
        return Err("number: ambiguous Rust ids".into());
    }
    for package in ["documents", "records", "graph", "epoch"] {
        let stem = if package == "documents" {
            "pins".to_owned()
        } else {
            format!("pins_{package}")
        };
        let mut used = BTreeSet::new();
        for path in files(&root.join("packages").join(package))? {
            if path.extension().is_none_or(|extension| extension != "rs")
                || path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("pins"))
            {
                continue;
            }
            let source = read(&path)?;
            for token in source.split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_') {
                if variants.contains_key(token) {
                    used.insert(token.to_owned());
                }
            }
        }
        let mut subset = dataset.clone();
        subset.rows = used.iter().map(|variant| variants[variant].clone()).collect();
        let mut exact = String::from("namespace = \"org.peer-network.numbers.registry\"\nversion = [1, 0, 0]\n");
        for row in &subset.rows {
            use std::fmt::Write as _;
            writeln!(
                exact,
                "\n[[rows]]\nid = {:?}\nvalue = {:?}",
                row["id"].as_str().ok_or("number: absent id")?,
                row["value"].as_str().ok_or("number: absent value")?
            )?;
        }
        let name = format!("{stem}.toml");
        let pins = numbers::pins(&subset, &exact, &name)?;
        let directory = root.join("packages/documents/src");
        projections.push((directory.join(format!("{stem}.rs")), pins.into_bytes()));
        projections.push((directory.join(name), exact.into_bytes()));
    }
    Ok(projections)
}

fn validate_output(document: &str, vendors: &[PathBuf]) -> Result<()> {
    let path = Path::new(document);
    let root_markdown = path.components().count() == 1
        && matches!(path.components().next(), Some(std::path::Component::Normal(_)))
        && path.extension().is_some_and(|extension| extension == "md");
    let allowed = (path.starts_with("docs") && path.extension().is_some_and(|extension| extension == "md"))
        || (path.starts_with("adr") && path.extension().is_some_and(|extension| extension == "md"))
        || root_markdown
        || matches!(
            document,
            "packages/documents/README.md"
                | "packages/interchange/README.md"
                | "packages/hash/README.md"
                | "packages/cbor-serde/README.md"
                | "packages/cddl-serde/README.md"
                | "packages/document/README.md"
                | "packages/envelope/README.md"
                | "packages/domain-types/README.md"
                | "packages/document-derive/README.md"
                | "packages/cli-common/README.md"
                | "packages/environment-context/README.md"
                | "packages/execwrap/README.md"
                | "packages/testkit/README.md"
                | "packages/records/README.md"
                | "packages/verification/README.md"
                | "packages/host/README.md"
                | "packages/fixtures/README.md"
                | "packages/wallet/README.md"
                | "packages/graph/README.md"
                | "packages/epoch/README.md"
                | "packages/act-profile/README.md"
                | "packages/secret-home/README.md"
                | "packages/credential-derivation/README.md"
                | "packages/node/README.md"
                | "packages/credential-generator/README.md"
                | "packages/act-authentication/README.md"
                | ".linter/environments.toml"
                | ".linter/owners.toml"
                | ".linter/policies.toml"
                | ".linter/lists.toml"
                | ".linter/imports/paper.toml"
        );
    if !allowed
        || ["docs/inputs", "docs/datasets", "docs/templates", "docs/fragments"]
            .iter()
            .any(|directory| path.starts_with(directory))
        || vendors.iter().any(|vendor| path.starts_with(vendor))
    {
        return Err(format!("{document}: protected rendering output path").into());
    }
    Ok(())
}

fn validate_templates(root: &Path, template_root: &Path, paths: &[PathBuf]) -> Result<()> {
    let vendors = workspace::vendors(root)?;
    for path in paths {
        let name = relative(template_root, path)?;
        if let Some(document) = name.strip_suffix(".j2") {
            validate_output(document, &vendors)?;
        }
    }
    Ok(())
}

/// Execute one operation against an explicit repository root.
///
/// # Errors
/// Refuses malformed envelopes, invalid payloads, unreadable files, protected output paths and failed template premises.
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCUMENTS",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "run"
    ),
    ret
)]
pub fn run(root: &Path, operation: Operation) -> Result<Report> {
    let template_root = root.join("docs/templates");
    let template_paths = files(&template_root)?;
    if !template_paths
        .iter()
        .any(|path| path.extension().is_some_and(|extension| extension == "j2"))
    {
        return Err(format!("{}: no text template", template_root.display()).into());
    }
    validate_templates(root, &template_root, &template_paths)?;
    let mut report = Report::default();
    if let Operation::Generate { check } = operation {
        report.findings = generate(root, !check)?;
        return Ok(report);
    }
    if matches!(operation, Operation::Check) {
        report.findings = generate(root, false)?;
    }
    let mut datasets = BTreeMap::new();
    for path in files(&root.join("docs/datasets"))? {
        let dataset = envelope::json(&read(&path)?).map_err(|error| format!("{}: {error}", path.display()))?;
        let namespace = dataset.namespace.clone();
        if datasets.insert(namespace.clone(), dataset).is_some() {
            return Err(format!("duplicate dataset: {namespace}").into());
        }
        report.datasets.insert(namespace, relative(root, &path)?);
    }
    let fragment_root = root.join("docs/fragments");
    let mut fragments = BTreeMap::new();
    for path in files(&fragment_root)? {
        let name = format!("fragments/{}", relative(&fragment_root, &path)?);
        fragments.insert(name, read(&path)?);
    }
    let mut prepared = Vec::new();
    for path in template_paths {
        let name = relative(&template_root, &path)?;
        let Some(document) = name.strip_suffix(".j2").filter(|stem| !stem.is_empty()).map(str::to_owned) else {
            report.unrendered_templates.push(relative(root, &path)?);
            continue;
        };
        let source = read(&path)?;
        let (bytes, used) = rendering::render(&source, &fragments, &datasets, &document)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        report.templates.push(Rendering {
            template: relative(root, &path)?,
            document: document.clone(),
            datasets: used,
        });
        prepared.push((root.join(document), bytes));
    }
    let used: BTreeSet<_> = report.templates.iter().flat_map(|item| item.datasets.iter()).collect();
    report.unread_datasets = report
        .datasets
        .iter()
        .filter(|(name, _)| !used.contains(name))
        .map(|(_, path)| path.clone())
        .collect();
    if matches!(operation, Operation::Check | Operation::Render { check: true }) {
        census::validate(root, &report.templates, &datasets)?;
    }
    if !matches!(operation, Operation::Census) {
        for (path, bytes) in prepared {
            if compare(
                &path,
                bytes.as_bytes(),
                matches!(operation, Operation::Render { check: false }),
            )? {
                report.findings.push(Finding {
                    kind: FindingKind::StaleDocument,
                    path: relative(root, &path)?,
                });
            }
        }
        report.findings.extend(report.unrendered_templates.iter().map(|path| Finding {
            kind: FindingKind::UnrenderedTemplate,
            path: path.clone(),
        }));
    }
    Ok(report)
}
