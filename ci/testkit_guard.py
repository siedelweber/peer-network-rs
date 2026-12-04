"""Reject normal/build edges to development-only support, including renamed edges."""

import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

from devperf import StructuralError


# Complete first-party feature classification; spelling is not a policy rule.
FEATURE_CLASSES = {
    'pn': {'debug-observation': 'production', 'fixture': 'production'},
    'documents': {'debug-observation': 'production'}, 'execwrap': {}, 'pn-act-authentication': {}, 'pn-act-profile': {},
    'pn-credential-derivation': {}, 'pn-credential-generator': {'debug-observation': 'production'},
    'pn-epoch': {'default': 'production', 'test-support': 'development-only'},
    'pn-fixtures': {},
    'pn-graph': {},
    'pn-host': {'default': 'production', 'development-network': 'production'},
    'pn-interchange': {},
    'pn-hash': {'default': 'production', 'blake3': 'production', 'std-adapter': 'production'},
    'pn-cbor-serde': {'default': 'production', 'alloc': 'production', 'serde': 'production', 'derive': 'production', 'value': 'production', 'test-support': 'development-only'},
    'pn-document-derive': {'default': 'production'},
    'pn-document': {'default': 'production', 'derive': 'production', 'hash-protocol': 'production', 'naming': 'production'},
    'pn-envelope': {'default': 'production', 'derive': 'production', 'naming': 'production', 'pre-v1': 'production'},
    'pn-domain-types': {},
    'pn-cddl-serde': {},
    'pn-records': {'test-support': 'development-only'},
    'pn-secret-home': {}, 'pn-verification': {},
    'pn-wallet': {'default': 'production', 'fuzzing': 'development-only'},
}

# The selected support source is external, but its development features remain
# forbidden on normal and build edges of this workspace.
EXTERNAL_SUPPORT_FEATURES = {
    'cli-common': {'debug-observation': 'production', 'observation-test-hook': 'development-only'},
    'pn-environment-context': {'default': 'production', 'parse': 'production', 'test-support': 'development-only'},
    'pn-testkit': {},
}
PN_COMMON_SOURCE = 'git+https://github.com/siedelweber/pn-common?rev=887b5d9d01ed853dc193c90a5214309453603b68#887b5d9d01ed853dc193c90a5214309453603b68'
PACKAGE_CLASSES = {
    'pn': 'production', 'documents': 'production', 'execwrap': 'production',
    'pn-act-authentication': 'production', 'pn-act-profile': 'production',
    'pn-credential-derivation': 'production', 'pn-credential-generator': 'production',
    'pn-epoch': 'production', 'pn-fixtures': 'production', 'pn-graph': 'production',
    'pn-host': 'production', 'pn-interchange': 'production', 'pn-hash': 'production',
    'pn-cbor-serde': 'production', 'pn-document-derive': 'production',
    'pn-document': 'production', 'pn-envelope': 'production',
    'pn-domain-types': 'production', 'pn-cddl-serde': 'production',
    'pn-records': 'production', 'pn-secret-home': 'production',
    'pn-verification': 'development-only', 'pn-wallet': 'production',
}
EXTERNAL_SUPPORT_CLASSES = {'pn-testkit': 'development-only'}
TREE_PACKAGE = re.compile(r'^([^\s]+) v([^\s]+)(?: \(([^)]*)\))?(?: \(([^)]*)\))? features=(.*)$')


def first_party_packages(metadata):
    """Return the workspace packages under the first-party source root."""
    return {package['name']: package for package in metadata['packages']
            if package['id'] in metadata['workspace_members'] and
            Path(package['manifest_path']).is_relative_to(
                Path(metadata['workspace_root']) / 'packages')}


def selection_role(owner, requested, feature_classes=FEATURE_CLASSES,
                   package_classes=PACKAGE_CLASSES, *, defaults=False):
    """Classify a root selection without treating development work as production evidence."""
    if (package_classes[owner] == 'development-only' or
            (defaults and feature_classes[owner].get('default') == 'development-only') or
            any(feature_classes[owner][feature] == 'development-only'
                for feature in requested)):
        return 'development-only'
    return 'production'


