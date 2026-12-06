"""Build once, run nextest without retries, and retain a separate doctest path.

Raw evidence is retained under .lane/performance/<run id>. Both nextest and
rustdoc JSON exec_time fields are seconds; normalized duration_ms is milliseconds.
The reporter reads normalized events; it cannot control the execution roster.
"""

import datetime
import hashlib
import json
import os
import shlex
from pathlib import Path
import subprocess
import sys
import time
import uuid

from devperf import StructuralError, inclusive_ms, number
from harness import CONFIGURATION, load as load_registry
from properties import environment as property_environment, evidence as property_evidence
from doctest_identity import identities as doctest_identities


def instant():
    return datetime.datetime.now(datetime.timezone.utc).isoformat().replace('+00:00', 'Z')


def event(operation, budget, duration_ms, outcome, source, configuration):
    return dict(operation=operation, budget=budget, duration_ms=duration_ms,
                outcome=outcome, source=source, configuration=configuration,
                owner='foundation implementer', utc=instant(), scope='operation', level='operation',
                suite='gate-operations', implementation='repository-tools', tier='fast',
                evidence='tooling', applicable_budgets=[budget, 'gate'])


def milliseconds(value):
    if value is None:
        return None
    if not number(value):
        raise StructuralError('malformed exec_time; expected finite nonnegative seconds')
    return value * 1000


def case_cpu_environment(env, directory):
    """Use a distinct meter for this invocation without replacing calibration."""
    if 'PN_CALIBRATION_CASE_CPU' in env:
        return None
    helper = Path(__file__).with_name('case_cpu.sh')
    if not helper.is_file():
        return None
    directory = directory.resolve()
    directory.mkdir(exist_ok=True)
    for path in directory.glob('*.cpu'): path.unlink()
    runner_key = 'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER'
    if env.get(runner_key):
        raise StructuralError('case CPU cannot replace an existing target runner')
    env['PN_GATE_CASE_CPU'] = str(directory)
    env[runner_key] = shlex.join(['bash', str(helper.resolve())])
    return directory


def join_case_cpu(cases, directory, source):
    """Require an exact case/commit/outcome join to each child's own timing."""
    measured = {}
    for path in directory.glob('*.cpu'):
        fields = path.read_text().split('\0')
        if len(fields) != 8 or fields[-1] != '':
            raise StructuralError('nextest case CPU record is malformed')
        operation, commit, status, wall, user, system, step, _ = fields
        if operation in measured:
            raise StructuralError('duplicate nextest case CPU record')
        values = [float(value) for value in (wall, user, system)]
        if not all(number(value) for value in values):
            raise StructuralError('nextest case CPU is not finite and nonnegative')
        measured[operation] = (commit, int(status), values, step)
    if set(measured) != {case['operation'] for case in cases}:
        raise StructuralError('nextest case CPU union differs')
    for case in cases:
        commit, status, (wall, user, system), step = measured[case['operation']]
        if commit != source or (status == 0) != (case['outcome'] == 'passed'):
            raise StructuralError('nextest case CPU identity or outcome differs')
        if 'step' in case and case['step'] != step:
            raise StructuralError('nextest observed producing step differs')
        case['step'] = step
        case.update(own_user_s=user, own_sys_s=system, child_wall_s=wall,
                    cpu_scope='case-process-and-reaped-descendants; bash-time-millisecond-resolution')
        print('CASE-CPU '+json.dumps({key:case[key] for key in ('operation', 'own_user_s', 'own_sys_s', 'cpu_scope')}, sort_keys=True), flush=True)


def nextest_events(text, inventory, metadata, source, configuration, registry=None, selected=None):
    registry = registry or load_registry()
    expected = {}
    for binary, suite in inventory['rust-suites'].items():
        for name, details in suite['testcases'].items():
            raw_name = f"{suite['package-name']}::{suite['binary-name']}${name}"
            if raw_name in expected:
                raise StructuralError(f'ambiguous structured test identity: {raw_name}')
            operation = f'{binary}::{name}'
            if operation not in registry.expected('nextest', configuration):
                raise StructuralError(f'unregistered case: {operation}')
            level = registry.case_budget(operation, configuration)
            expected[raw_name] = (operation, level, details['ignored'])
    registry.roster('nextest', [v[0] for v in expected.values()], configuration)
    if selected is not None:
        if not selected <= {value[0] for value in expected.values()}:
            raise StructuralError('tier selection exceeds the full inventory')
        expected = {key: value for key, value in expected.items() if value[0] in selected}
    records = []
    seen = set()
    started = set()
    for line in text.splitlines():
        item = json.loads(line)
        if item.get('type') != 'test':
            continue
        key = item['name']
        if key not in expected:
            raise StructuralError(f'unknown test result: {key}')
        if item['event'] == 'started':
            if key in started:
                raise StructuralError(f'repeated execution start: {key}')
            started.add(key)
            continue
        if key in seen or item['event'] not in {'ok', 'failed', 'ignored'}:
            raise StructuralError(f'duplicate or unknown test outcome: {key}')
        seen.add(key)
        operation, level, ignored = expected[key]
        duration = item.get('exec_time')
        records.append(event(operation, level, milliseconds(duration),
                             {'ok': 'passed', 'failed': 'failed', 'ignored': 'ignored'}[item['event']], source, configuration))
    for key, (operation, level, ignored) in expected.items():
        if key not in seen:
            records.append(event(operation, level, None, 'ignored' if ignored else 'incomplete', source, configuration))
    for record in records:
        if record['operation'] in registry.properties:
            record.update(property_evidence(registry.properties[record['operation']], record['outcome'], source))
    return [join_case(registry, r, source, configuration) for r in records]


