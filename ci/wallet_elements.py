"""Own bounded genesis and signed-fixture Elements services; producer authority never enters pn-wallet."""
import argparse
import base64
from contextlib import contextmanager
from decimal import Decimal
import hashlib
import hmac
import http.client
import json
import os
import re
from pathlib import Path
import secrets
import shutil
import signal
import socket
import subprocess
import struct
import sys
import time
import tomllib
import traceback

PROFILE = Path('packages/wallet/provisioning.json')
SOURCE_PROFILE = Path('docs/inputs/devnet-profile.toml')


def checked_source(profile):
    source = tomllib.loads(SOURCE_PROFILE.read_text())['rows'][0]
    if not isinstance(source.get('release_branch'), str) or not source['release_branch']:
        raise RuntimeError('Elements source declaration lacks release branch')
    if not isinstance(source.get('source_commit'), str) or not re.fullmatch(r'[0-9a-f]{40}', source['source_commit']):
        raise RuntimeError('Elements source declaration has invalid commit')
    if source['observed_banner'] != profile['binary']:
        raise RuntimeError('Elements source declaration differs from provisioning banner')
    digest = hashlib.sha256(binary().read_bytes()).hexdigest()
    return source, digest


def source_receipt(profile):
    source, digest = checked_source(profile)
    return (f"banner={profile['binary']} declared_branch={source['release_branch']} "
            f"declared_commit={source['source_commit']} binary_sha256={digest}")
# Event containment under rule:devperf:comparison, not a service latency claim.
HANG_SECONDS = 600


def binary():
    # The node layout is the caller's declaration, never a committed path.
    value = os.environ.get('PN_ELEMENTS_BIN')
    if not value:
        raise RuntimeError('PN_ELEMENTS_BIN must name the Elements binary directory')
    return Path(value)/'elementsd'


@contextmanager
def allocation_lock():
    # Same kernel-owned mutex as every PostgreSQL gate allocator; reservation
    # remains serialized until the daemon owns the TCP socket.
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as lock:
        deadline = time.monotonic() + HANG_SECONDS
        while True:
            try:
                lock.bind('\0pn-host-postgresql-ports-' + str(os.getuid()))
                break
            except OSError as error:
                if error.errno != 98:
                    raise RuntimeError('Elements gate port allocation failed') from None
                if time.monotonic() >= deadline:
                    raise TimeoutError('HANG awaiting Elements allocation lock; last state=occupied') from None
                time.sleep(0.05)
        yield


# Disjoint from the PostgreSQL allocator, so neither
# service's lingering connections consume the other's ports.
from host_postgresql import ELEMENTS_PORTS, check_ports
PORTS = ELEMENTS_PORTS


def free(port):
    """No live listener holds the port. The daemon binds with SO_REUSEADDR, so the probe does too:
    connections the daemon closed first linger in TIME_WAIT for a minute and must not count as taken."""
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            probe.bind(('127.0.0.1', port))
        except OSError:
            return False
    return True


@contextmanager
def port_selection(ports=PORTS, exclude=()):
    if ports is PORTS:
        check_ports(PORTS)
    with allocation_lock():
        # A random starting offset spreads allocators that share no mutex,
        # which would otherwise all probe the lowest free port together.
        ports = list(ports)
        offset = secrets.randbelow(len(ports)) if ports else 0
        for port in ports[offset:] + ports[:offset]:
            if port not in exclude and free(port):
                yield port
                return
        raise RuntimeError('Elements gate port range exhausted')


def port_taken(root):
    """The daemon could not bind its RPC port: another account's process took it after the probe."""
    log = root/'elementsregtest'/'debug.log'
    return log.exists() and b'Unable to bind any endpoint for RPC server' in log.read_bytes()


def installed_version(root):
    # Even a version query writes a settings file into the data directory;
    # the default one is shared by every fixture of this account, and
    # concurrent queries race on its rename, so confine it to this fixture.
    result = subprocess.run([binary(), '-datadir=' + str(root), '-version'], capture_output=True, text=True, check=True)
    return result.stdout.splitlines()[0]


def daemon_wait(root, log):
    """Await daemon startup under rule:devperf:comparison hang containment."""
    try:
        return subprocess.run([binary(), '-datadir='+str(root), '-daemonwait'], stdout=log, stderr=log, timeout=HANG_SECONDS)
    except subprocess.TimeoutExpired:
        raise TimeoutError('HANG awaiting Elements startup; last state=daemonwait-pending; private fixture log retained') from None


RPC_TIMEOUT = HANG_SECONDS
RPC_SLOW_MEASUREMENT_SECONDS = 10
# Every socket operation waits for its event under hang containment; none retries.
RPC_ADMIN_TIMEOUT = HANG_SECONDS
ADMIN_METHODS = frozenset(('createwallet', 'importprivkey'))
# Each sequential fixture address request can replenish this small reserve.
# Pre-generating the default legacy wallet pool does no useful fixture work.
PRODUCER_KEYPOOL = 16
RPC_DIAGNOSTIC_CHARS = 512
WALLET_SYNC_TIMEOUT = HANG_SECONDS


