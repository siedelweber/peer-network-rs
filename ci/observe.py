"""Check the records-operation vocabulary against its tracked declaration."""
import argparse
import json
from pathlib import Path
import re
import sys

from source_sites import StructuralError
from registry_fragments import read as read_fragments

def operation_vocabulary(registry):
    return sorted({row['operation'] for row in registry['operations']})


def operation_source(registry):
    values = operation_vocabulary(registry)
    return ('// Generated from ci/observation-registry by ci/observe.py --write-operation-vocabulary.\n'
            +'pub(super) const RECORDS_OPERATIONS: [&str; '+str(len(values))+'] = [\n'
            +''.join('    '+json.dumps(value)+',\n' for value in values)+'];\n'
            +profile_source(json.loads(Path('ci/observation-profile.json').read_text())))


def profile_source(profile):
    """Compile the consumer's finite observation definitions with its vocabulary."""
    prefix = 'cli_common::observation::'
    names = {row[0]: index for index, row in enumerate(profile['operations'])}
    lines = ['\n// Generated from ci/observation-profile.json by ci/observe.py.\n']
    lines.append('#[rustfmt::skip]\nconst OPERATIONS: ['+prefix+'OperationDefinition; '+str(len(names))+'] = [\n')
    for index, (name, stem, owner, claim) in enumerate(profile['operations']):
        claim_owner = 'DESCRIPTORWALLET' if owner == 'DESCRIPTORWALLET' else 'PEERNETWORK'
        vocabulary = '&RECORDS_OPERATIONS' if name == 'Records' else '&[]'
        lines.append('    '+prefix+'OperationDefinition { key: '+prefix+'DefinitionKey::new('+str(index)+'), output_name: '
                     +json.dumps(name)+', attribution: '+prefix+'Attribution { execution_owner: '+json.dumps(owner)
                     +', claim_owner: '+json.dumps(claim_owner)+', claim_label: '+json.dumps(claim)
                     +', span_name: '+json.dumps(claim)+' }, metric_stem: '+json.dumps(stem)
                     +', operation_names: '+vocabulary+' },\n')
    lines.append('];\n')
    measures = [('started_operations','Counter','Operations'),('completed_operations','Counter','Operations'),
                ('work_bytes','Counter','Bytes'),('work_operations','Counter','Operations'),
                ('active_operations','Gauge','Operations'),('resource_current_bytes','Gauge','Bytes'),
                ('elapsed_seconds','Histogram','Seconds'),('workload_bytes','Histogram','Bytes'),
                ('workload_operations','Histogram','Operations')]
    records_extra = [('assembly_steps','Counter','Count'),('validated_records','Counter','Count'),
                     ('resolved_references','Counter','Count'),('refusals','Counter','Count'),
                     ('active_validation','Gauge','Operations'),('live_carrier_bytes','Gauge','Bytes'),
                     ('records_per_boundary','Histogram','Count'),('input_bytes','Histogram','Bytes')]
    host_extra = [('encoded_bytes','Counter','Bytes'),('decoded_bytes','Counter','Bytes'),
                  ('queries','Counter','Count'),('successor_attempts','Counter','Count'),
                  ('commits','Counter','Count'),('rollbacks','Counter','Count'),
                  ('retries','Counter','Count'),('refusals','Counter','Count'),
                  ('active_transactions','Gauge','Count'),('queue_depth','Gauge','Count'),
                  ('package_bytes','Histogram','Bytes'),('query_elapsed_seconds','Histogram','Seconds'),
                  ('transaction_elapsed_seconds','Histogram','Seconds')]
    declarations = [(row[1], row[0]) for row in profile['operations']]
    declarations.extend((stem, None) for stem in profile['extra_stems'])
    instruments = []
    for stem, operation in declarations:
        extra = records_extra if operation == 'Records' else host_extra if operation == 'Host' else []
        for suffix, kind, unit in measures + extra:
            dimensions = (prefix+'OperationDimensions::Names('+prefix+'DefinitionKey::new('
                          +str(names['Records'])+'))' if operation == 'Records'
                          and suffix in ('started_operations','completed_operations')
                          else prefix+'OperationDimensions::None')
            bounds = ('Some([0.001, 0.01, 0.1, 1.0])' if unit == 'Seconds'
                      else 'Some([1.0, 1024.0, 65_536.0, 1_048_576.0])') if kind == 'Histogram' else 'None'
            instruments.append('    '+prefix+'InstrumentDefinition { stem: '+json.dumps(stem)
                               +', suffix: '+json.dumps(suffix)+', kind: '+prefix+'InstrumentKind::'+kind
                               +', unit: '+prefix+'InstrumentUnit::'+unit+', operations: '+dimensions
                               +', outcomes: '+str(suffix == 'completed_operations').lower()+', bounds: '+bounds+' },\n')
    lines.append('#[rustfmt::skip]\nconst INSTRUMENTS: ['+prefix+'InstrumentDefinition; '+str(len(instruments))+'] = [\n')
    lines.extend(instruments)
    lines.append('];\n')
    selectors = []
    for item in profile['command_source_items']:
        selectors.append(('Command', [('source_item', item)]))
    for owner, name in profile['owner_selectors'].items():
        selectors.append((name, [('execution_owner', owner)]))
    selectors.append(('Records', [('execution_owner','DOMAIN'),('operation','gross-amount-from-be-bytes'),
                                  ('source_item','frame::GrossAmount::from_be_bytes')]))
    for name in ('WalletSecretMemory','WalletCredentialDerivation'):
        claim = profile['operations'][names[name]][3]
        selectors.append((name, [('execution_owner','DESCRIPTORWALLET'),('claim_label',claim)]))
    lines.append('#[rustfmt::skip]\nconst SELECTORS: ['+prefix+'SpanSelection; '+str(len(selectors))+'] = [\n')
    for precedence, (name, predicates) in enumerate(selectors):
        fields = ', '.join(prefix+'FieldPredicate { field: '+json.dumps(field)+', value: '+json.dumps(value)+' }'
                           for field, value in predicates)
        lines.append('    '+prefix+'SpanSelection { operation: '+prefix+'DefinitionKey::new('+str(names[name])
                     +'), predicates: &['+fields+'], precedence: '+str(precedence)+' },\n')
    lines.append('];\n')
    lines.append('#[rustfmt::skip]\nconst SITES: ['+prefix+'SupportSiteBinding; '+str(len(profile['sites']))+'] = [\n')
    for site, label in profile['sites'].items():
        lines.append('    '+prefix+'SupportSiteBinding { site: '+prefix+'SupportSite::'+site
                     +', attribution: '+prefix+'Attribution { execution_owner: "CLICOMMON", claim_owner: "PEERNETWORK", claim_label: '
                     +json.dumps(label)+', span_name: '+json.dumps(label)+' } },\n')
    lines.append('];\n')
    service, meter, tracer = profile['export']
    lines.append('#[rustfmt::skip]\npub(super) static PROFILE: '+prefix+'ObservationProfile = '+prefix+'ObservationProfile {\n')
    lines.append('    operations: &OPERATIONS, instruments: &INSTRUMENTS, selectors: &SELECTORS,\n')
    lines.append('    core: '+prefix+'CoreRoleBindings { command: '+prefix+'DefinitionKey::new('
                 +str(names[profile['core'][0]])+'), bootstrap: '+prefix+'DefinitionKey::new('
                 +str(names[profile['core'][1]])+'), child: '+prefix+'DefinitionKey::new('
                 +str(names[profile['core'][2]])+') },\n')
    lines.append('    sites: &SITES, export: '+prefix+'ExportIdentity { service: '+json.dumps(service)
                 +', meter_scope: '+json.dumps(meter)+', tracer_scope: '+json.dumps(tracer)
                 +', delivery: '+prefix+'Attribution { execution_owner: "CLICOMMON", claim_owner: "PEERNETWORK", claim_label: "proposal:observe:export", span_name: "proposal:observe:export" } } };\n')
    return ''.join(lines)