def join_case(registry, record, source, configuration):
    if os.environ.get('PN_GATE_SOURCE') == source and os.environ.get('PN_GATE_STEP'):
        observed = os.environ['PN_GATE_STEP']
        if 'step' in record and record['step'] != observed:
            raise StructuralError('case receipt differs from executing step')
        record['step'] = observed
    for key in ('scope', 'level', 'suite', 'implementation', 'tier', 'evidence', 'applicable_budgets'):
        record.pop(key, None)
    return registry.join(record, source, configuration)


def doctest_events(text, source, configuration, registry=None, selected=None):
    registry = registry or load_registry()
    expected = registry.expected('doctest')
    if selected is not None:
        if not selected <= expected or not selected:
            raise StructuralError('calibration doctest selection exceeds inventory')
        expected = selected
    records = []
    started = set()
    finished = set()
    items = [json.loads(line) for line in text.splitlines() if line.startswith('{')]
    names = doctest_identities({item['name'] for item in items if item.get('type') == 'test'})
    for item in items:
        if item.get('type') != 'test':
            continue
        name = names[item['name']]
        if name not in expected:
            raise StructuralError(f'unregistered doctest: {name}')
        if item['event'] == 'started':
            if name in started:
                raise StructuralError(f'repeated doctest start: {name}')
            started.add(name)
        elif item['event'] in {'ok', 'failed', 'ignored'}:
            if name in finished:
                raise StructuralError(f'duplicate doctest result: {name}')
            finished.add(name)
            records.append(event(name, 'crate', milliseconds(item.get('exec_time')),
                                 {'ok': 'passed', 'failed': 'failed', 'ignored': 'ignored'}[item['event']], source, configuration))
        else:
            raise StructuralError(f'unknown doctest outcome: {name}')
    for name in expected - finished:
        records.append(event(name, 'crate', None, 'incomplete', source, configuration))
    return [join_case(registry, r, source, configuration) for r in records]


def invoke(argv, stdout, stderr, env=None, observer=None):
    """Capture raw output and observer offsets in ms since invocation, not instants."""
    start = time.monotonic()
    observations = []
    with subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=stderr, env=env, text=True, bufsize=1) as process:
        for line in process.stdout:
            stdout.write(line)
            if line.startswith('{'):
                try:
                    item = json.loads(line)
                    observations.append({'offset_ms': (time.monotonic()-start)*1000, 'item': item})
                    if observer is not None: observer(item)
                except ValueError:
                    pass  # The authoritative stream parser reports malformed evidence.
        result = subprocess.CompletedProcess(argv, process.wait())
    result.observations = observations
    return result


def contract_events(directory, registry, source, parents):
    records = [row for path in sorted(directory.glob('*.json')) for row in json.loads(path.read_text())]
    registry.roster('contract', [row['operation'] for row in records])
    joined = [registry.join(row, source) for row in records]
    parent_results = {row['operation']: row for row in parents}
    for name, suite in registry.suites.items():
        if suite.get('runner') == 'contract':
            parent = parent_results[suite['parent_case']]
            joined.append(registry.suite_event(name, parent['duration_ms'], parent['outcome'], source))
    return joined