def source_matches(location, expected):
    """Match Cargo's printed source to a metadata path or pinned Git identity."""
    if location is None:
        return False
    if expected.startswith('git+'):
        actual_parts = location.rsplit('#', 1)
        expected_parts = expected.removeprefix('git+').rsplit('#', 1)
        return (len(actual_parts) == len(expected_parts) == 2 and
                actual_parts[0] == expected_parts[0] and
                len(actual_parts[1]) >= 8 and
                expected_parts[1].startswith(actual_parts[1]))
    return location == expected


def validate(metadata, feature_classes=FEATURE_CLASSES, package_classes=PACKAGE_CLASSES,
             external_feature_classes=EXTERNAL_SUPPORT_FEATURES,
             external_package_classes=EXTERNAL_SUPPORT_CLASSES):
    first_party = first_party_packages(metadata)
    if set(first_party) != set(feature_classes):
        raise StructuralError('feature package inventory differs')
    if set(first_party) != set(package_classes):
        raise StructuralError('package role inventory differs')
    if any(role not in {'production', 'development-only'} for role in package_classes.values()):
        raise StructuralError('unknown package role')
    if not set(external_package_classes) <= set(external_feature_classes):
        raise StructuralError('support role inventory differs')
    external_rows = [package for package in metadata['packages']
                     if package['name'] in external_feature_classes]
    external = {package['name']: package for package in external_rows}
    if (len(external_rows) != len(external_feature_classes) or
            set(external) != set(external_feature_classes) or any(
                package.get('source') != PN_COMMON_SOURCE or
                set(package.get('features', {})) != set(external_feature_classes[name])
                for name, package in external.items())):
        raise StructuralError('pinned support feature inventory differs')
    for name, package in first_party.items():
        actual, declared = set(package.get('features', {})), set(feature_classes[name])
        if actual-declared:
            raise StructuralError('unclassified feature: '+name+'/'+','.join(sorted(actual-declared)))
        if declared-actual:
            raise StructuralError('absent classified feature: '+name+'/'+','.join(sorted(declared-actual)))
        if any(value not in {'production', 'development-only'} for value in feature_classes[name].values()):
            raise StructuralError('unknown feature class: '+name)


def check_selection(owner, defaults, requested, tree, *, package_sources,
                    feature_classes=FEATURE_CLASSES, package_classes=PACKAGE_CLASSES,
                    external_feature_classes=EXTERNAL_SUPPORT_FEATURES,
                    external_package_classes=EXTERNAL_SUPPORT_CLASSES):
    """Check one resolved normal/build closure against its root's role."""
    if selection_role(owner, requested, feature_classes, package_classes,
                      defaults=defaults) == 'development-only':
        return
    lines = tree.splitlines()
    if not lines:
        raise StructuralError(f'{owner}: root source unmatched')
    for index, line in enumerate(lines):
        match = TREE_PACKAGE.fullmatch(line)
        if match is None:
            raise StructuralError('unreadable resolved selection: '+line)
        name, _, first_location, second_location, enabled = match.groups()
        location = second_location or first_location
        if index == 0 and (name != owner or not source_matches(
                location, package_sources.get(owner, ''))):
            raise StructuralError(f'{owner}: root source unmatched')
        if (name in external_feature_classes and
                not source_matches(location, package_sources.get(name, ''))):
            raise StructuralError(f'{owner}: pinned support source unmatched: {name}')
        if not source_matches(location, package_sources.get(name, '')):
            continue
        if (package_classes.get(name) == 'development-only' or
                external_package_classes.get(name) == 'development-only'):
            raise StructuralError(f'{owner}: development-only package reached: {name}')
        classes = feature_classes.get(name, external_feature_classes.get(name, {}))
        for feature in filter(None, enabled.split(',')):
            if classes.get(feature) == 'development-only':
                raise StructuralError(f'{owner}: development-only feature reached: {name}/{feature}')


