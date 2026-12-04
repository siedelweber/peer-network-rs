"""Cargo-identity and source confinement for the public Elements codec."""
from pathlib import Path
import re
import subprocess
import itertools
from discipline import item_end
from dependency_identity import metadata, spellings
from source_sites import rust_mask

CODEC_PACKAGES = {'elements', 'bitcoin', 'bitcoin_hashes', 'secp256k1', 'secp256k1-zkp',
                  'secp256k1-sys', 'secp256k1-zkp-sys', 'bitcoin-consensus-encoding'}
ADAPTER = 'packages/wallet/src/decoder.rs'


def delimiters(text):
    """Yield each bracket and comma with its depth change; a return arrow's > closes nothing."""
    for index, character in enumerate(text):
        if character in '<([{':
            yield index, character, 1
        elif character in ')]}' or (character == '>' and text[index-1:index] != '-'):
            yield index, character, -1
        elif character == ',':
            yield index, character, 0


def public_struct_types(body):
    """Return the struct's header, generic bounds, where clause and public fields."""
    # The field block follows the name and generics: a tuple struct's
    # parenthesis, otherwise the first top-level brace. Parentheses inside
    # generic bounds or a where clause, such as Fn() -> T, are header text.
    name = re.match(r'\s*\w+\s*', body)
    position = name.end() if name else 0
    depth = 0
    if body[position:position+1] == '<':
        for index, _, change in delimiters(body[position:]):
            depth += change
            if depth == 0:
                position += index + 1
                break
    rest = body[position:]
    opening = None
    if rest.lstrip().startswith('('):
        opening = position + len(rest) - len(rest.lstrip())
    else:
        depth = 0
        for index, character, change in delimiters(rest):
            if depth == 0 and character == '{':
                opening = position + index
                break
            depth += change
    if opening is None:
        return body
    depth = 0
    start = opening + 1
    exposed = [body[:opening]]
    for index, character, change in delimiters(body[opening:]):
        index += opening
        depth += change
        if (character == ',' and depth == 1) or depth == 0:
            field = body[start:index]
            if re.search(r'\bpub\b', field):
                exposed.append(field)
            start = index + 1
            if depth == 0:
                exposed.append(body[index + 1:])
                break
    return ' '.join(exposed)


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
            if name == ADAPTER:
                if re.search(r'\bpub(?:\s*\([^)]*\))?\s+(?:use|extern\s+crate)\b', source):
                    raise ValueError('adapter re-export is not admitted')
                if re.search(r'\bpub\s*(?:\([^)]*\)\s*)?type\b', source):
                    raise ValueError('adapter public type alias is not admitted')
                # Follow local aliases as well as Cargo's resolved spellings.
                tainted = set(names)
                for _ in range(len(source.splitlines())):
                    before = set(tainted)
                    for declaration in re.finditer(r'\b(use|type)\s+([^;]+);', source):
                        body = declaration.group(2)
                        if any(re.search(r'\b'+re.escape(alias)+r'\b', body) for alias in tainted):
                            if declaration.group(1) == 'type':
                                tainted.add(re.match(r'\s*(\w+)', body).group(1))
                            else:
                                if '*' in body:
                                    raise ValueError('adapter codec glob import is not admitted')
                                # Only the imported binding is introduced. In
                                # `Transaction as Hidden`, Transaction may also
                                # name our unrelated first-party projection.
                                for part in body.split(','):
                                    binding = re.search(r'(\w+)\s*[}]*\s*$', part)
                                    if binding:
                                        tainted.add(binding.group(1))
                    if before == tainted:
                        break
                for signature in re.finditer(r'\bpub\s*(?:\([^)]*\)\s*)?(?:(?:async|const|unsafe|extern)\s+)*fn\b[^{};]*', source):
                    if any(re.search(r'\b'+re.escape(alias)+r'\b', signature.group()) for alias in tainted):
                        raise ValueError('adapter public signature carries codec type')
                for declaration in re.finditer(r'\bpub\s*(?:\([^)]*\)\s*)?(struct|enum|const|static)\b', source):
                    kind = declaration.group(1)
                    body = source[declaration.end():item_end(source, declaration.start())]
                    if kind in ('const', 'static'):
                        # A const fn was checked above; an item's declared type
                        # ends before its initializer, which is not exported.
                        if re.match(r'\s+fn\b', body):
                            continue
                        exposed = body.split('=', 1)[0]
                    elif kind == 'enum':
                        # Every variant of an exported enum is exported too.
                        exposed = body
                    else:
                        # Include generic bounds and public named/tuple fields,
                        # while allowing private codec storage in a wrapper.
                        exposed = public_struct_types(body)
                    if any(re.search(r'\b'+re.escape(alias)+r'\b', exposed) for alias in tainted):
                        raise ValueError('adapter public '+kind+' carries codec type')
                production = list(source)
                # Only unconditional cfg(test) removes a production item.
                for marker in re.finditer(r'#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]', source):
                    end = item_end(source, marker.end())
                    production[marker.start():end] = ' ' * (end-marker.start())
                if re.search(r'\bSECP256K1\b', ''.join(production)):
                    raise ValueError('adapter production global context is not admitted')
                continue
            if re.search(r'\bSECP256K1\b', source) or any(
                    re.search(r'\b'+re.escape(alias)+r'\b', source) for alias in names):
                raise ValueError('codec path outside decoder adapter: '+name)
    return True
