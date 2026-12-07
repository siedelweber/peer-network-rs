"""Bind the codec's resolved packages, bundled C modules, C provenance and compiler to their reviewed records."""
import json
from pathlib import Path
import re
import subprocess
import tomllib
import hashlib
import os


def artifact_package(message):
    """Cargo targets name path and registry artifacts without parsing source-ID syntax."""
    identifier = message.get('package_id', '')
    suffix = identifier.rsplit('#', 1)[-1]
    if '@' in suffix:
        return tuple(suffix.rsplit('@', 1))
    if identifier.startswith('path+') and '#' in identifier:
        return identifier.split('#', 1)[0].rstrip('/').rsplit('/', 1)[-1], suffix
    return None, None

# Pinned Git C snapshots as record 023 states them. Each module is witnessed by
# one exported function of its public header, found in the built archive's
# symbol index; a module outside the reviewed set must leave no symbol.
SNAPSHOTS = {
    'secp256k1-sys': dict(
        version='0.14.1',
        revision='6e2c8bc4ecdc6e71dbe7a368f360d8d453ce435d',
        library='libsecp256k1.a',
        prefix='rustsecp256k1_v0_14_',
        enabled={'ECDH': 'ecdh', 'SCHNORRSIG': 'schnorrsig_sign32', 'EXTRAKEYS': 'xonly_pubkey_parse',
                 'ELLSWIFT': 'ellswift_encode', 'MUSIG': 'musig_nonce_gen'},
        absent={'RECOVERY': 'ecdsa_recover'},
        families={'context', 'ec', 'ecdh', 'ecdsa', 'ecmult', 'ellswift', 'keypair', 'musig', 'nonce', 'pre', 'schnorrsig',
                  'selftest', 'tagged', 'xonly'},
    ),
    'secp256k1-zkp-sys': dict(
        version='0.11.0',
        revision='10366dbbbfeb11457f2aae3b23e154ab7d6a1fe4',
        library='libsecp256k1zkp.a',
        prefix='rustsecp256k1zkp_v0_11_0_',
        enabled={'SURJECTIONPROOF': 'surjectionproof_parse', 'GENERATOR': 'generator_parse',
                 'RANGEPROOF': 'rangeproof_info', 'ECDSA_ADAPTOR': 'ecdsa_adaptor_encrypt',
                 'WHITELIST': 'whitelist_sign'},
        absent={'RECOVERY': 'ecdsa_recover', 'MUSIG': 'musig_nonce_gen', 'ECDSA_S2C': 'ecdsa_s2c_sign',
                'SCHNORRSIG': 'schnorrsig_sign32', 'ECDH': 'ecdh'},
        families={'context', 'ec', 'ecdsa', 'ecmult', 'generator', 'nonce', 'pedersen', 'pre', 'rangeproof', 'selftest',
                  'surjectionproof', 'tagged', 'whitelist'},
    ),
}


def archive_symbols(data):
    """Global symbols from a System V archive's symbol index."""
    if data[:8] != b'!<arch>\n':
        raise ValueError('codec archive is not a static library')
    offset = 8
    while offset + 60 <= len(data):
        header = data[offset:offset + 60]
        name, size = header[:16].strip(), int(header[48:58])
        body = data[offset + 60:offset + 60 + size]
        if name in (b'/', b'/SYM64/'):
            width = 8 if name == b'/SYM64/' else 4
            count = int.from_bytes(body[:width], 'big')
            return set(part.decode() for part in body[width * (count + 1):].split(b'\0')[:count])
        offset += 60 + size + (size & 1)
    raise ValueError('codec archive has no symbol index')


def check_modules(package, symbols):
    spec = SNAPSHOTS[package]
    missing = sorted(module for module, name in spec['enabled'].items() if spec['prefix'] + name not in symbols)
    extra = sorted(module for module, name in spec['absent'].items() if spec['prefix'] + name in symbols)
    # Exported names group by module family; any family outside the review is an unreviewed module.
    families = {name[len(spec['prefix']):].split('_')[0] for name in symbols if name.startswith(spec['prefix'])}
    if missing or extra or families != spec['families']:
        raise ValueError(f'codec C modules differ: {package} missing={missing} unreviewed={extra} '
                         f'families={sorted(families ^ spec["families"])}')


def reviewed_compiler(root):
    """The declared compiler channel; recorded commits describe earlier runs, not later selections."""
    row = next(row for row in tomllib.loads((root/'docs/inputs/build-policy.toml').read_text())['rows']
               if row.get('name') == 'workspace')
    return row['channel']


def check_channel(channel, pinned):
    if channel != pinned:
        raise ValueError('workspace compiler differs from the declared channel')