def diagnostic_text(value):
    """Bound and quote daemon text so a refusal cannot forge another log line."""
    return json.dumps(str(value)[:RPC_DIAGNOSTIC_CHARS], ensure_ascii=True)


def wallet_progress(config, wallet=None):
    """Read public heights without recursively diagnosing a failed diagnostic."""
    result = {}
    for name, method in [('wallet', 'getwalletinfo'), ('chain', 'getblockchaininfo')]:
        try:
            info = rpc(config, method, wallet=wallet if name == 'wallet' else None, diagnose=False)
            result[name] = info['lastprocessedblock']['height'] if name == 'wallet' else info['blocks']
        except Exception as error:
            result[name] = 'unavailable: '+str(error)[:RPC_DIAGNOSTIC_CHARS]
    return result


def retain_failure(config):
    """Keep original local diagnostics outside the series archive's public log patterns."""
    if not config.get('rpc_log'):
        return 'unavailable: fixture log path absent'
    root = Path(config['rpc_log']).parent
    target = Path('.lane')/('private-elements-failure-'+root.name+'.log')
    try:
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(root/'elementsregtest'/'debug.log', target)
        return str(target)
    except OSError as error:
        return 'unavailable: errno='+str(error.errno)


def wait_wallet(config, wallet='producer'):
    """Drain validation callbacks once, then require the wallet's reported chain height.

    This is a dependency barrier, not a retry of a refused spend. The daemon's
    hidden RPC must advertise itself; no assumed delay substitutes for it.
    """
    method = 'syncwithvalidationinterfacequeue'
    if not config.get('_wallet_sync_help'):
        help_text = rpc(config, 'help', [method])
        if not isinstance(help_text, str) or method not in help_text:
            raise RuntimeError('Elements wallet synchronization RPC help unavailable')
        config['_wallet_sync_help'] = True
    failure = None
    try:
        rpc(config, method)
    except Exception as error:
        failure = error
    if isinstance(failure, TimeoutError):
        raise TimeoutError('HANG awaiting Elements validation-queue barrier; last state=callback-drain-pending') from failure
    progress = wallet_progress(config, wallet)
    line = ('WALLET-SYNC condition=wallet-processed-height-equals-chain-height '
            f'wallet_height={diagnostic_text(progress["wallet"])} chain_height={diagnostic_text(progress["chain"])} '
            f'queue_socket_bound_s={WALLET_SYNC_TIMEOUT}')
    print(line, file=sys.stderr, flush=True)
    if failure is not None or not isinstance(progress['wallet'], int) or progress['wallet'] != progress['chain']:
        raise RuntimeError('Elements wallet synchronization refused: '+line+
                           (' cause='+diagnostic_text(failure) if failure is not None else '')) from failure


def rpc(config, method, params=None, credential=None, refusal=False, detail=False, wallet=None, diagnose=True):
    administrative = method in ADMIN_METHODS
    timeout = RPC_ADMIN_TIMEOUT if administrative else RPC_TIMEOUT
    if method == 'syncwithvalidationinterfacequeue':
        timeout = WALLET_SYNC_TIMEOUT
    connection = http.client.HTTPConnection('127.0.0.1', config['port'], timeout=timeout)
    credential = credential if credential is not None else config['producer']
    started = time.monotonic()
    outcome = 'error'
    try:
        connection.request('POST', '/wallet/'+wallet if wallet else '/', json.dumps(dict(jsonrpc='2.0', id=1, method=method, params=params or [])), {
            'Authorization': 'Basic ' + base64.b64encode(credential.encode()).decode(),
            'Connection': 'close', 'Content-Type': 'application/json'})
        response = connection.getresponse()
        body = response.read(8_001_025)
        if response.status not in (200, 400, 404, 500) or len(body) > 8_001_024:
            raise RuntimeError('Elements harness exchange refused')
        value = json.loads(body)
        if value.get('jsonrpc') != '2.0' or value.get('id') != 1:
            raise RuntimeError('Elements harness RPC refused')
        if refusal:
            if not isinstance(value.get('error', {}).get('code'), int):
                raise RuntimeError('Elements expected refusal absent')
            # The node's own public verdict text, when a witness names its reason.
            outcome = 'expected-refusal'
            return dict(code=value['error']['code'], message=value['error'].get('message')) if detail else value['error']['code']
        if 'error' in value:
            error = value['error']
            code = error.get('code') if isinstance(error, dict) else None
            message = error.get('message') if isinstance(error, dict) else error
            if config.get('rpc_log'):
                message = str(message).replace(str(Path(config['rpc_log']).parent), '[fixture-data]')
            reason = ('Elements harness RPC refused: '+method+
                      ' code='+diagnostic_text(code)+' message='+diagnostic_text(message))
            if diagnose:
                progress = wallet_progress(config, wallet)
                reason += (' wallet_height='+diagnostic_text(progress['wallet'])+
                           ' chain_height='+diagnostic_text(progress['chain'])+
                           ' daemon_log='+diagnostic_text(retain_failure(config)))
                print('WALLET-RPC-REFUSED '+reason, file=sys.stderr, flush=True)
            raise RuntimeError(reason)
        outcome = 'success'
        return value['result']
    except TimeoutError:
        # The bound applies to each socket operation, so a timeout names the
        # public method it stalled and the exchange's elapsed time against it.
        outcome = 'timeout'
        raise TimeoutError(f'HANG awaiting Elements RPC method={method} last_state=exchange-incomplete containment_s={timeout} wall_s={time.monotonic() - started:.3f}') from None
    finally:
        connection.close()
        if administrative:
            elapsed = time.monotonic() - started
            line = (f'WALLET-RPC class=administrative method={method} outcome={outcome} '
                    f'wall_s={elapsed:.6f} socket_bound_s={timeout}')
            print(line, file=sys.stderr, flush=True)
            if config.get('rpc_log'):
                case = config.get('case', os.environ.get('PN_GATE_CASE', 'wallet-elements-start'))
                source = os.environ.get('PN_GATE_SOURCE', 'standalone')
                with Path(config['rpc_log']).open('a') as stream:
                    stream.write(line+f' commit={source} case={case} node_load='+json.dumps(list(os.getloadavg()))+'\n')
                    if outcome == 'success' and elapsed > RPC_SLOW_MEASUREMENT_SECONDS:
                        from flake_ledger import Session
                        row = Session(source).record('slow-success', case, 'administrative call exceeded slow-success measurement threshold',
                            method=method, outcome=outcome, duration_s=elapsed, measurement_threshold_s=RPC_SLOW_MEASUREMENT_SECONDS,
                            administrative_bound_s=timeout, finding='recurrence')
                        stream.write('FLAKE-LEDGER '+json.dumps(row, sort_keys=True)+'\n')



