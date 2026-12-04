"""Reproduce the wallet's admitted pins for the authentication edge; no duplicate pins."""
import re
import wallet_crypto
import wallet_boundary

BACKEND = 'packages/act-authentication/src/verification/backend.rs'
EXAMPLE = 'packages/act-authentication/examples/common_approval_fixtures.rs'
TWEAK_EXAMPLE = 'packages/act-authentication/examples/key_tweak_fixtures.rs'
ITEMS = {
    'secp256k1_zkp::XOnlyPublicKey',
    'secp256k1_zkp::XOnlyPublicKey::from_slice',
    'secp256k1_zkp::schnorr::Signature::from_slice',
    'secp256k1_zkp::Message::from_digest',
    'secp256k1_zkp::Secp256k1::preallocated_verification_only',
    'secp256k1_zkp::ffi::types::AlignedType::zeroed',
}

EXAMPLE_IMPORT = (
    'use secp256k1_zkp::{Keypair, Message, Secp256k1, XOnlyPublicKey, '
    'ffi::types::AlignedType, schnorr::Signature};'
)
EXAMPLE_CALLS = {
    'AlignedType::zeroed', 'Keypair::from_seckey_slice', 'Message::from_digest',
    'Secp256k1::preallocate_signing_size', 'Secp256k1::preallocated_signing_only',
    'Secp256k1::preallocated_verification_only', 'Signature::from_slice',
    'XOnlyPublicKey::from_keypair', 'XOnlyPublicKey::from_slice',
}
EXAMPLE_METHODS = {
    'and_then', 'as_bytes', 'as_slice', 'as_chunks', 'collect', 'enumerate',
    'find', 'first', 'get', 'into', 'iter', 'join', 'label', 'len', 'lines', 'map_err',
    'ok_or', 'push', 'resize', 'seeded_randomize', 'serialize',
    'try_sign_schnorr_with_aux_rand', 'skip', 'split', 'take', 'to_string',
    'trim_end_matches', 'try_reserve_exact', 'verify_schnorr',
}

TWEAK_IMPORT = ('use secp256k1_zkp::{Keypair, Message, Scalar, Secp256k1, '
                'XOnlyPublicKey, ffi::types::AlignedType, schnorr::Signature};')
TWEAK_CALLS = {
    'AlignedType::zeroed', 'Keypair::from_seckey_slice', 'Message::from_digest',
    'Scalar::from_be_bytes', 'Secp256k1::preallocate_size', 'Secp256k1::preallocated_new',
    'Signature::from_slice', 'XOnlyPublicKey::from_keypair',
}
TWEAK_METHODS = {
    'add_xonly_tweak', 'as_array', 'as_bytes', 'as_chunks', 'as_slice', 'enumerate',
    'expect', 'extend_from_slice', 'find', 'finish', 'into', 'iter', 'len', 'map_err',
    'lock', 'ok_or', 'push', 'resize', 'seeded_randomize', 'serialize', 'try_sign_schnorr_with_aux_rand',
    'skip', 'to_lowercase', 'try_reserve_exact', 'verify_schnorr', 'write',
}

TWEAK_BACKEND_PATHS = {
    'secp256k1_zkp::Scalar', 'secp256k1_zkp::Scalar::from_be_bytes',
    'secp256k1_zkp::Secp256k1::preallocated_verification_only',
    'secp256k1_zkp::ffi::types::AlignedType::zeroed',
    *(f'secp256k1_zkp::UpstreamError::{name}' for name in (
        'IncorrectSignature', 'InvalidEllSwift', 'InvalidMessage', 'InvalidParityValue',
        'InvalidPublicKey', 'InvalidPublicKeySum', 'InvalidRecoveryId', 'InvalidSecretKey',
        'InvalidSharedSecret', 'InvalidSignature', 'InvalidTweak', 'NotEnoughMemory')),
}