def suite_events(observations, inventory, registry, source, runner, selected=None):
    starts = {}
    spans = {}
    outcomes = {}
    doc_start = None
    doc_names = set()
    doc_ids = doctest_identities({o['item']['name'] for o in observations if o['item'].get('type') == 'test'}) if runner == 'doctest' else {}
    grouped = {name for name, suite in registry.suites.items() if suite.get('case_span') and (selected is None or set(suite['cases']) <= selected)}
    identities = {f"{suite['package-name']}::{suite['binary-name']}${case}": f'{binary}::{case}'
                  for binary, suite in inventory.get('rust-suites', {}).items() for case in suite.get('testcases', {})}
    case_starts = {}
    case_finished = set()
    for observation in observations:
        item, offset = observation['item'], observation['offset_ms']
        if runner == 'nextest' and item.get('type') == 'test':
            operation = identities.get(item.get('name'))
            case = registry.cases.get(operation)
            if case and case['name'] in grouped:
                name = case['name']
                if item['event'] == 'started':
                    if operation in case_starts:
                        raise StructuralError('repeated grouped case start')
                    case_starts[operation] = offset
                elif item['event'] in {'ok', 'failed'}:
                    if operation not in case_starts or operation in case_finished:
                        raise StructuralError('unpaired grouped case completion')
                    case_finished.add(operation)
                    spans.setdefault(name, []).append((case_starts[operation], offset))
                    outcomes[name] = 'failed' if item['event'] == 'failed' or outcomes.get(name) == 'failed' else 'passed'
            continue
        if runner == 'doctest':
            if item.get('type') == 'suite' and item.get('event') == 'started':
                doc_start, doc_names = offset, set()
            if item.get('type') == 'test':
                case = registry.cases.get(doc_ids[item['name']])
                if case:
                    doc_names.add(case['name'])
            if item.get('type') == 'suite' and item.get('event') in {'ok', 'failed'} and doc_start is not None:
                for name in doc_names:
                    spans.setdefault(name, []).append((doc_start, offset))
                    outcomes[name] = 'failed' if item['event'] == 'failed' or outcomes.get(name) == 'failed' else 'passed'
            continue
        if item.get('type') != 'suite':
            continue
        meta = item.get('nextest', {})
        names = [key for key, value in inventory['rust-suites'].items()
                 if (value['package-name'], value['binary-name'], value['kind']) ==
                 (meta.get('crate'), meta.get('test_binary'), meta.get('kind'))]
        if len(names) != 1:
            raise StructuralError('unknown suite in nextest stream')
        name = names[0]
        if name not in registry.suites or name in grouped:  # Empty targets or explicitly grouped cases.
            continue
        if item['event'] == 'started':
            if name in starts:
                raise StructuralError('repeated suite start')
            starts[name] = offset
        elif item['event'] in {'ok', 'failed'}:
            if name not in starts or name in spans:
                raise StructuralError('unpaired suite completion')
            spans[name] = [(starts[name], offset)]
            outcomes[name] = 'passed' if item['event'] == 'ok' else 'failed'
    for name in grouped:
        if registry.suites[name].get('runner') != runner:
            continue
        if set(registry.suites[name]['cases']) - case_finished:
            raise StructuralError('grouped suite lacks completed required cases')
        intervals = spans[name]
        spans[name] = [(min(a for a, _ in intervals), max(b for _, b in intervals))]
    return [registry.suite_event(name, inclusive_ms(spans.get(name, [])), outcomes.get(name, 'incomplete'), source)
            for name, suite in registry.suites.items() if suite.get('runner') == runner and suite['status'] == 'active' and (selected is None or set(suite['cases']) <= selected)]


def invocation_tier(suite, registry):
    return registry.tiers[suite['tier']].get('execution_tier', suite['tier'])


def package_selection_flags(selection):
    if selection['target'] != 'package-tests' or selection['profile'] != 'gate':
        raise StructuralError('unsupported package test target or profile')
    flags = ['--package', selection['package']]
    if not selection['default_features']:
        flags.append('--no-default-features')
    if selection['features']:
        flags += ['--features', ','.join(selection['features'])]
    return flags


