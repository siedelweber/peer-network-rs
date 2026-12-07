**Record (Interchange concept)** · `rec:xchg:concept-record` Status: accepted. Scope: The pn-interchange concept and its implementation obligations. Depends on: (`rec:interchange:decision`). Does not establish: Implementation readiness establishes no external consumer or namespace allocation.

# The Interchange Crate — Concept · `spec:xchg:concept`

_Phase 1 of this four-record structure: concept. The requirements and verification obligations below define the design boundary._

This document is the concept for pn-interchange at https://github.com/siedelweber/pn-transport/tree/5a063b7c1c248af6df0b4e36de07034f5cc05dec/packages/interchange: one first-party CBOR and CDDL library implementing the adopted conventions for producers and readers. Canonical bytes and structural satisfaction must have one implementation shared by every producer and reader. It states why the crate exists, who consumes it, what it must do, what it will not do, and how it is verified. The adopted conventions provide a bounded domain for establishing these practices before domain packages consume the library.

The document practices the labeling discipline: the label at each heading or environment head is that environment's mint; a parenthesized label in running text is a same-owner citation; material in fenced blocks and double-backtick spans is displayed without participating. Every label minted here has area `xchg`; the document title mints nothing. Citations of the conventions resolve to record 008; the implementation records share the PEERNETWORK owner.

## Purpose · `sec:xchg:purpose`

**Formulation (Purpose)** · `formul:xchg:purpose` The project needs exactly one implementation of the interchange conventions — the deterministic CBOR data language, the envelope, namespace labels, versions, theories, and acceptance — so that every producer and consumer of interchange documents in the repository shares one notion of canonical bytes and one verdict function. The conventions are a small, constrained domain, fully specified in one adopted document with its metatheory already proved on paper; implementing them first-party removes a third-party dependency surface from a layer where byte-exactness is the entire point, and the four records make the concept, design, audit and commissioning evidence reviewable before domain packages depend on this boundary.

**Signature (Consumers)** · `sig:xchg:consumers` Potential consumers are packages emitting or reading externally consumed interchange documents; none is established by this record. Consumers need one envelope validator and acceptance function; namespace allocation and identity admission remain separate obligations. The crate’s own test suite is a consumer by design: the metatheorems become executable obligations (`conv:xchg:metatheorems-as-tests`). The crate remains workspace-internal until a recorded decision says otherwise.

## Requirements · `sec:xchg:requirements`

**Table (Functional requirements)** · `tab:xchg:functional` Each requirement is the conventions' own; the trace column is normative — a requirement with no trace is a defect of this table.

| # | Requirement | Trace |
| --- | --- | --- |
| R1 | Encode and decode the canonical data language: preferred serialization, no indefinite lengths, sorted distinct map keys; membership exact — non-canonical bytes are refused as no document at all, never repaired | (`lang:interchange:data-language`) |
| R2 | Model the document envelope: unsigned-integer keys, key 0 namespace label, key 1 version, open content above key 1 | (`lang:interchange:data-language`) |
| R3 | Validate namespace labels by the ABNF — atoms over `a`–`z`, `0`–`9`, interior hyphens, n ≥ 2, at most 255 bytes | (`gram:interchange:label-grammar`) |
| R4 | Represent versions as ordered triples with the targeting/stamping distinction available to emitters | (`def:interchange:versions`) |
| R5 | Provide the base theory and satisfaction against it | (`schema:interchange:global`), (`judg:interchange:satisfaction`) |
| R6 | Parse CDDL and check membership in the assignable fragment: envelope pinned, content keys literal uints greater than 1, closed | (`gram:interchange:assignable-fragment`) |
| R7 | Check the minor-inclusion regime key by key: shared keys identical in type and requiredness, new keys optional | (`inv:interchange:minor-inclusion`) |
| R8 | Derive the open companion of any assigned theory — freed minor, wildcard closure, nothing else moved | (`def:interchange:open-companion`) |
| R9 | Model the registry: partial map from (label, major, minor) to immutable theory objects, minors assigned in order, downward-closed holding | (`sig:interchange:theory-assignment`), (`inv:interchange:permanence`) |
| R10 | Implement acceptance: strict verdict at held stamps, rejection for checkably false stamps, tolerant verdict above the ceiling, rejection whole for unheld majors — decidable from the bounded envelope prefix | (`def:interchange:acceptance`), (`metathm:interchange:bounded-determination`) |
| R11 | Implement the `.regexp` control operator with the chosen regex library, with the XSD-flavor verification duty discharged and documented | RFC 8610 requires XSD regular-expression semantics for `.regexp`; an XSD-native engine avoids a bespoke implementation of patterns supplied by theory authors. |
| R12 | Enforce restraint: floats, tags, and non-trivial simple values admitted only by explicit theory provision | (`inv:interchange:restraint`) |

**Requirement (Workspace discipline)** · `req:xchg:workspace-discipline` The crate obeys the workspace lints and the gate, with `thiserror` for its error surface. This data model has no graphs and needs no graph dependency. Canonical bytes and structural satisfaction must have one implementation shared by every producer and reader. The fixed label and CDDL grammars are scanned directly, keeping regular-expression matching confined to .regexp. Each dependency needs its own argument; RFC 8610 requires the XSD-native matching described in R11.