def check_tweak_example(source):
    """The second fixture target has one exact public-signing operand surface."""
    code = wallet_boundary.rust_mask(source)
    if source.count(TWEAK_IMPORT) != 1 or len(re.findall(r'\buse\s+secp256k1_zkp\b', code)) != 1:
        raise ValueError('key tweak fixture binding import differs')
    if re.search(r'\b(?:pub|unsafe|extern|macro_rules|SECP256K1|type|pn_act_authentication)\b|\bcrate::', code):
        raise ValueError('key tweak fixture has public or unadmitted escape')
    if re.search(r'\b(?:include\s*!|#\s*\[\s*path\s*=)', code):
        raise ValueError('key tweak fixture includes another source')
    calls = set(re.findall(r'\b(?:Keypair|Message|Scalar|Secp256k1|XOnlyPublicKey|AlignedType|Signature)::[A-Za-z_]\w*', code))
    methods = set(re.findall(r'\.([A-Za-z_]\w*)(?:\s*::<[^>]+>)?\s*\(', code))
    if calls != TWEAK_CALLS or methods != TWEAK_METHODS:
        raise ValueError('key tweak fixture binding calls differ')
    for method in ('add_xonly_tweak', 'seeded_randomize', 'try_sign_schnorr_with_aux_rand', 'verify_schnorr'):
        if len(re.findall(r'\.' + method + r'\s*\(', code)) != 1:
            raise ValueError('key tweak fixture binding count differs')
    if len(re.findall(r'\bstd::env::args\s*\(', code)) != 1:
        raise ValueError('key tweak fixture accepts another input route')


def check_tweak_backend(code):
    """Keep the new public scalar and addition in the sole opaque binding boundary."""
    if re.search(r'\b(?:use|extern|unsafe|macro_rules|impl|static|SecretKey|Keypair)\b|\bas\b', code):
        raise ValueError('key tweak backend has unadmitted escape')
    paths = set(re.findall(r'\bsecp256k1_zkp::[A-Za-z0-9_:]+', code))
    if paths != TWEAK_BACKEND_PATHS:
        raise ValueError('key tweak backend native paths differ')
    methods = re.findall(r'\.([a-zA-Z_]\w*)\s*\(', code)
    if sorted(methods) != sorted(['map', 'map_err', 'map_err', 'map_err', 'add_tweak', 'serialize']):
        raise ValueError('key tweak backend methods differ')
    if code.count('pub(crate) fn admit_tweak(') != 1 or code.count('pub(crate) fn add_tweak(') != 1:
        raise ValueError('key tweak backend operations differ')
    if 'pub(crate) struct PublicTweak(secp256k1_zkp::Scalar);' not in code:
        raise ValueError('key tweak scalar carrier must remain opaque')
    if 'let mut storage = [secp256k1_zkp::ffi::types::AlignedType::zeroed(); 64];' not in code:
        raise ValueError('key tweak context storage differs')


def check_example(source):
    """One private fixture target with its exact safe signing and checking surface."""
    code = wallet_boundary.rust_mask(source)
    if (source.count(EXAMPLE_IMPORT) != 1 or len(re.findall(r'\bsecp256k1_zkp::', code)) != 1
            or len(re.findall(r'\buse\s+secp256k1_zkp\b', code)) != 1):
        raise ValueError('authentication fixture binding import differs')
    if re.search(r'\b(?:pub|unsafe|extern|macro_rules|SECP256K1|type|pn_act_authentication)\b|\bcrate::', code):
        raise ValueError('authentication fixture has public or unadmitted escape')
    if re.search(r'\b(?:Keypair|Message|XOnlyPublicKey|Secp256k1|AlignedType|Signature)::\s*<|<[^;\n{}]*>\s*::', code):
        raise ValueError('authentication fixture has unadmitted qualified call')
    if re.search(r'\b(?:include\s*!|#\s*\[\s*path\s*=)', code):
        raise ValueError('authentication fixture includes another source')
    calls = set(re.findall(r'\b(?:Keypair|Message|XOnlyPublicKey|Secp256k1|AlignedType|Signature)::[A-Za-z_]\w*', code))
    methods = set(re.findall(r'\.([A-Za-z_]\w*)(?:\s*::<[^>]+>)?\s*\(', code))
    if calls != EXAMPLE_CALLS or methods != EXAMPLE_METHODS:
        raise ValueError('authentication fixture binding calls differ')
    for method in ('seeded_randomize', 'try_sign_schnorr_with_aux_rand', 'verify_schnorr'):
        if len(re.findall(r'\.'+method+r'\s*\(', code)) != 1:
            raise ValueError('authentication fixture binding count differs')


