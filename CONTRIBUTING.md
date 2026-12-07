# Contributing · `guide:foundation:contributing`

Use this guide to find the repository's working rules, label forms and invariant statements. The cited text is the authority for each practice; the [record index](adr/README.md) collects the decisions (`sec:records:index`).

## Confidence in the code · `sec:foundation:contributing-confidence`

**Principle (Architecture and invariants)** · `prin:foundation:invariant-architecture` The code’s architecture exists to maintain the labelled invariants, and its design makes invariant checking easy and review clear, so the structure of the code exposes the properties it must preserve and the reasons they hold.

**Principle (Review as the main check)** · `prin:foundation:review-confidence` Code review is the main check: good, refactored code and a sound architecture matter more than a full test bed, because understandable structure and labelled review reasoning beside the code let a reviewer examine why the invariants hold. Debug assertions and tests contribute confidence alongside review.

**Rule (Labelled debug assertions)** · `rule:foundation:assertion-labels` Every debug assertion cites the label of the invariant it checks, a statement of kind inv in the records or in the labelled documentation of the code, so the check has an explicit property to preserve. The label linter tracks these citations by resolving them in the declared Markdown and Rust comment carriers under (`judg:labels:participation`) and the owner policies in .linter/; citation resolution does not establish that every debug assertion carries a citation or that its expression checks the cited invariant.

**Rule (Invariant tests)** · `rule:foundation:invariant-tests` Invariants are also tested by should-fail tests and mocks, so deliberately broken conditions exercise the checks that reject them.

**Rule (Coverage and edge cases)** · `rule:foundation:test-coverage` Tests are for code coverage and use mocks to exercise edge cases, so paths that ordinary operation rarely reaches are checked deliberately.

**Convention (Invariant predicates)** · `conv:foundation:invariant-predicates` In Rust, invariant checks are generally const fn predicates called by debug assertions, so the same predicate is available to checking and tests. The calling debug assertions are compiled out of release builds; const fn by itself does not remove a runtime call.

**Rule (Compiled definition consistency)** · `rule:foundation:compiled-definitions` The validity of an immutable definition compiled into a program, alone and with the definitions beside it, is established by review and verification. Compile-time checks remain. Where compilation does not establish the property, its labelled assertion under (`rule:foundation:assertion-labels`) runs once, lazily at the first use of that particular definition and effective selection, under debug_assertions; the check and its once-state are absent when debug_assertions is disabled. Its test reaches it through that first use under (`rule:testing:confidence`). Its predicate may be non-const: this rule records that class’s exception to (`conv:foundation:invariant-predicates`) and (`rule:testing:confidence`). A compiled-definition check leaves no release check, refusal, public cause, fallback or cached refusal, including a check that ends in panic or unreachable!. An arm whose failure needs a defect in a definition fixed in this build is a compiled-definition check, whatever operation contains it, and follows the sentences above. An unreachable! arm whose impossibility rests on earlier code over supplied or computed values is a construction arm under (`req:output:release-failure-return`). A value that release needs is constructed through its owner’s total representation, with compiled consistency asserted at first use; until that representation exists, an existing fallible construction remains and is described as current, and no expect, default or cached failure replaces it. For publication of a sealed instance through the shared profile bridge alone, the generated Doc's byte accessor may treat its expansion-support method's closed writer error as a construction arm under (`req:output:release-failure-return`) when its generated writer and pre-seal admission exclude every refusal kind. The support method returns that error to arbitrary callers and contains no such construction arm. A missed defect can panic or publish wrong bytes; it is not a returned cause. This exception admits neither arbitrary caller serializers nor other fallible definition builders. A provider first built under this rule whose value a release route needs waits for its owner’s total representation rather than introducing a release definition-defect refusal. A provider called only by debug evidence or a publication-generating tool may use a checked builder; failure is the assertion’s reason or the tool’s error, never a release-route check. Computation needed for that value and its supplied operands or resource allowance remains. Only definitions fixed in this build are compiled definitions; everything read from outside those definitions, including another program’s output or this program’s earlier stored output, retains public-contract validation under (`rule:testing:confidence`), even when the programs use the same source. A declared compiled status that withholds a service (a pending register value, an unserved constructor) is product behavior, not a consistency check. Release use requires the verification entry for the selected definitions under (`amend:design:test-installation`).