def write_private(path, value):
    path.write_text(json.dumps(value))
    path.chmod(0o600)


def stop(root):
    pidfile = root/'elementsregtest'/'elementsd.pid'
    if not pidfile.exists():
        return
    pid = int(pidfile.read_text())
    try:
        config = json.loads((root/'producer.json').read_text())
        rpc(config, 'stop')
    except Exception:
        os.kill(pid, signal.SIGTERM)
    deadline = time.monotonic() + HANG_SECONDS
    while pidfile.exists() and time.monotonic() < deadline:
        time.sleep(0.05)
    if pidfile.exists():
        os.kill(pid, signal.SIGKILL)
        raise RuntimeError('HANG awaiting Elements shutdown; last state=pid-file-present; forced shutdown sent')


def start(root):
    if (root/'elementsregtest'/'elementsd.pid').exists():
        raise RuntimeError('Elements fixture already running')
    if root.exists():
        shutil.rmtree(root)
    root.mkdir(mode=0o700, parents=True)
    profile = json.loads(PROFILE.read_text())
    if installed_version(root) != profile['binary']:
        raise RuntimeError('Elements binary differs from provisioning declaration')
    checked_source(profile)
    password, salt = secrets.token_hex(32), secrets.token_hex(16)
    producer = '__fixture_producer__:' + password
    auth = '__fixture_producer__:' + salt + '$' + hmac.new(salt.encode(), password.encode(), hashlib.sha256).hexdigest()
    # Allocators under other accounts do not share this account's lock, so a
    # probed port can still be taken before the daemon binds it; try another.
    tried = []
    while True:
        with port_selection(exclude=tried) as port:
            config = dict(port=port, producer=producer, rpc_log=str(root/'wallet-rpc.log'),
                          case=os.environ.get('PN_GATE_CASE', 'wallet-elements-start'))
            write_private(root/'producer.json', config)
            lines = ['chain=' + profile['chain'], 'server=1', 'rpcauth=' + auth, 'rpcwhitelistdefault=0',
                     'signblockscript=' + bytes(profile['challenge']).hex(), 'rpccookiefile=' + str(root/'cookie'),
                     'keypool=' + str(PRODUCER_KEYPOOL)]
            lines += [name+'='+value for name, value in profile['parameters'].items()]
            lines += ['[elementsregtest]', 'rpcport='+str(port), 'rpcbind=127.0.0.1', 'rpcallowip=127.0.0.1']
            (root/'elements.conf').write_text('\n'.join(lines)+'\n')
            (root/'elements.conf').chmod(0o600)
            (root/'elementsregtest'/'debug.log').unlink(missing_ok=True)
            with (root/'private.log').open('wb') as log:
                result = daemon_wait(root, log)
            if not result.returncode:
                break
            if not port_taken(root):
                raise RuntimeError('Elements startup failed; private fixture log retained')
        tried.append(port)
        if len(tried) == 5:
            raise RuntimeError('Elements RPC port was taken at launch five times')
    info = rpc(config, 'getblockchaininfo')
    if info['chain'] != profile['chain'] or info['blocks'] != 0:
        raise RuntimeError('Elements startup chain differs')
    challenge = bytes(profile['challenge'])
    if len(challenge) != 35 or challenge[0] != 33 or challenge[-1] != 172:
        raise RuntimeError('Elements challenge is not the declared nontrivial P2PK script')
    if info['current_signblock_hex'] != '0020'+hashlib.sha256(challenge).hexdigest():
        raise RuntimeError('Elements active signing challenge differs')
    cookie = (root/'cookie').read_bytes()
    if len(cookie) != 75 or cookie[:11] != b'__cookie__:' or any(byte not in b'0123456789abcdef' for byte in cookie[11:]):
        raise RuntimeError('Elements cookie grammar differs')
    if cookie.decode() == producer:
        raise RuntimeError('Elements producer credential is not separate')
    for name, content in [('wrong-cookie',b'__cookie__:'+b'0'*64),('partial-cookie',b'partial'),('acl-cookie',cookie)]:
        (root/name).write_bytes(content)
        (root/name).chmod(0o600)
    (root/'acl-parent').mkdir(mode=0o700)
    (root/'acl-parent'/'cookie').write_bytes(cookie)
    (root/'acl-parent'/'cookie').chmod(0o600)
    def acl(owner, named, mask, other=0):
        return struct.pack('<I',2)+b''.join(struct.pack('<HHI',tag,permissions,uid) for tag,permissions,uid in [
            (1,owner,0xffffffff),(2,named,os.getuid()+1),(4,0,0xffffffff),(16,mask,0xffffffff),(32,other,0xffffffff)])
    os.setxattr(root/'acl-cookie','system.posix_acl_access',acl(6,4,4))
    os.setxattr(root/'acl-parent','system.posix_acl_access',acl(7,3,3))
    genesis = rpc(config, 'getblockhash', [0])
    header = rpc(config, 'getblockheader', [genesis, False])
    block = rpc(config, 'getblock', [genesis, 0])
    # Both independent credentials reach the same public genesis. Only the
    # separate producer route can select arbitrary harness RPC methods.
    if rpc(config, 'getblockhash', [0], cookie.decode()) != genesis:
        raise RuntimeError('Elements reader credential cannot reach genesis')
    declaration = dict(profile, genesis=list(bytes.fromhex(genesis)), header=list(bytes.fromhex(header)))
    write_private(root/'reader.json', dict(endpoint='127.0.0.1', port=port, cookie='cookie', uid=os.getuid()))
    (root/'provisioning.json').write_text(json.dumps(declaration))
    (root/'genesis-block.hex').write_text(block)
    (root/'credential-separation.json').write_text(json.dumps(dict(separate=True, producer_cookie=False, reader_cookie=True, chain=info['chain'])))
    print('WALLET-ELEMENTS ' + source_receipt(profile) + ' scope=genesis signed-fixtures=separate-route credentials=separate')