def package_selections(run, registry, source, only=None, test_target=None):
    """Build, inventory and execute declared package selections in isolation."""
    import re
    policy = Path(__file__).with_name('nextest.toml')
    policy_flags = ['--config-file', str(policy)] if policy.is_file() else []
    results = []
    selected = ((name, value) for name, value in sorted(registry.configurations.items())
                if only is None or name in only)
    for name, selection in selected:
        directory = run/'configurations'/re.sub(r'[^a-zA-Z0-9-]', '-', name)
        directory.mkdir(parents=True, exist_ok=True)
        tree_flags = package_selection_flags(selection)
        flags = [*tree_flags, *(['--test', test_target] if test_target else [])]
        env = {**{key: value for key, value in os.environ.items() if not key.startswith('PROPTEST_')},
               'CARGO_NET_OFFLINE': 'true', 'NEXTEST_EXPERIMENTAL_LIBTEST_JSON': '1',
               'PN_HARNESS_SOURCE': source, 'PN_HARNESS_CONFIGURATION': name,
               'PN_HARNESS_UTC': instant(), 'PN_TEST_PYTHON': str(Path(sys.executable).resolve()),
               'PN_GATE_STEP': 'test-evidence'}
        def execute(operation, argv):
            started = time.monotonic()
            with (directory/(operation+'.stdout')).open('w') as out, (directory/(operation+'.stderr')).open('w') as err:
                process = invoke(argv, out, err, env)
            (directory/(operation+'.observations.json')).write_text(json.dumps(process.observations))
            duration = time.monotonic()-started
            print(f'PACKAGE-SELECTION configuration={name} operation={operation} status={process.returncode} wall={duration:.6f}s', flush=True)
            if process.returncode:
                print((directory/(operation+'.stderr')).read_text(), file=sys.stderr)
                print((directory/(operation+'.stdout')).read_text(), file=sys.stderr)
            results.append(event(name+':'+operation, 'test-command', duration*1000,
                                 f'exit:{process.returncode}', source, name))
            return process.returncode
        build = ['cargo', 'nextest', 'list', *flags, '--locked', '--offline', '--cargo-profile', selection['profile'],
                 *policy_flags, '--profile', 'default', '--user-config-file', 'none',
                 '--list-type', 'binaries-only', '--message-format', 'json']
        status = execute('build', build)
        if status:
            raise StructuralError('package selection build failed: '+name)
        inventory_command = ['cargo', 'nextest', 'list', '--binaries-metadata', str(directory/'build.stdout'),
                             *policy_flags, '--profile', 'default', '--user-config-file', 'none',
                             '--message-format', 'json']
        status = execute('inventory', inventory_command)
        if status:
            raise StructuralError('package selection inventory failed: '+name)
        inventory = json.loads((directory/'inventory.stdout').read_text())
        if {suite['package-name'] for suite in inventory['rust-suites'].values()} != {selection['package']}:
            raise StructuralError('package selection contains another package: '+name)
        registry.roster('nextest', [f'{binary}::{case}' for binary, suite in inventory['rust-suites'].items()
                                   for case in suite['testcases']], name)
        runner_policy = policy_flags
        if policy.is_file():
            config_path = directory/'nextest.toml'
            config_path.write_text(policy.read_text().replace('dir = ".lane/nextest"',
                                                             'dir = '+json.dumps(str(directory.resolve()/'nextest'))))
            runner_policy = ['--config-file', str(config_path)]
        cpu_directory = case_cpu_environment(env, directory/'case-cpu')
        runner = ['cargo', 'nextest', 'run', *runner_policy, '--user-config-file', 'none',
                  '--profile', 'default', '--retries', '0', '--no-fail-fast', '--ignore-default-filter',
                  '--run-ignored', 'default', '--message-format', 'libtest-json-plus',
                  '--message-format-version', '0.1', '--binaries-metadata', str(directory/'build.stdout')]
        status = execute('run', runner)
        cases = nextest_events((directory/'run.stdout').read_text(), inventory, {}, source, name, registry)
        if cpu_directory is not None:
            join_case_cpu(cases, cpu_directory, source)
        if any(row['outcome'] != 'passed' for row in cases):
            raise StructuralError('package selection omitted or failed a required case: '+name)
        tree_command = ['cargo', 'tree', '--offline', '--locked', *tree_flags, '-e', 'normal,build']
        if execute('tree', tree_command):
            raise StructuralError('package selection resolution failed: '+name)
        tree = (directory/'tree.stdout').read_text()
        if test_target or selection['package'] == 'pn-oracle-consumer':
            manual_absence = dict(tree=str(directory/'tree.stdout'), executable=None,
                                  method='package-scoped normal/build tree for a library or service test target',
                                  tree_has_fixture='pn-fixtures v' in tree,
                                  executable_has_fixture_marker=None,
                                  limits='No executable absence is claimed by a library or service test selection.')
        else:
            executable_command = ['cargo', 'build', '--offline', '--locked', '--profile', selection['profile'],
                                  *flags, '--bin', selection['package'], '--message-format=json']
            if execute('executable', executable_command):
                raise StructuralError('package selection executable build failed: '+name)
            artifacts = [item for line in (directory/'executable.stdout').read_text().splitlines()
                         if (item := json.loads(line)).get('reason') == 'compiler-artifact'
                         and item.get('target', {}).get('name') == selection['package']
                         and item.get('target', {}).get('kind') == ['bin'] and item.get('executable')]
            if len(artifacts) != 1:
                raise StructuralError('package selection needs one executable artifact: '+name)
            binary_path = Path(artifacts[0]['executable']).resolve(strict=True)
            binary = binary_path.read_bytes()
            retained_binary = directory/'executable.bin'
            retained_binary.write_bytes(binary)
            manual_absence = dict(tree=str(directory/'tree.stdout'), executable=str(retained_binary),
                                  method='package-scoped normal/build tree plus isolated executable byte-marker inspection',
                                  tree_has_fixture='pn-fixtures v' in tree,
                                  executable_has_fixture_marker=b'pn_fixtures' in binary,
                                  limits='Tree proves selected resolution; marker absence is not a proof of absent optimized code or installed service.')
        build_bytes = (directory/'build.stdout').read_bytes()
        inventory_bytes = (directory/'inventory.stdout').read_bytes()
        receipt = dict(source=source, invocation=os.environ.get('PN_BUILDGRAPH_RUN'), configuration=name,
                       package=selection['package'], target=selection['target'],
                       default_features=selection['default_features'], features=selection['features'],
                       profile=selection['profile'], build_sha256=hashlib.sha256(build_bytes).hexdigest(),
                       inventory_sha256=hashlib.sha256(inventory_bytes).hexdigest(),
                       roster=len(cases), executed=sum(row['outcome'] == 'passed' for row in cases), status=status,
                       manual_absence=manual_absence)
        (directory/'receipt.json').write_text(json.dumps(receipt, indent=2)+'\n')
        print(f'PACKAGE-SELECTION-RECEIPT configuration={name} roster={receipt["roster"]} executed={receipt["executed"]} artifact={directory/"receipt.json"}', flush=True)
        print(f'PACKAGE-ABSENCE configuration={name} tree_has_fixture={manual_absence["tree_has_fixture"]} executable_has_fixture_marker={manual_absence["executable_has_fixture_marker"]} artifact={directory/"receipt.json"}', flush=True)
        results += cases
        if status:
            raise StructuralError('package selection run failed: '+name)
    return results


