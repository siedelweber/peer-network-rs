# Peer Network · `guide:foundation:overview`

peer-network-rs realizes the Peer Network's executable public record of participation and its consequences, so participants can examine how their acts are treated and independently check the standing, title and admission verdicts published about them (`goal:vision:implementation`).

**Definition (Specification)** · `def:foundation:specification` The specification is the Peer Network paper at the version this repository follows, network-v0.40.0. Every label of the paper's statement inventory (`reg:inventory:overview`) displayed in double backticks names that statement of the specification; a citation of this definition marks the reference. Following a newer version is a change of this definition, made together with the statements, source data, golden values and controls that depend on a changed paper statement; no reader or field is kept for the earlier version.

One named specification makes a reference identify its authority without repeating the release in every consumer. The paper label identifies the statement and its class keeps the adopted boundary visible; the repository citation supplies a resolvable local name, not a proof of conformance. Values remain reproducible from their declared inputs and computation, and changing the selected specification calls for comparison of those values rather than relabelling earlier evidence.

**Section (xchg)** · `sec:foundation:area-xchg` If the interchange implementation fails, canonical byte equality or acceptance can disagree between producers and readers. The package pn-interchange at the selected pn-transport revision implements the adopted conventions; its concept (`[PNTRANSPORT-spec:xchg:concept]`), design (`[PNTRANSPORT-spec:xchg:design]`), audit (`[PNTRANSPORT-rep:xchg:audit]`) and commissioning (`[PNTRANSPORT-rec:xchg:commissioning]`) state its contracts and evidence.

**Section (toolchain)** · `sec:foundation:area-toolchain` If the compiler or build profile drifts from policy, the verification entry no longer establishes the intended build conditions. The decision (`rec:toolchain:decision`) fixes the maintained nightly, absence of a minimum compiler and release profile.

## Design areas · `sec:foundation:design-areas`

**Section (design)** · `sec:foundation:area-design` If the implementation design fails, locally correct crates can disagree on public inputs, numerical verdicts or replay and cannot establish the concept as a whole. The design (`spec:design:implementation`) fixes contracts, mechanisms and the evidence required before their claims are implemented.

**Section (storetruth)** · `sec:foundation:area-storetruth` The stored-truth concept (`spec:storetruth:concept`) classifies retained facts, their determining inputs and local original state. It stages replay as the consistency check while the storage records and code remain in force.

**Section (lineage)** · `sec:foundation:area-lineage` The oracle contract (`[ELEMENTSORACLE-spec:oraclelaw:contract]`) defines token crossings, digest windows, burns and marker recognition; the oracle reading (`spec:oracle:concept`) compares epoch commitments with its projected mappings and words. The imported oracle owns its covenant premise claims; our lineage realization (`spec:lineage:concept`) retains source admission, consumer evidence and paper-correspondence obligations.

**Section (author)** · `sec:foundation:area-author` Identity, token control and signing delegation have different authority. The oracle token-creation and control concept is (`[ELEMENTSORACLE-proposal:tokenmake:concept]`); our epoch signing, qualification, retirement and admission contracts remain (`amend:identity:author-token-binding`) and (`rule:devnet:author-token`). The oracle contract (`[ELEMENTSORACLE-spec:oraclelaw:contract]`) and oracle reading (`spec:oracle:concept`) preserve this identity and evidence distinction in the designed and unbuilt intersection-window successor; the present admission remains until the identity and development-profile owners admit its replacing cut.

**Section (budget)** · `sec:foundation:area-budget` If resource admission loses its units, scope or consumed work, a refusal can hide expenditure or grant permission twice. The budgeting concept (`spec:budget:concept`) states the decided allocation and work contract, its process-containment stage and the implementations still owed.

**Section (vision)** · `sec:foundation:area-vision` If the implementation concept fails, locally correct components can disagree on the meaning, admission or publication of participation and leave readers unable to check the resulting public account. The vision (`guide:vision:overview`) states the purpose, readers and conceptual choices; the concept (`spec:vision:concept`) carries the responsibilities, obligations, boundaries and evidence that make the public participation record of (`goal:vision:implementation`) a coherent whole.