def signed(root):
    start(root)
    config = json.loads((root/'producer.json').read_text())
    profile = json.loads(PROFILE.read_text())
    challenge = bytes(profile['challenge']).hex()
    rpc(config, 'createwallet', ['producer', False, False, '', False, False])
    # The fixture challenge key is the secp256k1 generator, private scalar
    # one, which is publicly known: these blocks witness the node's signature
    # validation, not who produced them. No operator key is read, copied or
    # exposed to pn-wallet; the node signs blocks and transactions.
    payload = bytes([239]) + bytes(31) + bytes([1, 1])
    number = int.from_bytes(payload + hashlib.sha256(hashlib.sha256(payload).digest()).digest()[:4], 'big')
    alphabet = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz'
    key = ''
    while number:
        number, remainder = divmod(number, 58)
        key = alphabet[remainder] + key
    rpc(config, 'importprivkey', [key, 'fixture', True])
    if rpc(config, 'getwalletinfo')['descriptors']:
        raise RuntimeError('Elements producer is not a legacy wallet')
    blocks = []
    def mine():
        proposed = rpc(config, 'getnewblockhex')
        signatures = rpc(config, 'signblock', [proposed, challenge])
        combined = rpc(config, 'combineblocksigs', [proposed, signatures, challenge])
        if not combined['complete'] or rpc(config, 'submitblock', [combined['hex']]) is not None:
            raise RuntimeError('Elements signed fixture refused')
        locator = rpc(config, 'getbestblockhash')
        wait_wallet(config)
        blocks.append(locator)
        (root/('block-'+str(len(blocks))+'.hex')).write_text(rpc(config, 'getblock', [locator, 0]))
        return locator
    proposed = rpc(config, 'getnewblockhex')
    signatures = rpc(config, 'signblock', [proposed, challenge])
    combined = rpc(config, 'combineblocksigs', [proposed, signatures, challenge])
    if not combined['complete']:
        raise RuntimeError('Elements challenge cannot be signed')
    encoded = bytes.fromhex(combined['hex'])
    signature = bytes.fromhex(signatures[0]['sig'])
    offset = encoded.index(signature)
    invalid = bytearray(encoded)
    invalid[offset + 10] ^= 1
    invalid_signature = rpc(config, 'submitblock', [invalid.hex()])
    # Dynafed full current parameters: replace the declared P2WSH program
    # with OP_TRUE. This is submitted to the same nontrivial deployed chain.
    if encoded[76:78] != bytes([2, 34]):
        raise RuntimeError('Elements fixture header shape differs')
    witness_start = offset - 2
    witness_end = offset + len(signature) + 1 + len(bytes.fromhex(challenge))
    if encoded[witness_start:offset] != bytes([2, len(signature)]):
        raise RuntimeError('Elements fixture signature stack differs')
    trivial = (encoded[:78] + bytes([0, 32]) + hashlib.sha256(bytes([81])).digest()
               + encoded[112:witness_start] + bytes([1, 1, 81]) + encoded[witness_end:])
    trivial_challenge = rpc(config, 'submitblock', [trivial.hex()])
    if invalid_signature != 'block-proof-invalid' or trivial_challenge != 'invalid-dyna-fed':
        raise RuntimeError('Elements signature/challenge negative witness differs')
    fee_asset = rpc(config, 'getsidechaininfo')['pegged_asset']
    genesis = rpc(config, 'getblockhash', [0])
    genesis_json = rpc(config, 'getblock', [genesis, 2])
    # Genesis OP_TRUE coins are fee funding, not exclusively controlled stock.
    # A distinct issuance has no token output and is never the pegged asset.
    stock = tomllib.loads(Path('docs/inputs/devnet-profile.toml').read_text())['rows'][0]['initial_units']
    if stock <= 0 or stock % 100_000_000:
        raise RuntimeError('Elements fixture stock must be a positive whole-token quantity')
    coins = rpc(config, 'listunspent')
    funding = [coin for coin in coins if coin['asset'] == fee_asset and coin['scriptPubKey'] == '51']
    if len(coins) != 1 or len(funding) != 1:
        raise RuntimeError('Elements genesis funding is not one anyone-can-spend output')
    def address(label):
        created = rpc(config, 'getnewaddress', [label, 'bech32'])
        return rpc(config, 'getaddressinfo', [created])['unconfidential']
    fee = Decimal('0.0001')
    def spend(coin, label):
        return rpc(config, 'createrawtransaction', [[dict(txid=coin['txid'], vout=coin['vout'])],
                   [{address(label): str(Decimal(str(coin['amount'])) - fee)}, {'fee': str(fee)}]])
    def send(raw, role):
        signed = rpc(config, 'signrawtransactionwithwallet', [raw])
        if not signed['complete']:
            raise RuntimeError('Elements '+role+' transaction is not signed')
        return rpc(config, 'sendrawtransaction', [signed['hex']])
    # The node refuses an issuance whose entropy input is the genesis
    # anyone-can-spend output, so block 1 first moves that whole output to
    # a producer-owned reserve; the issuance then spends the reserve.
    reserve = send(spend(funding[0], 'fee-reserve'), 'reserve')
    mine()
    owned = [coin for coin in rpc(config, 'listunspent') if coin['txid'] == reserve]
    if len(owned) != 1 or owned[0]['asset'] != fee_asset:
        raise RuntimeError('Elements fee reserve is not one producer-owned output')
    raw = spend(owned[0], 'fee-reserve')
    stock_address = address('initial-stock')
    stock_owner = rpc(config, 'getaddressinfo', [stock_address])
    if not stock_owner['ismine']:
        raise RuntimeError('Elements fixture stock is not controlled by producer wallet')
    issuance = rpc(config, 'rawissueasset', [raw, [dict(asset_amount=stock // 100_000_000,
                 asset_address=stock_address, blind=False)]])[0]
    issuance['txid'] = send(issuance['hex'], 'initial stock')
    if issuance['asset'] == fee_asset:
        raise RuntimeError('Elements fixture asset aliases pegged fee asset')
    mine()
    address = rpc(config, 'getnewaddress', ['grant', 'bech32'])
    address_info = rpc(config, 'getaddressinfo', [address])
    grant = rpc(config, 'sendtoaddress', dict(address=address_info['unconfidential'], amount=10,
                                            assetlabel=issuance['asset'], fee_rate=1))
    mine()
    address = rpc(config, 'getnewaddress', ['transfer', 'bech32'])
    address_info = rpc(config, 'getaddressinfo', [address])
    transfer = rpc(config, 'sendtoaddress', dict(address=address_info['unconfidential'], amount=2,
                                               assetlabel=issuance['asset'], fee_rate=1))
    mine()
    destruction = rpc(config, 'destroyamount', [issuance['asset'], 1])
    mine()
    reissuance = rpc(config, 'reissueasset', [issuance['asset'], 1], refusal=True)
    peg = rpc(config, 'claimpegin', ['', '', '', 1], refusal=True)
    # The profile declares no parent chain, so the node refuses every peg-in
    # claim; this one carries a well-formed fabricated parent and proof.
    peg_address = rpc(config, 'getpeginaddress')
    parent, proof = fabricated_pegin(p2sh_script(peg_address['mainchain_address']))
    pegin = rpc(config, 'claimpegin', [parent, proof, peg_address['claim_script']], refusal=True, detail=True)
    parent_chain = rpc(config, 'getsidechaininfo')['parent_blockhash']
    # Any spender may still issue, but an issuance creates a distinct asset.
    other_asset = rpc(config, 'issueasset', [1, 0, False])['asset']
    transactions = dict(reserve=reserve, issuance=issuance['txid'], grant=grant, transfer=transfer,
                        destruction=destruction)
    for role, locator in transactions.items():
        (root/(role+'.hex')).write_text(rpc(config, 'getrawtransaction', [locator, False]))
    evidence = dict(blocks=blocks, transactions=transactions, asset=issuance['asset'], token=issuance['token'],
                    entropy=issuance['entropy'], fee_asset=fee_asset, initial_units=stock,
                    stock_script=stock_owner['scriptPubKey'], stock_owned=stock_owner['ismine'],
                    invalid_signature=invalid_signature, trivial_challenge=trivial_challenge,
                    reissuance_code=reissuance, malformed_peg_code=peg, pegin_refusal=pegin,
                    parent_blockhash=parent_chain, other_asset=other_asset,
                    genesis=genesis_json, producer_descriptors=False)
    (root/'signed.json').write_text(json.dumps(evidence))
    print('WALLET-ELEMENTS ' + source_receipt(profile) + ' scope=signed-fixtures blocks=5 credentials=separate')


