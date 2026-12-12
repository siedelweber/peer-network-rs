"""Hold package-scoped secret closures and test them without workspace unification."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tomllib


def parse_tree(text):
    """Retain each build-context feature set rather than unioning distinct rows."""
    rows = set()
    for line in text.splitlines():
        match = re.fullmatch(r'([^ ]+) v([^ ]+)(?: \(proc-macro\))?(?: (.*?))?\|([^|]*)', line)
        if not match:
            raise ValueError('unreadable protected dependency row: '+line)
        name, version, origin, features = match.groups()
        features = features.removesuffix(' (*)').strip()
        rows.add((name, version, origin or '', tuple(sorted(features.split(','))) if features else ()))
    return [dict(name=n,version=v,origin=o,features=list(f)) for n,v,o,f in sorted(rows)]


def bind_sources(root, rows):
    """Join registry identities to locked checksums and retain every path identity."""
    locked = tomllib.loads((root/'Cargo.lock').read_text())['package']
    result = []
    for raw in rows:
        row = dict(raw)
        origin = row.pop('origin')
        candidates = [p for p in locked if (p['name'],p['version']) == (row['name'],row['version'])]
        if origin.startswith('(') and origin.endswith(')'):
            location = origin[1:-1]
            path = Path(location)
            if path.is_absolute():
                try:
                    relative = path.resolve().relative_to(root.resolve()).as_posix()
                except ValueError as error:
                    raise ValueError('external path in protected closure') from error
                manifest = tomllib.loads((path/'Cargo.toml').read_text())
                if manifest['package']['name'] != row['name']:
                    raise ValueError('protected path identity differs')
                row['source'] = 'workspace:'+relative
                row['checksum'] = None
            else:
                def matches(package):
                    source = package.get('source','').removeprefix('git+')
                    if source == location:
                        return True
                    url, separator, revision = source.rpartition('#')
                    shown_url, shown_separator, shown_revision = location.rpartition('#')
                    return bool(separator and shown_separator and url == shown_url and len(shown_revision) >= 7 and revision.startswith(shown_revision))
                candidates = [p for p in candidates if matches(p)]
                if len(candidates) != 1:
                    raise ValueError('ambiguous protected source identity: '+row['name']+' '+row['version']+' '+location)
                row['source'] = candidates[0]['source']
                row['checksum'] = candidates[0].get('checksum')
        elif not origin:
            candidates = [p for p in candidates if p.get('source','').startswith('registry+')]
            if len(candidates) != 1 or not candidates[0].get('checksum'):
                raise ValueError('ambiguous protected registry identity')
            row['source'] = candidates[0]['source']
            row['checksum'] = candidates[0]['checksum']
        else:
            raise ValueError('unreadable protected source identity')
        result.append(row)
    return result


def required_packages(root):
    """Protect every binary whose own closure contains either secret-handling root."""
    required = {'wallet-secret-memory', 'wallet-credential-derivation'}
    metadata = json.loads(subprocess.run(
        ['cargo','metadata','--offline','--locked','--no-deps','--format-version=1'],
        cwd=root,text=True,capture_output=True,check=True).stdout)
    for package in metadata['packages']:
        if package['id'] in metadata['workspace_members'] and any('bin' in t['kind'] for t in package['targets']):
            closure = resolve(root,package['name'],bind=False)
            if required.intersection(row['name'] for row in closure):
                required.add(package['name'])
    selections = {(package, True, ()) for package in required}
    if 'pn-credential-generator' in required:
        selections.add(('pn-credential-generator', True, ('debug-observation',)))
    node_features = tomllib.loads((root/'packages/node/Cargo.toml').read_text()).get('features', {})
    fixture_activations = node_features.get('fixture')
    if isinstance(fixture_activations, list) and 'dep:pn-fixtures' in fixture_activations:
        selections.add(('pn', False, ('fixture',)))
        selections.add(('pn', False, ('debug-observation', 'fixture')))
    return selections


def resolve(root, package, bind=True, features=(), default=True):
    command = ['cargo','tree','--offline','--locked','-p',package,'-e','normal,build',
               '--prefix','none','-f','{p}|{f}']
    if not default:
        command.append('--no-default-features')
    if features:
        command.extend(['--features', ','.join(features)])
    result = subprocess.run(command,cwd=root,text=True,capture_output=True,check=True)
    rows = parse_tree(result.stdout)
    return bind_sources(root,rows) if bind else rows


def compare(package, expected, actual):
    if actual != expected:
        raise ValueError('protected package closure differs: '+package+' expected='+
                         json.dumps(expected,sort_keys=True)+' actual='+json.dumps(actual,sort_keys=True))


def external_manifest(root, record):
    """Find the locked Git package's own workspace for its development tests."""
    package = record['package']
    expected = [row for row in record['closure'] if row['name'] == package]
    if len(expected) != 1:
        raise ValueError('ambiguous protected root: '+package)
    if expected[0]['source'].startswith('workspace:'):
        return None
    metadata = json.loads(subprocess.run(
        ['cargo','metadata','--offline','--locked','--format-version=1'],
        cwd=root,text=True,capture_output=True,check=True).stdout)
    matches = [row for row in metadata['packages']
               if row['name'] == package and row['version'] == expected[0]['version']
               and row.get('source') == expected[0]['source']]
    if len(matches) != 1:
        raise ValueError('protected Git package has no unique manifest: '+package)
    if matches[0]['id'] in metadata['workspace_members']:
        return None
    return matches[0]['manifest_path']


