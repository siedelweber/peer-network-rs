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
    original = json.loads((directory/'common-documents.json').read_text())
    expected_original = runpy.run_path(str(directory/'common_vectors.py'))['vectors']()
    if original != expected_original:
        raise ValueError('common approval original corpus differs from independent reproduction')
    historical = json.loads((directory/'v3-golden.json').read_text())
    expected_historical = runpy.run_path(str(directory/'v3_vectors.py'))['vectors']()
    if historical != expected_historical:
        raise ValueError('common approval historical messages differ from independent reproduction')
    if historical['rows'][0]['case'] != 3:
        raise ValueError('common approval historical case differs')
    artifact = json.loads((directory/'common-approvals.json').read_text())
    if set(artifact) != {'source', 'recipe', 'cases', 'cross_roles'} or artifact['source'] != (
        'Independent original common corpus and v3 row 0 messages; public BIP-340 scalar 3'
    ) or artifact['recipe'] != 'pn-act-authentication/complete-act-approval/v1':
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
                row['witness_recipe'] != 'pn-act-authentication/witnessed-act/v1'):
            raise ValueError('common approval case recipe differs')
        equation(row, source['name'])

    for row, (role, index, recipe) in zip(artifact['cross_roles'], [
        ('proposal', 0, 'pn-act-profile/act-proposal/v3'),
        ('approval', 2, 'pn-act-authentication/actor-approval/v1'),
    ], strict=True):
        if set(row) != {'source_case', 'role', 'historical_recipe', 'message', 'key',
                        'signature_first', 'signature_second'} or row['source_case'] != 3 or row['role'] != role:
            raise ValueError('common approval role shape or order differs')
        if row['historical_recipe'] != recipe:
            raise ValueError('common approval historical recipe differs')
        equation(row, historical['rows'][0]['messages'][index])
    return admitted


if __name__ == '__main__':
    if sys.argv[1:] == ['--common-approvals']:
        values = check_common_approvals()
        print(f'COMMON-APPROVAL-EQUATIONS cases=2 cross_roles=2 hex_values={len(values)}')
    elif not sys.argv[1:]:
        print(json.dumps(check(), sort_keys=True))
    else:
        raise SystemExit('usage: authentication_bip340.py [--common-approvals]')
