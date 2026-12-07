**Record (Interchange design)** · `rec:xchg:design-record` Status: accepted. Scope: The pn-interchange design and its implementation obligations. Depends on: (`rec:interchange:decision`). Does not establish: Implementation readiness establishes no external consumer or namespace allocation.

# The Interchange Crate — Design · `spec:xchg:design`

_Phase 2 of this four-record structure: design and implementation. The Decisions state the implementation contract and the Gate states its verification obligations._

This document is the ratified design for `https://github.com/siedelweber/pn-transport/tree/9a38f4143c5d9624a0a874ab1ebe54e224c15ed2/packages/interchange`, the first-party CBOR and CDDL library whose concept closed in phase 1. It fixes the crate's module map, its complete public API surface at rustdoc level, its error taxonomy, its handling of the description language, the confinement of the regular-expression seam, the acceptance and dispatch surface, its dependencies with individual arguments, and a sized test plan; and it ends with the gate that implementation must discharge. It decides nothing the conventions decide: every design element traces to a label of the interchange conventions, and where the conventions could be read two ways, the reading is a Decision of this document, justified where its topic lives.

The document practices the labeling discipline: the label at each heading or environment head is that environment's mint; a parenthesized label in running text is a same-owner citation; material in fenced blocks and double-backtick spans is displayed without participating. Every label minted here has area `xchg`; the document title mints nothing. Same-owner citations reach the concept document's labels unprefixed, both documents being one owner. Citations of the conventions resolve to record 008; the implementation records share the PEERNETWORK owner.

**Caveat (Artifact structure)** · `cav:xchg:process-template` The phase plan (`preview:xchg:phase-plan`) supplies the artifact structure: public API surface, module map, error taxonomy, dependency justifications and sized test plan. These four records carry that structure in this repository; no external process template is needed to interpret it.

## Crate layout · `sec:xchg:layout`

**Decision (Home and layout)** · `dec:xchg:crate-layout` The designed foundation is (`dec:decomposition:document-crates`): pn-cbor-serde owns CBOR values and the shared byte/serde machinery; pn-cddl-serde owns the general CDDL structure and text pair, independently of CBOR; pn-document owns their evaluation interface, checked structural documents and publication; pn-envelope owns namespace/version rules, registry and stamped case selection; pn-hash owns the independent 32-byte protocol and optional backend. pn-interchange remains at `https://github.com/siedelweber/pn-transport/tree/9a38f4143c5d9624a0a874ab1ebe54e224c15ed2/packages/interchange`, package `pn-interchange`, library pn_interchange, as the same-type facade and existing transport adaptation surface, not another envelope or evaluator. The node owns the API control carriers as `pn::control_schema` and `pn::control_register`. pn-document-derive supplies codec/document/envelope attributes as build-host code. One value model per notation, scalar encoder, head and item grammar shared by the owned and slice drivers, and membership evaluator remain. Workspace edition, compiler and std-only targets remain; the derive is a proc-macro library. This ownership design admits no new dependency execution by itself. Hash, the notation leaves, the evaluator and the envelope extraction are built, together with public CBOR profiles, omission, references and allocation drivers. The evaluator, its prepared controls, pattern execution and reservation boundary are extracted into pn-document. Assigned theories, registry, acceptance, namespace/version, open-companion conventions and the bounded staged reader are extracted into pn-envelope; pn-interchange re-exports their public types as the same-type facade. The codec attribute is built; the supported document and envelope declaration subsets are stated under (`rule:xchg:document-schema`). The unused private bridge, writer and reader, is retired; declared publication uses the shared public profile bridge with admitted reservations, and declared reading owns its validated-view traversal. Checked Rust schema values and the comment-preserving text pair are built. The act/witness family providers and admitted naming composition are built at their domain consumer; other named providers and instance-shape inference remain designed. Structural and one-case envelope declaration status is owned by (`rule:xchg:document-schema`). The secrecy-only commitment adapter is removed under (`amend:observe:secret-canonical-encoding`) without relocating the shared grammar or changing canonical bytes.

**Model (Module map)** · `model:xchg:module-map`

The designed ownership of (`dec:decomposition:document-crates`) within the selected pn-transport source is packages/hash for the mirror/backend/adapter; packages/cbor-serde for Value, one scalar writer and head and item grammar shared by the owned and slice drivers, modes and Ref; packages/cddl-serde for general CDDL Schema, AST/comments, parsing, printing, resolution, checked Rust builders, shared instances and neutral structural comparison; packages/document for evaluator/control/pattern execution, borrowed evaluation, structural selection, checked fields and publication; packages/envelope for namespace/version, assigned-theory/registry/acceptance, inclusion/open-companion conventions and stamped policy; and packages/document-derive for attributes. packages/interchange retains facade re-exports and existing transport adapters over these owners. The node owns the API control carriers as `pn::control_schema` and `pn::control_register`. No evaluator is retained in a notation crate, no namespace/version policy in pn-document and no implementation is copied. This is the ownership design. Hash, the notation leaves, the evaluator and the envelope extraction are built, together with public CBOR profiles, omission, references and allocation drivers. The evaluator, its prepared controls, pattern execution and reservation boundary are extracted into pn-document. Assigned theories, registry, acceptance, namespace/version, open-companion conventions and the bounded staged reader are extracted into pn-envelope; pn-interchange re-exports their public types as the same-type facade. The codec attribute, one-case map document attribute and one-case body-at-key-two envelope attribute are built; additional envelope cases remain designed. The unused private bridge, writer and reader, is retired; declared publication uses the shared public profile bridge with admitted reservations, and declared reading owns its validated-view traversal. Checked Rust schema values and the comment-preserving text pair are built. The act/witness family providers and admitted naming composition are built at their domain consumer; other named providers and instance-shape inference remain designed. The one-case envelope declaration is built.

**Remark (Split lines)** · `rem:xchg:split-lines` The designed extraction follows (`dec:decomposition:document-crates`): independent CBOR and CDDL notation libraries meet first in pn-document, which owns evaluation whole. Existing evaluation imports Value, canonical views and pattern execution, so a CDDL-owned generic walk is not retained beside a document binding. Existing fragment/inclusion/companion wrappers import ContentKey and NamespaceLabel and belong to pn-envelope; neutral syntax comparison and transformations belong to pn-cddl-serde. pn-interchange remains a facade, not a reverse dependency or second owner. The extraction, same-type facade and one-case declaration and publication routes are built; broader selection and naming remain designed.

## The data language · `sec:xchg:data-language`

**Signature (Value model)** · `sig:xchg:value-model` One type denotes every structure of the admitted data model (`lang:interchange:data-language`). Its invariant is that every inhabitant is a member of the data language: there is no non-canonical `Value`.

```rust
/// A structure of the data language.
///
/// Every inhabitant has exactly one name ([`Value::to_canonical_bytes`]),
/// and byte equality of names decides equality of structures.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Value {
    /// Major type 0: an integer in `[0, 2^64)`.
    Unsigned(u64),
    /// Major type 1: an integer in `[-2^64, -1]`.
    Negative(Negative),
    /// Major type 2.
    Bytes(Bytes),
    /// Major type 3, valid UTF-8 by construction.
    Text(Text),
    /// Major type 4.
    Array(Array),
    /// Major type 5, canonically ordered and duplicate-free by construction.
    Map(Map),
    /// Major type 6.
    Tag(Tag),
    /// Major type 7, simple values `false` and `true`.
    Bool(bool),
    /// Major type 7, simple value `null`.
    Null,
    /// Major type 7, every other simple value — restrained.
    Simple(Simple),
    /// Major type 7, floating point — restrained.
    Float(Float),
}

impl Value {
    /// Build an integer, choosing major type 0 or 1 by sign.
    pub fn integer(v: i128) -> Result<Value, ValueError>;
    /// The value's canonical name. Total.
    pub fn to_canonical_bytes(&self) -> Vec<u8>;
    /// Append the canonical name to `out`. Total.
    pub fn write_canonical(&self, out: &mut Vec<u8>);
    /// The length of the canonical name, without producing it.
    pub fn canonical_len(&self) -> usize;
    /// Decode one canonical name; trailing bytes are an error.
    pub fn from_canonical_bytes(bytes: &[u8]) -> Result<Value, DecodeError>;
    /// Decode one canonical name from the head, returning the bytes consumed.
    pub fn from_canonical_prefix(bytes: &[u8]) -> Result<(Value, usize), DecodeError>;
}
```

The four newtypes exist exactly where an invariant lives, and nowhere else — `Array` is a plain sequence with no invariant of its own beyond its elements, and carries a newtype only for the teardown duty of (`impl:xchg:iterative-teardown`).

```rust
/// A major-type-1 integer, held as its encoded argument `n`, denoting `-1 - n`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Negative(u64);
impl Negative {
    pub const fn from_argument(n: u64) -> Negative;
    pub fn from_i128(v: i128) -> Result<Negative, ValueError>;
    pub const fn argument(self) -> u64;
    pub const fn get(self) -> i128;
}

/// A byte string.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Bytes(Box<[u8]>);
impl Bytes { pub fn as_slice(&self) -> &[u8]; pub fn into_vec(self) -> Vec<u8>; }
impl From<Vec<u8>> for Bytes {}
impl AsRef<[u8]> for Bytes {}

/// A text string, valid UTF-8 by construction.
#[derive(Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Text(String);
impl Clone for Text { fn clone(&self) -> Self; }
impl Text { pub fn as_str(&self) -> &str; pub fn into_string(self) -> String; }
impl From<String> for Text {}
impl TryFrom<Vec<u8>> for Text { type Error = ValueError; }

/// A sequence.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Array(Vec<Value>);
impl Array {
    pub fn new(items: impl IntoIterator<Item = Value>) -> Array;
    pub fn as_slice(&self) -> &[Value];
    pub fn into_vec(self) -> Vec<Value>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
impl FromIterator<Value> for Array {}

/// A map whose entries stand in the bytewise-lexicographic order of their
/// encoded keys, keys pairwise distinct.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Map(Vec<(Value, Value)>);
impl Map {
    /// Sort into canonical order and refuse duplicate keys.
    pub fn new(entries: impl IntoIterator<Item = (Value, Value)>) -> Result<Map, ValueError>;
    pub fn get(&self, key: &Value) -> Option<&Value>;
    pub fn iter(&self) -> impl Iterator<Item = (&Value, &Value)> + '_;
    pub fn into_entries(self) -> Vec<(Value, Value)>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}

/// A tagged item — restrained.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tag { number: u64, item: Box<Value> }
impl Tag {
    pub fn new(number: u64, item: Value) -> Tag;
    pub const fn number(&self) -> u64;
    pub fn item(&self) -> &Value;
    pub fn into_item(self) -> Value;
}

/// A simple value other than `false`, `true`, and `null` — restrained.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Simple(u8);
impl Simple {
    pub const UNDEFINED: Simple = Simple(23);
    /// Refuses 20, 21, and 22, which have their own variants, and refuses
    /// 24 through 31, which no well-formed encoding produces.
    pub fn new(value: u8) -> Result<Simple, ValueError>;
    pub const fn get(self) -> u8;
}
```

**Decision (`Value` is exhaustive)** · `dec:xchg:value-exhaustive`

`Value` carries no `#[non_exhaustive]`. Its eleven variants are the closed set CBOR's major types define, and a consumer's `match` over the value model is meant to handle them completely — where the attribute would force a wildcard arm on every downstream match (verified against the Rust Reference, 2026-08-20), paid against a future variant the format makes unlikely. The attribute stays on every error enum and every verdict enum (`sig:xchg:error-taxonomy`), where new variants genuinely are expected.

**Decision (Floats are carried as canonical bits)** · `dec:xchg:float-bits` A float is held as the width and bit pattern of its shortest §4.2 form, never as a bare `f64`.

```rust
/// A floating-point value in the canonical form §4.2 fixes for it — restrained.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Float { width: FloatWidth, bits: u64 }

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FloatWidth { Half, Single, Double }

impl Float {
    pub const CANONICAL_NAN: Float;
    /// Reduces to the shortest form preserving the value.
    pub fn from_f64(v: f64) -> Result<Float, ValueError>;
    pub fn to_f64(self) -> f64;
    pub const fn width(self) -> FloatWidth;
}
```

Three consequences, each load-bearing. First, `Value` derives `Eq` and `Hash`, which a bare `f64` field forbids, and the derivation is honest: two floats are equal exactly when their names are equal, which is what (`metathm:interchange:unique-names`) asserts of structures generally. Second, the canonical reduction happens once, at construction, so encoding stays total. Third, the ordering falls out: `FloatWidth` in the order Half, Single, Double is the order of the heads `0xf9`, `0xfa`, `0xfb`, and within a width the right-aligned bits compare as the big-endian argument does, so the derived `Ord` on `Float` already is the bytewise order of names. Which bit patterns `from_f64` accepts is (`dec:xchg:nan-policy`).

**Decision (One canonical NaN)** · `dec:xchg:nan-policy`

`Float::CANONICAL_NAN` is the single NaN of the data language: `from_f64` accepts it and refuses every other NaN bit pattern with `ValueError::NonCanonicalFloat`. §4.2 leaves the choice to the protocol — one with no intent to support NaN payloads or signaling NaNs "needs to pick a single representation, typically `0xf97e00`" — and this is the pick. Nothing is normalized silently on the way in: quiet normalization would mean `from_f64(x).to_f64() != x`, a determinism trap of exactly the kind (`req:xchg:determinism`) exists to close, and it would hide from the caller that the value it handed over is not the value the crate holds. Preserving payloads, each its own structure, is refused for the opposite reason — it multiplies names for structures nothing in this project needs. Two neighbouring questions are settled by (`metathm:interchange:unique-names`) rather than here: an integer and a float of equal magnitude are distinct structures, and negative zero is distinct from zero.

**Invariant (Canonical by construction)** · `inv:xchg:canonical-by-construction` Every `Value` is a member of the data language. The invariant is carried by three validating constructors and nothing else: `Map::new` sorts and refuses duplicates, `Text` refuses invalid UTF-8, and `Float::from_f64` reduces to the shortest form. Every other variant is canonical for every inhabitant of its payload type. This is the whole of (`req:xchg:determinism`) on the encoding side: the encoder has no canonicity decision left to make, because none survived construction, and so `to_canonical_bytes` has no failure mode and no `Result`. Non-determinism is unrepresentable rather than checked for, exactly as the concept requires.

The declared document route seals a struct only after its typed structural checks, declared instance rules, operation constraints and resource reservations succeed; byte reads additionally establish canonicality and validate the complete borrowed typed candidate before selected-case presence and sealing under (`rule:xchg:declared-instance-check`). Declaration-to-schema correspondence is checked in testing and debug builds; the declared release route does not evaluate CDDL. All ordinary serialization refusals are discharged before sealing; the shared bridge publishes the complete admitted buffer under (`rule:xchg:document-construction`), with implementation faults excluded by its construction argument and debug budget evidence. The one-case declared route is built; the existing Value implementation remains unchanged.

**Proposition (Canonical order is major-type order)** · `prop:xchg:canonical-order`

`Ord` on `Value` is defined to be the bytewise-lexicographic order of canonical names, and is implemented directly rather than derived. The reason it can be implemented directly, without encoding, is that the byte order decomposes: each major type occupies its own thirty-two-byte block of initial bytes, the argument classes 24 through 27 sit at `0x18` through `0x1b` inside that block, and within one class the arguments are big-endian of equal length — the same three facts the demonstration of (`metathm:interchange:bounded-determination`) uses for unsigned integers, applied to every major type. So the comparator is: major type first, then argument class, then argument, then payload, recursing into elements and entries. Major type 1 compares by its argument `n`, which is why `Negative` holds `n` and not the value it denotes. The implementation is not trusted on the strength of this paragraph: it is the subject of a property obligation in (`tab:xchg:metatheorem-tests`), asserting that `a.cmp(b)` and `a.to_canonical_bytes().cmp(&b.to_canonical_bytes())` agree on generated pairs.

**Signature (Encoding and decoding)** · `sig:xchg:codec` Encoding is a method on `Value` (`sig:xchg:value-model`) and has no free-function form; there is one encoder with a shared grammar walk. The existing `to_canonical_bytes` returns `Vec<u8>` without a canonicity refusal, while the additive caller-budgeted route can refuse resource limits, a caller reservation or an admitted allocator request and reports its exact reservation usage. It counts with checked arithmetic through the shared walk before allocating its output, reserves counting workspace before use and reuses it for writing. Resource policy changes no canonical byte or accepted value. Decoding is likewise a constructor: `from_canonical_bytes` returns `Result<Value, DecodeError>`. Surviving ordinary entry-point signatures, behavior and bytes are unchanged; the secrecy-only commitment adapter is removed under (`amend:observe:secret-canonical-encoding`), retaining its byte evidence while the surviving operation supplies its own charged workspace and caller-limit evidence. The additive public construction route admits each buffer reservation by checked arithmetic, then the caller ceiling, then the fallible shared meter, before charging usage and executing the reservation; admitted-request usage remains available on refusal and callback panic. Ownership-transfer constructors perform no allocation, reallocation or shrink: arrays transfer a reserved vector; byte and text buffers require length equal to capacity, and text additionally requires valid UTF-8; an empty-map transfer refuses nonempty input rather than sorting. A refused transfer leaves its input buffer, address and capacity unchanged. The allocator may return more capacity than requested even for an exact reservation; a byte or text transfer that then reports spare capacity is a refusal the caller propagates, never repairs by shrinking. Callers release constructed values by explicit dispose after success and on every refusal path, including children still held in reserved vectors: transfer a partial Vec<Value> with Array::take_reserved and dispose the resulting Value::Array; drain a refused nonempty map vector and dispose each key and value. Ordinary destruction may allocate traversal storage outside the meter. The byte capacity predicate uses the documented vector-to-box guarantee. Text instead holds an owned String: valid reserved UTF-8 bytes transfer through String::from_utf8 without copying, with no box conversion on this route. Every text retains capacity equal to length; existing constructors first establish exact storage and then move it into String without allocation, and cloning preserves that invariant. Text costs one additional machine word while Value retains its existing size. No transfer relies on an assumed collection reuse optimization. Scalar unsigned values, booleans and null need no allocation. Nonempty-map and tag construction remain outside this additive route. Explicit consuming disposal uses vacated child slots as temporary parent links and releases buffers iteratively without allocation or recursive descent; ordinary destructors and existing constructors remain unchanged. A borrowed second input representation, guessed collection capacities, post-allocation charges, oversized teardown buffers and leaked inputs are set aside. These contracts exclude observation and caller callback allocations, do not establish an allocator census, and claim no construction budget for legacy values.

The decoder validates, in one pass, everything membership requires: preferred serialization at every head, no indefinite-length item of any major type, map keys sorted bytewise-lexicographically on their encoded forms and pairwise distinct, floating-point values in shortest form, text strings valid UTF-8, and no trailing bytes after the single item. Each failure carries the byte offset at which it was detected (`conv:xchg:located-errors`). Sortedness and distinctness are checked without re-encoding: the decoder retains the byte range of each encoded key as it goes and compares adjacent ranges, so an *n*-entry map costs *n* comparisons, not *n* encodings.

**Convention (Decoding refuses, never repairs)** · `conv:xchg:refuse-never-repair` There is no canonicalizing decode, no lenient mode, no feature flag, and no constructor that takes bytes and returns a repaired value. The conventions are explicit that this is not an ergonomic choice: bytes outside the data language "denote no structure", and a non-canonical input "is not a defective document to be repaired ... but no document at all, at any ceiling" (`def:interchange:acceptance`). The crate has no vocabulary for the repaired thing because the conventions have none. Consumers that hold non-canonical bytes hold bytes, and the crate's only answer about them is a `DecodeError`.

**Decision (Text strings are valid UTF-8)** · `dec:xchg:utf8-policy` The decoder refuses a major-type-3 item whose payload is not valid UTF-8, with `DecodeError::InvalidUtf8` located at the offending byte. `Text` holding `Box<str>` is what lets `NamespaceLabel` be a string type at all (`sig:xchg:label-api`), and admitting invalid UTF-8 would put a second text representation in the value model beside it, with the encoder having to choose between them. The caveat rides with the decision rather than waiting to be discovered: RFC 8949 makes UTF-8 validity a validity question and not a well-formedness one, and §4.2 says nothing about it, so this is the one place the crate is deliberately stricter than the letter of the document the data language is defined against.

**Implementation remark (Iterative teardown)** · `impl:xchg:iterative-teardown`

`Value` is a recursive type, so the compiler's derived drop glue recurses to the nesting depth of the value, and a deeply nested value produced by a hostile input would overflow the stack while being freed — after decoding succeeded, in code that never asked to touch it. The remedy is an iterative teardown: `Drop` implemented on `Array`, `Map`, and `Tag` — every variant that owns a `Value` — dismantling with an explicit worklist rather than by recursion, with `into_vec`, `into_entries`, and `into_item` as the escape hatches `Drop` otherwise closes. `Value` itself implements no `Drop`, so destructuring it in a pattern stays legal. Every walk over a value is iterative for the same reason — the decoder, `Drop`, `Ord` (`prop:xchg:canonical-order`), and, since the audit closed the hazard the remark once named, `Clone`, `PartialEq`, and `Hash` (explicit-stack post-order rebuild for the clone, worklists for the comparisons): a recursive walk would reopen the overflow on hostile depth that the iterative discipline exists to close (`dec:xchg:nesting-policy`). The evaluator's descent into a value and the CDDL parser's recursion are bounded by explicit depth limits rather than made iterative, each returning a verdict or a located error instead of overflowing.

**Invariant (Complete value copy)** · `inv:xchg:value-copy` A completed iterative Value copy preserves the source value as one complete result. This is the copy property of (`impl:xchg:iterative-teardown`).

**Decision (No nesting bound)** · `dec:xchg:nesting-policy` The decoder bounds nesting depth nowhere: depth is bounded by the length of the input and by nothing else, and membership stays exact. A bound, however generous, would refuse a legal name — and unlike a theory the crate cannot evaluate, for which the conventions supply a refusal clause and a truncation rule, the data language offers none: membership is exact. The price is paid in the implementation rather than in the specification: every recursive walk in the crate, teardown included, is written iteratively (`impl:xchg:iterative-teardown`), and the one-million-deep property of (`tab:xchg:metatheorem-tests`) is what keeps that honest instead of aspirational.

The policy's second price is memory, measured and accepted as a linear resource-use bound: a decoded value costs roughly forty-eight times its encoded size in the worst case — a hostile input of nested one-byte heads buys a tree of allocated nodes — linearly and without a cap, because a cap is a bound by another name. A consumer decoding untrusted bytes sizes its input limit, not this crate's depth: bounding the *bytes it accepts* bounds the memory by this factor, and the crate's rustdoc says so where the decoder is documented.

## The envelope · `sec:xchg:envelope`

**Signature (Namespace labels)** · `sig:xchg:label-api`

```rust
/// A namespace label: two or more dot-separated atoms over `a`–`z` and `0`–`9`,
/// hyphens interior only, at most 255 bytes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamespaceLabel(Box<str>);

impl NamespaceLabel {
    pub fn parse(s: &str) -> Result<NamespaceLabel, LabelError>;
    pub fn as_str(&self) -> &str;
    /// The atoms, left to right: the descent of the rooted tree.
    pub fn atoms(&self) -> impl Iterator<Item = &str> + '_;
    /// The label with its last atom removed, when two or more remain.
    pub fn parent(&self) -> Option<NamespaceLabel>;
    /// Whether authority over `self` confers authority over `other`.
    pub fn is_prefix_of(&self, other: &NamespaceLabel) -> bool;
}
impl FromStr for NamespaceLabel { type Err = LabelError; }
impl fmt::Display for NamespaceLabel {}
impl AsRef<str> for NamespaceLabel {}
impl TryFrom<&str> for NamespaceLabel { type Error = LabelError; }
```

