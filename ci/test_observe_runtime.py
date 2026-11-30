"""Process comparisons using the same four-package workload and local export failure."""
import json
import hashlib
import os
from collections import Counter
from pathlib import Path
import resource
import subprocess
import tempfile
import time
import threading
import unittest

from calibrate import USAGE_FIELDS


DIAGNOSTIC_ALLOWANCE = 0.100
SNAPSHOT_BYTES = 16 * 1024
SNAPSHOT_TASKS = 64


def _usage_sample():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return {name: getattr(usage, name) for name in USAGE_FIELDS}


def _usage_difference(before, after):
    if before is None or after is None:
        return {name: None for name in USAGE_FIELDS}
    return {name: after[name] - before[name] for name in USAGE_FIELDS}


def _proc_text(path):
    try:
        with path.open('rb') as source:
            contents = source.read(SNAPSHOT_BYTES + 1)
        return {'source': str(path), 'text': contents[:SNAPSHOT_BYTES].decode('utf-8', 'backslashreplace'),
                'truncated': len(contents) > SNAPSHOT_BYTES}
    except OSError as error:
        return {'source': str(path), 'unavailable': str(error)}


def _process_snapshot(pid, cancelled, proc_root=Path('/proc')):
    if pid is None:
        return {'unavailable': 'process-id-unavailable'}
    root = proc_root / str(pid)
    result = {'pid': pid, 'process': {}, 'tasks': [], 'task_limit': SNAPSHOT_TASKS}
    for name in ('stat', 'status', 'io'):
        if cancelled.is_set():
            return {'unavailable': 'snapshot-cancelled'}
        result['process'][name] = _proc_text(root / name)
    try:
        tids = sorted(int(path.name) for path in (root / 'task').iterdir() if path.name.isdecimal())
    except OSError as error:
        result['task_listing'] = {'source': str(root / 'task'), 'unavailable': str(error)}
        return result
    result['task_listing'] = {'source': str(root / 'task'), 'count': len(tids),
                              'truncated': len(tids) > SNAPSHOT_TASKS}
    for tid in tids[:SNAPSHOT_TASKS]:
        if cancelled.is_set():
            return {'unavailable': 'snapshot-cancelled'}
        task = {'tid': tid}
        for name in ('stat', 'status', 'wchan', 'syscall'):
            if cancelled.is_set():
                return {'unavailable': 'snapshot-cancelled'}
            task[name] = _proc_text(root / 'task' / str(tid) / name)
        result['tasks'].append(task)
    return result


def _diagnostic_join(helper, remaining):
    helper.join(timeout=remaining)


def _timeout_artifact_dir():
    return Path('.lane/observation-comparison')


def _retain_timeout(mode, report, stdout, stderr):
    paths = []
    failures = []
    directory = _timeout_artifact_dir()
    try:
        directory.mkdir(parents=True, exist_ok=True)
    except OSError as error:
        failures.append(f'{directory}: {error}')
        return paths, failures
    for suffix, contents in (('timeout.json', json.dumps(report, sort_keys=True, indent=2).encode() + b'\n'),
                             ('stdout', stdout), ('jsonl', stderr)):
        path = directory / f'{mode}.{suffix}'
        try:
            path.write_bytes(contents)
            paths.append(str(path))
        except OSError as error:
            failures.append(f'{path}: {error}')
    return paths, failures


def reconcile_publication(status, captured):
    """The one reserved write may finish around the synchronous cutoff status."""
    if status['in_flight_records'] not in (0,1):
        raise AssertionError('invalid in-flight count')
    if not status['delivered_records'] <= captured <= status['delivered_records']+status['in_flight_records']:
        raise AssertionError('captured records outside cutoff interval')
    if status['attempted_records'] != sum(status[k] for k in ('delivered_records','in_flight_records','lost_records','undelivered_records')):
        raise AssertionError('attempted records do not reconcile')


def witness(argv, status, wall, stderr, injected=False):
    rows=[];records=[]
    for line in stderr.splitlines():
        try:row=json.loads(line)
        except (ValueError,UnicodeError):continue
        if isinstance(row,dict):
            records.append(row)
            if row.get('kind')=='observation_status':rows.append(row)
    prefix=f'OBSERVATION-WITNESS command={argv[0]} status={status} wall_seconds={wall:.6f} injected={str(injected).lower()}'
    if not rows:print(prefix+' delivered=unavailable lost=unavailable');return
    for row in rows:
        print(prefix+f" delivered={row.get('delivered_records','unavailable')} lost={row.get('lost_records','unavailable')} observation_status="+json.dumps(row,sort_keys=True))
        if not injected and row.get('level')=='trace':
            delivered=sum(item.get('process_id')==row['process_id'] for item in records)-1
            reconcile_publication(row,delivered)
        if not injected and row.get('level')=='trace' and row.get('lost_records',0)+row.get('undelivered_records',0)>0:
            from devperf import report_loss
            from harness import source_id
            report_loss(dict(source=source_id(),configuration='foundation trace witness',operation=argv[0],outcome=f'exit:{status}',
                             level='trace',process_id=row['process_id'],utc=row['timestamp'],delivered_records=row['delivered_records'],lost_records=row['lost_records'],undelivered_records=row.get('undelivered_records',0),loss_causes=row.get('loss_causes',{})),
                        '.lane/performance-findings.jsonl')


def run(argv, **kwargs):
    started=time.monotonic()
    result=subprocess.run(argv,capture_output=True,**kwargs)
    witness(argv,result.returncode,time.monotonic()-started,result.stderr)
    return result


def compare(argv, mode, env, deadline=600, injected=False, retain_timeout=False):
    """Bound the fixture lifetime; release on final status or reader termination."""
    started=time.monotonic()
    if not injected and mode != 'disabled':
        env=env | {'PN_OBSERVE_COMPLETE_EVIDENCE':'1'}
    try: usage_before=_usage_sample() if retain_timeout else None
    except OSError: usage_before=None
    stderr=[]; stdout=[]; reader_errors=[]
    stderr_lock=threading.Lock(); stdout_lock=threading.Lock()
    snapshot_request=threading.Event(); snapshot_cancel=threading.Event()
    snapshot_done=threading.Event(); snapshot_prefix_ready=threading.Event()
    snapshot_slot={}; process_slot={}
    def snapshot_worker():
        snapshot_request.wait()
        if snapshot_cancel.is_set(): return
        with stdout_lock: out_length=sum(map(len,stdout))
        with stderr_lock: err_length=sum(map(len,stderr))
        snapshot_slot['prefix_lengths']={'stdout':out_length,'stderr':err_length}
        snapshot_prefix_ready.set()
        try: snapshot=_process_snapshot(getattr(process_slot.get('process'), 'pid', None), snapshot_cancel)
        except Exception as error: snapshot={'unavailable':f'snapshot-error: {error}'}
        if not snapshot_cancel.is_set():
            snapshot_slot['snapshot']=snapshot
            snapshot_done.set()
    helper=threading.Thread(target=snapshot_worker,daemon=True) if retain_timeout else None
    if helper is not None: helper.start()
    try:
        process=subprocess.Popen(argv,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,
                                 env={key:value for key,value in env.items() if key!='PN_TEST_OBSERVATION_RENDEZVOUS'})
    except BaseException:
        if helper is not None:
            snapshot_cancel.set(); snapshot_request.set()
        raise
    process_slot['process']=process
    released=False
    def release():
        nonlocal released
        if released:return
        released=True
        try: process.stdin.write(b'\n'); process.stdin.flush()
        except (OSError,ValueError): pass
    def receive():
        pending=b''
        try:
            while chunk:=process.stderr.read1(4096):
                with stderr_lock: stderr.append(chunk)
                pending+=chunk
                while b'\n' in pending:
                    line,pending=pending.split(b'\n',1)
                    try: row=json.loads(line)
                    except (ValueError,UnicodeError): continue
                    if isinstance(row,dict) and row.get('kind')=='observation_status': release()
        except (OSError,ValueError) as error: reader_errors.append(str(error))
        finally: release()
    def receive_output():
        try:
            while chunk:=process.stdout.read1(4096):
                with stdout_lock: stdout.append(chunk)
        except (OSError,ValueError) as error: reader_errors.append(str(error))
    reader=threading.Thread(target=receive,daemon=True)
    output=threading.Thread(target=receive_output,daemon=True)
    reader.start(); output.start()
    timed_out=False; status=None; kill_error=None; reap_error=None; join_error=None
    snapshot_complete=False; prefix_ready=False
    try: status=process.wait(timeout=deadline)
    except subprocess.TimeoutExpired:
        timed_out=True
        if helper is not None:
            diagnostic_end=time.monotonic()+DIAGNOSTIC_ALLOWANCE
            try:
                snapshot_request.set()
                _diagnostic_join(helper,max(0,diagnostic_end-time.monotonic()))
            except Exception as error: join_error=str(error)
            finally:
                snapshot_complete=snapshot_done.is_set()
                prefix_ready=snapshot_prefix_ready.is_set()
                snapshot_cancel.set()
                try: process.kill()
                except OSError as error: kill_error=str(error)
        else:
            try: process.kill()
            except OSError as error: kill_error=str(error)
        try: status=process.wait(timeout=600)
        except (OSError,subprocess.TimeoutExpired) as error: reap_error=str(error)
    finally:
        if not timed_out and helper is not None:
            snapshot_cancel.set(); snapshot_request.set()
        reader.join(timeout=600); output.join(timeout=600)
        if not reader.is_alive(): process.stderr.close()
        if not output.is_alive(): process.stdout.close()
        try: process.stdin.close()
        except (OSError,ValueError): pass
    try: usage_after=_usage_sample() if retain_timeout else None
    except OSError: usage_after=None
    with stderr_lock: stderr_bytes=b''.join(stderr)
    with stdout_lock: stdout_bytes=b''.join(stdout)
    if timed_out:
        wall=time.monotonic()-started
        witness_error=None
        try: witness(argv,status,wall,stderr_bytes,injected)
        except Exception as error: witness_error=str(error)
        paths=[]; failures=[]
        if retain_timeout:
            prefixes=snapshot_slot.get('prefix_lengths') if prefix_ready else None
            report={
                'command':argv,
                'fixture_wall_seconds':wall,
                'fixture_deadline_seconds':deadline,
                'diagnostic_allowance_seconds':DIAGNOSTIC_ALLOWANCE,
                'snapshot_complete':snapshot_complete,
                'snapshot_reason':None if snapshot_complete else 'diagnostic-budget-expired',
                'snapshot':snapshot_slot.get('snapshot') if snapshot_complete else None,
                'pre_kill_prefix_lengths':prefixes,
                'after_kill_capture':{
                    'stdout_bytes':len(stdout_bytes)-prefixes['stdout'] if prefixes else None,
                    'stderr_bytes':len(stderr_bytes)-prefixes['stderr'] if prefixes else None,
                    'stdout_eof':not output.is_alive(), 'stderr_eof':not reader.is_alive()},
                'kill_attempted':True, 'kill_error':kill_error,
                'reap_status':status, 'reap_error':reap_error,
                'reader_errors':reader_errors, 'reader_alive':reader.is_alive(),
                'output_alive':output.is_alive(), 'diagnostic_join_error':join_error,
                'witness_error':witness_error,
                'usage':{'source':'RUSAGE_CHILDREN','scope':'compare-reaped-children',
                         'before':usage_before,'after':usage_after,
                         'difference':_usage_difference(usage_before,usage_after)},
                'load':{'value':None,'source':'unavailable','scope':'unavailable',
                        'reason':'proc-provenance-not-established-by-this-control'}}
            try: paths,failures=_retain_timeout(mode,report,stdout_bytes,stderr_bytes)
            except Exception as error: failures=[f'timeout-retention: {error}']
        raise AssertionError('observation fixture deadline exceeded; artifacts='+str(paths)+
                             '; retention_failures='+str(failures)+'; witness_error='+str(witness_error))
    witness(argv,status,time.monotonic()-started,stderr_bytes,injected)
    if reader.is_alive() or output.is_alive(): raise AssertionError('observation fixture deadline exceeded')
    if reader_errors: raise AssertionError('observation reader failed: '+str(reader_errors))
    if not injected and mode != 'disabled': complete_capture(stderr_bytes)
    return subprocess.CompletedProcess(argv,status,stdout_bytes,stderr_bytes)


