"""Inventory and meter unittest cases, preserving the unittest verdict."""

import json
from contextlib import contextmanager
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import tomllib
import unittest

from devperf import StructuralError, budgets, report
from harness import CONFIGURATION, load, source_id
from run_tests import event, join_case


def flatten(suite):
    for test in suite:
        if isinstance(test, unittest.TestSuite):
            yield from flatten(test)
        else:
            yield test


def publish_wallet(source, destination):
    """Publish a complete step-owned artifact without exposing partial bytes."""
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=destination.parent, prefix=destination.name+'.', suffix='.tmp', delete=False) as output:
            temporary = Path(output.name)
            with source.open('rb') as input_stream:
                shutil.copyfileobj(input_stream, output)
        os.replace(temporary, destination)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def isolated_wallet(module):
    """Commit objects supply the whole input; the moving parent is not an input."""
    return isolated_runtime(module, 'wallet-conformance', 'PN_WALLET_CONFORMANCE_ISOLATED',
                            ('wallet-rpc-compile-fail.log',))


def isolated_host(module):
    """Host refusal probes own their source tree, compiler and service instance."""
    return isolated_runtime(module, 'host-observation-runtime', 'PN_HOST_RUNTIME_ISOLATED',
                            ('host-statement-compile-fail.log',))


def oracle_mock_service():
    """Run the selected Rust service suite in one isolated PostgreSQL fixture."""
    from build_graph import cancellable
    from host_postgresql import start, stop
    if os.environ.get('PN_ORACLE_MOCK_ISOLATED') == '1':
        from run_tests import package_selections
        fixture = Path(os.environ['PN_HOST_TEST_ROOT'])
        started = time.monotonic()
        try:
            start(fixture)
            registry = load(selected_service=True)
            cases = package_selections(Path('.lane/oracle-mock-service'), registry, source_id(),
                only={'pn-verification/gate/oracle-mock-service'}, test_target='oracle_mock_service')
            example = cancellable(['cargo', 'run', '-p', 'pn-verification', '--example',
                                   'reading_movements', '--no-default-features',
                                   '--features', 'oracle-mock-service', '--offline', '--locked',
                                   '--profile', 'gate'])
            if example.returncode:
                raise StructuralError('oracle mock service example failed')
            receipt = dict(source=source_id(), configuration='pn-verification/gate/oracle-mock-service',
                fixture='pn-host/oracle-mock/v1; runtime=pn_mock_runtime; owner=separate',
                example='reading_movements:passed',
                wall_ms=(time.monotonic() - started) * 1000,
                unavailable=['per-case CPU', 'retired nextest policy'],
                cases=[dict(name=case['operation'], outcome=case['outcome'],
                            duration_ms=case['duration_ms'], budget=case['budget'],
                            source=case['source'], configuration=case['configuration'])
                       for case in cases])
            Path('.lane/oracle-mock-service-receipt.json').write_text(
                json.dumps(receipt, sort_keys=True, indent=2)+'\n')
            print('ORACLE-MOCK-SERVICE-RECEIPT '+json.dumps(receipt, sort_keys=True), flush=True)
            return 0
        finally:
            stop(fixture)
    from isolation import workspace, cargo_environment
    root = Path.cwd()
    source = source_id()
    with workspace(root, 'oracle-mock-service', source) as (tree, target):
        env = dict(os.environ, CARGO_TARGET_DIR=str(target),
                   PN_HOST_TEST_ROOT=str(tree/'.lane/pg'), PN_ORACLE_MOCK_ISOLATED='1')
        env.update(cargo_environment(tree))
        try:
            result = cancellable([sys.executable, '-B', 'ci/run_ci.py', 'oracle-mock-service'],
                                 cwd=tree, env=env)
        finally:
            if (Path(env['PN_HOST_TEST_ROOT'])/'data/postmaster.pid').exists():
                stopped = cancellable([sys.executable, '-B', 'ci/host_postgresql.py', 'stop',
                                       '--root', env['PN_HOST_TEST_ROOT']], cwd=tree, env=env)
                if stopped.returncode:
                    raise StructuralError('isolated oracle mock service cleanup failed')
        path = tree/'.lane/oracle-mock-service-receipt.json'
        if path.exists():
            publish_wallet(path, root/'.lane/oracle-mock-service-receipt.json')
        print(f'ISOLATED-SUITE source={source} inputs=commit clean=true target=separate handback=atomic', flush=True)
        return result.returncode


