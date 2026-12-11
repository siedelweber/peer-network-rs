"""Independent canonical preimages and recorded admitted-leaf role goldens.

Selected profile digests are recorded goldens of the admitted pn-hash leaf.
(´[PEERNETWORK-amend:identity:formation-three-vectors]´)
"""
import hashlib
import json
import subprocess
import sys
from pathlib import Path


LEAF_GOLDENS = {
    "0:PN-verified-act-v0": "a5b0c62f116b2b23e9653b4951afc55a530ff96ad549fb1c8b41ba424a659530",
    "0:PN-act-approval-v0": "1c629583ddd2557eaa3b1488a29af3dc406e93bc7cbc95cdf18961c9944fcb10",
    "3:PN-verified-act-v0": "b5f6789a7e19765fe5523464d2d110915e0fb7ba1699d87fbe25960dad039ab7",
    "3:PN-act-approval-v0": "7245dd249b1a2d7b192bef78b246704516f1396ee07b43e9c2d29b57a288e982",
    "7:PN-verified-act-v0": "b7b5f3b9a7cc9c3c740eba0c52dd7db4e83afc80d623b3031607e678ab2993d1",
    "7:PN-act-approval-v0": "105163384513be69dc9a7c61ca95507ec439324ed088261930c6a909c7fcad02",
    "0:PN-act-proposal-v0": "2e8a495105cab868d249cc9e2f0e583f3af90c90da70b171ecfed6cfc2853727",
    "0:PN-content-pre-v0": "3232972298fb79ee7a4206a3b506fd78c80e21e8f4d7f89d62e1de46e482d403",
    "0:PN-content-v0": "2056629c965f885ff55b4edaddbfb6d0147fd09b5b2aa3e84fc2b3c356c6d970",
    "0:PN-dependency-pre-v0": "90b308e9a22a4015596027cb58d8ff76b38171a19d08fa989dc1466fb38be2cd",
    "0:PN-dependency-v0": "b5ae9677f00ac4a79cd07ce04043192ab99fa4816fe38069b95b1497e4fc4838",
    "3:PN-act-proposal-v0": "0feffb1ba9b30f53f1a15550758bdb7e644f5390544a0bcf0d75f1cd18b81619",
    "3:PN-content-pre-v0": "63c07f4723aa0c578a350b40c4dd0b3a984d0a091de66e0a211905412c4d6668",
    "3:PN-content-v0": "362efb1480633bcf35b7681cff25a6fcf6ad305c1935481a9d8cbaf0c151feef",
    "3:PN-dependency-pre-v0": "575775b595e474c8566c87140b4d865062097e6215d2b6b4250776d5950b76d7",
    "3:PN-dependency-v0": "928b9a098b5c1d7c90d4dbb41b57fe434a2f29b9a7a66c354f36d3461538b295",
    "7:PN-act-proposal-v0": "03e62223f5e03b89721b67f2c9d0b551d5db66eaa42caf7b5349fefec7cca219",
    "7:PN-content-pre-v0": "29a1c8a7db1cd1e8e2faa28a62759251202d8dba0dc3c9a9fa4f301799cbfefd",
    "7:PN-content-v0": "6cffe23a44d049c69898ce9c67f87e33873b53465db9a75fea7f49ec3755fda6",
    "7:PN-dependency-pre-v0": "16f349974bd893d687b5953fb74750bf1413a939dc3f193993b102888a7f65a6",
    "7:PN-dependency-v0": "b26f691de8bfe118f227fd47dc9a0efb6fe5880569910aaaed0a484c7b14c2ac"
}


def head(major, count):
    if count < 24:
        return bytes([major * 32 + count])
    for size, extra in ((1, 24), (2, 25), (4, 26), (8, 27)):
        if count < 1 << (size * 8):
            return bytes([major * 32 + extra]) + count.to_bytes(size, 'big')
    raise ValueError('integer range')


def canonical(value):
    if value is None:
        return b'\xf6'
    if isinstance(value, int):
        return head(0, value) if value >= 0 else head(1, -1-value)
    if isinstance(value, str):
        encoded = value.encode()
        return head(3, len(encoded)) + encoded
    if isinstance(value, bytes):
        return head(2, len(value)) + value
    if isinstance(value, list):
        return head(4, len(value)) + b''.join(canonical(v) for v in value)
    if isinstance(value, dict):
        entries = sorted((canonical(k), canonical(v)) for k, v in value.items())
        return head(5, len(entries)) + b''.join(k+v for k, v in entries)
    raise ValueError('fixture type')