def split_main(action):
    """Build one complete inventory, execute disjoint tiers, require their union."""
    run = Path('.lane/tier-tests')
    if action != 'prepare' and (run/'metadata.stdout').is_file():
        os.environ['PN_TEST_WORKSPACE_METADATA'] = str((run/'metadata.stdout').resolve())
    source = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
    registry = load_registry()
    from flake_ledger import Session
    ledger = Session(source)
    raw_cases = {}
    def observe(item):
        if item.get('type') != 'test' or item.get('name') not in raw_cases: return
        case = raw_cases[item['name']]
        if item.get('event') == 'started': ledger.begin(case)
        elif item.get('event') in {'ok', 'failed'}:
            ledger.finish(case, 'failed' if item['event'] == 'failed' else 'passed', str(item.get('stdout', item.get('message', ''))))
    policy = Path(__file__).with_name('nextest.toml')
    records = []
    def execute(name, argv, budget='ordinary-check', env=None):
        start = time.monotonic()
        with (run/(name+'.stdout')).open('w') as out, (run/(name+'.stderr')).open('w') as err:
            result = invoke(argv, out, err, env, observe)
        wall = time.monotonic()-start
        (run/(name+'.observations.json')).write_text(json.dumps(result.observations))
        record = event(name, budget, wall*1000, f'exit:{result.returncode}', source, CONFIGURATION)
        if action in {'service', 'reference-certificate', 'extended'}:
            record['tier'] = action
            record['applicable_budgets'] = [budget, registry.tiers[action]['invocation_budget']]
        records.append(record)
        print(f'OPERATION={name} STATUS={result.returncode} WALL={wall:.6f}s', flush=True)
        if result.returncode:
            print((run/(name+'.stderr')).read_text(), file=sys.stderr)
            print((run/(name+'.stdout')).read_text(), file=sys.stderr)
        return result.returncode
    if action == 'package-selections':
        run.mkdir(parents=True, exist_ok=True)
        package_selections(run, registry, source,
            only={name for name, row in registry.configurations.items()
                  if row['package'] in {'pn', 'pn-oracle-consumer'}})
        return 0
    if action == 'prepare':
        run.mkdir(parents=True, exist_ok=True)
        (run/'manifest.json').unlink(missing_ok=True)
        for name in ('fast', 'service', 'reference-certificate', 'extended'):
            (run/(name+'.result.json')).unlink(missing_ok=True)
        version = execute('version', ['cargo', 'nextest', '--version'])
        if version or (run/'version.stdout').read_text().strip().split()[:2] != ['cargo-nextest', '0.9.149']:
            raise StructuralError('cargo-nextest version must be exactly 0.9.149')
        status = execute('metadata', ['cargo', 'metadata', '--no-deps', '--locked', '--offline', '--format-version=1'])
        if status == 0:
            os.environ['PN_TEST_WORKSPACE_METADATA'] = str((run/'metadata.stdout').resolve())
        status |= execute('build', ['cargo', 'nextest', 'list', '--workspace', '--locked', '--offline',
            '--cargo-profile', 'gate', '--features', 'pn-wallet/fuzzing,pn-host/development-network', '--config-file', str(policy),
            '--profile', 'default', '--user-config-file', 'none', '--list-type', 'binaries-only', '--message-format', 'json'], 'incremental-build')
        if status: return status
        status = execute('credential-executable', ['cargo', 'build', '--locked', '--offline',
            '--profile', 'gate', '-p', 'pn-credential-generator', '--bin', 'pn-credential-generator',
            '--message-format=json'], 'incremental-build')
        if status: return status
        artifacts = [row for line in (run/'credential-executable.stdout').read_text().splitlines()
                     if (row := json.loads(line)).get('reason') == 'compiler-artifact'
                     and row.get('target', {}).get('name') == 'pn-credential-generator'
                     and row.get('target', {}).get('kind') == ['bin'] and row.get('executable')]
        if len(artifacts) != 1:
            raise StructuralError('generator executable build must produce one named artifact')
        artifact = Path(artifacts[0]['executable']).resolve(strict=True)
        with artifact.open('rb') as stream:
            executable = dict(name='pn-credential-generator', path=str(artifact),
                length=os.fstat(stream.fileno()).st_size,
                sha256=hashlib.file_digest(stream, 'sha256').hexdigest(), workspace=str(Path.cwd().resolve()))
        status = execute('inventory', ['cargo', 'nextest', 'list', '--binaries-metadata', str(run/'build.stdout'),
            '--config-file', str(policy), '--profile', 'default', '--user-config-file', 'none', '--message-format', 'json'])
        if status: return status
        inventory = json.loads((run/'inventory.stdout').read_text())
        registry.roster('nextest', [f'{binary}::{case}' for binary, suite in inventory['rust-suites'].items() for case in suite['testcases']])
        (run/'contracts').mkdir(exist_ok=True)
        (run/'manifest.json').write_text(json.dumps(dict(source=source, configuration=CONFIGURATION,
            run=os.environ.get('PN_BUILDGRAPH_RUN'), records=records, credential_executable=executable)))
        return 0
    manifest = json.loads((run/'manifest.json').read_text())
    if any(manifest[key] != value for key, value in dict(source=source, configuration=CONFIGURATION,
            run=os.environ.get('PN_BUILDGRAPH_RUN')).items()):
        raise StructuralError('stale test inventory invocation')
    inventory = json.loads((run/'inventory.stdout').read_text())
    raw_cases.update({f"{suite['package-name']}::{suite['binary-name']}${case}": f'{binary}::{case}'
        for binary, suite in inventory['rust-suites'].items() for case in suite['testcases']})
    if action == 'merge':
        records = list(manifest['records'])
        status = 0
        for tier in ('fast', 'reference-certificate', 'service', 'extended'):
            result = json.loads((run/(tier+'.result.json')).read_text())
            if result['manifest'] != manifest or result['tier'] != tier:
                raise StructuralError('stale or mismatched required tier')
            status |= result['status']
            records += result['records']
        records += package_selections(run, registry, source,
            only={name for name, row in registry.configurations.items()
                  if row['package'] in {'pn', 'pn-oracle-consumer'}})
        cases = [row for row in records if row.get('scope') == 'case']
        workspace_cases = [row for row in cases if row['configuration'] == CONFIGURATION]
        registry.roster('nextest', [row['operation'] for row in workspace_cases if registry.cases[row['operation']]['runner'] == 'nextest'])
        registry.roster('doctest', [row['operation'] for row in workspace_cases if registry.cases[row['operation']]['runner'] == 'doctest'])
        if any(row['outcome'] not in {'passed', 'failed'} for row in cases):
            raise StructuralError('required invocation omitted or ignored a case')
        records += contract_events(run/'contracts', registry, source, workspace_cases)
        Path('.lane/performance-events.jsonl').write_text(''.join(json.dumps(row)+'\n' for row in records))
        print(f'REQUIRED-TIERS joined=4 cases={len(workspace_cases)} exactly_once=true status={status}')
        return status
    if action not in {'fast', 'service', 'reference-certificate', 'extended'}:
        raise StructuralError('unknown required invocation')
    selected = {name for name, suite in registry.cases.items() if suite['runner'] == 'nextest' and invocation_tier(suite, registry) == action}
    if not selected: raise StructuralError('required invocation is empty')
    expressions = []
    for binary, suite in inventory['rust-suites'].items():
        if all(f'{binary}::{case}' in selected for case in suite['testcases']):
            expressions.append(f'binary_id(={binary})')
            continue
        for case in suite['testcases']:
            if f'{binary}::{case}' in selected:
                expressions.append(f'(binary_id(={binary}) & test(={case}))')
    config = policy.read_text().replace('dir = ".lane/nextest"', 'dir = '+json.dumps(str(run.resolve()/action)))
    config_path = run/(action+'.toml'); config_path.write_text(config)
    env = {**{key:value for key,value in os.environ.items() if not key.startswith('PROPTEST_')},
           **property_environment(registry.properties, source), 'NEXTEST_EXPERIMENTAL_LIBTEST_JSON':'1',
           'PN_CONTRACT_RESULTS':str((run/'contracts').resolve()), 'PN_HARNESS_SOURCE':source,
           'PN_HARNESS_CONFIGURATION':CONFIGURATION, 'PN_HARNESS_UTC':instant()}
    env['CARGO_BIN_EXE_pn-credential-generator'] = manifest['credential_executable']['path']
    env['PN_TEST_BUILD_MANIFEST'] = str((run/'manifest.json').resolve())
    env['PN_TEST_PYTHON'] = str(Path(sys.executable).resolve())
    cpu_directory = case_cpu_environment(env, run/(action+'.case-cpu'))
    budget = {'fast':'test-command', 'service':'service-gate', 'reference-certificate':'reference-gate', 'extended':'extended-gate'}[action]
    status = execute(action, ['cargo', 'nextest', 'run', '--config-file', str(config_path), '--user-config-file', 'none',
        '--profile', 'default', '--retries', '0', '--no-fail-fast', '--ignore-default-filter', '--run-ignored', 'default',
        '--message-format', 'libtest-json-plus', '--message-format-version', '0.1',
        '--binaries-metadata', str(run/'build.stdout'), '-E', ' | '.join(expressions)], budget, env)
    cases = nextest_events((run/(action+'.stdout')).read_text(), inventory, {}, source, CONFIGURATION, registry, selected)
    if cpu_directory is not None:
        join_case_cpu(cases, cpu_directory, source)
    records += cases
    records += suite_events(json.loads((run/(action+'.observations.json')).read_text()), inventory, registry, source, 'nextest', selected)
    if action == 'fast':
        status |= execute('doctests', ['cargo', 'test', '--workspace', '--doc', '--locked', '--offline', '--profile', 'gate',
            '--no-fail-fast', '--', '-Z', 'unstable-options', '--format', 'json', '--report-time'], 'incremental-build')
        docs = doctest_events((run/'doctests.stdout').read_text(), source, CONFIGURATION, registry)
        for row in docs:
            ledger.begin(row['operation'])
            ledger.finish(row['operation'], row['outcome'], (run/'doctests.stdout').read_text() if row['outcome'] == 'failed' else '')
        records += docs
        records += suite_events(json.loads((run/'doctests.observations.json').read_text()), {}, registry, source, 'doctest')
    (run/(action+'.result.json')).write_text(json.dumps(dict(manifest=manifest, tier=action, status=status, records=records)))
    return status