def evidence_bound(status):
    """Check total attempts conservatively against ordinary slots before content use."""
    fixtures=json.loads(Path('docs/datasets/org.peer-network.observe.fixtures.json').read_text())['rows']
    bound=next(row['ordinary_records'] for row in fixtures if row['name']=='complete-evidence')
    print(f'OBSERVATION-EVIDENCE attempted={status["attempted_records"]} bound={bound} sink=evidence')
    if status['attempted_records'] > bound:
        raise AssertionError('complete-evidence record bound exceeded')


def complete_capture(stderr):
    """Refuse incomplete evidence before any enabled-stream content assertion."""
    try:
        rows = [json.loads(line) for line in stderr.splitlines()]
    except (ValueError, UnicodeError) as error:
        raise AssertionError('OBSERVATION-CAPTURE-INCOMPLETE: malformed stream') from error
    if any(not isinstance(row, dict) for row in rows):
        raise AssertionError('OBSERVATION-CAPTURE-INCOMPLETE: non-record stream')
    statuses = [row for row in rows if row.get('kind') == 'observation_status']
    if len(statuses) != 1:
        raise AssertionError('OBSERVATION-CAPTURE-INCOMPLETE: final status missing or repeated')
    status = statuses[0]
    evidence_bound(status)
    fields = ('lost_records', 'undelivered_records', 'in_flight_records', 'drain_timeouts')
    if any(status.get(field) != 0 for field in fields):
        raise AssertionError('OBSERVATION-CAPTURE-INCOMPLETE: ' + json.dumps(status, sort_keys=True))
    try:
        reconcile_publication(status, len(rows) - 1)
    except (AssertionError, KeyError) as error:
        raise AssertionError('OBSERVATION-CAPTURE-INCOMPLETE: ' + str(error)) from error
    return rows


def expanded(value, artifact_root=None):
    """Read and verify lossless JSON object references before judging measurements."""
    if artifact_root is None:
        artifact_root = Path(os.environ.get('PN_OBSERVE_ARTIFACT_DIR', '.lane/observations'))
    if isinstance(value, dict):
        if value.get('encoding') == 'json' and 'artifact' in value:
            artifact = value['artifact']
            relative = Path(artifact['path'])
            assert not relative.is_absolute()
            payload = (artifact_root / relative).read_bytes()
            assert artifact['algorithm'] == 'sha256'
            assert len(payload) == artifact['length_bytes']
            assert hashlib.sha256(payload).hexdigest() == artifact['digest']
            return expanded(json.loads(payload), artifact_root)
        return {key: expanded(child, artifact_root) for key, child in value.items()}
    if isinstance(value, list):
        return [expanded(child, artifact_root) for child in value]
    return value


def distribution(summary):
    assert summary["counter_accuracy"] == "exact"
    assert summary["lost_counter_updates"] == 0
    result={}
    for row in summary['instruments']:
        if row['name'].endswith(('started_operations','completed_operations')) and row['counter']>0:
            key=(row['name'],row.get('outcome',''))
            result[key]=result.get(key,0)+row['counter']
    return result


def complete_title_summary(rows, history):
    """Name bounded-drain loss before attempting to read a title summary."""
    statuses = [row for row in rows if row.get('kind') == 'observation_status']
    if len(statuses) != 1:
        raise AssertionError(f'title capture status missing or repeated: history={history}')
    status = statuses[0]
    fields = ('lost_records', 'undelivered_records', 'drain_timeouts', 'in_flight_records')
    if any(status.get(field) != 0 for field in fields):
        raise AssertionError(f'title capture incomplete at bounded drain: history={history} in_flight_records={status.get("in_flight_records")} status={status}')
    summaries = [row['metrics'] for row in rows if row.get('kind') == 'metric_summary']
    if len(summaries) != 1:
        raise AssertionError(f'title metric summary missing or repeated after complete drain: history={history}')
    return expanded(summaries[0])