`parse` delegates to one const-evaluable hand-written byte scanner over the ABNF of (`gram:interchange:label-grammar`), with no regular-expression engine anywhere near it; its runtime adapter retains the offending scalar and character position in `LabelError`. The XSD engine requirement is R11 in (`tab:xchg:functional`). The fixed label and CDDL grammars are scanned directly, keeping regular-expression matching confined to `.regexp`. The grammar is normative for shape and the ABNF is what is implemented; the length bound of 255 bytes comes from that Grammar's own sentence, not from the schema's `.size`. `is_prefix_of` is atom-wise, not byte-wise: `com.exa` is not a prefix of `com.example`, and the accessor exists because the Grammar makes the tree's prefix authority a real relation rather than a metaphor.

**Convention (Two recognizers, one language)** · `conv:xchg:two-recognizers` The crate recognizes namespace labels twice by two independent routes, and this is deliberate rather than redundant. `NamespaceLabel::parse` implements the ABNF. The base theory (`schema:interchange:global`) recognizes the same shape through `namespace-form`, a `.regexp` pattern evaluated by the seam of (`sec:xchg:regexp`), and that route runs whenever the base theory is applied to a document. The conventions themselves say which governs — "the `.regexp` operationalizes the shape fixed by the ABNF ..., which is normative for shape where the two could be read to differ" — so the ABNF scanner is the authority and the pattern is the operationalization. The two agreeing is a checkable fact, and (`verif:xchg:label-pattern-crosscheck`) checks it.

**Signature (Versions and coordinates)** · `sig:xchg:version-api`

```rust
/// A version triple, ordered lexicographically by major, then minor, then patch.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version { major: u64, minor: u64, patch: u64 }

impl Version {
    pub const fn new(major: u64, minor: u64, patch: u64) -> Version;
    pub const fn major(self) -> u64;
    pub const fn minor(self) -> u64;
    pub const fn patch(self) -> u64;
    pub fn to_value(self) -> Value;
    pub fn from_value(v: &Value) -> Result<Version, EnvelopeError>;
}

/// An assignable coordinate: a label, a major, a minor. Patch does not occur.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Coordinate { label: NamespaceLabel, major: u64, minor: u64 }

impl Coordinate {
    pub fn new(label: NamespaceLabel, major: u64, minor: u64) -> Coordinate;
    pub fn label(&self) -> &NamespaceLabel;
    pub const fn major(&self) -> u64;
    pub const fn minor(&self) -> u64;
}
```

The field declaration order of `Version` is load-bearing: Rust's derived `Ord` compares struct fields in declaration order, so major-then-minor-then-patch *is* the lexicographic order (`def:interchange:versions`) fixes, and no hand-written comparator is needed. That `Coordinate` has no patch field is the API-level form of (`inv:interchange:patch-identity`): patch is not part of any coordinate, so there is no place in the registry's key for it to be mistakenly consulted.

**Signature (Documents and content)** · `sig:xchg:document-api`

```rust
/// A content key: an unsigned integer strictly greater than 1.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContentKey(u64);
impl ContentKey {
    pub fn new(key: u64) -> Result<ContentKey, EnvelopeError>;
    pub const fn get(self) -> u64;
}

/// The content of a document: its restriction to the keys above 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Content(BTreeMap<u64, Value>);
impl Content {
    pub fn new() -> Content;
    pub fn insert(&mut self, key: ContentKey, value: Value) -> Option<Value>;
    pub fn get(&self, key: u64) -> Option<&Value>;
    pub fn keys(&self) -> impl Iterator<Item = u64> + '_;
    pub fn iter(&self) -> impl Iterator<Item = (u64, &Value)> + '_;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}

/// The envelope: the namespace label at key 0 and the version at key 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Envelope { label: NamespaceLabel, version: Version }
impl Envelope {
    pub fn new(label: NamespaceLabel, version: Version) -> Envelope;
    pub fn label(&self) -> &NamespaceLabel;
    pub const fn version(&self) -> Version;
    pub fn peek(prefix: &[u8]) -> Result<(Envelope, usize), EnvelopeError>;
}

/// A document of the data language.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Document { envelope: Envelope, content: Content }
impl Document {
    /// Total: every argument is already validated.
    pub fn new(envelope: Envelope, content: Content) -> Document;
    pub fn from_canonical_bytes(bytes: &[u8]) -> Result<Document, EnvelopeError>;
    pub fn to_canonical_bytes(&self) -> Vec<u8>;
    pub fn envelope(&self) -> &Envelope;
    pub fn content(&self) -> &Content;
    pub fn to_value(&self) -> Value;
    pub fn try_from_value(v: &Value) -> Result<Document, EnvelopeError>;
}
```

`Content` is `BTreeMap<u64, Value>` and not a `Map`, for a reason the conventions supply: content keys are unsigned integers, and bytewise-lexicographic order on the canonical names of unsigned integers coincides with numeric order — proved in the demonstration of (`metathm:interchange:bounded-determination`) — so `BTreeMap`'s iteration order already *is* canonical map order, and the encoder can walk it straight out. That `Content` is keyed by `ContentKey` on the way in and by `u64` on the way out is deliberate: the invariant is enforced where values enter, and lookups by a literal are ergonomic.

`Document::new` is total, which is the envelope's share of (`req:xchg:determinism`): a document assembled through the API is in the data language by the types of its parts, with no assembly-time check to forget. The prose definition of a document — a map, unsigned-integer keys throughout, key 0 a namespace label, key 1 a version (`lang:interchange:data-language`) — is exactly the shape of the struct, so the struct is the definition and `try_from_value` is the only place the definition is checked.

`to_value` materializes the map view that satisfaction consumes. The cost is one allocation per check; avoiding it means teaching the evaluator to walk a `Document` directly, which is a deferred optimization, not a version-1 concern.

**Bound (The 296-byte prefix)** · `bound:xchg:prefix-bound`

```rust
/// The greatest number of bytes `Envelope::peek` reads.
pub const MAX_ENVELOPE_PREFIX: usize = 296;
```

The constant is the bound (`metathm:interchange:bounded-determination`) derives — a map head of at most 9, key 0 at 1, a label at 2 + 255, key 1 at 1, and a version of a 1-byte array head plus three uint heads of at most 9 — and the crate makes it an API guarantee rather than an incidental property. `Envelope::peek` reads the map head, key 0 and its label, key 1 and its version, and stops, returning the bytes consumed; the return value is what the obligation in (`tab:xchg:metatheorem-tests`) asserts against the constant. `peek` validates preferred serialization on every head it reads and requires the first two keys to be 0 and 1 in that order, which is what makes its answer agree with a full decode's whenever a full decode succeeds. A prefix too short to carry the envelope is `EnvelopeError::Truncated { needed_at_least }`, not a rejection.

**Caveat (Prefix dispatch certifies no membership)** · `cav:xchg:prefix-caveat`

`Envelope::peek` and `dispatch_prefix` (`sig:xchg:verdict-api`) answer which instrument governs a document; they do not answer whether the bytes are a document. A byte sequence with a well-formed envelope and a non-canonical tail is not in the data language at all, and the crate's verdict on it is a `DecodeError` reached through `Document::from_canonical_bytes` — never a `Verdict`. The prefix path exists because the conventions single out this exact coexistence — "nothing beyond the envelope need be examined before the document's governing instrument is known" — and it is the routing decision that is early, never the acceptance. Every rustdoc paragraph on the prefix path says so.

## Theories and the description language · `sec:xchg:theories`

**Decision (Full parse, documented evaluation)** · `dec:xchg:cddl-coverage` The parser implements the CDDL grammar of RFC 8610 entire, as the ABNF of that document's Appendix B gives it; the evaluator implements a documented subset of the control-operator vocabulary, and a theory using anything outside it is refused rather than approximated.

The asymmetry is forced by the conventions, read closely. The description language is "CDDL (RFC 8610) entire", narrowing the operator vocabulary "nowhere" (`lang:interchange:description-language`), and the assignable fragment is "structural, not lexical" — it constrains the top-level map rule and nothing below a content key, where "the type at a content key is any type of the description language, control operators of the registry included" (`gram:interchange:assignable-fragment`). So fragment membership is a question about the whole parsed theory, and the key-by-key identity comparison of (`inv:interchange:minor-inclusion`) compares "the expression together with every rule it references" — neither is answerable over a theory the crate could not parse. Parsing must therefore be complete.

Evaluation need not be, and the conventions say so in the same Grammar: "Whether a host processes a given theory's CDDL is the host's policy, not the fragment's: a reader that will not process an assigned theory holds neither it nor anything above it in that major — refusal truncates, preserving downward-closed holding". A gap in the evaluator is thus a first-class, specified outcome and not a shortcut, provided it surfaces as refusal at acquisition and never as a silent pass. Which operators the version-1 evaluator covers is (`dec:xchg:evaluable-subset`).

**Decision (The evaluable subset)** · `dec:xchg:evaluable-subset` The version-1 evaluator implements ten control operators of RFC 8610 §3.8: `.size` and `.regexp`; the numeric comparisons `.gt`, `.ge`, `.lt`, and `.le`; the equalities `.eq` and `.ne`; and `.default` and `.bits`. The four that remain — `.cbor`, `.cborseq`, `.within`, and `.and` — refuse with `TheoryError::Unevaluable`, named in the message, at `Theory::parse`.

The ten cover what a plausible envelope theory writes, and each is individually small; the three the conventions themselves employ are among them. `.cbor` and `.cborseq` are held back for a reason of substance rather than of budget: they nest the data language inside itself, and whether the nested item must itself be canonical is a question the conventions do not answer — one that wants a ruling of its own before an evaluator answers it by accident. Refusal is the specified outcome and not a shortcut: a reader that will not process an assigned theory holds neither it nor anything above it in that major (`gram:interchange:assignable-fragment`), which `Registry::refuse` (`sig:xchg:registry-api`) is the API form of. The borrowed evaluator supports inclusive bounded .size (a..b) controls for byte and text strings; its finite bound recognizer is shared with declaration correspondence. This support does not add array declarations.

**Invariant (Prepared control vocabulary)** · `inv:xchg:prepared-controls` Every control operation reached through a successfully prepared evaluation instrument belongs to the admitted evaluable subset; unsupported controls are refused during preparation, before membership is evaluated. This is the prepared-instrument property of (`dec:xchg:evaluable-subset`) and (`judg:xchg:satisfaction-total`).

**Signature (Theory surface)** · `sig:xchg:theory-api`

```rust
/// An assigned theory: a sentence of the assignable fragment, parsed,
/// resolved, and evaluable. Immutable.
#[derive(Clone, Debug)]
pub struct Theory { /* private */ }

impl Theory {
    /// Parse, check fragment membership, resolve every reference, compile
    /// every `.regexp` pattern, and verify every control operator is one
    /// this crate evaluates. Every failure mode is a `TheoryError`.
    pub fn parse(source: &str) -> Result<Theory, TheoryError>;
    /// The source as given, byte for byte.
    pub fn source(&self) -> &str;
    /// The label pinned at key 0.
    pub fn label(&self) -> &NamespaceLabel;
    /// The major and minor pinned at key 1; patch is free.
    pub fn coordinate(&self) -> (u64, u64);
    /// The content keys the theory enumerates, in ascending key order.
    pub fn slots(&self) -> impl Iterator<Item = KeySlot<'_>> + '_;
    pub fn slot(&self, key: u64) -> Option<KeySlot<'_>>;
    /// The open companion. Derived, total, and of a different type.
    pub fn open_companion(&self) -> OpenTheory;
    /// Which positions of this theory reach a restrained value, and how.
    pub fn restraint(&self) -> RestraintReport;
    /// Normalized CDDL, for diagnostics and for structural comparison.
    pub fn to_cddl(&self) -> String;
}

/// One enumerated content key of an assigned theory.
#[derive(Copy, Clone, Debug)]
pub struct KeySlot<'a> { /* private */ }
impl<'a> KeySlot<'a> {
    pub fn key(&self) -> ContentKey;
    pub fn required(&self) -> bool;
    pub fn type_source(&self) -> &'a str;
}

/// The open companion of an assigned theory: the minor position freed to
/// `uint`, the closure replaced by the base theory's wildcard, nothing else
/// moved. Derived, never assigned — no registry accepts this type.
#[derive(Clone, Debug)]
pub struct OpenTheory { /* private */ }
impl OpenTheory {
    pub fn floor(&self) -> (u64, u64);
    pub fn label(&self) -> &NamespaceLabel;
    pub fn to_cddl(&self) -> String;
}

/// The base theory, satisfied by every document before any assignment is
/// consulted. Constitutionally prior: reached without dispatch.
pub fn global() -> &'static BaseTheory;

#[derive(Debug)]
pub struct BaseTheory { /* private */ }
```

That `OpenTheory` is a type distinct from `Theory`, and that `Registry::acquire` takes a `Theory`, is how the crate enforces "Open(S) is derived, never assigned — it enters no registry" (`def:interchange:open-companion`). The clause is not a runtime check that could be forgotten; it is a signature that does not typecheck.

**Decision (The CDDL printers are public)** · `dec:xchg:public-printer`

`Theory::to_cddl` and `OpenTheory::to_cddl` are public. They exist internally for diagnostics and for the companion comparison of (`alg:xchg:companion`), and a diagnostic that cannot show the theory a document failed against is a poor diagnostic; a consumer telling a reader which instrument governed wants the same text. The cost is a committed output, and the rustdoc bounds it: what these print is normalized CDDL rather than the source, and its exact shape is not stable across versions, so a consumer diffing it against a stored string relies on something the crate does not promise. `Theory::source` is what that consumer wants instead, and it returns the source byte for byte.

**Judgment (Satisfaction, total after acquisition)** · `judg:xchg:satisfaction-total`

```rust
/// The outcome of `d ⊨ S`. Structural only: it inspects the shape and values
/// of `d` against `S` and nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Satisfaction { Holds, Fails(Vec<Mismatch>) }

impl Satisfaction { pub fn holds(&self) -> bool; }

/// One way a document failed a theory, located by content key where the
/// failure has one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mismatch { /* private */ }
impl Mismatch {
    pub fn key(&self) -> Option<ContentKey>;
    pub fn at(&self) -> &str;
    pub fn expected(&self) -> &str;
    pub fn found(&self) -> &str;
    pub fn kind(&self) -> MismatchKind;
}

/// Which kind of failure a `Mismatch` reports.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MismatchKind {
    /// A value outside its type, a required key absent, a key not enumerated.
    Unsatisfied,
    /// A `.regexp` match ran out of the seam's operation budget.
    BudgetExhausted { budget: usize },
}

pub fn satisfies(d: &Document, s: &Theory) -> Satisfaction;
pub fn satisfies_open(d: &Document, s: &OpenTheory) -> Satisfaction;
pub fn satisfies_global(d: &Document) -> Satisfaction;
```

No `Result` appears, and the absence is the design. Every way satisfaction could fail to *compute* — unparseable source, a theory outside the fragment, a `.regexp` pattern that will not compile, a control operator the evaluator does not implement — is caught by `Theory::parse` and surfaces as a `TheoryError` there. By the time a `Theory` exists, evaluation is total: the document is finite, the theory is finite, and every pattern in it was compiled — not executed — at parse time (`dec:xchg:regexp-seam`). Two boundedness facts carry the claim past its naive reading, both measured during implementation. A non-productive rule cycle — `a = b`, `b = a` — parses, resolves, and sits in the fragment, and finiteness of the theory alone does not stop a walk through it; the evaluator carries a visited set, under which such a rule denotes no value. And a `.regexp` match runs under the seam's deterministic operation budget, whose exhaustion is the judgment's one runtime refusal, rendered as a located mismatch of kind `MismatchKind::BudgetExhausted` and never as an answer (`req:xchg:regexp-guard`). Failing to satisfy is then never an error but a negative judgment, which is what (`judg:interchange:satisfaction`) says it is.

One evaluation detail is settled by the fragment rather than by us. In general CDDL, matching a map against a group carrying both explicit entries and a wildcard is a search; here the assignable fragment pins every content key to a literal unsigned integer, so each map entry has at most one explicit entry it can match and the remainder falls to the wildcard — matching is deterministic, and the fragment's structural restriction is what buys it. The precise matching rules to implement are RFC 8610 Appendix C together with the cut semantics of its §3.5.4, verified against that document at implementation rather than inferred here.

**Algorithm (Assignable-fragment membership)** · `alg:xchg:fragment-check` Run over the parsed and resolved theory, refusing with a located `TheoryError` at the first failure. The clauses are exactly the fragment's own (`gram:interchange:assignable-fragment`) together with the extension conditions of (`sig:interchange:theory-assignment`):

1. Exactly one top-level map rule is the theory's root.
2. Key 0 is present, pinned to a text-string literal, and that literal parses as a namespace label by `NamespaceLabel::parse`.
3. Key 1 is present, pinned to a three-element array whose first two elements are literal unsigned integers and whose third is `uint` — the patch position free, and free in that exact shape.
4. Every remaining entry has a literal unsigned-integer key strictly greater than 1, with optionality marked or not; keys are pairwise distinct.
5. The map is closed: no wildcard, no `* key => value` entry, no unwrapped group extending it.
6. The type at each content key is any type of the description language, and is not constrained further.

Clause 6 is the one that must be written down as a *non*-check: the fragment restricts the constructor vocabulary nowhere, so a membership checker that rejects an exotic type at a content key is wrong, not strict. The evaluator may refuse such a theory (`dec:xchg:cddl-coverage`), and that refusal is a different verdict at a different place, reported as `TheoryError::Unevaluable` and never as `TheoryError::NotInFragment`.

**Algorithm (Minor inclusion, key by key)** · `alg:xchg:inclusion-check`

```rust
/// The outcome of the additive-minor check between two assigned theories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inclusion { Holds, Violated(Vec<InclusionBreach>) }

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InclusionBreach {
    /// A content key of the earlier theory is absent from the later one.
    KeyDropped { key: ContentKey },
    /// A shared key's type is not identical.
    TypeChanged { key: ContentKey, earlier: String, later: String },
    /// A shared key's requiredness is not identical.
    RequirednessChanged { key: ContentKey, earlier: bool, later: bool },
    /// A key new at the later minor is not optional.
    NewKeyRequired { key: ContentKey },
}

/// Check that `later` extends `earlier` additively. Both must be assigned
/// theories of the same label and major, with `earlier`'s minor the lesser.
pub fn check_inclusion(earlier: &Theory, later: &Theory) -> Result<Inclusion, TheoryError>;
```

The check is exactly the invariant's (`inv:interchange:minor-inclusion`): every content key of the earlier theory appears in the later one with its type and its requiredness verbatim, and every key new at the later minor is optional. `Inclusion::Violated` is a verdict, not an error; the `Result` wrapper carries only the mismatched-coordinate case, where the two theories are not comparable at all.

Two design facts, one of them a flag. The first: the registry checks only against the greatest held theory below the acquired minor, not against every lower one, and this is sound because "verbatim" composes — a key carried verbatim from *m* to *m′* and verbatim from *m′* to *m″* is carried verbatim from *m* to *m″*, and a key optional when new stays optional wherever it later appears, which is what (`metathm:interchange:conservativity`) records. The transitivity is a property obligation, not an assertion (`tab:xchg:metatheorem-tests`).

The second is an ambiguity in the conventions, ruled rather than papered over: "identity of type — the expression together with every rule it references" admits a literal reading and a reading about the type rather than its spelling. The reading is fixed by (`dec:xchg:type-identity`), and the checker cannot be written without it.

**Decision (Identity of type is literal)** · `dec:xchg:type-identity` The comparison is over expression trees, with rule references matched by name and same-named rules required to be identical. A theory writing `2 => colour` where its predecessor wrote `2 => color`, with identical definitions standing behind both names, is therefore no additive minor: a pure rule rename between minors is a major boundary (`law:interchange:major-boundary`).

It is what the sentence says; it is cheap and obviously decidable, where comparison up to renaming is a bisimulation over two rule graphs; and its failure mode is the conservative one — it calls a rename major, and major "permits breakage; it does not invite it" (`warn:interchange:lower-bound`), where the looser reading risks admitting as a minor something the invariant meant to exclude. The cost is real and belongs in the rustdoc of `check_inclusion` rather than only here: an owner who renames a rule between minors is told to bump major, which is stricter than the invariant's intent, and the rustdoc says so in those words rather than leaving the owner to infer it from a failure.

**Algorithm (Open-companion derivation)** · `alg:xchg:companion`

`Theory::open_companion` is a pure, total rewrite of the parsed theory with two relaxations and a cut: the second element of the array pinned at key 1 becomes `uint`, the base theory's wildcard `* (uint .gt 1) => any` is added to the map, and each enumerated content key gains a cut `^`, so a present-but-mistyped known key fails rather than falling through to the wildcard — the content keys otherwise staying exactly as they stand, with their types and their requiredness (`def:interchange:open-companion`). Because the derivation is a rewrite of an already-parsed tree, "nothing else moves" is checkable by comparison rather than by inspection: the obligation in (`tab:xchg:test-sizing`) re-prints both theories and asserts that the companion's printed form differs from the assigned theory's in exactly those places — the freed minor, the added wildcard, and one cut marker on each enumerated key, and nothing else. The companion is derived once per acquisition and memoized on the major line for the current ceiling, which keeps `dispatch` allocation-free; the memo is not the registry R, which is a map from coordinates to assigned theories and into which no companion is ever placed.

Each enumerated key gains a cut for a reason the evaluator's tests surfaced: without one, S's non-cut `=>` lets an *optional* key whose value fails the enumerated type fall through to the companion's wildcard under RFC 8610 §3.5.4 — `? 2 => tstr` under Open(S) would admit an integer at key 2 — where a required key already binds, a required entry that finds no member failing its group outright. The definition (`def:interchange:open-companion`) binds optional keys' types too, so the cut is part of the derivation and tolerant validation holds a present known key to its type at every tolerance. Forward compatibility is untouched: a cut on a key a conforming document has and conforms to changes nothing for that document, and rejects only the mistyped key that forward compatibility never promised to accept.

**Signature (Restraint report)** · `sig:xchg:restraint-api`

```rust
/// A kind of value the restraint invariant governs: the three the
/// conventions name, and no fourth.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Restrained { Float, Tag, Simple }

/// Where an assigned theory reaches a floating-point value, a tag, or a
/// simple value other than `false`, `true`, and `null`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RestraintReport { /* private */ }

impl RestraintReport {
    pub fn is_restrained(&self) -> bool;
    pub fn provisions(&self) -> impl Iterator<Item = &Provision> + '_;
    pub fn implicit_reaches(&self) -> impl Iterator<Item = &ImplicitReach> + '_;
}

/// An explicit provision: a position naming a restrained kind, and whether
/// it fixes the canonical form of what it admits.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Provision { /* private */ }
impl Provision {
    pub fn key(&self) -> ContentKey;
    pub fn kind(&self) -> Restrained;
    pub fn named(&self) -> &str;
    pub fn fixes_canonical_form(&self) -> bool;
}

/// A position admitting a restrained value without naming it — through
/// `any`, through an unrestricted major-type reference, or through a
/// prelude type that reaches one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImplicitReach { /* private */ }
impl ImplicitReach {
    pub fn key(&self) -> ContentKey;
    pub fn kind(&self) -> Restrained;
    pub fn path(&self) -> impl Iterator<Item = &str> + '_;
}
```

