"""Bind the codec's resolved packages, bundled C modules, C provenance and compiler to their reviewed records."""
import json
from pathlib import Path
import re
import subprocess
import tomllib
import hashlib
import os
import tarfile
import tempfile
from discipline import vendor_packages
from provision_vendor import checked_archive


def check_vendor_contents(root, declaration, reviewed):
    """Bind the complete extracted tree to its reviewed archive and file manifest."""
    path = root / declaration['path']
    evidence = json.loads((root / declaration['content_manifest']).read_text())
    identity = (declaration['name'], declaration['version'])
    if (evidence.get('name'), evidence.get('version')) != identity:
        raise ValueError('vendor content identity differs')
    if reviewed.get(identity) != evidence.get('archive_checksum') or not reviewed.get(identity):
        raise ValueError('vendor archive review missing or different')
    files = evidence.get('files')
    if not isinstance(files, dict) or not files:
        raise ValueError('vendor content manifest empty')
    omitted = evidence.get('omitted', {})
    if not isinstance(omitted, dict):
        raise ValueError('vendor omitted members must be a map')
    permitted = declaration.get('omitted_documentation', [])
    if set(omitted) != set(permitted):
        raise ValueError('vendor omitted-member declaration differs')
    patch = evidence.get('patch')
    if bool(patch) != bool(declaration.get('patch_file')):
        raise ValueError('vendor patch declaration differs')
    if patch:
        if patch.get('path') != declaration['patch_file']:
            raise ValueError('vendor patch path differs')
        patch_path = root / patch['path']
        if patch_path.is_symlink() or hashlib.sha256(patch_path.read_bytes()).hexdigest() != patch.get('sha256'):
            raise ValueError('vendor patch digest differs')
        changed = patch.get('members')
        if not isinstance(changed, dict) or not changed:
            raise ValueError('vendor patched members empty')
        if set(changed) - set(files):
            raise ValueError('vendor patched member is not carried')
    if omitted:
        # The only reviewed documentation omission is a root changelog. This is
        # deliberately not a suffix-based exemption for arbitrary source trees.
        if set(omitted) != {'CHANGELOG.md'} or set(files) & set(omitted):
            raise ValueError('vendor omission is not reviewed documentation-only')
    archive_path = checked_archive(root, *identity, reviewed[identity])
    archive_files = {}
    archive_bytes = {}
    with tarfile.open(archive_path, 'r:gz') as archive:
        prefix = f'{identity[0]}-{identity[1]}/'
        for member in archive:
            if member.isdir():
                continue
            if not member.isfile() or not member.name.startswith(prefix):
                raise ValueError('vendor archive member is not a regular package file')
            name = member.name[len(prefix):]
            if not name or name.startswith('/') or name in archive_files or '..' in Path(name).parts:
                raise ValueError('vendor archive member path differs')
            data = archive.extractfile(member).read()
            archive_bytes[name] = data
            archive_files[name] = hashlib.sha256(data).hexdigest()
            if omitted and name != 'CHANGELOG.md' and not name.endswith('.md') and b'CHANGELOG.md' in data:
                raise ValueError('vendor omitted member is referenced by a build or test input')
    upstream = dict(files, **omitted)
    if patch:
        for name, digests in changed.items():
            if set(digests) != {'upstream', 'patched'} or digests['patched'] != files[name]:
                raise ValueError('vendor patched-member digests differ')
            upstream[name] = digests['upstream']
    if archive_files != upstream:
        raise ValueError('vendor complete archive members differ')
    if patch:
        with tempfile.TemporaryDirectory() as directory:
            temporary = Path(directory)
            for name, data in archive_bytes.items():
                target = temporary / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(data)
            result = subprocess.run(['git', 'apply', '--', str(patch_path.resolve())],
                                    cwd=temporary, capture_output=True, check=False)
            if result.returncode:
                raise ValueError('vendor patch does not apply')
            patched = {file.relative_to(temporary).as_posix(): hashlib.sha256(file.read_bytes()).hexdigest()
                       for file in temporary.rglob('*') if file.is_file() and not file.is_symlink()}
            if any(file.is_symlink() for file in temporary.rglob('*')) or patched != dict(files, **omitted):
                raise ValueError('vendor patch result differs')
            actual_changes = {name for name in archive_files if archive_files[name] != patched[name]}
            if actual_changes != set(changed):
                raise ValueError('vendor patch member set differs')
    actual = {}
    for file in path.rglob('*'):
        if file.is_symlink():
            raise ValueError('vendor symlink refused')
        if file.is_file():
            actual[file.relative_to(path).as_posix()] = hashlib.sha256(file.read_bytes()).hexdigest()
    if actual != files:
        raise ValueError('vendor contents differ')
    if patch:
        return archive_bytes


