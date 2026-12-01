# Codec attribute · `guide:docderive:overview`

pn-document-derive supplies the codec profile attribute re-exported by pn-cbor-serde under (`[PEERNETWORK-sig:xchg:cbor-serde-api]`). It emits immutable profile metadata and private field adapters beside serde's own derives, with no runtime document, namespace or hashing dependency.

The attribute is build-host execution under (`[PEERNETWORK-dec:decomposition:document-crates]`); its admission is distinct from serde_core's runtime review. Its expansion names pn-cbor-serde paths and introduces no unsafe code. The document attribute is re-exported by pn-document for the one-case declaration route; it emits a private serde-derived wire and its profile from one descriptor. The codec attribute retains its independent contract. Further declaration status is stated under (`[PEERNETWORK-rule:xchg:document-schema]`).

**Expansion.**

The examples below abridge the emitted tokens: generated paths begin with `::`, child helpers carry `#[doc(hidden)]`, tuple child helpers are cast to `ChildProfile`, and the associated const wraps its match in a block with a comment. Put `#[cbor]` last among attribute macros before serde's derives, so a later macro cannot change the item after its profile is computed.

The attribute leaves serde's `Serialize` and `Deserialize` derives on the original item. For a map struct with `#[field(key = 1)] value: u8`, it removes that field attribute and adds the following metadata beside the unchanged struct:

```rust
impl Item {
    fn __cbor_child_s_0() -> pn_cbor_serde::Profile {
        <u8 as pn_cbor_serde::CodecProfile>::PROFILE
    }
}
impl pn_cbor_serde::CodecProfile for Item {
    const PROFILE: pn_cbor_serde::Profile = match pn_cbor_serde::Profile::declared(
        pn_cbor_serde::Mode::Canonical,
        pn_cbor_serde::Repr::Map,
        pn_cbor_serde::NonePolicy::Explicit,
        &pn_cbor_serde::Layout::Struct(&[
            pn_cbor_serde::Member::new("value", pn_cbor_serde::Key::Unsigned(1), Self::__cbor_child_s_0),
        ]),
    ) {
        Some(profile) => profile,
        None => panic!("cbor attribute produced an inconsistent layout"),
    };
}
```

For an enum `Choice { Empty, One(u8) }`, the attribute leaves the variants unchanged and adds this metadata. Each variant's child helper has its own name:

```rust
impl Choice {
    fn __cbor_child_v1_0() -> pn_cbor_serde::Profile {
        <u8 as pn_cbor_serde::CodecProfile>::PROFILE
    }
}
impl pn_cbor_serde::CodecProfile for Choice {
    const PROFILE: pn_cbor_serde::Profile = match pn_cbor_serde::Profile::declared(
        pn_cbor_serde::Mode::Canonical,
        pn_cbor_serde::Repr::Array,
        pn_cbor_serde::NonePolicy::Explicit,
        &pn_cbor_serde::Layout::Enum(&[
            pn_cbor_serde::Variant::new("Empty", 0, &pn_cbor_serde::Layout::Unit),
            pn_cbor_serde::Variant::new("One", 1, &pn_cbor_serde::Layout::Newtype(Self::__cbor_child_v1_0)),
        ]),
    ) {
        Some(profile) => profile,
        None => panic!("cbor attribute produced an inconsistent layout"),
    };
}
```

For `Outer { inner: Inner }`, the generated child helper returns `Inner::PROFILE` through the trait. The writer and reader then use that nested descriptor while serde's derive supplies the field events:

```rust
impl Outer {
    fn __cbor_child_s_0() -> pn_cbor_serde::Profile {
        <Inner as pn_cbor_serde::CodecProfile>::PROFILE
    }
}
impl pn_cbor_serde::CodecProfile for Outer {
    const PROFILE: pn_cbor_serde::Profile = match pn_cbor_serde::Profile::declared(
        pn_cbor_serde::Mode::Canonical,
        pn_cbor_serde::Repr::Map,
        pn_cbor_serde::NonePolicy::Explicit,
        &pn_cbor_serde::Layout::Struct(&[
            pn_cbor_serde::Member::new("inner", pn_cbor_serde::Key::Unsigned(1), Self::__cbor_child_s_0),
        ]),
    ) {
        Some(profile) => profile,
        None => panic!("cbor attribute produced an inconsistent layout"),
    };
}
```

The `panic!` arms are evaluated only as constants and become compile errors for inconsistent metadata. A generic implementation may remain unevaluated until a concrete use selects it; no running program reaches these arms.