def main(action=None):
    # Package tests and every helper they spawn share the Python suite boundary.
    from run_ci import fixture_environment
    with fixture_environment():
        return run_main(action)


def run_main(action=None):
    if action is not None:
        return split_main(action)
    policy_path = Path(__file__).with_name('nextest.toml')
    run = Path('.lane/performance') / uuid.uuid4().hex
    run.mkdir(parents=True)
    contracts = run.resolve() / 'contracts'
    contracts.mkdir()
    records = []
    git_started = time.monotonic()
    source = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
    print(f'git rev-parse wall={time.monotonic() - git_started:.6f}s', flush=True)
    configuration = CONFIGURATION
    registry = load_registry()
    def execute(name, argv, budget='ordinary-check', env=None):
        start = time.monotonic()
        with (run / (name + '.stdout')).open('w') as stdout, (run / (name + '.stderr')).open('w') as stderr:
            result = invoke(argv, stdout=stdout, stderr=stderr,
                                    env={**(os.environ if env is None else env), 'CARGO_NET_OFFLINE': 'true'})
        (run / (name + '.observations.json')).write_text(json.dumps(getattr(result, 'observations', [])))
        wall = time.monotonic() - start
        records.append(event(name, budget, wall * 1000, f'exit:{result.returncode}', source, configuration))
        print(f'OPERATION={name} STATUS={result.returncode} WALL={wall:.6f}s', flush=True)
        # Keep full raw capture in private lane artifacts, not in timing findings.
        if result.returncode:
            print((run / (name + '.stderr')).read_text(), file=sys.stderr)
        return result.returncode
    started = time.monotonic()
    version_status = execute('nextest-version', ['cargo', 'nextest', '--version'])
    version = (run / 'nextest-version.stdout').read_text().strip().split()
    if version_status or version[:2] != ['cargo-nextest', '0.9.149']:
        print('PERFORMANCE-STRUCTURAL-ERROR cargo-nextest version must be exactly 0.9.149', file=sys.stderr)
        return 2
    metadata_status = execute('metadata', ['cargo', 'metadata', '--no-deps', '--locked', '--offline', '--format-version=1'])
    if metadata_status == 0:
        os.environ['PN_TEST_WORKSPACE_METADATA'] = str((run/'metadata.stdout').resolve())
    build_status = execute('build', ['cargo', 'nextest', 'list', '--workspace', '--locked', '--offline',
                                     '--cargo-profile', 'gate', '--features', 'pn-wallet/fuzzing,pn-host/development-network',
                                     '--config-file', str(policy_path), '--profile', 'default',
                                     '--user-config-file', 'none', '--list-type', 'binaries-only', '--message-format', 'json'], 'incremental-build')
    list_status = build_status
    if not build_status:
        list_status = execute('inventory', ['cargo', 'nextest', 'list',
                                          '--binaries-metadata', str(run / 'build.stdout'),
                                          '--config-file', str(policy_path), '--profile', 'default',
                                          '--user-config-file', 'none', '--message-format', 'json'])
    status = metadata_status or build_status or list_status
    structural = 0
    if not status:
        config = policy_path.read_text().replace('dir = ".lane/nextest"', 'dir = ' + json.dumps(str(run.resolve() / 'nextest')))
        (run / 'nextest.toml').write_text(config)
        env = {**{key: value for key, value in os.environ.items() if not key.startswith('PROPTEST_')},
                          **property_environment(registry.properties, source), 'NEXTEST_EXPERIMENTAL_LIBTEST_JSON': '1',
                          'PN_CONTRACT_RESULTS': str(contracts), 'PN_HARNESS_SOURCE': source,
                          'PN_HARNESS_CONFIGURATION': configuration, 'PN_HARNESS_UTC': instant()}
        cpu_directory = case_cpu_environment(env, run/'case-cpu')
        status = execute('nextest', ['cargo', 'nextest', 'run', '--config-file', str(run / 'nextest.toml'),
                                   '--user-config-file', 'none', '--profile', 'default', '--retries', '0',
                                   '--no-fail-fast', '--ignore-default-filter', '--run-ignored', 'default',
                                   '--message-format', 'libtest-json-plus', '--message-format-version', '0.1',
                                   '--binaries-metadata', str(run / 'build.stdout')], 'test-command',
                         env)
        try:
            inventory = json.loads((run / 'inventory.stdout').read_text())
            metadata = json.loads((run / 'metadata.stdout').read_text())
            results = nextest_events((run / 'nextest.stdout').read_text(), inventory, metadata, source, configuration, registry)
            if cpu_directory is not None:
                join_case_cpu(results, cpu_directory, source)
            records.extend(results)
            records.extend(contract_events(contracts, registry, source, results))
            records.extend(suite_events(json.loads((run / 'nextest.observations.json').read_text()), inventory, registry, source, 'nextest'))
            if any(row['outcome'] in {'incomplete', 'ignored'} for row in results):
                raise StructuralError('runner omitted or ignored required executions')
        except (ValueError, KeyError, TypeError, StopIteration) as error:
            print(f'PERFORMANCE-STRUCTURAL-ERROR {error}', file=sys.stderr)
            structural = 2
    doc_status = execute('doctests', ['cargo', 'test', '--workspace', '--doc', '--locked', '--offline', '--profile', 'gate', '--no-fail-fast',
                                    '--', '-Z', 'unstable-options', '--format', 'json', '--report-time'], 'incremental-build')
    try:
        results = doctest_events((run / 'doctests.stdout').read_text(), source, configuration, registry)
        records.extend(results)
        records.extend(suite_events(json.loads((run / 'doctests.observations.json').read_text()), {}, registry, source, 'doctest'))
        if any(row['outcome'] in {'incomplete', 'ignored'} for row in results):
            raise StructuralError('doctest runner omitted or ignored required executions')
    except (ValueError, KeyError, TypeError) as error:
        print(f'PERFORMANCE-STRUCTURAL-ERROR {error}', file=sys.stderr)
        structural = 2
    records.append(event('test-command', 'test-command', (time.monotonic() - started) * 1000,
                         f'exit:{status or doc_status}', source, configuration))
    events = run / 'events.jsonl'
    events.write_text(''.join(json.dumps(row, allow_nan=False) + '\n' for row in records))
    Path('.lane/performance-events.jsonl').write_text(events.read_text())
    print(f'PERFORMANCE-EVIDENCE={run}', flush=True)
    return status or doc_status or structural


if __name__ == '__main__':
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else None))
