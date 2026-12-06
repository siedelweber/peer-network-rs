"""Independent fixed-fixture storage projections and restricted canonical CBOR reader."""
import copy
import json
from pathlib import Path

PAYLOAD='pn-host/storage-payload/v0'
DISCLOSURE='pn-host/recognition-disclosure/v0'

# Ordinary-mode pn-hash leaf results over independently framed fixture inputs.
# This table is authored evidence; the independent encoder below never hashes.
GOLDENS = {
    'disclosure': '33f3f62339853915a8d97fa67f0fb9baa7ecd9b7698d00945ebcebf02697510d',
    'constants': '7a7a5126fc2d2746c38b1712ccb9083c3c1221cdd0721adb7ca8d56cde89ce0e',
    'rule': 'b37e18e94dc97633e9a6d2de778f7e1f6a1c979ad7fcf90d8cf8217d78b8394c',
    'marker-policy': '95b3b44ccf712c08d2b44a8a047b80c55f68c52034472bcb71f3d86fea1f12ce',
    'lineage': '25c6b6b61d8922572a9a7a6887f37ffe1b81718a4cdfce7922a9a5bce3c2d2b5',
    'burn-publication': '9ce5e5532383145b4f7bd7cf684d36c5b3d216a7237fa093648ebf510a02200a',
    'unsettled-recognition': '38b90a19ba8b4d64159eabac43c94e93d82d8e98f32d4b84f3c0ac06a2f5acc1',
    'constants-ridge': '74b510d2d9c830fd701244a0c31737a8ab92523ed24fef8a509ded33fc03ce05',
    'commitment-policy': '5451ae39e664944c0fd2cb702e6d820c91bb9d6881d0501e3beeccf3d40f79ce',
    'commitment-lineage': '55abdc09467510419a8cf6992768c7fa1b4780791bd34c4c1c596fdfc301b172',
    'whole-prefix-lineage': 'c8b8179526cdbceae4bb71e0a498ca86411f477aa833427290109ce802afb45a',
    'refused-disclosure': '6f617ff184ff2bb37ece61cc5b70ba273b5f2e377ecc4fc537ff6338506066fe',
    'refused-recognition': '2e4af56917caab6fabbfb1948f43e7b3358055933cf2b0ff914c3be9ac4c7d56',
    'cause-spellings': 'a29d1d415394a4a42d93bb5b57e5485ae9c4e367e45379ee59d59493103ede0d',
}

def canonical(value):
    def head(major,n):
        if n<24:return bytes([major*32+n])
        for size,extra in ((1,24),(2,25),(4,26),(8,27)):
            if n < 1<<(8*size):return bytes([major*32+extra])+n.to_bytes(size,'big')
        raise ValueError('integer outside fixture profile')
    if value is None:return b'\xf6'
    if isinstance(value,bool):return b'\xf5' if value else b'\xf4'
    if isinstance(value,int):return head(0,value)
    if isinstance(value,bytes):return head(2,len(value))+value
    if isinstance(value,str):
        data=value.encode();return head(3,len(data))+data
    if isinstance(value,list):return head(4,len(value))+b''.join(map(canonical,value))
    raise ValueError('value outside fixture profile')

def commitment(recipe, value, case):
    preimage = recipe.encode() + b'\0' + canonical(value)
    assert preimage.startswith(recipe.encode() + b'\0')
    return bytes.fromhex(GOLDENS[case])