def restart(root):
    profile = json.loads(PROFILE.read_text())
    if installed_version(root) != profile['binary']:
        raise RuntimeError('Elements binary differs from provisioning declaration')
    checked_source(profile)
    with allocation_lock():
        stop(root)
        with (root/'private.log').open('ab') as log:
            result = daemon_wait(root, log)
        if result.returncode:
            raise RuntimeError('Elements restart failed')


def study_auth(root, methods, intersection):
    """External test configurator: receive a protected pipe exit, retain only rpcauth."""
    credential = sys.stdin.buffer.read(1025)
    if len(credential) != len(b'capability:') + 64 or not credential.startswith(b'capability:'):
        raise RuntimeError('study credential grammar refused')
    password = credential[len(b'capability:'):]
    if any(byte not in b'0123456789abcdef' for byte in password):
        raise RuntimeError('study credential grammar refused')
    if not methods or any(not method.isalpha() for method in methods.split(',')):
        raise RuntimeError('study method declaration refused')
    salt = secrets.token_hex(16)
    verifier = hmac.new(salt.encode(), password, hashlib.sha256).hexdigest()
    path = root/'elements.conf'
    original = [line for line in path.read_text().splitlines()
                if not line.startswith(('rpcauth=capability:', 'rpcwhitelist=capability:', 'walletbroadcast='))
                and line != 'wallet=producer']
    settings = ['rpcauth=capability:'+salt+'$'+verifier, 'rpcwhitelist=capability:'+methods, 'walletbroadcast=0']
    if intersection:
        settings.append('rpcwhitelist=capability:getblockcount,getwalletinfo')
    path.write_text('\n'.join(settings + original + ['wallet=producer'])+'\n')
    path.chmod(0o600)