def answering_commit(verbose):
    """Identify the answering compiler whose libraries this invocation inspects."""
    fields = dict(line.split(': ', 1) for line in verbose.splitlines() if ': ' in line)
    commit = fields.get('commit-hash', '')
    if not re.fullmatch(r'[0-9a-f]{40}', commit):
        raise ValueError('answering compiler has no full commit identity')
    return commit


def check_provenance(package, revision_file):
    revisions = re.findall(r'^[0-9a-f]{40}$', revision_file, re.M)
    if revisions != [SNAPSHOTS[package]['revision']]:
        raise ValueError(f'codec C provenance differs: {package} {revisions}')


def check_compiler(package, rlib, version, commit):
    """The library embeds exactly one compiler identity: the answering one."""
    found = set(re.findall(rb'rustc [0-9][^\s()]* \(([0-9a-f]{7,40}) [0-9]{4}-[0-9]{2}-[0-9]{2}\)', rlib))
    if (not version.startswith('rustc ') or version.encode() not in rlib or len(found) != 1
            or not commit.startswith(found.pop().decode())):
        raise ValueError(f'codec built by another compiler: {package}')


def check_checksums(lock, rows, tree, root=None):
    """Bind registry archives and the pinned Git codec sources in the wallet closure."""
    reviewed = {}
    for row in rows:
        key = (row['name'], row['version'])
        if row.get('checksum') and reviewed.setdefault(key, row['checksum']) != row['checksum']:
            raise ValueError('reviewed archive checksums disagree: ' + ' '.join(key))
    locked = {(p['name'], p['version']): p for p in lock['package']}
    git_names = {'bitcoin', 'bitcoin_hashes', 'elements', 'secp256k1', 'secp256k1-sys',
                 'secp256k1-zkp', 'secp256k1-zkp-sys'}
    patches = tomllib.loads((root / 'Cargo.toml').read_text())['patch']['crates-io']
    for key in sorted(tree):
        package = locked.get(key)
        if package is None:
            raise ValueError('codec closure missing from lock: ' + ' '.join(key))
        source = package.get('source', '')
        if key[0] in git_names:
            patch = patches[key[0]]
            expected = f"git+{patch['git']}?rev={patch['rev']}#{patch['rev']}"
            if source != expected:
                raise ValueError('codec Git source is not pinned: ' + ' '.join(key))
            continue
        if 'checksum' not in package:
            continue
        if reviewed.get(key) != package['checksum']:
            raise ValueError('codec archive checksum differs from review: ' + ' '.join(key))


def check_record(record):
    """The record states the revisions, modules and compiler selection this check enforces."""
    for package, spec in SNAPSHOTS.items():
        for value in [spec['revision'], *spec['enabled']]:
            if value not in record:
                raise ValueError(f'codec record omits {package} {value}')
    if 'dec:toolchain:compiler' not in record:
        raise ValueError('codec record omits the compiler selection')


def check_native_cleanup(root, source_root):
    """Compare the pinned sys crate with its upstream head."""
    location = 'https://github.com/siedelweber/rust-secp256k1'
    revision = 'bb5d882fef10d460e39992e5351e5b5095e5b429'
    upstream = '56efc3b23a5ac3d7cc6b05a9e50648eca955c0a2'
    base = Path(os.environ['PN_INSTALLATION_GIT_OBJECTS'])
    key = hashlib.sha256((location + '\n' + revision).encode()).hexdigest()[:24]
    repository = base / f'{key}.git'
    prefix = 'secp256k1-sys/'
    def git(*args):
        return subprocess.check_output(['git', '--git-dir', str(repository), *args])
    def original(name):
        return git('show', upstream + ':' + prefix + name).decode()
    names = git('diff', '--name-only', upstream, revision, '--', prefix + 'depend/secp256k1').decode().splitlines()
    allowed = {
        prefix + 'depend/secp256k1/src/field_5x52_impl.h',
        prefix + 'depend/secp256k1/src/hash_impl.h',
        prefix + 'depend/secp256k1/src/modinv64_impl.h',
        prefix + 'depend/secp256k1/src/modules/schnorrsig/main_impl.h',
        prefix + 'depend/secp256k1/src/modules/schnorrsig/tests_impl.h',
        prefix + 'depend/secp256k1/src/scalar_4x64_impl.h',
    }
    if set(names) != allowed:
        raise ValueError('native cleanup changed a different C source')
    public = git('ls-tree', '-r', '--name-only', upstream, prefix + 'depend/secp256k1/include').decode().splitlines()
    if any(original(name[len(prefix):]) != (source_root / name[len(prefix):]).read_text() for name in public):
        raise ValueError('native cleanup changed a public C header')
    source_names = ['depend/secp256k1/src/secp256k1.c',
                    'depend/secp256k1/src/modules/extrakeys/main_impl.h',
                    'depend/secp256k1/src/modules/schnorrsig/main_impl.h']
    symbol_prefix = 'rustsecp256k1_v0_14_'
    definition = re.compile(r'^(?!static\b)(?!SECP256K1_INLINE\b)[A-Za-z_][A-Za-z0-9_ *]*'
                            + r'\b' + symbol_prefix + r'[A-Za-z0-9_]+\([^;{}]*\)\s*\{\s*$', re.M)
    before = {line for name in source_names for line in definition.findall(original(name))}
    after = {line for name in source_names for line in definition.findall((source_root / name).read_text())}
    if len(before) < 30 or before != after:
        raise ValueError('native public C definition signature differs')
    objects = ('context_static', 'nonce_function_rfc6979', 'nonce_function_default', 'nonce_function_bip340')
    for symbol in objects:
        name = source_names[2] if symbol == 'nonce_function_bip340' else source_names[0]
        pattern = re.compile(r'^const .*\b' + symbol_prefix + symbol + r'\s*=.*;$', re.M)
        if pattern.findall(original(name)) != pattern.findall((source_root / name).read_text()):
            raise ValueError('native exported object definition differs: ' + symbol)
    context = re.compile(r'struct ' + symbol_prefix + r'context_struct\s*\{[^}]+\};', re.S)
    if context.findall(original(source_names[0])) != context.findall((source_root / source_names[0]).read_text()):
        raise ValueError('native context layout differs')
    size_fn = re.compile(r'^size_t ' + symbol_prefix + r'context_preallocated_size\([^)]*\)\s*\{.*?^\}', re.M | re.S)
    if size_fn.findall(original(source_names[0])) != size_fn.findall((source_root / source_names[0]).read_text()):
        raise ValueError('native preallocated-size answer differs')
    print(f'NATIVE-CLEANUP H=equal D={len(before)} L=equal Q=equal objects={len(objects)}')