The report is where (`inv:interchange:restraint`) becomes machine-visible: the invariant governs what an *assigned theory* admits, not what the data language contains, so the enforcement point is a theory and not a `Value`. The type system carries the invariant's other half — every restrained kind is reachable in `Value` only through a variant that names it, `Float`, `Tag`, or `Simple`, with `Simple::new` refusing the three trivially admitted values so that they cannot arrive by that door — which makes "restrained" a visible property of a match arm rather than a fact to remember. A theory with a non-empty `implicit_reaches` is refused at acquisition (`dec:xchg:restraint-enforcement`); the report is computed either way.

**Decision (Restraint is enforced at acquisition)** · `dec:xchg:restraint-enforcement`

`Registry::acquire` refuses a theory whose `RestraintReport` carries any implicit reach, with `AcquireError::ImplicitReach` carrying the findings. Acquisition is the one place the invariant (`inv:interchange:restraint`) has a checkable subject — an assigned theory, whole and resolved — and refusing there keeps a position that admits a float through `any` out of the held state entirely, rather than discovering it document by document.

A reader consuming a registry it does not own builds it through `Registry::lenient` (`sig:xchg:registry-api`), which computes the same report and admits: such a reader did not write the theories and cannot fix them, and refusing there would leave it unable to route documents it is obliged to route. For it the invariant sits where allocation and meaning preservation already sit, with the owner (`cav:interchange:governance-obligations`).

Enforcement at satisfaction time — failing a float that arrives at a key typed `any` — is refused outright, and this is the load-bearing half of the decision: it would change L(S) relative to plain CDDL and so contradict the conventions' own "CDDL entire" (`lang:interchange:description-language`), making the crate's satisfaction judgment a different relation from the one the conventions define.

One question rides along unruled, and the implementer raises it rather than answering it in passing: what "fixes the canonical form of what it admits" requires of an explicit provision. §4.2.2 makes the choices concrete — whether tags are required or forbidden, how negative zero and subnormals are handled, whether integral-valued floats may be written as integers — and `Provision` carries the flag whichever way it is settled.

## The `.regexp` seam · `sec:xchg:regexp`

**Decision (One module names the engine)** · `dec:xchg:regexp-seam`

`src/regexp.rs` is the only module in the crate that names the regular-expression library. Confining the dependency to this module makes an engine replacement a one-file change; the engine choice discharges R11 (`tab:xchg:functional`) through (`dec:xchg:regexp-engine`). Its whole surface is crate-internal:

```rust
/// A compiled XSD regular expression, as `.regexp` means it.
pub(crate) struct XsdPattern { /* private */ }

impl XsdPattern {
    /// Compile a pattern under XML Schema rules. The pattern is compiled
    /// here and executed nowhere, so a pattern this crate cannot use is
    /// refused at `Theory::parse` rather than at match time.
    pub(crate) fn compile(pattern: &str) -> Result<XsdPattern, RegexpError>;

    /// Whether the pattern matches the whole of `text`, within the seam's
    /// deterministic operation budget. XSD regular expressions are
    /// implicitly anchored at head and tail, so there is no partial-match
    /// method here and never will be; exhaustion of the budget is
    /// `RegexpError::BudgetExhausted`, a refusal and never an answer.
    pub(crate) fn is_match(&self, text: &str) -> Result<bool, RegexpError>;

    /// The pattern as given, for diagnostics.
    pub(crate) fn source(&self) -> &str;
}
```

Three methods and nothing wider is what confines the exception. Two properties are required of whatever stands behind them, and they are requirements on the seam rather than descriptions of one crate: the engine compiles a pattern without executing it, and it implements the XSD flavor itself, so that this crate holds a wrapper and never a translator. What follows from the second is that `is_match` has no partial-match sibling and no anchoring parameter — whole-string matching is not something the seam does to the engine's answer (`conv:xchg:regexp-anchoring`).

**Decision (The engine is regexml)** · `dec:xchg:regexp-engine` The engine is `regexml` 0.2.2 (verified on crates.io 2026-08-20), a pure-Rust port of the regular-expression engine of Saxon, entered through its `Regex::xsd(pattern)` constructor — and never through `Regex::xpath`, whose XPath `fn:matches` semantics are a substring search and would accept subjects `.regexp` rejects, silently and by construction. The seam's `compile` is that constructor and nothing else.

`.regexp` is defined against the XSD flavor, and this engine implements that flavor natively, under the XML Schema 1.1 Appendix G rules, tested against W3C's own `qt3tests`. Whole-string matching, `^` and `$` as ordinary characters, character-class subtraction, and the multi-character escapes `\i`, `\I`, `\c`, and `\C` are the engine's own semantics rather than this crate's rewrites. So the crate carries no translation layer and carves out no XSD subset: a pattern arriving inside a published theory is compiled as the standard defines it, or refused, with nothing between the two. Conformance is standard-conformance from the first commit rather than a subset that grows when a published theory demands it.

The alternative shape — a linear-time mainstream engine with a translator in front of it — is refused because the translator would be first-party code standing between two standards, and every divergence of (`rep:xchg:xsd-divergences`) is a place where it could quietly match a different language than either. What the choice costs is the engine's runtime guarantee, and that cost is carried explicitly by (`req:xchg:regexp-guard`) rather than absorbed.

Measured against the shipped engine (0.2.2, verified in code 2026-08-21), two of this decision's premises needed repair, and both are repaired by the fork the crate depends on — the upstream exposure filed as Paligo/regexml#15 and the exact fork revision selected under (`rule:decomposition:fork-revisions`). First, anchoring: the engine's published matcher is a substring search even in XSD mode, the anchored whole-string matcher existing inside it unexported; no in-dialect rewrite can supply anchoring (XSD has no anchor characters to write) and the span check stays refused (`ansatz:xchg:span-checked-regex`), so the fork exposes the internal anchored matcher as `is_full_match`. Second, the runtime: under correct anchored matching the exponential shapes are real — `(a+)+b` against thirty characters measured 761 seconds, where the unanchored search's early exits had masked it at microseconds — so the guard's pre-authorized remedy stands as the fork's second patch: a deterministic operation-count budget threaded through the one choke point every backtracking step crosses (empirically ×16 operations per four subject characters on the exponential shape — the counter sees the blowup where it happens). The budget counts operations and never time, so a verdict is machine-independent; the seam calls `is_full_match_bounded` with a calibrated constant (measured: the conventions' own pattern costs 253 operations to accept a 56-character label, 1017 to reject one; the constant leaves two orders of magnitude of headroom and refuses the exponential shapes in milliseconds), and exhaustion surfaces as its own refusal — `RegexpError::BudgetExhausted`, which the evaluator renders as a located mismatch, never as a silent answer. Two lesser qualifications, recorded: compilation runs one probe match against the empty string, so "compiles without executing" holds only up to that probe; and the engine's conformance suite is the XPath superset's, its own source noting the XSD mode is less tested — one more reason the guard requirement and the crosscheck property exist.

**Amendment (Counted repetition in the fork)** · `amend:xchg:nullable-counted-repetition` This amends the fork disposition of (`dec:xchg:regexp-engine`): the selected fork retains the count-preserving endpoint search in addition to the anchored matcher and operation budget already filed as Paligo/regexml#15. Discarding nullable counts admitted words above the upper bound, and truncating duplicate endpoints lost valid suffixes; retaining every consuming derivation repaired membership but made duplicate alternatives exponential. Every XSD repetition now searches states consisting of a subject position and iteration count, including repetitions previously dispatched to fixed-length or unambiguous walkers. A state is expanded once, no transition exceeds the maximum, and the unbounded count limit is the subject length plus one. For a nullable operand, empty iterations pad the minimum and only consuming transitions are explored; otherwise the declared minimum is retained. The state space per invocation is bounded by (remaining subject length plus one) times (count bound plus one); operand evaluations and pulls still pass through the operation counter. This removes exponential duplicate derivations without asserting a linear bound for arbitrary operand evaluation or replacing an exhausted budget with a negative answer. The engine pins `(a|a|a|a|a|aa)+c` on several unary lengths through unbudgeted APIs and a 10000-operation ceiling, as well as exact, ranged, unbounded and empty-padded counts. It retains the nullable-prefix and duplicate-suffix membership witnesses, the constructor's empty-string probe and replacement refusal. The endpoint iterator yields distinct endpoints in descending position order. XSD specifies no preference among valid matches at one position, so upstream's greedy-first preference is not promised: `(a|ab|){1,2}.` replaces `abc` with `X` rather than the public fork's `XX`, and tokenize and analyze report the corresponding single match. Captured spans inside repetitions may come from an explored path rather than the reported derivation. Repository consumers use bounded membership and do not read captures. XPath retains its public fork traversal and known incorrect answers for nullable counts and repeated non-empty endpoints. The correction keeps MPL-2.0 notices and adds no translator or unsupported-pattern refusal at the interchange seam; it was offered upstream as helping-kaiser/regexml#1. A test-only Thompson automaton independently checks hand-derived language facts and bounded exhaustive subjects; that evidence covers its checked subset, not all XSD syntax. Budget tests distinguish semantic membership from whether a particular operation allowance completes the search, since the endpoint search can complete cases that formerly exhausted it. Routing every XSD repetition through the counted search also has a measured cost trade: `(a*)*b` on thirty `a` characters rises from 225 to 26450 operand operations, moving from completion within 1000 to refusal there and completion as false within 100000. The guard claim records this split (`DOCMODEL::claim:regexp:the-budget-bounds-every-walk`). The declared theory and corpus predicates remain unchanged.