def resolve_record(root, record):
    """Resolve Git roots in their own workspace, then bind to this lock."""
    package = record['package']
    selection = record['selection']
    manifest = external_manifest(root, record)
    if manifest is None:
        return resolve(root, package, features=tuple(selection['features']), default=selection['default'])
    manifest = Path(manifest)
    metadata_result = subprocess.run(
        ['cargo','metadata','--offline','--locked','--no-deps','--format-version=1',
         '--manifest-path',str(manifest)],
        text=True,capture_output=True)
    if metadata_result.returncode:
        project = subprocess.run(
            ['cargo','locate-project','--workspace','--message-format','plain',
             '--manifest-path',str(manifest)],
            text=True,capture_output=True,check=True)
        if not (Path(project.stdout.strip()).parent/'Cargo.lock').is_file():
            raise ValueError('protected Git package workspace has no Cargo.lock: '+package)
        metadata_result.check_returncode()
    producer_metadata = json.loads(metadata_result.stdout)
    producer_root = Path(producer_metadata['workspace_root'])
    if not (producer_root/'Cargo.lock').is_file():
        raise ValueError('protected Git package workspace has no Cargo.lock: '+package)
    rows = resolve(producer_root, package, features=tuple(selection['features']), default=selection['default'])
    root_row = [row for row in record['closure'] if row['name'] == package]
    if len(root_row) != 1 or not root_row[0]['source'].startswith('git+'):
        raise ValueError('protected Git root has no unique source: '+package)
    source = root_row[0]['source']
    locked = tomllib.loads((root/'Cargo.lock').read_text())['package']
    for row in rows:
        selected_source = source if row['source'].startswith('workspace:') else row['source']
        matches = [item for item in locked if (item['name'], item['version'], item.get('source'))
                   == (row['name'], row['version'], selected_source)]
        if len(matches) != 1 or matches[0].get('checksum') != row['checksum']:
            raise ValueError('protected producer dependency differs from consumer lock: '+row['name'])
        row['source'] = selected_source
    return rows


def check(root, run_tests=False):
    records = root/'ci/protected-packages'
    rows = sorted(records.glob('*.json'))
    if not rows:
        raise ValueError('protected package roster is empty')
    declared = set()
    loaded = []
    for path in rows:
        record = json.loads(path.read_text())
        package = record['package']
        selection = record.get('selection')
        if (not isinstance(package,str) or set(record) != {'package','selection','closure'}
                or not isinstance(selection,dict) or set(selection) != {'default','features'}
                or not isinstance(selection['default'],bool) or not isinstance(selection['features'],list)
                or selection['features'] != sorted(set(selection['features']))
                or not all(isinstance(feature,str) for feature in selection['features'])
                or not isinstance(record['closure'],list)):
            raise ValueError('invalid protected package record')
        key = (package,selection['default'],tuple(selection['features']))
        if key in declared:
            raise ValueError('duplicate protected package selection')
        declared.add(key)
        loaded.append(record)
    required = required_packages(root)
    if declared != required:
        raise ValueError('protected package roster differs from required consumers')
    for record in loaded:
        package = record['package']
        selection = record['selection']
        features = tuple(selection['features'])
        compare(package+' features='+','.join(features),record['closure'],resolve_record(root,record))
        print('PROTECTED-PACKAGE package='+package+' features='+','.join(features)+' closure=matched',flush=True)
        if run_tests:
            args = [] if selection['default'] else ['--no-default-features']
            if features:
                args.extend(['--features',','.join(features)])
            subprocess.run(['cargo','build','--offline','--locked','--profile','gate','-p',package,*args],cwd=root,check=True)
            manifest = external_manifest(root, record)
            command = ['cargo','test','--offline','--locked','-p',package,*args]
            if manifest is None:
                command.extend(['--profile','gate'])
            else:
                command.extend(['--manifest-path',manifest])
            subprocess.run(command,cwd=root,check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--tests',action='store_true')
    args = parser.parse_args()
    try:
        check(Path.cwd(),args.tests)
    except (OSError,ValueError,KeyError,TypeError,subprocess.SubprocessError) as error:
        print('PROTECTED-PACKAGE-REFUSED '+str(error),flush=True)
        return 2
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