class BuildKinds(unittest.TestCase):
    """Checks on binaries retained by the package-scoped recipe steps."""

    @staticmethod
    def binary(package, kind):
        root = Path(os.environ.get('PN_OBSERVATION_RECIPE_ROOT', '.lane/observation-recipes'))
        path = root / package / kind / package
        if not path.is_file():
            raise AssertionError(f'undeclared or absent recipe artifact: {path}')
        return str(path.resolve())

    def test_environment_off_with_option(self):
        """The optional environment selection leaves a release result and silent Off mode intact.
        ´claim:discipline:environment-off-selection-is-silent´
        ´test:integration:test-environment-off-with-option´
        """
        env = {key: value for key, value in os.environ.items()
               if key not in ('PN_OBSERVE_LEVEL', 'PN_OBSERVE_DISABLE')}
        env['PN_OBSERVE_DISABLE'] = '1'
        env['PN_EDITION'] = 'schema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0'
        binary = self.binary('pn', 'release')
        plain = subprocess.run([binary, 'edition'], env=env, capture_output=True, timeout=30, check=False)
        selected = subprocess.run([binary, '--log-environment-context', 'edition'],
                                  env=env, capture_output=True, timeout=30, check=False)
        self.assertEqual(selected.returncode, plain.returncode)
        self.assertEqual(selected.stdout, plain.stdout)
        self.assertEqual(selected.stderr, b'')
        self.assertEqual(plain.stderr, b'')

    @staticmethod
    def invoke(package, kind, argument, mode):
        env = {key: value for key, value in os.environ.items()
               if key not in ('PN_OBSERVE_LEVEL', 'PN_OBSERVE_DISABLE')}
        if mode == 'off':
            env['PN_OBSERVE_DISABLE'] = '1'
        else:
            env['PN_OBSERVE_LEVEL'] = mode
        return subprocess.run([BuildKinds.binary(package, kind), argument],
                              env=env, capture_output=True, timeout=30, check=False)

    @staticmethod
    def host_version(kind, level='default', switch=None, observation_disable=None):
        env = {key: value for key, value in os.environ.items()
               if key not in ('PN_OBSERVE_LEVEL', 'PN_OBSERVE_DISABLE', 'PN_DEBUG_VERSION_DISABLE')}
        env['PN_OBSERVE_LEVEL'] = level
        if switch is not None:
            env['PN_DEBUG_VERSION_DISABLE'] = switch
        if observation_disable is not None:
            env['PN_OBSERVE_DISABLE'] = observation_disable
        return subprocess.run([BuildKinds.binary('pn', kind), '--version'],
                              env=env, capture_output=True, timeout=30, check=False)

    @staticmethod
    def host_rows(result):
        return [json.loads(line) for line in result.stderr.splitlines()]

    def test_debug_version_switch_values(self):
        """The debug switch admits absence and exact 1 and refuses every other present value before a version result.
        ´claim:discipline:debug-version-switch-values´
        ´test:integration:test-debug-version-switch-values´
        """
        for switch in (None, '1'):
            result = self.host_version('debug', switch=switch)
            self.assertEqual(result.returncode, 0, (switch, result.stderr))
            self.assertEqual(json.loads(result.stdout)['kind'], 'version')
        for switch in ('', '0', 'true', '2', '01', ' 1', '1 ', '1\n'):
            result = self.host_version('debug', switch=switch)
            self.assertEqual((result.returncode, result.stdout), (2, b''), switch)
            rows = self.host_rows(result)
            self.assertEqual((len(rows), rows[0]['kind'], rows[0]['fields']['exit_code']),
                             (1, 'usage_error', 2), switch)
        env = {os.fsencode(key): os.fsencode(value) for key, value in os.environ.items()
               if key not in ('PN_OBSERVE_LEVEL', 'PN_OBSERVE_DISABLE', 'PN_DEBUG_VERSION_DISABLE')}
        env[b'PN_DEBUG_VERSION_DISABLE'] = bytes([255])
        refused = subprocess.run([self.binary('pn', 'debug'), '--version'], env=env,
                                 capture_output=True, timeout=30, check=False)
        self.assertEqual((refused.returncode, refused.stdout), (2, b''))

    def test_release_ignores_debug_version_switch(self):
        """No switch value changes a release artifact's status, result or emitted observation kinds and levels; release emits no load warning.
        ´claim:discipline:release-version-switch-nonreading´
        ´test:integration:test-release-ignores-debug-version-switch´
        """
        for level in ('default', 'trace', 'error'):
            baseline = self.host_version('release', level=level)
            self.assertEqual(baseline.returncode, 0, (level, baseline.stderr))
            baseline_rows = self.host_rows(baseline)
            self.assertFalse(any(row.get('fields', {}).get('event') == 'debug_build_load'
                                 for row in baseline_rows), (level, baseline_rows))
            baseline_shape = Counter((row['kind'], row.get('level'), row.get('fields', {}).get('event'))
                                     for row in baseline_rows)
            for switch in ('', '0', '1', 'invalid'):
                changed = self.host_version('release', level=level, switch=switch)
                self.assertEqual((changed.returncode, changed.stdout),
                                 (baseline.returncode, baseline.stdout), (level, switch))
                rows = self.host_rows(changed)
                self.assertEqual(Counter((row['kind'], row.get('level'), row.get('fields', {}).get('event'))
                                         for row in rows), baseline_shape, (level, switch))
                self.assertFalse(any(row['kind'] == 'usage_error' or
                                     row.get('fields', {}).get('event') == 'debug_build_load'
                                     for row in rows), (level, switch, rows))
            environment = {os.fsencode(key): os.fsencode(value) for key, value in os.environ.items()
                           if key not in ('PN_OBSERVE_LEVEL', 'PN_OBSERVE_DISABLE', 'PN_DEBUG_VERSION_DISABLE')}
            environment[b'PN_OBSERVE_LEVEL'] = level.encode()
            environment[b'PN_DEBUG_VERSION_DISABLE'] = bytes([255])
            changed = subprocess.run([self.binary('pn', 'release'), '--version'], env=environment,
                                     capture_output=True, timeout=30, check=False)
            self.assertEqual((changed.returncode, changed.stdout),
                             (baseline.returncode, baseline.stdout), (level, 'non-Unicode'))
            rows = self.host_rows(changed)
            self.assertEqual(Counter((row['kind'], row.get('level'), row.get('fields', {}).get('event'))
                                     for row in rows), baseline_shape, (level, 'non-Unicode'))

    def test_host_version_undescribed(self):
        """Both retained pn recipe artifacts state the decided undescribed version result.
        ´claim:discipline:host-version-undescribed´
        ´test:integration:test-host-version-undescribed´
        """
        for kind in ('release', 'debug'):
            result = self.host_version(kind)
            self.assertEqual(result.returncode, 0, (kind, result.stderr))
            self.assertEqual(json.loads(result.stdout)['fields']['version'], 'pn undescribed', kind)

    def test_debug_load_warning_levels(self):
        """Each accepted debug switch state offers one WARN at default and none at error level.
        ´claim:discipline:debug-build-load-warning-levels´
        ´test:integration:test-debug-load-warning-levels´
        """
        for switch, state in ((None, 'on'), ('1', 'switched_off')):
            for level, count in (('default', 1), ('error', 0)):
                result = self.host_version('debug', level=level, switch=switch)
                self.assertEqual(result.returncode, 0)
                warnings = [row for row in self.host_rows(result)
                            if row.get('fields', {}).get('event') == 'debug_build_load']
                self.assertEqual(len(warnings), count, (switch, level, warnings))
                if warnings:
                    self.assertEqual((warnings[0]['level'], warnings[0]['fields']['epoch_version_query'],
                                      warnings[0]['fields']['version_query_switch']),
                                     ('WARN', state, 'PN_DEBUG_VERSION_DISABLE'))
                    self.assertEqual(warnings[0]['fields']['message']['content']['data'], 'debug build')
                    self.assertEqual(warnings[0]['fields']['build_kind'], 'debug')

    def test_version_setting_precedence(self):
        """Observation selection refuses before an invalid debug version switch and no load warning is attempted.
        ´claim:discipline:version-setting-precedence´
        ´test:integration:test-version-setting-precedence´
        """
        result = self.host_version('debug', level='nonsense', switch='invalid')
        self.assertEqual((result.returncode, result.stdout), (2, b''))
        rows = self.host_rows(result)
        self.assertEqual(len(rows), 1, rows)
        self.assertEqual(rows[0]['kind'], 'usage_error')
        self.assertIn('PN_OBSERVE_LEVEL', rows[0]['message'])

    def test_host_version_matches_warning(self):
        """The debug artifact's version result and load warning carry the same compiled statement.
        ´claim:discipline:host-version-warning-agreement´
        ´test:integration:test-host-version-matches-warning´
        """
        result = self.host_version('debug')
        self.assertEqual(result.returncode, 0)
        version = json.loads(result.stdout)['fields']['version']
        warnings = [row for row in self.host_rows(result)
                    if row.get('fields', {}).get('event') == 'debug_build_load']
        self.assertEqual(len(warnings), 1)
        self.assertEqual(warnings[0]['fields']['version']['content']['data'], version)

    def test_compiled_kind_admission(self):
        """Off is admitted by each release artifact and refused with an enabled error by each debug artifact; enabled neighbours run.
        ´claim:discipline:recipe-artifact-compiled-kind-admission´
        ´test:integration:test-compiled-kind-admission´
        """
        for package in ('documents', 'pn', 'pn-credential-generator'):
            for kind in ('release', 'debug'):
                off = self.invoke(package, kind, '--help', 'off')
                expected = 0 if kind == 'release' else 2
                self.assertEqual(off.returncode, expected, (package, kind))
                self.assertEqual(bool(off.stdout), kind == 'release', (package, kind))
                if kind == 'release':
                    self.assertEqual(off.stderr, b'', package)
                else:
                    rows = [json.loads(line) for line in off.stderr.splitlines()]
                    self.assertEqual(len(rows), 1, package)
                    self.assertEqual((rows[0]['kind'], rows[0]['fields']['exit_code']),
                                     ('usage_error', 2), package)
                enabled = self.invoke(package, kind, '--help', 'error')
                self.assertEqual((enabled.returncode, enabled.stderr), (0, b''), (package, kind))
                self.assertTrue(enabled.stdout.endswith(b'\n'), (package, kind))

    def test_invalid_disable_reports_usage(self):
        """Disable refusals report usage in both kinds, except the valid release switch and level conflict, which stays silent.
        ´claim:discipline:invalid-observe-disable-is-reported´
        ´test:integration:test-invalid-disable-reports-usage´
        """
        for package in ('documents', 'pn', 'pn-credential-generator'):
            for kind in ('release', 'debug'):
                for name, disable, level, silent in (
                    ('malformed-alone', b'mistyped', None, False),
                    ('malformed-with-level', b'mistyped', b'default', False),
                    ('non-unicode-with-level', bytes([255]), b'default', False),
                    ('valid-with-level', b'1', b'default', True),
                ):
                    env = {os.fsencode(key): os.fsencode(value) for key, value in os.environ.items()
                           if key not in ('PN_OBSERVE_DISABLE', 'PN_OBSERVE_LEVEL',
                                          'PN_DEBUG_VERSION_DISABLE')}
                    env[b'PN_OBSERVE_DISABLE'] = disable
                    if level is not None:
                        env[b'PN_OBSERVE_LEVEL'] = level
                    result = subprocess.run([self.binary(package, kind), '--help'], env=env,
                                            capture_output=True, timeout=30, check=False)
                    self.assertEqual((result.returncode, result.stdout), (2, b''),
                                     (package, kind, name))
                    if silent and kind == 'release':
                        self.assertEqual(result.stderr, b'', (package, kind, name))
                    else:
                        rows = [json.loads(line) for line in result.stderr.splitlines()]
                        self.assertEqual(len(rows), 1, (package, kind, name, rows))
                        self.assertEqual((rows[0]['kind'], rows[0]['fields']['exit_code']),
                                         ('usage_error', 2), (package, kind, name))

    def test_version_build_kind(self):
        """Each recipe artifact's version result names its compiled kind in every admitted mode.
        ´claim:discipline:recipe-artifact-version-build-kind´
        ´test:integration:test-version-build-kind´
        """
        for package in ('documents', 'pn', 'pn-credential-generator'):
            for kind in ('release', 'debug'):
                modes = ('error', 'default', 'trace', 'off') if kind == 'release' else ('error', 'default', 'trace')
                for mode in modes:
                    result = self.invoke(package, kind, '--version', mode)
                    self.assertEqual(result.returncode, 0, (package, kind, mode, result.stderr))
                    self.assertTrue(result.stdout.endswith(b'\n'), (package, kind, mode))
                    answer = json.loads(result.stdout)
                    self.assertEqual(answer['fields']['build_kind'], kind, (package, mode))
                    self.assertEqual(answer['kind'], 'version', (package, mode))

    def test_failed_help_version_write(self):
        """A failed help or version result write is a terminal failure for each shipped recipe artifact.
        ´claim:discipline:recipe-artifact-failed-result-write´
        ´test:integration:test-failed-help-version-write´
        """
        for package in ('documents', 'pn', 'pn-credential-generator'):
            for kind in ('release', 'debug'):
                for argument in ('--help', '--version'):
                    env = {key: value for key, value in os.environ.items()
                           if key not in ('PN_OBSERVE_LEVEL', 'PN_OBSERVE_DISABLE')}
                    env['PN_OBSERVE_LEVEL'] = 'error'
                    result = subprocess.run(['sh', '-c', 'exec "$1" "$2" > /dev/full',
                                             'sh', self.binary(package, kind), argument],
                                            env=env, capture_output=True, timeout=30, check=False)
                    self.assertEqual((result.returncode, result.stdout), (1, b''),
                                     (package, kind, argument))
                    rows = [json.loads(line) for line in result.stderr.splitlines()]
                    self.assertEqual(len(rows), 1, (package, kind, argument, rows))
                    if package == 'pn':
                        self.assertEqual(rows[0]['level'], 'ERROR', (package, kind, argument))
                        message = rows[0]['fields']['message']['content']['data']
                    else:
                        self.assertEqual(rows[0]['kind'], 'diagnostic', (package, kind, argument))
                        message = rows[0]['message']
                    self.assertEqual(message, 'failed to write JSON result to stdout',
                                     (package, kind, argument))

    def test_global_report_on_terminal(self):
        """For a bounded fixture, a shipped documents report is a whole stdout result on a pipe and a terminal.
        ´claim:discipline:recipe-artifact-global-report-terminal´
        ´test:integration:test-global-report-on-terminal´
        """
        binary = self.binary('documents', 'release')
        env = {key: value for key, value in os.environ.items()
               if key not in ('PN_OBSERVE_LEVEL', 'PN_OBSERVE_DISABLE')}
        env['PN_OBSERVE_DISABLE'] = '1'
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'docs/inputs').mkdir(parents=True)
            (root / 'docs/templates/docs').mkdir(parents=True)
            (root / 'ci').mkdir()
            (root / 'Cargo.toml').write_text('[workspace]\nmembers=[]\n')
            (root / 'ci/vendor-packages.toml').write_text('schema=1\npackages=[]\n')
            (root / 'docs/inputs/items.toml').write_text(
                'namespace="org.peer-network.test.items"\nversion=[1,0,0]\n[[rows]]\nname="alpha"\ncount=2\n')
            (root / 'docs/templates/docs/result.md.j2').write_text(
                "{{ row('org.peer-network.test.items', name='alpha').count | number }}\n")
            subprocess.run(['git', 'init', '--quiet', str(root)], check=True, capture_output=True)
            command = [binary, '--root', str(root), '--output=report', 'generate', 'check']
            piped = subprocess.run(command, env=env, capture_output=True, timeout=30, check=False)
            self.assertEqual((piped.returncode, piped.stderr), (0, b''), piped.stdout)
            self.assertTrue(piped.stdout.endswith(b'\n'))
            self.assertLess(len(piped.stdout), 2048)
            expected = json.loads(piped.stdout)
            master, slave = os.openpty()
            try:
                terminal = subprocess.run(command, env=env, stdout=slave, stderr=subprocess.PIPE,
                                          timeout=30, check=False)
                os.close(slave)
                slave = -1
                received = bytearray()
                while True:
                    try:
                        chunk = os.read(master, 65536)
                    except OSError:
                        break
                    if not chunk:
                        break
                    received.extend(chunk)
            finally:
                os.close(master)
                if slave >= 0:
                    os.close(slave)
            self.assertEqual((terminal.returncode, terminal.stderr), (0, b''))
            self.assertEqual(json.loads(received), expected)

    def test_debug_error_level_terminal_failure(self):
        """A debug recipe document runtime failure attempts a terminal error at error level.
        ´claim:discipline:debug-recipe-error-level-terminal-failure´
        ´test:integration:test-debug-error-level-terminal-failure´
        """
        env = {key: value for key, value in os.environ.items()
               if key not in ('PN_OBSERVE_LEVEL', 'PN_OBSERVE_DISABLE')}
        env['PN_OBSERVE_LEVEL'] = 'error'
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'docs/inputs').mkdir(parents=True)
            (root / 'docs/templates/docs').mkdir(parents=True)
            (root / 'ci').mkdir()
            (root / 'Cargo.toml').write_text('[workspace]\nmembers=[]\n')
            (root / 'ci/vendor-packages.toml').write_text('schema=1\npackages=[]\n')
            (root / 'docs/inputs/items.toml').write_text("namespace = 'wrong'\n")
            subprocess.run(['git', 'init', '--quiet', str(root)], check=True, capture_output=True)
            result = subprocess.run([self.binary('documents', 'debug'), '--root', str(root),
                                     'generate', 'check'], env=env, capture_output=True,
                                    timeout=30, check=False)
        self.assertEqual((result.returncode, result.stdout), (1, b''))
        rows = [json.loads(line) for line in result.stderr.splitlines()]
        self.assertEqual(sum(row.get('level') == 'ERROR' for row in rows), 1, rows)
        self.assertFalse(any(row.get('kind') in ('observation_status', 'metric_summary')
                             for row in rows), rows)