**Section (interchange)** · `sec:foundation:area-interchange` If interchange conformance fails, an external reader cannot determine a document's governing theory or acceptance. The conventions (`rec:interchange:consumer-contract`) fix that boundary and the implementation (`[PNTRANSPORT-spec:xchg:concept]`) supplies its canonical bytes and acceptance verdicts.

**Section (identity)** · `sec:foundation:area-identity` If identity adjudication fails, a digest can assert a role or assurance its recipe and consumer do not establish. The procedure (`rec:identity:decision`) classifies provenance, comparisons and proposed identities.

**Section (labels)** · `sec:foundation:area-labels` If label resolution fails, citations no longer identify one warranted environment in its declared owner. The calculus (`rec:labels:decision`) fixes the graph and its adoption data.

**Section (kinds)** · `sec:foundation:area-kinds` If kind classification fails, an environment head can claim a genre the declared relation does not recognize. The registry (`rec:kinds:decision`) and its enforced declaration render from one catalogue dataset.

**Section (decomposition)** · `sec:foundation:area-decomposition` If decomposition correspondence fails, crate responsibilities and dependency order lose their connection to the paper's named surfaces. The governing decision is (`rec:decomposition:decision`).

**Section (questions)** · `sec:foundation:area-questions` If question correspondence fails, a provisional reading can be mistaken for a settled implementation contract. The question register (`reg:questions:overview`) preserves the study readings and the maintainers' instructions.

**Section (inventory)** · `sec:foundation:area-inventory` If inventory correspondence fails, a normative statement or constant can disappear from implementation planning without an explicit scope decision. The inventory (`reg:inventory:overview`) preserves proposed homes and unresolved source data.

**Setup (Purpose)** · `setup:foundation:purpose` This workspace establishes the rules under which later packages and documents are developed. The decisions are collected in (`sec:records:index`). First-party code is licensed under AGPL-3.0-only; first-party documentation is dedicated to the public domain under CC0-1.0, as stated in the two root licence files. The [documents guide](packages/documents/README.md) carries the package claim area register. Start with [CONTRIBUTING.md](CONTRIBUTING.md) for working practices, label examples and routes to invariant statements (`guide:foundation:contributing`).


**Rule (Editing)** · `rule:foundation:editing` Edit document prose in `docs/templates` and repeated facts in `docs/inputs`. From the repository root, run `cargo run -p documents -- generate write`, then `cargo run -p documents -- render write`; review and commit the generated datasets and Markdown with their sources. Both completed writes return zero. For a complete read-only comparison, run `cargo run -p documents -- generate check`, then `cargo run -p documents -- render check` against the same root without intervening edits. Without --output=report each check returns zero when clean or three with differences, with empty stdout and policy-selected bounded terminal error detail on differences. Add --output=report to either mode for its whole report with zero on completion, including differences or changes. A report request is not clean-check evidence. The earlier command spellings are historical baseline evidence and have no aliases. After regeneration, choose the documents battery or the full entry by (`rule:foundation:documentation-verification`), so the reviewed sources and their generated documents agree under the applicable check. Claim canonicalization, checker preparation and the registration pre-check are not required by the verification entry.