def check_sources(sources):
    """One explicit backend; no aliases, re-exports, global context or other operations."""
    found = set()
    for name, source in sources.items():
        code = wallet_boundary.rust_mask(source)
        if name == EXAMPLE:
            check_example(source)
            continue
        if name == TWEAK_EXAMPLE:
            check_tweak_example(source)
            continue
        if name != BACKEND:
            if re.search(r'\b(?:secp256k1\w*|elements|bitcoin)::', code):
                raise ValueError('authentication binding outside backend')
            continue
        marker = 'pub(crate) struct PublicTweak'
        if code.count(marker) != 1:
            raise ValueError('key tweak backend boundary missing or duplicated')
        code, tweak_code = code.split(marker, 1)
        check_tweak_backend(marker + tweak_code)
        if re.search(r'\b(?:use|extern|unsafe|macro_rules)\b|\bas\b', code):
            raise ValueError('authentication backend alias or escape')
        if re.search(r'\bimpl\b', code):
            raise ValueError('authentication backend impl block')
        if re.search(r'\b\w+\s*!\s*[({\[]', code):
            raise ValueError('authentication backend macro invocation')
        if re.search(r'==|!=|<=|>=|\.\s*0\s*\)*\s*[<>]|[<>]\s*\(*\s*&?\s*\w+\s*\.\s*0', code):
            raise ValueError('authentication backend comparison operator')
        if re.search(r'>\s*::', code):
            raise ValueError('authentication qualified type call')
        calls = {re.sub(r'\s+', '', call) for call in
                 re.findall(r'\b(?:[A-Za-z_]\w*\s*::\s*)+[A-Za-z_]\w*\s*(?=\()', code)}
        # Attribute instrumentation and test-only stage witnesses are not binding calls.
        if calls - ITEMS - {'super::tests::visit', 'super::tests::context_unavailable', 'tracing::instrument'}:
            raise ValueError('authentication unlisted qualified call')
        if re.search(r'::\s*<', code):
            raise ValueError('authentication turbofish call')
        paths = set(re.findall(r'\bsecp256k1_zkp::[A-Za-z0-9_:]+', code))
        if paths != ITEMS:
            raise ValueError('authentication admitted binding items differ')
        methods = re.findall(r'\.([a-zA-Z_]\w*)\s*\(', code)
        if sorted(methods) != ['map', 'map_err', 'map_err', 'map_err', 'map_err', 'verify_schnorr']:
            raise ValueError('authentication backend method set differs')
        if re.search(r'\b(?:SECP256K1|secp256k1_sys|secp256k1_zkp_sys)\b', code):
            raise ValueError('authentication unadmitted native path')
        if re.findall(r'#[\s]*\[derive\(([^)]*)\)\]', code) != ['Clone, Copy, Debug']:
            raise ValueError('authentication backend derived operation differs')
        if 'struct Key(secp256k1_zkp::XOnlyPublicKey);' not in code:
            raise ValueError('authentication backend key must remain opaque')
        found = paths
    if found != ITEMS:
        raise ValueError('authentication backend missing')


def check_tweak_controls(root):
    """Witness refusal of three escapes by the same admission checks."""
    backend = (root/BACKEND).read_text()
    example = (root/TWEAK_EXAMPLE).read_text()
    cases = (
        lambda: check_sources({BACKEND: backend.replace('pub(crate) fn admit_tweak(',
            'fn escaped() { secp256k1_zkp::SecretKey::from_slice(&[0; 32]); }\npub(crate) fn admit_tweak(', 1)}),
        lambda: check_tweak_example(example.replace('fn hex(', 'pub fn hex(', 1)),
        lambda: wallet_boundary.check_fixture_inclusion(root/'packages/act-authentication/src/lib.rs',
            '#[path = "../examples/key_tweak_fixtures.rs"] mod escaped;', root),
    )
    for case in cases:
        try:
            case()
        except ValueError:
            continue
        raise ValueError('key tweak escape control was accepted')


def check_artifacts(root, version, commit):
    """Bind this package's actual sys artifacts to the existing wallet records."""
    artifacts = wallet_crypto.build_artifacts(root, 'pn-act-authentication')
    for name, spec in wallet_crypto.SNAPSHOTS.items():
        entry = artifacts[name]
        if entry['version'] != spec['version']:
            raise ValueError('authentication artifact version differs')
        wallet_crypto.check_provenance(name, (entry['manifest']/'depend/secp256k1-HEAD-revision.txt').read_text())
        wallet_crypto.check_modules(name, wallet_crypto.archive_symbols((entry['out_dir']/spec['library']).read_bytes()))
        wallet_crypto.check_compiler(name, entry['rlib'].read_bytes(), version, commit)