A caller cannot repair a disagreement within the executable’s definitions; presenting it as an input refusal or a cached failure obscures the defect. Review and the first-use controls establish the property before release use without repeating that work in release. One definition’s successful check says nothing about another selection, generic instantiation or test replacement. Necessary construction and validation of supplied facts have different operands and remain at their owners; const fn alone does not remove a runtime call. A labelled assertion cites the property it checks, not this rule as a substitute invariant.

**Definition (Testing harness)** · `def:foundation:testing-harness` The testing harness is the part of the design whose primary role is to provide hooks through which invariant assertions can be tested easily with mocks, making controlled violations accessible without obscuring the code under review.

## Editing and checking a change · `sec:foundation:contributing-work`

Edit prose in `docs/templates` and repeated facts in `docs/inputs`, then generate the datasets and render the documents; review and commit the generated files together with their sources (`rule:foundation:editing`). The [README's editing rule](README.md) gives the implemented generate/render modes and report option; a completed report request is not evidence of a clean check. This guide is a literal template for a root Markdown document, rendered under (`dec:render:policy`) and (`cor:render:tradeoffs`).

After regeneration, select the documents battery or the full verification entry by (`rule:foundation:documentation-verification`). The entry (`gate:foundation:verification`) checks retained code and tests as well as label declarations and document fixed point. A new tracked file needs its owner and resolving labels under (`rec:labels:decision`), but no build-graph registration or prepared-checker binding is required, because those mechanisms are no longer the adopted entry. For a direct test using pn-testkit, create and export `PN_TEST_WORKSPACE_METADATA` as a fresh temporary file for this checkout, then fill it before `cargo test` with `cargo metadata --no-deps --format-version 1 --offline --locked > "$PN_TEST_WORKSPACE_METADATA"`.

**Rule (Linter release)** · `rule:foundation:linter-release` The caller runs the verification entry with the latest published release of the deployed label linter through `LINTER_BIN`; the entry checks only that the supplied linter is executable and does not identify or verify its release. When a release is published, run the entry with it and correct any tree refusal before taking it up; retaining an older release is not a workaround. This keeps the entry’s label calculus aligned with the release a contributor can use.

**Rule (Documentation verification)** · `rule:foundation:documentation-verification` A change whose whole difference from a tree that passed the verification entry (`gate:foundation:verification`) lies in documentation-only paths is verified on its committed clean tree by the documents battery, without rerunning the full entry. Documentation-only paths are Markdown templates under `docs/templates/` whose rendered output is an admitted root, `docs/`, `adr/` or package README Markdown document, those rendered outputs, and `docs/fragments/record-front-matter.j2` while all its outputs remain Markdown. The battery runs `cargo run -p documents --offline --locked --profile gate -- generate check`, `cargo run -p documents --offline --locked --profile gate -- render check`, `cargo test -p documents --test integration repository_fixed_point --offline --locked --profile gate -- --exact`, and `$LINTER_BIN check --root .`. For the focused test, create and export a fresh `PN_TEST_WORKSPACE_METADATA` file for this checkout, fill it with `cargo metadata --no-deps --format-version 1 --offline --locked > "$PN_TEST_WORKSPACE_METADATA"` before the test, and remove it afterward. Inputs under `docs/inputs/` and datasets under `docs/datasets/` are outside this class because their projections include JSON, generated code and pins; so are `.linter` templates and renders, `ci/generated/`, observation registry data, dependency notices, code, manifests, locks and the verification entry's files. The compiled readers are outside it: `adr/018-public-api.md` and `docs/templates/adr/018-public-api.md.j2` enter the node's controls, and the READMEs of credential-generator, execwrap, node and verification, with their templates, enter crate documentation; execwrap's README also carries doctests. A change outside the documentation-only class runs the full verification entry. For a change confined to that class, only checks that read those paths can fail; rebuilding and retesting unchanged code spends shared compute time without proving a new property.

The [README’s verification entry](README.md) (`gate:foundation:verification`) owns the command, environment and success criterion.

## Labels and citations · `sec:foundation:contributing-labels`

The [label calculus](adr/001-label-calculus.md) fixes the forms in (`gram:labels:well-formed`), minting in (`inf:labels:mint`) and same-owner resolution in (`inf:labels:same-owner-citation`). Choose the kind by what the statement is, using the [kind registry](adr/002-environment-kinds.md), its relation (`sig:kinds:registry-data`) and (`inv:kinds:one-kind`); a guide, a section and a rule have different jobs.

These examples display the title's mint, a same-owner citation to it and a mention of it. They are fenced so they do not mint or cite again; the participation rule (`judg:labels:participation`) also explains why the doubled delimiters in the last example display a label without participating.

```text
Mint at this document's title:
# Contributing · `guide:foundation:contributing`

Same-owner citation from another PEERNETWORK-owned document:
Read the contributing guide (`guide:foundation:contributing`).

Mention of the label's spelling:
The displayed name is ``guide:foundation:contributing``.
```

## Finding invariant statements · `sec:foundation:contributing-invariants`

The table routes to statements of kind `inv` only, at their defining places. A property stated under another kind remains written authority where it stands: the kind relation (`sig:kinds:registry-data`) and (`inv:kinds:one-kind`) classify statements, rather than making this table a substitute for the other rules, requirements, laws or decisions. These routes cite existing places and adopt no proposal.

| Document | Place containing the invariant statements |
| --- | --- |
| [Label calculus](adr/001-label-calculus.md) | Invariants (`sec:labels:invariants`) |
| [Environment kinds](adr/002-environment-kinds.md) | Invariants (`sec:kinds:invariants`); Attestation (`sec:kinds:attestation`) |
| [Identity adjudication](adr/006-identity-adjudication.md) | Common document representation (`sec:identity:common-documents`); Oracle prefix document representation (`sec:identity:oracle-prefix-documents`) |
| [Interchange conventions](adr/008-interchange-conventions.md) | Theories (`sec:interchange:theories`) |
| [Interchange design](adr/010-interchange-design.md) | Data language (`sec:xchg:data-language`); theories and the description language (`sec:xchg:theories`); sealed document structs (`sec:xchg:document-structs`) |
| [Durable storage](adr/015-durable-storage.md) | Record (`sec:storage:record`) |
| [Observability](adr/016-observability.md) | Record (`sec:observe:record`) |
| [Public API](adr/018-public-api.md) | Record (`sec:api:record`) |
| [Host intranet](adr/022-host-intranet.md) | Record (`sec:intranet:record`) |
| [Cryptographic base](adr/023-cryptographic-base.md) | Record (`sec:crypto:record`) |
| [Budgeting concept](docs/design/budgeting.md) | Admission and consumption (`sec:budget:admission`) |
| [Implementation design](docs/design/implementation.md) | Purpose (`sec:design:purpose`); Architecture (`sec:design:architecture`); Records (`sec:design:records`); Graph (`sec:design:graph`); Admission (`sec:design:admission`); Publication (`sec:design:publication`); Observability (`sec:design:observability`) |
| [Act and epoch documents](docs/design/act-epoch-concept.md) | (`inv:actepoch:static-closure`); (`inv:actepoch:independent-members`); (`inv:actepoch:part-separation`); (`inv:actepoch:type-placement`); (`inv:actepoch:no-extension`); (`inv:actepoch:witness-separation`); (`inv:actepoch:host-free-authorship`); (`inv:actepoch:reference-closure`); (`inv:actepoch:removal-neutrality`); (`inv:actepoch:spent-membership`) |
| [Oracle contract](docs/design/oracle-contract.md) | (`inv:oracle:model-determinism`) |
| [Oracle reading](docs/design/oracle.md) | (`inv:oracle:order`); (`inv:oracle:frame`); (`inv:oracle:authority`); (`inv:oracle:naming`) |

**Rule (Invariant routes)** · `rule:foundation:contributing-invariant-routes` A change that mints a statement of kind `inv` in a place not routed by this table adds its route in the same change, so a reader can reach the new statement from this guide. A change that leaves a routed place with no statement of kind `inv` removes that route in the same change, so every route still leads to an invariant statement.