def study_start(root):
    """Prepare independent confirmed inputs before disabling broadcast for the study."""
    signed(root)
    config, _ = producer(root)
    write_private(root/'study-endpoint.json', dict(port=config['port']))
    sign_block(root, False)
    # One fan-out cannot consume its own sibling outputs, unlike sequential
    # self-payments. This removes an assumption, not a diagnosis of an old failure.
    amounts = {}
    for _ in range(5):
        address = rpc(config, "getaddressinfo", [rpc(config, "getnewaddress", ["study-reserve", "bech32"])])["unconfidential"]
        amounts[address] = "0.01"
    transaction = rpc(config, "sendmany", dict(dummy="", amounts=amounts, fee_rate=1))
    sign_block(root, False)
    fee_asset = rpc(config, 'getsidechaininfo')['pegged_asset']
    coins = [coin for coin in rpc(config, 'listunspent', [1])
             if coin['txid'] == transaction and coin.get('address') in amounts
             and coin['asset'] == fee_asset and coin['spendable'] and coin['safe']
             and Decimal(str(coin['amount'])) == Decimal('0.01')]
    if len(coins) != 5:
        raise RuntimeError('study funding precondition: expected five confirmed spendable fan-out outputs; found '+str(len(coins)))


def descriptor_start(root):
    """Fund a dedicated descriptor signer; its private keys never leave the daemon."""
    study_start(root)
    config, _ = producer(root)
    rpc(config, 'createwallet', dict(wallet_name='descriptor-study', descriptors=True, load_on_startup=True))
    evidence = json.loads((root/'signed.json').read_text())
    addresses = []
    for _ in range(8):
        address = rpc(config, 'getnewaddress', ['descriptor-study', 'bech32'], wallet='descriptor-study')
        addresses.append(address)
        for asset in (evidence['asset'], evidence['fee_asset']):
            rpc(config, 'sendtoaddress', dict(address=address, amount='0.01', assetlabel=asset, fee_rate=1), wallet='producer')
    sign_block(root, False)
    (root/'descriptor-public.json').write_text(json.dumps(dict(addresses=addresses, asset=evidence['asset'], fee_asset=evidence['fee_asset'])))
    with (root/'elements.conf').open('a') as configuration:
        configuration.write('persistmempool=0\n')