def check_resolved_selections(metadata, root=Path('.'), *, tree_reader=None,
                              feature_classes=FEATURE_CLASSES, package_classes=PACKAGE_CLASSES):
    """Check the maximal production closure; enumerate a root only on refusal."""
    from wallet_boundary import selected_tree, workspace_selections
    if tree_reader is None:
        tree_reader = selected_tree
    first_party = first_party_packages(metadata)
    sources = {name: str(Path(package['manifest_path']).parent)
               for name, package in first_party.items()}
    sources.update({package['name']: package['source']
                    for package in metadata['packages']
                    if package['name'] in EXTERNAL_SUPPORT_FEATURES})
    checked = 0
    for owner in sorted(first_party):
        if package_classes[owner] == 'development-only':
            continue
        classes = feature_classes[owner]
        requested = tuple(sorted(feature for feature, role in classes.items()
                                 if feature != 'default' and role == 'production'))
        defaults = classes.get('default') != 'development-only'
        if selection_role(owner, requested, feature_classes, package_classes,
                          defaults=defaults) != 'production':
            raise StructuralError(f'{owner}: maximal selection is not production')
        tree = tree_reader(root, owner, defaults, requested, 'all', feature_edges=True)
        try:
            check_selection(owner, defaults, requested, tree, package_sources=sources,
                            feature_classes=feature_classes, package_classes=package_classes)
        except StructuralError as refusal:
            if 'development-only' not in str(refusal):
                raise
            choices = ((enabled, options) for name, enabled, options in
                       workspace_selections(metadata, first_party_only=True)
                       if name == owner and selection_role(
                           owner, options, feature_classes, package_classes,
                           defaults=enabled) == 'production')
            for enabled, options in sorted(choices, key=lambda row:
                                           (len(row[1]), row[0], row[1])):
                candidate = tree_reader(root, owner, enabled, options, 'all',
                                        feature_edges=True)
                try:
                    check_selection(owner, enabled, options, candidate,
                                    package_sources=sources, feature_classes=feature_classes,
                                    package_classes=package_classes)
                except StructuralError as specific:
                    raise StructuralError(
                        f'{owner}: minimal refusing selection defaults={enabled} '
                        f'features={options}: {specific}') from specific
            raise refusal
        checked += 1
    return checked


def main():
    try:
        command = subprocess.run(['cargo', 'metadata', '--locked', '--offline', '--format-version=1'],
                                 capture_output=True, text=True, check=True)
        metadata = json.loads(command.stdout)
        validate(metadata)
        selections = check_resolved_selections(metadata)
        features = {node['id']: sorted(node['features']) for node in metadata['resolve']['nodes']}
        reviewed = tomllib.loads(Path('docs/inputs/harness-dependencies.toml').read_text())['rows']
        for declaration in reviewed:
            packages = [package for package in metadata['packages'] if package['name'] == declaration['name'] and package['version'] == declaration['version']]
            if len(packages) != 1 or packages[0].get('license') != declaration['license'] or features[packages[0]['id']] != sorted(declaration['features']):
                raise StructuralError('dependency review differs: '+declaration['name'])
        counts = {kind: sum(value == kind for rows in (FEATURE_CLASSES | EXTERNAL_SUPPORT_FEATURES).values() for value in rows.values())
                  for kind in ('production', 'development-only')}
        print('TESTKIT-GUARD production edges exclude pn-testkit and declared development-only features classification='+json.dumps(counts, sort_keys=True)+' production_roots_checked='+str(selections))
        return 0
    except (ValueError, KeyError, subprocess.CalledProcessError) as error:
        print(f'TESTKIT-STRUCTURAL-ERROR {error}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    if sys.argv[1:] == ['--tests']:
        import unittest
        from testkit_guard_tests import GuardTests
        suite = unittest.defaultTestLoader.loadTestsFromTestCase(GuardTests)
        result = unittest.TextTestRunner().run(suite)
        if not result.wasSuccessful():
            sys.exit(1)
    elif len(sys.argv) != 1:
        print('TESTKIT-STRUCTURAL-ERROR unknown argument', file=sys.stderr)
        sys.exit(2)
    sys.exit(main())
