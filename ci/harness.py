"""Declared test accounting; functional results and performance evidence stay separate."""

import argparse
from collections import Counter
import json
from pathlib import Path
import subprocess
import sys
import time
import tomllib
from registry_fragments import read as read_fragments

from devperf import StructuralError, budgets, calibration_defaults

CONFIGURATION = 'foundation-fast/gate/default-features+pn-epoch/test-support+pn-records/test-support+pn-wallet/fuzzing+pn-host/development-network'
ROOT = Path(__file__).resolve().parent.parent


def primary_cache_state(root, source, invocation):
    """Classify the primary no-run build from its invocation-bound Cargo receipt."""
    import re
    run = root/'.lane/tier-tests'
    try:
        manifest = json.loads((run/'manifest.json').read_text())
        text = (run/'build.stderr').read_text()
        text = re.sub(chr(27)+r'\[[0-9;]*m', '', text)  # ASCII ESC introduces SGR.
        build = [row for row in manifest['records'] if row['operation'] == 'build']
        if (manifest['source'] != source or manifest['configuration'] != CONFIGURATION
                or manifest['run'] != invocation or len(build) != 1
                or build[0]['outcome'] != 'exit:0'
                or not re.search(r'^\s*Finished .*profile ', text, re.M)):
            return dict(state='unknown', compiled=None)
        compiled = re.findall(r'^\s*Compiling (.+)$', text, re.M)
        return dict(state='cold' if compiled else 'warm', compiled=compiled)
    except (OSError, ValueError, KeyError, TypeError):
        return dict(state='unknown', compiled=None)


def build_cache_state(root, source, invocation):
    """One cache state accounts both invocation-bound compiler configurations."""
    primary = primary_cache_state(root, source, invocation)
    lint = None
    step = None
    try:
        receipt = json.loads((root/'.lane/lint-pass.json').read_text())
        artifacts = receipt['artifacts']
        if (receipt['identity'][:3] == [invocation, source, str(root.resolve())]
                and invocation and receipt['status'] == 0 and artifacts
                and all(type(row['fresh']) is bool for row in artifacts)):
            identities = dict.fromkeys((row['package_id'], row['target']['name'], tuple(row['target']['kind']))
                                       for row in artifacts if not row['fresh'])
            lint = [dict(package=package, target=name, kind=list(kind)) for package,name,kind in identities]
            step = receipt['step']
    except (OSError, ValueError, KeyError, TypeError):
        pass
    compiled = dict(primary=primary['compiled'], lint=lint)
    state = ('cold' if any(compiled.values()) else
             'warm' if all(value is not None for value in compiled.values()) else 'unknown')
    return dict(state=state, compiled=compiled,
                compiling_steps=(['test-build'] if primary['compiled'] else []) + ([step] if lint and step else []))


def source_id():
    started = time.monotonic()
    result = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
    print(f'git rev-parse wall={time.monotonic() - started:.6f}s', flush=True)
    return result