EXPLICIT = '0' * 64
# Run, target and request bindings of the settlement fixture's evidence
# outputs; each burn takes a distinct request.
RUN, TARGET = bytes([0x11]) * 32, bytes([0x22]) * 32


def sha256d(data):
    return hashlib.sha256(hashlib.sha256(data).digest()).digest()


def p2sh_script(address):
    """The P2SH script of a base58check parent-chain address."""
    alphabet = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz'
    number = 0
    for character in address:
        number = number * 58 + alphabet.index(character)
    raw = number.to_bytes(25, 'big')
    if sha256d(raw[:21])[:4] != raw[21:]:
        raise RuntimeError('Elements peg-in address checksum differs')
    return bytes([0xa9, 20]) + raw[1:21] + bytes([0x87])


# Compact difficulty bits of the regtest minimum work, written in decimal.
REGTEST_BITS = 545259519


def fabricated_pegin(script):
    """A Bitcoin-format parent paying the peg-in script, with a one-transaction proof meeting the regtest work limit."""
    tx = (bytes([2, 0, 0, 0, 1]) + hashlib.sha256(b'fabricated parent input').digest() + bytes(4) + bytes([0])
          + bytes([255]) * 4 + bytes([1]) + (100_000_000).to_bytes(8, 'little') + bytes([len(script)]) + script + bytes(4))
    txid = sha256d(tx)
    limit = 0x7fffff << (8 * (0x20 - 3))
    for nonce in range(1 << 20):
        header = (bytes([4, 0, 0, 0]) + bytes(32) + txid + (1_700_000_000).to_bytes(4, 'little')
                  + REGTEST_BITS.to_bytes(4, 'little') + nonce.to_bytes(4, 'little'))
        if int.from_bytes(sha256d(header), 'little') <= limit:
            return tx.hex(), (header + (1).to_bytes(4, 'little') + bytes([1]) + txid + bytes([1, 1])).hex()
    raise RuntimeError('Elements fabricated parent header found no nonce')


def producer(root):
    config = json.loads((root/'producer.json').read_text())
    return config, bytes(json.loads(PROFILE.read_text())['challenge']).hex()


def sign_block(root, exclude):
    # The producer signs a fresh block; distinct commitment data keeps a
    # replacement from reproducing the block it replaces, and a minimum
    # transaction age leaves mempool evidence out of the replacement.
    config, challenge = producer(root)
    counter = root/'block-counter'
    number = int(counter.read_text()) + 1 if counter.exists() else 1
    counter.write_text(str(number))
    proposed = rpc(config, 'getnewblockhex', [86400 if exclude else 0, None, number.to_bytes(4, 'big').hex()])
    signatures = rpc(config, 'signblock', [proposed, challenge], wallet='producer')
    combined = rpc(config, 'combineblocksigs', [proposed, signatures, challenge])
    if not combined['complete'] or rpc(config, 'submitblock', [combined['hex']]) is not None:
        raise RuntimeError('Elements settlement block refused')
    wait_wallet(config)


def settlement(root):
    signed(root)
    config, _ = producer(root)
    evidence = json.loads((root/'signed.json').read_text())
    # Wallet sends to unconfidential producer addresses leave explicit coins,
    # so evidence transactions need no blinding.
    for amount, asset in [(5, evidence['asset']), (1, evidence['fee_asset'])]:
        address = rpc(config, 'getaddressinfo', [rpc(config, 'getnewaddress', ['explicit', 'bech32'])])['unconfidential']
        rpc(config, 'sendtoaddress', dict(address=address, amount=amount, assetlabel=asset, fee_rate=1))
    sign_block(root, False)
    (root/'burns.json').write_text('[]')
    print('WALLET-ELEMENTS scope=settlement blocks=6 credentials=separate')


