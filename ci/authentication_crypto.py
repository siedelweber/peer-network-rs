"""Reproduce the wallet's admitted pins for the authentication edge; no duplicate pins."""
import re
import wallet_crypto
import wallet_boundary

BACKEND = 'packages/act-authentication/src/verification/backend.rs'
EXAMPLE = 'packages/act-authentication/examples/common_approval_fixtures.rs'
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
    'sign_schnorr_with_aux_rand', 'skip', 'split', 'take', 'to_string',
    'trim_end_matches', 'try_reserve_exact', 'verify_schnorr',
}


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
    for method in ('seeded_randomize', 'sign_schnorr_with_aux_rand', 'verify_schnorr'):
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
        if name != BACKEND:
            if re.search(r'\b(?:secp256k1\w*|elements|bitcoin)::', code):
                raise ValueError('authentication binding outside backend')
            continue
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
