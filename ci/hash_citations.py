"""Account for tracked hexadecimal values without recomputing their subjects."""

import ast
import hashlib
import json
import fnmatch
import pathlib
import re
import tomllib
import subprocess
import time


# Short bare words need digits or an identity context; explicit literals and full
# identifiers keep their original boundary. Ordinary decimal quantities are not hashes.
# Explicit Rust integer suffixes belong to the representation, not to its value.
HEX = re.compile(
    r"(?<![A-Za-z0-9_])(?:"
    r"0[xX][0-9A-Fa-f]+(?:_[0-9A-Fa-f]+)*(?:_?[ui](?:8|16|32|64|128|size))?"
    r"|\\x[0-9A-Fa-f]{2}|\\u\{[0-9A-Fa-f]+\}|\\u[0-9A-Fa-f]{4}"
    r"|%x[0-9A-Fa-f]+(?:-[0-9A-Fa-f]+)?"
    r"|(?=[0-9A-Fa-f]*[A-Fa-f])[0-9A-Fa-f]{6,}"
    r"|[0-9]{6,}"
    r")(?![A-Za-z0-9_])"
)


IDENTITY_CONTEXT = re.compile(r"\b(?:commit|digest|checksum|sha(?:-?(?:1|256|512))?)\b", re.I)
IDENTITY_FIELD = re.compile(r'''\b(?:hash|rev|revision|tree|object)\b[ \t]*(?:[=:][ \t]*)?["'`]?\Z''', re.I)
BARE = re.compile(r"[0-9a-f]+", re.I)

NUMERIC_PATHS = ('docs/inputs/numbers.toml', 'docs/datasets/org.peer-network.numbers.registry.json',
                 'packages/documents/src/pins.toml', 'packages/documents/src/pins_records.toml',
                 'packages/documents/src/pins_graph.toml', 'packages/documents/src/pins_epoch.toml')
EXACT_NUMBER = re.compile(r'[+-]?[0-9]+(?:/[0-9]+|\.[0-9]+)?\Z')


def numeric_registry(root, rule):
    """Account only exact-value fields in the declared registry and package carriers.

    Carrier parsing validates values independently of hash recognition. Physical
    field spans, not membership in a set of numeric strings, grant admission.
    Consequently an identical run in a comment or another field gains nothing.
    """
    if rule.get('paths') != list(NUMERIC_PATHS):
        raise ValueError('numeric registry: expected the exact carrier paths')
    admitted = {}
    for name in NUMERIC_PATHS:
        text = relative_file(root, name).read_text()
        data = tomllib.loads(text) if name.endswith('.toml') else json.loads(text)
        if (data.get('namespace') != 'org.peer-network.numbers.registry'
                or not isinstance(data.get('rows'), list) or not data['rows']):
            raise ValueError('numeric registry: malformed carrier')
        values = []
        for row in data['rows']:
            value = row.get('value')
            if (not isinstance(value, str) or not EXACT_NUMBER.fullmatch(value)
                    or ('/' in value and not value.split('/')[1].strip('0'))):
                raise ValueError('numeric registry: malformed exact value')
            values.append(value)
        # The authored carrier and deterministic JSON projection each put one
        # unescaped value on a line. Refuse alternate lexical forms rather than
        # accidentally assigning a neighboring field's or comment's occurrence.
        pattern = (r'^value\s*=\s*"([+0-9./-]+)"\s*$' if name.endswith('.toml')
                   else r'^\s*"value"\s*:\s*"([+0-9./-]+)"\s*,?\s*$')
        fields = [(number, match) for number, line in enumerate(text.splitlines(), 1)
                  if (match := re.fullmatch(pattern, line))]
        if [match[1] for _, match in fields] != values:
            raise ValueError('numeric registry: exact values require isolated canonical fields')
        admitted[name] = {number: match.span(1) for number, match in fields}
    return admitted


def occurrences(text):
    """Read values, not short English words that happen to use hex letters.

    Commit, digest, checksum and sha contexts are line-scoped. Hash, rev,
    revision, tree and object bind only the immediately following value,
    optionally after a field separator or quote, never another prose word.
    Parenthesized tool-version tuples also carry abbreviated commit identity.
    This changes recognition only; every recognized value still needs a family.
    """
    found = []
    end = -1
    contextual = False
    has_field = False
    for match in HEX.finditer(text):
        value = match.group()
        if (not BARE.fullmatch(value) or len(value) in {40, 64}
                or (any(c.isalpha() for c in value) and (len(value) >= 40 or any(c.isdigit() for c in value)))):
            found.append(match)
            continue
        if match.start() >= end:
            start = text.rfind("\n", 0, match.start()) + 1
            end = text.find("\n", match.end())
            if end < 0:
                end = len(text)
            line = text[start:end]
            contextual = bool(IDENTITY_CONTEXT.search(line))
            has_field = bool(re.search(r'\b(?:hash|rev|revision|tree|object)\b', line, re.I))
        version = (text[max(start, match.start() - 1):match.start()] == "("
                   and re.match(r" \d{4}-\d{2}-\d{2}\)", text[match.end():]))
        decimal_version = (value.isdecimal() and len(value) <= 40
                           and text[max(start, match.start() - 1):match.start()] == "("
                           and text[match.end():match.end() + 1] == " ")
        if contextual or (has_field and IDENTITY_FIELD.search(text[start:match.start()])) or version or decimal_version:
            found.append(match)
    return found