def artifact_package(message):
    """Cargo targets name path and registry artifacts without parsing source-ID syntax."""
    identifier = message.get('package_id', '')
    suffix = identifier.rsplit('#', 1)[-1]
    if '@' in suffix:
        return tuple(suffix.rsplit('@', 1))
    if identifier.startswith('path+') and '#' in identifier:
        return identifier.split('#', 1)[0].rstrip('/').rsplit('/', 1)[-1], suffix
    return None, None

# Bundled C snapshots as record 023 states them. Each module is witnessed by
# one exported function of its public header, found in the built archive's
# symbol index; a module outside the reviewed set must leave no symbol.
SNAPSHOTS = {
    'secp256k1-sys': dict(
        version='0.10.1',
        revision='1ad5185cd42c0636104129fcc9f6a4bf9c67cc40',
        library='libsecp256k1.a',
        prefix='rustsecp256k1_v0_10_0_',
        enabled={'ECDH': 'ecdh', 'SCHNORRSIG': 'schnorrsig_sign32', 'EXTRAKEYS': 'xonly_pubkey_parse',
                 'ELLSWIFT': 'ellswift_encode'},
        absent={'RECOVERY': 'ecdsa_recover'},
        families={'context', 'ec', 'ecdh', 'ecdsa', 'ecmult', 'ellswift', 'keypair', 'nonce', 'pre', 'schnorrsig',
                  'selftest', 'tagged', 'xonly'},
    ),
    'secp256k1-zkp-sys': dict(
        version='0.10.1',
        revision='6152622613fdf1c5af6f31f74c427c4e9ee120ce',
        library='libsecp256k1zkp.a',
        prefix='rustsecp256k1zkp_v0_10_0_',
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
    """The channel and full rustc commit the build policy pins: the one statement of the reviewed compiler."""
    row = next(row for row in tomllib.loads((root/'docs/inputs/build-policy.toml').read_text())['rows']
               if row.get('name') == 'workspace')
    return row['channel'], row['rustc_commit']


def check_channel(channel, pinned):
    if channel != pinned:
        raise ValueError('workspace compiler differs from the reviewed pin')


def check_answering(verbose, commit):
    """The answering rustc reports the pinned commit; agreement with its own libraries is not enough."""
    fields = dict(line.split(': ', 1) for line in verbose.splitlines() if ': ' in line)
    if fields.get('commit-hash') != commit:
        raise ValueError('answering compiler differs from the pinned commit')


def check_provenance(package, revision_file):
    revisions = re.findall(r'^[0-9a-f]{40}$', revision_file, re.M)
    if revisions != [SNAPSHOTS[package]['revision']]:
        raise ValueError(f'codec C provenance differs: {package} {revisions}')


def check_compiler(package, rlib, version, commit):
    """The library embeds exactly one compiler identity: the answering one, carrying the pinned commit."""
    found = set(re.findall(rb'rustc [0-9][^\s()]* \(([0-9a-f]{7,40}) [0-9]{4}-[0-9]{2}-[0-9]{2}\)', rlib))
    if (not version.startswith('rustc ') or version.encode() not in rlib or len(found) != 1
            or not commit.startswith(found.pop().decode())):
        raise ValueError(f'codec built by another compiler: {package}')


def check_checksums(lock, rows, tree, root=None):
    """Every registry package of the wallet's normal and build closure has its reviewed archive checksum."""
    reviewed = {}
    for row in rows:
        key = (row['name'], row['version'])
        if row.get('checksum') and reviewed.setdefault(key, row['checksum']) != row['checksum']:
            raise ValueError('reviewed archive checksums disagree: ' + ' '.join(key))
    vendors = [] if root is None else [r for r in vendor_packages(root) if r['mode'] == 'patch']
    for declaration in vendors:
        check_vendor_contents(root, declaration, reviewed)
    bound = {(r['name'], r['version']) for r in vendors}
    locked = {(p['name'], p['version']): p.get('checksum') for p in lock['package']}
    for key in sorted(tree):
        if locked.get(key) is None:
            if key[0] in {'bitcoin', 'elements', 'secp256k1', 'secp256k1-zkp', *SNAPSHOTS} and key not in bound:
                raise ValueError('vendored binding is unbound: ' + ' '.join(key))
            continue
        if reviewed.get(key) != locked[key]:
            raise ValueError('codec archive checksum differs from review: ' + ' '.join(key))


def check_record(record, channel):
    """The record states the revisions, modules and compiler this check enforces."""
    for package, spec in SNAPSHOTS.items():
        for value in [spec['revision'], *spec['enabled']]:
            if value not in record:
                raise ValueError(f'codec record omits {package} {value}')
    if channel not in record:
        raise ValueError('codec record omits the pinned compiler')


def check_native_cleanup(root):
    """Check the patched native boundary against the locked sys archive, then run its C tests."""
    evidence = json.loads((root / 'ci/vendor-content/secp256k1-sys.json').read_text())
    archive_path = checked_archive(root, evidence['name'], evidence['version'], evidence['archive_checksum'])
    source_root = root / 'vendor/secp256k1-sys'
    prefix = 'secp256k1-sys-0.10.1/'
    with tarfile.open(archive_path, 'r:gz') as archive:
        original = {member.name[len(prefix):]: archive.extractfile(member).read()
                    for member in archive if member.isfile() and member.name.startswith(prefix)}
    changed = evidence['patch']['members']
    if any(name.startswith('depend/secp256k1/include/') for name in changed):
        raise ValueError('native cleanup changed a public C header')
    source_names = ['depend/secp256k1/src/secp256k1.c',
                    'depend/secp256k1/src/modules/extrakeys/main_impl.h',
                    'depend/secp256k1/src/modules/schnorrsig/main_impl.h']
    definition = re.compile(r'^(?!static\b)(?!SECP256K1_INLINE\b)[A-Za-z_][A-Za-z0-9_ *]*'
                            r'\brustsecp256k1_v0_10_0_[A-Za-z0-9_]+\([^;{}]*\)\s*\{\s*$', re.M)
    original_defs = {line for name in source_names for line in definition.findall(original[name].decode())}
    patched_defs = {line for name in source_names for line in definition.findall((source_root/name).read_text())}
    if len(original_defs) < 30 or patched_defs != original_defs:
        raise ValueError('native public C definition signature differs')
    objects = ('context_static', 'context_no_precomp', 'nonce_function_rfc6979',
               'nonce_function_default', 'nonce_function_bip340')
    for symbol in objects:
        name = source_names[2] if symbol == 'nonce_function_bip340' else source_names[0]
        pattern = re.compile(r'^const .*\brustsecp256k1_v0_10_0_' + symbol + r'\s*=.*;$', re.M)
        before = pattern.findall(original[name].decode())
        after = pattern.findall((source_root/name).read_text())
        if len(before) != 1 or after != before:
            raise ValueError('native exported object definition differs: ' + symbol)
    context = re.compile(r'struct rustsecp256k1_v0_10_0_context_struct\s*\{[^}]+\};', re.S)
    before = context.findall(original[source_names[0]].decode())
    after = context.findall((source_root/source_names[0]).read_text())
    if len(before) != 1 or after != before:
        raise ValueError('native context layout differs')
    size_fn = re.compile(r'^size_t rustsecp256k1_v0_10_0_context_preallocated_size\([^)]*\)\s*\{.*?^\}', re.M | re.S)
    if size_fn.findall(original[source_names[0]].decode()) != size_fn.findall((source_root/source_names[0]).read_text()):
        raise ValueError('native preallocated-size answer differs')
    tests = source_root / 'depend/secp256k1/src'
    target = Path(os.environ['CARGO_TARGET_DIR'])
    with tempfile.TemporaryDirectory(prefix='native-cleanup-', dir=target) as directory:
        executable = Path(directory) / 'tests'
        compiler = os.environ.get('CC', 'cc')
        flags = ['-std=c99', '-O2', '-include', 'stdio.h', '-DPN_NATIVE_CLEANUP_ONLY=1', '-DENABLE_MODULE_ECDH=1',
                 '-DENABLE_MODULE_SCHNORRSIG=1', '-DENABLE_MODULE_EXTRAKEYS=1',
                 '-DENABLE_MODULE_ELLSWIFT=1', '-DECMULT_WINDOW_SIZE=15',
                 '-DECMULT_GEN_PREC_BITS=4']
        command = [compiler, *flags, '-I', str(source_root/'depend/secp256k1'),
                   '-I', str(source_root/'depend/secp256k1/include'), '-I', str(tests),
                   str(tests/'tests.c'), str(tests/'precomputed_ecmult.c'),
                   str(tests/'precomputed_ecmult_gen.c'), '-o', str(executable)]
        subprocess.run(command, cwd=root, check=True)
        result = subprocess.run([str(executable), '1'], cwd=root, capture_output=True, text=True, check=True)
        if 'no problems found' not in result.stdout.lower():
            raise ValueError('native C test runner lacks success marker')
    print(f'NATIVE-CLEANUP H=equal D={len(original_defs)} L=equal Q=equal '
          f'objects={len(objects)} tests=passed compiler={compiler} flags="{" ".join(flags)}"')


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
    channel, commit = reviewed_compiler(root)
    check_channel(tomllib.loads((root/'rust-toolchain.toml').read_text())['toolchain']['channel'], channel)
    answer = lambda flag: subprocess.run(['rustc', flag], cwd=root, capture_output=True, text=True, check=True).stdout.strip()
    check_answering(answer('-vV'), commit)
    version = answer('-V')
    check_record((root/'adr/023-cryptographic-base.md').read_text(), channel)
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
    check_native_cleanup(root)
    print(f'WALLET-CODEC-ARTIFACTS packages={len(packages)} snapshots={len(SNAPSHOTS)} compiler="{version}"')
    return True


if __name__ == '__main__':
    check()
