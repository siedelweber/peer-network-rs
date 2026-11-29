# Interchange · `guide:interchange:overview`

**Setup (Evidence ownership)** · `setup:interchange:claims` This package owns its schema and registry claims; the CBOR leaf owns its moved value claims under (`[ROOT-rec:testing:decision]`). Each area's entry states the risk of a failed claim; the entry is a local contract boundary, not evidence of a concept requirement. Item-specific gloss and stake review remains in the claims audit.

## Claim areas · `sec:interchange:areas`

Existing public entry points and the protected route retain their signatures, bytes and refusal behaviour; the shared kernel's legacy policy preserves protected allocation sites and the existing secret-loan inventory. The protected capacity pass and traversal workspace remain unbudgeted and owed to a separate cut. (`claim:encoding:protected-encoding-retains-legacy-policy`) checks literal protected bytes and the existing output ceiling without adding a secret loan. The protected route's capacity pass and workspace remain held under (`[ROOT-open:observe:protected-encoding-budget]`); public construction controls supply no protected-budget evidence.



**Section (acceptance)** · `sec:interchange:area-acceptance` If acceptance claims fail, document stamps can select the wrong reader or turn a refusal into acceptance.


**Section (ast)** · `sec:interchange:area-ast` If syntax-tree claims fail, parsed distinctions can disappear before validation or printing.


**Section (cddl)** · `sec:interchange:area-cddl` If CDDL claims fail, schema acceptance can disagree with the declared label language or evaluable subset.


**Section (companion)** · `sec:interchange:area-companion` If companion claims fail, an earlier reader can receive a schema with unintended edits.


**Section (documents)** · `sec:interchange:area-documents` If document claims fail, malformed envelopes or unsupported values can cross the interchange boundary.


**Section (encoding)** · `sec:interchange:area-encoding` If encoding claims fail, equal values can receive different names or encoded bytes can lose their meaning.


**Section (fragment)** · `sec:interchange:area-fragment` If fragment claims fail, unsupported schema forms can enter algorithms whose guarantees require the assignable fragment.


**Section (inclusion)** · `sec:interchange:area-inclusion` If inclusion claims fail, incompatible theories can be mistaken for additive refinements.


**Section (labels)** · `sec:interchange:area-labels` If label claims fail, identifiers can be parsed ambiguously or accepted outside their canonical language.


**Section (lex)** · `sec:interchange:area-lex` If lexical claims fail, invalid input can be tokenized as a different valid schema or diagnostics can identify the wrong position.


**Section (parse)** · `sec:interchange:area-parse` If parsing claims fail, schema structure can change or adversarial nesting can cause repeated descent.


**Section (prefix)** · `sec:interchange:area-prefix` If prefix claims fail, incomplete bytes can select a reader prematurely or require more bytes than the declared bound.


**Section (print)** · `sec:interchange:area-print` If printing claims fail, schema text can change meaning or fail to reach its canonical fixed point.


**Section (properties)** · `sec:interchange:area-properties` If sampled metatheorem claims fail, canonical names, bounded routing or compatibility invariants have a concrete counterexample.


**Section (regexp)** · `sec:interchange:area-regexp` If regular-expression claims fail, supported patterns can decide the wrong match or exceed the declared work limit.


**Section (registry)** · `sec:interchange:area-registry` If registry claims fail, invalid or ambiguous theory histories can be admitted as supported versions.


**Section (resolve)** · `sec:interchange:area-resolve` If resolution claims fail, names and generic parameters can bind outside their declared scope.


**Section (restraint)** · `sec:interchange:area-restraint` If restraint claims fail, an implicit schema reach can admit forbidden values.


**Section (satisfaction)** · `sec:interchange:area-satisfaction` If satisfaction claims fail, a document can receive the wrong schema-conformance verdict.


**Section (theories)** · `sec:interchange:area-theories` If theory claims fail, registered schema identity and validation can diverge.


**Section (vectors)** · `sec:interchange:area-vectors` If vector claims fail, interchange behavior disagrees with the independent named conformance cases.