def json_number_mask(text):
    """Mask only JSON number tokens; string contents retain their exact spans."""
    def reject_constant(value):
        raise ValueError("not a JSON number: " + value)
    try:
        json.loads(text, parse_int=str, parse_float=str, parse_constant=reject_constant)
    except ValueError:
        return text
    token = re.compile(r'"(?:[^"\\]|\\.)*"|(?P<number>-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?)')
    return token.sub(lambda match: ' ' * len(match.group()) if match.group('number') is not None else match.group(), text)


def relative_file(root, name):
    path = pathlib.PurePosixPath(name)
    if path.is_absolute() or any(part in {"", ".", ".."} for part in name.split("/")):
        raise ValueError(f"hash citations: non-relative evidence path {name}")
    full = root / path
    if not full.is_file() or full.is_symlink():
        raise ValueError(f"hash citations: absent regular evidence file {name}")
    return full


def literal_integer(value):
    if value.lower().startswith("0x"):
        return int(re.sub(r"_?[ui](?:8|16|32|64|128|size)$", "", value)[2:].replace("_", ""), 16)
    if value.startswith("\\x"):
        return int(value[2:], 16)
    if value.startswith("\\u"):
        return int(value[2:].strip("{}"), 16)
    return None


def act_profile_vector_rows():
    """Rebuild fixed typed preimages independently of the Rust projection.

    This deliberately restricted reader uses Python hashlib SHA-256 and only
    null, integer, byte/text strings and arrays. It neither imports a production
    encoder nor accepts arbitrary fixture-supplied projections as its oracle.
    """
    def head(major, size):
        if size < 24:
            return bytes([major * 32 + size])
        for width, marker in ((1, 24), (2, 25), (4, 26), (8, 27)):
            if size < 1 << (8 * width):
                return bytes([major * 32 + marker]) + size.to_bytes(width, "big")
        raise ValueError("act-profile vector integer is outside the restricted domain")

    def encode(value):
        if value is None:
            return bytes([246])
        if type(value) is int:
            return head(0, value) if value >= 0 else head(1, -1 - value)
        if isinstance(value, bytes):
            return head(2, len(value)) + value
        if isinstance(value, str):
            raw = value.encode("utf-8")
            return head(3, len(raw)) + raw
        if isinstance(value, list):
            return head(4, len(value)) + b"".join(map(encode, value))
        raise ValueError("unsupported act-profile vector constructor")

    author = "pn-devnet-v1/" + "12" * 32 + "/" + "34" * 32
    identity = ["act", author, 2, "Registration"]
    dependencies = [["act", author, 1, "Registration"]]
    body = [identity, "binary", [["binary", ["named", "addr", author], ["named", "prof", author]]],
            [], None, [], [], None, "full", "full"]
    nonce = (2).to_bytes(8, "big") + bytes(range(32))
    payload = b"fixture private aggregate"
    salts = [(1).to_bytes(16, "big") + bytes(range(32, 64)),
             (2).to_bytes(16, "big") + bytes(range(64, 96))]
    rows = []

    def verify(name, role, tag, fields):
        recipe = "pn-act-profile/act-" + role + "/v1"
        raw = recipe.encode() + bytes([0]) + encode([tag, fields])
        digest = hashlib.sha256(raw).digest()
        expected = dict(name=name, recipe=recipe, tag=tag, preimage=raw.hex(), digest=digest.hex())
        rows.append(expected)
        return digest

    content_pre = verify("content-pre", "proposal", "PN-content-pre-v1", [identity, nonce, payload])
    dependency_pre = verify("dependency-pre", "proposal", "PN-dependency-pre-v1", [identity, nonce, dependencies])
    proposal = verify("proposal", "proposal", "PN-act-proposal-v1", [body, content_pre, dependency_pre])
    verify("content", "content", "PN-content-v1", [identity, proposal, salts[0], payload])
    verify("dependency", "dependency", "PN-dependency-v1", [identity, proposal, salts[1], dependencies])
    # These authored branches are independent of the production schema table.
    # The exact integers distinguish authored pairs rather than rational values.
    def act(family, sequence=2):
        return ["act", author, sequence, family]

    def quantities(pairs):
        return sorted([[name + "." + part, value, "one", 0]
                       for name, numerator, denominator in pairs
                       for part, value in (("denominator", denominator), ("numerator", numerator))])

    cases = [
        ("publish", "Publish", "binary", [["attachment", -2, 4]], "mint", [[1, 2], [2, 4]], None, "full", "full"),
        ("opinion-act", "Opinion", "binary", [["polarity", -1, 2], ["reaction", 1, 2]], "act", None, None, "full", "full"),
        ("participant-edge-a", "Participant", "paired", [["continuity", 1, 2], ["interactivity", -1, 2], ["responsibility", 2, 4]], "A", None, None, "full", "full"),
        ("reference-edge-t", "Reference", "paired", [["effort", -1, 2], ["enthusiasm", 1, 2]], "T", None, None, "full", "full"),
        ("registration-edge-binary", "Registration", "binary", [], "binary", None, None, "full", "full"),
        ("registration-name", "Registration", "binary", [], "name", None, None, "full", "full"),
        ("accept", "Accept", "binary", [["comfort", 1, 2], ["equity", -1, 2]], "prof", None, ["Accept", act("Bid", 1)], "full", "full"),
        ("ratify", "Ratify", "binary", [["comfort", 1, 2], ["equity", -1, 2]], "prof", None, ["Ratify", act("Bid", 1), act("Accept", 1)], "full", "full"),
        ("empty", "Registration", "binary", [], "prof", None, None, "full-empty", "full-empty"),
        ("reduced", "Registration", "binary", [], "prof", None, None, "reduced", "tombstoned"),
    ]
    for name, family, layout, pairs, reference, license_value, settlement, content, dependency in cases:
        current = act(family)
        target = {"mint": ["mint", current], "act": act("Registration", 1),
                  "A": ["record", act("Reference", 1), "A"],
                  "T": ["record", act("Reference", 1), "T"],
                  "binary": ["record", act("Registration", 1), "binary"],
                  "name": ["named", "name", "fixture-name"], "prof": ["named", "prof", author]}[reference]
        legs = [["binary", ["named", "addr", author], target]] if layout == "binary" else [
            ["A", ["named", "addr", author], ["named", "prof", author]],
            ["T", ["named", "prof", author], target]]
        projected = [current, layout, legs, quantities(pairs), license_value,
                     [act("Registration", 1)], [], settlement, content, dependency]
        y = b"" if content == "full-empty" else payload
        d = [] if dependency == "full-empty" else dependencies
        def pre(tag, fields):
            return hashlib.sha256(b"pn-act-profile/act-proposal/v1\0" + encode([tag, fields])).digest()
        verify("proposal-" + name, "proposal", "PN-act-proposal-v1",
               [projected, pre("PN-content-pre-v1", [current, nonce, y]),
                pre("PN-dependency-pre-v1", [current, nonce, d])])
    return rows