**Requirement (Characterize the engine's runtime)** · `req:xchg:regexp-guard` A Saxon-derived engine backtracks, so no linear-time bound in the length of the subject is available by construction, and the implementation phase owes a characterization rather than an assumption: measure `regexml`'s behavior on the pathological shapes — nested quantifiers over an alternation, `(a+)+b` and its relatives — against subjects sized to expose blowup, and record the finding in the crate's own documentation beside (`rep:xchg:xsd-divergences`). Should the measurements show unbounded behavior, a match budget stands at the seam (`dec:xchg:regexp-seam`) before the crate ships; how exhaustion of that budget surfaces — which `RegexpError` variant, and what becomes of `is_match`'s signature — is settled together with the budget and is not guessed at here.

The exposure this bounds is narrow, and stating it exactly is what keeps the duty proportionate: patterns execute only out of theories a reader deliberately acquired, so acquisition is the trust boundary (`sig:xchg:registry-api`), and every pattern reaching the engine was taken into the held state by the reader's own act. This is not an unauthenticated-input surface, which is why a budget is contingent on the measurement rather than mandatory ahead of it.

**Report (XSD divergences)** · `rep:xchg:xsd-divergences` RFC 8610 §3.8.3 defines `.regexp` against the XSD flavor — verified against the RFC on 2026-08-20: "a text string given as a target needs to match the XML Schema Definition (XSD) regular expression given as a value in the control type", chosen over PCRE because "there is no normative reference for PCREs that could be used in the present document". XSD regular expressions differ from the Perl-descended dialect every mainstream engine implements, in ways that are not stylistic. The verification duty is to record dialect differences explicitly so that a consumer can assess conformance.

*Anchoring.* XSD implicitly anchors at head and tail — the W3C text states that unlike Perl and the standard Unix utilities, "the regular expression language defined here implicitly anchors all regular expressions at the head and tail, as the most common use of regular expressions in pattern is to match entire literals." Mainstream engines search unanchored by default.

*`^` and `$`.* Because anchoring is implicit, XSD does not make `^` and `$` metacharacters at all: outside a character class they are ordinary characters matching themselves. In the Perl-descended dialect they are anchors. A pattern containing a literal dollar sign therefore means two different things in the two dialects.

*Character-class subtraction.* XSD has `[a-z-[aeiou]]`; the Perl-descended dialect has no such construct and would read it as a class containing a `[`.

*Multi-character escapes.* XSD defines `\i`, `\I`, `\c`, and `\C` for the XML name-start and name characters. No mainstream engine has them, and one meeting them reads four ordinary escapes or refuses.

*Absent constructs.* XSD has no backreferences, no lookaround, and no lazy quantifiers. The first two are alignments rather than gaps against an engine that also lacks them. The third is a divergence in the dangerous direction: `a*?` is not a lazy quantifier in XSD, so an engine that reads it as one accepts a pattern XSD would reject and matches a different language.

These divergences are the argument for an XSD-native engine (`dec:xchg:regexp-engine`): each is a place where a Perl-descended engine reads a valid XSD pattern as a different language, and the last runs in the dangerous direction, accepting what XSD rejects. The four claims are verified verbatim against the W3C primary text — XSD 1.0 Appendix F and XSD 1.1 Appendix G both — on 2026-08-20, the absence of lazy quantifiers resting on the closed grammar productions rather than on a prohibition sentence, which is the evidence the specification offers. This report keeps the conformance evidence beside the code it constrains, so a change to the engine or its adapter can be checked against the same documented semantic divergences; R11 (`tab:xchg:functional`) supplies the matching requirement.

**Convention (Whole-string matching is the engine's, never a span check)** · `conv:xchg:regexp-anchoring` XSD anchors implicitly at head and tail, and that is the engine's own semantics under `Regex::xsd`: no pattern is rewritten on the way in, and the seam has no anchoring code to get wrong. What must never be introduced is the alternative — running an engine unanchored, finding a match, and comparing its span against the subject's length. The span check is wrong, and the reason is recorded here so that no later reader reaches for it: leftmost-first engines return the first alternative that matches at the leftmost position, so the pattern `a|ab` against the subject `ab` yields a match of span 0 to 1, and a span check rejects a subject that XSD accepts through the second alternative.

**Verification (The conventions' own pattern)** · `verif:xchg:label-pattern-crosscheck` The conventions ship exactly one `.regexp` pattern, `namespace-form` in the base theory (`schema:interchange:global`), and it is the crate's standing cross-check. It uses only character classes, `?`, `*`, `+`, an escaped dot, and grouping — every one of which means the same thing in both dialects, so the crate's own base theory reads identically whatever engine stands behind the seam. The obligation: for generated strings over the label alphabet together with the dot and a selection of near-miss characters, `NamespaceLabel::parse` succeeds exactly when the base theory's `namespace-form` matches. This verifies agreement between the two recognizers concretely, "for the patterns the corpus's schemas actually use", on the only pattern the corpus's schemas currently contain — and it will discharge it for the next pattern too, because the check is written over the theory rather than over a hard-coded string.

## Registry and acceptance · `sec:xchg:acceptance`

**Signature (Registry)** · `sig:xchg:registry-api`

```rust
/// A reader's registry state: assigned coordinates with their immutable
/// theory objects, holding downward-closed within each major.
#[derive(Clone, Debug, Default)]
pub struct Registry { /* private */ }

impl Registry {
    pub fn new() -> Registry;

    /// A registry that admits a theory reaching a restrained value
    /// implicitly, rather than refusing it, for a reader consuming a
    /// registry it does not own. Every other refusal stands.
    pub fn lenient() -> Registry;

    /// Take a published theory into the held state. Refuses out-of-order
    /// acquisition, a theory whose pins disagree with the coordinate, a
    /// theory not extending the base theory, a re-acquisition that would
    /// change an already-held theory object, a minor-inclusion breach
    /// against the greatest held theory below, and — outside a lenient
    /// registry — an implicit reach to a restrained value.
    pub fn acquire(&mut self, coord: Coordinate, theory: Theory) -> Result<(), AcquireError>;

    /// Acquire an ordered sequence, one coordinate at a time, stopping at
    /// the first refusal and reporting it. Coordinates taken before the
    /// refusal stay held. A convenience over `acquire` with no semantics of
    /// its own.
    pub fn acquire_all(
        &mut self,
        theories: impl IntoIterator<Item = (Coordinate, Theory)>,
    ) -> Result<(), AcquireError>;

    /// Decline a major from a minor upward. Refusal truncates: nothing at or
    /// above `from_minor` is held thereafter, and the ceiling falls.
    pub fn refuse(&mut self, label: &NamespaceLabel, major: u64, from_minor: u64);

    /// The greatest minor held of this major, if any is held.
    pub fn ceiling(&self, label: &NamespaceLabel, major: u64) -> Option<u64>;
    pub fn holds(&self, coord: &Coordinate) -> bool;
    pub fn holds_major(&self, label: &NamespaceLabel, major: u64) -> bool;
    pub fn theory(&self, coord: &Coordinate) -> Option<&Theory>;
    pub fn minors(&self, label: &NamespaceLabel, major: u64) -> impl Iterator<Item = u64> + '_;

    /// The greatest held coordinate of this label: what an emitter targets.
    pub fn target(&self, label: &NamespaceLabel) -> Option<Coordinate>;

    /// The least held minor of this major whose theory this content
    /// satisfies: what an emitter stamps.
    pub fn stamp(&self, label: &NamespaceLabel, major: u64, content: &Content) -> Option<u64>;
}
```

`refuse` is the API form of the host-policy clause (`gram:interchange:assignable-fragment`): a reader that will not process an assigned theory holds neither it nor anything above it, and truncation is what preserves downward-closed holding. The natural caller is a consumer whose `Theory::parse` returned `TheoryError::Unevaluable`, and the rustdoc says so.

Absence below the ceiling is knowledge and not ignorance (`def:interchange:acceptance`), so the representation must not conflate the two: a major line is a strictly increasing vector of held minors, complete for that major below its ceiling, and `holds` is a binary search over it. A minor missing below the ceiling was never assigned. Gaps are possible and permanent, because assignment proceeds in increasing minor order and "a gap below an assigned minor is never filled" (`sig:interchange:theory-assignment`).

**Decision (Acquisition takes a sequence)** · `dec:xchg:registry-loading`

`Registry::acquire_all` takes an ordered sequence of coordinate-and-theory pairs and acquires them one at a time, stopping at the first refusal and reporting it — the loop every real consumer would otherwise write, carrying no semantics `acquire` does not already have. It is expressly not a file format, a manifest, or a fetch: how a consumer comes by published theory material is governance, and governance is outside this crate (`conv:xchg:out-of-scope`).

**Decision (The registry owns its theories)** · `dec:xchg:theory-sharing`

`Registry` owns its `Theory` objects and hands out `&Theory`; a consumer wanting a registry on another thread clones the registry. No known consumer (`sig:xchg:consumers`) shares one across threads, and the move to `Arc<Theory>` — which permanence makes the natural shape whenever one does (`inv:interchange:permanence`) — preserves the source interface of every accessor that returns `&Theory`, so it is recorded future work rather than a version-1 cost. This observation creates no promise to retain that API across pre-1.0 releases (`rule:compatibility:pre-one`).

In the designed document route of (`rule:xchg:document-schema`), each repository schema value is constructed once by its one named provider through the checked builder for debug evidence or generated publication and is held for that process; release declared reads use the generated contract without constructing the schema value, and provider failure is answered by the debug assertion or generating tool under (`rule:foundation:compiled-definitions`); the patches of one minor build on one shared comment-free shape, documents and schema sets borrow the provider's value, not copies, and pn-cddl-serde holds no process-wide state. The assignment registry remains pn-envelope's: sharing syntax neither admits an assignment nor changes the built registry behavior described above. Runtime acquisition of external CDDL retains its bounded text reader; repository schema definitions are Rust values and their published CDDL is generated output. This sharing route is designed and unbuilt.

**Algorithm (Stamping)** · `alg:xchg:stamping`

`Registry::stamp` returns the least held minor of the major whose theory the content satisfies, where satisfaction is tested against the content class **L₂** rather than the whole document — the notion (`ntn:interchange:ground-terms`) exists for exactly this, since the whole document's key 1 pins the very minor being sought. The set of satisfying minors is upward closed, because L₂(R(ℓ, M, m)) ⊆ L₂(R(ℓ, M, m′)) for m < m′ (`inv:interchange:minor-inclusion`), so the least element is found by binary search over the held minors rather than by a linear scan. The optimization rests on an invariant rather than on an assumption, and the obligation in (`tab:xchg:metatheorem-tests`) checks the binary search against a linear scan over generated registry states, which is the cheap way to notice if it ever stops resting on it.

**Signature (Dispatch and verdict)** · `sig:xchg:verdict-api` Acceptance is two acts, because the conventions make it two: choosing the governing instrument from the envelope and the held state, and applying it.

```rust
/// The instrument governing a document, chosen from its envelope and the
/// held state alone.
#[derive(Debug)]
pub enum Instrument<'r> {
    /// The stamp is held: the strict verdict is `d ⊨ R(ℓ, M, m)`.
    Strict { minor: u64, theory: &'r Theory },
    /// The stamp outruns the ceiling: the tolerant verdict is
    /// `d ⊨ Open(R(ℓ, M, m₁))`.
    Tolerant { floor: u64, companion: &'r OpenTheory },
    /// No instrument: the document is rejected whole.
    Refused(RejectionCause),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RejectionCause {
    /// No minor of this major is held.
    UnheldMajor,
    /// The stamp lies at or below the ceiling and was never assigned:
    /// a checkably false claim.
    UnassignedStamp { ceiling: u64 },
}

/// Choose the governing instrument.
pub fn dispatch<'r>(reg: &'r Registry, env: &Envelope) -> Instrument<'r>;

/// Choose the governing instrument from at most `MAX_ENVELOPE_PREFIX` bytes.
/// Certifies nothing about data-language membership.
pub fn dispatch_prefix<'r>(reg: &'r Registry, prefix: &[u8])
    -> Result<Instrument<'r>, EnvelopeError>;

/// The disposition of a document at a reader.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Verdict {
    AcceptedStrictly { minor: u64 },
    AcceptedTolerantly { floor: u64 },
    Rejected(Rejection),
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Rejection {
    UnheldMajor { major: u64 },
    UnassignedStamp { minor: u64, ceiling: u64 },
    Unsatisfied { under: Under, mismatches: Vec<Mismatch> },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Under { Strict { minor: u64 }, Tolerant { floor: u64 } }

impl Verdict { pub fn is_accepted(&self) -> bool; }

/// The verdict on a document at a reader's state.
pub fn accept(reg: &Registry, d: &Document) -> Verdict;
```

`accept` takes a `&Document` and not bytes, which is the type system carrying (`conv:xchg:refuse-never-repair`): a `Document` exists only downstream of a successful decode, so there is no signature through which non-canonical bytes reach a verdict at all. The two-act split gives the bounded-prefix property a home of its own: `dispatch_prefix` is R10's "decidable from the bounded envelope prefix" made into a callable thing rather than a fact about the implementation, and the obligation in (`tab:xchg:metatheorem-tests`) asserts that it agrees with `dispatch` on the full envelope.

**Decision (`dispatch_prefix` is public)** · `dec:xchg:prefix-public`

`dispatch_prefix` is part of the public surface. It is R10's bounded-envelope clause made callable, and the metatheorem behind it exists to be relied on in transit: a property whose subject is crate-private is testable but not usable, and a consumer routing a document before reading its tail is exactly the consumer the clause was written for. It is also the one API through which a routing answer can be mistaken for an acceptance, so its rustdoc carries the caveat (`cav:xchg:prefix-caveat`) in full rather than pointing at it.

**Convention (Rejection is a verdict)** · `conv:xchg:rejection-is-a-verdict`

`accept` returns a `Verdict` and never an `Err`. A rejected document is not an error condition: it is an answer, and the conventions treat it as one — "rejection for an unheld major is a fact about the state, not about the document" (`def:interchange:acceptance`), and a state that grows turns rejections into acceptances (`metathm:interchange:acceptance-monotonicity`). An API that returned `Err` for a rejection would invite the `?` operator to discard the distinction between "this reader does not hold that major yet" and "these bytes are not a document", which are the two most different answers the crate gives. The same convention governs `Satisfaction` and `Inclusion`: each is an enum with a negative arm carrying located detail, never a `Result` (`crit:xchg:error-or-verdict`).

## Errors · `sec:xchg:errors`

**Criterion (Error against verdict)** · `crit:xchg:error-or-verdict` One test decides which surface a failure belongs to. If the input is not the kind of thing the operation takes, it is an **error** and travels in `Err`. If the input is exactly the kind of thing the operation takes and the answer is negative, it is a **verdict** and travels as a value.

Errors, therefore: bytes that are not a name of the data language; a string that is not a namespace label; a value that is not a document; CDDL that does not parse, does not lie in the assignable fragment, or the crate cannot evaluate; a registry mutation that would break downward-closed holding or permanence; a prefix too short to carry an envelope; a construction violating a `Value` invariant. Verdicts, therefore: `Verdict::Rejected`, `Satisfaction::Fails`, `Inclusion::Violated`, and the findings of a `RestraintReport`.

**Signature (Error taxonomy)** · `sig:xchg:error-taxonomy` The original error surface was seven leaf enums and one aggregate over the six a consumer meets directly — `RegexpError` arrives inside `TheoryError` — in `error.rs`, derived with `thiserror`. Under (`dec:decomposition:document-crates`) DecodeError belongs to the slice core, ValueError to the explicit CBOR value surface, CDDL syntax causes to pn-cddl-serde, evaluation and pattern causes to pn-document, and assignment/acceptance mapping to pn-envelope. The facade preserves the current public vocabulary and precedence, including structured nested causes; it does not discard a lower cause to keep a signature. Pure slice errors use nonallocating handwritten implementations. The relocation status is stated below. Each is `#[non_exhaustive]`, so a later variant is not a breaking change; each implements `std::error::Error` and is `Send + Sync + 'static`, which is what makes them usable as trait objects and what the API guidelines call the most useful signature (verified against the Rust API Guidelines, C-GOOD-ERR, 2026-08-20); each `Display` message is lowercase and unpunctuated, per the same guideline. CBOR and syntax errors are relocated; ResolutionError maps field-for-field to the envelope's TheoryError, which interchange re-exports. Evaluation and pattern errors live in pn-document; assignment and acceptance errors live in pn-envelope. The facade retains their variants, nested causes and payloads.

```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ValueError {
    #[error("duplicate map key at entry {index}")]
    DuplicateMapKey { index: usize },
    #[error("byte string is not valid UTF-8 at byte {offset}")]
    InvalidUtf8 { offset: usize },
    #[error("integer {value} lies outside the CBOR integer range")]
    IntegerOutOfRange { value: i128 },
    #[error("simple value {value} is not constructible here")]
    ReservedSimpleValue { value: u8 },
    #[error("floating-point value is not in the admitted canonical form")]
    NonCanonicalFloat,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DecodeError {
    #[error("input ends inside an item at byte {offset}")]
    Truncated { offset: usize },
    #[error("{count} bytes remain after the item at byte {offset}")]
    TrailingBytes { offset: usize, count: usize },
    #[error("head at byte {offset} is not the shortest form for its argument")]
    NonPreferredHead { offset: usize },
    #[error("indefinite-length item at byte {offset}")]
    IndefiniteLength { offset: usize },
    #[error("map keys out of canonical order at byte {offset}")]
    UnsortedMapKeys { offset: usize },
    #[error("duplicate map key at byte {offset}")]
    DuplicateMapKey { offset: usize },
    #[error("floating-point value at byte {offset} is not in shortest form")]
    NonShortestFloat { offset: usize },
    #[error("ill-formed head at byte {offset}")]
    IllFormed { offset: usize },
    #[error("text string at byte {offset} is not valid UTF-8")]
    InvalidUtf8 { offset: usize },
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LabelError {
    #[error("namespace label needs at least two atoms")]
    TooFewAtoms,
    #[error("empty atom at character {position}")]
    EmptyAtom { position: usize },
    #[error("character {found:?} at position {position} is outside the label alphabet")]
    BadCharacter { position: usize, found: char },
    #[error("atom at position {position} begins or ends with a hyphen")]
    HyphenAtEdge { position: usize },
    #[error("namespace label is {length} bytes, over the limit of 255")]
    TooLong { length: usize },
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EnvelopeError {
    #[error("prefix of {given} bytes is too short to carry an envelope")]
    Truncated { given: usize, needed_at_least: usize },
    #[error("document is not a map")]
    NotAMap,
    #[error("key {key} is not an unsigned integer")]
    NonIntegerKey { key: String },
    #[error("key {key} is missing")]
    MissingKey { key: u64 },
    #[error("key 0 does not hold a namespace label")]
    BadLabel(#[source] LabelError),
    #[error("key 0 does not hold a text string")]
    BadLabelType,
    #[error("key 1 does not hold a version triple")]
    BadVersion,
    #[error("content key {key} is not greater than 1")]
    ReservedContentKey { key: u64 },
    #[error("envelope prefix is not canonically encoded at byte {offset}")]
    NonCanonicalPrefix { offset: usize },
    #[error("bytes are not a name of the data language")]
    NotCanonical(#[source] DecodeError),
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TheoryError {
    #[error("CDDL syntax error at line {line}, column {column}: {detail}")]
    Syntax { line: u32, column: u32, detail: String },
    #[error("unresolved rule reference {name:?} at line {line}")]
    UnresolvedRule { name: String, line: u32 },
    #[error("theory is not in the assignable fragment: {detail}")]
    NotInFragment { detail: String },
    #[error("theory uses {operator}, which this implementation does not evaluate")]
    Unevaluable { operator: String },
    #[error("`.regexp` pattern is not usable")]
    Regexp(#[from] RegexpError),
    #[error("theories differ in label or major and are not comparable")]
    Incomparable,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RegexpError {
    #[error("pattern is not a well-formed XSD regular expression: {detail}")]
    Malformed { detail: String },
    #[error("engine refused the pattern: {detail}")]
    EngineRefused { detail: String },
    #[error("pattern match exhausted the {budget}-operation budget")]
    BudgetExhausted { budget: usize },
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AcquireError {
    #[error("minor {minor} is not above the ceiling {ceiling}")]
    OutOfOrder { minor: u64, ceiling: u64 },
    #[error("theory pins {found}, not the acquired coordinate")]
    PinMismatch { found: String },
    #[error("coordinate is already held under a different theory")]
    Immutable,
    #[error("theory does not extend the base theory: {detail}")]
    NotExtendingBase { detail: String },
    #[error("minor inclusion fails against minor {against}")]
    InclusionViolated { against: u64, breaches: Vec<InclusionBreach> },
    #[error("theory reaches a restrained value without naming it")]
    ImplicitReach { reaches: Vec<ImplicitReach> },
}

/// One error type for consumers that want one.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)] Value(#[from] ValueError),
    #[error(transparent)] Decode(#[from] DecodeError),
    #[error(transparent)] Label(#[from] LabelError),
    #[error(transparent)] Envelope(#[from] EnvelopeError),
    #[error(transparent)] Theory(#[from] TheoryError),
    #[error(transparent)] Acquire(#[from] AcquireError),
}
```

`Registry` derives `Clone`, which is what the sharing model (`dec:xchg:theory-sharing`) asks of it: a consumer wanting a registry on another thread clones it. `Instrument` and `Under` are exhaustive as sketched — they are the dispatch's instruments, not verdicts, and their arms are the acceptance definition's own closed set; `#[non_exhaustive]` stays on the verdict and error enums, where growth is genuinely expected.

The composite operations compose the taxonomy rather than flattening it: `Document::from_canonical_bytes` surfaces `EnvelopeError`, with `NotCanonical` carrying the decoder's located refusal as its source — bytes outside the data language and a canonical value that is not a document are different answers, and the arm keeps them distinguishable. `BadLabel` carries the scanner's refusal of an offered string; `BadLabelType` covers a key-0 value that offers no string at all. `ReservedContentKey` is raised by `ContentKey::new` — inside `try_from_value` keys 0 and 1 are consumed as the envelope before content is read, so no content key at or below 1 can reach it there.

`AcquireError::InclusionViolated` carries a `Vec<InclusionBreach>` — a verdict's payload riding inside an error — and that is not a violation of (`crit:xchg:error-or-verdict`) but its consequence: a theory that breaks the invariant is not the kind of thing `acquire` takes, and the verdict explaining why is the error's detail. `AcquireError::ImplicitReach` carries the restraint report's findings for the same reason (`dec:xchg:restraint-enforcement`). The standalone `check_inclusion` (`alg:xchg:inclusion-check`) returns the verdict as a verdict, for the owner's tooling, which is the surface that wants to look at a breach without failing, and `Theory::restraint` does the same for the report.

`RegexpError` has three arms. `Malformed` is the pattern the engine reports as not well-formed under XML Schema rules, located where the engine locates it; `EngineRefused` is a well-formed pattern the engine declines for a reason of its own; `BudgetExhausted` is a match that ran past the seam's operation budget, the one arm that arises at match time rather than at `Theory::parse` (`dec:xchg:regexp-engine`). There is no translation arm because there is no translator, the budget arm being the remedy the guard requirement pre-authorized (`req:xchg:regexp-guard`).

**Convention (Every error is located)** · `conv:xchg:located-errors` Every `DecodeError` carries a byte offset into the input; every `TheoryError::Syntax` carries a line and column into the CDDL source; every `LabelError` carries a character position; every `Mismatch` and `InclusionBreach` carries the content key it concerns. A parse failure must carry its source location so consumers can report the offending input instead of losing the cause or panicking. `anyhow` appears nowhere: the library exposes typed errors that consumers can inspect.

## Dependencies · `sec:xchg:dependencies`

**Table (Dependencies)** · `tab:xchg:dependencies` The original version figures record the selection reviewed on 2026-08-20; later rows retain their admitting evidence. The designed owners and new build-host edges are (`dec:decomposition:document-crates`), whose consumer selections require dated review under (`rule:decomposition:stable-dependencies`) and fresh entry evidence. No recorded version or workspace presence admits the new derive execution.

| Crate | Version | Kind | Role |
| --- | --- | --- | --- |
| thiserror | 2.0.20 | runtime | the derive behind owned error enums of (`sig:xchg:error-taxonomy`); pure slice errors use handwritten implementations |
| regexml | 0.2.2 | runtime | the XSD-flavor engine of (`dec:xchg:regexp-engine`), behind the seam of (`dec:xchg:regexp-seam`) and nowhere else |
| serde_core | 1.0.229, caret requirement | runtime, built CBOR serde feature | General/canonical event protocol; no defaults or requested features. The derived-shape mapping of (`sig:xchg:cbor-serde-api`) extends the built subset; serde and serde_derive for private wire forms require their separate consumer/build-host admission. |
| blake3 | 1.8.8, caret 1.x requirement | optional runtime, built pn-hash/blake3 | Ordinary default implementation of the independent mirror, selected by each consumer for its own recipe; pn-document/naming selects the protocol only, with no keyed/derive-key use or duplicate backend. Existing reviewed defaults-disabled std request retained. |
| proptest | 1.11.0 | dev | the property obligations of (`tab:xchg:metatheorem-tests`) |
| cargo-fuzz, libfuzzer-sys, arbitrary | audit phase | dev | the fuzz targets of (`preview:xchg:fuzz-plan`), present in the detached nightly fuzz crate |

**Justification (Each dependency)** · `just:xchg:dependency-argument`

*thiserror.* Mandated rather than chosen: the repository's error discipline names it, and (`req:xchg:workspace-discipline`) carries the rule into this crate. The argument for it as a dependency is that it is a derive macro over `std::error::Error` with no runtime component and no presence in the public API — its own documentation states that it is "deliberately absent from public APIs, allowing seamless switching between handwritten and derived implementations without breaking changes" (docs.rs, 2026-08-20), so adopting it costs the crate's consumers nothing and abandoning it later would cost them nothing either.

*regexml.* R11 (`tab:xchg:functional`) establishes the need for an XSD-native engine for theory-supplied patterns. That it is this engine is justified by the standard the operator names — it implements the XSD flavor natively through `Regex::xsd`, which is what removes the translator a mainstream engine would need in front of it (`dec:xchg:regexp-engine`). It is a pure-Rust port of Saxon's engine tested against W3C's own `qt3tests`, its public surface reaching the crate only through the three methods of (`dec:xchg:regexp-seam`), and its price is the runtime characterization of (`req:xchg:regexp-guard`).

*proptest.* The concept makes the metatheorems executable obligations (`conv:xchg:metatheorems-as-tests`), and every one of them is a universally quantified statement over generated structures — which is what a property-testing framework is for, and what a table of hand-written vectors cannot express. proptest over quickcheck for two documented reasons rather than by preference. First, shrinking: proptest describes itself as "Hypothesis-like property-based testing and shrinking" and derives shrinkers from the `Strategy` that generated a value, where quickcheck requires a hand-written `Arbitrary::shrink` per type — and a failing `Value` counterexample is worthless unshrunk, since the interesting ones are deep. Second, recursion: `Value` is a recursive type, and `Strategy::prop_recursive(depth, desired_size, expected_branch_size, recurse)` is the documented tool for "generate a recursive structure with `self` items as leaves" (docs.rs, 2026-08-20), with `proptest::collection` supplying the `vec` and `btree_map` strategies the `Array`, `Map`, and `Content` generators need. Both facts were read off the crate's own documentation rather than recalled.

*The fuzz trio.* Deferred to the audit phase by the concept itself, and named here so the gate can require the CI question to be settled: the former gate and the fuzz lane both used nightly, but cargo-fuzz's sanitizer instrumentation and its open-ended run time kept fuzzing outside `bash ci/gate.sh`. The audit phase sets the fuzz lane's instrumentation and run budget separately from the gate.

**Decision (Refused dependencies)** · `dec:xchg:refused-dependencies` The original selection refused four candidates. The built private bridge admitted serde_core alone. The designed derived profile of (`amend:xchg:document-structs`) additionally requires explicit admission of serde/serde_derive and the shared first-party macro's build-host closure; it does not admit a second CBOR crate or replace the complete Value model. The independent serde value model and the other three candidates remain refused. The private bridge has been retired; the evaluator lives in pn-document over the extracted notation leaves. Repository conventions live in pn-envelope, whose extraction admits neither derive nor profile closures. Public profiles, omission, references, allocation drivers and the codec attribute are built beside that private subset; the one-case structural and envelope procedural private-wire forms are built; broader forms remain designed.

*serde.* An independently selected serde codec remains refused: its data model supplies neither CBOR tags, separate negative-integer arguments nor canonical form. The retired private bridge used serde_core with defaults disabled and no requested features. The built public bridge accepts the symmetric declared shapes of (`sig:xchg:cbor-serde-api`); generated private wire forms use serde's derives, while sealed public types remain outside those traits under (`rule:xchg:public-bridge-boundary`). The codec attribute and its derived-shape test consumer have their own admission; document/envelope private-wire derive execution requires its separate consumer admission. The public profile bridge maps events onto the one scalar and grammar machinery in the selected mode. The unused private reader and reserved writer are retired rather than adapted to another event/profile contract; declared serialization uses the public profile bridge, and declared reading owns its validated-view traversal. Public domain structs expose neither serde trait; only their generated private wire forms derive serde, and no generic allocating deserializer or formatting fallback supplies the public structs' representation. Other consumers may unify serde_core's features; the public bridge therefore enforces these restrictions in its own operations rather than treating disabled features as an isolation boundary.

*A half-precision float crate.* The conversions §4.2 needs are the binary16 narrowing and widening used by `Float::from_f64`, some tens of lines of exact bit manipulation whose correctness is a test obligation either way. Writing them first-party keeps the shortest-form rule visible in the crate that depends on it.

*indexmap or hashbrown.* `BTreeMap<u64, Value>` iterates in an order that already coincides with canonical map order for unsigned-integer keys (`sig:xchg:document-api`), and the general `Map` holds a sorted vector because the invariant it carries is sortedness. Neither crate adds anything the design wants.

*A hex crate for the test vectors.* RFC 8949's examples are written in hex, and decoding them is a dozen lines in the test support module. A development dependency to avoid twelve lines is not worth the supply-chain surface on a crate whose entire point is that byte-exactness has no third party in it. Under the designed amendment, first-party traversal and canonical encoding retain byte decisions; serde supplies their event protocol, not derive-selected field order or another byte implementation.

The original zero-runtime-dependency target described the original selection. The original zero-runtime-dependency target described its original selection. The built pn-cbor-serde slice core has no dependency; serde selects serde_core and the codec attribute uses its separately admitted build-host code, while the explicit value compatibility feature retains its reviewed allocation, observation and error dependencies. pn-cddl-serde has its independent syntax/error closure and no CBOR edge. pn-document owns evaluation and regex execution; pn-envelope now contains the built repository conventions. The one-case document and envelope derive executions are admitted; broader forms and naming admissions remain owed. The hash protocol has no default dependency and its optional backend is selected above it under (`dec:decomposition:document-crates`). Moving source does not admit these new consumer closures.

## Sealed document structs (partly built) · `sec:xchg:document-structs`

**Amendment (Described document structs)** · `amend:xchg:document-structs` This amends (`dec:xchg:refused-dependencies`) and bounds (`ansatz:xchg:serde-model`). Serde still supplies no CBOR tag distinction, negative-integer argument or canonical guarantee. The public bridge supplies explicit general and recursive canonical profiles through the existing byte machinery, with full admitted derived shapes and checked representation wrappers. Public structural documents are sealed and canonical; their private wire forms may derive serde and their typed candidates satisfy the admitted declaration contract and their presence matches the selected case under (`rule:xchg:declared-instance-check`). Struct-to-schema correspondence is checked in testing and debug builds; declared release reads do not evaluate CDDL. Generic acceptance and existing built readers retain their checks until coordinated replacement. The instance-to-CDDL serializer produces only a draft without unobserved alternatives, bounds or gloss; it is not the exact schema authority. Namespace, version and gloss selection belong to pn-envelope above pn-document. The full generic Value model and one encoder remain; neither arbitrary serde output nor a transport value becomes an accepted canonical document. Each changed dependency selection requires its own admission. The public profile bridge, omission, references, allocating drivers and codec attribute remain built; inference and repository schema providers remain designed. The supported sealed declaration subset is stated under (`rule:xchg:document-schema`).

**Law (Single instance reading)** · `law:xchg:single-instance-reading` A domain document instance has one immutable complete projection, including the namespace and full version checked by its borrowed envelope case. Its case borrow is sealed for life and the version accessor delegates to that case, not a second tuple. Sealed here describes checked immutable document construction under (`rule:xchg:document-construction`), distinct from credential and file sealing under (`dec:observe:first-start-route`) and (`rule:observe:credential-store-contract`), and from the act-authentication host seal under (`amend:identity:host-seal`); module-private describes visibility alone. The envelope attribute includes the structural document declaration and places module-private wire fields and checked conversion inside its generated module. No public setter, mutable semantic accessor, unrestricted deserializer or independently supplied header can change the instance. A future-case field supplied at construction is refused, never ignored; no alternate patch or floor projection can be returned. Complete canonical bytes, equality and an admitted name refer to that one stamped projection. The immutable one-case stamped projection is built; multiple-case instances remain designed.

**Rule (Additive domain minors)** · `rule:xchg:domain-minor-additivity` In a domain major, each later minor preserves every earlier field's name, type, meaning, wire location and instance requiredness; it never removes, renames, retypes or makes an earlier addition omittable, and earlier instance rules remain in force. A reversal requires a new major and concrete struct within the permanent assignment regime. Before the first stable release, (`conv:compatibility:experimental-assignment`) permits replacing the current declaration and registry at 0.0.0. The special initial release pair of (`inv:interchange:initial-release-patch`) preserves one body schema and one major-one struct; it is not a reversal or an ordinary major change. Patch changes neither shape nor instance rules. A minor addition takes a new optional envelope content key under (`inv:interchange:minor-inclusion`), never extends an earlier body array. This stricter domain instance rule does not amend the theory's optional-key inclusion law. It is designed and unbuilt.

**Invariant (Minor instance presence)** · `inv:xchg:minor-instance-presence` For each field introduced by minor a of a declared major, an instance whose borrowed envelope case has minor v has that field present if and only if a is at most v. Fields introduced in one named group occur together, and every base field remains required. The envelope declaration maps minors to structural case groups in pn-document; checked construction and exact reading enforce the predicate in release builds before sealing, with a labelled debug assertion as supplementary evidence. Validation of the typed candidate precedes comparison with the selected case's fixed presence mask under (`rule:xchg:declared-instance-check`); theory membership is supplementary debug evidence for the declared route, not a release stage. Optional-key CDDL may admit a missing selected-minor field that this rule refuses; no default, repair or floor projection follows. The invariant and its assertion are designed and unbuilt.

**Rule (Document construction and publication)** · `rule:xchg:document-construction` The following construction and lazy publication contract describes the resident route; the built storage-backed route is (`rule:xchg:streamed-seal`). A structural document holds its selected generated case contract under (`rule:xchg:document-schema`); the corresponding named schema is borrowed only by debug evidence or by a separate schema consumer. pn-document knows no namespace or version; its provided declared selection compares the trustworthy typed candidate with every case contract and requires exactly one match under (`rule:xchg:schema-selection`), with an inability distinguished from nonmatch. pn-envelope supplies the envelope selection and a namespace-and-major-specific public type over the same sealed publication mechanism; the declared namespace and nominal major bound the set, and its complete version comes from the fixed offered stamp contract whose agreement with case comments and compiled held assignment is lazy debug evidence, never a second mutable header. Construction validates fields, labelled instance predicates, operation constraints, typed and literal bounds, immutable reference roles and checked size arithmetic without serializing or hashing, and compares the candidate's presence with its selected case under (`rule:xchg:declared-instance-check`). Only bindings whose typed validation carries every non-presence constraint use this route. Testing and debug checks establish struct-to-schema correspondence under (`inv:xchg:declaration-correspondence`), rather than evaluating a candidate against CDDL in a release build. A domain Doc contains known role-typed reference words at construction. Its public declaration does not hold a resolved child or defer a child’s name until serialization; subject association is the family opener’s operation under (`rule:identity:domain-association`). Construction derives every publication allowance from the immutable fields and descriptor and admits output, codec items, depth, frames and work and shared ownership against the caller's instance allowances before sealing; borrowed validation scratch is admitted for the Arrays subset under (`rule:xchg:document-rows`), while the fixed-width Maps constructor's order check retains only a borrowed previous key and its reader relies on the validated view's order; dynamic collection storage counts actual retained capacity, and all later declared-route reservations share the validation operation's cumulative account after admission against their separate bounds; it reserves no deferred dependency traversal. Publication uses those admitted derived allowances, not a later caller limit. Typed admission counts the generated all-build production accounting layout and dynamic semantic storage; debug-only evidence storage is excluded so a supplied typed allowance has the same boundary in debug and release. A retained read admits the input, canonical validation, field work, typed storage and retained output it uses, without deriving a writer plan. Fixed declaration/schema agreement is lazy debug evidence at first use, with its bounded result retained; no release binding setup or caller-selected evidence allowance is introduced. Lazy first byte demand serializes the complete projection through the canonical profile into storage admitted before seal, with no fallback allocation or partial result; a separate once cell publishes an admitted production name from those same bytes, including under concurrent demand. Completed demands retain the same publication and name; publication consumes its reservation only once, while an unwound hash may be retried. Writer and reservation correctness obey (`inv:xchg:document-budget`), not a public defect outcome. The expansion-support writer returns distinct reservation, writer and extent causes for arbitrary callers; only the generated Doc applies the construction argument and labelled debug assertions before its unreachable defect arms. The family owns the declaring module and preserves its construction discipline: code inside that module can bypass the generated privacy boundary and is outside the arm’s exclusion argument. Generic declared-document Hash remains designed without a current consumer; when admitted, it feeds retained complete bytes to the caller's state and never substitutes the cached name. Infallible publication needs no change to the existing Hash trait; this cut adds only the production-name consumer. Enveloped names include namespace and stamp; a private content form has no competing production name. No naming operation performs lookup, signing, randomness, time or authority assessment. Field and case access demand neither bytes nor names. Any later collector must retain the reservation or an equivalent pre-charged pool claim so that refilling remains infallible. The one-case construction and byte-publication route is built for its finite scalar/known-word profile and the admitted complete-body Arrays and fixed-width Maps subsets and the resident whole-body Sequences subset under (`rule:xchg:document-sequences`); this grants no identity or recipe. Case-presence selection remains designed.

The byte-writing 32-byte pair belongs to pn-hash under (`sig:xchg:hash-pair-api`), with the complete-byte feed law of (`law:identity:document-hash-feed`). Declared CBOR production naming selects the declared role's own compiled recipe over the complete canonical bytes rather than accepting a caller's algorithm. The separate native route binds its recipe through the native role under (`sig:xchg:native-naming`), preserving a function fixed by another standard under (`rule:identity:platform-hash`); neither route permits a per-instance recipe override. The stamped projection, declaration construction, schema correspondence and CBOR publication rules in this section describe the declared route; native retention has the separate byte/name and domain-evidence boundary of (`rule:xchg:native-retention`). pn-document owns byte and admitted-name cells; pn-envelope supplies the complete stamped projection to that one mechanism. Structural equality excludes caches and reservations and includes the complete selected projection with its known reference words; it performs no association or child-name demand, and field access demands no name. A byte accessor returns an immutable lease and a name accessor a shared borrow of the cached role word, which the caller may copy. Neither returns a publication error. The first implementation retains publication for the instance lifetime. Serving an admitted name carries its object and recipe under (`rule:identity:duties`), and publication obeys (`inv:identity:document-name-bytes`). Borrowed subject association separately obeys (`inv:identity:document-reference`). The shared name cell and act/witness name consumers are built. Generic declared-document Hash remains designed without a current consumer.

**Rule (Streaming sealed publication)** · `rule:xchg:streamed-seal` The built storage-backed route validates and emits a generated finite typed projection into private caller-supplied staging, using the existing canonical codec and a fresh state of its declared StoredBinding role's recipe through pn-hash. Each pass charges its checked fixed and per-byte work, and the live state plus peak auxiliary workspace is admitted before emission. A bounded producer supplies each definite container count before its head and yields cells in order. The driver admits source calls, shape and sequence checks, byte copying, encoding, hashing and storage work before performing them. Counts and producer exhaustion are checked; they are not trusted length plans. The same cumulative account bounds the whole operation, including actual retained capacities, live workspace, stored capacity and all read-back work. A private failure latch prevents source, codec, storage, cancellation or resource failure from reaching freeze or returning a partial product. Successful complete emission establishes the candidate length and name, consuming freeze yields the immutable snapshot, and bounded full read-back recomputes its length and name. The returned name equals the declared role's recipe over the complete frozen bytes as read back by a fresh state, and the returned length equals their read-back extent; both must agree with the emission candidates before the pair returns. It accepts no independently supplied name or replacement storage. Cleanup failures preserve the primary failure and can leave only unassociated private storage. Name and lease-handle access after seal need no I/O; later storage delivery remains fallible under (`rule:xchg:stored-reading`). Private staging and its cumulative storage account, the source claim, typed source trait and latched permit, the checked pull boundary, generated flat-sequence producer, its publication driver and emission hashing, freeze, mandatory read-back and declared-name acceptance are built. This is no family, recipe or storage-backend admission.

**Signature (Stored publication seam)** · `sig:xchg:stored-publication` pn-document owns the SealStore, SealTransaction and SealedStorage interfaces, the minimal StoredLease and generated-binding StoredDoc carriers, and the designed recipe-bound StoredNative carrier. SealStore::quote returns its allocation-free bounded resource quote before begin consumes an opaque admission token issued from a checked storage reservation; append_all appends exactly its supplied bytes on success; consuming freeze returns an immutable snapshot; abort and drop retain private cleanup responsibility. SealedStorage snapshots are Send, Sync and static; read_at uses bounded caller scratch and absolute offsets, with checked progress and extent. Quote fields bound retained handle, workspace, retained capacity and fixed, per-call and per-byte I/O work. Construction, stored reading and delivery take an explicit bounded cancellation observer. The application supplies the adapter, its resource quote, immutable snapshot and lease-lifetime guarantees; those obligations require review and controls rather than trust inferred from a trait implementation. A live lease retains that same object independently of its document. Reopening an external key or path grants no seal. The codec's doc-hidden begin_profiled_stream event entry shares its existing grammar, profile and completion logic, retaining bounded encoded keys for canonical comparison in its admitted finite profiles. It distinguishes codec and sink errors and latches failure; producer errors remain at the generated publication driver, which drops the unfinished encoder and poisons staging. It adds no general-mode stream admission, backend dependency or domain grammar. Of this seam the codec event entry, store interfaces, StreamLimits, storage quote and source admission, private staging, source claim and permit types, checked pull boundary, generated flat-sequence producer, publication driver and emission hashing, freeze, mandatory read-back, declared-name acceptance and minimal StoredDoc/StoredLease metadata and ownership are built. Stored reading and delivery, field traversal, equality, feeding and the native carrier remain designed and unbuilt. For its bound recipe, W denotes WORK_PER_BYTE and F denotes FIXED_WORK; the built producer charges checked W per byte and F once before each of emission and read-back, retains one cumulative account, and admits the specialized state layout plus one peak auxiliary allowance before beginning. For the declared BLAKE3 state, that allowance bounds source-explicit storage; compiler spills and enabled-observation formatting and subscriber allocations are outside it. StreamLimits extends the existing instance account with producer work, hash work, storage work, I/O bytes and retained storage capacity; resident and temporary allocations include actual capacity and concurrently live buffers. All schedules and reservations are checked before their operation; no limit reset occurs per container. Source and storage adapter costs, including cleanup and finalization, have explicit bounds. Hidden allocations and external availability are not proved by the transport counter.

**Rule (Declared instance check)** · `rule:xchg:declared-instance-check` The declared route separates checked typed validation from comparison with a selected schema case. In every build, construction and reading enforce the admitted wire profile, complete member shape, field constraints, labelled instance predicates, operation policy and resource bounds before a sealed value escapes. Every non-presence constraint of the case must have a checked type, adapter or declared predicate that enforces it; an unsupported binding is not admitted, and supplied CDDL cannot opt into this route. Case variation within a structural binding is presence variation over one fixed member layout and common non-presence constraints. The declaration generates at compile time a constant instance contract for each offered case, with that layout and an expected presence mask; it does not infer required instance presence from optional-key CDDL. The candidate's mask is computed from actual fields during checked validation. Comparing those masks is the selected-case check, not a substitute for that validation. Enveloped reading selects the declared namespace and offered major/minor first, validates the complete borrowed candidate and presence, and selects the exact patch afterwards under (`rule:identity:document-family-order`); offered patches share the body's contract. A borrowed candidate is not a sealed document and allocates no owned typed collection before the patch stage. Checked row candidates follow (`rule:xchg:document-rows`); reserved validation scratch may hold borrowed keys or positions, but the owned family collection is materialized only after the exact patch succeeds. Struct-to-schema correspondence is established under (`inv:xchg:declaration-correspondence`), in review, testing and debug checks; declared release reads and construction do not run the general CDDL evaluator. Generic acceptance, supplied-schema evaluation and existing built operations keep their checks until coordinated replacement. The required-field one-case structural and envelope routes are built; generated optional-case masks and their comparison remain designed.

**Signature (Independent hash pair)** · `sig:xchg:hash-pair-api` pn-hash supplies Hash::hash into a generic mutable Hasher, byte-writing write and non-resetting 32-byte finish. Writes append and chunk boundaries do not matter. The bare crate has no dependencies; blake3 optionally supplies the admitted ordinary implementation and DefaultHasher alias; std-adapter supplies StdHasher whose finish is u64::from_le_bytes of bytes zero through seven. No builder, default table state, keyed mode or blanket conversion of standard Hash into a name is provided. Fully qualified calls distinguish the same-named standard and mirror methods. Generic document feed uses complete retained naming preimage bytes, canonical for the declared CBOR route and native for (`rule:xchg:native-retention`); the admitted production recipe selects the implementation above the protocol. Equal short results prove no identity, and untrusted collections retain their runtime hasher. The independent protocol, optional ordinary backend and standard adapter are built; admitted act/witness document naming is built in the upper owners, while generic declared-document feed remains designed without a consumer. Native retention and its generic feed are built under (`rule:xchg:native-retention`) and covered by protocol-only byte/name and generic-feed controls.

**Signature (Native naming interface)** · `sig:xchg:native-naming` pn-document's built NameRecipe trait supplies a State implementing pn-hash's Hasher, an ID identifying the complete domain recipe, WORK_PER_BYTE, FIXED_WORK and AUXILIARY_BYTES, and start() returning a newly initialized recipe state. NativeNameRole extends NameRole with one associated Recipe. Rebinding a role's Recipe, or changing its adapter's projection, primitive, separator or output-byte convention, requires coordinated producer and consumer replacement under (`rule:identity:recipe-permanence`) and (`rule:identity:duties`). A role bound under NativeNameRole is never a declared Doc's name role. Review checks that exclusion both when the native trait is bound and when a declared Doc selects its name role, including a later use from another crate. The role's own documentation records its route; no separate register is introduced. Even a BLAKE3 native recipe differs in projection from the declared route's complete canonical document, so sharing the role would assign two recipes to one role under (`def:identity:recipe`) and (`req:identity:admission-record`), weakening (`inv:identity:document-name-bytes`) and (`rule:identity:recipe-permanence`). The chosen exclusion is a standing review duty at both points, not a Rust type-system guarantee; a dual-bound compile-pass specimen shows only that lack of compiler enforcement, not review evidence. A structural form would enforce separation through a route-selecting recipe binding on every existing role, changing the NameRole/NameCell contract. For consumer-owned roles, the exclusion is a condition of this interface rather than a verdict on their admission. These are compiled selections, not per-instance algorithms; existing NameRole and Name retain their behavior, while the declared NameCell selects its role's recipe. The first native adapter subset is infallible, allocation-free and fixed-workspace with the protocol's 32-byte, chunk-independent, stable non-resetting finish behavior. Its cost schedule bounds initialization, input processing and finish; auxiliary workspace includes any finish snapshot beyond the state itself. Adapter conformance requires review and independent controls, not trust inferred from a trait implementation. Recipe identity and output-byte conventions belong to the domain and add no preimage bytes. A protocol-only feature exposes this route without selecting the optional BLAKE3 backend. These interfaces are built in pn-document; protocol-only wrong-role and missing-recipe compile-fail controls pass, while a dual-bound compile-pass specimen exposes the review duty, and concrete domain recipes and identity admission remain designed.

**Signature (Declared naming interface)** · `sig:xchg:declared-naming` pn-document exports DeclaredNameRole under naming as NameRole with one associated Recipe: NameRecipe. A declared role binds its own complete-canonical-byte recipe at compile time, with no transport default or per-instance selector. The existing NameCell constructor and Default stay available under NameRole; demanding a name requires DeclaredNameRole, uses a fresh recipe state and keeps the complete-byte callback inside the once initializer. A recipe identifies its route, complete preimage construction and output convention; its ID adds no bytes. The five built pn-domain-types bindings keep their individual admitted identifiers and ordinary BLAKE3 words. NameCell and stored sealing select the declared role's recipe; the reviewed native/declared exclusion remains a review duty, not a compiler guarantee.

**Rule (Native retention and correspondence)** · `rule:xchg:native-retention` pn-document's built NativeBytes<R> privately retains a ByteLease and a Name<R>, where R implements NativeNameRole under (`sig:xchg:native-naming`). retain(preimage, limits) takes an already selected slice and InstanceLimits, returns ResourceFailure or the complete carrier, and accepts no digest, mutable storage, claimed length or alternate recipe operand. Its bytes(), len(), is_empty() and name() accessors expose the same immutable retained subject and computed word. The constructor checks all arithmetic and allowances, reserves and copies through the existing allocation ledger, then hashes that retained copy through a fresh recipe state before returning. For input length n, work is n plus WORK_PER_BYTE times n plus FIXED_WORK; scratch is the state size plus AUXILIARY_BYTES; typed storage is the carrier layout plus shared-owner size. Input and output ceilings each bound n, validation_work bounds that work, scratch_bytes bounds that workspace, and typed_bytes bounds that typed storage. Work overflow is Representation; the scratch and typed sums are compiled constants whose overflow fails the build; a failed ceiling is Limit before allocation or recipe execution. The existing byte reservation and shared-owner allocation behavior remains; output bounds retained extent rather than physical allocator capacity. Canonical allocation, codec and depth allowances are unused because this route performs no CBOR decoding, evaluation or writing. Generic Hash feeds the entire retained bytes to the caller's state again, without substituting the name or granting that state production standing. NativeBytes establishes only the correspondence of (`inv:identity:document-name-bytes`), conditional on recipe conformance. An external-standard construction retains its standard's recipe; a platform-defined construction over native bytes uses BLAKE3 under (`rule:identity:platform-hash`), without either selection itself admitting an identity. A recipe's initial state may carry its own fixed domain separator, including one required by an external standard; that separator is part of the recipe under (`def:identity:recipe`), neither a transport frame nor served bytes. A platform-defined native construction owes the framing comparison of (`arg:identity:platform-hash-framing`) at its admission, including applicable unframed canonical-document siblings. The domain owns grammar, correct preimage selection and its checked Doc or witnesses, under (`rule:identity:domain-association`) and (`rule:identity:admission-order`). A known reference carries the exact word without lookup or an algorithm tag; its surrounding consumer contract supplies the role and recipe. Native retention is built and covered by protocol-only byte/name, allocation, limit, lease and generic-feed controls; it adds no grammar to (`lang:interchange:data-language`) and leaves concrete recipe admission and streaming sealed publication designed under their respective owners.

**Signature (CBOR serde profiles and references)** · `sig:xchg:cbor-serde-api` pn-cbor-serde supplies one bounded event-to-byte mapping and inverse with general and canonical entry profiles. Canonical mode requires preferred heads, definite lengths and sorted unique encoded keys throughout the value, without sorting; the complete general mode is designed to accept the legal wider, indefinite and chunked spellings required by (`rule:api:message-decoding`) and preserve map order, while retaining grammar, bounds, duplicate and complete-input checks. Its signed/finite-float/null values follow (`conv:api:scalars`), not domain name semantics. An attribute supplies immutable profile metadata and private field adapters; an outer canonical value cannot be downgraded by a child. Full admitted struct/enum shapes, explicit Option and optional-member omission have one declared mapping; omission counts first, refuses interior array gaps and gives no domain minor policy. A declared layout checks each serde event kind at entry in counting, writing and reading; a mislabelled hand-written profile refuses as Shape before child work or bytes, while Dynamic keeps the unprofiled route. Immutable metadata consistency alone follows (`rule:foundation:compiled-definitions`), not this live-event check. The current generic profile route still checks optional-tail structure and charges its traversal; any static-profile replacement must preserve supplied-profile validation and have its accounting admitted by this owner. Ref carries an opaque word or an upper immutable deferred-word provider and serializes bstr of length 32; read yields the word without lookup. Domain Docs use its known-word form only under (`rule:xchg:document-values`); the built generic adapter does not require the designed document layer to create a deferred holder. The runtime core has no workspace dependency, serde selects serde_core and optional attributes require build-host admission. General-mode bytes never constitute a domain name through this API. The public profile slice writer and reader, metadata layouts, omission, reference words, typed length plan and allocating drivers are built; their readers refuse chunked text and bytes until staged reading is admitted. The codec attribute is built; sealed declarations remain their upper owners' work. A raw length entry is not supplied. The doc-hidden typed length entry returns an output-byte and writer-frame-slot plan for generated constructors; for the same pure traversal under the same profile and limits, a later successful emission writes exactly the planned bytes using at most those slots. The plan promises neither key uniqueness nor publication and demands no reference. Typed and owned writers charge counting and emission against one work limit, which can require about twice the work of the single-pass raw writer; item, byte and depth limits apply to each pass. The typed entry is built with hand-written or attribute-generated metadata. The finite canonical event sink is built; storage-backed publication remains designed.

| Matter | Canonical mode | General mode |
| --- | --- | --- |
| Heads and lengths on write | Preferred heads, definite lengths only | Preferred heads and definite lengths when known; explicit streaming/unknown-length sequence or map uses indefinite form. No random choice or padding generator. |
| Heads and lengths on read | Refuse wider spellings, indefinite lengths, trailing items | Admit legal wider heads and indefinite arrays/maps; chunked text and bytes are refused until staged reading is admitted. Still refuse malformed breaks, chunk kinds, UTF-8, reserved codes, trailing or truncated input. |
| Map order | Require canonical encoded-key order; never sort | Preserve supplied iteration order; accept received order. |
| Duplicate map keys | Refuse | Refuse under selected key semantics; transport requires decoded text-key equality for admitted spellings, including wider heads. Chunked spellings await staged reading. |
| Integers | Existing document profile: unsigned through u64; signed events refused | Signed through i64 plus unsigned u64 without a signed intermediate; no u128/i128 bignum conversion. |
| Floats | Refused by the initial typed document profile; legacy Value language unchanged | Finite f32/f64 only; write deterministic preferred spelling for that value with existing scalar machinery; accept wider finite spelling. NaN and infinities refused for the named consumers. |
| Tags, char and arbitrary simple values | Refused by this serde profile | Refused initially; neither named consumer needs them. Existing generic Value API retains its admitted full language. |
| Null and booleans | Unit/unit struct null; bool | Same; null is an ordinary transport value, not missing. |

**Rule (Public bridge and sealed traversal)** · `rule:xchg:public-bridge-boundary` Public bridge success consumes one complete root, exact selected counts, grammar and profile constraints, no swallowed or unfinished traversal, and all declared byte/item/depth/scratch limits in release builds. The resident slice bridge clears its failed partial output. The built sink bridge can have written a prefix on failure and returns no successful completion; only its designed private staging integration under (`rule:xchg:streamed-seal`) prevents that prefix from escaping as a sealed instance. Arbitrary serde callbacks prove neither determinism, resource discipline nor schema correspondence. Domain construction and reading therefore use checked private forms, instance predicates and the selected-case comparison of (`rule:xchg:declared-instance-check`) under (`rule:xchg:exact-document-reading`); no unrestricted deserializer returns a sealed value. Structural documents always use recursive canonical mode, and complete domain documents embedded in general views remain exact byte strings. The public bridge completion/profile boundary is built. Declared-domain sealing, typed validation, presence comparison and predicate binding remain designed. A length plan is not a successful byte publication; the emitting traversal independently enforces all grammar, profile, duplicate and completion checks, and its byte count equals the plan for a pure traversal.

**Invariant (Completed public traversal)** · `inv:xchg:bridge-publication` A successful bridge result publishes exactly one completed root whose selected member counts, recursive profile and resource accounting agree with the traversal; a failed or unfinished traversal publishes no result. For the built sink bridge only, published result means the successful completion returned by the bridge, not bytes already written to the caller's sink, because an arbitrary sink cannot withdraw bytes it has accepted. Such bytes may include a failed prefix and carry no publication standing; only private staging under (`rule:xchg:streamed-seal`) can present a sealed instance. This scopes the sink extension without weakening the resident slice bridge's failed-output cleanup or its existing completion witness. This is the publication property of (`rule:xchg:public-bridge-boundary`). The bridge completion assertion and its should-fail witness are built.

**Signature (Structural documents and schema services)** · `sig:xchg:document-layer-api` pn-document supplies checked enum-backed sets borrowing pn-cddl-serde's shared Rust schema values, declared ByExclusion selection with NoMatch, Ambiguous and Unable outcomes under (`rule:xchg:schema-selection`), private wire conversion, canonical Document publication and immutable byte leases, with generic Hash and separately admitted naming. It may re-export pn-cddl-serde's general comment-bearing Schema and bounded text pair, and owns evaluation, supported controls and prepared pattern execution over CBOR; infer_cddl is a fallible one-way draft operation over observed serde shape, with explicit holes. The document attribute receives a schema-set reference with fixed case-presence contracts, structural groups, bounds and predicates and emits private derived content plus checked accessors; it knows no namespace, version or profile. Its domain product is the public Doc with that private wire form; checked list-of-rows fields use (`rule:xchg:document-rows`). Family openers and version-enum forwarding are not generated by that attribute. pn-envelope's envelope attribute includes that mechanism, fixes namespace and nominal major, supplies a Stamped template and matched case borrow, and implements the selection protocol under (`rule:xchg:envelope-schema-selection`). A selector token is not a checked schema instance. The schema owner constructs and shares immutable Rust rules-and-comments values; their CDDL is generated output, with a reader retained for external and drafting inputs. These services grant no production schema name. The structural publication accessor returns an immutable ByteLease; declarations with one required-field map case are the first supported subset of this signature. Evaluation, supported controls, prepared pattern execution, assigned theories, registry acceptance, namespace/version and bounded staged reading remain built; the one-case body-at-key-two stamped declaration is built, while general schema instances, multiple-case selection and naming remain designed.

Their built and designed status is stated under (`rule:xchg:document-schema`).

**Rule (Initial release case selection)** · `rule:xchg:pre-v1-selection` From a family's coordinated replacement cut, a real pre-stable producer constructs the exact 0.0.0 envelope case of one major-one document struct. At the first stable release the envelope's checked case set gains the paired 1.0.0 case of (`inv:interchange:initial-release-patch`), and the real producer constructs it without a new struct or changed semantic body declaration; case exposition may differ under (`inv:interchange:initial-release-patch`). pn-domain-types, as the repository’s declared document family owner, owns a production build feature named pre-v1, enabled by default before the first stable release; a build of that package without it fails deliberately. pn-envelope supplies a declared stamp relation and exact offered-case mechanism without a consumer release feature or pre-stable build restriction. At the release a build with pre-v1 enabled fails, and pre-v1 leaves the default feature set in the same cut. This fixes one permitted setting of pre-v1, leaving other admitted feature choices available. No read-policy field, per-reader constant, runtime choice or document member substitutes for this build selection. The per-declaration stamp relation only decides which stamp majors pair with the nominal major, for the declaration's offered stamp at compilation and for each received header, and is not release selection; offered cases and the pre-v1 build restriction still select the release policy. Before release a real reader offers exactly 0.0.0; from release the feature-absent reader offers 0.0.0 and the admitted paired 1.0.0 case, selecting the matching assigned theory and exact comment-bearing envelope case. Before release real-family neighbours exercise only the feature-on reader; synthetic mocks of the selection facility may exercise both abstract behaviours without compiling a feature-off real reader or bypassing the build refusal. The declaration slice owes that testability before claiming the selection witnessed. Reading retains the received full version and accepted bytes under (`inv:xchg:exact-document-version`), never converts a 0.0.0 instance into 1.0.0 and never infers that an earlier experimental body is the final body. Other versions require their own post-stable case admission or synthetic machinery fixture. Existing generic readers keep their recorded contract until their replacement cut; pn-domain-types implements the pre-v1 feature and build guard, checks each declaration’s generated offered case for exact 0.0.0 at compilation, and explicitly selects the initial-release stamp relation. The stable-pair selection remains designed. Generic registry acceptance alone grants no domain instance.

**Invariant (Sealed bytes satisfy their case)** · `inv:xchg:document-description` A constructed document's first published bytes, and the supplied bytes a declared read accepts, are members of the borrowed schema case's held theory and satisfy that case's declared instance rules. This follows from the admitted declaration-to-schema correspondence of (`inv:xchg:declaration-correspondence`), checked typed construction and selected presence under (`rule:xchg:document-construction`), and the canonical serialization. First publication is additionally evaluated in debug builds under (`rule:xchg:exact-document-reading`); a release read or construction does not re-establish correspondence by evaluating CDDL. Its debug membership assertion is built for the one-case scalar/known-word profile and the admitted complete-body Arrays and fixed-width Maps subsets. Resident sequence membership evidence is built under (`rule:xchg:document-sequences`); source-backed membership evidence remains designed under (`rule:xchg:stored-reading`); they require focused independent byte controls and positive evidence, not a successful skip. Its predicate is deliberately non-const because preparation and evaluation require bounded work and storage; predicate execution, arguments and evidence state are absent from release builds. Per-instance evaluation uses the admitted instance allowances; only mismatch asserts, while inability is an observed skip counted as neither successful evidence nor a public refusal.

**Invariant (Publication within reservation)** · `inv:xchg:document-budget` A sealed document's or schema instance's serialization writes only into output and scratch reserved, or covered by a pre-charged pool claim, before the instance escaped, and publishes no partial buffer. This is the reserved-publication property of (`rule:xchg:document-construction`) and, for a schema instance, of (`rule:xchg:document-schema`). The complete sealed-publication obligation remains the invariant. The reserved public-profile writer replaces the retired private bridge, and pn-document publication returns distinct closed causes for a support writer refusal; the generated Doc's labelled budget assertions guard its own fixed writer; output and frame extents are admitted before sealing, and a complete lease alone escapes.

**Rule (Exact domain reading)** · `rule:xchg:exact-document-reading` The following contiguous-input route retains its stages; the designed source-backed realization is (`rule:xchg:stored-reading`). An enveloped domain read is the shared staged operation in pn-envelope above pn-document, never unrestricted serde deserialization. It applies operation prerequisites, protocol and input limits, complete canonical validation, header and namespace, exact held registry or, for a fixed declaration, its generated case contract and operation selection under (`rule:xchg:pre-v1-selection`) for the offered major/minor, a borrowed typed candidate's complete shape, field and labelled instance validation, comparison with the selected minor's fixed presence mask, patch restriction selecting the exact comment-bearing case, then bounded owned materialization and sealing. Candidate validation uses the existing canonical view and checked field adapters; it neither allocates a typed collection before the patch stage nor evaluates CDDL in a release build. All offered patch cases of that minor must have equal shape and predicates before they are offered, so an unoffered patch does not outrank a malformed body under (`rule:identity:document-family-order`). The received instance retains its accepted bytes and its selected generated case contract matching the complete received stamp; its schema correspondence is lazy debug evidence, not a release schema borrow. It neither repairs bytes nor chooses a floor. Unknown fields are not discarded and absent fields are not defaulted except where the selected explicit member-omission mapping and instance rule permit them. Generic tolerant acceptance and general transport decoding do not construct a domain instance. Construction uses the same checked field adapters, instance predicates and case-presence comparison under (`rule:xchg:declared-instance-check`). Debug construction checks the declaration-to-schema correspondence without serializing or hashing; debug reading additionally evaluates the supplied accepted bytes before sealing, and debug first publication evaluates the complete bytes before publishing them. Focused inverse tests exercise the declared reader and separately evaluate its accepted bytes with the existing engine. No inferred draft or successful example establishes the correspondence for an unrestricted schema. Declared instance and field refusals remain ordinary; generated materialization copies the validated typed candidate after exact selection and resource admission, without returning an implementation-defect cause. Validated-view cursor and conversion arms carry their construction arguments; supplied-input and allocation refusals retain their establishing stages. Generic evaluation retains its structured nested causes, and existing built operations retain their evaluator, budgets and refusal order until their coordinated replacement. The one-case declared route is built; multiple-case presence comparison and minor indexing remain designed.

The marker's unbuilt domain adapter is an explicit example: unheld major and unassigned minor remain VersionRejected, while a held but unoffered exact assignment, or an offered one whose patch has no offered case, returns UnsupportedMeaning(stamp) and maps to unavailable interpretation, with no decoded value, body-validation claim or successful byte slice. An offered `(minor, patch)` case validates its selected shape and retains that literal patch. Generic tolerant validation remains a separate interchange result. The 80-byte marker ceiling and existing lineage-error precedence remain. This changes no admitted marker recipe, identity, historical carrier or existing MD1 records result (`rule:identity:marker-read-order`).

**Rule (Stored reading and delivery)** · `rule:xchg:stored-reading` The designed stored reader stages external bytes privately under bounds and obtains one immutable candidate before interpreting it. Complete canonical validation precedes header and major/minor selection, full declared shape and predicate checking, and exact patch selection under (`rule:xchg:exact-document-reading`). Staged byte storage is not owned semantic collection materialization or a completed association. The existing codec reader and cursor owner gains bounded source access, shared head and canonical checks, absolute offsets and metered refillable workspace; no parallel domain parser or complete resident byte buffer is required. Large encoded map keys are compared through bounded source windows with every read and comparison charged. The document evaluator and adapters reuse that source access with independently charged passes. External or reopened bytes retain full release validation, even if an earlier writer produced them. An expected name is compared with the computed complete name, never installed as an answer. A retained lease identifies the same immutable snapshot, not an infallible storage device. Verified delivery recomputes complete length and recipe result, returns failure on unavailable, truncated or changed bytes, and never substitutes another object under the cached name. A destination requiring atomic acceptance stages transferred bytes until successful completion; failure may already have written a private prefix. Stored field traversal is fallible; the family obtains checked operands before completing any association under (`rule:identity:domain-association`). These interfaces do not change the existing resident byte lease or admit a concrete storage adapter.

**Invariant (Sealing follows every earlier stage)** · `inv:xchg:document-stage` A byte read owns and seals a document only after every stage that (`rule:xchg:exact-document-reading`) places before owned materialization has succeeded for that input. The earlier borrowed typed candidate is private, confers no document status and cannot escape as a sealed value. The bounded staged reader and its assertion remain built; the one-case declared route now supplies borrowed validation, exact-stamp selection and sealing in that order.

**Invariant (Exact case on reading)** · `inv:xchg:exact-document-version` A domain document sealed by a byte read borrows the offered envelope case whose checked namespace and complete version equal the received envelope's; no floor, alternate patch or other case stands for it. This is the received-case association required by (`rule:xchg:exact-document-reading`), supplied by the envelope above the version-free structural document layer. Its exact-stamp seal assertion is built for the one-case declared envelope route.

**Rule (Structural schema selection)** · `rule:xchg:schema-selection` For admitted declared bindings the provided structural selector compares a trustworthy typed candidate's presence against every offered case contract and succeeds only with one definite match and definite nonmatch of all others. An inability is not nonmatch; equal masks, including cases distinguished only by gloss, refuse Ambiguous. All non-presence constraints are common checked type and instance constraints under (`rule:xchg:declared-instance-check`); a set needing different value-dependent case tests is not admitted to this selector. A policy override may select a case but cannot bypass typed validation, presence, predicates or checked instancing. Construction neither serializes nor names; reference fields are known words checked by the declared field validators, and checked row fields follow (`rule:xchg:document-rows`). Reading validates actual supplied canonical bytes through checked adapters. Arbitrary supplied schemas and generic registry acceptance retain evaluation, not this declared selection shortcut. Inferred default CDDL is a draft with unobserved alternatives and bounds unresolved, not a repository schema definition. Repository definitions are completed Rust values whose generated CDDL is publication. These selection rules are designed and unbuilt.

**Invariant (Definite structural selection)** · `inv:xchg:definite-schema-selection` A default declared structural selection returns a case only after every offered case has a definite presence-match result and exactly one matches the candidate's actual presence; an override does not lend a document before its selected presence contract and checked instance constraints hold. This is the selection property of (`rule:xchg:schema-selection`) and (`rule:xchg:declared-instance-check`). An inability is not a nonmatch. This invariant is designed and unbuilt.

**Rule (Envelope schema selection)** · `rule:xchg:envelope-schema-selection` pn-envelope selects from the declaration's fixed namespace, nominal major and offered stamp contract: namespace and major/minor before typed candidate validation, then the exact patch after the complete body check under (`rule:xchg:exact-document-reading`). Lazy first-use debug evidence compares those constants with the shared schema value's reserved header, executable pinned envelope and compiled held assignment. Release neither obtains that schema/assignment nor re-establishes the fixed agreement. Multiple-case presence comparison remains designed. The schema header has one @pn-envelope version-one marker, one quoted @pn-namespace and one @pn-version unsigned decimal triple, with unique ordered @pn-instance-rule labels; unknown reserved directives, duplicates or disagreement fail the lazy debug evidence and assert the corresponding labelled invariant, not a release setup refusal. Received document headers remain runtime input and retain their distinct ordinary refusals. Ordinary comments are retained gloss and execute no predicate. Within a minor all offered patches share resolved shape, rule identities and one fixed instance-presence contract; the initial pair has only the stamp difference permitted by (`inv:interchange:initial-release-patch`). The runtime case binding uses the declaration's typed namespace and explicit offered stamp constant; that constant must agree with the schema header and held assignment in lazy debug evidence. This replaces release extraction from comments, not the schema's independent meaning. No separately authored runtime lookup table, shape hash or schema-name word is introduced. A typed namespace constant is validated at compilation through the same label scanner used by runtime parsing; the fixed offered case is checked against that pair by first-use debug evidence. At most one public document struct declares a given namespace and major: the namespace is a family-local marker type carrying that constant, and the attribute implements pn-envelope's per-major declaration trait for it, so a second declaration of the pair conflicts at compilation. Coherence checks the marker's identity, not equal label strings on two markers; the namespace's assignment owner publishes its one canonical marker, which every declaration of that namespace uses. For a domain namespace that marker and all major Doc structs live in its domain type crate under (`amend:decomposition:domain-types`); the exhaustive Doc enum dispatches to those structs, and an opened Type does not declare the namespace a second time. The envelope attribute locks namespace, nominal major and the declaration’s compiled stamp relation above structural documents. The omitted relation requires the same major; an explicitly selected initial-release relation retains same-major matching and additionally admits exact 0.0.0 only at nominal major one. Its exact offered-case contract remains separate from that relation. The consumer owns the build selection and allowed cases of (`rule:xchg:pre-v1-selection`). The shared namespace scanner remains built. The one-case declaration supplies lazy debug metadata and declared-pair evidence and runtime stamp checks; multiple-case presence selection and minor indexing remain designed.

**Invariant (Declared envelope pair)** · `inv:xchg:declared-envelope-pair` Every constructed or read stamped document belongs to its public struct's declared namespace and nominal major, allowing only the initial-release stamp pair specified by (`inv:interchange:initial-release-patch`); the generated case contract, corresponding schema value and executable envelope agree with that declaration. Agreement among these fixed operands is lazy debug evidence; comparison of received bytes or a requested constructor case with the declared pair remains an ordinary runtime check. This is the declaration association of (`rule:xchg:envelope-schema-selection`). Its seal assertion is built for the one-case declared envelope route.

**Rule (Document declaration and schema)** · `rule:xchg:document-schema` The designed pn-document declaration gives a private wire form, bounds, structural case groups and labelled predicates as its generated runtime contract, with debug-only references to the enum-backed set of shared schema values that establishes its correspondence. Its provided selection is by exclusion under (`rule:xchg:schema-selection`); the envelope override is (`rule:xchg:envelope-schema-selection`). Public sealed types expose no unrestricted Deserialize or inline serde representation, while private wire forms may derive serde through the admitted canonical mapping. For a domain family the public sealed declared struct is its lifetime-free Doc for one major; its opened Type is not a second declared struct and follows (`rule:identity:domain-association`). The macro generates no dependency lookup, opened-Type lifetime, signature check or algorithmic verdict. pn-cddl-serde owns one general rules-and-comments structure, checked Rust builders, the immutable checked Schema type and the text pair; pn-document owns evaluation over that structure and CBOR. Repository schema definitions originate as Rust values, including comments; CDDL text is generated publication, not independently authored source. Instance-to-CDDL emits an incomplete draft; the contributor supplies missing bounds and alternatives in the Rust value. Each schema value has one named provider, normally the family's assignment provider, which constructs it once through the checked builder for debug evidence or generated publication and holds it for that process; provider failure is the debug assertion’s reason or the generating tool’s error under (`rule:foundation:compiled-definitions`), with no schema-value construction on the release declared-read route. Schema sets and declarations borrow that provider's value where needed rather than copy it, and the patches of one minor build on one shared comment-free shape. A declared case's constant instance contract, generated at compile time from the declaration's case groups, fixes the optional-member positions and expected presence; it is distinct from optional-key CDDL, which may admit more values. The schema value itself is built at its first debug-evidence or publication use; release declared reads use the generated contract. Declaration-to-schema correspondence, including that contract, known reference words and row descriptors, is checked in testing and debug builds under (`inv:xchg:declaration-correspondence`), not by release document evaluation. Compiled schema well-formedness, declaration correspondence and finite static-layout consistency follow (`rule:foundation:compiled-definitions`); release retains validation of supplied bindings and their provider association, live events, resource reservations and envelope metadata/assignments. Current generic schema builders still validate their supplied values; the named repository-provider route is designed and unbuilt. Only bindings with complete checked typed validation under (`rule:xchg:declared-instance-check`) are admitted; an arbitrary supplied schema cannot acquire a declared binding token. pn-envelope's annotation fixes a typed namespace constant, nominal major and offered stamp contract; lazy debug evidence matches the fixed schema case's reserved namespace/version comments and executable envelope against those constants and the compiled held assignment. A received stamp is matched against the generated constant in every build, without a release provider or agreement check. Generic supplied assignment selection remains validated in every build. pn-envelope supplies the explicitly selected initial-pair relation of (`inv:interchange:initial-release-patch`) and checks the declaration’s exact offered case; the consumer owns pre-v1 selection under (`rule:xchg:pre-v1-selection`). pn-document does not interpret versions. Document bytes retain their existing namespace and stamp and contain no schema name. Schema values may have canonical text-content bytes and generic Hash capability, but production naming remains stopped under (`rec:identity:schema-name-status`); no production schema name cell or accessor is implemented until its expected-name consumer and dossier exist. Its mechanism status is stated in the following paragraph; this design includes unbuilt extensions.

The checked general Schema structure and comment-preserving text pair are built. The one-case scalar/known-word document macro, lazy debug binding evidence, typed construction and reading, reserved infallible byte publication and debug correspondence are built. The one-case envelope declaration, one implementation per marker type and major, lazy debug metadata evidence and exact stamp reading are built. The collection subsets and their mechanism status are (`rule:xchg:document-rows`), with fixed-width byte map bodies specified by (`rule:xchg:document-byte-maps`). Their borrowed membership evidence uses the existing evaluator over the provider's schema; repeated byte maps do not introduce a second schema representation or a release evaluator. Generated global publication, case-presence selection, minor indexing and the stable-pair policy remain designed; named repository providers, instance-shape inference and naming composition have the status stated above.

The shared schema value is the source of its published CDDL text, comments included, under a frozen printer profile. The text reader remains available for external acquisition, drafting and round-trip evidence; parsed inputs do not become repository definitions merely by being parsed. The syntax owner preserves comments and input trivia in unheld drafts; current comment-dropping normalization is not the publication writer. For a supplied text, reserved namespace/version comments select an envelope case only after they agree with the struct's declared namespace/major, held subject assignment and executable pinned envelope; for a fixed declared case, the reserved comments establish its meaning and must agree with the declared pair, offered stamp and compiled held assignment in lazy debug evidence. Release matches received stamps against the generated case contract. An ordinary CDDL reader may ignore them safely. Within one major/minor, patches share one comment-free shape and labelled instance predicates while exposition and reserved version comments may differ; distinct full comment-bearing values are then shared separately. The initial pair instead has two assigned theories differing at the required stamp, with equal body members, types, order, constraints and predicates under (`inv:interchange:initial-release-patch`); this relation claims no equal bytes, names or full theory objects. Comparison uses resolved structure and excludes only the permitted stamp difference and nonsemantic comments. A schema-content value has a fixed text-field representation containing the generated full CDDL and an independently held meta-schema; its published envelope still needs its own namespace and coordinate admission and has no self-hash. No bare-shape hash, schema-reference word or new schema-name consumer is introduced. The common schema-envelope coordinate alone cannot identify the subject; acquisition checks its held subject association, shared schema value and rule associations directly rather than by a production name. Existing GraphQL SDL and TOML envelopes of (`dec:api:schema`) remain separate.

**Invariant (Declared binding corresponds to its schema)** · `inv:xchg:declaration-correspondence` An admitted declared binding's wire layout, field validators and labelled instance predicates enforce the constraints of its provider's schema value, and its fixed case-presence contract identifies exactly the member positions and instance presence prescribed for that case. Its canonical traversal describes those same fields, including the known reference words and checked row descriptors of (`rule:xchg:document-rows`); row shape, bounds, order, uniqueness and emptiness predicates agree with the schema and the declared instance rules. Optional-key theory inclusion does not require equality between the theory's inhabitants and the stricter instance set. This is the compiled binding correspondence required by (`rule:xchg:document-schema`) and (`rule:xchg:declared-instance-check`). Review and focused tests establish it with lazy first-use debug assertions; release runs neither that check nor its provider and contains no evidence cache or diagnostic arguments on the declared route; the fixed provider and allowance paths are type-checked without loading them. Release use requires that the exact source commit has passed the verification entry, including witnesses that deliberately break the fixed agreement and reach its assertions and, for each admitted declaration, a debug construction and read that reach its own evidence cell under (`rule:testing:confidence`). This is an evidence prerequisite, not a runtime gate-status check. Shared generation ties the descriptor, wire and profile to one declaration; the schema comparator independently checks their fixed agreement before a debug operation proceeds. A missed fixed disagreement can therefore cause a wrong release projection or a refusal of a conforming document; it is not silently converted to a public setup refusal. Its comparator and debug assertion are built for the one-case scalar/known-word profile, the complete-body Arrays reference-pair descriptor including its declared instance-rule metadata, and the complete-body Maps descriptor with independent fixed byte widths and zero-or-more entries. The map comparator checks the provider's repeated typed-key member and both cell widths against the declared canonical map layout; it does not infer reference semantics from a byte width. The built resident sequence comparator compares flat occurrence, exact width, whole-body placement and declared order, distinctness and emptiness rules under (`rule:xchg:document-sequences`), and compares descriptor element kind with its typed wire adapter; a byte-string schema alone proves no reference role, and canonical encoding establishes no array order. Designed stored projection evidence follows the same binding and uses bounded source access under (`rule:xchg:stored-reading`), with inability remaining incomplete evidence. Predicate meaning remains an obligation of the labelled rule, its review and focused positive and negative controls; equal metadata alone does not establish a callback. The comparator is deliberately non-const: resolving the held schema and checking its finite correspondence can allocate and refuse under the declaration's evidence limits. The comparator, its cache and diagnostic arguments are absent from release builds; inability is incomplete debug evidence, not a public refusal or a successful comparison.

**Invariant (Schema publication corresponds to its value)** · `inv:xchg:schema-publication` Published CDDL generated for a checked repository schema is the frozen text projection of that provider's immutable rules-and-comments value; reading that publication recovers the same rules and ordered comments. This is the generated-publication property of (`rule:xchg:document-schema`); original external draft spelling is not a repository definition. The checked publication assertion and its should-fail witness are built.

**Invariant (Checked schema instance)** · `inv:xchg:schema-description` A lent schema value is the checked immutable value of its named provider. For a fixed declared binding, offered-case, provider, instance-rule and applicable assignment agreement are established by bounded lazy debug evidence at first use under (`rule:xchg:document-schema`); failed evidence asserts and lends no debug evidence token. A declared release instance uses its generated finite contract and lends no schema value, so it performs no schema setup, provider acquisition or agreement check. Wire correspondence, known-word validation and row descriptors obey (`inv:xchg:declaration-correspondence`); the envelope adds its fixed declared-pair, assignment and reserved-comment correspondence to that evidence. Generic externally supplied schema values and assignments retain their runtime checks and returned refusals. Instance bounds and reservations remain checked in every build because their operands are supplied values and allowances. Its lazy fixed-binding evidence assertion is built for the one-case structural and envelope routes.

**Rule (Optional values and references)** · `rule:xchg:document-values` In a domain declaration Option denotes a structural addition selected by the envelope's minor rule, not an author's choice to omit an admitted field. Canonical map-member omission writes no key or value for None and counts the selected members before writing; exact reading maps an absent declared optional key to None before enforcing the instance predicate. A domain minor adds optional content keys, never lengthens the prior body array. Semantic absence remains an explicitly named enum. The generic CBOR crate also offers explicit Option encoding and trailing-array omission, which grant no domain version semantics. Its Ref serializes a 32-byte word. A domain Doc stores the known word, and reading returns it without lookup; the family opener associates supplied subjects under (`rule:identity:domain-association`) and never changes the Doc’s bytes. No upper resolved, attachable or deferred-name holder is introduced. Bare nested structs are inline, document references are not. The witnessed act refers to the act, never the reverse. The generic CBOR Option and reference-word adapters are built; their declared event kinds are checked, with internal markers and keys written as scalar children and read as heads. Known reference words participate in the built one-case sealed publication and the one-case envelope body at key two; act/witness, acts-list and epoch association are built in their family owner, while structural case-presence, additional envelope minors and other family associations remain designed.

**Rule (Checked row fields)** · `rule:xchg:document-rows` The declaration surface includes checked list-of-rows fields, owned by pn-document and generated by pn-document-derive, rather than a family-local parser before sealing. A generated finite row descriptor records the existing wire collection kind, row arity and cell adapters, nested row shape, bounds and declared order, uniqueness and emptiness predicates. Array rows stay arrays; a frame stays its admitted map of key/value pairs. The borrowed row candidate uses the existing validating CBOR cursor and exposes no unchecked public constructor or new generic value model. The admitted complete-body subsets are Arrays of reference pairs and Maps of fixed-width byte-string keys and values under (`rule:xchg:document-byte-maps`). Whole-body flat Sequences are built under (`rule:xchg:document-sequences`). Row-cell name lists remain outside this subset pending a designed enclosing row form with its amount and name-list cells, including the needed sibling collections; no positional sequence placement is admitted here. In complete-body placement the envelope body is the declared array or map itself, without an extra field container; borrowed validation, emitted profile and publication planning describe that same placement. Every build checks the admitted subset's constraints before sealing under (`rule:xchg:declared-instance-check`); the general CDDL evaluator remains correspondence evidence in debug and tests, not the release row validator.

Order is not inferred from uniqueness: the acts list retains its authoritative pair order, allows an empty list and rejects duplicate act-name cells even when nonadjacent. A frame keeps canonical unique map keys. Legs use the two-case shape of (`def:actepoch:public-parts`), not a row field. The successor parents document retains authored order as information, with distinct identifiers under (`def:actepoch:public-parts`); the retained sorted StructuralBody carrier keeps its own contract until replacement under (`amend:design:finalized-records-replay`). Typed dependencies use their admitted predicates, not an automatic sorting rule. Necessary uniqueness scratch is explicitly reserved and charged and may hold borrowed keys or byte offsets during the first pass; no owned typed family collection is allocated before the exact patch stage. The successful second pass materializes the checked collection once. Length planning, canonical writing and the binding description share that same descriptor and remain within their existing work and depth limits; every cursor traversal, including a scan to locate a child, is charged before it runs, and predicate scratch and subsequent declared-route reservations share one cumulative account after admission against their separate bounds. The canonical validator retains its own allocation allowance. They introduce no second codec or schema derive.

Labelled body predicates over sibling row fields are part of the same declaration surface and run after all participating borrowed field shapes are checked, before the exact patch and owned collection materialization; disjoint sorted lists are compared in one merge pass. The complete-body Arrays route uses that predicate stage and supplies its sole checked Rows operand directly to its callback, so the callback needs no dynamic operand-kind recovery from its fixed descriptor. The complete-body Maps route checks key order and uniqueness during typed construction and takes them from the validated view during reading, without a body callback. Multiple sibling row fields and other sorted collections remain designed. The descriptor and predicates participate in (`inv:xchg:declaration-correspondence`). The acts-pair shape is the first foundation consumer and focused control; it does not admit or claim a built ActsDoc family before that family’s theories and operations are supplied. Evidence covers a valid ordered and empty list, bad cell shape, nonadjacent duplicate act, preservation of a deliberately nonlexicographic authoritative order and refusal before owned allocation. The ActsDoc family supplies its ordered association evidence separately under (`rule:identity:domain-association`); the foundation controls do not establish accepted-set completeness. Complete-body Arrays reference pairs, their bounded borrowed uniqueness scratch and heap-based distinctness, body-predicate stage and synthetic acts-pair evidence are built. This family cut builds ActsDoc using that route; other transport row forms are admitted by their owning foundation cuts. Of those other row forms, complete-body Maps of fixed-width byte-string keys and values, their adjacent constructor order check and synthetic schema correspondence evidence are built.

**Argument (Bounded row uniqueness work)** · `arg:xchg:row-uniqueness-work` For the first Arrays reference-pair predicate under (`rule:xchg:document-rows`), reserve n borrowed-word slots and admit H(n) = 132 n floor(log2 n) + 36 n work before iterative heapsort and adjacent comparison, with H(0) = 0. Heap construction has at most n roots and extraction at most n sifts; each descends at most floor(log2 n) levels, with at most two 32-byte comparisons and one swap per level. Their comparisons consume at most 128 n floor(log2 n) units; swaps and loop/index work fit the remaining 4 n floor(log2 n), and the adjacent scan and outer loops fit 36 n. The descriptor's reference width is fixed; checked arithmetic and scratch admission precede use. Sorting only the borrowed scratch preserves authored order. This gives O(n log n) work and O(n) scratch without a quadratic all-pairs scan or a second index. These are the implementation's own admitted charges, not a dependency counter or a service allowance.

**Rule (Fixed-width byte map bodies)** · `rule:xchg:document-byte-maps` A complete-body Maps declaration binds an ordered vector of fixed-width byte-string key/value pairs to the envelope body map, with no per-entry tuple or extra body container. The key and value widths are independent declaration constants. Empty maps are admitted. Keys are strictly increasing in canonical encoded order under (`lang:interchange:data-language`), which for one fixed byte-string width is lexicographic payload order; values are plain bytes and may repeat. This order belongs intrinsically to the collection adapter rather than an optional body callback because it is required by the canonical map language. Construction refuses equal or descending supplied keys without sorting or repair, since sorting would conceal the supplied order and deduplication could discard supplied information. Reading takes strict order and uniqueness from the validated view, establishes the selected body's key and value widths in encoded entry order with key before value, and establishes the complete borrowed body before exact patch selection and owned collection admission under (`rule:xchg:exact-document-reading`). The constructor's adjacent order comparison establishes uniqueness in the same traversal, without uniqueness scratch; the reader does not repeat the canonical comparison. Every declared-route traversal and comparison after canonical validation is admitted before execution with checked arithmetic; canonical validation keeps its input and allocation bounds. Typed construction likewise admits its traversal and comparisons before execution with checked arithmetic, and inability remains distinct from structural refusal. Typed retention counts actual vector capacity, and publication derives and reserves the map head and both byte-string contributions for every entry under (`rule:xchg:document-construction`). The provider's schema, descriptor and canonical profile agree under (`inv:xchg:declaration-correspondence`); release validation uses typed adapters, not schema evaluation or descriptor-defect recovery.

**Argument (Adjacent byte-map order work)** · `arg:xchg:byte-map-order-work` For n entries of key width K, typed construction under (`rule:xchg:document-byte-maps`) compares only adjacent keys, admitting max(n−1, 0) times (K+1) units before those comparisons in addition to its charged cell visits. Each comparison inspects at most K payload bytes; the remaining unit covers comparison dispatch. Strict increase implies pairwise distinctness by transitivity, so no additional uniqueness scan or key collection is required. The previous key is borrowed from the immutable typed candidate, giving constant auxiliary order state. Reading obtains strict order and uniqueness from the validated view and charges only its subsequent shape and materialization work, without a second order comparison. This is linear in the supplied key bytes for a fixed declared width; the independently charged canonical, schema-evidence and materialization traversals remain distinct operations. Checked arithmetic precedes admission, and exhausted work establishes no verdict about an unvisited suffix.

**Rule (Flat checked sequences)** · `rule:xchg:document-sequences` The built resident Sequences adapter carries a flat definite array of fixed-width byte strings or known reference words, not rows of one cell. Its declaration fixes cell kind and width, ascending unsigned lexicographic payload order, distinctness, empty or nonempty choice and a labelled instance rule. Reference width is thirty-two bytes and does not confer referent validity, role inference or lookup. The first subset requires distinctness and strict order; repeat-permitting declarations are unsupported. Construction refuses violations without sorting, deduplicating or repairing. Reading checks the same constraints after canonical validation: canonical arrays supply neither element order nor uniqueness. Adjacent comparison suffices for the admitted total-order subset. Complete-body placement writes the array itself. Element kind remains separate from placement so a later design can reuse the adapter. Row-cell name lists remain outside this subset pending a designed enclosing row form with its amount and name-list cells, including the needed sibling collections; no positional sequence placement is admitted here. Recursive sequences, arbitrary row layouts, new sibling collection combinations and variable byte cells remain outside this subset. The adapter extends the existing row, field, profile and evidence owners under (`rule:xchg:document-rows`), (`rule:xchg:declared-instance-check`) and (`inv:xchg:declaration-correspondence`); it imports no family semantics.

**Argument (Sequence work and retained capacity)** · `arg:xchg:sequence-work` For n elements of width N, adjacent order validation admits max(n minus one, zero) times (N plus one) work before comparisons, in addition to n cell visits. Strict order implies distinctness, so no uniqueness index or sorted scratch collection is required. A borrowed reader saves the previous payload; a producer saves the previous owned word and current cell. Borrowed traversal also prepays each scanned encoded extent; later materialization prepays its scan, cell visits and copied bytes. Every arithmetic operation and conversion is checked before use. Resident retention counts the generated all-build layout, shared ownership and actual vector capacity times element size. A reader reserves only after exact patch selection, checks actual capacity, and fills without growth. A flat array contributes its preferred count head and one preferred byte-string head plus payload per element, with no row wrapper. The provider occurrence and width agree with the descriptor and canonical profile under (`inv:xchg:declaration-correspondence`); descriptor element kind agrees with its typed wire adapter, and placement and instance-rule metadata agree. A byte-string schema alone proves no reference role. Order meaning is established by review and positive and negative controls, not equal metadata. Resident accounting is built; producer accounting remains designed, and inability establishes no verdict about an unvisited suffix.

**Convention (View documents)** · `conv:xchg:view-documents` A view value and its schema case use profile policy above the structural schema facilities; they do not acquire domain namespace, version or pre-v1 rules from pn-document. The view owner may use the general CBOR profile and shape its own result values under (`model:api:profiled-structs`), with complete domain documents always embedded as their retained canonical bytes. A view's transmission-integrity hash concerns its supplied bytes and is no domain name, replay reference or claim of deterministic representation. Its major changes retain the view value/schema type-pair policy of that model. Domain structural documents remain canonical even where a view containing them is not. These facilities are designed and unbuilt.

The view schema's offered profile case owns the profile, and the view value obtains it from its shared schema rather than from a combined value/schema wrapper or a domain field; the profile selects which domain-document versions the view reads, and the case's view-CDDL version fixes the view value type's CDDL. The declaration and generated-schema mechanism may serve a view type under its separately assigned layer role and namespace, but this shares no domain-schema identity admission. A view may have its own CDDL, a new pair of view value and schema types for a major view change, and looser minor evolution. A view may carry a separately admitted transport digest of exactly its transmitted bytes without making equal view values byte-identical across emissions. No view profile, namespace or digest recipe is admitted here.

**Open Question (Document implementation and admissions)** · `open:xchg:document-struct-admissions` The designed placements of (`dec:decomposition:document-crates`) require explicit admission of relocated consumer edges and procedural execution; the existing serde_core and optional BLAKE3 reviews do not supply those new closure witnesses. The CBOR owner supplies the general/canonical profiles, reference protocol and bounded mapping; the CDDL notation owner supplies comment-preserving parsing, the general schema structure and its checked construction; the document owner owes generic evaluation, admitted typed bindings with declaration-correspondence evidence, checked case-presence selection, reservation and lazy publication; the envelope owner owes metadata, registry/operation selection and the explicit stamp-relation mechanism; the family owner owes its production build restriction and offered cases under (`rule:xchg:pre-v1-selection`). Ordinary public naming uses only its admitted backend/evidence under (`open:crypto:platform-hash-review`), and remains conditional on the appropriate name dossier. The schema-document production name is stopped under (`rec:identity:schema-name-status`); canonical schema bytes and generic feed do not lift it. Real families owe their Rust schema values with generated publication, source metadata, assignments, rosters, operation/refusal mapping and replacement recipes before migration. Existing built readers retain their recorded contracts until coordinated replacement. No sample, inferred draft or general-mode value is a family admission.

## Test plan · `sec:xchg:tests`

**Strategy (Test plan)** · `strat:xchg:test-strategy` Three bodies of tests, differing in what they are evidence for. Vectors from the normative documents are evidence that the implementation agrees with the standards on the cases the standards chose. Properties are evidence that the metatheorems the conventions prove on paper hold of the code, and they are written one per metatheorem so that a failure names the theorem it broke (`conv:xchg:metatheorems-as-tests`). Fuzzing is evidence about inputs nobody chose, and the concept assigns it to the audit phase (`conv:xchg:metatheorems-as-tests`). Alongside all three, every public item carries a rustdoc example, which `cargo test` compiles and runs — roughly forty doc tests that keep the documented API and the real one from parting.

**Table (Sized test plan)** · `tab:xchg:test-sizing` Counts are the design's estimate of scope, to be met or explained, not a ceiling. The first corpus row is already seeded: a 93-vector set (67 canonical, 26 refusals), now extended to 119 rows under (`amend:xchg:appendix-a-coverage`), was assembled from RFC 8949's own text during this design phase, mechanically re-verified with a scratch decoder, and waits in the design-phase working notes for transcription into `tests/` when implementation opens.

| Body | Source | Rough count | Shape |
| --- | --- | --- | --- |
| CBOR examples | RFC 8949 Appendix A, transcribed | 81, counted under (`amend:xchg:appendix-a-coverage`) | table-driven; canonical rows roundtrip and re-encode identically, non-canonical rows name the exact `DecodeError` variant |
| §4.2 negatives | hand-built from the four core requirements | ~60 | non-preferred heads across major types and argument classes, indefinite lengths for types 2–5, unsorted and duplicate map keys, non-shortest floats, trailing bytes, truncation at every offset of a fixture |
| Label vectors | the ABNF of (`gram:interchange:label-grammar`) | ~40 | accept and reject, including single-character atoms, the 255-byte edge, edge hyphens, one atom, uppercase, underscore, non-ASCII, leading and trailing dots |
| CDDL parser vectors | RFC 8610 Appendix B productions and Appendix H examples | ~60 accept, ~30 reject | one accept per production of the ABNF; rejects for each syntax-error class |
| Fragment membership | (`alg:xchg:fragment-check`) clauses 1–6 | ~25 | half in-fragment, half out, one per clause plus the clause-6 non-check |
| Minor inclusion | (`alg:xchg:inclusion-check`) | ~20 | legal additions, illegal widening, relaxed requiredness, changed type, dropped key, required new key, the rule-rename case that (`dec:xchg:type-identity`) makes a major boundary |
| Open companion | (`alg:xchg:companion`) | ~10 | printed-form comparison asserting exactly two edits |
| Restraint | (`sig:xchg:restraint-api`) | ~12 | implicit reach through `any`, through a major-type reference, through a prelude type; explicit provisions with and without a fixed canonical form |
| `.regexp` seam | (`rep:xchg:xsd-divergences`) | ~30 | one per divergence, each asserted to carry XSD's reading and not the Perl-descended one; anchoring cases including `a\|ab` against `ab`; the conventions' own pattern |
| Registry and acceptance | (`def:interchange:acceptance`) | ~25 | each verdict arm; gaps below the ceiling; refusal truncating; permanence refusing a changed theory object; `target` and `stamp` |
| Properties | (`tab:xchg:metatheorem-tests`) | 10 | proptest, default case count, budgeted |
| Doc tests | the public API | ~40 | compiled by `cargo test` |

**Table (Metatheorem obligations)** · `tab:xchg:metatheorem-tests` The first six rows are the conventions' metatheory made executable, one property per metatheorem, named after it. The last four are properties of this design rather than of the conventions, and are here because each one is a claim this document makes that would otherwise go unchecked.

| Obligation | Property |
| --- | --- |
| (`metathm:interchange:unique-names`) | over generated values: `decode(encode(v)) == v`; `encode(decode(encode(v))) == encode(v)`; and `v1 == v2` exactly when `encode(v1) == encode(v2)` |
| (`metathm:interchange:one-spelling`) | over generated labels: parse, encode, and byte equality coincide; every label's bytes are ASCII, hence fixed points of NFC and NFD, checked without a normalization dependency |
| (`metathm:interchange:bounded-determination`) | over generated documents and states: `dispatch_prefix(reg, &bytes[..min(296, n)])` equals `dispatch(reg, env)`, and `Envelope::peek` reports at most `MAX_ENVELOPE_PREFIX` bytes consumed |
| (`metathm:interchange:conservativity`) | over generated minor chains: a content key absent from some earlier assigned minor is optional in every later minor's theory |
| (`metathm:interchange:forward-compatibility`) | over generated minor chains and conforming documents: `d ⊨ R(ℓ, M, m)` implies `d ⊨ Open(R(ℓ, M, m₀))` for every assigned `m₀ ≤ m` |
| (`metathm:interchange:acceptance-monotonicity`) | over growing states: a strict acceptance never changes; a tolerant acceptance converges to strict, to rejection, or stays tolerant; an unheld-major rejection turns only toward acceptance |
| (`prop:xchg:canonical-order`) | `a.cmp(b)` agrees with the bytewise comparison of the two canonical names |
| (`alg:xchg:inclusion-check`) | consecutive-pair inclusion over a chain implies all-pairs inclusion |
| (`alg:xchg:stamping`) | the binary search agrees with a linear scan over every generated state |
| (`impl:xchg:iterative-teardown`) | a value nested one million deep decodes, encodes, and drops without overflowing the stack |

**Preview (Fuzzing, deferred to audit)** · `preview:xchg:fuzz-plan` Three targets, written at the audit phase and not before, each with the seed corpus named now so the audit does not start from nothing. `decode_canonical`: arbitrary bytes into `Document::from_canonical_bytes`, asserting no panic and, on success, that re-encoding reproduces the input exactly — the strongest single invariant the crate has, since it says the decoder accepts nothing it cannot reproduce. `cddl_parse`: arbitrary text into `Theory::parse`, asserting no panic and that success implies fragment membership. `accept_document`: arbitrary bytes against a fixed registry state, asserting no panic and that a `Verdict` is only ever reached through a successful decode. Seed corpora: the RFC 8949 Appendix A encodings, the RFC 8610 Appendix H examples, and every vector from (`tab:xchg:test-sizing`). The budget and the instrumented fuzz lane are set at the audit, for the reasons recorded in (`just:xchg:dependency-argument`).

**Requirement (Timing)** · `req:xchg:timing` Every test lane reports wall time, and the first green full run sets the budget, recorded beside the CI lane that invokes it; exceeding it thereafter is a finding, not a cost to absorb. The property lane is timed separately from the vector lane, because the two grow for different reasons and a property case count raised without noticing is exactly the regression this rule exists to catch. Measured test costs make growth in recurring verification work visible.

## Rejected Ansätze · `sec:xchg:rejected`

**Ansatz (A serde-backed value model)** · `ansatz:xchg:serde-model` Replacing the complete Value language with serde's data model remains rejected: tags, the separate negative argument and canonical form are not supplied by serde. The derived-shape profile of (`sig:xchg:cbor-serde-api`) instead gives a closed mapping over the one shared byte machinery with explicit mode selection; its source derives describe traversal, not another byte encoder. Unsupported primitive events and attributes refuse. The private derived wire form of (`rule:xchg:document-schema`) and a general fallible serde caller are distinct from the sealed domain instance.

**Ansatz (A canonicalizing decoder)** · `ansatz:xchg:canonicalizing-decoder` Accept non-canonical bytes and re-encode them canonically, on the ground that the result is a perfectly good document. Then the crate's own API contradicts the conventions, which say in as many words that such bytes are "no document at all, at any ceiling" (`def:interchange:acceptance`), and everything built on byte equality — content addressing, signatures, deduplication — acquires a second, silent notion of what a document is. Rejected.

**Ansatz (A CDDL subset parser)** · `ansatz:xchg:cddl-subset-parser` Parse only the constructs the evaluator handles, treating the rest as opaque text. Then fragment membership cannot be decided over a theory containing an unparsed region, and the identity-of-type comparison of (`alg:xchg:inclusion-check`) can return "identical" for two opaque regions that differ — a false negative on a major boundary, which is the worst error the crate could make. Rejected in favor of (`dec:xchg:cddl-coverage`).

**Ansatz (Span-checked regular expression matching)** · `ansatz:xchg:span-checked-regex` Run an engine unanchored and accept when the match spans the whole subject. Then leftmost-first alternation rejects subjects XSD accepts, as `a|ab` against `ab` shows. Rejected in favor of an engine whose whole-string semantics are its own (`conv:xchg:regexp-anchoring`).

**Ansatz (One error enum, verdicts included)** · `ansatz:xchg:errors-swallow-verdicts` Fold rejection into the error type so that `accept` returns `Result<(), Error>`. Then the `?` operator erases the difference between a document this reader cannot yet judge and bytes that are not a document, and (`metathm:interchange:acceptance-monotonicity`) — whose whole content is that some negative answers turn positive as a state grows — has no type to be true of. Rejected; see (`conv:xchg:rejection-is-a-verdict`).

**Ansatz (Bytes cached in every node)** · `ansatz:xchg:cached-bytes` Store each value's canonical encoding beside it, making equality and ordering trivial. Then every value costs its own size again in memory, every constructor allocates, and the invariant is carried twice — once by the constructors and once by the cache — with nothing keeping the two honest. Sortedness and distinctness are checked in the decoder from the byte ranges it already has, and elsewhere from the structure; neither needs a cache. Rejected.

## Sequencing · `sec:xchg:sequencing`

**Decision (Slice sequencing)** · `dec:xchg:slice-sequencing` The crate is built in four slices, in this order, the whole of it being more than one sitting:

1. the CBOR core — `value`, `encode`, `decode`, with the RFC 8949 vectors and the unique-names property: a self-contained deliverable that depends on nothing else in the crate;
2. the envelope — `label`, `version`, `envelope`, with the bounded-determination property, at which point the crate is already useful to a consumer that only routes;
3. the description language — `cddl/` and `regexp`, the largest slice by far;
4. registry and acceptance, with the remaining four metatheorem properties.

The slice boundaries are the commit boundaries, since each slice formerly left `bash ci/gate.sh` green and none of them lands half-built. Slices 1 and 2 may be worked in parallel with slice 3, which touches no file they touch — a claim the module map (`model:xchg:module-map`) makes checkable rather than hopeful, and the pre-drawn split lines of (`rem:xchg:split-lines`) are why it holds: the description language knows the `Value` type and nothing else about the core.

## Implementation gate · `sec:xchg:implementation-gate`

**Gate (Implementation)** · `gate:xchg:implementation` The Decisions of this document fix the design contract. The implementation phase closes, and the audit phase opens, only when all of the following hold — the first three owed before the code they govern is written, not after:

- the workspace entry and the CI lane exist, with a named time budget (`req:xchg:timing`) recorded beside the lane;
- RFC 8949 Appendix A and RFC 8610 Appendix B are transcribed into `tests/` before the code they test, the 93-vector set already assembled (`tab:xchg:test-sizing`) transcribed first;
- every dependency version of (`tab:xchg:dependencies`) is re-verified against docs.rs at the moment implementation starts, rather than against this document;
- the guard duty (`req:xchg:regexp-guard`) is discharged: `regexml`'s runtime on pathological patterns is characterized and the finding recorded in the crate's documentation, with a match budget standing at the seam if the finding demands one;
- every citation in this document resolves — checked by the deployed linter in the repository gate.

**Amendment (Release support)** · `amend:xchg:pre-one-010` The implementation and source-interface choices of (`spec:xchg:design`) follow (`rule:compatibility:pre-one`). Its within-major acceptance laws remain unchanged; an implementation may drop support for an earlier assigned major without revising that theory (`conv:compatibility:interchange`).

**Amendment (API codec separation)** · `amend:xchg:api-codecs` The invocation messages of (`rec:api:decision`) use the bounded transport entry in pn-interchange under (`amend:interchange:api-messages`) and (`amend:api:shared-cbor`). The designed general CBOR profile of (`sig:xchg:cbor-serde-api`) implements that representation policy through the same grammar, scalar and bounds machinery as strict decoding; the facade retains API vocabulary, accumulated byte/item/depth/chunk limits, decoded-key duplicate refusal and current public outcomes. Signed integers, finite floats and null follow (`conv:api:scalars`); tags and unsupported values remain refused. General writer output uses definite preferred forms where counts are known, without assigning identity to message spelling. Recursive canonical mode remains mandatory for structural domain documents, and no transport decode or re-encoding establishes strict membership of original document bytes. Complete domain documents remain exact byte strings in views and messages. Existing generic Value transport adapters call the shared lower machinery rather than being replaced by unrestricted serde. This placement and derive profile are designed and unbuilt; (`ansatz:xchg:canonicalizing-decoder`) remains rejected. Removal of the secrecy-only commitment adapter follows (`amend:observe:secret-canonical-encoding`), preserving the shared lower machinery.

**Amendment (Adopted artifact entry)** · `amend:xchg:adopted-artifact-entry` Amends (`gate:xchg:implementation`) and (`dec:xchg:slice-sequencing`) for the wholly adopted implementation. The order of the four original slices and vector transcription and dependency verification before original implementation are properties of authoring history, not of the adopted artifact. That history is unavailable in this tree and on the implementation machine; it cannot be reconciled, and current green tests do not establish it. For entry into the first domain bite, those historical conditions are replaced by itemized present evidence: the retained RFC corpus and its stated transcription sources, reviewed current dependencies, the adoption audit and commissioning decisions with their limits, and current executable witnesses. The four-slice decomposition remains a useful separation of responsibilities; no claim is made about the order in which the adopted code was written. This changes the entry evidence, not canonical coding, acceptance, theory assignment or any within-major law. Independent review must judge the replacement evidence before admission.

**Table (Adopted artifact evidence submission)** · `tab:xchg:adopted-artifact-evidence` Reviewed and admitted under (`amend:xchg:implementation-entry-admission`). Source statements below are what the committed files attest; they do not establish a transcription date or a pre-implementation sequence independently.

| Item | Present evidence | Limit |
|---|---|---|
| RFC 8949 corpus | At pn-transport revision `5a063b7c1c248af6df0b4e36de07034f5cc05dec`, packages/interchange/tests/corpus/rfc8949-vectors.json identifies all 81 Appendix A rows, 30 derived section 4.2.1 rows and eight Appendix F rows; tests/vectors.rs checks the 119-row roster, exact canonical re-encoding and refusal predicates through pn-testkit. | The 81 Appendix A rows comprise 64 canonical cases and 17 refusals; (`amend:xchg:appendix-a-coverage`) accounts for every source example. Derived rows are repository-authored cases, not verbatim RFC vectors; source labels do not prove when transcription occurred. |
| RFC 8610 grammar | At pn-transport revision `5a063b7c1c248af6df0b4e36de07034f5cc05dec`, packages/cddl-serde/tests/corpus/rfc8610-abnf.txt names Appendix B Figure 13 and the RFC Editor text; its header states retrieval on 2026-08-21 and removal of page furniture. | A retained grammar reference, not an executable vector corpus or independently reconstructed authoring history. |
| RFC 8610 examples | The Appendix D prelude and compact and verbose Appendix H reputon files name their respective RFC sections and RFC Editor source in their headers; current CDDL corpus tests parse and check the retained examples. | Header provenance is available; no independent historical transcription log is available. |
| Dependencies | (`tab:xchg:entry-dependencies`) records the locked manifests and resolved features; (`tab:xchg:dependencies`) gives original rationale, (`amend:harness:dependency-review`) records development tools, and (`amend:observe:core-dependencies`) records tracing. regexml's reviewed fork provenance is retained by (`amend:xchg:nullable-counted-repetition`). | Current review does not establish dependency verification at implementation start; the original version table is historical, not the current lock. |
| Adoption decisions | (`rep:xchg:audit`) records specification, hostile-input and fidelity reviews; (`rec:xchg:commissioning`) records the accepted implementation and residual limits. Independent rounds 20 and 21 examine acceptance/adoption disclosures; round 25 checks preservation of all 93 vector predicates and all 23 property generators and their strength; round 35 accepts the foundation evidence. | These review scopes do not reconstruct the original author's history. Historical audit and fuzz campaigns are reported evidence, not rerun or relabelled as current executions. |
| Present witnesses | The pn-transport entry at revision `9a38f4143c5d9624a0a874ab1ebe54e224c15ed2` executes canonical and refusal vectors, the departed property sites with recorded seeds, CDDL corpus cases, public and integration cases, doctests and deterministic regexp/oracle guards, joined to that source. (`conv:xchg:metatheorems-as-tests`), (`strat:xchg:test-strategy`) and (`req:xchg:regexp-guard`) fix their purposes. | Passing finite witnesses is not a proof of every input or a substitute for independent admission. |

**Amendment (Itemized concept review)** · `amend:xchg:concept-review-submission` Records the independent interchange contract review admitted in round 36 against (`gate:xchg:concept-review`), (`spec:xchg:concept`) and (`spec:xchg:design`). The retained label names the former submission; the following judgments now record the review, including its consumer and trace corrections. (`amend:xchg:concept-entry-admission`) records its review-basis admission.

| Review item | Convention and present evidence | Reviewed judgment and premise |
|---|---|---|
| Purpose | (`formul:xchg:purpose`), (`req:interchange:fixed-once`), (`lang:interchange:data-language`); one Value model, canonical encoder, refusing decoder and structural registry. | Confirmed: one first-party Value model, canonical encoder, refusing decoder, envelope, label, version, registry, acceptance, CDDL and regexp seam implement the contract. No second production codec exists; ciborium reaches the lock only through the development dependency criterion. |
| Consumers | (`sig:xchg:consumers`), (`sig:design:records`), (`amend:interchange:bite-one-contract-map`). | Confirmed with correction: no production consumer exists and publish remains false. Consumers are the crate's tests, benches and fuzz targets and execwrap's observation comparison example through its pn-interchange development dependency. Bite 1 is proposed and unimplemented; external publication still needs namespace and registry allocation. |
| Completeness | R1–R12 in (`spec:xchg:concept`), APIs in (`spec:xchg:design`), current harness roster and (`tab:xchg:adopted-artifact-evidence`). | Confirmed complete: R1–R12 trace to record 008's language, grammar, version, satisfaction, fragment, inclusion, companion, assignment, permanence, acceptance and restraint statements; R11 traces to RFC 8610. Correcting the R9 and R10 trace, (`inv:interchange:patch-identity`) is structural: Coordinate has no patch and acceptance never reads it. (`law:interchange:major-boundary`) is governance, machine-checkable only through R7; (`amend:interchange:api-messages`) belongs to the API slice, and (`req:interchange:fixed-once`) has its own entry admission. |
| Discipline | (`req:xchg:workspace-discipline`), (`req:xchg:std-only`), (`req:xchg:determinism`), (`conv:xchg:refuse-never-repair`). | Confirmed: thiserror supplies the error surface, no graph dependency exists, regexp is confined to its seam, the root has no no_std attribute, and canonical constructors and refusal without repair make non-determinism unrepresentable. |
| Scope | (`conv:xchg:out-of-scope`), (`cav:interchange:governance-obligations`), (`rec:identity:decision`). | Confirmed: no transport, storage, signing, key handling, schema authoring or governance belongs to this crate. It has no digest; sha2 belongs to cli-common's observation store. Canonical naming is not content-derived application identity. |
| Verification frame | (`conv:xchg:metatheorems-as-tests`), (`strat:xchg:test-strategy`), (`rep:xchg:audit`), (`rec:xchg:commissioning`). | Confirmed as the frame: the RFC 8949 corpus, now 119 rows (86 canonical, 33 refusals) under (`amend:xchg:appendix-a-coverage`), RFC 8610 grammar and examples, seeded properties (23 counted in round 25), CDDL corpus, doctests and regexp/oracle guards. Historical audit and fuzz campaigns remain historical; finite cases claim no universal completeness. |

**Table (Entry dependency evidence)** · `tab:xchg:entry-dependencies` The existing rows retain the recorded locked metadata's versions, licences and workspace-resolved features. The serde_core row states the direct bridge request separately from feature unification; its protected package closures are the rows of ci/protected-packages under (`amend:decomposition:protected-package-resolution`), and the producer entry lints the interchange library alone, where serde_core resolves with no features. These rows are evidence of the built placements. The document evaluator, private bridge and envelope consumer have isolated runtime selections, and the affected fixture closures are recorded. The evaluator, its prepared controls, pattern execution and reservation boundary are extracted into pn-document. Assigned theories, registry, acceptance, namespace/version, open-companion conventions and the bounded staged reader are extracted into pn-envelope; pn-interchange re-exports their public types as the same-type facade. The public profiles have isolated serde-only, serde/alloc and serde/derive lint selections and profile tests in serde-only and serde/alloc/value/derive selections. The codec attribute has its build-host admission under (`dec:decomposition:document-crates`). The checked notation construction/text service retains its existing syntax/error selection. Execution of the one-case map document attribute and serde_derive through pn-document/derive is admitted by the build-host review below; the one-case envelope attribute execution has its admission beside that review. Registry packages retain their fetched manifests as the source of record; regexml is the exact Git fork of (`rule:vendor:regexml`) and pn-testkit is pinned first-party development support. The departed library checks now belong to pn-transport at exact revision `9a38f4143c5d9624a0a874ab1ebe54e224c15ed2`; the source entry retains the consumer and publication checks and the generated notice and licence and source checks of the selected graphs. Present artifact evidence does not establish the unavailable authoring-start check. Hash, the notation leaves, the evaluator and the envelope extraction are built, together with public CBOR profiles, omission, references and allocation drivers. The codec attribute and the one-case map document attribute are built; the one-case envelope attribute is built and its build-host execution admitted; broader cases remain designed. The unused private bridge, writer and reader, is retired; declared publication uses the shared public profile bridge with admitted reservations, and declared reading owns its validated-view traversal. Checked Rust schema values and the comment-preserving text pair are built. Named repository providers, instance-shape inference and naming composition remain designed; the built structural and one-case envelope declaration subsets are owned by (`rule:xchg:document-schema`). Each moved consumer has its own reviewed isolated selection; earlier table rows retain their original execution placement.

| Package | Version | Licence | Resolved features | Role |
|---|---|---|---|---|
| thiserror | 2.0.21 | MIT OR Apache-2.0 | default, std | Typed public error derivation; accepted under MIT. |
| regexml | 0.2.2 | Apache-2.0 OR MPL-2.0 | None | Exact Git XSD matcher fork, with MPL-2.0 notices at its root and reviewed provenance; one regexp seam. |
| tracing | 0.1.44 | MIT | attributes, default, std, tracing-attributes | Labelled nonbinding observation; no global subscriber installed by the library. |
| proptest | 1.12.0 | MIT OR Apache-2.0 | bit-set, default, fork, regex-syntax, rusty-fork, std, tempfile, timeout | Development-only property generation and replay; fork and timeout execution disabled by the harness; accepted under MIT. |
| criterion | 0.8.2 | Apache-2.0 OR MIT | None | Development-only measurement through the owned runner; accepted under MIT, with the dated source and feature review of (`amend:harness:dependency-review`). |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | default, raw_value, std | Development vector input and reporting; not an alternative interchange codec; accepted under MIT. |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | None for the isolated pn-cbor-serde/serde selection; alloc, result, std where unified | Raw slice bridge runtime evidence, accepted under MIT; the unused private bridge is retired. Codec and one-case map document private-wire consumers have the build-host admission below; one-case envelope private-wire execution is admitted by the build-host review below. |
| blake3 | 1.8.8 | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | Requested std only, no defaults; selected by consumer recipes | Existing optional-edge evidence under (`open:crypto:platform-hash-review`); pn-hash/blake3 has isolated evidence, pn-domain-types selects it as a normal edge, and other consumers retain their own edges and evidence, without changing private-mode holds. |
| pn-testkit | 0.1.0 | AGPL-3.0-only | None | Pinned pn-common development contract runner at `887b5d9d01ed853dc193c90a5214309453603b68`, excluded from every production graph. |

The serde_core 1.0.229 fetched archive matches the committed registry checksum and its 27 extracted files. Its two unsafe expressions convert initialized UTF-8 or ASCII prefixes to strings: the bounded formatting buffer preserves whole UTF-8 writes, and the IPv4 formatter emits only decimal digits and dots within its fixed buffer. Its build script generates a private export file in OUT_DIR and selects compiler and target cfgs; it has no build dependency, native compiler or network operation. The raw pn-cbor-serde/serde selection compiles the trait, serializer, deserializer, formatting and private support modules without serde_core's default std, result or alloc features, and selects neither the owned Value nor its tracing and error-derive edges; the build script still runs with OUT_DIR, CARGO_PKG_VERSION_PATCH, TARGET and RUSTC as inputs. These findings admit neither private upstream interfaces nor serde's default allocating collection readers. The bridge supplies its own bounded operations and refuses the formatting fallback even when another consumer enables std or alloc. The generated workspace notice credits the locked serde_core source and its accepted MIT selection; the upstream source retains both licence files. The dependency review on 2026-11-28 at 16:27 UTC found 1.0.229, published 2026-07-18, as the latest stable serde_core release and selected the caret requirement 1.0.229.

The build-host consumer review on 2026-11-30 selected the already locked syn 3.0.10, quote 1.0.47, proc-macro2 1.0.107, unicode-ident 1.0.27 and serde_derive 1.0.229 for pn-document-derive and its serde-derived tests. Their fetched manifests record MIT OR Apache-2.0, except unicode-ident's additional Unicode-3.0 licence; the generated workspace notice credits their verified sources and accepted licences. Syn and serde_derive have no build script. Quote probes RUSTC version for diagnostic cfgs. Proc-macro2 compiles bundled Rust probe files in OUT_DIR, removes the probe directory and prints Cargo cfg instructions. The serde and serde_core scripts write private re-export modules into OUT_DIR and probe compiler and target cfgs. Syn's unsafe code implements token-buffer cursor traversal; proc-macro2's unsafe code implements fallback token ownership and literal construction; unicode-ident indexes static Unicode tables after computing bounded offsets. These already reviewed host crates enter no shipped runtime through the optional derive feature. The isolated pn-document-derive selection requests syn's full and visit features, quote's default proc-macro feature, and proc-macro2's span-locations and proc-macro features; the serde/derive test selection additionally runs serde_derive. No first-party build script is introduced. This admission additionally covers execution of pn-document-derive’s document attribute for the one-case map subset and serde_derive’s Serialize expansion on its generated private wire through the production pn-document/derive feature; the envelope attribute has its separate admission in the next paragraph. The document attribute consumes Rust item and attribute tokens, parses them with the locked syn 3.0.10, and emits Rust tokens and compile diagnostics through quote 1.0.47 and proc-macro2 1.0.107; it reads no schema file, environment, database or network and writes no file. The emitted provider path is executed only by debug evidence or an explicit publication tool, never by macro expansion. The expansion invokes serde_derive 1.0.229 to generate the wire traversal; serde and serde_core remain at 1.0.229, with unicode-ident 1.0.27 in the host closure and exact archive checksums retained in Cargo.lock. The host scripts, inputs, outputs, unsafe-source review and licence evidence stated above continue to apply. The attribute adds no host execution beyond token expansion and those reviewed dependency scripts. Review of the declaration parser and its separate descriptor, construction, reading and publication emitters, compile-fail controls, debug declaration controls and release compilation establish this consumer admission; their entry must pass before its built status is claimed. This admits private serde traversal in production declarations, not unrestricted deserialization or a second canonical grammar.

The pn-envelope/derive selection forwards pn-document/derive and executes the same locked pn-document-derive and serde_derive host closure for its one-case body-at-key-two declaration. The envelope attribute reads only Rust item and attribute tokens, parses them with the already admitted syn 3.0.10 and emits Rust tokens and diagnostics with quote 1.0.47 and proc-macro2 1.0.107. It reads no schema file, host configuration, network or registry at expansion, writes no file and adds no first-party build script. Its generated schema and held-assignment paths are debug-only operands; the release fixture compiles without their definitions. The generated private wire uses the already admitted serde_derive 1.0.229; its runtime codec is the existing pn-cbor-serde profile bridge. The host scripts, unsafe sites, licences and locked checksums of the preceding review are unchanged, and the optional macro code enters no shipped runtime. This admission covers only the one-case key-zero/key-one/key-two envelope attribute and does not admit multiple-case selection, rows or a family name. The pn-transport entry at revision `9a38f4143c5d9624a0a874ab1ebe54e224c15ed2` runs the derive lint, debug declaration tests and release-only declaration test as execution witnesses for this consumer.

The dependency review renewed on 2026-11-28 at 22:10 UTC found blake3 1.8.8 as the latest non-yanked stable release. Its archive declares edition 2024 and no minimum Rust version. Relative to 1.8.7 it aligns internal block buffers, changes hexadecimal conversion and its invalid-character diagnostic, fixes the zero-block branch of the Unix AVX-512 extended-output routine, and changes constant_time_eq from the 0.4 line to 0.6.2. The admitted selection retains compatible locked arrayvec, cfg-if, cpufeatures, cc, find-msvc-tools, shlex and rustversion versions; constant_time_eq adds a compiler-detection build script using rustversion. In the selected closure, arrayvec's inline bounded buffer uses raw writes behind its capacity checks; cpufeatures issues CPUID and XGETBV under architecture and register checks; constant_time_eq carries inline assembly; shlex converts unchecked UTF-8 only after its UTF-8-preserving parser; find-msvc-tools' Windows interfaces are compiled out on this target; and cc and rustversion run on the build host only. The bounded advisory search at RustSec head 3eebb903ba6c43f60c57dc0e15fa61eef06231d1 found only the shlex quotation advisory, whose patched range includes the selected shlex 2.0.1. That search is not independent cryptanalytic review. The BLAKE3 build script probes the native compiler and, on x86_64 Linux with the expected compiler support, assembles SSE2, SSE4.1, AVX2 and AVX-512 implementations; CPU detection chooses an available implementation at run time. pure is a testing switch that retains Rust intrinsics and transitive unsafe code. The reviewed selection does not enable it. Cargo.lock owns registry archive checksums; the generated workspace dependency notice and offline licence/source checks own their attribution, while the re-resolved consumer protected selections, native-path witness and producer library lints with and without naming complete this dependency admission. They establish neither confirmation against the specification nor independent cryptographic assurance; those remain held under (`open:crypto:platform-hash-review`).

**Amendment (Appendix A coverage)** · `amend:xchg:appendix-a-coverage` Explains (`tab:xchg:test-sizing`) for (`tab:xchg:adopted-artifact-evidence`): RFC 8949 Appendix A contains 81 examples, counted from its source text with wrapped table cells joined into one example. Every example is retained once in the corpus, with its exact encoded bytes: 64 canonical rows and 17 refusals under (`lang:interchange:data-language`) and (`conv:xchg:refuse-never-repair`). This source count replaces the approximate totals and the unsettled indefinite-length count; no Appendix A row remains owed. The corpus has 119 rows in total, 86 canonical and 33 refusals, including the unchanged 30 derived rows and eight Appendix F rows. Each transcribed row cites RFC 8949 Appendix A; the RFC itself is not reproduced. No errata text is part of this evidence. Byte-level admission of tags is distinct from explicit theory provision under (`inv:interchange:restraint`). The roster witness checks counts and uniqueness, and the row witnesses require exact canonical re-encoding or refusal, without repair.

| Appendix A class | Source rows | Canonical | Refusals | Source-backed additions |
|---|---:|---:|---:|---|
| Integers | 16 | 16 | 0 | 10: 1, 10, 25, 100, 1000, 1000000, 1000000000000, −10, −100, −1000 |
| Bignums, as tagged byte strings | 2 | 2 | 0 | Both examples; neither requires an out-of-range Value integer |
| Other tagged examples | 6 | 6 | 0 | All six, including their admitted content |
| Floating-point examples | 22 | 16 | 6 | None; six non-shortest infinity and NaN encodings refuse |
| Simple values | 6 | 6 | 0 | None |
| Definite byte strings | 2 | 2 | 0 | None |
| Definite text strings | 7 | 7 | 0 | None |
| Definite arrays | 5 | 5 | 0 | One: ["a", {"b": "c"}] |
| Definite maps | 4 | 4 | 0 | None |
| Indefinite-length forms, including nested forms | 11 | 0 | 11 | Seven added to the four retained refusals |
| Total | 81 | 64 | 17 | 26 additions: 19 canonical and seven refusals |

**Amendment (Current artifact execution evidence)** · `amend:xchg:entry-executed-evidence` For (`gate:xchg:implementation`), the obligation register attaches the retained vector roster and canonical and refusal row claims under the present-artifact premises of (`amend:xchg:adopted-artifact-entry`) and coverage limits of (`amend:xchg:appendix-a-coverage`). Their checked evidence paragraph is the Current artifact execution evidence entry in packages/execwrap/README.md, the foundation evidence register for this entry, since execwrap has declared INTERCHANGE reach while PEERNETWORK prose cannot import package claims; interchange's own scoped admissions are in pn-transport's packages/interchange/README.md at revision `9a38f4143c5d9624a0a874ab1ebe54e224c15ed2`. No package source, test or corpus changes for this hosting. The current-source join proves the 119-row roster and its predicates, not unavailable authoring history; dependency and adoption evidence remain (`tab:xchg:adopted-artifact-evidence`) and (`tab:xchg:entry-dependencies`).

**Amendment (Implementation entry admission)** · `amend:xchg:implementation-entry-admission` The Interchange implementer and contract reviewer own (`gate:xchg:implementation`); the implementer submitted its evidence and the independent interchange contract reviewer admitted it in review round 36. The evidence kind is an amended entry condition with present artifact evidence: vectors whose files state their sources, with source-counted coverage under (`amend:xchg:appendix-a-coverage`), locked dependency review, adoption decisions and current witnesses, located in (`amend:xchg:adopted-artifact-entry`), (`tab:xchg:adopted-artifact-evidence`), (`tab:xchg:entry-dependencies`) and (`amend:xchg:entry-executed-evidence`). Condition C4 is met by (`amend:xchg:appendix-a-coverage`), accounting for every Appendix A example and its disposition. Current scoped-passed witness support is additionally required by the executed basis; no authoring sequence is inferred.

**Amendment (Slice sequencing entry admission)** · `amend:xchg:sequence-entry-admission` The Interchange contract reviewer admitted (`dec:xchg:slice-sequencing`) in independent review round 36. The evidence kind is an explicit amendment of the historical ordering condition, judged on its merits, with the present four-module separation: (`amend:xchg:adopted-artifact-entry`). The retained responsibilities are value/encode/decode; label/version/envelope; CDDL/regexp; and registry/accept. No original authoring order is claimed. This review-basis admission is recorded separately from executable artifact support and needs no invented test witness.

**Verification (Bounded transport reader)** · `verif:xchg:bounded-transport` The strict entry points select the strict policy of the shared iterative walk; the transport entry selects the API vocabulary and explicit caller ceilings under (`rule:api:message-decoding`). Limits bound received bytes, cumulative decoder buffer allocation requests, value and chunk heads, value/chunk depth, active container/chunk nesting and deterministic work. Work charges heads, inspected or copied payload bytes, existing slots copied during buffer growth, and text-key comparison and insertion; empty chunks are valid and still consume heads and work. Reservations are checked and counted at the actual decoder reservation boundary before the request; allocator metadata, observation subscribers and later consumer operations are outside that counter. Transferring completed decoder buffers into typed values does not invoke the general sorting or collecting constructors. The decoder rejects malformed chunks, including indefinite chunks inside chunked strings, and preserves original embedded document bytes under (`inv:api:document-bytes`). The obligation declares no witnessed paper labels because these are repository transport-adoption rules, not paper statements.