class Registry:
    def __init__(self, rows, declared, properties=None, producer_steps=None):
        self.producer_steps = producer_steps
        self.properties = properties or {}
        self.levels = {}
        self.implementations = {}
        self.tiers = {}
        self.suites = {}
        self.cases = {}
        self.configurations = {}
        self.selection_cases = {}
        destinations = {'level': self.levels, 'implementation': self.implementations,
                        'tier': self.tiers, 'suite': self.suites, 'configuration': self.configurations}
        for row in rows:
            if row.get('kind') not in destinations or not row.get('name'):
                raise StructuralError('unknown or unnamed registry declaration')
            table = destinations[row['kind']]
            if row['name'] in table:
                raise StructuralError('duplicate registry declaration: ' + row['name'])
            table[row['name']] = row
        if set(self.levels) != {'unit', 'public-surface', 'integration', 'doctest'}:
            raise StructuralError('missing level declaration')
        for level in self.levels.values():
            if level.get('budget') not in declared or declared[level['budget']]['category'] != 'case':
                raise StructuralError('unknown level budget')
        for tier in self.tiers.values():
            if 'invocation_budget' in tier and (tier['invocation_budget'] not in declared or declared[tier['invocation_budget']]['category'] != 'aggregate'):
                raise StructuralError('unknown tier invocation budget')
            if tier.get('status') not in {'active', 'held'} or (tier['status'] == 'held' and not tier.get('reason')):
                raise StructuralError('invalid tier declaration')
            if tier.get('case_budget_policy') not in {None, 'declared-suite'}:
                raise StructuralError('unknown tier case budget policy')
            if tier.get('case_budget_policy') and not tier.get('reason'):
                raise StructuralError('tier case budget policy requires a reason')
        for implementation in self.implementations.values():
            if implementation.get('evidence') not in {'pure', 'vendor', 'mock', 'real'}:
                raise StructuralError('unknown implementation evidence class')
        for configuration in self.configurations.values():
            if (not isinstance(configuration.get('package'), str)
                    or not isinstance(configuration.get('target'), str)
                    or type(configuration.get('default_features')) is not bool
                    or configuration.get('profile') != 'gate'
                    or not isinstance(configuration.get('features'), list)
                    or any(not isinstance(feature, str) or not feature for feature in configuration['features'])
                    or configuration['features'] != sorted(set(configuration['features']))):
                raise StructuralError('invalid package configuration: '+configuration['name'])
        by_package = {}
        for configuration in self.configurations.values():
            key = (configuration['package'], configuration['target'], configuration['profile'])
            if configuration['default_features'] and not configuration['features']:
                if key in by_package:
                    raise StructuralError('duplicate default package configuration')
                by_package[key] = configuration['name']
        if any((row['package'], row['target'], row['profile']) not in by_package
               for row in self.configurations.values()):
            raise StructuralError('package configuration lacks explicit default')
        for suite in self.suites.values():
            if suite.get('tier') not in self.tiers or suite.get('status') not in {'active', 'held'}:
                raise StructuralError('unknown suite tier or status')
            if suite['status'] == 'held':
                if suite.get('implementation') or suite.get('cases') or not suite.get('reason'):
                    raise StructuralError('held suite must have no implementation or cases and name its reason')
                continue
            if suite.get('level') not in self.levels:
                raise StructuralError('missing level: ' + suite['name'])
            if suite.get('implementation') not in self.implementations:
                raise StructuralError('unregistered implementation: ' + suite['name'])
            if (suite.get('budget') not in declared or declared[suite['budget']]['category'] != 'suite'
                    or not isinstance(suite.get('cases'), list)
                    or not (suite['cases'] or suite.get('configurations'))):
                raise StructuralError('suite needs budget and nonempty case roster')
            evidence = self.implementations[suite['implementation']]['evidence']
            if self.tiers[suite['tier']]['status'] != 'active':
                raise StructuralError('active suite requires an active tier')
            if evidence == 'real' and suite['tier'] != 'service':
                raise StructuralError('real implementation requires service tier')
            if evidence == 'mock' and suite['budget'] != 'mock-suite':
                raise StructuralError('mock implementation requires mock-suite budget')
            if suite.get('runner') not in {'nextest', 'doctest', 'ci', 'contract', 'benchmark'}:
                raise StructuralError('unknown suite runner')
            tier_budget = self.tiers[suite['tier']].get('case_budget_policy') == 'declared-suite'
            if tier_budget:
                if suite.get('case_budget') not in declared or declared[suite['case_budget']]['category'] != 'case':
                    raise StructuralError('tier requires a declared case budget')
            elif 'case_budget' in suite:
                raise StructuralError('case budget override requires a declared tier policy')
            if 'case_span' in suite and (suite['case_span'] is not True or suite['runner'] != 'nextest'):
                raise StructuralError('case span requires an explicit nextest group')
            overrides=suite.get('case_levels',{})
            reasons=suite.get('case_level_reasons',{})
            if not isinstance(overrides,dict) or not isinstance(reasons,dict) or set(overrides)!=set(reasons) or not set(overrides)<=set(suite['cases']):
                raise StructuralError('case level override lacks a declared case and premise')
            if any(level not in self.levels or not isinstance(reasons[name],str) or not reasons[name].strip() for name,level in overrides.items()):
                raise StructuralError('missing case level or premise')
            case_budgets = suite.get('case_budgets', {})
            budget_reasons = suite.get('case_budget_reasons', {})
            if (not isinstance(case_budgets, dict) or not isinstance(budget_reasons, dict)
                    or set(case_budgets) != set(budget_reasons)
                    or not set(case_budgets) <= set(suite['cases'])):
                raise StructuralError('case budget override lacks a declared case and cost')
            if case_budgets and tier_budget:
                raise StructuralError('case budget cannot override a tier-declared suite budget')
            for case, budget in case_budgets.items():
                if (budget not in declared or declared[budget]['category'] != 'case'
                        or not isinstance(budget_reasons[case], str) or not budget_reasons[case].strip()):
                    raise StructuralError('missing case budget or named cost')
            for case in suite['cases']:
                if not isinstance(case, str) or not case or case in self.cases:
                    raise StructuralError('duplicate or malformed registered case')
                self.cases[case] = dict(suite,level=overrides.get(case,suite['level']))
                if case in case_budgets:
                    self.cases[case]['case_budget'] = case_budgets[case]
            selections = suite.get('configurations', {})
            if not isinstance(selections, dict):
                raise StructuralError('suite configurations must map declared selections')
            for name, cases in selections.items():
                if name not in self.configurations or not isinstance(cases, list) or len(cases) != len(set(cases)) or not cases:
                    raise StructuralError('unknown or empty suite configuration: '+str(name))
                for case in cases:
                    key = (case, name)
                    if not isinstance(case, str) or key in self.selection_cases:
                        raise StructuralError('duplicate or malformed configuration case')
                    self.selection_cases[key] = dict(suite, level=overrides.get(case, suite['level']))
        if not set(self.properties).issubset(self.cases):
            raise StructuralError('unregistered property case')
        threshold = self.tiers.get('fast', {}).get('extended_case_threshold_ms')
        if threshold is not None:
            if not isinstance(threshold, int) or isinstance(threshold, bool) or threshold <= 0:
                raise StructuralError('invalid extended case threshold')
            if self.tiers.get('extended', {}).get('status') != 'active':
                raise StructuralError('allowance placement requires an active extended tier')
            for name, suite in self.cases.items():
                reasons = suite.get('composition_reasons', {})
                if (not isinstance(reasons, dict) or not set(reasons) <= set(suite['cases'])
                        or any(not isinstance(reason, str) or not reason.strip() for reason in reasons.values())):
                    raise StructuralError('composition reason lacks a named case and reason')
                if suite['runner'] == 'nextest':
                    budget = declared[self.case_budget(name)]['budget_ms']
                    if suite['tier'] == 'fast' and 'case_budget' in suite and budget > threshold:
                        raise StructuralError('calibrated case exceeds fast placement threshold: '+name)
                    if suite['tier'] == 'extended' and budget <= threshold and name not in reasons:
                        raise StructuralError('extended case below placement threshold lacks composition reason: '+name)
        for suite in self.suites.values():
            if suite.get('runner') == 'contract' and (suite.get('parent_case') not in self.cases or not suite.get('contract_edition') or not suite.get('claim')):
                raise StructuralError('contract case mapping lacks parent, edition or establishing claim')
        calibration_defaults(declared, self)

    def case(self, name, configuration=CONFIGURATION):
        if configuration == CONFIGURATION or not self.configurations:
            return self.cases[name]
        if configuration not in self.configurations:
            raise StructuralError('unknown package configuration: '+configuration)
        return self.selection_cases[name, configuration]

    def case_budget(self, name, configuration=CONFIGURATION):
        suite = self.case(name, configuration)
        return suite.get('case_budget', self.levels[suite['level']]['budget'])

    def expected(self, runner, configuration=CONFIGURATION):
        if configuration != CONFIGURATION and self.configurations and configuration not in self.configurations:
            raise StructuralError('unknown package configuration: '+configuration)
        cases = self.cases if configuration == CONFIGURATION or not self.configurations else {
            name: suite for (name, selected), suite in self.selection_cases.items() if selected == configuration}
        return {name for name, suite in cases.items() if suite['runner'] == runner}

    def roster(self, runner, observed, configuration=CONFIGURATION):
        actual = list(observed)
        expected = self.expected(runner, configuration)
        if len(actual) != len(set(actual)) or set(actual) != expected:
            raise StructuralError(f'{runner}/{configuration}: case inventory differs; missing={sorted(expected-set(actual))} extra={sorted(set(actual)-expected)}')

    def aggregate_budgets(self, tier):
        budget = self.tiers[tier].get('invocation_budget')
        return [budget] if budget and tier != 'fast' else ['test-command', 'gate']

    def producing_step(self, name, configuration=CONFIGURATION):
        """Join the runner to the declared gate command, not the receipt's claim."""
        if configuration != CONFIGURATION and self.configurations:
            return 'test-evidence'
        suite = self.case(name)
        runner = suite['runner']
        if runner == 'contract':
            return self.producing_step(suite['parent_case'])
        if runner == 'benchmark':
            return 'benchmarks'
        if runner in {'nextest', 'doctest'}:
            import shlex
            from build_graph import roster
            tier = self.tiers[suite['tier']].get('execution_tier', suite['tier'])
            matches = []
            for step, command in roster(ROOT):
                argv = shlex.split(command)
                if 'ci/run_tests.py' in argv and argv[argv.index('ci/run_tests.py')+1] == tier:
                    matches.append(step)
                if tier == 'fast' and 'ci/discipline.py' in argv and argv[argv.index('ci/discipline.py')+1] == 'tests':
                    matches.append(step)
            if len(matches) != 1:
                raise StructuralError('tier has no unique execution step: '+suite['tier'])
            return matches[0]
        if self.producer_steps is None:
            import shlex
            from build_graph import roster
            self.producer_steps = {}
            for step, command in roster(ROOT):
                argv = shlex.split(command)
                if 'ci/run_ci.py' in argv:
                    module = argv[argv.index('ci/run_ci.py')+1]
                    if module in self.producer_steps:
                        raise StructuralError('ambiguous case producing step: '+module)
                    self.producer_steps[module] = step
        module = name.removeprefix('ci::').split('.')[0]
        if module not in self.producer_steps:
            raise StructuralError('unregistered case producing step: '+name)
        return self.producer_steps[module]

    def join(self, record, source, configuration=CONFIGURATION):
        from properties import validate
        validate(record, self.properties)
        name = record.get('operation')
        selected = configuration != CONFIGURATION and bool(self.configurations)
        cases = self.selection_cases if selected else self.cases
        key = (name, configuration) if selected else name
        if key not in cases:
            raise StructuralError(f'unregistered case: {name}')
        suite = cases[key]
        implementation = self.implementations[suite['implementation']]
        budget = self.case_budget(name, configuration)
        fields = dict(source=source, configuration=configuration, level=suite['level'], step=self.producing_step(name, configuration),
                      suite=suite['name'], implementation=suite['implementation'], tier=suite['tier'],
                      evidence=implementation['evidence'], budget=budget,
                      applicable_budgets=[budget, suite['budget'], *self.aggregate_budgets(suite['tier'])])
        if selected:
            selection = self.configurations[configuration]
            fields.update({key: selection[key] for key in ('package', 'target', 'default_features', 'features', 'profile')})
            fields['invocation'] = __import__('os').environ.get('PN_BUILDGRAPH_RUN')
        fields.update({key: suite[key] for key in ('contract_edition', 'claim', 'claim_owner', 'parent_case') if key in suite})
        for key, value in fields.items():
            if key in record and record[key] != value:
                raise StructuralError(f'{name}: stale or misreported {key}')
        return {**record, **fields, 'scope': 'case'}

    def suite_event(self, name, duration_ms, outcome, source):
        suite = self.suites[name]
        impl = self.implementations[suite['implementation']]
        return dict(operation='suite::'+name, scope='suite', suite=name, level=suite['level'],
                    implementation=suite['implementation'], tier=suite['tier'], evidence=impl['evidence'],
                    source=source, configuration=CONFIGURATION, budget=suite['budget'],
                    applicable_budgets=[suite['budget'], *self.aggregate_budgets(suite['tier'])], duration_ms=duration_ms,
                    outcome=outcome, owner='foundation implementer')

    def matrix(self, records, source):
        for record in records:
            if record.get('source') != source:
                raise StructuralError('stale or misreported source')
            if record.get('configuration') not in {CONFIGURATION, *self.configurations}:
                raise StructuralError('stale or misreported configuration')
            if record.get('scope') == 'suite':
                suite = self.suites.get(record.get('suite'))
                if not suite or suite['status'] != 'active':
                    raise StructuralError('unregistered suite result')
                for key in ('level', 'implementation', 'tier', 'budget'):
                    if record.get(key) != suite[key]:
                        raise StructuralError('misreported suite ' + key)
        cases = [r for r in records if r.get('scope') == 'case']
        identities = [(r['operation'], r['configuration']) for r in cases]
        expected = {(name, CONFIGURATION) for name in self.cases} | set(self.selection_cases)
        if len(cases) != len(expected) or set(identities) != expected:
            raise StructuralError('dropped or duplicate suite case')
        if any('step' not in row for row in cases):
            raise StructuralError('case receipt lacks producing step')
        joined = [self.join(r, source, r['configuration']) for r in cases]
        from build_graph_evidence import held_service, retained_service
        if any(r.get('retained') and not retained_service(r, Path.cwd()) for r in joined):
            raise StructuralError('invalid retained service evidence')
        if any(r['outcome'] not in {'passed', 'failed'} and not held_service(r, Path.cwd()) for r in joined):
            raise StructuralError('ignored or incomplete required test')
        result = []
        for suite in self.suites.values():
            for configuration in [CONFIGURATION, *suite.get('configurations', {})]:
                configured_cases = suite['cases'] if configuration == CONFIGURATION else suite['configurations'][configuration]
                matching = [r for r in joined if r['suite'] == suite['name'] and r['configuration'] == configuration]
                row = dict(source=source, configuration=configuration, suite=suite['name'],
                       implementation=suite.get('implementation') or None, tier=suite['tier'],
                       contract_edition=suite.get('contract_edition'))
                if 'observation' in suite:
                    row['observation'] = suite['observation']
                    row['property_observations'] = [dict(operation=r['operation'], seed=r['seed'], consumer=r.get('seed_consumer'))
                                                    for r in matching if 'seed' in r]
                if suite['status'] == 'held':
                    result.append({**row, 'status': 'held', 'reason': suite['reason'], 'expected': 0, 'observed': 0})
                else:
                    outcomes = Counter(r['outcome'] for r in matching)
                    result.append({**row, 'status': 'failed' if outcomes['failed'] else ('held' if outcomes['held'] else 'passed'),
                                   'expected': len(configured_cases), 'observed': sum(r['outcome'] in {'passed', 'failed'} and not r.get('retained', False) for r in matching), 'outcomes': dict(outcomes),
                                   'retained': [dict(operation=r['operation'], source=r['execution_source']) for r in matching if r.get('retained')],
                                   'holds': [dict(operation=r['operation'], hold=r['hold'], reason=r['reason']) for r in matching if r['outcome']=='held']})
        for tier in self.tiers.values():
            if tier['status'] == 'held':
                result.append(dict(source=source, configuration=CONFIGURATION, suite=None, implementation=None,
                                   contract_edition=None, tier=tier['name'], status='held', reason=tier['reason']))
        return result


