"""Synthetic Cargo selections for the existing development guard."""

from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest
import re

from source_sites import StructuralError
from testkit_guard import (EXTERNAL_SOURCES, EXTERNAL_FEATURES,
                           PN_COMMON_SOURCE, PN_TRANSPORT_SOURCE,
                           REGISTRY_DEVELOPMENT,
                           check_resolved_selections, check_selection,
                           registry_development_packages, selection_role, validate)
from wallet_boundary import selected_tree


FEATURES = {
    'pn': {name: 'production' for name in (
        'default', 'direct', 'transitive', 'build', 'strong', 'weak',
        'activate', 'renamed', 'external')},
    'pn-epoch': {'default': 'production', 'test-support': 'development-only'},
}
PACKAGES = {'pn': 'production', 'pn-epoch': 'production', 'wrapper': 'production'}


def metadata():
    packages = [{'name': 'pn', 'id': 'pn',
                 'manifest_path': '/fixture/packages/pn/Cargo.toml',
                 'features': {'fixture': []}}]
    packages.extend({'name': name, 'id': name, 'source': EXTERNAL_SOURCES[name],
                     'features': dict(features)}
                    for name, features in EXTERNAL_FEATURES.items())
    return {'workspace_root': '/fixture', 'workspace_members': ['pn'],
            'packages': packages}


class GuardTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temporary = tempfile.TemporaryDirectory()
        cls.root = Path(cls.temporary.name)
        manifests = {
            '.': '[workspace]\nmembers = ["prod", "wrapper", "support"]\nexclude = ["mock", "external"]\nresolver = "3"\n',
            'prod': '''[package]
name = "pn"
version = "0.1.0"
edition = "2024"
[features]
default = ["dep:default_edge"]
direct = ["dep:direct_mock"]
transitive = ["dep:wrapper"]
build = ["dep:build_mock"]
strong = ["dep:support", "support/test-support"]
weak = ["support?/test-support"]
activate = ["dep:support"]
renamed = ["dep:renamed_mock"]
external = ["dep:external_support", "external_support/observation-test-hook"]
[dependencies]
default_edge = { package = "pn-epoch", path = "../support", optional = true }
support = { package = "pn-epoch", path = "../support", optional = true, default-features = false }
direct_mock = { package = "pn-testkit", path = "../mock", optional = true }
wrapper = { path = "../wrapper", optional = true }
renamed_mock = { package = "pn-testkit", path = "../mock", optional = true }
external_support = { package = "cli-common", path = "../external", optional = true, default-features = false }
[build-dependencies]
build_mock = { package = "pn-testkit", path = "../mock", optional = true }
''',
            'wrapper': '[package]\nname = "wrapper"\nversion = "0.1.0"\nedition = "2024"\n[dependencies]\npn-testkit = { path = "../mock" }\n',
            'support': '[package]\nname = "pn-epoch"\nversion = "0.1.0"\nedition = "2024"\n[features]\ndefault = ["test-support"]\ntest-support = []\n',
            'mock': '[package]\nname = "pn-testkit"\nversion = "0.1.0"\nedition = "2024"\n',
            'external': '[package]\nname = "cli-common"\nversion = "0.1.0"\nedition = "2024"\n[features]\nobservation-test-hook = []\n',
        }
        for directory, content in manifests.items():
            home = cls.root / directory
            home.mkdir(exist_ok=True)
            (home / 'Cargo.toml').write_text(content)
            if directory != '.':
                (home / 'src').mkdir()
                (home / 'src/lib.rs').write_text('')
        subprocess.run(['cargo', 'generate-lockfile', '--offline'], cwd=cls.root,
                       check=True, capture_output=True)
        cls.sources = {name: str(cls.root / directory) for name, directory in (
            ('pn', 'prod'), ('pn-epoch', 'support'), ('wrapper', 'wrapper'),
            ('pn-testkit', 'mock'), ('cli-common', 'external'))}

    @classmethod
    def tearDownClass(cls):
        cls.temporary.cleanup()

    def selection(self, defaults=False, requested=()):
        return selected_tree(self.root, 'pn', defaults, requested,
                             'all', feature_edges=True)

    def refused(self, expected, *, defaults=False, requested=(),
                package_classes=PACKAGES, external_feature_classes=None):
        if external_feature_classes is None:
            external_feature_classes = EXTERNAL_FEATURES
        with self.assertRaisesRegex(StructuralError, '^' + re.escape('pn: '+expected) + '$'):
            check_selection('pn', defaults, requested,
                            self.selection(defaults, requested),
                            package_sources=self.sources, feature_classes=FEATURES,
                            package_classes=package_classes,
                            external_feature_classes=external_feature_classes)

    def test_direct_production_edge(self):
        self.refused('development-only package reached: pn-testkit', requested=('direct',))

    def test_transitive_production_edge(self):
        self.refused('development-only package reached: pn-testkit', requested=('transitive',))

    def test_first_party_development_package(self):
        foreign = ('pn v0.1.0 (' + self.sources['pn'] + ') features=\n'
                   'wrapper v0.1.0 (/foreign/wrapper) features=\n')
        check_selection('pn', False, ('transitive',), foreign,
                        package_sources=self.sources, feature_classes=FEATURES,
                        package_classes=PACKAGES | {'wrapper': 'development-only'})
        with self.assertRaisesRegex(StructuralError, '^pn: root source unmatched$'):
            check_selection('pn', False, ('transitive',),
                            foreign.replace(self.sources['pn'], '/foreign/pn'),
                            package_sources=self.sources, feature_classes=FEATURES,
                            package_classes=PACKAGES | {'wrapper': 'development-only'})
        self.refused('development-only package reached: wrapper',
                     requested=('transitive',),
                     package_classes=PACKAGES | {'wrapper': 'development-only'})

    def test_oracle_mock_production_reachability(self):
        classes = FEATURES | {
            'pn-host': {'oracle-mock': 'development-only'},
            'pn-oracle-mock': {},
        }
        roles = PACKAGES | {'pn-host': 'production',
                            'pn-oracle-mock': 'development-only'}
        mock_source = str(self.root / 'packages/oracle-mock')
        host_source = str(self.root / 'packages/host')
        sources = self.sources | {'pn-oracle-mock': mock_source, 'pn-host': host_source}
        root = f'pn v0.1.0 ({self.sources["pn"]}) features=direct\n'
        direct = root + f'pn-oracle-mock v0.1.0 ({mock_source}) features=\n'
        with self.assertRaisesRegex(StructuralError,
                                    '^pn: development-only package reached: pn-oracle-mock$'):
            check_selection('pn', False, ('direct',), direct, package_sources=sources,
                            feature_classes=classes, package_classes=roles)
        forwarded = root + f'pn-host v0.1.0 ({host_source}) features=oracle-mock\n'
        with self.assertRaisesRegex(StructuralError,
                                    '^pn: development-only feature reached: pn-host/oracle-mock$'):
            check_selection('pn', False, ('direct',), forwarded, package_sources=sources,
                            feature_classes=classes, package_classes=roles)
        self.assertEqual(selection_role('pn-host', ('oracle-mock',), classes, roles),
                         'development-only')
        port_source = str(self.root / 'packages/oracle-consumer')
        port_tree = root + f'pn-oracle-consumer v0.1.0 ({port_source}) features=\n'
        check_selection('pn', False, ('direct',), port_tree,
                        package_sources=sources | {'pn-oracle-consumer': port_source},
                        feature_classes=classes | {'pn-oracle-consumer': {}},
                        package_classes=roles | {'pn-oracle-consumer': 'production'})
        self.assertEqual(selection_role('pn-oracle-consumer', (),
                                        classes | {'pn-oracle-consumer': {}},
                                        roles | {'pn-oracle-consumer': 'production'}),
                         'production')

    def test_build_edge(self):
        self.refused('development-only package reached: pn-testkit', requested=('build',))

    def test_default_optional_support(self):
        self.refused('development-only feature reached: pn-epoch/test-support',
                     defaults=True)

    def test_strong_forwarding(self):
        self.refused('development-only feature reached: pn-epoch/test-support',
                     requested=('strong',))

    def test_activated_weak_forwarding(self):
        self.refused('development-only feature reached: pn-epoch/test-support',
                     requested=('weak', 'activate'))

    def test_external_development_feature(self):
        support = {'pn-testkit': {}, 'cli-common': {
            'observation-test-hook': 'development-only'}}
        self.refused('development-only feature reached: cli-common/observation-test-hook',
                     requested=('external',), external_feature_classes=support)
        git_url, git_commit = PN_COMMON_SOURCE.removeprefix('git+').rsplit('#', 1)
        git_display = f'{git_url}#{git_commit[:8]}'
        tree = (f'pn v0.1.0 ({self.sources["pn"]}) features=external\n'
                f'cli-common v0.1.0 ({git_display}) '
                'features=observation-test-hook\n')
        sources = self.sources | {'cli-common': PN_COMMON_SOURCE}
        with self.assertRaisesRegex(
                StructuralError,
                '^pn: development-only feature reached: cli-common/observation-test-hook$'):
            check_selection('pn', False, ('external',), tree,
                            package_sources=sources, feature_classes=FEATURES,
                            package_classes=PACKAGES, external_feature_classes=support)
        with self.assertRaisesRegex(
                StructuralError, '^pn: pinned external source unmatched: cli-common$'):
            check_selection('pn', False, ('external',),
                            tree.replace(git_display, git_display[:-1] + '0'),
                            package_sources=sources, feature_classes=FEATURES,
                            package_classes=PACKAGES, external_feature_classes=support)

    def test_external_transport_pin_and_test_support(self):
        source, revision = PN_TRANSPORT_SOURCE.removeprefix('git+').rsplit('#', 1)
        display = f'{source}#{revision[:8]}'
        tree = (f'pn v0.1.0 ({self.sources["pn"]}) features=external\n'
                f'pn-cbor-serde v0.1.0 ({display}) features=test-support\n')
        sources = self.sources | {'pn-cbor-serde': PN_TRANSPORT_SOURCE}
        with self.assertRaisesRegex(
                StructuralError,
                '^pn: development-only feature reached: pn-cbor-serde/test-support$'):
            check_selection('pn', False, ('external',), tree,
                            package_sources=sources, feature_classes=FEATURES,
                            package_classes=PACKAGES)
        with self.assertRaisesRegex(
                StructuralError, '^pn: pinned external source unmatched: pn-cbor-serde$'):
            check_selection('pn', False, ('external',),
                            tree.replace(display, display[:-1] + '0'),
                            package_sources=sources, feature_classes=FEATURES,
                            package_classes=PACKAGES)

    def test_maximal_selection_and_minimal_refusal(self):
        root_source = str(self.root / 'packages/pn')
        classes = {'pn': {'default': 'production', 'direct': 'production',
                          'test-support': 'development-only'},
                   'pn-verification': {}}
        roles = {'pn': 'production', 'pn-verification': 'development-only'}
        data = {'workspace_root': str(self.root),
                'workspace_members': ['pn', 'pn-verification'],
                'packages': [
                    {'name': 'pn', 'id': 'pn',
                     'manifest_path': str(self.root / 'packages/pn/Cargo.toml'),
                     'features': {'default': [], 'direct': [], 'test-support': []}},
                    {'name': 'pn-verification', 'id': 'pn-verification',
                     'manifest_path': str(self.root / 'packages/pn-verification/Cargo.toml'),
                     'features': {}},
                    {'name': 'pn-testkit', 'id': 'pn-testkit',
                     'source': self.sources['pn-testkit']}],
                }
        calls = []

        def tree_reader(root, owner, defaults, requested, target, *, feature_edges):
            calls.append((owner, defaults, requested, target, feature_edges))
            tree = f'pn v0.1.0 ({root_source}) features=\n'
            if 'direct' in requested:
                tree += f'pn-testkit v0.1.0 ({self.sources["pn-testkit"]}) features=\n'
            return tree

        with self.assertRaisesRegex(
                StructuralError,
                "^pn: minimal refusing selection defaults=False features=\\('direct',\\): "
                'pn: development-only package reached: pn-testkit$'):
            check_resolved_selections(data, self.root, tree_reader=tree_reader,
                                      feature_classes=classes, package_classes=roles,
                                      registry_classes={})
        self.assertEqual(calls, [
            ('pn', True, ('direct',), 'all', True),
            ('pn', False, (), 'all', True),
            ('pn', True, (), 'all', True),
            ('pn', False, ('direct',), 'all', True),
        ])

    def test_dormant_weak_forwarding(self):
        check_selection('pn', False, ('weak',), self.selection(False, ('weak',)),
                        package_sources=self.sources, feature_classes=FEATURES,
                        package_classes=PACKAGES)

    def test_renamed_dependency(self):
        self.refused('development-only package reached: pn-testkit',
                     requested=('renamed',))

    def test_development_feature_classifies(self):
        self.assertEqual(selection_role('pn-epoch', ('test-support',), FEATURES,
                                        PACKAGES), 'development-only')

    def test_ordinary_production_feature(self):
        check_selection('pn', False, (), self.selection(),
                        package_sources=self.sources, feature_classes=FEATURES,
                        package_classes=PACKAGES)

    def test_missing_and_extra_package_class(self):
        data = metadata()
        with self.assertRaisesRegex(StructuralError, 'package role inventory'):
            validate(data, {'pn': {'fixture': 'production'}},
                     {'pn': 'production', 'foreign': 'production'})
        with self.assertRaisesRegex(StructuralError, 'package role inventory'):
            validate(data, {'pn': {'fixture': 'production'}}, {})

    def test_missing_and_extra_feature_class(self):
        data = metadata()
        with self.assertRaisesRegex(StructuralError, 'unclassified feature'):
            validate(data, {'pn': {}}, {'pn': 'production'})
        with self.assertRaisesRegex(StructuralError, 'absent classified feature'):
            validate(data, {'pn': {'fixture': 'production', 'foreign': 'production'}},
                     {'pn': 'production'})

    def test_registry_development_source_and_reachability(self):
        root = Path(__file__).resolve().parent.parent
        locked = tomllib.loads((root / 'Cargo.lock').read_text())['package']
        expected = {('criterion', '0.8.2'), ('criterion-plot', '0.8.2'),
                    ('proptest', '1.12.0'), ('rusty-fork', '0.3.1'),
                    ('dhat', '0.3.3')}
        rows = [package for package in locked
                if (package['name'], package['version']) in expected]
        self.assertEqual(len(rows), len(expected))
        data = {'packages': [dict(package) for package in rows]}
        classes = registry_development_packages(root, data)
        self.assertEqual(set(REGISTRY_DEVELOPMENT), expected)
        for package in rows:
            name = package['name']
            tree = (f'pn v0.1.0 ({self.sources["pn"]}) features=\n'
                    f'{name} v{package["version"]} ({package["source"]}) features=\n')
            with self.assertRaisesRegex(StructuralError,
                                        f'^pn: development-only package reached: {name}$'):
                check_selection('pn', False, (), tree, package_sources=self.sources,
                                feature_classes=FEATURES, package_classes=PACKAGES,
                                registry_classes=classes)
        criterion = next(package for package in rows if package['name'] == 'criterion')
        tree = (f'pn v0.1.0 ({self.sources["pn"]}) features=\n'
                f'criterion v{criterion["version"]} ({criterion["source"]}) features=\n')
        with self.assertRaisesRegex(StructuralError,
                                    '^pn: classified registry source unmatched: criterion$'):
            check_selection('pn', False, (), tree.replace(criterion['source'],
                            'registry+https://foreign.invalid/index'),
                            package_sources=self.sources, feature_classes=FEATURES,
                            package_classes=PACKAGES, registry_classes=classes)
        with self.assertRaisesRegex(StructuralError, 'classified registry source unmatched'):
            registry_development_packages(root, {'packages': data['packages'][1:]})

    def test_direct_fuzz_manifest_classifies_locked_tool(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            manifest = root / 'packages/pn/fuzz/Cargo.toml'
            manifest.parent.mkdir(parents=True)
            (root / 'Cargo.toml').write_text('[workspace]\nexclude=["packages/pn/fuzz"]\n')
            (root / 'packages/pn/Cargo.toml').write_text('[package]\nname="pn"\nversion="0.1.0"\n')
            manifest.write_text('[package]\nname="pn-fuzz"\n'
                                '[package.metadata]\ncargo-fuzz=true\n'
                                '[workspace]\n[dependencies]\n'
                                'fuzz-tool="1"\npn={path=".."}\n')
            source = 'registry+https://github.com/rust-lang/crates.io-index'
            (root / 'Cargo.lock').write_text(
                'version = 3\n[[package]]\nname = "fuzz-tool"\n'
                f'version = "1.0.0"\nsource = "{source}"\n')
            data = {'packages': [{'name': 'fuzz-tool', 'version': '1.0.0',
                                  'source': source}]}
            classes = registry_development_packages(root, data, test_packages=set())
            tree = (f'pn v0.1.0 ({self.sources["pn"]}) features=\n'
                    f'fuzz-tool v1.0.0 ({source}) features=\n')
            with self.assertRaisesRegex(StructuralError,
                                        '^pn: development-only package reached: fuzz-tool$'):
                check_selection('pn', False, (), tree, package_sources=self.sources,
                                feature_classes=FEATURES, package_classes=PACKAGES,
                                registry_classes=classes)
            (root / 'Cargo.lock').write_text(
                (root / 'Cargo.lock').read_text() +
                '[[package]]\nname = "fuzz-tool"\nversion = "2.0.0"\n'
                f'source = "{source}"\n')
            with self.assertRaisesRegex(StructuralError, 'ambiguous locked fuzz package'):
                registry_development_packages(root, data, test_packages=set())
