"""Cargo-identity and source confinement for the secp256k1 codec family."""
from pathlib import Path
import re
import subprocess
import itertools
from dependency_identity import metadata, spellings
from source_sites import rust_mask

CODEC_PACKAGES = {'elements', 'bitcoin', 'bitcoin_hashes', 'secp256k1', 'secp256k1-zkp',
                  'secp256k1-sys', 'secp256k1-zkp-sys', 'bitcoin-consensus-encoding'}


def workspace_selections(data, *, first_party_only=False):
    """Yield the defaults and feature combinations of each workspace member."""
    for package in data['packages']:
        if package['id'] not in data['workspace_members']:
            continue
        if first_party_only and not Path(package['manifest_path']).is_relative_to(
                Path(data['workspace_root']) / 'packages'):
            continue
        features = sorted(set(package['features']) - {'default'})
        for defaults in (True, False):
            for count in range(len(features) + 1):
                for combination in itertools.combinations(features, count):
                    yield package['name'], defaults, combination


def selected_tree(root, owner, defaults, features, target, *, feature_edges=False):
    """Acquire one Cargo-resolved normal/build selection at the reviewed target."""
    args = [] if defaults else ['--no-default-features']
    if features:
        args += ['--features', ','.join(features)]
    return subprocess.check_output([
        'cargo', 'tree', '--offline', '--locked', '-p', owner, *args,
        '--edges', 'normal,build', '--prefix', 'none', '--no-dedupe',
        '--format', '{p} features={f}' if feature_edges else '{p}',
        '--target', target,
    ], cwd=root, text=True)


def check_fixture_inclusion(path, source, root):
    """Reject a path module that would compile the fixture producer into another target."""
    from source_sites import module_targets
    examples = {
        (root/'packages/act-authentication/examples/common_approval_fixtures.rs').resolve(),
        (root/'packages/act-authentication/examples/key_tweak_fixtures.rs').resolve(),
    }
    for target in module_targets(path, source, explicit_only=True):
        if target in examples:
            raise ValueError('authentication fixture included by another target: '+str(path))


def check(root=Path('.')):
    data = metadata(root)
    examples = {
        (root/'packages/act-authentication/examples/common_approval_fixtures.rs').resolve(),
        (root/'packages/act-authentication/examples/key_tweak_fixtures.rs').resolve(),
    }
    for package in data['packages']:
        directory = Path(package['manifest_path']).parent
        try:
            relative = directory.relative_to(root.resolve())
        except ValueError:
            continue
        if not relative.parts or relative.parts[0] != 'packages':
            continue
        for target in package['targets']:
            if Path(target['src_path']).resolve() in examples and not (package['name'] == 'pn-act-authentication' and 'example' in target['kind']):
                raise ValueError('authentication fixture is another package or target')
        names = spellings(data, package['name'], CODEC_PACKAGES)
        for path in directory.rglob('*.rs'):
            original = path.read_text()
            source = rust_mask(original)
            name = path.relative_to(root.resolve()).as_posix()
            if re.search(r'\binclude\s*!', source):
                raise ValueError('codec confinement requires reviewed include expansion: '+name)
            if name not in {'packages/act-authentication/examples/common_approval_fixtures.rs',
                            'packages/act-authentication/examples/key_tweak_fixtures.rs'}:
                check_fixture_inclusion(path, original, root)
            if name == 'packages/act-authentication/src/verification/backend.rs':
                from authentication_crypto import check_sources
                check_sources({name: original})
                continue
            if name == 'packages/act-authentication/examples/common_approval_fixtures.rs':
                from authentication_crypto import check_example
                check_example(original)
                continue
            if name == 'packages/act-authentication/examples/key_tweak_fixtures.rs':
                from authentication_crypto import check_tweak_example
                check_tweak_example(original)
                continue
            if re.search(r'\bSECP256K1\b', source) or any(
                    re.search(r'\b'+re.escape(alias)+r'\b', source) for alias in names):
                raise ValueError('codec path outside the reviewed verification backend: '+name)
    return True
