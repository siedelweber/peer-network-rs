# Development support · `guide:testkit:support`

**Section (testkit)** · `sec:testkit:area-testkit` If support loses cases, implementation identities or replay inputs, passing tests can conceal a contract failure. This unpublished package is used only through development dependencies under (`[PEERNETWORK-proposal:harness:packages]`). Its proptest dependency supplies shrinking and the recorded property configuration under (`[PEERNETWORK-amend:harness:records-generators]`).

**Definition (Runner)** · `def:testkit:runner-interface` `run` validates a suite edition, unique case identifiers and unique implementation names before executing their complete Cartesian product. An adapter receives each unchanged input and returns its predicate; every returned result retains the identity and elapsed `Duration`. The caller owns persistence and joins these results with source and configuration. Adapter panics remain test failures; they are never converted into passing cases. No retry, timeout, filtering, printing or global subscriber is installed.

**Definition (Replay and faults)** · `def:testkit:controls` `Seeded` implements the fixed `SplitMix64` edition-one stream from a recorded unsigned seed. `FaultPlan` selects exact logical steps, without sleeping or consulting a wall clock. These controls support tests only and supply neither cryptographic randomness nor service conformance. Unit, external public and integration tests cover independent properties. There are no optional features; the gate compiles the no-default-features configuration.

**Implementation remark (support)** · `impl:testkit:support` Development support performs no production binding computation and imports no production domain crate.

**Definition (case)** · `def:testkit:case` Case pairs a stable case identifier with the unchanged input supplied to each implementation.

**Definition (result)** · `def:testkit:result` `CaseResult` retains suite, edition, case, implementation, original outcome and observed elapsed duration.

**Definition (declaration error)** · `def:testkit:declaration-error` `DeclarationError` refuses empty or duplicate identities before adapters execute.

**Definition (run)** · `def:testkit:run` run executes each declared case once per named implementation and keeps errors as results, without timing control.

**Definition (seeded)** · `def:testkit:seeded` `Seeded` is the `SplitMix64` edition-one generator, for reproducible test inputs only.

**Definition (seeded new)** · `def:testkit:seeded-new` `Seeded::new` initializes the exact unsigned seed recorded by its caller.

**Definition (seeded next)** · `def:testkit:seeded-next` `Seeded::next_u64` advances one step using wrapping arithmetic and returns the mixed word.

**Definition (fault plan)** · `def:testkit:fault-plan` `FaultPlan` is a set of logical failure steps owned by the caller.

**Definition (fault plan new)** · `def:testkit:fault-plan-new` `FaultPlan::new` canonicalizes a supplied sequence of failure steps into a set.

**Definition (fault at)** · `def:testkit:fault-at` `FaultPlan::fails_at` queries set membership without consuming state or reading a clock.

**Definition (Property configuration)** · `def:testkit:property-config` `property_config` supplies 256 cases, synchronous execution, no wall timeout and complete value-tree shrinking using the gate's recorded source-derived seed and `ChaCha` algorithm. The deliberately failing integer witness (`claim:testkit:recorded-seed-replays-a-shrunk-failure`) replays the same minimized value. The caller supplies an explicit package-relative regression-file path; the runtime resolver (`def:testkit:runtime-path`) selects its workspace before proptest retains that resolved path for the process lifetime, avoiding integration-test path inference. Callers retain their generator edition and committed regression corpus; this helper neither retries a failed predicate nor changes its verdict for elapsed time.

**Amendment (Harness foundation evidence)** · `amend:testkit:harness-foundation-evidence` The former scoped admission of (`[PEERNETWORK-gate:harness:foundation]`) and (`[PEERNETWORK-gate:design:harness-foundation]`) used declared fast-tier suites, fixture registry refusals, property seeds, benchmark comparisons and development-only dependency controls. Its Python harness claims and joined result are historical; their source tests and the claim join have retired, so this paragraph asserts no current scoped support from them. The adopted entry runs its named package tests and the feature-classification guard. The retained negative support-edge fixture is a separate manual test of that guard, not an entry step. Real service, domain and client implementation remain outside this evidence.

**Definition (Runtime test paths)** · `def:testkit:runtime-path` `runtime_path` resolves workspace-relative and package-relative paths from the running process's `CARGO_MANIFEST_DIR` and `CARGO_PKG_NAME`, and binary targets from its `CARGO_BIN_EXE_<target>` value, under (`[PEERNETWORK-amend:harness:runtime-paths]`). It checks an absolute existing package directory under `packages`, its manifest name, membership in the workspace manifest, the workspace author declaration and the pn-testkit member and manifest. Relative paths cannot escape the selected root through parent components or existing symlinks. Binary targets must name an absolute existing file; the runner owns their selection, including an archive target outside the workspace. Missing inputs and foreign declarations refuse with the expected identity, the observed input and instructions to run with this checkout's metadata. This is structural workspace validation within a trusted runner, not authentication of another process or a claim that a matching copy has identical contents. The test-quality control (`claim:testkit:runtime-workspace-controls-paths`) executes the already built helper in a subprocess against a distinct temporary workspace and checks its marker, runtime executable selection and absent/foreign-source refusals.