def vectors(leaf=None):
    rows = []
    derived = {}
    for case, family, count in ((3, 'Opinion', 2), (0, 'Registration', 0), (7, 'Tag', 1024)):
        run = bytes([case+1])*32
        author = 'pn-devnet-v1/'+run.hex()+'/'+(bytes([case+2])*32).hex()
        identity = ['act', author, 2**64-1 if case == 7 else case, family]
        named = ['named', 'addr', author]
        target = ['named', 'name', 'x']
        paired = family == 'Tag'
        legs = [['A', named, target], ['T', target, named]] if paired else [['binary', named, target]]
        names = {'Opinion': ['polarity', 'reaction'], 'Tag': ['confidence', 'relevance']}.get(family, [])
        quantities = sorted([[name+suffix, number, 'one', 0] for name in names for suffix, number in (('.denominator', 2), ('.numerator', 1))])
        deps = [['act', author, n, 'Registration'] for n in range(count)]
        body = [identity, 'paired' if paired else 'binary', legs, quantities, None, deps, [], None, b'\xff\x00opaque' if count else b'']
        ny = identity[2].to_bytes(8, 'big')+bytes([11])*32
        nd = identity[2].to_bytes(8, 'big')+bytes([21])*32
        payload = b'content' if count else b''
        sy, sd = bytes([12])*48, bytes([13])*48
        preimages = {}
        def frame(role, tag, fields):
            recipe = 'pn-act-profile/act-'+role+'/v0'
            value = recipe.encode()+b'\0'+canonical([tag, fields])
            preimages[tag] = value.hex()
            key = f'{case}:{tag}'
            if leaf is None:
                result = bytes.fromhex(LEAF_GOLDENS[key])
            else:
                result = bytes.fromhex(subprocess.check_output([leaf], input=value.hex().encode()).strip().decode())
            derived[key] = result.hex()
            return result
        hy = frame('proposal', 'PN-content-pre-v0', [identity, ny, payload])
        hd = frame('proposal', 'PN-dependency-pre-v0', [identity, nd, deps])
        p = frame('proposal', 'PN-act-proposal-v0', [body, hy, hd])
        cy = frame('content', 'PN-content-v0', [identity, p, sy, hy])
        cd = frame('dependency', 'PN-dependency-v0', [identity, p, sd, deps])
        signature, seal = bytes([14])*64, bytes([15])*64
        header = canonical({0:'org.peer-network.test.verified-act',1:[3,0,0],2:body,3:['pn-act-profile/act-proposal/v0',p],4:signature,5:['pn-act-profile/act-content/v0',cy],6:['pn-act-profile/act-dependency/v0',cd],7:'3',8:'3'})
        host = 'pn-host-bip340-v1/'+(bytes([10])*32).hex()
        material = canonical(['pn-act-authentication/author-token-bip340/v3',run,bytes([9])*32,host,bytes([10])*32])
        messages = [p]
        for recipe, tag, fields in [('host-seal/v0','PN-verified-act-v0',[run,host,header]),('actor-approval/v0','PN-act-approval-v0',[run,host,header,seal])]:
            value = ('pn-act-authentication/'+recipe).encode()+b'\0'+canonical([tag,fields])
            preimages[tag] = value.hex()
            key = f'{case}:{tag}'
            if leaf is None:
                result = bytes.fromhex(LEAF_GOLDENS[key])
            else:
                result = bytes.fromhex(subprocess.check_output([leaf], input=value.hex().encode()).strip().decode())
            derived[key] = result.hex()
            messages.append(result)
        rows.append(dict(case=case,body=canonical(body).hex(),header=header.hex(),material=material.hex(),ny=ny.hex(),nd=nd.hex(),payload=payload.hex(),dependencies=deps,sy=sy.hex(),sd=sd.hex(),hy=hy.hex(),hd=hd.hex(),p=p.hex(),cy=cy.hex(),cd=cd.hex(),run=run.hex(),host=host,seal=seal.hex(),messages=[m.hex() for m in messages],preimages=preimages))
    return dict(boundaries=boundaries(), refusals=refusals(), source='Independent Python standard-library preimages; selected profile and role-message digest words are recorded goldens from the admitted pn-hash ordinary leaf. Public deterministic fixture inputs establish no entropy, signature validity or authority.', rows=rows), derived