def load(*, selected_service=False):
    from properties import declarations
    properties = {} if selected_service else declarations()
    return Registry(read_fragments(ROOT, 'harness-registry')['rows'], budgets(ROOT/'docs/inputs/devperf-budgets.toml'), properties)


def passing_editions(matrix):
    editions = {}
    for row in matrix:
        if row['status'] == 'passed' and row['contract_edition']:
            implementations = editions.setdefault(row['contract_edition'], {})
            implementation = row['implementation']
            if not implementation:
                raise StructuralError('passing contract edition lacks implementation')
            implementations[implementation] = implementations.get(implementation, 0) + 1
    return editions


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--matrix', action='store_true')
    args = parser.parse_args()
    try:
        registry = load()
        if args.matrix:
            paths = [Path('.lane/performance-events.jsonl'), Path('.lane/harness-benchmarks.jsonl'), *sorted(Path('.lane').glob('harness-ci-*.jsonl'))]
            records = [json.loads(line) for path in paths for line in path.read_text().splitlines()]
            matrix = registry.matrix(records, source_id())
            Path('.lane/harness-matrix.json').write_text(json.dumps({'schema': 1, 'rows': matrix}, indent=2)+'\n')
            counts = Counter(row['status'] for row in matrix)
            editions = passing_editions(matrix)
            print(f'HARNESS-MATRIX cases={len(registry.cases)} passed={counts["passed"]} failed={counts["failed"]} held={counts["held"]} passed_by_edition={json.dumps(editions, sort_keys=True, separators=(",", ":"))} artifact=.lane/harness-matrix.json')
            return int(bool(counts['failed']))
        print(f'HARNESS-REGISTRY levels={len(registry.levels)} suites={len(registry.suites)} implementations={len(registry.implementations)} cases={len(registry.cases)} configurations={len(registry.configurations)} selection_cases={len(registry.selection_cases)}')
        return 0
    except (ValueError, KeyError, TypeError, OSError) as error:
        print(f'HARNESS-STRUCTURAL-ERROR {error}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())