**Section (versions)** · `sec:interchange:area-versions` If version claims fail, edition ordering and compatibility can select an unsupported schema.

**Amendment (Bounded transport evidence)** · `amend:interchange:transport-evidence` The separate `Value::from_transport_bytes` entry implements (`[ROOT-rule:api:message-decoding]`) through the same private grammar walk as the canonical entries. Its finite caller declarations have no deployment defaults; the operational API limits remain pending. Allowed outer variants and unchanged embedded bytes have (`claim:encoding:transport-variants-preserve-values`); malformed and unsupported inputs have paired controls in (`claim:encoding:transport-refusals-retain-valid-controls`). Transport buffers grow geometrically, capped by the declared count for definite containers; relocation work and the full replacement capacity are charged before each reservation. Actual decoder reservation calls remain observable on refusal in (`claim:encoding:transport-limits-precede-reservations`), and (`claim:encoding:strict-entry-selects-strict-policy`) names the strict policy seam. The unchanged canonical corpus remains required. This scopes (`[ROOT-verif:xchg:bounded-transport]`) to transient values; it establishes neither a served API nor membership of a carried document.

**Amendment (Ordered response evidence)** · `amend:interchange:ordered-response-evidence` The additive writer `write_transport_response` returns a distinct `TransportMessage` whose byte accessor grants no canonical membership under (`[ROOT-amend:api:ordered-response-writer]`). `ResponseView` borrows typed values, ordered object fields and arrays; every typed map is checked on the same ordered route before output. `ResponseWriteError::ResponseLimit` carries the existing encoding cause: counted length or storage excess maps to ceiling response, while callback refusal or allocator failure has no demonstrated response-ceiling excess under (`[ROOT-amend:api:control-message-errors]`). (`claim:encoding:response-order-preserved`) checks nested presentation order and shared scalar framing, (`claim:encoding:response-duplicate-refuses`) checks repeated names, (`claim:encoding:response-budget-precedes-reservation`) checks bounded storage and refusal before reservation, and (`claim:encoding:response-vocabulary-refuses`) checks excluded values behind typed containers. These finite controls admit no served response ceiling; later shell evidence still owes ordered-message and refusal comparisons.

**Definition (Control schema carriage)** · `def:interchange:control-schema` The separate control_schema module implements the closed envelope of (`[ROOT-dec:api:schema]`) for org.peer-network.test.api-control-schema at major one and minor zero, with an unsigned patch. It checks the complete original canonical bytes, exact role, edition and sole text field; it neither parses SDL nor admits an executable or served edition. (`claim:documents:control-envelope-refusals`) compares each refusal with its named class and the independently declared closed theory. (`claim:documents:control-source-retention`) carries valid UTF-8 only: invalid text, including a byte encoding of an unpaired surrogate, is refused as InvalidUtf8. Valid text is retained without Unicode, escape, line-ending or final-newline normalization: quotes, backslash, tab, NUL, composed and decomposed Unicode, LF, CR and CRLF remain distinct content. Test inputs are not publications at assigned coordinates. The input/record drift check is (`claim:documents:control-source-record-agreement`) and the generated artifact comparison is (`claim:documents:control-artifact-fixed-point`).

The authored record-018 template is the source authority under (`[ROOT-amend:api:test-schema-plan]`); packages/interchange/schema/control.graphql is its byte-exact committed input copy. (`claim:documents:control-source-record-agreement`) compares both that template's fenced payload and its generated render with the input, including the final LF. Run cargo run --locked --profile gate -p pn-interchange --example control_schema -- . write from the workspace root to regenerate packages/interchange/schema/control.cbor, or replace write with check to compare without writing. The example is the registered artifact producer; its explicit root is a runtime input. Its argument handling, publication path and comparison mode are shared directly with the fixed-point control, which executes both modes in a fresh runtime directory, checks refusal of an absent or changed artifact, and verifies that comparison does not repair bytes. (`claim:documents:control-artifact-fixed-point`) compares the committed bytes with production regeneration, independent expected bytes and decoded source on every suite execution. The artifact is its exact bytes and has no digest.