def child_key_source(profile):
    names = {row[0]: index for index, row in enumerate(profile['operations'])}
    return ('// Generated from ci/observation-profile.json by ci/observe.py.\n#[rustfmt::skip]\n'
            'pub(super) const CHILD_KEY: cli_common::observation::DefinitionKey = '
            'cli_common::observation::DefinitionKey::new('+str(names['Child'])+');\n')


def check_old_pin_correspondence(profile, source):
    """Keep the consumer declarations equal to the recorded pre-generic contract."""
    old = json.loads(Path('ci/observation-old-pin.json').read_text())
    def part(pattern, line, kind):
        match = re.search(pattern, line)
        if match is None:
            raise StructuralError('unreadable generated '+kind)
        return match.group(1)

    def attribution(line, kind):
        return tuple(part(r'\b'+field+r': "([^"]+)"', line, kind) for field in
                     ('execution_owner', 'claim_owner', 'claim_label', 'span_name'))

    if sorted(profile['operations']) != sorted(old['operations']):
        raise StructuralError('operation definitions differ from old pin')
    stems = sorted([row[1] for row in profile['operations']] + profile['extra_stems'])
    if stems != sorted(old['stems']):
        raise StructuralError('metric stems differ from old pin')
    if profile['sites'] != old['sites'] or profile['export'] != old['export']:
        raise StructuralError('support sites or export identity differ from old pin')

    names = {row[0]: index for index, row in enumerate(old['operations'])}
    operation_lines = [line for line in source.splitlines() if 'OperationDefinition { key:' in line]
    operations = [(
        int(part(r'key: [^,]+::new\((\d+)\)', line, 'operation')),
        part(r'output_name: "([^"]+)"', line, 'operation'),
        *attribution(line, 'operation'),
        part(r'metric_stem: "([^"]+)"', line, 'operation'),
        part(r'operation_names: (&\w+|&\[\])', line, 'operation'),
    ) for line in operation_lines]
    expected_operations = [(
        index, name, owner, old['operation_claim_owners'].get(name, old['operation_claim_owners']['default']),
        claim, claim, stem, '&RECORDS_OPERATIONS' if name == 'Records' else '&[]',
    ) for index, (name, stem, owner, claim) in enumerate(old['operations'])]
    if operations != expected_operations:
        raise StructuralError('generated operation identities differ from old pin')

    site_lines = [line for line in source.splitlines() if 'SupportSiteBinding { site:' in line]
    sites = [(part(r'SupportSite::(\w+)', line, 'site'), *attribution(line, 'site')) for line in site_lines]
    expected_sites = [(site, *old['site_owners'], label, old['site_span_names'][site])
                      for site, label in old['sites'].items()]
    if sites != expected_sites:
        raise StructuralError('generated site attributions differ from old pin')

    selection = old['selection']
    changes = selection['intended_differences']
    removed_item = changes['removed_command_source_item'][0]
    added_item = changes['added_command_source_item'][0]
    command_items = [item for item in selection['command_source_items'] if item != removed_item] + [added_item]
    owner_rows = [row for row in selection['owner_selectors'] if row[0] != changes['removed_owner_selector'][0]]
    expected_selectors = [('Command', [('source_item', item)]) for item in command_items]
    expected_selectors.extend((name, [('execution_owner', owner)]) for owner, name in owner_rows)
    expected_selectors.append((selection['domain'][0], selection['domain'][1]))
    expected_selectors.extend((name, predicates) for name, predicates in selection['wallet'])
    selector_lines = [line for line in source.splitlines() if 'SpanSelection { operation:' in line]
    selectors = [(
        int(part(r'operation: [^,]+::new\((\d+)\)', line, 'selector')),
        re.findall(r'FieldPredicate \{ field: "([^"]+)", value: "([^"]+)" \}', line),
        int(part(r'precedence: (\d+)', line, 'selector')),
    ) for line in selector_lines]
    expected_selectors = [(names[name], [tuple(predicate) for predicate in predicates], index)
                          for index, (name, predicates) in enumerate(expected_selectors)]
    if (profile['command_source_items'] != command_items
            or list(profile['owner_selectors'].items()) != [tuple(row) for row in owner_rows]
            or selectors != expected_selectors):
        raise StructuralError('generated selection differs from old pin and recorded coordinate changes')

    pointer_line = [line for line in source.splitlines() if '    operations: &OPERATIONS,' in line]
    core_line = [line for line in source.splitlines() if '    core: ' in line]
    export_line = [line for line in source.splitlines() if '    sites: &SITES, export:' in line]
    if (pointer_line != ['    operations: &OPERATIONS, instruments: &INSTRUMENTS, selectors: &SELECTORS,']
            or len(core_line) != 1 or len(export_line) != 1):
        raise StructuralError('unreadable generated profile')
    core = [int(value) for value in re.findall(r'DefinitionKey::new\((\d+)\)', core_line[0])]
    export = [part(r'\b'+field+r': "([^"]+)"', export_line[0], 'export')
              for field in ('service', 'meter_scope', 'tracer_scope')]
    if (core != [names[name] for name in old['core']]
            or export != old['export']
            or attribution(export_line[0], 'delivery') != tuple(old['delivery_attribution'])):
        raise StructuralError('generated core or delivery identity differs from old pin')

    actual = set()
    for line in source.splitlines():
        if 'InstrumentDefinition { stem:' not in line:
            continue
        dimension = re.search(r'OperationDimensions::Names\([^)]*DefinitionKey::new\((\d+)\)\)', line)
        if 'OperationDimensions::Names(' in line and dimension is None:
            raise StructuralError('unreadable generated instrument dimension')
        actual.add((part(r'stem: "([^"]+)"', line, 'instrument'),
                    part(r'suffix: "([^"]+)"', line, 'instrument'),
                    part(r'InstrumentKind::(\w+)', line, 'instrument'),
                    part(r'InstrumentUnit::(\w+)', line, 'instrument'),
                    'Names:'+dimension.group(1) if dimension else 'None',
                    part(r'outcomes: (true|false)', line, 'instrument'),
                    part(r'bounds: (None|Some\(\[[^]]+\]\))', line, 'instrument')))
    expected = set()
    for stem in old['stems']:
        measures = old['measures'][:]
        if stem == 'records__peernetwork__sig__design__records':
            measures += old['records_measures']
        if stem == 'host__peernetwork__sig__design__storage':
            measures += old['host_measures']
        for suffix, kind, unit in measures:
            dimensions = ('Names:'+str(names['Records']) if stem == 'records__peernetwork__sig__design__records'
                          and suffix in ('started_operations', 'completed_operations') else 'None')
            bounds = ('Some([0.001, 0.01, 0.1, 1.0])' if unit == 'seconds'
                      else 'Some([1.0, 1024.0, 65_536.0, 1_048_576.0])') if kind == 'histogram' else 'None'
            expected.add((stem, suffix, kind.capitalize(), unit.capitalize(), dimensions,
                          str(suffix == 'completed_operations').lower(), bounds))
    if len(actual) != 183 or actual != expected:
        raise StructuralError('generated instruments differ from old pin')


