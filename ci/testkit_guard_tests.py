"""Synthetic Cargo selections for the existing development guard."""

from pathlib import Path
import subprocess
import tempfile
import unittest
import re

from devperf import StructuralError
from testkit_guard import (EXTERNAL_SUPPORT_FEATURES, PN_COMMON_SOURCE,
                           check_resolved_selections, check_selection,
                           selection_role, validate)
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
    packages.extend({'name': name, 'id': name, 'source': PN_COMMON_SOURCE,
                     'features': dict(features)}
                    for name, features in EXTERNAL_SUPPORT_FEATURES.items())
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
            external_feature_classes = EXTERNAL_SUPPORT_FEATURES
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
                StructuralError, '^pn: pinned support source unmatched: cli-common$'):
            check_selection('pn', False, ('external',),
                            tree.replace(git_display, git_display[:-1] + '0'),
                            package_sources=sources, feature_classes=FEATURES,
                            package_classes=PACKAGES, external_feature_classes=support)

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
                                      feature_classes=classes, package_classes=roles)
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