The independent corpus at packages/interchange/tests/corpus/control-schema.json has thirty-seven distinct byte inputs in authored, unsorted case order. Its producer packages/interchange/tests/control_vectors.py uses its own RFC 8949 integer, array, map and UTF-8 framing, calling no Rust implementation or helper. The hash audit's control-schema-vectors family regenerates and compares the entire corpus before accounting its byte strings; the Rust suite reads that committed corpus and invokes no interpreter. The ten positive inputs include the admitted source and a maximal patch; the twenty-seven negatives separately vary roles, editions, content and original canonical bytes, including duplicate and unsorted keys, indefinite length, a non-map document, a non-integer key, tagged content and both unpaired-surrogate forms. This finite conformance and robustness evidence establishes no SDL semantics, register agreement, measured bounds, resolver or service. The control register and both node-role coordinates remain without artifacts.

## Scoped evidence admissions · `sec:interchange:evidence`

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-cddl-coverage` For (`[ROOT-dec:xchg:cddl-coverage]`), The committed grammar corpus and operator fixtures cover parsing and the documented evaluation subset. This is the current corpus witness, not a proof over every grammar derivation. Evidence: (`[CDDLSERDE-claim:parse:the-standards-corpus-parses]`), (`claim:cddl:every-operator-of-the-subset-is-admitted`), (`claim:cddl:an-unevaluable-operator-is-refused-wherever-it-stands`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-evaluable-subset` For (`[ROOT-dec:xchg:evaluable-subset]`), Each supported operator is admitted and the unsupported operators are refused at their actual sites; no unsupported operator is approximated. Evidence: (`claim:cddl:every-operator-of-the-subset-is-admitted`), (`claim:cddl:an-unevaluable-operator-is-refused-wherever-it-stands`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-float-bits` For (`[ROOT-dec:xchg:float-bits]`), Canonical float fixtures pin accepted widths and NaN refusals; sampled bit patterns are compared to the independent width oracle. The bounded corpus and recorded property cases support the present implementation. Evidence: (`claim:encoding:a-float-stands-in-its-shortest-form`), (`claim:properties:sampled-floats-use-the-independent-minimal-width`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-nan-policy` For (`[ROOT-dec:xchg:nan-policy]`), Acquisition fixtures refuse noncanonical NaN payloads and the negative sign with `NonCanonicalFloat`; canonical float fixtures pin accepted widths and decoder refusals; sampled bit patterns are compared to the independent width oracle. The bounded corpus and recorded property cases support the present implementation. Evidence: (`claim:encoding:float-acquisition-refuses-noncanonical-nans`), (`claim:encoding:a-float-stands-in-its-shortest-form`), (`claim:properties:sampled-floats-use-the-independent-minimal-width`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-nesting-policy` For (`[ROOT-dec:xchg:nesting-policy]`), Deep canonical decode/encode and derived value walks, including teardown, execute with explicit work stacks. These concrete depth witnesses do not claim an unbounded machine resource supply. Evidence: (`claim:properties:the-deep-paths-are-iterative`), (`claim:properties:the-derived-walks-are-iterative-too`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-prefix-public` For (`[ROOT-dec:xchg:prefix-public]`), An external public consumer distinguishes consumed prefix extent from strict whole-input decoding; generated envelopes preserve routing within the declared prefix bound. Evidence: (`claim:vectors:public-prefix-extent`), (`claim:properties:generated-prefix-dispatch-preserves-envelope-routing`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-public-printer` For (`[ROOT-dec:xchg:public-printer]`), The externally exercised printer normalizes layout while the type-identity witness distinguishes spelling from structural identity; the current public surface remains callable by consumers. Evidence: (`claim:inclusion:identity-of-type-is-the-printers-question`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-regexp-engine` For (`[ROOT-dec:xchg:regexp-engine]`), The seam uses whole-subject XSD matching and a deterministic operations budget; an independent automaton checks declared subset membership, including nullable repetition. Current fork corrections and the pathological split are recorded in the regexp provenance and interchange documentation; no linear-time claim is made. Evidence: (`[DOCMODEL-claim:regexp:a-pattern-matches-the-whole-subject]`), (`[DOCMODEL-claim:regexp:the-budget-bounds-every-walk]`), (`[DOCMODEL-claim:regexp:the-oracle-agrees-with-language-facts]`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-regexp-seam` For (`[ROOT-dec:xchg:regexp-seam]`), The seam uses whole-subject XSD matching and a deterministic operations budget; an independent automaton checks declared subset membership, including nullable repetition. Current fork corrections and the pathological split are recorded in the regexp provenance and interchange documentation; no linear-time claim is made. Evidence: (`[DOCMODEL-claim:regexp:a-pattern-matches-the-whole-subject]`), (`[DOCMODEL-claim:regexp:the-budget-bounds-every-walk]`), (`[DOCMODEL-claim:regexp:the-oracle-agrees-with-language-facts]`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-registry-loading` For (`[ROOT-dec:xchg:registry-loading]`), The public sequence acquisition witnesses retain an ascending chain and stop at the first named refusal, without inventing a different loading service. Evidence: (`claim:registry:acquire-all-stops-at-the-first-refusal`), (`claim:registry:acquire-all-takes-a-whole-ascending-chain`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-restraint-enforcement` For (`[ROOT-dec:xchg:restraint-enforcement]`), Acquisition refuses undeclared restrained reaches; the explicit lenient option changes that check alone in the fixture. Evidence: (`claim:registry:an-implicit-reach-is-refused`), (`claim:registry:leniency-relaxes-the-reach-alone`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-theory-sharing` For (`[ROOT-dec:xchg:theory-sharing]`), Registry reacquisition preserves the held theory and refuses a changed same identity. This witnesses immutable sharing at the current public registry boundary. Evidence: (`claim:registry:a-held-theory-is-immutable`), (`claim:registry:re-acquiring-the-held-theory-changes-nothing`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-type-identity` For (`[ROOT-dec:xchg:type-identity]`), Expression printing and reached rule identities determine the checked type identity; equivalent layout alone cannot alter it. Evidence: (`claim:inclusion:identity-of-type-is-the-printers-question`), (`claim:inclusion:an-identity-is-the-expression-and-the-rules-it-reaches`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-dec-xchg-utf8-policy` For (`[ROOT-dec:xchg:utf8-policy]`), The canonical decoder refuses invalid UTF-8 at the named byte while valid text remains in the single string representation. Evidence: (`claim:encoding:a-text-string-must-be-valid-utf8`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-req-xchg-determinism` For (`[ROOT-req:xchg:determinism]`), Bounded generated values round-trip uniquely and sampled byte strings are refused or retained byte for byte; the independent canonical vector corpus supplements those recorded property cases. Evidence: (`claim:properties:generated-values-have-unique-canonical-names`), (`claim:properties:sampled-bytes-are-refused-or-preserved`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-req-xchg-regexp-guard` For (`[ROOT-req:xchg:regexp-guard]`), The seam uses whole-subject XSD matching and a deterministic operations budget; an independent automaton checks declared subset membership, including nullable repetition. Current fork corrections and the pathological split are recorded in the regexp provenance and interchange documentation; no linear-time claim is made. Evidence: (`[DOCMODEL-claim:regexp:a-pattern-matches-the-whole-subject]`), (`[DOCMODEL-claim:regexp:the-budget-bounds-every-walk]`), (`[DOCMODEL-claim:regexp:the-oracle-agrees-with-language-facts]`).

**Amendment (Scoped evidence admission)** · `amend:foundation:evidence-verif-xchg-label-pattern-crosscheck` For (`[ROOT-verif:xchg:label-pattern-crosscheck]`), The declared namespace pattern is compared with the hand-written label recognizer over the committed near-miss and generated subject corpus; the premise is the current declared pattern set. Evidence: (`[DOCMODEL-claim:regexp:the-namespace-pattern-recognizes-labels]`).
