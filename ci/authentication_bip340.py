"""Independent BIP-340 publication validity with Python integers and hashlib.

No signing or native binding. The CSV is the unchanged publication at bitcoin/bips
200f9b26fe0a2f235a2af8b30c4be9f12f6bc9cb, bip-0340/test-vectors.csv.
"""
import csv
import hashlib
import io
import json
from pathlib import Path
import re
import runpy
import sys

FIELD = 2**256 - 2**32 - 977
ORDER = 0xfffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141
GENERATOR = (0x79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798,
             0x483ada7726a3c4655da4fbfc0e1108a8fd17b448a68554199c47d08ffb10d4b8)


def lift(encoded):
    if len(encoded) != 32:
        return None
    x = int.from_bytes(encoded, 'big')
    if x >= FIELD:
        return None
    square = (x*x*x + 7) % FIELD
    y = pow(square, (FIELD+1)//4, FIELD)
    if y*y % FIELD != square:
        return None
    return (x, y if y % 2 == 0 else FIELD-y)


def add(a, b):
    if a is None:
        return b
    if b is None:
        return a
    x, y = a
    u, v = b
    if x == u and (y+v) % FIELD == 0:
        return None
    slope = ((3*x*x)*pow(2*y, -1, FIELD) if a == b else (v-y)*pow(u-x, -1, FIELD)) % FIELD
    out = (slope*slope-x-u) % FIELD
    return out, (slope*(x-out)-y) % FIELD


def multiply(n, point):
    result = None
    while n:
        if n & 1:
            result = add(result, point)
        point = add(point, point)
        n >>= 1
    return result


def verify(key, signature, message):
    point = lift(key)
    if point is None or len(signature) != 64:
        return False
    r, s = int.from_bytes(signature[:32], 'big'), int.from_bytes(signature[32:], 'big')
    if r >= FIELD or s >= ORDER:
        return False
    tag = hashlib.sha256(b'BIP0340/challenge').digest()
    challenge = int.from_bytes(hashlib.sha256(tag+tag+signature[:32]+key+message).digest(), 'big') % ORDER
    result = add(multiply(s, GENERATOR), multiply(ORDER-challenge, point))
    return result is not None and result[1] % 2 == 0 and result[0] == r


def check(root=Path('.')):
    directory = root/'packages/act-authentication/tests'
    raw = (directory/'bip340.csv').read_bytes()
    if hashlib.sha256(raw).hexdigest() != '34c9d1d9c3a88d524bc80778540dc43f8306ec249a7485293063c376db851c2d':
        raise ValueError('BIP-340 publication bytes differ')
    rows = list(csv.DictReader(io.StringIO(raw.decode())))
    if [int(r['index']) for r in rows] != list(range(19)):
        raise ValueError('BIP-340 publication inventory differs')
    for row in reversed(rows):
        actual = verify(bytes.fromhex(row['public key']), bytes.fromhex(row['signature']), bytes.fromhex(row['message']))
        if actual != (row['verification result'] == 'TRUE'):
            raise ValueError('BIP-340 publication equation differs at '+row['index'])
    cases = json.loads((directory/'malformed-points.json').read_text())['cases']
    for row in reversed(cases):
        encoded = bytes.fromhex(row['encoding'])
        expected = 'length' if len(encoded) != 32 else 'invalid-point'
        if expected != row['class'] or lift(encoded) is not None:
            raise ValueError('malformed point class differs')
    return dict(publication_rows=len(rows), malformed_points=len(cases), valid=sum(r['verification result']=='TRUE' for r in rows))


def check_common_approvals(root=Path('.')):
    """Check signed members against external descriptors before their equations."""
    check(root)
    directory = root/'packages/act-authentication/tests'
    original = json.loads((root/'packages/domain-types/tests/common-documents.json').read_text())
    historical = json.loads((directory/'v3-golden.json').read_text())
    expected_historical = runpy.run_path(str(directory/'v3_vectors.py'))['vectors']()[0]
    if historical != expected_historical:
        raise ValueError('common approval historical messages differ from independent reproduction')
    if historical['rows'][0]['case'] != 3:
        raise ValueError('common approval historical case differs')
    artifact = json.loads((directory/'common-approvals.json').read_text())
    if set(artifact) != {'source', 'recipe', 'cases', 'cross_roles'} or artifact['source'] != (
        'Independent literal common corpus and selected profile row 0 messages; public BIP-340 scalar 3'
    ) or artifact['recipe'] != 'pn-act-authentication/complete-act-approval/v0':
        raise ValueError('common approval artifact declaration differs')
    if not isinstance(artifact['cases'], list) or not isinstance(artifact['cross_roles'], list):
        raise ValueError('common approval artifact inventory differs')
    if len(artifact['cases']) != 2 or len(artifact['cross_roles']) != 2:
        raise ValueError('common approval artifact inventory differs')
    publication = list(csv.DictReader((directory/'bip340.csv').open(newline='')))
    expected_key = publication[0]['public key'].lower()
    names = {row['label']: row for row in original['cases']}
    admitted = set()

    def member(value, field):
        text = value.get(field)
        if not isinstance(text, str) or not re.fullmatch(r'[0-9a-f]{64}', text):
            raise ValueError('common approval member grammar differs: '+field)
        admitted.add(text)
        return bytes.fromhex(text)

    def equation(row, message):
        if row.get('message') != message or row.get('key') != expected_key:
            raise ValueError('common approval source message or key differs')
        key = member(row, 'key')
        actual_message = member(row, 'message')
        signature = member(row, 'signature_first') + member(row, 'signature_second')
        if not verify(key, signature, actual_message):
            raise ValueError('common approval equation differs')

    for row, (label, input_case) in zip(artifact['cases'],
                                         [('signed-witness-a', 'act-a'), ('signed-witness-b', 'act-b')], strict=True):
        if set(row) != {'label', 'input_case', 'act_recipe', 'witness_recipe', 'message', 'key',
                        'signature_first', 'signature_second'} or row['label'] != label or row['input_case'] != input_case:
            raise ValueError('common approval case shape or order differs')
        source = names[input_case]
        if (row['act_recipe'] != source['recipe'] or
                row['witness_recipe'] != 'pn-act-authentication/witnessed-act/v0'):
            raise ValueError('common approval case recipe differs')
        equation(row, source['name'])

    for row, (role, index, recipe) in zip(artifact['cross_roles'], [
        ('proposal', 0, 'pn-act-authentication/actor-proposal/v0'),
        ('approval', 2, 'pn-act-authentication/actor-approval/v1'),
    ], strict=True):
        if set(row) != {'source_case', 'role', 'historical_recipe', 'message', 'key',
                        'signature_first', 'signature_second'} or row['source_case'] != 3 or row['role'] != role:
            raise ValueError('common approval role shape or order differs')
        if row['historical_recipe'] != recipe:
            raise ValueError('common approval historical recipe differs')
        equation(row, historical['rows'][0]['messages'][index])
    return admitted


def check_key_tweaks(root=Path('.')):
    """Check fixed independent tweak operands and public equations, without a second BLAKE3."""
    artifact = json.loads((root/'packages/act-authentication/tests/key-tweak-vectors.json').read_text())
    names = [
        '0041edcc2eac46016dacb19aa3c204cfb24d1a8aace6d49fd0cf0319531664f4',
        '5ec712d52d961055b18ee875307aaa58e354b3ecbd4c58535b907cdef603f20f',
        '419d4b4bf97d68c0cd1255d21c190a38cca7478c254cc004bffefd8ffc023f59',
        '5fbc06deb9c5d5436a73e145be3cf0384adbac6e06e104c5eba3231e456b248b',
    ]
    tweaks = [
        '0e84b7d5da190490615e99c723b4aaba307e114dd2cc611ac9cc79a338c17292',
        'e5ae43a6e859436ebea5cad45183e4d74f9b44ce78ca1d8e4da95b2a820edc87',
        '49338343f0ea99b5449aad098ca1c09dc6d3a53537ed4acbabb93e7695389f3c',
        '81748a22745ea4e3cc299560326d02c8261c2c5ce3e9ee3b9ddcca4a90c9a7a7',
    ]
    keys = [
        '49565d9bcd57c26ef115652123ebd07e65bbe54c1cc322b8473a570e4997b0d3',
        '2418545925f2c082648dbd583c3f46a9368845777c76fe84ece220e1be54e090',
        'ea8090c17cd2f65c468a157e40404361f36652f4c78fd1db789f93759c0afb2b',
        '221c59c12db5f7f5815e3051ecd8a789aa6733439d8be18139c7026c13c7f315',
    ]
    scalars = [3, 3, 6, 6]
    blinders = [0, 1, 0, 5]
    expected_parities = [('even', 'even'), ('even', 'odd'), ('odd', 'odd'), ('odd', 'even')]
    if set(artifact) != {'recipe', 'cases'} or artifact['recipe'] != 'pn-domain-types/key-document/v0':
        raise ValueError('key tweak artifact shape differs')
    if len(artifact['cases']) != 4:
        raise ValueError('key tweak case count differs')
    common = json.loads((root/'packages/domain-types/tests/common-documents.json').read_text())
    message = next(row['name'] for row in common['cases'] if row['label'] == 'act-a')
    prefix = bytes.fromhex('a3007819') + b'org.peer-network.test.key' + bytes.fromhex('018300000002825820')
    for index, row in enumerate(artifact['cases']):
        if set(row) != {'case', 'scalar', 'blinder', 'base', 'base_parity', 'output_parity',
                        'document', 'name', 'tweak', 'key', 'message', 'auxiliary', 'signature'}:
            raise ValueError('key tweak case fields differ')
        if row['case'] != 'ABCD'[index] or row['scalar'] != scalars[index].to_bytes(32, 'big').hex():
            raise ValueError('key tweak scalar differs')
        if row['blinder'] != blinders[index].to_bytes(32, 'big').hex():
            raise ValueError('key tweak blinder differs')
        base_point = multiply(scalars[index], GENERATOR)
        base = base_point[0].to_bytes(32, 'big')
        expected_d = prefix + base + b'\x58\x20' + bytes.fromhex(row['blinder'])
        if len(expected_d) != 104 or row['document'] != expected_d.hex() or row['base'] != base.hex():
            raise ValueError('key tweak document differs')
        if row['name'] != names[index] or row['tweak'] != tweaks[index]:
            raise ValueError('key tweak independent hash values differ')
        tweak = int(row['tweak'], 16)
        if tweak >= ORDER:
            raise ValueError('key tweak out of range')
        point = add(lift(base), multiply(tweak, GENERATOR))
        if point is None or row['key'] != keys[index] or row['key'] != point[0].to_bytes(32, 'big').hex():
            raise ValueError('key tweak point differs')
        parities = ('even' if base_point[1] % 2 == 0 else 'odd', 'even' if point[1] % 2 == 0 else 'odd')
        if parities != expected_parities[index] or parities != (row['base_parity'], row['output_parity']):
            raise ValueError('key tweak parity differs')
        if row['message'] != message or row['auxiliary'] != '00'*32:
            raise ValueError('key tweak signature operands differ')
        if not verify(bytes.fromhex(row['key']), bytes.fromhex(row['signature']), bytes.fromhex(message)):
            raise ValueError('key tweak signature equation differs')
        if verify(base, bytes.fromhex(row['signature']), bytes.fromhex(message)):
            raise ValueError('key tweak signature accepted under base')
    return 4


if __name__ == '__main__':
    if sys.argv[1:] == ['--common-approvals']:
        values = check_common_approvals()
        print(f'COMMON-APPROVAL-EQUATIONS cases=2 cross_roles=2 hex_values={len(values)}')
    elif sys.argv[1:] == ['--key-tweaks']:
        print(f'KEY-TWEAK-EQUATIONS cases={check_key_tweaks()} mode=public')
    elif not sys.argv[1:]:
        print(json.dumps(check(), sort_keys=True))
    else:
        raise SystemExit('usage: authentication_bip340.py [--common-approvals|--key-tweaks]')