def isolated_runtime(module, name, marker, logs):
    """Run a required suite from commit objects and publish its owned outputs."""
    from isolation import import_base, workspace
    root = Path.cwd()
    source = os.environ.get('PN_GATE_SOURCE') or source_id()
    if 'PN_IMPORT_BASE' in os.environ:
        os.environ['PN_IMPORT_BASE'] = import_base(root, source, os.environ['PN_IMPORT_BASE'])
    with workspace(root, name, source) as (tree, target):
        return isolated_suite(module, name, marker, logs, root, source, tree, target)


def isolated_suite(module, name, marker, logs, root, source, tree, target):
    from build_graph import cancellable
    from isolation import cargo_environment
    prefix = 'ISOLATED-SUITE'
    env = dict(os.environ, CARGO_TARGET_DIR=str(target),
               PN_FLAKE_LEDGER=str(target/'gate-flakes.jsonl'),
               PN_OBSERVE_ARTIFACT_DIR=str(tree/'.lane/observations'))
    env.update(cargo_environment(tree))
    env[marker] = '1'
    env['PN_CI_ISOLATED'] = module
    env['PN_GATE_BUILD_TARGET'] = str(Path(os.environ['CARGO_TARGET_DIR']).resolve())
    if module == 'test_observe_runtime':
        env['PN_OBSERVATION_RECIPE_ROOT'] = str(root/'.lane/observation-recipes')
    if module == 'test_host_runtime':
        env['PN_HOST_TEST_ROOT'] = str(tree/'.lane/pg')
    try:
        result = cancellable([sys.executable, '-B', 'ci/run_ci.py', module], cwd=tree, env=env)
    finally:
        if module == 'test_host_runtime' and (Path(env['PN_HOST_TEST_ROOT'])/'data/postmaster.pid').exists():
            # The adapter reaps an interrupted child before returning. A daemon
            # can outlive that child, so cleanup is owned by this outer boundary.
            stopped = cancellable([sys.executable, '-B', 'ci/host_postgresql.py', 'stop',
                                   '--root', env['PN_HOST_TEST_ROOT']], cwd=tree, env=env)
            if stopped.returncode:
                raise StructuralError('isolated host service cleanup failed')
    outputs = (f'harness-ci-{module}.jsonl', *logs)
    for filename, destination in (*((item,item) for item in outputs),
                                  ('performance-findings.jsonl', name+'-findings.jsonl')):
        path = tree/'.lane'/filename
        if path.exists(): publish_wallet(path, root/'.lane'/destination)
    print(f'{prefix} source={source} inputs=commit clean=true target=separate handback=atomic', flush=True)
    return result.returncode


@contextmanager
def fixture_environment():
    """Restore the enclosing declaration after fixtures finish, even on failure."""
    from build_graph import DECLARATION_VARIABLES
    saved = {name:os.environ[name] for name in DECLARATION_VARIABLES if name in os.environ}
    try:
        for name in DECLARATION_VARIABLES:
            os.environ.pop(name,None)
        yield
    finally:
        for name in DECLARATION_VARIABLES:
            os.environ.pop(name,None)
        os.environ.update(saved)


def main(module):
    if (os.environ.get('PN_GATE_PARALLEL') == '1' or os.environ.get('PN_CALIBRATION') == '1') and os.environ.get('PN_CI_ISOLATED') != module:
        if module == 'test_wallet_boundary':
            return isolated_wallet(module)
        if module == 'test_host_runtime':
            return isolated_host(module)
        return isolated_runtime(module, 'ci-'+module, 'PN_CI_CHILD', ())
    with fixture_environment():
        return run_suite(module)