def act_profile_vectors(path):
    """Refuse any fixture that differs from the independent fixed reader."""
    rows = json.loads(path.read_text()).get("vectors", [])
    expected = act_profile_vector_rows()
    if len(rows) != len(expected) or len({row.get("name") for row in rows}) != len(expected):
        raise ValueError("act-profile vector census differs")
    checked = {}
    for row in expected:
        name = row["name"]
        if next((item for item in rows if item.get("name") == name), None) != row:
            raise ValueError(f"act-profile vector differs: {name}")
        checked[name] = {row["preimage"], row["digest"]}
    return checked


class BoundVendorFiles:
    """A validated archive accounts whole files; its manifest digests stay values."""

    def __init__(self, directory, evidence, upstream=None):
        patch = evidence.get('patch', {})
        changed = patch.get('members', {})
        # Changed source and patch sidecars retain value-by-value auditing. Only
        # values actually present in their validated upstream members are inherited.
        self.files = frozenset(directory + '/' + name for name in evidence['files'] if name not in changed)
        values = [evidence['archive_checksum'], *evidence['files'].values(), *evidence.get('omitted', {}).values()]
        if patch:
            values.append(patch['sha256'])
            values.extend(digests['upstream'] for digests in changed.values())
            values.extend(match.group() for name in changed for line in upstream[name].decode('latin1').splitlines()
                          for match in occurrences(line))
        self.values = frozenset(values)

    def __call__(self, value, _line):
        return value in self.values