def burn(root, units):
    config, _ = producer(root)
    evidence = json.loads((root/'signed.json').read_text())
    stock, fee_asset = evidence['asset'], evidence['fee_asset']
    burns = json.loads((root/'burns.json').read_text())
    request = bytes([0x30 + len(burns)]) * 32
    def coin(asset):
        coins = [c for c in rpc(config, 'listunspent', [0]) if c['asset'] == asset
                 and c['amountblinder'] == EXPLICIT and c['assetblinder'] == EXPLICIT]
        return max(coins, key=lambda c: Decimal(str(c['amount'])))
    def address(label):
        return rpc(config, 'getaddressinfo', [rpc(config, 'getnewaddress', [label, 'bech32'])])['unconfidential']
    stock_coin, fee_coin = coin(stock), coin(fee_asset)
    amount, fee = Decimal(units) / 100_000_000, Decimal('0.0001')
    outputs = [{'burn': str(amount), 'asset': stock}]
    if Decimal(str(stock_coin['amount'])) > amount:
        outputs.append({address('stock-change'): str(Decimal(str(stock_coin['amount'])) - amount), 'asset': stock})
    outputs += [{address('fee-change'): str(Decimal(str(fee_coin['amount'])) - fee)}, {'fee': str(fee)}]
    raw = rpc(config, 'createrawtransaction', [[dict(txid=c['txid'], vout=c['vout']) for c in (stock_coin, fee_coin)], outputs])
    # The node writes the explicit burn output with a bare OP_RETURN; before
    # the node wallet signs, that script becomes the declared 100-byte
    # run/target/request evidence script, the profile's relayed data size.
    script = bytes([0x6a]) + b''.join(bytes([32]) + value for value in (RUN, TARGET, request))
    prefix = '01' + bytes.fromhex(stock)[::-1].hex() + '01' + units.to_bytes(8, 'big').hex() + '00'
    if raw.count(prefix + '016a') != 1:
        raise RuntimeError('Elements burn output layout differs')
    raw = raw.replace(prefix + '016a', prefix + bytes([len(script)]).hex() + script.hex())
    if rpc(config, 'decoderawtransaction', [raw])['vout'][0]['scriptPubKey']['hex'] != script.hex():
        raise RuntimeError('Elements evidence output differs')
    signed_burn = rpc(config, 'signrawtransactionwithwallet', [raw])
    if not signed_burn['complete']:
        raise RuntimeError('Elements evidence transaction is not signed')
    txid = rpc(config, 'sendrawtransaction', [signed_burn['hex'], 0.1, str(amount)])
    burns.append(dict(transaction=txid, output=0, units=units, run=RUN.hex(), target=TARGET.hex(), request=request.hex()))
    (root/'burns.json').write_text(json.dumps(burns))


def advance(root, blocks, replace, exclude):
    config, _ = producer(root)
    if replace:
        tip = rpc(config, 'getblockcount')
        rpc(config, 'invalidateblock', [rpc(config, 'getblockhash', [tip - replace + 1])])
    for _ in range(blocks):
        sign_block(root, exclude)


def report_rpc(root):
    """Publish retained administrative timings even after successful shutdown."""
    roots = [root, *sorted(child for child in root.parent.iterdir() if child.is_dir() and
                          child.name.startswith(('wallet-signed-', 'wallet-rotation-', 'wallet-settlement-')))]
    for directory in roots:
        path = directory/'wallet-rpc.log'
        if path.exists():
            print(path.read_text(), end='', flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('action', choices=['start', 'signed', 'settlement', 'burn', 'advance', 'stop', 'stop-all', 'restart', 'report-rpc', 'stop-report', 'study-auth', 'study-start', 'descriptor-start'])
    parser.add_argument('--root', required=True, type=Path)
    parser.add_argument('--units', type=int, default=0)
    parser.add_argument('--blocks', type=int, default=0)
    parser.add_argument('--replace', type=int, default=0)
    parser.add_argument('--exclude', action='store_true')
    parser.add_argument('--study-methods', default='')
    parser.add_argument('--study-intersection', action='store_true')
    args = parser.parse_args()
    if args.action in ('start', 'signed', 'settlement', 'restart') and not os.environ.get('PN_ELEMENTS_BIN'):
        print('PN_ELEMENTS_BIN must name the Elements binary directory', file=sys.stderr)
        sys.exit(2)
    root = args.root.resolve()
    if root.parent != (Path.cwd()/'.lane').resolve():
        raise RuntimeError('Elements fixture must be directly under workspace .lane')
    os.umask(0o077)
    def interrupted(signum, frame):
        raise SystemExit(128 + signum)
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    try:
        if args.action == 'study-start':
            study_start(root)
        elif args.action == 'descriptor-start':
            descriptor_start(root)
        elif args.action == 'study-auth':
            study_auth(root, args.study_methods, args.study_intersection)
        elif args.action == 'stop-all':
            stop(root)
            for child in root.parent.iterdir():
                if child.is_dir() and child.name.startswith(('wallet-signed-', 'wallet-rotation-', 'wallet-settlement-')):
                    stop(child)
        elif args.action == 'stop-report':
            try:
                stop(root)
            finally:
                report_rpc(root)
        elif args.action == 'report-rpc':
            report_rpc(root)
        elif args.action == 'burn':
            burn(root, args.units)
        elif args.action == 'advance':
            advance(root, args.blocks, args.replace, args.exclude)
        else:
            {'start':start,'signed':signed,'settlement':settlement,'stop':stop,'restart':restart}[args.action](root)
    except BaseException:
        if root.is_dir():
            with (root/'harness-error.log').open('w') as log:
                traceback.print_exc(file=log)
        if args.action in ('start','signed','settlement','restart','study-start','descriptor-start'):
            stop(root)
        raise


if __name__ == '__main__':
    try:
        main()
    except Exception as error:
        # Paths, ports and node diagnostics are public. The fixture credential
        # lives in the private producer file and no harness message includes
        # it, so every error is printed with its type and message.
        print(f'Elements fixture unavailable: {type(error).__name__}: {error}', file=sys.stderr)
        sys.exit(1)
