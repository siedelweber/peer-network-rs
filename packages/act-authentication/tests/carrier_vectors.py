"""Independent canonical framing and recorded admitted-leaf goldens. (´[PEERNETWORK-amend:identity:closure-component-vectors]´)"""
import hashlib
import json
import subprocess
import sys
from pathlib import Path

CARRIER_LEAF_GOLDENS = {
    '0:PN-verified-act-v0': '5c790aab42081413d2fc9a1994a8f81b8a77706925a5b6c778d9da9a8604bf0c',
    '0:PN-act-approval-v0': '0264196508e7704797cd637ef2f91786a72aeef31f1a3fb84d337255310ef26f',
    '3:PN-verified-act-v0': 'c802f27cd2a5757573ee865e4e71bd80ec0caf459ae05e627ef104636d293a0c',
    '3:PN-act-approval-v0': '1e9826acd7f40abd069308339a7b29d4165cdd0268490bd7185fca0070ce1bc1',
    '7:PN-verified-act-v0': '95eb44d2e8735a242921d06a8ee3531c581bd943784d98e29595388624ce2136',
    '7:PN-act-approval-v0': 'b8f370bd89e7eaab3c0f16b7453a630b2e6a23a960dccd5bfc403a50b5228c86',
    '0:PN-act-proposal-v0': 'db6249c521f73036417fe81e37468322c0f2f4540628d86dcf424771af6b65d8',
    '0:PN-content-pre-v0': '3232972298fb79ee7a4206a3b506fd78c80e21e8f4d7f89d62e1de46e482d403',
    '0:PN-content-v0': 'cf1936b1e4c090947a4be4ef9f7297f4a355d5e8b39ab5b223525c96bbf19534',
    '0:PN-dependency-pre-v0': '90b308e9a22a4015596027cb58d8ff76b38171a19d08fa989dc1466fb38be2cd',
    '0:PN-dependency-v0': '6c112f6f4cfcb0372d0046cc0e596a4a0a8698079c8c5672d9b3ee3d74d06632',
    '3:PN-act-proposal-v0': 'd71c00a19999d399cac1325e4b9d300f4a6250d550158d2f706d6905d432b46c',
    '3:PN-content-pre-v0': '63c07f4723aa0c578a350b40c4dd0b3a984d0a091de66e0a211905412c4d6668',
    '3:PN-content-v0': 'a096f80f49dcdfad9396632c841e50826d6551362183756c8ee3d1b38bed6602',
    '3:PN-dependency-pre-v0': '575775b595e474c8566c87140b4d865062097e6215d2b6b4250776d5950b76d7',
    '3:PN-dependency-v0': '64678755a6aba7d511069279317ddd2738006b9b978539047782d5dfee570f8c',
    '7:PN-act-proposal-v0': '3a044b6c3f04ca57480f9c6238aa4c4867fb0e46fe6f1eae7ac161416bcf3446',
    '7:PN-content-pre-v0': '29a1c8a7db1cd1e8e2faa28a62759251202d8dba0dc3c9a9fa4f301799cbfefd',
    '7:PN-content-v0': 'a022c227fbd78e26c1c6e4076b0cb4381b1d93c5878b2d8718a5d8f02c05ffe7',
    '7:PN-dependency-pre-v0': '16f349974bd893d687b5953fb74750bf1413a939dc3f193993b102888a7f65a6',
    '7:PN-dependency-v0': '65c46f7826c4a6976f0a1ecd2bcfef6630fed5bbb2a88e331547a58d294cb611',
}
BOUNDARY_GOLDENS = {
    'D-byte-above': '20a5032418408763ad5fc7d41711a25af7941fc2a7778378a164310c7cdb79c1',
    'D-byte-limit': '1e327a45788fd402757286ecd02734e8981c305943d645fa95d4eb4a2f3c5fad',
    'maximum-admissible': '7403c3d28e3592057e74bbd3e5d6883bf55880ca91a76455fc40baedc3d69e29',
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
        retirement = bytes(range(32))
        body = [identity, retirement, 'paired' if paired else 'binary', legs, quantities, None, [], [], None, b'\xff\x00opaque' if count else b'']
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
                result = bytes.fromhex(CARRIER_LEAF_GOLDENS[key])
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
                result = bytes.fromhex(CARRIER_LEAF_GOLDENS[key])
            else:
                result = bytes.fromhex(subprocess.check_output([leaf], input=value.hex().encode()).strip().decode())
            derived[key] = result.hex()
            messages.append(result)
        epoch, position, logical_time = 4, case+10, case+20
        approval = bytes([16])*64
        closure = canonical([2, header, material, seal, approval, epoch, position, logical_time])
        proof = canonical([2, identity, epoch, position, p, cd, sd, deps])
        assert len(closure) <= 2097152 and len(proof) <= 262453
        anchor = dict(identity=identity, epoch=epoch, position=position, p=p.hex(), cd=cd.hex(), authentication='explicit fixture premise, not established')
        rows.append(dict(closure=closure.hex(),proof=proof.hex(),anchor=anchor,approval=approval.hex(),epoch=epoch,position=position,logical_time=logical_time,case=case,body=canonical(body).hex(),header=header.hex(),material=material.hex(),ny=ny.hex(),nd=nd.hex(),payload=payload.hex(),dependencies=deps,sy=sy.hex(),sd=sd.hex(),hy=hy.hex(),hd=hd.hex(),p=p.hex(),cy=cy.hex(),cd=cd.hex(),run=run.hex(),host=host,seal=seal.hex(),messages=[m.hex() for m in messages],preimages=preimages))
    return dict(refusals=refusals(), absence=[dict(proof='absent', anchor='authenticated', result='UnavailableOpening'),dict(proof='present', anchor='unavailable', result='UnavailableAnchor')], source='Independent Python standard-library canonical frames; carrier preimage and role-message digests are recorded known-answer-checked leaf goldens. Public deterministic fixture inputs establish no entropy, signature validity or authority.', rows=rows, boundaries=boundaries()), derived


def boundaries():
    author = 'pn-devnet-v1/' + '01'*32 + '/' + '02'*32
    maximum = 2**64-1
    identity = ['act', author, maximum, 'Registration']
    assert len(author.encode()) == 142 and len(canonical(identity)) == 171
    proposal, blinding = bytes(32), bytes(48)
    rows = []
    for name, deps, placement, result, construction in (
        ('maximum-admissible', [['act', author, n, 'Registration'] for n in range(maximum-1024, maximum)], maximum, 'opening-match under fixture anchor', dict(first_sequence=maximum-1024, count=1024)),
        ('D-byte-limit', [['act', 'x'*262119, 0, 'Registration']], 0, 'Identity', dict(author_fill='x', author_bytes=262119, count=1)),
        ('D-byte-above', [['act', 'x'*262120, 0, 'Registration']], 0, 'DependenciesBound', dict(author_fill='x', author_bytes=262120, count=1)),
    ):
        d = canonical(deps)
        preimage = b'pn-act-profile/act-dependency/v0\0' + canonical(['PN-dependency-v0', [identity, proposal, blinding, deps]])
        commitment = bytes.fromhex(BOUNDARY_GOLDENS[name])
        proof = canonical([2, identity, placement, placement, proposal, commitment, blinding, deps])
        assert len(proof) <= 262453
        expected_size = {'maximum-admissible':175107, 'D-byte-limit':262144, 'D-byte-above':262145}[name]
        assert len(d) == expected_size
        rows.append(dict(name=name, construction=construction, placement=placement, dependency_bytes=len(d), proof_bytes=len(proof), dependency_sha256=hashlib.sha256(d).hexdigest(), proof_sha256=hashlib.sha256(proof).hexdigest(), commitment=commitment.hex(), result=result))
    return dict(identity=identity, proposal=proposal.hex(), blinding=blinding.hex(), fragment_limit=262453, dependency_limit=262144, fixed_maximum_bytes=309, authority='explicit fixture premise, not established', rows=rows)


def derive_boundary_goldens(leaf):
    author = 'pn-devnet-v1/' + '01'*32 + '/' + '02'*32
    maximum = 2**64-1
    identity = ['act', author, maximum, 'Registration']
    proposal, blinding = bytes(32), bytes(48)
    cases = (
        ('maximum-admissible', [['act', author, n, 'Registration'] for n in range(maximum-1024, maximum)]),
        ('D-byte-limit', [['act', 'x'*262119, 0, 'Registration']]),
        ('D-byte-above', [['act', 'x'*262120, 0, 'Registration']]),
    )
    return {name: subprocess.check_output(
        [leaf], input=(b'pn-act-profile/act-dependency/v0\0' +
                       canonical(['PN-dependency-v0', [identity, proposal, blinding, deps]])).hex().encode()
    ).strip().decode() for name, deps in cases}


def refusals():
    # Expected future checks on fresh values, not results from an implemented validator.
    return [dict(name=n, change=c, expected=e) for n,c,e in (
        ('closure-edition','replace fragment edition 2 with 1','Edition'),
        ('closure-proof-as-act','supply a proof array to the closure decoder','Shape'),
        ('proof-act-as-proof','supply a closure array to the proof decoder','Shape'),
        ('historical-act-as-new','supply the historical ten-field CandidateAct array to the new closure decoder','Shape'),
        ('new-act-as-historical','supply the new eight-field closure array to the historical CandidateAct decoder','Shape'),
        ('closure-extra-removal','append a removal member','Shape'),
        ('closure-extra-D','append a dependency list member','Shape'),
        ('closure-old-header','replace V with canonical major-two V','Header:Edition'),
        ('closure-old-material','replace material with canonical v2 material','Material:Edition'),
        ('closure-seal','replace seal bytes with expected context fixed','Seal'),
        ('closure-approval','replace approval bytes with expected context fixed','Approval'),
        ('closure-epoch','change epoch with expected context fixed','Epoch'),
        ('closure-position','change position with expected context fixed','Position'),
        ('closure-time','change time with expected context fixed','Time'),
        ('proof-edition','replace proof edition 2 with 1','Edition'),
        ('proof-extra','append a ninth field','Shape'),
        ('proof-digest','shorten P by one byte','Digest'),
        ('proof-blinding','shorten S_D by one byte','Blinding'),
        ('proof-count','supply 1025 distinct ordered identifiers','DependenciesBound'),
        ('proof-order','reverse a two-member list','Dependencies'),
        ('proof-duplicate','repeat one identifier','Dependencies'),
        ('proof-id','replace I with another valid I, anchor fixed','AnchorIdentity'),
        ('proof-epoch','change epoch, anchor fixed','AnchorEpoch'),
        ('proof-position','change position, anchor fixed','AnchorPosition'),
        ('proof-proposal','change P, anchor fixed','AnchorProposal'),
        ('proof-commitment','change C_D, anchor fixed','AnchorCommitment'),
        ('proof-opening','change S_D while all anchor fields remain','OpeningMismatch'),
        ('proof-subset','drop one member from nonempty D, anchor fixed','OpeningMismatch'),
        ('proof-empty-substitution','replace nonempty D with [], anchor fixed','OpeningMismatch'),
    )]


def refusal_vectors():
    """Independently frame exact operands for the selected C6 order sites."""
    source = vectors()[0]
    by_case = {row['case']: row for row in source['rows']}
    rows = []

    def act_fields(row):
        return [2, bytes.fromhex(row['header']), bytes.fromhex(row['material']),
                bytes.fromhex(row['seal']), bytes.fromhex(row['approval']),
                row['epoch'], row['position'], row['logical_time']]

    def proof_fields(row):
        return [2, row['anchor']['identity'], row['epoch'], row['position'],
                bytes.fromhex(row['p']), bytes.fromhex(row['cd']),
                bytes.fromhex(row['sd']), row['dependencies']]

    def add(name, site, expected, fields=None, case=3, raw=None):
        encoded = raw if raw is not None else canonical(fields)
        operand = dict(construction={'zero_bytes': len(encoded)}) if len(encoded) > 100_000 and not any(encoded) else dict(input=encoded.hex())
        rows.append(dict(id=name, site=site, base_case=case, expected=expected, **operand))

    a = by_case[3]
    b = by_case[0]
    c = by_case[7]
    af = act_fields(a)
    pf = proof_fields(a)
    altered = lambda source, index, value: source[:index] + [value] + source[index+1:]
    add('closure-edition', 'act', 'Edition', altered(af, 0, 1))
    add('closure-proof-as-act', 'act', 'Shape', pf)
    add('proof-act-as-proof', 'proof', 'Shape', af)
    # The admitted descriptor text is frozen; this operand itself is synthetic ten-zero input.
    add('historical-act-as-new', 'act', 'Shape', [0]*10)
    add('new-act-as-historical', 'historical', 'Shape', af)
    add('closure-extra-removal', 'act', 'Shape', af+[None])
    add('closure-extra-D', 'act', 'Shape', af+[[]])
    old_header = af[1].replace(bytes.fromhex('83030000'), bytes.fromhex('83020000'), 1)
    assert old_header != af[1]
    add('closure-old-header', 'act', 'Header:Edition', altered(af, 1, old_header))
    old_material = canonical(['pn-act-authentication/author-token-bip340/v2',
                              bytes.fromhex(a['run']), bytes([9])*32, a['host'], bytes([10])*32])
    add('closure-old-material', 'act', 'Material:Edition', altered(af, 2, old_material))
    for name, index, expected in [('seal', 3, 'Seal'), ('approval', 4, 'Approval')]:
        add('closure-'+name, 'act', expected, altered(af, index, bytes([88])*64))
    for name, index, expected in [('epoch', 5, 'Epoch'), ('position', 6, 'Position'), ('time', 7, 'Time')]:
        add('closure-'+name, 'act', expected, altered(af, index, af[index]+1))
    add('proof-edition', 'proof', 'Edition', altered(pf, 0, 1))
    add('proof-extra', 'proof', 'Shape', pf+[None])
    add('proof-digest', 'proof', 'Digest', altered(pf, 4, pf[4][:-1]))
    add('proof-blinding', 'proof', 'Blinding', altered(pf, 6, pf[6][:-1]))
    more = proof_fields(c)
    more[7] = more[7] + [['act', more[1][1], 2**64-1, 'Registration']]
    add('proof-count', 'proof', 'DependenciesBound', more, case=7)
    add('proof-order', 'proof', 'Dependencies', altered(pf, 7, list(reversed(pf[7]))))
    add('proof-duplicate', 'proof', 'Dependencies', altered(pf, 7, [pf[7][0]]*2))
    add('proof-id', 'proof', 'AnchorIdentity', altered(pf, 1, b['anchor']['identity']))
    for name, index, value, expected in [
        ('epoch', 2, pf[2]+1, 'AnchorEpoch'),
        ('position', 3, pf[3]+1, 'AnchorPosition'),
        ('proposal', 4, bytes([81])*32, 'AnchorProposal'),
        ('commitment', 5, bytes([82])*32, 'AnchorCommitment'),
        ('opening', 6, bytes([83])*48, 'OpeningMismatch'),
    ]:
        add('proof-'+name, 'proof', expected, altered(pf, index, value))
    add('proof-subset', 'proof', 'OpeningMismatch', altered(pf, 7, pf[7][:1]))
    add('proof-empty-substitution', 'proof', 'OpeningMismatch', altered(pf, 7, []))

    # The additions are stage and adjacent-overlap witnesses, including the
    # independent canonical and typed/shape boundaries.
    add('closure-bound-over', 'act', 'Bound', raw=b'\0'*(2_097_153))
    add('closure-trailing', 'act', 'Canonical', raw=canonical(af)+b'\0')
    add('closure-truncated', 'act', 'Canonical', raw=canonical(af)[:-1])
    add('closure-nonpreferred', 'act', 'Canonical', raw=b'\x98\x08'+canonical(af)[1:])
    add('closure-indefinite', 'act', 'Canonical', raw=b'\x9f'+canonical(af)[1:]+b'\xff')
    for index, name in [(0,'edition-type'),(1,'header-type'),(2,'material-type'),
                        (3,'seal-type'),(4,'approval-type'),(5,'epoch-type'),
                        (6,'position-type'),(7,'time-type')]:
        add('closure-'+name, 'act', 'Shape', altered(af, index, None))
    for index, name in [(3,'seal-short'),(3,'seal-long'),(4,'approval-short'),(4,'approval-long')]:
        count = 63 if name.endswith('short') else 65
        add('closure-'+name, 'act', 'Shape', altered(af, index, bytes([87])*count))
    add('closure-edition-before-header', 'act', 'Edition', altered(altered(af, 0, 1), 1, old_header))
    add('closure-header-before-material', 'act', 'Header:Edition', altered(altered(af, 1, old_header), 2, old_material))
    add('closure-seal-before-approval', 'act', 'Seal', altered(altered(af, 3, bytes([90])*64), 4, bytes([91])*64))
    add('closure-approval-before-epoch', 'act', 'Approval', altered(altered(af, 4, bytes([91])*64), 5, af[5]+1))
    add('closure-epoch-before-position', 'act', 'Epoch', altered(altered(af, 5, af[5]+1), 6, af[6]+1))
    add('closure-position-before-time', 'act', 'Position', altered(altered(af, 6, af[6]+1), 7, af[7]+1))
    add('proof-bound-over', 'proof', 'Bound', raw=b'\0'*262_454)
    add('proof-trailing', 'proof', 'Canonical', raw=canonical(pf)+b'\0')
    add('proof-truncated', 'proof', 'Canonical', raw=canonical(pf)[:-1])
    add('proof-nonpreferred', 'proof', 'Canonical', raw=b'\x98\x08'+canonical(pf)[1:])
    add('proof-indefinite', 'proof', 'Canonical', raw=b'\x9f'+canonical(pf)[1:]+b'\xff')
    for index, name in [(0,'edition-type'),(1,'identity-type'),(2,'epoch-type'),
                        (3,'position-type'),(4,'proposal-type'),(5,'commitment-type'),
                        (6,'blinding-type'),(7,'dependencies-type')]:
        add('proof-'+name, 'proof', 'Shape', altered(pf, index, None))
    add('proof-edition-before-identity', 'proof', 'Edition', altered(altered(pf, 0, 1), 1, ['bad']))
    add('proof-invalid-identity', 'proof', 'Identity', altered(pf, 1, ['act','bad',3,'Opinion']))
    add('proof-both-digests', 'proof', 'Digest', altered(altered(pf, 4, b'\0'), 5, b'\0'))
    add('proof-long-commitment', 'proof', 'Digest', altered(pf, 5, b'\0'*33))
    add('proof-long-blinding', 'proof', 'Blinding', altered(pf, 6, b'\0'*49))
    add('proof-bad-member', 'proof', 'Identity', altered(pf, 7, [pf[7][0], ['act','bad',4,'Registration']]))
    add('proof-anchor-id-before-epoch', 'proof', 'AnchorIdentity', altered(altered(pf, 1, b['anchor']['identity']), 2, pf[2]+1))
    add('proof-anchor-epoch-before-position', 'proof', 'AnchorEpoch', altered(altered(pf, 2, pf[2]+1), 3, pf[3]+1))
    add('proof-anchor-position-before-proposal', 'proof', 'AnchorPosition', altered(altered(pf, 3, pf[3]+1), 4, bytes([81])*32))
    add('proof-anchor-proposal-before-commitment', 'proof', 'AnchorProposal', altered(altered(pf, 4, bytes([81])*32), 5, bytes([82])*32))

    maximum = boundaries()
    boundary_id = maximum['identity']
    for item in maximum['rows']:
        construction = item['construction']
        if 'author_fill' in construction:
            dependency_list = [['act', construction['author_fill']*construction['author_bytes'], 0, 'Registration']]
        else:
            dependency_list = [['act', boundary_id[1], n, 'Registration']
                               for n in range(construction['first_sequence'], construction['first_sequence']+construction['count'])]
        proof = [2, boundary_id, item['placement'], item['placement'],
                 bytes.fromhex(maximum['proposal']), bytes.fromhex(item['commitment']),
                 bytes.fromhex(maximum['blinding']), dependency_list]
        add(item['name'], 'proof-structural' if item['name'] == 'maximum-admissible' else 'proof',
            'Valid' if item['name'] == 'maximum-admissible' else item['result'], proof, case=7)

    # This private recipe guard receives synthetic fields, not a complete proof.
    # The descriptor is still independently framed and executed at its owning site.
    recipe = b'pn-act-profile/act-dependency/v0'
    for size, expected in ((2_097_152, 'Valid'), (2_097_153, 'Bound')):
        fill = size - len(recipe) - 1 - (1 + 1 + len('PN-dependency-v0') + 1 + 5)
        framed = canonical(['PN-dependency-v0', [bytes(fill)]])
        assert len(recipe) + 1 + len(framed) == size
        rows.append(dict(id=f'dependency-preimage-{size}', site='profile-guard', base_case=3,
                         expected=expected, construction=dict(zero_bytes=fill, preimage_bytes=size)))

    expected = {item['name'] for item in refusals()}
    assert expected == {row['id'] for row in rows if row['id'] in expected}
    assert len({row['id'] for row in rows}) == len(rows)
    assert {row['site'] for row in rows} == {'act', 'proof', 'historical', 'proof-structural', 'profile-guard'}
    return dict(source='Independent Python framing of carrier-golden operands', rows=rows)

if __name__ == '__main__':
    if len(sys.argv) == 3 and sys.argv[1] == '--derive-boundary':
        print(json.dumps(derive_boundary_goldens(sys.argv[2]), sort_keys=True, indent=2))
        raise SystemExit(0)
    if len(sys.argv) == 3 and sys.argv[1] == '--derive-goldens':
        print(json.dumps(vectors(sys.argv[2])[1], sort_keys=True, indent=2))
        raise SystemExit(0)
    expected = vectors()[0]
    if len(sys.argv) == 3 and sys.argv[1] == '--write':
        Path(sys.argv[2]).write_text(json.dumps(expected, indent=2)+'\n')
    elif len(sys.argv) == 3 and sys.argv[1] == '--write-refusals':
        Path(sys.argv[2]).write_text(json.dumps(refusal_vectors(), indent=2)+'\n')
    elif len(sys.argv) == 3 and sys.argv[1] == '--check-refusals':
        assert json.loads(Path(sys.argv[2]).read_text()) == refusal_vectors(), 'independent refusal operands differ'
    else:
        assert json.load(sys.stdin) == expected, 'independent closure component vectors differ'