def establish(root, rule):
    """Compile a family's reader-checkable evidence, refusing unsupported claims."""
    kind = rule["reader"]
    standing = rule["establishment"]
    if kind in {"binary64-carrier-vectors", "comparison-carrier-vectors", "controller-carrier-vectors"} and standing == "defined":
        from binary64_vectors import check, check_comparisons, check_controllers
        reader = {"binary64-carrier-vectors": check, "comparison-carrier-vectors": check_comparisons, "controller-carrier-vectors": check_controllers}[kind]
        reader(relative_file(root, rule['source']))
        text = relative_file(root, rule['source']).read_text()
        values = {match.group() for match in occurrences(text)}
        cases = json.loads(text)['cases']
        endpoints = {int(value, 16) for row in cases for value in row.get('endpoint_patterns', [])}
        octets = {value for row in cases for value in bytes.fromhex(row['canonical'])}
        characters = {ord(character) for character in json.dumps(cases, ensure_ascii=False)}
        # The generator's explicit operands and encoding bytes must occur in
        # the independently regenerated corpus; they are not content identities.
        def accounted(candidate, _line):
            if candidate in values:
                return True
            if candidate.startswith(('0x', '0X')):
                return literal_integer(candidate) in endpoints
            if candidate.startswith('\\x'):
                return literal_integer(candidate) in octets
            if candidate.startswith('\\u'):
                return literal_integer(candidate) in characters
            return False
        return accounted
    if kind == "result-position-vectors" and standing == "defined":
        from position_vectors import check
        check(relative_file(root, rule['source']))
        text = relative_file(root, rule['source']).read_text()
        values = {match.group() for match in occurrences(text)}
        return lambda candidate, _line: candidate in values
    if kind == "protected-credential-vectors" and standing == "defined":
        from home_vectors import check
        check(root)
        text = relative_file(root, rule['source']).read_text()
        values = {match.group() for match in occurrences(text)}
        return lambda candidate, _line: candidate in values
    if kind == "control-schema-vectors" and standing == "defined":
        import runpy
        expected = runpy.run_path(str(root/'packages/interchange/tests/control_vectors.py'))['encoded'](root)
        actual = relative_file(root, rule['source']).read_bytes()
        if actual != expected:
            raise ValueError('independent control schema vectors differ')
        values = {match.group() for match in occurrences(actual.decode())}
        return lambda candidate, _line: candidate in values
    if kind == "credential-vectors" and standing == "defined":
        from credential_vectors import check
        check(root)
        text = relative_file(root, rule['source']).read_text()
        values = {match.group() for match in occurrences(text)}
        return lambda candidate, _line: candidate in values
    if kind == "authentication-signature-fixtures" and standing == "defined":
        import authentication_bip340 as reference
        reference.check(root)
        directory = root/'packages/act-authentication/tests'
        publication = directory/'bip340.csv'
        values = {match.group() for path in (publication, directory/'malformed-points.json')
                  for match in occurrences(path.read_text())}
        values.add(hashlib.sha256(publication.read_bytes()).hexdigest())
        values.update(hex(number) for number in (reference.ORDER, *reference.GENERATOR))
        return lambda candidate, _line: candidate in values
    if kind == "authentication-common-approval-fixtures" and standing == "defined":
        import authentication_bip340 as reference
        values = reference.check_common_approvals(root)
        return lambda candidate, _line: candidate in values
    if kind in {"authentication-fixtures", "authentication-encoding-fixtures", "authentication-v2-fixtures", "authentication-v3-fixtures", "authentication-v3-refusals", "authentication-carrier-fixtures", "authentication-carrier-refusals", "authentication-boundary-fixtures", "publication-core-fixtures", "authentication-common-fixtures"} and standing == "defined":
        if kind == "authentication-encoding-fixtures":
            from authentication_encoding_vectors import check
        else:
            from authentication_vectors import check
        value = json.loads(relative_file(root, rule['source']).read_text())
        if kind in {"authentication-v2-fixtures", "authentication-v3-fixtures", "authentication-v3-refusals", "authentication-carrier-fixtures", "authentication-carrier-refusals", "authentication-boundary-fixtures", "publication-core-fixtures", "authentication-common-fixtures"}:
            import runpy
            edition = 'common' if kind == 'authentication-common-fixtures' else 'publication_core' if kind == 'publication-core-fixtures' else 'boundary' if kind == 'authentication-boundary-fixtures' else 'carrier' if kind in {'authentication-carrier-fixtures', 'authentication-carrier-refusals'} else ('v3' if kind in {'authentication-v3-fixtures', 'authentication-v3-refusals'} else 'v2')
            function = 'refusal_vectors' if kind in {'authentication-v3-refusals', 'authentication-carrier-refusals'} else 'vectors'
            expected = runpy.run_path(str(root/('packages/act-authentication/tests/'+edition+'_vectors.py')))[function]()
            if value != expected:
                name = 'publication-core projection' if edition == 'publication_core' else 'boundary component' if edition == 'boundary' else 'closure component' if edition == 'carrier' else ('version-three' if edition == 'v3' else 'version-two')
                raise ValueError('independent '+name+' vectors differ')
        else:
            check(value)
        # Public daemon transaction bytes and their supplied locator fields are
        # fixture inputs, not a claim of chain inclusion. Declared key and asset
        # digests, issuance entropy/token identifiers and transaction identifiers
        # are independently recomputed before admitting these fixtures.
        def strings(node):
            if isinstance(node, str):
                yield node
            elif isinstance(node, list):
                for child in node:
                    yield from strings(child)
            elif isinstance(node, dict):
                for child in node.values():
                    yield from strings(child)
        values = {match.group() for text in strings(value) for match in occurrences(text)}
        return lambda candidate, _line: candidate in values
    if kind in {'vendor-content', 'vendor-archive'} and standing == 'recomputable':
        from discipline import vendor_packages
        from wallet_crypto import check_vendor_contents
        declared = [row for row in vendor_packages(root) if row.get('content_manifest') == rule['source']]
        if len(declared) != 1 or declared[0]['mode'] != 'patch':
            raise ValueError('hash citations: vendor manifest is not a declared patch')
        row = declared[0]
        paths = [row['path'] + '/**', row['content_manifest']]
        if row.get('patch_file'):
            paths.append(row['patch_file'])
        if kind == 'vendor-content' and rule['paths'] != paths:
            raise ValueError('hash citations: vendor family exceeds its bound paths')
        reviewed = {}
        for register in ('wallet', 'host'):
            for entry in tomllib.loads(relative_file(root, f'docs/inputs/{register}-dependencies.toml').read_text())['rows']:
                key = (entry['name'].split()[0], entry['version'])
                if entry.get('checksum') and reviewed.setdefault(key, entry['checksum']) != entry['checksum']:
                    raise ValueError('hash citations: vendor archive reviews disagree')
        upstream = check_vendor_contents(root, row, reviewed)
        manifest = relative_file(root, rule['source'])
        evidence = json.loads(manifest.read_text())
        if kind == 'vendor-archive':
            return lambda value, _line: value == evidence['archive_checksum']
        return BoundVendorFiles(row['path'], evidence, upstream)
    if kind == 'assertion-reviews' and standing == 'recomputable':
        from claims import read_register, witness_currency
        if rule.get('source') != 'ci/claim_review.json' or rule.get('paths') != ['ci/claim_review.json']:
            raise ValueError('hash citations: assertion reviews require their exact register path')
        values = {'digest': set(), 'public_commit': set()}
        for row in read_register(root/rule['source'], 'sites')['sites']:
            if not row.get('paper_witnesses'): continue
            witness_currency(root, row)
            binding = row['witness_identity']
            values['digest'].add(binding['digest'])
            if 'public_commit' in binding:
                commit = binding['public_commit']
                establish(root, dict(reader='ancestor-commit', establishment='resolvable', commit=commit))
                values['public_commit'].add(commit)
        return lambda value, line: any(value in allowed and re.fullmatch(
            r'\s*"'+field+r'": "'+re.escape(value)+r'",?\s*', line) for field, allowed in values.items())
    if kind == "act-profile-vector" and standing == "recomputable":
        values = act_profile_vectors(relative_file(root, rule["source"]))[rule["vector"]]
        return lambda value, _line: value in values
    if kind == "storage-vectors" and standing == "recomputable":
        from storage_vectors import check
        values = check(relative_file(root, rule["source"]))
        return lambda value, _line: value in values
    if kind == "policy-vectors" and standing == "recomputable":
        from policy_vectors import check
        values = check(relative_file(root, rule["source"]))
        return lambda value, _line: value in values
    if kind == "artifact-vector" and standing == "recomputable":
        vector = json.loads(relative_file(root, rule["source"]).read_text())
        if (vector.get("recipe") != "json-string-utf8" or not isinstance(vector.get("payload"), str)
                or type(vector.get("repeat")) is not int or not 0 < vector["repeat"] <= 65536):
            raise ValueError("hash citations: invalid artifact vector recipe")
        encoded = json.dumps(vector["payload"] * vector["repeat"], ensure_ascii=False, separators=(',', ':')).encode('utf-8')
        expected = hashlib.sha256(encoded).hexdigest()
        if vector.get("digest") != expected:
            raise ValueError("hash citations: artifact vector differs from its payload")
        return lambda value, _line: value == expected
    if kind == "ancestor-commit" and standing == "resolvable":
        commit = rule["commit"]
        if not re.fullmatch(r"[0-9a-f]{40}", commit):
            raise ValueError("hash citations: admitted import requires a full commit identity")
        started = time.monotonic()
        history = subprocess.run(["git", "rev-list", "HEAD"], cwd=root, capture_output=True, text=True)
        print(f"hash citations git rev-list wall={time.monotonic()-started:.6f}s status={history.returncode}")
        if history.returncode or commit not in history.stdout.splitlines():
            raise ValueError("hash citations: admitted import is not reachable from HEAD")
        return lambda value, _line: value == commit
    if kind == "ancestor-patch" and standing == "recomputable":
        commit = rule["commit"]
        establish(root, dict(reader="ancestor-commit", establishment="resolvable", commit=commit))
        started = time.monotonic()
        patch = subprocess.run(["git", "show", "--pretty=format:", "--binary", commit], cwd=root, capture_output=True)
        result = subprocess.run(["git", "patch-id", "--stable"], cwd=root, input=patch.stdout, capture_output=True, text=False)
        print(f"hash citations git stable patch-id wall={time.monotonic()-started:.6f}s status={result.returncode}")
        words = result.stdout.decode().split()
        if patch.returncode or result.returncode or len(words) != 2 or words[0] != rule["patch_id"]:
            raise ValueError("hash citations: public stable patch identity differs")
        return lambda value, _line: value in {commit, words[0]}
    if kind == "imported-commit" and standing == "resolvable":
        # Campaigns identify the exercised tree and its public history location.
        commit = rule["commit"]
        tree = rule["tree"]
        establish(root, dict(reader="ancestor-commit", establishment="resolvable", commit=commit))
        if not re.fullmatch(r"[0-9a-f]{40}", tree):
            raise ValueError("hash citations: admitted import requires a full tree identity")
        started = time.monotonic()
        result = subprocess.run(["git", "rev-parse", commit + "^{tree}"], cwd=root, capture_output=True, text=True)
        print(f"hash citations git rev-parse wall={time.monotonic()-started:.6f}s status={result.returncode}")
        if result.returncode or tree != result.stdout.strip():
            raise ValueError("hash citations: imported source tree differs")
        return lambda value, _line: value in {commit, tree}
    if kind == "campaign-tree" and standing == "resolvable":
        # Signing changes commit identity, never the exercised tree. Before
        # import, cite that tree only; the public commit locator is added then.
        tree = rule["tree"]
        if not re.fullmatch(r"[0-9a-f]{40}", tree):
            raise ValueError("hash citations: campaign requires a full tree identity")
        started = time.monotonic()
        history = subprocess.run(["git", "log", "--format=%T", "HEAD"], cwd=root, capture_output=True, text=True)
        print(f"hash citations git log wall={time.monotonic()-started:.6f}s status={history.returncode}")
        if history.returncode or tree not in history.stdout.splitlines():
            raise ValueError("hash citations: campaign tree is not in HEAD history")
        return lambda value, _line: value == tree
    if kind == "calibration-bodies" and standing == "recomputable":
        from devperf import budgets, case_identity
        declared = budgets(root / rule['input'])
        campaigns = {row['label']: row for row in declared['gate']['calibration_campaigns']}
        values = set()
        historical = {}
        checked_commits = set()
        for row in declared.values():
            if 'calibration_campaign' not in row: continue
            campaign = campaigns[row['calibration_campaign']]
            commit = campaign['measured_series'][-1]['commit']
            identity = row['calibration_source']
            key = (commit, identity['path'])
            if commit not in checked_commits:
                establish(root, dict(reader='ancestor-commit', establishment='resolvable', commit=commit))
                checked_commits.add(commit)
            if key not in historical:
                historical[key] = subprocess.check_output(['git', 'show', commit+':'+identity['path']], cwd=root, text=True)
            expected = case_identity(historical[key], identity['path'], identity['function'])
            if identity['digest'] != expected:
                raise ValueError('hash citations: measured calibration body differs: '+row['name'])
            values.add(expected)
        return lambda value, _line: value in values
    if kind == "historical-inputs" and standing == "recomputable":
        commit = rule["commit"]
        establish(root, dict(reader="ancestor-commit", establishment="resolvable", commit=commit))
        def historical(name):
            path = pathlib.PurePosixPath(name)
            if path.is_absolute() or any(part in {"", ".", ".."} for part in name.split("/")):
                raise ValueError("hash citations: invalid historical input path")
            started = time.monotonic()
            result = subprocess.run(["git", "show", commit+":"+name], cwd=root, capture_output=True)
            print(f"hash citations git show wall={time.monotonic()-started:.6f}s status={result.returncode}")
            if result.returncode:
                raise ValueError("hash citations: absent historical input")
            return result.stdout
        program = ast.parse(historical(rule["source"]))
        assignments = [node for node in program.body if isinstance(node, ast.Assign)
                       and any(isinstance(target, ast.Name) and target.id == rule["symbol"] for target in node.targets)]
        if len(assignments) != 1:
            raise ValueError("hash citations: historical input declaration is not unique")
        names = ast.literal_eval(assignments[0].value)
        if not isinstance(names, (tuple, list)) or not names or any(not isinstance(name, str) for name in names) or len(names) != len(set(names)):
            raise ValueError("hash citations: malformed historical input declaration")
        projection = [(name, hashlib.sha256(historical(name)).hexdigest()) for name in names]
        expected = hashlib.sha256(json.dumps(projection, sort_keys=True, separators=(',', ':')).encode()).hexdigest()
        if rule["digest"] != expected:
            raise ValueError("hash citations: historical input fingerprint differs")
        return lambda value, _line: value == expected
    if kind == "public-git" and standing == "resolvable":
        locator = rule["locator"]
        commit = rule["commit"]
        if not re.fullmatch(r"https://github.com/[A-Za-z0-9_-]+/[A-Za-z0-9_.-]+/commit/[0-9a-f]{40}", locator) or not locator.endswith("/" + commit):
            raise ValueError("hash citations: public Git locator must identify the declared commit")
        return lambda value, _line: value == commit
    if kind == "interchange-literal" and standing == "defined":
        def literal(value, line):
            integer = literal_integer(value)
            if integer is not None:
                # Numeric constants and escape witnesses are data, including invalid-input tests.
                return 0 <= integer < 2**64
            if value.startswith("%x"):
                return all(0 <= int(part, 16) < 2**21 for part in value[2:].split("-"))
            return bool(re.fullmatch(r"0b[01]+", value))
        return literal
    if kind == "hex-alphabet" and standing == "defined":
        alphabet = ''.join(format(digit, 'x') for digit in range(16))
        return lambda value, line: value == alphabet and not IDENTITY_CONTEXT.search(line) and not re.search(r"\b(?:hash|rev|revision|tree|object)\b", line, re.I)
    if kind == "cbor-vectors" and standing == "defined":
        # Encodings, including deliberately invalid encodings, are the test input itself.
        # Scientific-notation fragments and repeated text subjects are also visible data.
        return lambda value, line: bool(
            re.fullmatch(r"[0-9a-f]+", value, re.I)
            and not re.search(r"\b(?:commit|digest|sha256|checksum)\b", line, re.I)
            and (re.search(r'"(?:hex|diagnostic|roundtrip)"\s*:', line)
                 or re.search(r'"[0-9a-f]+"', line, re.I))
        )
    if kind == "regexp-subject" and standing == "defined":
        return lambda value, line: bool(
            re.fullmatch(r"[a-fA-F0-9]{6,64}", value)
            and len(value) not in {40, 64}
            and (value in {"10FFFF", "987654321A"} or re.fullmatch(r"[a-fA-F]+(?:12[a-f]+)?", value))
            and not re.search(r"\b(?:commit|digest|sha256|checksum)\b", line, re.I)
        )
    if kind == "proptest-seed" and standing == "defined":
        return lambda value, line: bool(re.fullmatch(r"[0-9a-f]{64}", value) and line.startswith("cc " + value + " # shrinks to "))
    if kind == "evaluated-crate-archive" and standing == "resolvable":
        profile = tomllib.loads(relative_file(root, rule["source"]).read_text())
        if profile.get("namespace") != "org.peer-network.devnet.profile":
            raise ValueError("hash citations: invalid evaluated archive profile")
        rows = profile.get("rows", [])
        if len(rows) != 1 or rows[0].get("name") != "testnet-signet":
            raise ValueError("hash citations: invalid evaluated archive profile row")
        candidates = rows[0].get("wallet_candidates", [])
        values, identities = set(), set()
        if not candidates:
            raise ValueError("hash citations: empty evaluated archive register")
        for candidate in candidates:
            name, version = candidate.get("name", ""), candidate.get("version", "")
            checksum = candidate.get("checksum", "")
            if (not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_-]+", name)
                    or not isinstance(version, str) or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:[-+][A-Za-z0-9.-]+)?", version)
                    or not isinstance(checksum, str) or not re.fullmatch(r"[0-9a-f]{64}", checksum)
                    or candidate.get("archive") != f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
                    or (name, version) in identities):
                raise ValueError("hash citations: invalid evaluated archive locator or checksum")
            identities.add((name, version))
            values.add(checksum)
        return lambda value, _line: value in values
    if kind == "cargo-archive" and standing == "resolvable":
        packages = tomllib.loads(relative_file(root, rule["source"]).read_text())["package"]
        values = set()
        for package in packages:
            if "checksum" in package:
                if package.get("source") != "registry+https://github.com/rust-lang/crates.io-index":
                    raise ValueError("hash citations: unsupported Cargo registry locator")
                if not package.get("name") or not package.get("version"):
                    raise ValueError("hash citations: archive locator lacks package or version")
                values.add(package["checksum"])
        return lambda value, _line: value in values
    if kind == 'installation-notice-catalogue' and standing == 'recomputable':
        if rule.get('source') != 'ci/installation-notices.json' or rule.get('paths') != ['ci/installation-notices.json']:
            raise ValueError('hash citations: installation notice catalogue requires its exact input')
        from installation_inventory import catalogue, committed_lock, git, lock_packages, source_key
        commit = git(root, 'rev-parse', 'HEAD').decode().strip()
        entries = catalogue(root, commit=commit)
        locked = lock_packages(committed_lock(root, commit))
        if set(entries) != {source_key(package) for package in locked}:
            raise ValueError('hash citations: installation notice identity differs from lock')
        locked_by_key = {source_key(package): package for package in locked}
        values = set()
        def place(value):
            if isinstance(value, str) and re.fullmatch(r'(?:[0-9a-f]{40}|[0-9a-f]{64})', value):
                values.add(value)
        for (source, identity), entry in entries.items():
            expected = {'source', 'identity', 'review', 'evidence', 'owners'}
            if source == 'path':
                expected.add('path')
            elif source == 'git':
                expected.add('repository')
            if set(entry) != expected:
                raise ValueError(f'hash citations: unknown installation notice fields: {identity}')
            review = entry['review']
            typed = {'source_identity', 'inspection', 'selected_evidence', 'absence', 'required_owners'}
            typed |= {'declaration_projection', 'declaration_projection_sha256', 'scope', 'declarations'} if review.get('scope') == 'first-party-notice' else {'member_map', 'member_map_sha256', 'declarations'}
            if set(review) != typed:
                raise ValueError(f'hash citations: unknown installation review fields: {identity}')
            source_identity = review['source_identity']
            package = locked_by_key[(source, identity)]
            if source == 'registry' and source_identity.get('archive_sha256') != package['checksum']:
                raise ValueError(f'hash citations: installation archive checksum differs from lock: {identity}')
            if source == 'git' and source_identity.get('revision') != package['source'].rsplit('#', 1)[-1]:
                raise ValueError(f'hash citations: installation Git revision differs from lock: {identity}')
            for field in ('archive_sha256', 'revision', 'tree', 'tracked_tree'):
                place(source_identity.get(field))
            place(review.get('member_map_sha256'))
            place(review.get('declaration_projection_sha256'))
            for member in review.get('member_map', []):
                place(member['sha256'])
            for member in review.get('declaration_projection', {}).get('license_files', []):
                place(member['sha256'])
            for evidence in entry['evidence']:
                place(evidence['sha256'])
            for owner in entry['owners']:
                place(owner['sha256'])
                place(owner['asserted'].get('source_digest'))
                if 'parent' in owner:
                    place(owner['parent']['sha256'])
        return lambda value, _line: value in values
    if kind == "projection-pin" and standing == "recomputable":
        program = ast.parse(relative_file(root, rule["source"]).read_text())
        if not any(isinstance(node, ast.FunctionDef) and node.name == rule["function"] for node in program.body):
            raise ValueError("hash citations: projection producer is absent")
        pins = {}
        for name, source in rule["subjects"].items():
            relative_file(root, source)
            for node in program.body:
                if isinstance(node, ast.Assign) and any(isinstance(target, ast.Name) and target.id == name for target in node.targets):
                    pins[name] = ast.literal_eval(node.value)
        if set(pins) != set(rule["subjects"]) or rule["algorithm"] != "SHA-256 over the digest function's canonical JSON rows":
            raise ValueError("hash citations: incomplete projection recipe")
        return lambda value, line: any(value == pin and re.match(r"^" + re.escape(name) + r"\s*=", line) for name, pin in pins.items())
    if kind == "receiver-filter" and standing == "defined":
        # Linux UAPI: BPF_LD|BPF_W|BPF_ABS, BPF_JMP|BPF_JEQ|BPF_K,
        # BPF_RET|BPF_K, SECCOMP_RET_ERRNO|EPERM, SECCOMP_RET_ALLOW.
        return lambda value, _line: literal_integer(value) in {32, 21, 6, 327681, 2147418112}
    if kind == "byte" and standing == "defined":
        # ASCII controls, the two bytes excluded by UTF-8, the euro sign's UTF-8
        # encoding, and the pack's visible alternating-pair payload pattern.
        defined = {0, 1, 27, 31, 254, 255, *"€".encode("utf-8"), int("10100101", 2)}
        return lambda value, _line: value.startswith(("0x", "0X", "\\x")) and literal_integer(value) in defined
    if kind == "unicode" and standing == "defined":
        return lambda value, _line: value.startswith("\\u") and 0 <= literal_integer(value) <= 0x10ffff and not 0xd800 <= literal_integer(value) <= 0xdfff
    if kind == "cbor-header" and standing == "defined":
        return lambda value, _line: value.startswith(("0x", "0X")) and literal_integer(value) in {0, 23, 24, 25, 26, 27}
    if kind == "abnf" and standing == "defined":
        return lambda value, _line: value.startswith("%x") and all(0 <= int(part, 16) <= 127 for part in value[2:].split("-"))
    if kind == "fixture-pattern" and standing == "defined":
        patterns = rule["patterns"]
        if not patterns or any(pattern not in {"abc123", "abcdef", "abcdef123", "123456"} for pattern in patterns):
            raise ValueError("hash citations: fixture has no stated visible pattern")
        return lambda value, _line: value in patterns
    if kind == "null-hash" and standing == "defined":
        # The all-zero hash names no object; it declares an absence, never an identity.
        return lambda value, _line: value == "0" * 64
    if kind == "unicode-bound" and standing == "defined":
        return lambda value, _line: value in {"0x10ffff", "0xd800", "0xdfff"}
    raise ValueError(f"hash citations: no reader establishment for {rule['family']}")