def boundaries():
    # Full framing, including recipe, separator, both arrays and byte-string heads.
    identity = ['act', 'pn-devnet-v1/' + '01'*32 + '/' + '02'*32, 0, 'Registration']
    recipe = b'pn-act-profile/act-proposal/v0\0'
    nonce = bytes(8) + bytes([11])*32
    def pre(payload):
        return recipe + canonical(['PN-content-pre-v0', [identity, nonce, payload]])
    limit = 2097152
    n = limit - len(pre(b'')) - 4
    assert len(pre(bytes(n))) == limit
    body = [identity, 'binary', [['binary', ['named','addr',identity[1]], ['named','prof',identity[1]]]], [], None, [], [], None, b'']
    def encoded(extension):
        return canonical(body[:-1] + [extension])
    m = 1048576 - len(encoded(b'')) - 4
    assert len(encoded(bytes(m))) == 1048576
    rows = []
    for kind, maximum, encode in [('payload', n, pre), ('extension', m, encoded)]:
        for delta in (-1, 0, 1):
            raw = encode(bytes(maximum+delta))
            rows.append(dict(name=kind+str(delta), fill_byte=0, count=maximum+delta,
                             encoded_bytes=len(raw), sha256=hashlib.sha256(raw).hexdigest(),
                             result='Bound' if delta > 0 else 'valid'))
    for n in (65536, 65537):
        raw=pre(bytes(n))
        rows.append(dict(name='carriage'+str(n), fill_byte=0, count=n,
                         encoded_bytes=len(raw), sha256=hashlib.sha256(raw).hexdigest(),
                         result='valid', carriage='valid' if n == 65536 else 'Bound'))
    return dict(identity=identity, nonce=nonce.hex(), body_without_extension=body[:-1], rows=rows)


def refusals():
    # Declarative substitutions on independently encoded row 0, not executions of a validator.
    return [dict(name=name, change=change, expected=expected) for name, change, expected in (
        ('body-old-one', 'select B1 for a B3 consumer', 'BodyShape'),
        ('body-old-two', 'select B2 for a B3 consumer', 'BodyShape'),
        ('body-extension-type', 'replace extension byte string with text', 'BodyShape'),
        ('proposal-old-anchor', 'select a nonselected recipe for a v0 comparison', 'Recipe'),
        ('header-old-version', 'replace key 1 with [2,0,0]', 'Edition'),
        ('header-old-recipe', 'replace key 3 recipe with proposal/v2', 'Recipe'),
        ('header-content-recipe', 'replace key 5 recipe with content/v2', 'Recipe'),
        ('header-dependency-recipe', 'replace key 6 recipe with dependency/v2', 'Recipe'),
        ('header-content-edition', 'replace key 7 with text 2', 'ContentEdition'),
        ('header-dependency-edition', 'replace key 8 with text 2', 'DependencyEdition'),
        ('header-extension-binding', 'change extension byte with expected body fixed', 'Body'),
        ('header-proposal-binding', 'change expected P with supplied header fixed', 'Proposal'),
        ('header-content-binding', 'change expected C_Y with supplied header fixed', 'Content'),
        ('header-dependency-binding', 'change expected C_D with supplied header fixed', 'Dependency'),
        ('header-signature-binding', 'change expected Actor signature with supplied header fixed', 'ActorSignature'),
        ('material-old-edition', 'replace material edition with v2', 'Edition'),
        ('material-foreign-run', 'supply a different independently selected run', 'Run'),
        ('material-foreign-host', 'supply a different independently selected host', 'Host'),
    )]