**Requirement (std only)** · `req:xchg:std-only` Version 1 targets std only; no `no_std` engineering. Potential consumers are workspace packages. If interchange documents ever travel to constrained targets, `no_std` support becomes a recorded revision with its own design pass, cheaper then than speculative generality now.

**Requirement (Determinism as an API property)** · `req:xchg:determinism` The API makes non-determinism unrepresentable rather than checked-for: encoding takes typed values and can only emit canonical bytes; decoding refuses non-canonical input at the door, so downstream code never holds a non-canonical document. Byte equality of encodings is equality of structures, and the crate's public surface preserves that property everywhere (`metathm:interchange:unique-names`). In the designed document-struct route, only bridge-private serde wrappers describe documents, and only the strict reader constructs a received document. Public structs expose neither unrestricted serde implementation nor access to another serializer/deserializer (`amend:xchg:document-structs`). That route is unbuilt.

## Scope boundary · `sec:xchg:scope`

**Convention (Out of scope)** · `conv:xchg:out-of-scope` The crate implements the conventions and nothing around them: no transport, no storage, no signing or key handling, no schema-authoring tooling, and no governance — allocation of namespaces and the maintenance of published registry material are the owner's obligations, outside the logic (`cav:interchange:governance-obligations`); the crate only models the registry state it is given. Digests appear nowhere in v1: any future content-addressing proposal must pass the identity adjudication (`rec:identity:decision`), which establishes the claimed role, recipe and consumer rather than inferring identity from envelope validation.

## Verification · `sec:xchg:verification`

**Convention (Metatheorems as test obligations)** · `conv:xchg:metatheorems-as-tests` The conventions ship their own metatheory, and the crate treats each metatheorem as an executable obligation: unique names becomes an encode–decode–encode roundtrip property over generated structures; one spelling, one encoding becomes a label-encoding property; bounded determination becomes a test that acceptance verdicts are computed from at most the 296-byte prefix and the held state, with the tail unread; conservativity and forward compatibility become properties over generated minor chains — documents conforming at a later minor validated tolerantly at every earlier floor; acceptance monotonicity becomes a property over growing registry states. RFC 8949 §4.2 and RFC 8610 supply concrete vectors for the encoders and the CDDL parser. Property testing and fuzzing of the decoder boundary are audit-phase obligations, sized in the design record.

## Phases · `sec:xchg:phases`

**Roadmap (Phase plan)** · `preview:xchg:phase-plan` These four records structure the package's requirements, implementation contract, adversarial evidence and readiness. Each phase closes on the evidence named here:

| Phase | Record | Closure in this repository |
| --- | --- | --- |
| Concept | (`spec:xchg:concept`) | The purpose, requirements, scope and verification obligations satisfy (`gate:xchg:concept-review`). |
| Design and implementation | (`spec:xchg:design`) | The implementation and tests discharge (`gate:xchg:implementation`), and the repository gate passes. |
| Audit | (`rep:xchg:audit`) | Critical and Major findings have fixes or explicit resource-policy dispositions, with the evidence recorded in (`sec:xchg:audit-gate`). |
| Commissioning | (`rec:xchg:commissioning`) | Workspace checks, measured recurring cost and remaining caveats are recorded in (`sec:xchg:commissioning-checks`) and (`sec:xchg:commissioning-budget`); readiness does not claim an external consumer. |

## Concept gate · `sec:xchg:gate`

**Gate (Concept review)** · `gate:xchg:concept-review` The design and implementation phase is blocked until all of the following hold:

- the purpose and consumer set (`formul:xchg:purpose`), (`sig:xchg:consumers`) are confirmed;
- the requirements (`tab:xchg:functional`), (`req:xchg:workspace-discipline`), (`req:xchg:std-only`), (`req:xchg:determinism`) are confirmed complete against the conventions document, or amended;
- the scope boundary (`conv:xchg:out-of-scope`) is confirmed;
- the verification approach (`conv:xchg:metatheorems-as-tests`) is confirmed as the test plan's frame.

**Amendment (Release support)** · `amend:xchg:pre-one-009` The implementation surface of (`spec:xchg:concept`) follows (`rule:compatibility:pre-one`). The within-major compatibility metatheorems tested here remain laws of an assigned theory, not a promise to retain old library interfaces or old-major readers across project releases.

**Amendment (Concept review entry admission)** · `amend:xchg:concept-entry-admission` The Interchange contract reviewer admitted (`gate:xchg:concept-review`) in independent review round 36. The evidence kind is independent itemized concept review against records 008, 009 and 010 and the current code, recorded in (`amend:xchg:concept-review-submission`). Its two corrections are recorded there: execwrap's development-dependency observation comparison is a consumer, and the R9 and R10 traces include (`inv:interchange:patch-identity`), realized structurally by Coordinate having no patch and acceptance never consulting it. This amends those trace cells without claiming a new implementation. The purpose, consumers, completeness, scope and verification frame are confirmed under their recorded limits; the admission has a review basis, not fabricated test evidence.