def build_artifacts(root, package='pn-wallet'):
    output = subprocess.run(['cargo', 'build', '--offline', '--locked', '--profile', 'gate', '-p', package,
                             '--message-format=json'], cwd=root, capture_output=True, text=True, check=True).stdout
    artifacts = {}
    for line in output.splitlines():
        message = json.loads(line)
        package, version = artifact_package(message)
        if package not in SNAPSHOTS:
            continue
        entry = artifacts.setdefault(package, {})
        if message['reason'] == 'build-script-executed':
            entry['out_dir'] = Path(message['out_dir'])
        elif message['reason'] == 'compiler-artifact' and 'custom-build' not in message['target']['kind']:
            entry['rlib'] = next(Path(name) for name in message['filenames'] if name.endswith('.rlib'))
            entry['manifest'] = Path(message['manifest_path']).parent
            entry['version'] = version
    return artifacts


def check(root=Path('.')):
    root = root.resolve()
    channel = reviewed_compiler(root)
    check_channel(tomllib.loads((root/'rust-toolchain.toml').read_text())['toolchain']['channel'], channel)
    answer = lambda flag: subprocess.run(['rustc', flag], cwd=root, capture_output=True, text=True, check=True).stdout.strip()
    commit = answering_commit(answer('-vV'))
    version = answer('-V')
    check_record((root/'adr/023-cryptographic-base.md').read_text())
    tree = subprocess.check_output(['cargo', 'tree', '--offline', '--locked', '-p', 'pn-wallet', '--edges', 'normal,build',
                                    '--prefix', 'none', '--format', '{p}', '--no-dedupe'], cwd=root, text=True)
    packages = set(re.findall(r'^([^\s]+) v([^\s]+)', tree, re.M))
    # Shared packages keep their earlier host review; wallet-only packages carry the wallet review.
    # The host register spells each name with its version, as "name version".
    rows = [dict(row, name=row['name'].split()[0]) for name in ('wallet', 'host')
            for row in tomllib.loads((root/f'docs/inputs/{name}-dependencies.toml').read_text())['rows']]
    check_checksums(tomllib.loads((root/'Cargo.lock').read_text()), rows, packages, root)
    artifacts = build_artifacts(root)
    for package, spec in SNAPSHOTS.items():
        entry = artifacts.get(package, {})
        if set(entry) != {'out_dir', 'rlib', 'manifest', 'version'} or entry['version'] != spec['version']:
            raise ValueError('codec build artifacts incomplete: ' + package)
        check_provenance(package, (entry['manifest']/'depend/secp256k1-HEAD-revision.txt').read_text())
        check_modules(package, archive_symbols((entry['out_dir']/spec['library']).read_bytes()))
        check_compiler(package, entry['rlib'].read_bytes(), version, commit)
    from authentication_crypto import check_artifacts
    check_artifacts(root, version, commit)
    check_native_cleanup(root, artifacts['secp256k1-sys']['manifest'])
    print(f'WALLET-CODEC-ARTIFACTS packages={len(packages)} snapshots={len(SNAPSHOTS)} compiler="{version}"')
    return True


if __name__ == '__main__':
    check()