**Gate (Verification)** · `gate:foundation:verification` Run bash ci/check.sh from the repository root in the maintained environment of (`dec:toolchain:compiler`), with Python 3 available for the member guard, product checks and documents generator. The entry checks Rust formatting, strict first-party Clippy, selected workspace builds, the release-profile check, retained tests, the deployed label linter on the tracked tree, and generation and rendering without writing. Its retained product checks are ci/discipline.py suppressions for unsafe sites and the secret-exposure register; ci/protected_packages.py --tests for protected packages; ci/discipline.py cargo-config for tracked Cargo configuration; ci/testkit_guard.py for feature classification and development-only edges; and ci/observe.py for the operation vocabulary. After the tests it checks the act-approval fixtures and their boundary. The entry also compares generated dependency notices with their committed inputs and checks accepted licences and allowed sources for the workspace and detached wallet fuzz graph offline, including the pinned pn-transport packages. The caller supplies the released linter through `LINTER_BIN` (`rule:foundation:linter-release`) and the pinned notice tools through `CARGO_ABOUT_BIN` and `CARGO_DENY_BIN`; missing or non-executable tools refuse before a step. Before the entry, and again after a change to `Cargo.lock`, the caller runs `python3 -B ci/provision_vendor.py` with the `PN_VENDOR_ARCHIVES` directory whose registry archives provisioning verifies and the `PN_INSTALLATION_GIT_OBJECTS` directory whose locked Git mirrors it verifies; the offline dependency checks read Cargo's own cache, and a missing or stale selected source is an unavailable prerequisite. The caller states the cgroup scope through PN_CHECK_CGROUP_SCOPE: own when it started this run's cgroup or container, shared otherwise; absent input prints unstated. The entry fails on a failed required command or unavailable prerequisite and reports each command's status and wall; secret values do not enter command lines, environment reports or logs. A compiler older than (`dec:toolchain:compiler`) allows is reported as an environment fault, separate from the tree result. Retained feature-specific and service-dependent tests use their required configurations and hooks. The entry does not call the retired gate, pre-check, graph, claim, tracker, observation-census or performance batteries. Tracing, privacy and output retain (`rule:observe:spans`), (`rule:observe:privacy`) and (`dec:output:policy`), held by review and focused emitted-behaviour tests.

**Amendment (Verification transition)** · `amend:foundation:verification-transition` The entry of (`gate:foundation:verification`) supersedes the retired gate, pre-check, build-graph composition, claim and obligation joins, tracker, design pins, observation census, source-discipline batteries and stored performance or workload machinery, except the reproduction receipt and declaration that (`amend:design:replay-roles`) trusts. The retained checks are suppressions, protected packages, Cargo configuration, feature classification, operation vocabulary, generated notices, accepted licences and allowed sources. Former files and results are historical, not required checks or evidence of current work. A budget, calibration, roster, census or join stated in (`rec:devperf:decision`), (`rec:buildgraph:decision`) or the claim and harness joins of (`rec:testing:decision`) and (`rec:harness:decision`) describes retired machinery. Stored budgets, calibrations, comparisons and measurement datasets have no replacement in the entry. Product contracts, runtime input validation, computational work and capacity limits, executable memory limits, label resolution, and the generation and rendering fixed point retain their force. A green entry is not a retrospective pass of retired checks.

**Rule (Pack provenance)** · `rule:vendor:pack` The first-party cli-common and execwrap packages began as the pack's crates at tag pack-0.2.0 under MIT OR Apache-2.0. The repository takes them under MIT and keeps the pack's copyright and permission notice in each package's LICENSE-MIT: [cli-common](https://github.com/siedelweber/pn-common/blob/887b5d9d01ed853dc193c90a5214309453603b68/packages/cli-common/LICENSE-MIT) and [execwrap](packages/execwrap/LICENSE-MIT). The packages with this repository's changes are maintained and distributed under AGPL-3.0-only as part of the repository's AGPL-3.0-only work. The pack carries no publicly resolvable identity, so this rule names its tag and no digest. Their workspace lint, formatting, feature and command-line policies are the same as other first-party packages.

**Rule (Interchange package provenance)** · `rule:vendor:interchange` The pn-interchange package was brought in whole from the first-party library cogra-interchange under AGPL-3.0-only and renamed. Its imported source was maintained and distributed here under AGPL-3.0-only before pn-transport took ownership; this repository now consumes that source at exact revision `86a35256ca25d022b33c3ec342f3a6e669928908` under AGPL-3.0-only. Its origin is not publicly fetchable, so this rule names no locator or commit for that origin.