def vectors():
    # Fixed fixture: generator word 19, one r0 destruction and markers m0/m1.
    amount=['4','burn'];address='address-5'
    record=['r0','d0',address,amount,b'd0:address-5:4:burn']
    policy=['policy','1','sequence',0,1,'m0',True,'any party submits public evidence',
            'one candidate per index; no liveness guarantee','complete-list','unique-per-index','fixture-public-v1',7]
    publication=['opaque-fixture','edition-1','settled-boundary',2,[address],[[address,amount]],
                 [['0','burn'],True,'external acquisition starts at opening'],
                 ['1/4','fixture-unit','burn','fixture-terms'],
                 ['edition-1','settled-boundary',6,'fixture assumption, not chain evidence',
                  'public fixture proof profile',[],['absent','fixture rules grant no operational accrual']]]
    markers=[['m0','history','policy','1','sequence',0,0,None,[],['complete-list',[]],[]],
             ['m1','history','policy','1','sequence',1,10,0,['r0'],['complete-list',['r0']],None]]
    disclosure=['history',[record],markers,policy,publication]
    output=[['history','policy','1','fixture-public-v1','edition-1','settled-boundary'],
            [[markers[0],[],[]],[markers[1],['r0'],[record]]],None,'unsettled']
    constants=[['numeric','constants',1],'rational-3/37',['nu','2','burn'],'formula','controller-1',
               [['literal','margin','2','2']],[],['finite'],'exact-or-indecisive','fixture','internal',
               ['expression','structural-floor','3/37','case:epoch:safety-wall-floor-rational-floor']]
    bodies=[('constants',constants),('rule','public-rule-v1'),('marker-policy',[policy,publication]),
            ('lineage',disclosure),('burn-publication',publication),
            ('unsettled-recognition',[DISCLOSURE,commitment(DISCLOSURE,disclosure,'disclosure'),disclosure,output])]
    rows=[]
    for family,body in bodies:
        value=[PAYLOAD,family,body]
        rows.append(dict(family=family,recipe=PAYLOAD,canonical_bytes=list(canonical(value)),digest=commitment(PAYLOAD,value,family).hex()))
    rows.append(dict(family='disclosure',recipe=DISCLOSURE,canonical_bytes=list(canonical(disclosure)),digest=commitment(DISCLOSURE,disclosure,'disclosure').hex()))
    def add(name,family,body):
        value=[PAYLOAD,family,body]
        rows.append(dict(family=name,recipe=PAYLOAD,canonical_bytes=list(canonical(value)),digest=commitment(PAYLOAD,value,name).hex()))
    ridge=copy.deepcopy(constants)
    ridge[0][2]=2;ridge[1]='ridge-image';ridge[4]='controller-2'
    ridge[-1]=['expression','structural-floor','p_ridge/(1-p_ridge); p_ridge is the defining ridge real','case:epoch:safety-wall-floor-ridge-floor']
    add('constants-ridge','constants',ridge)
    committed=copy.deepcopy(disclosure)
    committed[3][9]='public-commitment';committed[3][10]='first-valid'
    committed[4][-1][-1]=['bound',amount,'public operator bound proof']
    for marker in committed[2]:
        members=marker[9][1];proof=('set:'+'|'.join(members)).encode()
        marker[9]=['commitment',proof,[[members,proof]]]
    add('commitment-policy','marker-policy',[committed[3],committed[4]])
    add('commitment-lineage','lineage',committed)
    prefix=copy.deepcopy(disclosure);prefix[3][9]='whole-prefix';prefix[3][10]='first-valid'
    for marker in prefix[2]:marker[9]=['whole-prefix']
    add('whole-prefix-lineage','lineage',prefix)
    refused=copy.deepcopy(disclosure)
    competitor=copy.deepcopy(markers[1]);competitor[0]='competitor';competitor[6]=11
    refused[2].append(competitor)
    refused_output=[output[0],[output[1][0]],[markers[1],'succession',[markers[1],competitor]],'unsettled']
    refused_bytes = canonical(refused)
    refused_digest = commitment(DISCLOSURE,refused,'refused-disclosure')
    add('refused-recognition','unsettled-recognition',[DISCLOSURE,refused_digest,refused,refused_output])
    rows[-1]['inner_disclosure'] = dict(recipe=DISCLOSURE,canonical_bytes=list(refused_bytes),digest=refused_digest.hex())
    causes=['policy-selection','policy-binding','deployment-binding','policy-digest','unsupported-policy-recipe','publication','evidence-binding','sample-coverage','units','bootstrap','policy','buffer','verifier','record-identity','history-policy','history-position','initial','succession','missing-lineage','regressed-lineage','encoding','missing-opening','ambiguous-opening','invalid-opening','regressed-acceptance','out-of-lineage','invalid-member','inconsistent-alias']
    # Component table pins every spelling using the existing payload domain; it is not an admitted family.
    add('cause-spellings','component-table',causes)
    return rows

def check(path):
    expected=vectors()
    if json.loads(Path(path).read_text())!=expected:
        raise ValueError('storage projection vector differs from independent fixed-fixture encoding')
    return {row['digest'] for row in expected}

if __name__=='__main__':
    import argparse
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--write',action='store_true')
    args=parser.parse_args()
    target=Path('packages/host/src/storage/vectors.json')
    if args.write:target.write_text(json.dumps(vectors(),indent=2)+'\n')
    check(target)
    print(f'STORAGE-VECTORS checked={len(vectors())}')