def public_git_abbreviation(value, resolved):
    """An abbreviation needs exactly one already resolved full file-local identity."""
    return bool(re.fullmatch(r'[0-9a-f]{9,39}', value)) and sum(
        commit.startswith(value) for commit in resolved) == 1


def audit(root, paths, table):
    if list(table)[:2] != ["namespace", "version"] or table.get("namespace") != "org.peer-network.ci.hash-citations":
        raise ValueError("hash citations: expected namespace then version")
    if table.get("version") != [1, 0, 0] or any(type(part) is not int for part in table["version"]):
        raise ValueError("hash citations: unsupported version")
    rules = table["rows"]
    if not rules:
        raise ValueError("hash citations: no families declared")
    names = set()
    compiled = []
    for rule in rules:
        if any(not isinstance(rule.get(field), str) or not rule[field].strip() for field in ("family", "group", "measures", "producer", "establishment", "reader", "definition")):
            raise ValueError("hash citations: each family requires its accounting and reader fields")
        if rule["family"] in names or not rule.get("paths") or not all(isinstance(path, str) and path for path in rule["paths"]):
            raise ValueError("hash citations: duplicate family or absent paths")
        names.add(rule["family"])
        if rule['reader'] == 'numeric-registry' and rule['establishment'] == 'defined':
            compiled.append((rule, numeric_registry(root, rule)))
        else:
            compiled.append((rule, establish(root, rule)))
    findings = []
    used = set()
    count = 0
    for path in paths:
        full = relative_file(root, path)
        bound = [rule['family'] for rule, check in compiled
                 if isinstance(check, BoundVendorFiles) and path in check.files]
        if bound:
            used.update(bound)
            continue
        # Decode one byte to one character, so binary tracked content is scanned too.
        text = full.read_bytes().decode("latin1")
        scanned = json_number_mask(text) if path.endswith(".json") else text
        applicable = [(rule, check) for rule, check in compiled
                      if any(fnmatch.fnmatchcase(path, pattern) for pattern in rule['paths'])]
        numeric_checks = [(rule, check.get(path, {})) for rule, check in applicable
                          if rule['reader'] == 'numeric-registry']
        value_checks = [(rule, check) for rule, check in applicable if rule['reader'] != 'numeric-registry']
        lines = [(line, occurrences(scan)) for line, scan in zip(text.splitlines(), scanned.splitlines())]
        public_commits = {
            rule['family']: {match.group() for line, matches in lines
                             for match in matches
                             if re.fullmatch(r'[0-9a-f]{40}', match.group()) and check(match.group(), line)}
            for rule, check in value_checks if rule['reader'] == 'public-git'}
        for number, (line, candidates) in enumerate(lines, 1):
            numeric = [(rule, check.get(number)) for rule, check in numeric_checks]
            numeric = [(rule, span) for rule, span in numeric if span is not None]
            # Count even short decimal runs in these fields: a family's use does
            # not depend on an accidental collision with identity recognition.
            seen = {(match.start(), match.end()): match for match in candidates}
            for _, (start, end) in numeric:
                for match in re.finditer(r'[0-9]+', line):
                    if start <= match.start() and match.end() <= end:
                        seen[(match.start(), match.end())] = match
            for match in seen.values():
                value = match.group()
                count += 1
                matches = [rule["family"] for rule, check in value_checks if check(value, line)]
                matches.extend(family for family, commits in public_commits.items()
                               if public_git_abbreviation(value, commits))
                matches.extend(rule['family'] for rule, (start, end) in numeric
                               if start <= match.start() and match.end() <= end)
                if not matches:
                    findings.append(f"{path}:{number}: unaccounted hexadecimal value {value}")
                else:
                    used.update(matches)
        for match in occurrences(path):
            findings.append(f"{path}: hexadecimal pathname value needs an explicit path identity rule: {match.group()}")
    findings.extend(f"family {name}: describes no tracked value" for name in sorted(names - used))
    return findings, count


def check(root, paths):
    table = tomllib.loads((root / "ci/hash-citation-families.toml").read_text())
    findings, count = audit(root, paths, table)
    for finding in findings:
        print(finding)
    print(f"HASH-CITATIONS values={count} families={len(table['rows'])} findings={len(findings)}")
    return int(bool(findings))