def refusal_vectors():
    """Independent, declarative substitutions on the admitted public operands."""
    cases = []
    def add(name, owner, change, expected, base_case=3, scope='public'):
        cases.append(dict(name=name, owner=owner, base_case=base_case,
                          change=change, expected=expected, scope=scope))
    for name, change, expected in (
        ('body-trailing', {'body_bytes': 'append 00'}, 'Canonical'),
        ('body-nonpreferred', {'body_bytes': 'replace first array head by longer form'}, 'Canonical'),
        ('body-short', {'body_bytes': 'truncate final byte'}, 'Canonical'),
        ('body-shape', {'body': 'remove extension member'}, 'BodyShape'),
        ('body-extension-type', {'body[8]': 'text rather than bytes'}, 'BodyShape'),
        ('body-author', {'body[0].author': 'foreign run'}, 'BodyShape'),
        ('body-legs', {'body[2]': 'remove required leg'}, 'BodyShape'),
        ('body-quantity', {'body[3][0].denominator': 0}, 'BodyShape'),
        ('body-parent-order', {'body[5]': 'descending ids'}, 'BodyShape'),
        ('body-protocols', {'body[6]': ['unexpected']}, 'BodyShape'),
        ('body-settlement', {'body[7]': ['Accept']}, 'BodyShape'),
        ('body-authored-pair', {'expected.body.quantity': '2/4 instead of 1/2'}, 'Body'),
    ): add(name, 'B3', change, expected)
    add('body-bound-and-shape', 'B3', {'body[8]': 'extension+1', 'body[0].family': 'unknown'}, 'Bound', scope='overlap')
    for name, change, expected in (
        ('proposal-recipe-body', {'P.recipe': 'v2', 'body[8]': 'extension+1'}, 'Recipe'),
        ('proposal-ny', {'N_Y': '39 bytes'}, 'Blinding'),
        ('proposal-nd', {'N_D': '41 bytes'}, 'Blinding'),
        ('proposal-hy-width', {'hY': '31 bytes'}, 'ContentPreDigest'),
        ('proposal-hy-act', {'hY.act': 'different sequence'}, 'ContentPreDigest'),
        ('proposal-d-count', {'D': '1025 distinct identifiers'}, 'Dependencies'),
        ('proposal-d-order', {'D': 'descending identifiers'}, 'Dependencies'),
        ('proposal-p', {'expected.P': 'flip first byte'}, 'Proposal'),
    ): add(name, 'proposal/v3', change, expected)
    add('proposal-nd-before-y', 'proposal/v3', {'N_D': '39 bytes', 'Y': 'one above preimage limit'}, 'Blinding', scope='overlap')
    for name, change, expected in (
        ('content-recipe-absent', {'C_Y.recipe': 'v2', 'opening': None}, 'Recipe'),
        ('content-sy-absent', {'S_Y': '47 bytes', 'opening': None}, 'Blinding'),
        ('content-ny-sy', {'N_Y': '39 bytes', 'S_Y': '47 bytes'}, 'Blinding'),
        ('content-residue', {'expected.C_Y': 'flip first byte'}, 'Content'),
        ('dependency-recipe-absent', {'C_D.recipe': 'v2', 'opening': None}, 'Recipe'),
        ('dependency-sd', {'S_D': '49 bytes'}, 'Blinding'),
        ('dependency-duplicate', {'D': 'duplicate identifier'}, 'Dependencies'),
        ('dependency-residue', {'expected.C_D': 'flip first byte'}, 'Dependency'),
    ): add(name, 'opening', change, expected)
    for name, owner, change, expected in (
        ('header-namespace', 'header', {'key0': 'foreign namespace'}, 'Edition'),
        ('header-version', 'header', {'key1': [2, 0, 0]}, 'Edition'),
        ('header-recipe', 'header', {'key3.recipe': 'v2'}, 'Recipe'),
        ('header-signature', 'header', {'key4': '63 bytes'}, 'Shape'),
        ('header-body-proposal', 'header', {'key2': 'invalid B3', 'key3.recipe': 'v2'}, 'BodyShape'),
        ('header-proposal-content', 'header', {'expected.P': 'different', 'expected.C_Y': 'different'}, 'Proposal'),
        ('material-edition', 'material', {'edition': 'v2'}, 'Edition'),
        ('material-run-host', 'material', {'selected_run': 'foreign', 'expected_host': 'foreign'}, 'Run'),
        ('material-host-version', 'material', {'expected_host': 'foreign', 'header_version': [2, 0, 0]}, 'Host'),
        ('material-version', 'material', {'header_version': [2, 0, 0]}, 'Edition'),
        ('roles-material', 'roles', {'expected_host': 'foreign'}, 'Host'),
    ): add(name, owner, change, expected)
    encoded = json.dumps(cases, sort_keys=True, separators=(',', ':')).encode()
    return dict(source='Independent named substitutions on admitted public fixture operands; no package output or signature proof.',
                cases=cases, cases_sha256=hashlib.sha256(encoded).hexdigest())


if __name__ == '__main__':
    if len(sys.argv) == 3 and sys.argv[1] == '--derive-goldens':
        print(json.dumps(vectors(sys.argv[2])[1], sort_keys=True, indent=2))
    elif len(sys.argv) == 3 and sys.argv[1] == '--write-refusals':
        Path(sys.argv[2]).write_text(json.dumps(refusal_vectors(), indent=2)+'\n')
    elif len(sys.argv) == 3 and sys.argv[1] == '--check-refusals':
        assert json.loads(Path(sys.argv[2]).read_text()) == refusal_vectors(), 'independent version-three refusals differ'
    elif len(sys.argv) == 3 and sys.argv[1] == '--write':
        Path(sys.argv[2]).write_text(json.dumps(vectors()[0], indent=2)+'\n')
    else:
        assert json.load(sys.stdin) == vectors()[0], 'independent selected vectors differ'