class Processes(unittest.TestCase):
    def test_cutoff_capture_interval(self):
        """Claim: With one reserved write at cutoff, either capture endpoint reconciles while missing completed records, excess captures, multiple reservations and inconsistent attempted totals refuse; without a reservation the interval collapses to equality.
        ´claim:discipline:cutoff-capture-respects-single-reservation´
        ´test:integration:test-cutoff-capture-interval´
        """
        status=dict(delivered_records=4,in_flight_records=1,lost_records=2,undelivered_records=3,attempted_records=10)
        for captured in (4,5):reconcile_publication(status,captured)
        for captured in (3,6):
            with self.assertRaises(AssertionError):reconcile_publication(status,captured)
        for changed in (status|{'in_flight_records':2},status|{'attempted_records':9}):
            with self.assertRaises(AssertionError):reconcile_publication(changed,4)
        complete=status|{'in_flight_records':0,'attempted_records':9}
        reconcile_publication(complete,4)
        with self.assertRaises(AssertionError):reconcile_publication(complete,5)

    def test_numeric_entry(self):
        """Claim: Exact numeric charge and three typed refusals retain identical stdout and exit across disabled, default and trace observation; default and trace count the same numeric outcomes, trace retains public coordinate content, and immutable value reads introduce no operations.
        ´claim:discipline:numeric-carriers-are-observed-without-changing-values´
        ´test:integration:test-numeric-entry´
        """
        outputs={};outcomes={}
        for mode in ('disabled','default','trace'):
            result=compare([str(Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate/examples/numeric_observation'),mode],mode,
                           os.environ|{'PN_OBSERVE_LEVEL':'trace' if mode=='trace' else 'default'})
            self.assertEqual(result.returncode,0,result.stderr.decode())
            outputs[mode]=result.stdout
            self.assertEqual(json.loads(result.stdout),{'charged':'30','price':'6','numeraire':'public-numeraire','refused':[True,True,True]})
            if mode=='disabled':continue
            rows=[json.loads(line) for line in result.stderr.splitlines()]
            summary=expanded(next(row['metrics'] for row in rows if row.get('kind')=='metric_summary'))
            stem='records__root__sig__design__records__'
            outcomes[mode]={k:v for k,v in distribution(summary).items() if k[0].startswith(stem)}
            self.assertEqual(outcomes[mode][stem+'completed_operations','refusal'],3)
            self.assertEqual(outcomes[mode][stem+'completed_operations','success'],13)
            self.assertNotIn((stem+'completed_operations','error'),outcomes[mode])
            if mode=='trace':self.assertIn('public-numeraire',json.dumps(expanded(rows)))
            print('RECORDS-NUMERIC level='+mode+' distribution='+json.dumps({str(k):v for k,v in outcomes[mode].items()},sort_keys=True))
        self.assertEqual(outputs['disabled'],outputs['default'])
        self.assertEqual(outputs['default'],outputs['trace'])
        self.assertEqual(outcomes['default'],outcomes['trace'])

    def test_burn_entry(self):
        """Claim: A valid burn history and two invalid histories retain identical outputs at disabled, default and trace levels; all thirty carrier, declaration and content-digest boundaries are counted, two recognition refusals remain refusals, and trace preserves the public evidence.
        ´claim:discipline:burn-recognition-retains-observed-outcomes´
        ´test:integration:test-burn-entry´
        """
        outputs={};outcomes={}
        for mode in ('disabled','default','trace'):
            result=compare([str(Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate/examples/burn_observation'),mode],mode,
                           os.environ|{'PN_OBSERVE_LEVEL':'trace' if mode=='trace' else 'default'})
            self.assertEqual(result.returncode,0,result.stderr.decode())
            outputs[mode]=result.stdout
            self.assertEqual(json.loads(result.stdout),{'markers':3,'destructions':2,'refused':[True,True]})
            if mode=='disabled':continue
            rows=[json.loads(line) for line in result.stderr.splitlines()]
            summary=expanded(next(row['metrics'] for row in rows if row.get('kind')=='metric_summary'))
            stem='records__root__sig__design__records__'
            outcomes[mode]={k:v for k,v in distribution(summary).items() if k[0].startswith(stem)}
            self.assertEqual(outcomes[mode][stem+'completed_operations','refusal'],2)
            self.assertEqual(outcomes[mode][stem+'completed_operations','success'],28)
            self.assertEqual(sum(row['counter'] for row in summary['instruments'] if row['name']==stem+'completed_operations' and row['operation']=='digest-marker-policy' and row['outcome']=='success'),6)
            self.assertNotIn((stem+'completed_operations','error'),outcomes[mode])
            if mode=='trace':self.assertIn('fixture assumption, not chain evidence',json.dumps(expanded(rows)))
            print('RECORDS-BURN level='+mode+' distribution='+json.dumps({str(k):v for k,v in outcomes[mode].items()},sort_keys=True))
        self.assertEqual(outputs['disabled'],outputs['default'])
        self.assertEqual(outputs['default'],outputs['trace'])
        self.assertEqual(outcomes['default'],outcomes['trace'])

    def test_epoch_inputs(self):
        """Claim: Compiler parameters, package verification and joined compilation preserve complete public successful results, title evidence, ledger values, cells, recipients, sparse base, emission and support, typed refusals and irrational holds with observation disabled, default and trace. Enabled observation accounts for all nested invocations; trace carries the verified source and compiled result without changing either.
        ´claim:discipline:epoch-inputs-retain-observed-results´
        ´test:integration:test-epoch-inputs´
        """
        samples = {}
        for mode in ('disabled', 'default', 'trace'):
            env = os.environ | {'PN_OBSERVE_LEVEL': 'trace' if mode == 'trace' else 'default'}
            result = compare([str(Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate/examples/epoch_observation'), mode], mode, env)
            self.assertEqual(result.returncode, 0, result.stderr.decode())
            samples[mode] = result.stdout
            self.assertIn(b'MissingProfile', result.stdout)
            self.assertIn(b'CompilerInputs', result.stdout)
            self.assertIn(b'FinalLedger', result.stdout)
            self.assertIn(b'Boundary', result.stdout)
            self.assertIn(b'Irrational', result.stdout)
            self.assertIn(b'CompiledState', result.stdout)
            self.assertIn(b'TitleReplay', result.stdout)
            self.assertIn(b'Binding', result.stdout)
            if mode == 'disabled': continue
            rows = [json.loads(line) for line in result.stderr.splitlines()]
            summary = expanded(next(row['metrics'] for row in rows if row.get('kind') == 'metric_summary'))
            stem = 'epoch__root__sig__design__epoch__'
            accounting = distribution(summary)
            self.assertEqual(accounting[stem+'started_operations', ''], 116)
            instruments = {row['name']: row for row in summary['instruments'] if row['name'].startswith(stem)}
            self.assertEqual(instruments[stem+'elapsed_seconds']['count'], 116)
            if mode == 'trace':
                for marker in (b'bind_inputs', b'formula_edition', b'MissingProfile', b'depth_mass', b'compile_ledger', b'RecognizedMarkers', b'FinalLedger', b'fold_cells', b'coefficient', b'Irrational', b'resolve_recipients', b'compile_base', b'BaseAllocation', b'HeldCoefficient', b'compile_support', b'StandingSupport', b'Products', b'verify_package', b'compile_final_state', b'CompiledState'):
                    self.assertIn(marker, result.stderr)
        self.assertEqual(samples['disabled'], samples['default'])
        self.assertEqual(samples['default'], samples['trace'])

    def test_graph_partition(self):
        """Claim: The real public partition operation returns identical whole-act blocks with observation disabled, default and trace; default and trace retain two graph invocations and elapsed samples, while trace records the complete public input and graph result.
        ´claim:discipline:graph-partition-is-observed-without-changing-results´
        ´test:integration:test-graph-partition´
        """
        samples = {}; accounting = {}
        for mode in ('disabled', 'default', 'trace'):
            env = os.environ | {'PN_OBSERVE_LEVEL': 'trace' if mode == 'trace' else 'default'}
            result = compare([str(Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate/examples/partition_observation'), mode], mode, env)
            self.assertEqual(result.returncode, 0, result.stderr.decode())
            samples[mode] = result.stdout
            self.assertEqual(json.loads(result.stdout), {'partition_cases': [
                {'nodes': 2, 'edges': 0, 'blocks': [[2], [3]]},
                {'nodes': 10, 'edges': 45, 'blocks': [list(range(2, 12))]}]})
            if mode == 'disabled': continue
            rows = [json.loads(line) for line in result.stderr.splitlines()]
            summary = expanded(next(row['metrics'] for row in rows if row.get('kind') == 'metric_summary'))
            stem = 'graph__root__sig__design__graph__'
            accounting[mode] = {key: value for key, value in distribution(summary).items() if key[0].startswith(stem)}
            self.assertEqual(accounting[mode][stem+'started_operations', ''], 2)
            self.assertEqual(accounting[mode][stem+'completed_operations', 'success'], 2)
            instruments = {row['name']: row for row in summary['instruments'] if row['name'].startswith(stem)}
            self.assertEqual(instruments[stem+'elapsed_seconds']['count'], 2)
            if mode == 'trace':
                for marker in (b'partition_dependencies', b'authentication_evidence', b'asserted_parents', b'Graph'):
                    self.assertIn(marker, result.stderr)
        self.assertEqual(samples['disabled'], samples['default'])
        self.assertEqual(samples['default'], samples['trace'])
        self.assertEqual(accounting['default'], accounting['trace'])

    def test_graph_registration(self):
        """Claim: Registration projection, reconstruction and revalidation return identical complete public results with observation disabled, default and trace; the three successful operations and two explicit refusals retain their own graph accounting, and trace includes the full public history and graph.
        ´claim:discipline:registration-formation-retains-observed-results´
        ´test:integration:test-graph-registration´
        """
        samples={};accounting={}
        for mode in ('disabled','default','trace'):
            env=os.environ | {'PN_OBSERVE_LEVEL':'trace' if mode=='trace' else 'default'}
            result=compare([str(Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate/examples/registration_observation'),mode],mode,env)
            self.assertEqual(result.returncode,0,result.stderr.decode())
            samples[mode]=result.stdout
            values=json.loads(result.stdout)
            self.assertEqual(values['valid'],'Ok(())')
            self.assertIn('Unapproved',values['denied'])
            self.assertIn('GraphMismatch',values['invalid'])
            self.assertIn('Profile',values['projection'])
            if mode=='disabled':continue
            rows=[json.loads(line) for line in result.stderr.splitlines()]
            summary=expanded(next(row['metrics'] for row in rows if row.get('kind')=='metric_summary'))
            stem='graph__root__sig__design__graph__'
            accounting[mode]={key:value for key,value in distribution(summary).items() if key[0].startswith(stem)}
            self.assertEqual(accounting[mode],{(stem+'started_operations',''):5,(stem+'completed_operations','success'):3,(stem+'completed_operations','refusal'):2})
            self.assertEqual(next(row for row in summary['instruments'] if row['name']==stem+'elapsed_seconds')['count'],5)
            if mode=='trace':
                for marker in ('authentication_evidence','logical_time','RegistrationProjection','validate_registration_graph'):
                    self.assertIn(marker,result.stderr.decode())
        self.assertEqual(samples['disabled'],samples['default'])
        self.assertEqual(samples['default'],samples['trace'])
        self.assertEqual(accounting['default'],accounting['trace'])

    def test_graph_formation(self):
        """Claim: Affinity, Publish, Owner, Participant, Review, Send, Bid, Opinion, Join Request, Tag, Leave, Reference, Invitation, De-invite, Withdraw, Rescind, Accept and Ratify projection, reconstruction, revalidation complete-act title indexing scoped six-clause recognition compliant boundary title replay and selected/rejected candidate evaluation return identical complete public results with observation disabled, default and trace; the forty successful operations and six explicit refusals retain their own graph accounting, and trace includes the full public history and graph.
        ´claim:discipline:affinity-formation-retains-observed-results´
        ´test:integration:test-graph-formation´
        """
        samples={};accounting={}
        for mode in ('disabled','default','trace'):
            env=os.environ | {'PN_OBSERVE_LEVEL':'trace' if mode=='trace' else 'default'}
            result=compare([str(Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate/examples/formation_observation'),mode],mode,env)
            self.assertEqual(result.returncode,0,result.stderr.decode())
            samples[mode]=result.stdout
            values=json.loads(result.stdout)
            self.assertEqual(values['valid'],'Ok(())')
            self.assertIn('Unapproved',values['denied'])
            self.assertIn('GraphMismatch',values['invalid'])
            self.assertIn('Type',values['projection'])
            self.assertIn('Content',values['publication'])
            self.assertIn('Item',values['ownership'])
            self.assertIn('Chat',values['participant'])
            self.assertIn('Comment',values['review'])
            self.assertIn('Message',values['send'])
            self.assertIn('Offer',values['bid'])
            self.assertIn('OpinionProjection',values['opinion'])
            self.assertIn('JoinRequestProjection',values['join_request'])
            self.assertIn('TagProjection',values['tag'])
            self.assertIn('LeaveProjection',values['leave'])
            self.assertIn('ReferenceProjection',values['reference'])
            self.assertIn('InvitationProjection',values['invitation'])
            self.assertIn('DeinviteProjection',values['deinvite'])
            self.assertIn('WithdrawProjection',values['withdraw'])
            self.assertIn('RescindProjection',values['rescind'])
            self.assertIn('AcceptProjection',values['accept'])
            self.assertIn('RatifyProjection',values['ratify'])
            self.assertIn('TitleInputs',values['title'])
            self.assertIn('SettlementEvidence',values['recognition'])
            self.assertIn('Boundary',values['wrong_boundary'])
            self.assertIn('TitleReplay',values['replay'])
            self.assertIn('Ok(Some(TitleReplay',values['selected_title'])
            self.assertEqual(values['rejected_title'],'Ok(None)')
            self.assertIn('GraphMismatch',values['partial_replay'])
            self.assertIn('GraphMismatch',values['partial_title'])
            self.assertIn('role: A',values['tag'])
            self.assertIn('role: T',values['tag'])
            self.assertIn('role: A',values['bid'])
            self.assertIn('role: T',values['bid'])
            self.assertIn('role: A',values['send'])
            self.assertIn('role: T',values['send'])
            self.assertIn('role: A',values['review'])
            self.assertIn('role: T',values['review'])
            self.assertIn('role: A',values['participant'])
            self.assertIn('role: T',values['participant'])
            self.assertIn('LicenseQualifiers',values['publication'])
            if mode=='disabled':continue
            rows=[json.loads(line) for line in result.stderr.splitlines()]
            summary=expanded(next(row['metrics'] for row in rows if row.get('kind')=='metric_summary'))
            stem='graph__root__sig__design__graph__'
            accounting[mode]={key:value for key,value in distribution(summary).items() if key[0].startswith(stem)}
            self.assertEqual(accounting[mode],{(stem+'started_operations',''):46,(stem+'completed_operations','success'):40,(stem+'completed_operations','refusal'):6})
            self.assertEqual(next(row for row in summary['instruments'] if row['name']==stem+'elapsed_seconds')['count'],46)
            if mode=='trace':
                for marker in ('authentication_evidence','logical_time','AffinityProjection','PublishProjection','OwnerProjection','ParticipantProjection','ReviewProjection','SendProjection','BidProjection','OpinionProjection','JoinRequestProjection','TagProjection','LeaveProjection','ReferenceProjection','InvitationProjection','DeinviteProjection','WithdrawProjection','RescindProjection','AcceptProjection','RatifyProjection','settles','accepts','LicenseQualifiers','validate_formation'):
                    self.assertIn(marker,result.stderr.decode())
        self.assertEqual(samples['disabled'],samples['default'])
        self.assertEqual(samples['default'],samples['trace'])
        self.assertEqual(accounting['default'],accounting['trace'])

    def test_title_suite(self):
        """Claim: Eight shared title histories and their five replay variations retain byte-identical complete boundary, event, parent-fault and time-evidence results with observation off, default and trace. Default and trace retain identical graph operation accounting; unavailable time and stamp faults change no title clause or event. The held partner-clause placement remains explicit.
        ´claim:discipline:title-suite-retains-observed-evidence´
        ´test:integration:test-title-suite´
        """
        status = dict(kind='observation_status', lost_records=0, undelivered_records=0,
                      drain_timeouts=0, in_flight_records=0)
        summary = dict(kind='metric_summary', metrics={})
        self.assertEqual(complete_title_summary([status, summary], 'control'), {})
        for field in ('lost_records', 'undelivered_records', 'drain_timeouts', 'in_flight_records'):
            with self.assertRaisesRegex(AssertionError, 'title capture incomplete at bounded drain'):
                complete_title_summary([dict(status, **{field: 1})], 'control')
        with self.assertRaisesRegex(AssertionError, 'in_flight_records=1'):
            complete_title_summary([dict(status, in_flight_records=1)], 'control')
        for rows in ([], [summary], [status, status, summary]):
            with self.assertRaisesRegex(AssertionError, 'title capture status missing or repeated'):
                complete_title_summary(rows, 'control')
        for rows in ([status], [status, summary, summary]):
            with self.assertRaisesRegex(AssertionError, 'title metric summary missing or repeated'):
                complete_title_summary(rows, 'control')
        binary=str(Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate/examples/title_observation')
        roster=run([binary,'list'])
        self.assertEqual(roster.returncode,0,roster.stderr.decode())
        histories=json.loads(roster.stdout)
        self.assertEqual(len(histories),8)
        samples={};accounting={}
        stem='graph__root__sig__design__graph__'
        for mode in ('disabled','default','trace'):
            env=os.environ | {'PN_OBSERVE_LEVEL':'trace' if mode=='trace' else 'default'}
            captured=[];diagnostics=[];values={};accounting[mode]={}
            for history,name in enumerate(histories):
                result=compare([binary,mode,str(history)],mode,env)
                self.assertEqual(result.returncode,0,result.stderr.decode())
                captured.append(result.stdout);diagnostics.append(result.stderr)
                captured_values=dict(json.loads(result.stdout))
                self.assertEqual(list(captured_values),[name])
                values.update(captured_values)
                if mode=='disabled':continue
                rows=[json.loads(line) for line in result.stderr.splitlines()]
                summary=complete_title_summary(rows, history)
                counts={key:value for key,value in distribution(summary).items() if key[0].startswith(stem)}
                self.assertGreater(counts[(stem+'started_operations','')],0)
                self.assertEqual(counts[(stem+'started_operations','')],counts[(stem+'completed_operations','success')])
                for key,value in counts.items():accounting[mode][key]=accounting[mode].get(key,0)+value
            samples[mode]=b''.join(captured)
            self.assertEqual(len(values),8)
            self.assertIn('Conflict',values['conflict'])
            self.assertIn('Transferred',values['resale'])
            self.assertIn('consumed:',values['fresh-retry'])
            self.assertIn('accept_target_is_buyer: false',values['wrong-partner'])
            if mode=='disabled':continue
            self.assertGreater(accounting[mode][(stem+'started_operations','')],0)
            self.assertEqual(accounting[mode][(stem+'started_operations','')],accounting[mode][(stem+'completed_operations','success')])
            if mode=='trace':
                for marker in ('TitleReplay','PartnerEvidence','consumed','Transferred','Conflict'):
                    self.assertIn(marker,b''.join(diagnostics).decode())
        self.assertEqual(samples['disabled'],samples['default'])
        self.assertEqual(samples['default'],samples['trace'])
        self.assertEqual(accounting['default'],accounting['trace'])

    def test_graph_dependency(self):
        """Claim: Every graph row matches the workspace feature union, every numeric row matches pn-records alone and every host row distinguishes its own resolved features from lock-only packages, so a dependency table cannot borrow another build's features or portray an unbuilt package as built.
        ´claim:discipline:graph-backend-retains-reviewed-identity´
        ´test:integration:test-graph-dependency´
        """
        import tomllib
        from dependency_identity import metadata, spellings
        workspace = tomllib.loads(Path('Cargo.toml').read_text())
        manifest = tomllib.loads(Path('packages/graph/Cargo.toml').read_text())
        self.assertEqual(workspace['workspace']['dependencies']['petgraph'], {'version': '0.8', 'features': ['serde-1']})
        self.assertEqual(manifest['dependencies']['petgraph'], {'workspace': True})
        data = metadata()
        self.assertEqual(spellings(data, 'pn-graph', {'petgraph'}), {'petgraph'})
        resolved = json.loads(subprocess.check_output(['cargo', 'metadata', '--offline', '--locked', '--format-version', '1']))
        package = next(row for row in resolved['packages'] if row['name'] == 'petgraph')
        self.assertEqual(package['version'], '0.8.3')
        node = next(row for row in resolved['resolve']['nodes'] if row['id'] == package['id'])
        self.assertEqual(set(node['features']), {'default', 'std', 'graphmap', 'stable_graph', 'matrix_graph', 'serde-1', 'serde', 'serde_derive'})
        declarations = tomllib.loads(Path('docs/inputs/graph-dependencies.toml').read_text())['rows']
        locked = tomllib.loads(Path('Cargo.lock').read_text())['package']

        def feature_tree(owner, edges=None, root=None):
            command = ['cargo', 'tree', '--offline', '--locked', '--prefix', 'none', '--format', '{p}|{f}', '--no-dedupe']
            command += ['--workspace'] if owner == 'workspace' else ['-p', owner]
            if edges:
                command += ['-e', edges]
            if root is not None:
                command.remove('--locked')  # The private mutation adds an edge.
            started = time.monotonic()
            output = subprocess.check_output(command, text=True, cwd=root)
            print(f'DEPENDENCY-FEATURES owner={owner} wall={time.monotonic()-started:.6f}s')
            features = {}
            for line in output.splitlines():
                if not line.strip():
                    continue
                package, enabled = line.split('|', 1)
                name, version, *_ = package.split()
                key = (name, version.removeprefix('v'))
                features.setdefault(key, set()).update(filter(None, enabled.split(',')))
            return features

        scopes = {owner: feature_tree(owner) for owner in ('workspace', 'pn-records', 'pn-host')}

        def check_row(row, owner):
            package = next(p for p in resolved['packages'] if p['name'] == row['name'] and p['version'] == row['version'])
            self.assertTrue(any(p['name'] == row['name'] and p['version'] == row['version'] for p in locked))
            features = row['features'].split(', ') if isinstance(row['features'], str) else row['features']
            if features == ['none']:
                features = []
            self.assertEqual(set(features), scopes[owner][(package['name'], package['version'])])

        for row in declarations:
            check_row(row, 'workspace')
        serde = next(row for row in declarations if row['name'] == 'serde')
        self.assertEqual(serde['version'], '1.0.229')
        self.assertEqual(set(serde['features']), {'alloc', 'default', 'derive', 'serde_derive', 'std'})
        numeric = tomllib.loads(Path('docs/inputs/numeric-dependencies.toml').read_text())['rows']
        normal = feature_tree('pn-records', 'normal,build')

        def check_numeric(row, actual):
            key = (row['name'], row['version'])
            self.assertEqual(row['built_for_records'], key in actual)
            self.assertEqual(set(row['features'].split(', ')) - {'none'}, actual.get(key, set()))

        for row in numeric:
            self.assertIn('pn-records built on its own', row['feature_scope'])
            check_numeric(row, normal)
            check_row(row | {'features': row['development_features']}, 'pn-records')
            with self.assertRaises(AssertionError):
                check_numeric(row | {'features': 'unresolved-feature'}, normal)
        # Cargo mutations run only in the shared helper's private commit tree.
        from isolation import workspace as isolated_workspace
        source = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
        with isolated_workspace(Path.cwd(), 'numeric-feature-mutation', source) as (tree, _):
            path = tree/'packages/records/Cargo.toml'
            original = path.read_text()
            for section in ('dependencies', 'build-dependencies'):
                for feature in ('alloc', 'rc'):
                    addition = f'serde = {{ workspace = true, features = ["{feature}"] }}\n'
                    header = f'[{section}]\n'
                    mutated = original.replace(header, header+addition) if header in original else original+'\n'+header+addition
                    self.assertNotEqual(mutated, original)
                    path.write_text(mutated)
                    changed = feature_tree('pn-records', 'normal,build', tree)
                    self.assertIn(feature, changed[('serde', '1.0.229')])
                    with self.assertRaises(AssertionError):
                        for row in numeric:
                            check_numeric(row, changed)
        host = tomllib.loads(Path('docs/inputs/host-dependencies.toml').read_text())['rows']

        def check_host(row):
            name = row['name'].removesuffix(' '+row['version'])
            self.assertIn('all lock edges', row['membership_scope'])
            self.assertIn('pn-host alone', row['feature_scope'])
            actual = scopes['pn-host'].get((name, row['version']))
            self.assertEqual(row['built_for_host'], actual is not None)
            self.assertEqual(set(row['features']), actual if actual is not None else set())

        for row in host:
            check_host(row)
        criterion = next(row for row in host if row['name'] == 'criterion 0.8.2')
        self.assertTrue(criterion['built_for_host'])
        with self.assertRaises(AssertionError):
            check_host(criterion | {'built_for_host': False})
        lock_only = next(row for row in host if not row['built_for_host'])
        with self.assertRaises(AssertionError):
            check_host(lock_only | {'built_for_host': True})
        with self.assertRaises(AssertionError):
            check_row(serde | {'features': [feature for feature in serde['features'] if feature != 'alloc']}, 'workspace')

    def test_generated_records_refusals(self):
        """Claim: Each single corruption of the same seeded records DAG retains its exact typed refusal at default and trace, and both metric distributions contain nineteen refusals and no errors.
        ´claim:discipline:generated-records-refusals-retain-outcomes´
        ´test:integration:test-generated-records-refusals´
        """
        from properties import seed
        from harness import source_id
        recorded_seed=seed(source_id())
        distributions={};outputs={}
        for mode in ('default','trace'):
            result=compare([str(Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate/examples/generated_refusals')],mode,
                           os.environ|{'PN_OBSERVE_LEVEL':mode,'PN_RECORDS_SEED':recorded_seed})
            self.assertEqual(result.returncode,0,result.stderr.decode())
            outputs[mode]=result.stdout
            rows=[json.loads(line) for line in result.stderr.splitlines()]
            summary=expanded(next(row['metrics'] for row in rows if row.get('kind')=='metric_summary'))
            distributions[mode]={k:v for k,v in distribution(summary).items() if k[0].startswith('records__')}
            stem='records__root__sig__design__records__'
            self.assertEqual(distributions[mode][stem+'completed_operations','refusal'],19)
            self.assertNotIn((stem+'completed_operations','error'),distributions[mode])
            print('RECORDS-GENERATED level='+mode+' seed='+recorded_seed+' corruptions=19 distribution='+json.dumps({str(k):v for k,v in distributions[mode].items()},sort_keys=True))
        self.assertEqual(distributions['default'],distributions['trace'])
        self.assertEqual(outputs['default'],outputs['trace'])

    def test_interchange_refusal(self):
        """Claim: Canonical value/document decode, content-key and prefix validation, routing and unheld acceptance retain their exact rejection predicates at default and trace, booking fifteen boundary refusals and no errors with identical complete outcome distributions; a truncated prefix still returns its original error.
        ´claim:discipline:interchange-refusals-have-contract-outcomes´
        ´test:integration:test-interchange-refusal´
        """
        distributions={}
        for mode in ('default','trace'):
            result=compare([str(Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate/examples/interchange_observation')],mode,os.environ|{'PN_OBSERVE_LEVEL':mode})
            self.assertEqual(result.returncode,0,result.stderr.decode())
            rows=[json.loads(line) for line in result.stderr.splitlines()]
            summary=expanded(next(row['metrics'] for row in rows if row.get('kind')=='metric_summary'))
            stem='interchange__root__rule__observe__spans__'
            distributions[mode]={k:v for k,v in distribution(summary).items() if k[0].startswith(stem)}
            self.assertEqual(distributions[mode][stem+'completed_operations','refusal'],15)
            self.assertNotIn((stem+'completed_operations','error'),distributions[mode])
            print('INTERCHANGE-OBSERVATION level='+mode+' distribution='+json.dumps({str(k):v for k,v in distributions[mode].items()},sort_keys=True))
        self.assertEqual(distributions['default'],distributions['trace'])

    def test_records_replay(self):
        """Claim: Finalized dependency and parent-placement faults, unchanged published stamps and recomputed-time evidence agree with observation disabled, at default and at trace, including stamp mismatches, propagated unavailable openings and cross-epoch frontier carry; candidate refusals remain refusals while replay is accounted as success.
        ´claim:discipline:records-replay-retains-observed-noncompliance´
        ´test:integration:test-records-replay´
        """
        target=Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate'
        samples={};accounting={}
        for mode in ('disabled','default','trace'):
            env=os.environ | {'PN_OBSERVE_LEVEL':'trace' if mode=='trace' else 'default'}
            result=compare([str(target/'examples/replay_observation'),mode],mode,env)
            self.assertEqual(result.returncode,0,result.stderr.decode())
            samples[mode]=result.stdout
            values=json.loads(result.stdout)
            self.assertEqual([row['violations'] for row in values],[0,1,1,0,0,0,0,0])
            self.assertEqual([row['admitted'] for row in values],[True,False,False,True,True,True,False,False])
            self.assertIn('NotEarlier',values[1]['evidence'])
            self.assertIn('Missing',values[2]['evidence'])
            self.assertIn('Matches',values[0]['time_evidence'])
            self.assertIn('Matches',values[1]['time_evidence'])
            self.assertIn('Mismatch',values[3]['time_evidence'])
            self.assertIn('UnavailableOpening',values[4]['time_evidence'])
            self.assertEqual(values[4]['time_evidence'].count('UnavailableOpening'),2)
            self.assertIn('NotEarlier',values[6]['parent_faults'])
            self.assertIn('Missing',values[7]['parent_faults'])
            self.assertNotIn('Mismatch',values[5]['time_evidence'])
            if mode=='disabled':continue
            rows=[json.loads(line) for line in result.stderr.splitlines()]
            summary=expanded(next(row['metrics'] for row in rows if row.get('kind')=='metric_summary'))
            stem='records__root__sig__design__records__'
            accounting[mode]={key:value for key,value in distribution(summary).items() if key[0].startswith(stem)}
            self.assertEqual(accounting[mode],{(stem+'started_operations',''):17,(stem+'completed_operations','success'):13,(stem+'completed_operations','refusal'):4})
            self.assertEqual(next(row for row in summary['instruments'] if row['name']==stem+'elapsed_seconds')['count'],17)
            if mode=='trace':
                self.assertIn('non_compliance',result.stderr.decode())
                self.assertIn('NotEarlier',result.stderr.decode())
        self.assertEqual(samples['disabled'],samples['default'])
        self.assertEqual(samples['default'],samples['trace'])
        self.assertEqual(accounting['default'],accounting['trace'])

    def test_records_entry(self):
        """Claim: The first domain entry counts and times successful validation, complete-act access, reference resolution and historical edition selection, validated history and boundary assembly, plus their typed refusals at default and trace, with identical outcome distributions and unchanged JSON stdout and exit when observation is disabled; trace carries the public act content. Repeated reads through all seventeen pure field accessors create no additional operations or series, and assembly steps remain distinct from invocation work.
        ´claim:discipline:records-entry-is-observed-without-changing-results´
        ´test:integration:test-records-entry´
        """
        target=Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate'
        artifact=Path('.lane/records-observation');artifact.mkdir(exist_ok=True)
        samples={};accounting={}
        for mode in ('disabled','default','trace'):
            env=os.environ | {'PN_OBSERVE_LEVEL':'trace' if mode=='trace' else 'default',
                              'PN_OBSERVE_ARTIFACT_DIR':str((artifact/(mode+'-objects')).resolve())}
            result=compare([str(target/'examples/records_observation'),mode],mode,env)
            self.assertEqual(result.returncode,0,result.stderr.decode())
            samples[mode]=(result.returncode,result.stdout)
            (artifact/(mode+'.jsonl')).write_bytes(result.stderr)
            (artifact/(mode+'.stdout')).write_bytes(result.stdout)
            rows=[json.loads(line) for line in result.stderr.splitlines()]
            if mode=='disabled':continue
            summary=expanded(next(row['metrics'] for row in rows if row.get('kind')=='metric_summary'), Path(env['PN_OBSERVE_ARTIFACT_DIR']))
            accounting[mode]={key:value for key,value in distribution(summary).items() if key[0].startswith('records__')}
            stem='records__root__sig__design__records__'
            self.assertEqual(accounting[mode],{(stem+'started_operations',''):11,(stem+'completed_operations','success'):7,(stem+'completed_operations','refusal'):4})
            elapsed=next(row for row in summary['instruments'] if row['name']==stem+'elapsed_seconds')
            self.assertEqual(elapsed['count'],11)
            per_operation={(row['operation'],row['outcome']):row['counter'] for row in summary['instruments'] if row['name']==stem+'completed_operations' and row['counter']}
            expected={('dependency-status','success'):1,('validate-history','success'):1,('validate-record','success'):1,('validate-record','refusal'):1,('complete-act-access','success'):1,('resolve-public-reference','success'):1,('resolve-public-reference','refusal'):1,('select-effective-declaration','success'):1,('select-effective-declaration','refusal'):1,('assemble-boundary-inputs','success'):1,('assemble-boundary-inputs','refusal'):1}
            self.assertEqual(per_operation,expected)
            starts={row['operation']:row['counter'] for row in summary['instruments'] if row['name']==stem+'started_operations' and row['counter']}
            self.assertEqual(starts,{operation:sum(count for (name,_),count in expected.items() if name==operation) for operation,_ in expected})
            instruments={row['name']:row for row in summary['instruments']}
            for name,value in [('validated_records',2),('resolved_references',1),('refusals',4)]:
                self.assertEqual(instruments[stem+name]['counter'],value)
            for name in ('active_validation','live_carrier_bytes'):
                self.assertEqual(instruments[stem+name]['gauge'],0)
            self.assertEqual(instruments[stem+'input_bytes']['count'],3)
            self.assertEqual(instruments[stem+'records_per_boundary']['count'],1)
            self.assertEqual(instruments[stem+'records_per_boundary']['sum'],2)
            self.assertEqual(instruments[stem+'work_operations']['counter'],11)
            self.assertEqual(instruments[stem+'assembly_steps']['counter'],4)
            self.assertEqual(summary['lost_counter_updates'],0)
            status=next(row for row in rows if row.get('kind')=='observation_status')
            reconcile_publication(status,len(rows)-1)
            self.assertEqual(status['attempted_records'],status['delivered_records']+status['in_flight_records']+status['lost_records']+status['undelivered_records'])
            self.assertEqual(status['lost_records'],0)
            if mode=='default':self.assertFalse(any(row.get('kind')=='span_envelope' for row in rows))
            else:
                self.assertIn(b'authentication_evidence',result.stderr)
                for operation in (b'validate-record',b'resolve-public-reference',b'select-effective-declaration'):
                    self.assertIn(operation,result.stderr)
            print('RECORDS-OBSERVATION level='+mode+' started=11 success=7 refusal=4 error=0 timed=11 validated=2 resolved=1 refusals=4 assembled=2')
        self.assertTrue(all(value==samples['disabled'] for value in samples.values()))
        self.assertEqual(accounting['default'],accounting['trace'])

    def test_rendezvous_failures(self):
        """Claim: Non-JSON diagnostics and a final status without a summary release the fixture, reader EOF also releases it, and an injected deadline kills a wedged fixture and fails explicitly instead of hanging verification.
        ´claim:discipline:observation-rendezvous-fails-within-its-deadline´
        ´test:integration:test-rendezvous-failures´
        """
        import io
        from unittest.mock import patch
        class Process:
            def __init__(self, evidence, timeout=False):
                self.stdin=io.BytesIO();self.stdout=io.BytesIO(b'result');self.stderr=io.BytesIO(evidence)
                self.timeout=timeout;self.killed=False
            def wait(self, timeout):
                if self.timeout and not self.killed:raise subprocess.TimeoutExpired('fixture',timeout)
                return -9 if self.killed else 0
            def kill(self):self.killed=True
        for evidence in (b'not JSON\n{"kind":"observation_status"}\n',b'not JSON\n'):
            process=Process(evidence)
            # Retain writes after close for the release assertion.
            class Input(io.BytesIO):
                def close(self):self.released=self.getvalue()
            process.stdin=Input()
            with patch('subprocess.Popen',return_value=process):result=compare(['fixture'],'trace',{},injected=True)
            self.assertEqual(result.stdout,b'result'); self.assertIn(b'\n',process.stdin.released)
            process=Process(evidence,True)
            with patch('subprocess.Popen',return_value=process):
                with self.assertRaisesRegex(AssertionError,'deadline exceeded'):compare(['fixture'],'trace',{},injected=True)
            self.assertTrue(process.killed)

        # A present marker cannot authorize content checks on an incomplete run.
        marker = dict(kind='span_envelope', process_id=7, value='CompiledState')
        status = dict(kind='observation_status', process_id=7, level='trace',
                      attempted_records=1, delivered_records=1, lost_records=0,
                      undelivered_records=0, in_flight_records=0, drain_timeouts=0)
        for field in (None, 'lost_records', 'undelivered_records', 'in_flight_records', 'drain_timeouts'):
            changed = status if field is None else status | {field: 1}
            if field in ('lost_records', 'undelivered_records', 'in_flight_records'):
                changed = changed | {'attempted_records': 2}
            evidence = b''.join(json.dumps(row).encode() + b'\n' for row in (marker, changed))
            process = Process(evidence)
            # Preserve the actual compare -> completeness path; suppress only ledger I/O.
            with patch('subprocess.Popen', return_value=process), patch(__name__ + '.witness'):
                if field is None:
                    self.assertIn(b'CompiledState', compare(['fixture'], 'trace', {}).stderr)
                else:
                    with self.assertRaisesRegex(AssertionError, 'OBSERVATION-CAPTURE-INCOMPLETE'):
                        compare(['fixture'], 'trace', {})
        fixtures=json.loads(Path('docs/datasets/org.peer-network.observe.fixtures.json').read_text())['rows']
        bound=next(row['ordinary_records'] for row in fixtures if row['name']=='complete-evidence')
        evidence_bound(status | {'attempted_records':bound})
        over_bound = [marker] * (bound + 1) + [status | {
            'attempted_records':bound+1, 'delivered_records':bound+1}]
        with self.assertRaisesRegex(AssertionError, 'complete-evidence record bound exceeded'):
            complete_capture(b'\n'.join(json.dumps(row).encode() for row in over_bound))
        for rows in ([], [marker], [marker, status, status], [status]):
            with self.assertRaisesRegex(AssertionError, 'OBSERVATION-CAPTURE-INCOMPLETE'):
                complete_capture(b'\n'.join(json.dumps(row).encode() for row in rows))

    def test_timeout_evidence_is_retained(self):
        """Claim: A selected fixture deadline kills after bounded diagnostic acquisition, retains complete or incomplete facts, and remains a failure even when retention fails.
        ´claim:discipline:observation-timeout-retains-failure-evidence´
        ´test:integration:test-timeout-evidence-is-retained´
        """
        import io
        from contextlib import redirect_stdout
        from unittest.mock import patch

        class Chunks(io.BytesIO):
            def read1(self, size):
                return super().read(min(size, 3))

        class Process:
            def __init__(self, timeout=True):
                self.stdin=io.BytesIO(); self.stdout=Chunks(b'result!')
                self.stderr=Chunks(b'diagnostic without newline')
                self.timeout=timeout; self.killed=False; self.pid=741
            def wait(self, timeout):
                if self.timeout and not self.killed:
                    raise subprocess.TimeoutExpired('fixture',timeout)
                return -9 if self.killed else 0
            def kill(self):
                events.append('kill'); self.killed=True

        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            usage=dict.fromkeys(USAGE_FIELDS, 4)
            after={name:value+2 for name,value in usage.items()}
            samples=iter((usage,after))
            events=[]; entered=threading.Event(); release=threading.Event()
            def held_snapshot(pid, cancelled):
                events.append('capture'); entered.set(); release.wait()
                return {'pid':pid,'process':{'stat':{'text':'late'}}}
            def bounded_join(helper, remaining):
                events.append('join'); self.assertLessEqual(remaining,DIAGNOSTIC_ALLOWANCE)
                self.assertTrue(entered.wait(1))
            process=Process()
            witness_lines=io.StringIO()
            with patch('subprocess.Popen',return_value=process), \
                 patch(__name__+'._timeout_artifact_dir',return_value=root), \
                 patch(__name__+'._usage_sample',side_effect=lambda: next(samples)), \
                 patch(__name__+'._process_snapshot',side_effect=held_snapshot), \
                 patch(__name__+'._diagnostic_join',side_effect=bounded_join), \
                 redirect_stdout(witness_lines):
                with self.assertRaisesRegex(AssertionError,'observation fixture deadline exceeded'):
                    compare(['fixture'],'trace',{},deadline=7,injected=True,retain_timeout=True)
            self.assertLess(events.index('capture'),events.index('kill'))
            self.assertLess(events.index('join'),events.index('kill'))
            report=json.loads((root/'trace.timeout.json').read_text())
            self.assertFalse(report['snapshot_complete'])
            self.assertEqual(report['snapshot_reason'],'diagnostic-budget-expired')
            self.assertIsNone(report['snapshot'])
            self.assertEqual(report['fixture_deadline_seconds'],7)
            self.assertEqual(report['command'],['fixture'])
            self.assertIn('OBSERVATION-WITNESS command=fixture status=-9',witness_lines.getvalue())
            self.assertIn(f'wall_seconds={report["fixture_wall_seconds"]:.6f}',witness_lines.getvalue())
            self.assertEqual(report['diagnostic_allowance_seconds'],DIAGNOSTIC_ALLOWANCE)
            self.assertEqual(report['usage']['difference'],dict.fromkeys(USAGE_FIELDS,2))
            self.assertEqual(report['load']['source'],'unavailable')
            self.assertEqual(report['load']['reason'],'proc-provenance-not-established-by-this-control')
            self.assertEqual((root/'trace.stdout').read_bytes(),b'result!')
            self.assertEqual((root/'trace.jsonl').read_bytes(),b'diagnostic without newline')
            release.set(); self.assertTrue(entered.wait(1))
            self.assertIsNone(json.loads((root/'trace.timeout.json').read_text())['snapshot'])

            events.clear(); samples=iter((usage,after))
            process=Process()
            def complete_snapshot(pid, cancelled):
                events.append('capture'); return {'pid':pid,'process':{'stat':{'text':'pre-kill'}}}
            def completed_join(helper, remaining):
                self.assertLessEqual(remaining,DIAGNOSTIC_ALLOWANCE)
                helper.join(timeout=1)
                self.assertFalse(helper.is_alive())
            with patch('subprocess.Popen',return_value=process), \
                 patch(__name__+'._timeout_artifact_dir',return_value=root), \
                 patch(__name__+'._usage_sample',side_effect=lambda: next(samples)), \
                 patch(__name__+'._process_snapshot',side_effect=complete_snapshot), \
                 patch(__name__+'._diagnostic_join',side_effect=completed_join):
                with self.assertRaisesRegex(AssertionError,'observation fixture deadline exceeded'):
                    compare(['fixture'],'default',{},deadline=7,injected=True,retain_timeout=True)
            report=json.loads((root/'default.timeout.json').read_text())
            self.assertTrue(report['snapshot_complete'])
            self.assertEqual(report['snapshot']['process']['stat']['text'],'pre-kill')
            self.assertEqual(report['pre_kill_prefix_lengths'],{'stdout':7,'stderr':26})
            self.assertEqual(report['after_kill_capture']['stdout_bytes'],0)

            process=Process(timeout=False)
            with patch('subprocess.Popen',return_value=process), \
                 patch(__name__+'._timeout_artifact_dir',return_value=root):
                result=compare(['fixture'],'success',{},injected=True,retain_timeout=True)
            self.assertEqual((result.returncode,result.stdout,result.stderr),
                             (0,b'result!',b'diagnostic without newline'))
            self.assertFalse((root/'success.timeout.json').exists())

            proc=root/'proc'/'741'; (proc/'task'/'2').mkdir(parents=True)
            (proc/'stat').write_text('x'*(SNAPSHOT_BYTES+1))
            (proc/'status').write_text('status')
            (proc/'io').write_text('io')
            for name in ('stat','status','wchan'):
                (proc/'task'/'2'/name).write_text(name)
            snapshot=_process_snapshot(741,threading.Event(),root/'proc')
            self.assertTrue(snapshot['process']['stat']['truncated'])
            self.assertIn('unavailable',snapshot['tasks'][0]['syscall'])
            for tid in range(3,68):
                (proc/'task'/str(tid)).mkdir()
            snapshot=_process_snapshot(741,threading.Event(),root/'proc')
            self.assertEqual(len(snapshot['tasks']),SNAPSHOT_TASKS)
            self.assertTrue(snapshot['task_listing']['truncated'])

            events.clear(); samples=iter((usage,after)); process=Process()
            original_mkdir=Path.mkdir
            def checked_mkdir(path, *args, **kwargs):
                self.assertTrue(process.killed)
                return original_mkdir(path,*args,**kwargs)
            def failed_write(contents):
                self.assertTrue(process.killed)
                raise OSError('supplied retention failure')
            with patch('subprocess.Popen',return_value=process), \
                 patch(__name__+'._timeout_artifact_dir',return_value=root), \
                 patch(__name__+'._usage_sample',side_effect=lambda: next(samples)), \
                 patch('pathlib.Path.mkdir',side_effect=checked_mkdir,autospec=True), \
                 patch('pathlib.Path.write_bytes',side_effect=failed_write), \
                 patch(__name__+'._process_snapshot',return_value={'pid':741}), \
                 patch(__name__+'.witness',side_effect=AssertionError('supplied reconciliation')):
                with self.assertRaisesRegex(AssertionError,'deadline exceeded.*supplied retention failure.*supplied reconciliation'):
                    compare(['fixture'],'failed',{},deadline=7,injected=True,retain_timeout=True)
            self.assertTrue(process.killed)

            process=Process()
            with patch('subprocess.Popen',return_value=process), \
                 patch(__name__+'._timeout_artifact_dir',return_value=root), \
                 patch(__name__+'._process_snapshot',side_effect=AssertionError('unselected snapshot')):
                with self.assertRaisesRegex(AssertionError,'observation fixture deadline exceeded'):
                    compare(['fixture'],'unselected',{},deadline=7,injected=True)
            self.assertTrue(process.killed)
            self.assertFalse((root/'unselected.timeout.json').exists())

            created=[]; original_thread=threading.Thread
            def record_thread(*args, **kwargs):
                thread=original_thread(*args,**kwargs)
                created.append(thread)
                return thread
            with patch('subprocess.Popen',side_effect=OSError('supplied spawn refusal')), \
                 patch(__name__+'.threading.Thread',side_effect=record_thread):
                with self.assertRaisesRegex(OSError,'supplied spawn refusal'):
                    compare(['fixture'],'spawn-failure',{},injected=True,retain_timeout=True)
            self.assertEqual(len(created),1)
            created[0].join(timeout=1)
            self.assertFalse(created[0].is_alive())

    def test_release_off_stderr(self):
        """Controlled release-off result, usage, panic and runtime paths leave stderr empty with their unchanged exit classes.
        ´claim:discipline:release-off-stderr-is-empty´
        ´test:integration:test-release-off-stderr´
        """
        target=Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate'
        env={key:value for key,value in os.environ.items() if key not in ('PN_OBSERVE_LEVEL','PN_OBSERVE_DISABLE')}
        env['PN_OBSERVE_DISABLE']='1'
        with tempfile.TemporaryDirectory() as directory:
            for command, expected in [
                ([str(target/'documents'),'--help'],0),
                ([str(target/'documents'),'--unknown'],2),
                ([str(target/'documents-panic-probe')],1),
                ([str(target/'documents'),'--root',directory+'/missing','render','check'],1),
            ]:
                result=run(command,env=env)
                self.assertEqual(result.returncode,expected,command)
                self.assertEqual(result.stderr,b'',command)
                if expected == 0:self.assertTrue(result.stdout.endswith(b'\n'))
                else:self.assertEqual(result.stdout,b'')
            conflict=run([str(target/'documents'),'--help'],env=env|{'PN_OBSERVE_LEVEL':'default'})
            self.assertEqual((conflict.returncode,conflict.stdout,conflict.stderr),(2,b'',b''))

    def test_four_mode_results(self):
        """Claim: Disabled, default, full-trace and locally failing-export full-trace executions preserve the four-package workload's exact JSON stdout and exit; all enabled modes count the same labelled operations and terminal outcome distributions, default omits only unobserved series, and an unknown level refuses document execution before work.
        ´claim:discipline:four-observation-modes-preserve-command-results´
        ´test:integration:test-four-mode-results´
        """
        target=Path(os.environ.get('PN_GATE_BUILD_TARGET', os.environ['CARGO_TARGET_DIR']))/'gate'
        env={key:value for key,value in os.environ.items() if key!='RUST_LOG'}
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            (root/'docs/inputs').mkdir(parents=True)
            (root/'docs/templates/docs').mkdir(parents=True)
            (root/'Cargo.toml').write_text('[workspace]\nmembers=[]\n')
            (root/'ci').mkdir()
            (root/'ci/vendor-packages.toml').write_text('schema=1\npackages=[]\n')
            (root/'docs/inputs/items.toml').write_text('namespace="org.peer-network.test.items"\nversion=[1,0,0]\n[[rows]]\nname="alpha"\ncount=2\n')
            (root/'docs/templates/docs/result.md.j2').write_text("{{ row('org.peer-network.test.items', name='alpha').count | number }}\n")
            for command in (['git','init','--quiet'],[str(target/'documents'),'generate','write'],[str(target/'documents'),'render','write'],['git','add','-A']):
                result=run(command,cwd=root,env=env)
                self.assertEqual(result.returncode,0,result.stderr.decode())
            samples={}
            accounting={}
            artifact=Path('.lane/observation-comparison');artifact.mkdir(exist_ok=True)
            for mode in ('disabled','default','trace','failing-export'):
                objects=artifact/(mode+'-objects')
                selected={key:value for key,value in env.items() if key not in ('PN_OBSERVE_LEVEL','PN_OBSERVE_DISABLE')}
                selected['PN_OBSERVE_ARTIFACT_DIR']=str(objects.resolve())
                if mode=='disabled':selected['PN_OBSERVE_DISABLE']='1'
                else:selected['PN_OBSERVE_LEVEL']='trace' if mode in ('trace','failing-export') else 'default'
                result=compare([str(target/'examples/observation_compare'),mode,str(root)],mode,selected,
                               retain_timeout=True)
                self.assertEqual(result.returncode,0,result.stderr.decode())
                samples[mode]=(result.returncode,result.stdout)
                (artifact/(mode+'.stdout')).write_bytes(result.stdout)
                (artifact/(mode+'.jsonl')).write_bytes(result.stderr)
                rows=[json.loads(line) for line in result.stderr.splitlines()]
                if mode!='disabled':
                    summary=expanded(next(row['metrics'] for row in rows if row.get('kind')=='metric_summary'), Path(selected['PN_OBSERVE_ARTIFACT_DIR']))
                    accounting[mode]=distribution(summary)
                    for owner in ('documents','interchange','execwrap','clicommon'):
                        self.assertTrue(any(name[0].startswith(owner+'__') and count>0 for name,count in accounting[mode].items()))
                    self.assertEqual(len(summary['instruments'])+(summary['declared_but_unobserved'] if mode=='default' else 0),summary['declared_series'])
                self.assertNotIn(b'fixture-private-token',result.stdout+result.stderr)
                if mode=='disabled':
                    self.assertEqual(rows,[])
                elif mode=='default':
                    self.assertFalse(any(row.get('kind') in ('trace','span_envelope') for row in rows))
                    status=next(row for row in rows if row.get('kind')=='observation_status')
                    self.assertEqual(status['lost_records'],0)
                    reconcile_publication(status,len(rows)-1)
                    self.assertEqual(status['attempted_records'],status['delivered_records']+status['in_flight_records']+status['lost_records']+status['undelivered_records'])
                    self.assertFalse(objects.exists())
                else:
                    self.assertTrue(any(row.get('kind')=='span_envelope' for row in rows))
                    status=next(row for row in rows if row.get('kind')=='observation_status')
                    reconcile_publication(status,len(rows)-1)
                    self.assertEqual(status['attempted_records'],status['delivered_records']+status['in_flight_records']+status['lost_records']+status['undelivered_records'])
                    self.assertEqual(status['lost_records'],0)
                    self.assertTrue(all(value==0 for value in status['loss_causes'].values()))
                if mode=='failing-export':self.assertTrue(any(row.get('kind')=='export_summary' and row['lost_exports']>0 for row in rows))
            self.assertTrue(all(sample==samples['disabled'] for sample in samples.values()))
            self.assertTrue(all(sample==accounting['default'] for sample in accounting.values()))
            document_runs={}
            document_outcomes={}
            for level in ("default","trace"):
                result=run([str(target/"documents"),"render","check","--output=report"],cwd=root,env=env | {"PN_OBSERVE_LEVEL":level, "PN_OBSERVE_COMPLETE_EVIDENCE":"1"})
                self.assertEqual(result.returncode,0,result.stderr.decode())
                document_runs[level]=(result.returncode,result.stdout)
                (artifact/("documents-"+level+".jsonl")).write_bytes(result.stderr)
                rows=complete_capture(result.stderr)
                summary=expanded(next(row["metrics"] for row in rows if row.get("kind")=="metric_summary"))
                document_outcomes[level]=distribution(summary)
            self.assertEqual(document_runs["default"],document_runs["trace"])
            self.assertEqual(document_outcomes["default"],document_outcomes["trace"])
            report=json.loads(samples['disabled'][1])
            self.assertEqual(report['canonical'],[130,24,42,97,120])
            self.assertEqual(report['verdict'],'AcceptedStrictly { minor: 0 }')
            self.assertEqual(report['documents']['findings'],[])
            self.assertEqual(report['child_stdout'],list(b'public\x00\xff'))
            self.assertEqual(report['child_stderr'],list(b'diagnostic'))
            self.assertEqual(report['child_exit'],7)
            self.assertFalse(report['child_loss'])
            refused=run([str(target/'documents'),'render','check'],cwd=root,env=env | {'PN_OBSERVE_LEVEL':'unknown'})
            self.assertEqual(refused.returncode,2)
            self.assertEqual(refused.stdout,b'')
            diagnostic=json.loads(refused.stderr)
            self.assertIn('PN_OBSERVE_LEVEL',diagnostic['message'])


if __name__=='__main__':unittest.main()
