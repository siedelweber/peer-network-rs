"""Independent position preimages: literal public fixture fields and RFC 8949.

No Rust process, host helper or interchange encoder is called. These fixtures
describe the existing host publication fixture's root and ordinary child, plus
component projections over recognized marker fixtures; they prove no settlement.
"""
import ast
import json
import re
from pathlib import Path

RECIPE = 'pn-host/result-position/v0'
TAG = 'PN-result-position-v0'

# Ordinary-mode pn-hash leaf results over independently framed fixture inputs.
GOLDENS = {
    'root': '149d30c1ab314d4bb5facadc5514cc2e4bef87406537ff2969a49eef8ece0e2f',
    'ordinary': '3cf12eeeb92fafd4daa830e0b8befd98244936232d012ad75ebc1b639902c4b1',
    'initial-lineage': '39a663957cf158dbcbc8b8af7f361ab3fd076f1c5d3ab353e60ca820951be40d',
    'whole-prefix': '5978e31c2e61782a7bc2ee3cba092bba0d88e1bf9a677dddcf956a3a43f8a6c0',
    'commitment': '20333e9392ab676e40fd0dfaa962b330276c3da431fecf8495a552dececf17fa',
    'utf8': 'b08d933dadadbc5b28e9113e0b9500c703b7971b89ff996ecd6aaa9f358742c6',
    'set-order': '1c156e44b6bf6a9f0aaf12e0fa6639264e946b2634ce30843db7b0abca1d8aa9',
}

def encode(value):
    def head(major, number):
        if number < 24:
            return bytes([major * 32 + number])
        for size, discriminator in ((1, 24), (2, 25), (4, 26), (8, 27)):
            if number < 1 << (size * 8):
                return bytes([major * 32 + discriminator]) + number.to_bytes(size, 'big')
        raise ValueError('fixture unsigned overflow')
    if value is None:
        return b'\xf6'
    if isinstance(value, bool):
        return b'\xf5' if value else b'\xf4'
    if isinstance(value, int):
        return head(0, value)
    if isinstance(value, bytes):
        return head(2, len(value)) + value
    if isinstance(value, str):
        data = value.encode('utf-8')
        return head(3, len(data)) + data
    if isinstance(value, list):
        return head(4, len(value)) + b''.join(encode(item) for item in value)
    if value == {}:
        return b'\xa0'
    raise ValueError('fixture kind outside projection')

def vectors():
    rows = []
    root = None
    # Deliberately not lexical order; consumers must not pre-sort these cases.
    for case in ['root', 'ordinary', 'initial-lineage', 'whole-prefix', 'commitment', 'utf8', 'set-order']:
        encoding = {'commitment': 1, 'whole-prefix': 2}.get(case, 0)
        history = 'histoire-λ' if case == 'utf8' else 'history'
        scope = [history, 'policy', '1', 'sequence']
        policy = ['policy', '1', 'sequence', '0', '1', 'm0', True,
                  'any party submits public evidence', 'one candidate per index; no liveness guarantee',
                  [encoding], [1], 'fixture-public-v1', '7']
        genesis = [['deployment', 'genesis', '1'], '0', '0', [1, '1']]
        record = ['r0', 'd0', 'a', [['30', '1'], 'burn']]
        initial_lineage = [record] if case in ('initial-lineage', 'set-order') else []
        def acceptance(initial):
            if encoding == 1:
                return [1, b'set:' if initial else b'set:r0']
            if encoding == 2:
                return [2]
            return [0, [] if initial else (['aa', 'b'] if case == 'set-order' else ['r0'])]
        initial = scope + [0, 0, None, initial_lineage, acceptance(True), [], {}, None]
        if case == 'ordinary':
            marker = scope + [2, 11, 10, [], [0, []], [], None, None]
            projection = [None, root, marker]
        else:
            lineage = [[identity, 'd0', 'a', [['30', '1'], 'burn']] for identity in ['aa', 'b']] if case == 'set-order' else ([] if initial_lineage else [record])
            marker = scope + [1, 10, 0, lineage, acceptance(False), ['aa', 'b'] if case == 'set-order' else ['r0'], None, None]
            projection = [[scope, genesis, policy, initial], None, marker]
        canonical = encode([TAG, projection])
        preimage = RECIPE.encode() + b'\0' + canonical
        residue = bytes.fromhex(GOLDENS[case])
        if case == 'root':
            root = residue
        rows.append({'case': case, 'canonical': canonical.hex(), 'preimage': preimage.hex(), 'residue': residue.hex()})
    return rows

def check(path):
    expected = vectors()
    if json.loads(Path(path).read_text()) != expected:
        raise ValueError('position fixtures differ from independent public projection')
    root = Path(path).resolve().parents[5]
    projection = bytes.fromhex(expected[0]['canonical'])
    projection_path = root/'packages/fixtures/src/root_preimage.txt'
    declared = f'projection_bytes={len(projection)}\nprojection_hex={projection.hex()}\n'
    if projection_path.read_text() != declared:
        raise ValueError('fixture root projection differs from independent vector')
    preimage = RECIPE.encode() + b'\0' + projection
    residue = bytes.fromhex(GOLDENS['root'])
    if preimage.hex() != expected[0]['preimage'] or residue.hex() != expected[0]['residue']:
        raise ValueError('fixture root preimage or residue differs from vector')
    source = (root/'packages/fixtures/src/expected.rs').read_text()
    text_match = re.search(r'const IDENTITY_TEXT: &str = "([0-9a-f]{64})";', source)
    array_match = re.search(r'pub\(super\) const IDENTITY: \[u8; 32\] = \[(.*?)\];', source, re.S)
    if text_match is None or array_match is None:
        raise ValueError('fixture root identity literals absent')
    octets = ast.literal_eval('[' + array_match[1] + ']')
    if (len(octets) != 32 or any(type(octet) is not int or not 0 <= octet <= 255 for octet in octets)
            or bytes(octets) != residue or text_match[1] != residue.hex()):
        raise ValueError('fixture root identity forms differ from independently framed residue')
    return {row['residue'] for row in expected}

if __name__ == '__main__':
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--write', action='store_true')
    args = parser.parse_args()
    path = Path('packages/host/src/admitted_result/position/vectors.json')
    if args.write:
        rows = vectors()
        path.write_text(json.dumps(rows, indent=2) + '\n')
        projection = bytes.fromhex(rows[0]['canonical'])
        Path('packages/fixtures/src/root_preimage.txt').write_text(
            f'projection_bytes={len(projection)}\nprojection_hex={projection.hex()}\n'
        )
    check(path)
    print(f'POSITION-VECTORS distinct={len(vectors())} order=unsorted')