def check_consumer_catalogues(root):
    """Keep retained Rust routes on this repository's generated vocabulary."""
    for path in (root/'packages').rglob('*.rs'):
        source = path.read_text()
        relative = path.relative_to(root)
        crate_root = root / 'packages' / relative.parts[1] / 'src/lib.rs'
        shared_source = (
            crate_root.is_file()
            and 'ci/generated/records_operations.rs' in crate_root.read_text()
            and ('crate::RECORDS_CATALOGUE' in source
                 or 'crate::compiled_records_operations::RECORDS_OPERATIONS' in source)
        )
        if ('RECORDS_CATALOGUE' in source
                and 'ci/generated/records_operations.rs' not in source
                and not shared_source):
            raise StructuralError('consumer catalogue has no generated source: '+str(relative))
        if 'OperationCatalogue' in source:
            raise StructuralError('obsolete operation catalogue: '+str(relative))
        if 'CONTROL_PROFILE' in source and 'ci/generated/records_operations.rs' not in source:
            raise StructuralError('control profile has no generated source: '+str(relative))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--write-operation-vocabulary', action='store_true')
    parser.add_argument('--check-operation-vocabulary', action='store_true')
    args = parser.parse_args()
    if args.check_operation_vocabulary and args.write_operation_vocabulary:
        parser.error('--check-operation-vocabulary excludes --write-operation-vocabulary')
    try:
        raw_registry = read_fragments(Path.cwd(), 'observation-registry')
        vocabulary_path = Path('ci/generated/records_operations.rs')
        source = operation_source(raw_registry)
        child_path = Path('ci/generated/child_operation_key.rs')
        child_source = child_key_source(json.loads(Path('ci/observation-profile.json').read_text()))
        check_old_pin_correspondence(json.loads(Path('ci/observation-profile.json').read_text()), source)
        if args.write_operation_vocabulary:
            vocabulary_path.write_text(source)
            child_path.write_text(child_source)
            return 0
        if vocabulary_path.read_text() != source:
            raise StructuralError('operation vocabulary differs from registry; regenerate with --write-operation-vocabulary')
        if child_path.read_text() != child_source:
            raise StructuralError('Child operation key differs from profile; regenerate with --write-operation-vocabulary')
        check_consumer_catalogues(Path.cwd())
        print('OBSERVATION-VOCABULARY matched')
        return 0
    except (StructuralError, ValueError, KeyError, TypeError, OSError) as error:
        print('OBSERVATION-STRUCTURAL-ERROR '+str(error), file=sys.stderr)
        return 2


if __name__=='__main__':sys.exit(main())
