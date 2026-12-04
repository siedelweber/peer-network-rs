"""Check the records-operation vocabulary against its tracked declaration."""
import argparse
import json
from pathlib import Path
import sys

from devperf import StructuralError
from registry_fragments import read as read_fragments

def operation_vocabulary(registry):
    return sorted({row['operation'] for row in registry['operations']})


def operation_source(registry):
    values = operation_vocabulary(registry)
    return ('// Generated from ci/observation-registry by ci/observe.py --write-operation-vocabulary.\n'
            +'pub(super) const RECORDS_OPERATIONS: [&str; '+str(len(values))+'] = [\n'
            +''.join('    '+json.dumps(value)+',\n' for value in values)+'];\n')


def check_consumer_catalogues(root):
    """Keep retained Rust routes on this repository's generated vocabulary."""
    empty_examples = {
        Path('packages/interchange/examples/control_schema.rs'),
        Path('packages/interchange/examples/control_register.rs'),
    }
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
        if 'OperationCatalogue::new(&[])' in source and relative not in empty_examples:
            raise StructuralError('empty catalogue outside declared interchange examples: '+str(relative))
    if any('OperationCatalogue::new(&[])' not in (root/path).read_text() for path in empty_examples):
        raise StructuralError('declared interchange example lacks its empty catalogue')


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
        if args.write_operation_vocabulary:
            vocabulary_path.write_text(source)
            return 0
        if vocabulary_path.read_text() != source:
            raise StructuralError('operation vocabulary differs from registry; regenerate with --write-operation-vocabulary')
        check_consumer_catalogues(Path.cwd())
        print('OBSERVATION-VOCABULARY matched')
        return 0
    except (StructuralError, ValueError, KeyError, TypeError, OSError) as error:
        print('OBSERVATION-STRUCTURAL-ERROR '+str(error), file=sys.stderr)
        return 2


if __name__=='__main__':sys.exit(main())