**Section (compatibility)** · `sec:foundation:area-compatibility` If compatibility policy fails, accidental early interfaces become unsupported promises or assigned interchange laws are weakened by a release policy. The decision (`rec:compatibility:decision`) governs all repository surfaces through (`rule:compatibility:pre-one`).

**Section (storage)** · `sec:foundation:area-storage` If storage fails, a later rule changes an earlier verdict or a partial write masquerades as durable admission. The decision (`rec:storage:decision`) fixes PostgreSQL and effective history separately from deployment operations; stored representations follow (`rule:compatibility:pre-one`).

**Section (observe)** · `sec:foundation:area-observe` If observability fails, work and resource loss become invisible or diagnostics change a binding result. (`rec:observe:decision`) requires labelled spans, metering, metrics and observation independence before the first domain crate; trace and metric names follow (`rule:compatibility:pre-one`).

**Section (testing)** · `sec:foundation:area-testing` If confidence fails, passing suites can conceal unsupported contracts or unchecked invariants. (`rec:testing:decision`) puts review first and states the debug assertions, focused tests and public-record claims that support it, with explicit holds.

**Section (api)** · `sec:foundation:area-api` If the public API fails, callers can confuse a partial query with a published result, lose exact evidence bytes or repeat an uncertain submission. (`rec:api:decision`) separates typed CBOR requests from canonical documents and requires bounded, traced and claim-tested execution.

**Section (devnet)** · `sec:foundation:area-devnet` If development-network contracts fail, grants can be mistaken for destruction, history can count a burn twice, or test evidence can be mistaken for production assurance. (`rec:devnet:decision`) fixes the test-chain realization and bounded faucet.

**Section (harness)** · `sec:foundation:area-harness` If harness discipline fails, a fast substitute can conceal a real-service defect or a client retry can repeat an irreversible effect. (`rec:harness:decision`) fixes test levels, shared suites, functional substitutes and client evidence.

**Section (devperf)** · `sec:foundation:area-devperf` Stored performance measurements, budgets, calibrations and comparisons have no replacement under (`amend:foundation:verification-transition`). Computational work, capacity and executable memory limits remain product contracts; retiring timing machinery does not change their meanings.


**Section (intranet)** · `sec:foundation:area-intranet` If host-intranet boundaries fail, a credential leaks or an operator-provided path is mistaken for implementation-provided transport security. The host-intranet record (`rec:intranet:decision`) separates the operator's transport duty from implementation-provided security, and requires an explicit case. Credential custody is distinct from host-environment logging and proxy exchange under (`rule:intranet:secret-reachability`).

**Section (crypto)** · `sec:foundation:area-crypto` If the cryptographic base fails, shared curve assumptions can hide incompatible implementations or secret-bearing types can bypass the observation boundary. (`rec:crypto:decision`) chooses the base while holding each dependency, recipe and secret-owning integration to its evidence.

## CI claim areas · `sec:foundation:claim-areas`


**Section (design)** · `sec:foundation:claim-area-design` If correspondence claims fail, a changed paper key or value can be accepted without evidence.


**Section (devperf)** · `sec:foundation:claim-area-devperf` If performance-reporting claims fail, durations can change semantic verdicts or missing observations can be invented.


**Section (discipline)** · `sec:foundation:claim-area-discipline` If build-discipline claims fail, a package, test item or output path can evade the workspace checks.


**Section (harness)** · `sec:foundation:claim-area-harness` If harness claims fail, undeclared, missing or misidentified executions can appear as passing evidence.


**Section (testing)** · `sec:foundation:claim-area-testing` If evidence-gate claims fail, missing obligations, unowned claims or failed siblings can be hidden by coverage totals.


**Section (buildgraph)** · `sec:foundation:area-buildgraph` If gate composition or file accounting fails, an omitted input or stale result can masquerade as checked evidence. (`rec:buildgraph:decision`) records the retired graph, census and migration slices under (`amend:foundation:verification-transition`); the entry is (`gate:foundation:verification`).