def run_suite(module):
    registry = load()
    source = source_id()
    suite_name = 'ci::' + module
    declared = registry.suites[suite_name]
    suite = unittest.defaultTestLoader.loadTestsFromName(module)
    inventory = ['ci::'+test.id() for test in flatten(suite)]
    if len(inventory) != len(set(inventory)) or set(inventory) != set(declared['cases']):
        raise StructuralError('CI inventory differs from declared suite cases')
    from flake_ledger import Session
    ledger = Session(source)
    records = []
    from build_graph_evidence import SERVICE_CASE, service_selection, retained_service_source, remember_service
    if SERVICE_CASE in inventory:
        selection = service_selection(Path.cwd(), os.environ.get('PN_BUILDGRAPH_ADMISSION') == '1')
        print('BUILD-SERVICE-SELECTION '+json.dumps(selection | dict(source=source, admission=os.environ.get('PN_BUILDGRAPH_ADMISSION', '0')), sort_keys=True), flush=True)
        if not selection['run']:
            raw = event(SERVICE_CASE, registry.case_budget(SERVICE_CASE), None,
                        'held', source, CONFIGURATION)
            raw.update(hold=selection['hold'], reason=selection['reason'], selection_inputs=selection['inputs'])
            prior = retained_service_source(selection, CONFIGURATION)
            if prior:
                raw.update(outcome='passed', retained=True, execution_source=prior)
                print('BUILD-SERVICE-RETAINED '+json.dumps(dict(case=SERVICE_CASE, source=source, execution_source=prior, inputs=selection['inputs']), sort_keys=True), flush=True)
            records.append(join_case(registry, raw, source, CONFIGURATION))
            suite = unittest.TestSuite(test for test in flatten(suite) if 'ci::'+test.id() != SERVICE_CASE)

    class Result(unittest.TextTestResult):
        def startTest(self, test):
            from calibrate import case_usage
            self.cpu_started = case_usage()
            self.started = time.monotonic()
            self.outcome = 'passed'
            self.failure_text = ''
            ledger.begin('ci::'+test.id())
            os.environ['PN_GATE_CASE'] = 'ci::'+test.id()
            super().startTest(test)

        def addFailure(self, test, err):
            self.outcome = 'failed'
            self.failure_text = self._exc_info_to_string(err, test)
            super().addFailure(test, err)

        def addError(self, test, err):
            self.outcome = 'failed'
            self.failure_text = self._exc_info_to_string(err, test)
            super().addError(test, err)

        def addSkip(self, test, reason):
            self.outcome = 'ignored'
            super().addSkip(test, reason)

        def addExpectedFailure(self, test, err):
            self.outcome = 'failed'
            self.failure_text = self._exc_info_to_string(err, test)
            super().addExpectedFailure(test, err)

        def addUnexpectedSuccess(self, test):
            self.outcome = 'failed'
            self.failure_text = 'unexpected success of a required expected-failure case'
            super().addUnexpectedSuccess(test)

        def addSubTest(self, test, subtest, err):
            if err is not None:
                self.outcome = 'failed'
                self.failure_text = self._exc_info_to_string(err, test)
            super().addSubTest(test, subtest, err)

        def stopTest(self, test):
            from calibrate import case_usage, case_cpu
            cpu = case_cpu(self.cpu_started, case_usage())
            ledger.finish('ci::'+test.id(), self.outcome, self.failure_text)
            duration = (time.monotonic()-self.started)*1000
            raw = event('ci::'+test.id(), registry.case_budget('ci::'+test.id()), duration,
                        self.outcome, source, CONFIGURATION)
            raw.update(cpu)
            if raw['operation'] == SERVICE_CASE:
                raw.update(reason=selection['reason'], selection_inputs=selection['inputs'],
                           selection_admission=os.environ.get('PN_BUILDGRAPH_ADMISSION', '0'))
                remember_service(raw)
            records.append(join_case(registry, raw, source, CONFIGURATION))
            super().stopTest(test)

    start = time.monotonic()
    result = unittest.TextTestRunner(resultclass=Result).run(suite)
    records.append(registry.suite_event(suite_name, (time.monotonic()-start)*1000,
                                       ('held' if any(r['outcome']=='held' for r in records) else 'passed') if result.wasSuccessful() else 'failed', source))
    Path('.lane').mkdir(exist_ok=True)
    Path(f'.lane/harness-ci-{module}.jsonl').write_text(''.join(json.dumps(r)+'\n' for r in records))
    admissions = tomllib.loads(Path('docs/inputs/devperf-registry.toml').read_text())['rows']
    report(records, budgets('docs/inputs/devperf-budgets.toml'), '.lane/performance-findings.jsonl', registry=admissions)
    if any(r['outcome'] in {'ignored', 'incomplete'} for r in records):
        raise StructuralError('ignored or incomplete required CI test')
    return int(not result.wasSuccessful())


if __name__ == '__main__':
    try:
        if sys.argv[1] == 'oracle-mock-service':
            sys.exit(oracle_mock_service())
        if sys.argv[1] == 'test_host_runtime' and os.environ.get('PN_HOST_RUNTIME_ISOLATED') == '1':
            from host_postgresql import start, stop
            from build_graph import cancellable
            fixture = Path(os.environ['PN_HOST_TEST_ROOT'])
            try:
                built = cancellable([sys.executable, '-B', 'ci/host_evidence_build.py'])
                if built.returncode: sys.exit(built.returncode)
                start(fixture)
                sys.exit(main(sys.argv[1]))
            finally:
                stop(fixture)
        else:
            sys.exit(main(sys.argv[1]))
    except (ValueError, KeyError, TypeError, OSError) as error:
        print(f'HARNESS-STRUCTURAL-ERROR {error}', file=sys.stderr)
        sys.exit(2)
