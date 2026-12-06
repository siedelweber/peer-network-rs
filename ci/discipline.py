"""Check universal bytes and first-party source disciplines."""

import pathlib
import shutil
import json
import os
import re
import subprocess
import sys
sys.dont_write_bytecode = True
import time
import tomllib


def git(*args):
    started = time.monotonic()
    result = subprocess.run(["git", *args], capture_output=True)
    print(f"git {args[0]} wall={time.monotonic() - started:.6f}s status={result.returncode}")
    return result


def absent(values, exclusions, ignore_case=False):
    failed = False
    for value in values:
        flags = ["-i"] if ignore_case else []
        result = git("grep", *flags, "-a", "-l", "-F", "-e", value, "--", ".", ":(exclude)target/**", ":(exclude).git/**", *exclusions)
        if result.returncode != 1:
            failed = True
            sys.stdout.buffer.write(result.stdout)
            sys.stderr.buffer.write(result.stderr)
            print("prohibited bytes found or search failed")
    return int(failed)


def rust_code(source):
    """Mask comments and literals without moving source offsets or newlines."""
    pattern = re.compile(r'//[^\n]*|/\*|(?:br|cr|r)(\#*)"|(?:b|c)?"|\'(?:\\.|[^\'\\\n])\'')
    chars = list(source)
    offset = 0
    while match := pattern.search(source, offset):
        start = match.start()
        end = match.end()
        token = match.group()
        if token == "/*":
            depth = 1
            while depth and end < len(source):
                if source.startswith("/*", end):
                    depth += 1
                    end += 2
                elif source.startswith("*/", end):
                    depth -= 1
                    end += 2
                else:
                    end += 1
        elif match.group(1) is not None:
            terminator = '"' + match.group(1)
            closing = source.find(terminator, end)
            end = len(source) if closing < 0 else closing + len(terminator)
        elif token.endswith('"'):
            while end < len(source):
                if source[end] == "\\":
                    end += 2
                elif source[end] == '"':
                    end += 1
                    break
                else:
                    end += 1
        for index in range(start, min(end, len(source))):
            if chars[index] != "\n":
                chars[index] = " "
        offset = end
    return "".join(chars)


def item_end(code, start):
    brackets = 0
    parentheses = 0
    for index in range(start, len(code)):
        token = code[index]
        brackets += (token == "[") - (token == "]")
        parentheses += (token == "(") - (token == ")")
        if brackets == parentheses == 0:
            if token == ";":
                return index + 1
            if token == "{":
                depth = 1
                end = index + 1
                while depth and end < len(code):
                    depth += (code[end] == "{") - (code[end] == "}")
                    end += 1
                return end
    return len(code)


def test_item_ranges(code):
    pattern = r"#\s*!?\s*\[\s*(?:cfg(?:_attr)?\s*\([^]]*\btest\b[^]]*\)|test)\s*\]"
    ranges = []
    for match in re.finditer(pattern, code):
        end = len(code) if "!" in match.group()[:match.group().index("[")] else item_end(code, match.end())
        ranges.append((match.start(), end))
    return ranges


def support_item_ranges(source, code):
    from testkit_guard import FEATURE_CLASSES
    features = {name for rows in FEATURE_CLASSES.values() for name, kind in rows.items() if kind == 'development-only'}
    ranges = []
    for match in re.finditer(r'#\s*!?\s*\[\s*cfg(?:_attr)?\s*\([^]]*\)\s*\]', code):
        if features.intersection(re.findall(r'\bfeature\s*=\s*"([^"]+)"', source[match.start():match.end()])):
            end = len(code) if '!' in match.group().split('[')[0] else item_end(code, match.end())
            ranges.append((match.start(), end))
    return ranges


def test_sources(sources, include_support=False):
    edges = []
    marked = {path for path in sources if any(part in {"tests", "harness", "harnesses"} for part in path.parts)}
    for path, source in sources.items():
        code = rust_code(source)
        ranges = test_item_ranges(code) + (support_item_ranges(source, code) if include_support else [])
        bases = [path.parent]
        if path.stem not in {"lib", "main", "mod"}:
            bases.append(path.with_suffix(""))
        for match in re.finditer(r"\bmod\s+(\w+)\s*([;{])", code):
            if match.group(2) != ";":
                continue
            inline = []
            for parent in re.finditer(r"\bmod\s+(\w+)\s*\{", code[:match.start()]):
                if item_end(code, parent.end() - 1) > match.start():
                    inline.append(parent.group(1))
            explicit = re.search(r'#\s*\[\s*path\s*=\s*"([^"\n]+)"\s*\](?:\s|#\[[^]]*\])*$', source[:match.start()])
            candidates = []
            for base in bases:
                directory = base.joinpath(*inline)
                if explicit:
                    candidates.append(directory / explicit.group(1))
                else:
                    candidates.extend([directory / (match.group(1) + ".rs"), directory / match.group(1) / "mod.rs"])
            is_test = any(start <= match.start() < end for start, end in ranges)
            edges.extend((path, target, is_test) for target in candidates if target in sources)
    while True:
        added = {target for source, target, conditional in edges if conditional or source in marked} - marked
        if not added:
            return marked
        marked.update(added)


SECRET_EXITS = {"expose_bytes", "expose_storage", "expose_field", "expose_text", "expose_port", "expose_auth", "expose_secret", "expose_secret_mut", "init_with_mut", "init_with", "try_init_with", "write_protected"}


def exposure_sites(path, source):
    """Inventory explicit exits; semantic copies and consumer lifetimes remain reviewed."""
    code = rust_code(source)
    functions = []
    for match in re.finditer(r"\bfn\s+(\w+)\b", code):
        start = source.rfind("\n", 0, match.start()) + 1
        # Comments and attributes immediately before the smallest function item.
        prefix = source[:start].splitlines(keepends=True)
        header = []
        while prefix and (prefix[-1].lstrip().startswith(("//", "#[")) or not prefix[-1].strip()):
            header.insert(0, prefix.pop())
        if not re.fullmatch(r"\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?", code[start:match.start()]):
            header = []
        functions.append((match.start(), item_end(code, match.end()), match.group(1), "".join(header)))
    rows = []
    findings = []
    grouped = {}
    pattern = r"\b(?:" + "|".join(sorted(SECRET_EXITS)) + r")\b"
    for match in re.finditer(pattern, code):
        # Imports name the trait, not the method; method definitions are not exits.
        if re.search(r"\bfn\s*$", code[:match.start()]):
            continue
        parents = [item for item in functions if item[0] < match.start() < item[1]]
        if not parents:
            findings.append(f"secret exit outside a function at line {source[:match.start()].count(chr(10)) + 1}")
            continue
        owner = max(parents, key=lambda item: item[0])
        grouped.setdefault(owner, []).append(match)
    for (_, _, name, header), calls in grouped.items():
        labels = re.findall(r"\(´\[PEERNETWORK-(cav:observe:secret-[a-z0-9-]+)\]´\)", header)
        reasons = dict((label, reason) for reason, label in re.findall(
            r"// Caveat: ([^\n]+)\n\s*// \(´\[PEERNETWORK-(cav:observe:secret-[a-z0-9-]+)\]´\)", header))
        allowed = re.search(r"#\[allow\(clippy::disallowed_methods\)\]", header)
        justified = re.search(r"// Justified: [^\n]+\.\n\s*#\[allow\(clippy::disallowed_methods\)\]", header)
        if not allowed or not justified or len(labels) != len(calls) or len(set(labels)) != len(labels) or set(reasons) != set(labels):
            findings.append(f"secret exits in {name} require one unique Caveat label per exit and a justified item-local allow")
        for index, call in enumerate(calls):
            label = labels[index] if index < len(labels) else None
            citation = re.match(r"\s*(?:\(\s*)?/\* \(´\[PEERNETWORK-(cav:observe:secret-[a-z0-9-]+)\]´\) \*/", source[call.end():])
            if not citation or citation.group(1) != label:
                findings.append(f"secret exit in {name} lacks its own site citation")
            rows.append({"path": str(path), "item": name, "line": source[:call.start()].count("\n") + 1,
                         "method": call.group(), "label": label, "reason": reasons.get(label, '').rstrip('.')})
    if re.search(r"\bSerializableSecret\b", code):
        findings.append("secret serialization is not admitted; use a labelled explicit exposure boundary")
    return rows, findings


def redirected_streams(code):
    """Recognize explicit child sinks; unknown sinks and inheritance fail closed."""
    for match in reversed(list(re.finditer(r'\.(stdout|stderr)\s*\(', code))):
        depth = 1
        end = match.end()
        while end < len(code) and depth:
            depth += (code[end] == '(') - (code[end] == ')')
            end += 1
        argument = code[match.end():end-1].strip()
        pipe = r'(?:std\s*::\s*process\s*::\s*)?Stdio\s*::\s*(?:piped|null)\s*\(\s*\)'
        file = r'(?:std\s*::\s*fs\s*::\s*)?File\s*::\s*(?:create|open)\s*\(.*\)\s*(?:\.\s*unwrap\s*\(\s*\)|\?)'
        if depth == 0 and re.fullmatch(pipe+'|'+file, argument, re.S):
            # Leave the argument visible: a forbidden parent-stream access or
            # print nested inside a file expression must still be rejected.
            start, stop = match.span(1)
            code = code[:start] + ' '*(stop-start) + code[stop:]
    return code


def compile_time_path_findings(path, source, forced_test=False):
    """Reject path-producing compile-time macros in tests, except embedded bytes."""
    code = rust_code(source)
    ranges = test_item_ranges(code) + support_item_ranges(source, code)
    whole = forced_test or any(part in {'tests', 'harness', 'harnesses'} for part in path.parts)
    whole |= path.parts[:3] == ('packages', 'testkit', 'src')
    def end_of_macro(start):
        pairs = {'(': ')', '[': ']', '{': '}'}
        stack = []
        for offset in range(start, len(code)):
            char = code[offset]
            if char in pairs: stack.append(pairs[char])
            elif stack and char == stack[-1]:
                stack.pop()
                if not stack: return offset + 1
        return len(code)
    embedded = [(m.start(), end_of_macro(m.end()-1)) for m in re.finditer(r'\binclude_(?:str|bytes)\s*!\s*[({\[]', code)]
    names = {'env', 'option_env', 'file'}
    for match in re.finditer(r'\b(?:env|option_env|file)\s+as\s+(\w+)', code):
        names.add(match.group(1))
    findings = []
    for match in re.finditer(r'\b('+ '|'.join(sorted(names)) +r')\s*!\s*[({\[]', code):
        if not whole and not any(start <= match.start() < end for start, end in ranges): continue
        if any(start < match.start() < end for start, end in embedded): continue
        arguments = source[match.end():end_of_macro(match.end()-1)-1].strip()
        literal = re.fullmatch(r'(?:r(\#*)"([A-Za-z_0-9-]+)"\1|"([A-Za-z_0-9-]+)")\s*,?', arguments)
        variable = (literal.group(2) or literal.group(3)) if literal else None
        metadata = {'CARGO_PKG_NAME', 'CARGO_PKG_VERSION', 'CARGO_PKG_VERSION_MAJOR',
                    'CARGO_PKG_VERSION_MINOR', 'CARGO_PKG_VERSION_PATCH', 'CARGO_PKG_VERSION_PRE',
                    'CARGO_PKG_AUTHORS', 'CARGO_PKG_DESCRIPTION', 'CARGO_PKG_HOMEPAGE',
                    'CARGO_PKG_REPOSITORY', 'CARGO_PKG_LICENSE', 'CARGO_PKG_RUST_VERSION'}
        if match.group(1) not in {'env', 'option_env'} or variable not in metadata:
            findings.append(f'compile-time test path at line {source[:match.start()].count(chr(10))+1}; use the runtime test-support resolver')
    return findings


def source_findings(path, source, mode, forced_test=False, forced_support=False):
    code = rust_code(source)
    if mode == "printing":
        code = redirected_streams(code)
        # Record 004 assigns these exact stream/exit boundaries to the shared
        # emitter and child-byte relay. Other calls, imports and print macros
        # remain prohibited even inside these items.
        boundaries = {
            "packages/execwrap/src/lib.rs": {"run_observed": r"io\s*::\s*(?:stdout|stderr)"},
            # The harness-free allocation target owns only nextest discovery,
            # under amend:output:test-harness-protocol, outside its profiler.
            "packages/wallet/tests/allocation.rs": {"list_case": r"std\s*::\s*io\s*::\s*stdout"},
        }
        for match in reversed(list(re.finditer(r"\bfn\s+(\w+)\b", code))):
            allowed = boundaries.get(path.as_posix(), {}).get(match.group(1))
            if allowed:
                end = item_end(code, match.end())
                item = re.sub(allowed + r"(?=\s*\()", lambda found: " " * len(found.group()), code[match.end():end])
                code = code[:match.end()] + item + code[end:]
        # Reject the imported names as well as calls, so aliases cannot hide them.
        pattern = r"\b(?:print|println|eprint|eprintln|dbg)\s*!|\b(?:exit|stdout|stderr|inherit)\s*(?:\(|\bas\b)|\b(?:process|io)\s*::\s*(?:exit|stdout|stderr)\b"
        imports = re.finditer(r"\buse\s+[^;]+;", code)
        forbidden_import = any(re.search(r"\b(?:exit|stdout|stderr|print|println|eprint|eprintln|dbg)\b|\b(?:process|io)\s*::\s*\*", item.group()) for item in imports)
        # A method definition declares a name; it is not a process-exit call.
        # Skip only that token, so calls and printing in its body still refuse.
        forbidden_call = any(
            not (match.group().startswith('exit') and re.search(r"\bfn\s+$", code[:match.start()]))
            for match in re.finditer(pattern, code)
        )
        return ["uncontrolled printing, stream handle or exit"] if forbidden_import or forbidden_call else []
    findings = compile_time_path_findings(path, source, forced_test or forced_support)
    test_ranges = test_item_ranges(code)
    for match in re.finditer(r"#\s*(!?)\s*\[([^]]*)\]", code, re.S):
        body = match.group(2)
        suppressions = list(re.finditer(r"\b(?:allow|expect)\s*\(([^()]*)\)", body))
        if not suppressions:
            continue
        preceding = source[:match.start()].rstrip().splitlines()
        justified = bool(preceding and re.fullmatch(r"\s*// Justified: .+\.\s*", preceding[-1]))
        test_tree = forced_test or any(part in {"tests", "harness", "harnesses"} for part in path.parts)
        test_tree |= any(start <= match.start() < end for start, end in test_ranges)
        following = code[match.end():]
        test_tree |= bool(re.match(r"\s*#\[\s*(?:test|cfg\s*\([^]]*\btest\b)", following))
        item_follows = bool(re.match(r"\s*(?:#\[[^]]+\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:fn|struct|enum|impl|trait|const|static|type|mod)\b", following))
        names = suppressions[0].group(1).strip()
        # This one inventoried production mechanism requires Rust's reason form.
        # The complete source/register join below checks each item and unsafe block.
        home_expect = (path.as_posix() == 'packages/secret-home/src/lib.rs'
                       and re.fullmatch(r'\s*expect\s*\(\s*unsafe_code\s*,\s*reason\s*=\s*\)\s*', body)
                       and not match.group(1) and not test_tree and justified
                       and re.match(r'\s*fn\s+(?:map|protect|lock|bytes|unlock|unmap)\s*\(', following))
        if home_expect:
            continue
        named = bool(re.fullmatch(r"[a-z_][a-z_0-9]*(?:::[a-z_][a-z_0-9]*)?(?:\s*,\s*[a-z_][a-z_0-9]*(?:::[a-z_][a-z_0-9]*)?)*\s*,?", names))
        groups = {"warnings", "unused", "all", "pedantic", "nursery", "complexity", "correctness", "perf", "style", "suspicious", "deprecated_safe", "future_incompatible", "let_underscore", "nonstandard_style", "rust_2018_compatibility", "rust_2018_idioms", "rust_2021_compatibility", "rust_2024_compatibility"}
        named &= not any(name.strip().split("::")[-1] in groups for name in names.split(","))
        conditional = bool(re.search(r"\bcfg_attr\b", body))
        fixture_exit = (names == "clippy::disallowed_methods" and
                        "// Fixture-only secret boundary:" in source[:match.start()].split("\n\n")[-1] and
                        bool(re.match(r"\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\b", following)))
        if match.group(1) or conditional or (test_tree and not fixture_exit) or not justified or not named or not item_follows:
            findings.append("suppression is not a justified named production-item attribute")
    findings.extend(exposure_sites(path, source)[1])
    return findings


def credential_receiver_findings(sources):
    """Confine acquisition and the operations-only public home surface."""
    home = pathlib.Path('packages/secret-home/src/delivery.rs')
    findings = []
    calls = []
    for path, source in sources.items():
        code = rust_code(source)
        for match in re.finditer(r'\b(?:pidfd_getfd|ForeignRawFd)\b', code):
            calls.append((path, match.group(), match.start()))
        if re.search(r'\buse\s+rustix\s*::\s*process\s*::\s*\*', code):
            findings.append(f'{path}: foreign-number interfaces cannot be imported by wildcard')
    if len(calls) != 1 or calls[0][:2] != (home, 'pidfd_getfd'):
        return findings + ['foreign-number census requires the one named acquisition call']
    code = re.sub(r'\s+', '', rust_code(sources[home]))
    required = (
        'fn duplicate(process:&OwnedFd,number:i32)',
        'rustix::process::pidfd_getfd(process,number,PidfdGetfdFlags::empty())',
        'rustix::process::pidfd_open(rustix::process::getpid(),PidfdFlags::empty())',
        'duplicate(&process,3)',
        'duplicate(&process,4)',
        'ifATTEMPTED.swap(true,Ordering::SeqCst)',
    )
    for expression in required:
        if re.sub(r'\s+', '', expression) not in code:
            findings.append('named acquisition invariant missing: '+expression)
    if len(re.findall(r'duplicate\(', code)) != 3:
        findings.append('named acquisition requires only its two fixed duplicate calls')
    if re.search(r'pub(?:\([^)]*\))?fnduplicate\(', code):
        findings.append('named acquisition duplicate helper must remain private')
    entry = re.search(r'pubfnacquire_receivers\(\)->Result<\(PasswordReceiver,VerifierReceiver\),AcquisitionError>\{', code)
    expected = 'pubfnacquire_receivers()->Result<(PasswordReceiver,VerifierReceiver),AcquisitionError>{ifATTEMPTED.swap(true,Ordering::SeqCst){returnErr(AcquisitionError::InvalidConvention);}acquire()}'
    if entry is None or not code[entry.start():].startswith(expected) or len(re.findall(r'\bacquire\b', rust_code(sources[home]))) != 2:
        findings.append('private acquisition requires the sole latched tail call')
    module_code = rust_code(sources[home])
    test_ranges = [(match.start(), item_end(module_code, match.end()))
                   for match in re.finditer(r'#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]', module_code)]
    if any(not any(start <= match.start() < end for start, end in test_ranges)
           for match in re.finditer(r'\bmod\s+(?:r#)?\w+\s*[;{]', module_code)):
        findings.append('named delivery forbids non-test child modules')
    public = re.findall(r'\bpub(?:\([^)]*\))?\s+(?:(?:async|const|unsafe)\s+)?(?:(?:fn|struct|enum|type|mod|use|static|const|trait)\s+)?(\w+)', rust_code(sources[home]))
    if sorted(public) != sorted(('AcquisitionError', 'PasswordReceiver', 'VerifierReceiver', 'acquire_receivers', 'DeliveryError', 'accepted', 'kind', 'DeliveryFailure', 'deliver_password', 'deliver_verifier')):
        findings.append('named delivery public item roster differs')
    generator = pathlib.Path('packages/credential-generator/src/main.rs')
    lib = pathlib.Path('packages/secret-home/src/lib.rs')
    home_tests = {p for p in test_sources(sources) if p.is_relative_to(home.parent.parent)}
    for path, source in sources.items():
        if path in home_tests:
            continue
        code = rust_code(source)
        if path == home:
            code = re.sub(r'pub\s+fn\s+acquire_receivers\b', 'pub fn ', code, count=1)
        if path == lib:
            code = code.replace('pub use delivery::{AcquisitionError, DeliveryError, DeliveryFailure, PasswordReceiver, VerifierReceiver, acquire_receivers};', '')
        if path == generator:
            code = re.sub(r'(fn\s+main\s*\(\s*\)\s*->\s*ExitCode\s*\{\s*cli_common::select_observation_policy_or_exit\(\s*\);\s*cli_common::install_json_panic_hook\(\s*\);\s*let\s+receivers\s*=\s*)pn_secret_home::acquire_receivers\(\);', r'\1permitted_entry();', code, count=1)
        if re.search(r'\bacquire_receivers\b', code):
            findings.append(f'{path}: acquisition reference outside the sole first entry or owning tests')
        roles = r'\b(?:PasswordReceiver|VerifierReceiver)\b'
        for match in re.finditer(r'\bimpl\b[^{}]*\{', code):
            header = match.group()
            if re.search(roles, header) and not (path == home and re.fullmatch(r'impl\s+std::fmt::Debug\s+for\s+(?:PasswordReceiver|VerifierReceiver)\s*\{', header)):
                findings.append(f'{path}: receiver conversion or duplication implementation refuses')
        if re.search(r'\btype\b[^;]*'+roles, code) or re.search(roles+r'\s+as\s+\w+', code):
            findings.append(f'{path}: receiver alias refuses')
        for match in re.finditer(r'\bpub(?:\([^)]*\))?\s+fn\s+(\w+)\b[^{};]*?->([^{};]*)', code):
            if re.search(roles, match.group(2)):
                findings.append(f'{path}: public receiver-producing constructor refuses')
        if path == home:
            for role in ('PasswordReceiver','VerifierReceiver'):
                if not re.search(r'pub struct '+role+r'\(File\);', code):
                    findings.append('receiver constructor must remain private: '+role)
                if re.search(r'#\[derive\([^]]*\)\]\s*pub struct '+role, code):
                    findings.append('receiver derived implementation refuses: '+role)
    if generator in sources:
        entry = re.sub(r'\s+', '', rust_code(sources[generator]))
        prefix = 'fnmain()->ExitCode{cli_common::select_observation_policy_or_exit();cli_common::install_json_panic_hook();letreceivers=pn_secret_home::acquire_receivers();'
        if prefix not in entry:
            findings.append('generator acquisition lacks its closed non-descriptor prefix')
    root = sources.get(lib, '')
    root_code = rust_code(root)
    public = re.findall(r'\bpub(?:\([^)]*\))?\s+(?:(?:async|const|unsafe)\s+)?(?:(?:fn|struct|enum|type|mod|use|static|const|trait)\s+)?(\w+)', root_code)
    expected_public = ('delivery', 'Error', 'OperationsProtection', 'for_credential', 'credential',
                       'CredentialError', 'OperationsCredential', 'complete')
    if sorted(public) != sorted(expected_public):
        findings.append('secret home root public item roster differs from operations-only surface')
    expected_reexport = 'pub use delivery::{AcquisitionError, DeliveryError, DeliveryFailure, PasswordReceiver, VerifierReceiver, acquire_receivers};'
    if root.count(expected_reexport) != 1 or len(re.findall(r'\bpub\s+use\b', root_code)) != 1:
        findings.append('secret home public receiver/error re-export differs')
    if not re.search(r'pub\s+struct\s+OperationsProtection\s*\(\s*Protection\s*\)\s*;', root_code):
        findings.append('operations protection requires one private mechanism field')
    carrier = re.search(r'pub\s+struct\s+OperationsCredential\s*\{[^}]*\}', root_code)
    if carrier is None or re.search(r'\bpub\s+', carrier.group()[carrier.group().index('{'):]):
        findings.append('operations credential fields must remain private')

    def public_methods(code, name):
        methods = []
        for match in re.finditer(r'\bimpl\s+' + name + r'\s*\{', code):
            body = code[match.start():item_end(code, match.start())]
            methods.extend(re.findall(r'\bpub\s+fn\s+(\w+)\s*\(', body))
        return methods

    if sorted(public_methods(root_code, 'OperationsProtection')) != ['credential', 'for_credential']:
        findings.append('operations protection public method roster differs')
    operations_methods = public_methods(root_code, 'OperationsCredential') + public_methods(module_code, 'OperationsCredential')
    if sorted(operations_methods) != ['complete', 'deliver_password', 'deliver_verifier']:
        findings.append('operations credential public method roster differs')
    for name in ('Protection', 'Home', 'Staging'):
        if public_methods(root_code, name):
            findings.append(f'generic {name} has a public method')
    for pattern, description in (
            (r'#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*struct\s+Staging\b', 'staging'),
            (r'#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*fn\s+generate\b', 'arbitrary generation'),
            (r'#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*fn\s+import\b', 'fixture import')):
        if len(re.findall(pattern, root_code)) != 1:
            findings.append(f'generic {description} must be exact-test-only')
    if re.search(r'\bimpl\s+(?:From|Into|TryFrom|TryInto|Deref|DerefMut|AsRef|AsMut|Borrow|BorrowMut|Clone|Copy)\b[^{}]*\b(?:OperationsProtection|OperationsCredential)\b', root_code):
        findings.append('operations carrier conversion or extraction implementation refuses')
    for path, source in sources.items():
        if path.is_relative_to(lib.parent.parent) or path == generator or path in home_tests:
            continue
        if re.search(r'\b(?:OperationsProtection|OperationsCredential)\b', rust_code(source)):
            findings.append(f'{path}: operations home reference outside its owning package or generator')
    return findings


def credential_fixture_findings(sources):
    """Read host Rust sources and its exact test entry; resolver owns environment access."""
    normalized = {str(path): source for path, source in sources.items()}
    entry = normalized.get('packages/host/src/lib.rs', '')
    fixture = normalized.get('packages/host/src/credential_fixture.rs', '')
    findings = []
    if '#[cfg(test)]\nmod credential_fixture;' not in entry or re.search(r'pub(?:\([^)]*\))?\s+(?:fn|mod|struct|enum)', fixture):
        findings.append('credential fixture requires a private exact test module')
    expected = ('let root = runtime_path(RuntimePath::Workspace(""))?;\n'
                '    let executable = runtime_path(RuntimePath::Executable("pn-credential-generator"))?;\n'
                '    bound_executable(&root, &executable)?;')
    if fixture.count(expected) != 1 or fixture.count('RuntimePath::Executable(') != 1 or fixture.count('fn bound_executable(') != 1:
        findings.append('credential artifact requires its host-owned binding after the sole executable resolver call')
    for path, source in normalized.items():
        if path not in {'packages/host/src/credential_fixture.rs', 'packages/credential-generator/tests/process.rs'} and (
                'CARGO_BIN_EXE_pn-credential-generator' in source or
                'RuntimePath::Executable("pn-credential-generator")' in source):
            findings.append('credential executable reference outside its closed test owners')
        if not path.startswith('packages/host/'):
            continue
        if re.search(r'(?:var|var_os)\s*\(\s*"CARGO_BIN_EXE', source) or re.search(r'\bvars(?:_os)?\s*\(', source):
            findings.append('host executable variable may only be read by the runtime resolver')
        if path != 'packages/host/src/credential_fixture.rs' and ('RuntimePath::Executable' in source or 'CARGO_BIN_EXE_pn-credential-generator' in source):
            findings.append('credential artifact reference outside private host test module')
    return findings


def credential_model_findings(sources, manifest):
    """Keep administrator and supervisor models outside the installed binary."""
    root = pathlib.Path('packages/credential-generator')
    main = root/'src/main.rs'
    findings = []
    if (manifest.get('lib')
            or manifest.get('features') != {'debug-observation': ['cli-common/debug-observation']}
            or manifest.get('package', {}).get('autotests') is not False):
        findings.append('credential models require a sole binary with only the reviewed observation forwarder')
    if manifest.get('bin') != [{'name': 'pn-credential-generator', 'path': 'src/main.rs'}]:
        findings.append('credential generator target roster differs')
    entry = sources.get(main, '')
    code = rust_code(entry)
    boundary = re.search(r'\bfn\s+entry\s*\(', code)
    if boundary is None:
        findings.append('credential terminal entry is missing')
    else:
        end = item_end(code, boundary.start())
        body = re.sub(r'\s+', '', code[boundary.start():end])
        if not body.endswith('terminal(&mutProduction{password:Some(password),verifier:Some(verifier),credential:None,protection,})}') and not body.endswith('terminal(&mutProduction{password:Some(password),verifier:Some(verifier),credential:None,protection})}'):
            findings.append('credential terminal entry performs work after the terminal lifecycle')
    declaration = '#[cfg(test)]\nmod tests;'
    if entry.count(declaration) != 1:
        findings.append('credential model entry is not the exact private test-only module')
    catalogue = '#[path = "../../../ci/generated/records_operations.rs"]\nmod compiled_records_operations;'
    if entry.count(catalogue) != 1:
        findings.append('credential entry requires the shared operation catalogue once')
    remaining = entry.replace(declaration, '').replace(catalogue, '')
    if re.search(r'\b(?:include|include_str|include_bytes)\s*!|\bmod\s+\w+\s*;', rust_code(remaining)):
        # The package documentation is a literal include_str attribute, not a
        # model source entry. Its text is excluded by rust_code's literal mask.
        stripped = re.sub(r'#!\[doc\s*=\s*include_str!\([^)]*\)\]', '', rust_code(remaining))
        if re.search(r'\b(?:include|include_str|include_bytes)\s*!|\bmod\s+\w+\s*;', stripped):
            findings.append('credential production source admits another module or include')
    for path, source in sources.items():
        if path.is_relative_to(root/'src') and path not in {main, root/'src/tests.rs'}:
            findings.append('credential production source roster differs')
        if path.is_relative_to(root/'tests/models') and re.search(r'\bpub\b', rust_code(source)):
            findings.append('credential model is exported')
    if manifest.get('test') != [{'name': 'models', 'path': 'tests/models.rs'}, {'name': 'process', 'path': 'tests/process.rs'}]:
        findings.append('credential model target roster differs')
    if sources.get(root/'tests/models.rs') != '#[path = "models/completion.rs"]\nmod completion;\n#[path = "models/publication.rs"]\nmod publication;\n#[path = "models/reconciliation.rs"]\nmod reconciliation;\n':
        findings.append('credential model root differs')
    return findings


def unsafe_inventory(sources, rows):
    """Join every first-party unsafe block to the closed owning-mapping mechanism."""
    path = pathlib.Path('packages/secret-home/src/lib.rs')
    calls = {'map': 'rustix::mm::mmap_anonymous', 'protect': 'rustix::mm::madvise',
             'lock': 'rustix::mm::mlock', 'bytes': 'std::slice::from_raw_parts_mut',
             'unlock': 'rustix::mm::munlock', 'unmap': 'rustix::mm::munmap'}
    findings, observed = [], []
    keys = [(row.get('path'), row.get('function')) for row in rows]
    if len(set(keys)) != len(keys) or set(keys) != {(str(path), name) for name in calls}:
        findings.append('unsafe inventory is not the six declared mapping sites')
    by_key = dict(zip(keys, rows))
    normalize = lambda value: re.sub(r'\s+', '', re.sub(r',\s*\)', ')', value))
    for file, source in sources.items():
        code = rust_code(source)
        methods = [(m, item_end(code, m.end())) for m in re.finditer(r'\bfn\s+(\w+)\b', code)]
        for token in re.finditer(r'\bunsafe\b', code):
            enclosing = [(m, end) for m, end in methods if m.start() < token.start() < end]
            if file != path or not enclosing or not re.match(r'\s*\{', code[token.end():]):
                findings.append(f'{file}: unsafe outside a declared private mapping block')
                continue
            method, end = enclosing[-1]
            name = method.group(1)
            row = by_key.get((str(file), name))
            if row is None:
                findings.append(f'{file}: undeclared unsafe site {name}')
                continue
            opening = code.index('{', token.end())
            closing = item_end(code, opening)
            expression = source[opening+1:closing-1].strip()
            prefix = source[:method.start()]
            attribute = re.search(r'#\[expect\(unsafe_code,\s*reason\s*=\s*"[^"\n]+"\)\]\s*$', prefix)
            comment = source[method.end():token.start()]
            valid = (set(row) == {'path','function','label','expression','safety'}
                     and attribute is not None
                     and expression.startswith(calls[name] + '(')
                     and normalize(expression) == normalize(row['expression'])
                     and '// SAFETY: '+row['safety'] in comment
                     and '(´[PEERNETWORK-'+row['label']+']´)' in comment)
            if not valid:
                findings.append(f'{file}: mapping safety argument, expression or item permission differs: {name}')
            observed.append((str(file), name))
    if sorted(observed) != sorted(keys):
        findings.append('unsafe sites differ from the inventory')
    return findings


def exposure_reason(reason):
    # A source-local PEERNETWORK citation renders as the record's local Markdown citation.
    rendered = re.sub(r"\(´\[PEERNETWORK-([a-z][a-z0-9:-]+)\]´\)", r"(`\1`)", reason)
    return ' '.join(rendered.strip().rstrip('.').casefold().split())


def exposure_registry_findings(sites, register):
    expected = {row["label"]: (row["path"], row["function"], row["method"]) for row in register}
    actual = {row["label"]: (row["path"], row["item"], row["method"]) for row in sites}
    if len(expected) != len(register) or len(actual) != len(sites) or expected != actual:
        return ["secret exposure register differs from sites: " + str(sorted(set(expected.items()) ^ set(actual.items()), key=str))]
    for entries in (sites, register):
        reasons = {}
        for row in entries:
            reason = exposure_reason(row.get('reason', ''))
            if not reason:
                return ['secret exposure lacks its per-exit reason: '+row['label']]
            if reason in reasons:
                return ['secret exposure reason reused across exits: '+reasons[reason]+' and '+row['label']]
            reasons[reason] = row['label']
    registered = {row['label']: exposure_reason(row['reason']) for row in register}
    for row in sites:
        if exposure_reason(row['reason']) != registered[row['label']]:
            return ['secret exposure source/register reason differs: '+row['label']]
    return []


def inherits_lints(manifest):
    return manifest.get("lints") == {"workspace": True}


HTTP_ROOTS = {"hyper", "tower", "hyper-util", "http-body-util", "http"}


def http_admission_findings(metadata, rows):
    """Check the active HTTP dependency graph against the admitted feature ceiling."""
    admitted = {(row["name"], row["version"]): set(row["features"]) for row in rows}
    packages = {row["id"]: row for row in metadata["packages"]}
    nodes = {row["id"]: row for row in metadata["resolve"]["nodes"]}
    pending = [key for key, row in packages.items() if row["name"] in HTTP_ROOTS]
    visited = set()
    findings = []
    while pending:
        key = pending.pop()
        if key in visited:
            continue
        visited.add(key)
        package, node = packages[key], nodes[key]
        identity = (package["name"], package["version"])
        if identity not in admitted:
            findings.append(f"HTTP dependency is not admitted: {identity}")
        elif not set(node["features"]) <= admitted[identity]:
            findings.append(f"HTTP dependency features exceed admission: {identity}: {sorted(set(node['features']) - admitted[identity])}")
        pending.extend(dep["pkg"] for dep in node.get("deps", [])
                       if any(kind["kind"] != "dev" for kind in dep["dep_kinds"]))
    return findings, len(visited)


def check_http_admission(root):
    rows = tomllib.loads((root / "docs/inputs/http-dependencies.toml").read_text())["rows"]
    declarations = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["dependencies"]
    for name in HTTP_ROOTS:
        version = next(row["version"] for row in rows if row["name"] == name)
        if declarations.get(name) != {"version": "=" + version, "default-features": False}:
            raise ValueError(f"workspace HTTP declaration differs from admission: {name}")
    start = time.monotonic()
    result = subprocess.run(["cargo", "metadata", "--format-version=1", "--locked"], cwd=root, capture_output=True, text=True, check=True)
    metadata = json.loads(result.stdout)
    findings, active = http_admission_findings(metadata, rows)
    secret_findings = secret_dependency_findings(metadata)
    print(f"SECRET-LIBRARY reviewed=0.10.3 serde=disabled findings={len(secret_findings)}")
    findings.extend(secret_findings)
    for finding in findings:
        print(finding)
    print(f"HTTP-ADMISSION admitted={len(rows)} active={active} findings={len(findings)} wall={time.monotonic() - start:.6f}s")
    if findings:
        raise ValueError("HTTP dependency admission failed")


def secret_dependency_findings(metadata):
    nodes = {row["id"]: row for row in metadata["resolve"]["nodes"]}
    return ["secrecy exit review requires version 0.10.3 without serde" for package in metadata["packages"]
            if package["name"] == "secrecy" and
            (package["version"] != "0.10.3" or "serde" in nodes[package["id"]]["features"])]


def vendor_packages(root):
    """The declared vendor boundary includes members and excluded registry patches."""
    manifest = tomllib.loads((root / 'Cargo.toml').read_text())
    rows = tomllib.loads((root / 'ci/vendor-packages.toml').read_text())['packages']
    members = manifest.get('workspace', {}).get('members', [])
    excluded = manifest.get('workspace', {}).get('exclude', [])
    patches = manifest.get('patch', {}).get('crates-io', {})
    paths = set()
    names = set()
    sidecars = set()
    for row in rows:
        path, name = row['path'], row['name']
        if not path.startswith('vendor/') or any(p in ('', '.', '..') for p in path.split('/')):
            raise ValueError('vendor path must be normalized: ' + path)
        if path in paths or name in names:
            raise ValueError('duplicate vendor declaration')
        paths.add(path); names.add(name)
        package = tomllib.loads((root / path / 'Cargo.toml').read_text())['package']
        if (package['name'], package['version']) != (name, row['version']):
            raise ValueError('vendor package identity differs: ' + path)
        if row['mode'] == 'member':
            if path not in members:
                raise ValueError('vendor member is not a member: ' + path)
        elif row['mode'] == 'patch':
            if path in members or path not in excluded:
                raise ValueError('vendor patch must be excluded: ' + path)
            if patches.get(name) != {'path': path}:
                raise ValueError('vendor patch is not routed: ' + name)
        else:
            raise ValueError('unknown vendor mode')
        if row.get('patch_file'):
            if row['mode'] != 'patch' or row['patch_file'] != path + '.patch':
                raise ValueError('vendor patch sidecar must be beside its package')
            sidecars.add(root / row['patch_file'])
    for name, patch in patches.items():
        if isinstance(patch, dict) and patch.get('path', '').startswith('vendor/'):
            if not any(r['name'] == name and r['path'] == patch['path'] and r['mode'] == 'patch' for r in rows):
                raise ValueError('undeclared vendor patch: ' + name)
    for path in members:
        if path.startswith('vendor/') and path not in paths:
            raise ValueError('undeclared vendor member: ' + path)
    for path in (root / 'vendor').rglob('*'):
        if path.is_symlink() or (path.is_file() and path not in sidecars and not any(path.is_relative_to(root / p) for p in paths)):
            raise ValueError('undeclared vendor file: ' + str(path))
    return rows


def vendor_members(root):
    if not (root / 'vendor').exists():
        return []  # Standalone compiler probes have no vendor boundary.
    return sorted((row['path'], row['name']) for row in vendor_packages(root) if row['mode'] == 'member')


def run_clippy(root, advisory=False):
    command = ["cargo", "clippy", "--workspace"]
    if "gate" in tomllib.loads((root / "Cargo.toml").read_text()).get("profile", {}):
        command.extend(["--profile", "gate"])
    # Declared vendor members keep their upstream Clippy policies.
    for _, package in vendor_members(root):
        command.extend(["--exclude", package])
    command.extend(["--all-targets", "--no-deps", "--locked", "--message-format=json"])
    # Both reporting roles consume one compiler configuration and one target.
    target = pathlib.Path(os.environ.get('CARGO_TARGET_DIR', str(root/'target'))).resolve()
    target = target/'lint-combined'
    target.mkdir(parents=True, exist_ok=True)
    command.extend(['--target-dir', str(target)])
    command.extend(["--", "-D", "warnings", "--force-warn", "clippy::nursery"])
    pathlib.Path(".lane").mkdir(exist_ok=True)
    # The two gate adapters may arrive concurrently. Only this invocation's
    # nonce permits reuse; standalone and mutable compiler fixtures never reuse.
    nonce = os.environ.get('PN_BUILDGRAPH_RUN') if root.resolve() == pathlib.Path.cwd().resolve() else None
    import fcntl
    import resource
    from isolation import allocated
    (root/'.lane').mkdir(exist_ok=True)
    with (root/'.lane/lint-pass.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        receipt = root/'.lane/lint-pass.json'
        retained = json.loads(receipt.read_text()) if nonce and receipt.exists() else {}
        identity = [nonce, os.environ.get('PN_GATE_SOURCE'), str(root.resolve()), command]
        if nonce and retained.get('identity') == identity:
            result = subprocess.CompletedProcess(command, retained['status'], retained['stdout'], '')
            print('LINT-PASS reused=true compiled_cpu_s=0')
            print('LINT-CACHE invocation_hit=true artifact_hits=0 artifact_misses=0 scope=no-replayed-compilation')
        else:
            start = time.monotonic()
            before = resource.getrusage(resource.RUSAGE_CHILDREN)
            result = subprocess.run(command, cwd=root, capture_output=True, text=True)
            after = resource.getrusage(resource.RUSAGE_CHILDREN)
            print(f'LINT-PASS reused=false wall_s={time.monotonic()-start:.6f} own_cpu_s={after.ru_utime+after.ru_stime-before.ru_utime-before.ru_stime:.6f}')
            counted = [json.loads(line) for line in result.stdout.splitlines() if json.loads(line).get('reason') == 'compiler-artifact']
            print(f'LINT-CACHE invocation_hit=false artifact_hits={sum(row.get("fresh") is True for row in counted)} artifact_misses={sum(row.get("fresh") is False for row in counted)}')
            if nonce:
                # Replayed diagnostics must not replay compilation receipts.
                diagnostics = ''.join(line+'\n' for line in result.stdout.splitlines()
                                      if json.loads(line).get('reason') == 'compiler-message')
                artifacts = [json.loads(line) for line in result.stdout.splitlines()
                             if json.loads(line).get('reason') == 'compiler-artifact']
                receipt.write_text(json.dumps(dict(identity=identity, status=result.returncode, stdout=diagnostics,
                                                   artifacts=artifacts, step=os.environ.get('PN_GATE_STEP'))))
        print(f'LINT-TARGET bytes={allocated([target])} scope=shared-profile-ceiling path={target}')
    pathlib.Path(".lane/" + ("nursery" if advisory else "clippy") + "-diagnostics.jsonl").write_text(result.stdout)
    count = 0
    for line in result.stdout.splitlines():
        record = json.loads(line)
        if record.get("reason") == "compiler-message":
            message = record["message"]
            if message.get("level") == "warning" and (message.get("code") or {}).get("code", "").startswith("clippy::"):
                count += 1
            print(message.get("rendered", ""), end="")
    print(result.stderr, end="")
    return result, count


def lint_selection_command(selection, target):
    """Give one declared package selection its own test-target lint invocation."""
    if selection['target'] != 'package-tests' or selection['profile'] != 'gate':
        raise ValueError('unsupported conditional lint target or profile')
    command = ['cargo', 'clippy', '--offline', '--locked', '--profile', selection['profile'],
               '-p', selection['package'], '--all-targets']
    if not selection['default_features']:
        command.append('--no-default-features')
    if selection['features']:
        command.extend(['--features', ','.join(selection['features'])])
    command.extend(['--no-deps', '--message-format=json', '--target-dir', str(target), '--', '-D', 'warnings'])
    return command


def validate_lint_receipts(selections, receipts, source, invocation):
    """A missing or denied conditional compiler selection cannot be a lint pass."""
    if len(receipts) != len(selections) or {row.get('configuration') for row in receipts} != set(selections):
        raise ValueError('conditional lint selection missing or duplicated')
    for row in receipts:
        selection = selections[row['configuration']]
        if (row.get('source') != source or row.get('invocation') != invocation
                or any(row.get(key) != selection[key] for key in
                       ('package', 'target', 'default_features', 'features', 'profile'))
                or row.get('status') != 0):
            raise ValueError('conditional lint selection stale, foreign or denied')


def run_conditional_clippy(root):
    import re
    from harness import load as load_registry
    selections = load_registry().configurations
    source = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
    invocation = os.environ.get('PN_BUILDGRAPH_RUN')
    directory = root/'.lane/lint-configurations'
    directory.mkdir(parents=True, exist_ok=True)
    target = pathlib.Path(os.environ.get('CARGO_TARGET_DIR', str(root/'target'))).resolve()/'lint-conditional'
    receipts = []
    for name, selection in sorted(selections.items()):
        command = lint_selection_command(selection, target)
        started = time.monotonic()
        result = subprocess.run(command, cwd=root, capture_output=True, text=True)
        slug = re.sub(r'[^a-zA-Z0-9-]', '-', name)
        (directory/(slug+'.stdout')).write_text(result.stdout)
        (directory/(slug+'.stderr')).write_text(result.stderr)
        receipt = dict(source=source, invocation=invocation, configuration=name,
                       **{key: selection[key] for key in ('package', 'target', 'default_features', 'features', 'profile')},
                       status=result.returncode, command=command)
        (directory/(slug+'.json')).write_text(json.dumps(receipt, indent=2)+'\n')
        receipts.append(receipt)
        print(f'FEATURE-CLIPPY configuration={name} status={result.returncode} wall={time.monotonic()-started:.6f}s artifact={directory/(slug+".json")}', flush=True)
        if result.returncode:
            for line in result.stdout.splitlines():
                message = json.loads(line)
                if message.get('reason') == 'compiler-message':
                    print(message['message'].get('rendered', ''), end='')
            print(result.stderr, end='')
    validate_lint_receipts(selections, receipts, source, invocation)


def cargo_config_findings(value):
    if isinstance(value, dict):
        if any(key in value for key in ('source', 'patch', 'paths')):
            return True
        return any("rustflags" in key.lower() or cargo_config_findings(item) for key, item in value.items())
    if isinstance(value, list):
        return any(cargo_config_findings(item) for item in value)
    if isinstance(value, str):
        return bool(re.search(r"(?:^|[\s\"'\x1f])(?:-[AWDF]|--(?:allow|warn|deny|forbid|cap-lints|force-warn)\b)", value))
    return False


def validate_toolchain(channel, versions, components, expected_commit):
    if channel != "nightly-2026-10-16":
        raise ValueError("rust-toolchain.toml: expected nightly-2026-10-16")
    if not {"rustfmt", "clippy"} <= set(components):
        raise ValueError("rust-toolchain.toml: rustfmt and clippy are required")
    if len(versions) != 4 or any(not value.strip() for value in versions):
        raise ValueError("all four toolchain commands must answer")
    for value, prefix in zip(versions, ["rustc ", "cargo ", "clippy ", "rustfmt "]):
        if not value.startswith(prefix):
            raise ValueError(f"unexpected toolchain response: {value}")
    if "-nightly" not in versions[0].splitlines()[0]:
        raise ValueError("the compiler must be nightly")
    if not re.fullmatch(r"[0-9a-f]{40}", expected_commit):
        raise ValueError("build policy requires a full rustc commit identity")
    commits = re.findall(r"^commit-hash: ([0-9a-f]{40})$", versions[0], re.M)
    if commits != [expected_commit]:
        raise ValueError("answering rustc commit-hash differs from build policy")


def workspace_packages():
    result = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version=1", "--locked"], capture_output=True, text=True, check=True)
    metadata = json.loads(result.stdout)
    members = set(metadata["workspace_members"])
    return sorted((package for package in metadata["packages"] if package["id"] in members), key=lambda package: package["name"])


def validate_build_policy(root):
    manifest = tomllib.loads((root / "Cargo.toml").read_text())
    if "rust-version" in manifest["workspace"]["package"]:
        raise ValueError("pinned compiler declares no checked minimum compiler")
    vendors = {path for path, _ in vendor_members(root)}
    for member in manifest["workspace"]["members"]:
        if member in vendors:
            continue
        if "rust-version" in tomllib.loads((root / member / "Cargo.toml").read_text())["package"]:
            raise ValueError(f"{member}: no minimum compiler declaration is checked")
    policy = tomllib.loads((root / "docs/inputs/build-policy.toml").read_text())["rows"]
    expected = {"name": "workspace", "channel": "nightly-2026-10-16", "components": ["rustfmt", "clippy"],
                "rustc_commit": "4ebd258257737d5b7635c116fa7d281627a7e937",
                "lto": "thin", "codegen_units": 1, "toolchain_gate": "toolchain",
                "profile_gate": "build-policy", "tests_gate": "discipline-tests",
                "debug_profile": "release-debug", "debug_feature": "debug-observation"}
    if policy != [expected]:
        raise ValueError("rendered build policy must state the enforced workspace policy")
    profiles = manifest.get("profile", {})
    if profiles != {"release": {"lto": "thin", "codegen-units": 1},
                    "release-debug": {"inherits": "release", "debug": 2, "strip": "none"},
                    "gate": {"inherits": "dev", "opt-level": 1, "debug": 0,
                             "debug-assertions": True, "overflow-checks": True}}:
        raise ValueError("expected reviewed release and gate profiles; dev and test use defaults")


OBSERVATION_RECIPES = {
    "documents": "documents",
    "pn": "pn",
    "pn-credential-generator": "pn-credential-generator",
}


def build_observation_recipe(package, kind):
    """Build one reviewed package selection and retain its declared binary."""
    if package not in OBSERVATION_RECIPES or kind not in {"release", "debug"}:
        raise ValueError("unknown observation recipe")
    profile = "release" if kind == "release" else "release-debug"
    command = ["cargo", "build", "--offline", "--locked", "--profile", profile,
               "-p", package, "--bin", OBSERVATION_RECIPES[package]]
    if kind == "debug":
        command.extend(["--features", "debug-observation"])
    destination = pathlib.Path(".lane/observation-recipes") / package / kind / OBSERVATION_RECIPES[package]
    destination.unlink(missing_ok=True)
    result = subprocess.run(command)
    if result.returncode:
        return result.returncode
    target = pathlib.Path(os.environ["CARGO_TARGET_DIR"])
    source = target / profile / OBSERVATION_RECIPES[package]
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, destination)
    print(f"OBSERVATION-RECIPE package={package} profile={profile} features={'debug-observation' if kind == 'debug' else 'default'} artifact={destination}", flush=True)
    return 0


def main():
    mode = sys.argv[1]
    if mode == "observation-recipe":
        return build_observation_recipe(sys.argv[2], sys.argv[3])
    if mode == "tests":
        from run_tests import main as run_tests
        return run_tests("fast") if os.environ.get("PN_GATE_PARALLEL") == "1" else run_tests()
    if mode == "fmt":
        command = ["cargo", "fmt"]
        vendors = {name for _, name in vendor_members(pathlib.Path.cwd())}
        for package in workspace_packages():
            if package["name"] not in vendors:
                command.extend(["-p", package["name"]])
        return subprocess.run([*command, "--check"]).returncode
    if mode in {"minimal", "rustdoc"}:
        command = ["cargo", "check" if mode == "minimal" else "doc"]
        vendors = {name for _, name in vendor_members(pathlib.Path.cwd())}
        packages = workspace_packages()
        for package in packages:
            if package["name"] not in vendors:
                command.extend(["-p", package["name"]])
        command.extend(["--no-default-features" if mode == "minimal" else "--no-deps", "--locked"])
        command.extend(["--profile", "gate"])
        result = subprocess.run(command).returncode
        if result or mode != "minimal" or not any(p["name"] == "pn-epoch" for p in packages):
            return result
        # The fixture producer is optional library code, not a test-only cfg.
        # Check its isolated feature build in addition to the production build.
        return subprocess.run(["cargo", "check", "--offline", "--locked", "--profile", "gate",
                               "-p", "pn-epoch", "--lib", "--no-default-features",
                               "--features", "test-support"]).returncode
    if mode == "build-policy":
        validate_build_policy(pathlib.Path.cwd())
        return 0
    if mode == "tree-clean":
        result = git("status", "--porcelain", "--untracked-files=all")
        result.check_returncode()
        sys.stdout.buffer.write(result.stdout)
        return int(bool(result.stdout))
    if mode == "members":
        metadata = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version=1", "--locked"], capture_output=True, text=True)
        if metadata.returncode:
            raise ValueError(f"Cargo.toml: member discovery failed: {metadata.stderr}")
        workspace = json.loads(metadata.stdout)
        members = set(workspace["workspace_members"])
        manifests = {pathlib.Path(package["manifest_path"]) for package in workspace["packages"] if package["id"] in members}
        if not manifests:
            raise ValueError("workspace has no member manifests")
        vendor_paths = {pathlib.Path.cwd() / row['path'] for row in vendor_packages(pathlib.Path.cwd()) if row['mode'] == 'member'}
        for path in sorted(manifests):
            manifest = tomllib.loads(path.read_text())
            # The engine retains its upstream manifest and compiler policy.
            if path.parent in vendor_paths:
                continue
            if not inherits_lints(manifest):
                raise ValueError(f"{path}: expected only [lints] workspace = true; local lint tables are forbidden")
        print(f"MEMBER-LINTS={len(manifests)}")
        check_http_admission(pathlib.Path.cwd())
        return 0
    if mode in {"clippy", "nursery"}:
        result, count = run_clippy(pathlib.Path.cwd(), advisory=mode == "nursery")
        if mode == "nursery":
            print(f"NURSERY-FINDINGS={count} COMMAND-STATUS={result.returncode} ADVISORY=true")
            return 0
        if result.returncode:
            return result.returncode
        for package in ('pn-credential-generator', 'documents'):
            command = ['cargo', 'clippy', '--offline', '--locked', '--profile', 'gate', '-p', package,
                       '--all-targets', '--features', 'debug-observation', '--no-deps', '--', '-D', 'warnings']
            checked = subprocess.run(command, cwd=pathlib.Path.cwd())
            print(f'FEATURE-CLIPPY package={package} status={checked.returncode}', flush=True)
            if checked.returncode:
                return checked.returncode
        run_conditional_clippy(pathlib.Path.cwd())
        return 0
    if mode == "toolchain":
        revision = git("rev-parse", "HEAD")
        revision.check_returncode()
        print("VERIFY-COMMIT=" + revision.stdout.decode().strip(), flush=True)
        toolchain = tomllib.loads(pathlib.Path("rust-toolchain.toml").read_text())["toolchain"]
        versions = []
        for command in [["rustc", "-vV"], ["cargo", "-V"], ["cargo", "clippy", "-V"], ["rustfmt", "-V"]]:
            result = subprocess.run(command, capture_output=True, text=True, check=True)
            print(result.stdout.strip())
            versions.append(result.stdout.strip())
        policy = tomllib.loads(pathlib.Path("docs/inputs/build-policy.toml").read_text())["rows"][0]
        validate_toolchain(toolchain["channel"], versions, toolchain.get("components", []), policy["rustc_commit"])
        print("TOOLCHAIN-CHANNEL=" + toolchain["channel"])
        print("TOOLCHAIN-COMMIT=" + policy["rustc_commit"])
        return 0
    if mode == "cargo-config":
        tracked = git("ls-files", "-z")
        tracked.check_returncode()
        for name in tracked.stdout.split(b"\0"):
            if not name:
                continue
            path = pathlib.Path(os.fsdecode(name))
            if path.parent.name == ".cargo" and path.name in {"config", "config.toml"}:
                if cargo_config_findings(tomllib.loads(path.read_text())):
                    raise ValueError(f"{path}: tracked Cargo configuration may not carry rustflags, lint flags, source replacement, patch tables or paths overrides")
        return 0
    if mode == "vendor-set":
        from provision_vendor import check_installation_notices
        check_installation_notices(pathlib.Path.cwd())
        vendors = sorted((row['path'], row['name']) for row in vendor_packages(pathlib.Path.cwd()))
        terms = [f'%s"{path}/" *VCHAR' for path, _ in vendors]
        terms += [f'%s"{row["patch_file"]}"' for row in vendor_packages(pathlib.Path.cwd()) if row.get('patch_file')]
        expected = "( " + " / ".join(terms) + " )"
        owners = tomllib.loads(pathlib.Path(".linter/owners.toml").read_text())
        declared = [row["pattern"] for row in owners["partitions"] if row["owner"] == "VENDOR"]
        if declared != [expected]:
            raise ValueError(f".linter/owners.toml: VENDOR partition differs from workspace members: expected {expected}")
        print("VENDOR-MEMBERS=" + json.dumps(vendors))
        return 0
    if mode == "diagnostics":
        for name in ["clippy", "tests", "minimal", "datasets", "documents", "linter", "design-tests", "discipline-tests"]:
            lines = pathlib.Path(f".lane/gate-{name}.log").read_text().splitlines()
            if name in {"design-tests", "discipline-tests"}:
                print(name + ":\n" + "\n".join(lines)[-3000:])
                continue
            selected = []
            for index, line in enumerate(lines):
                if line.startswith("error") or '"level":"ERROR"' in line or line == "failures:" or "Blocking waiting" in line:
                    selected.extend(lines[index:index + 9])
                elif line.startswith("test result:"):
                    selected.append(line)
            if selected:
                print(name + ":\n" + "\n".join(selected)[:2600])
        return 0
    if mode == "token":
        status = absent(["<" + "char" + ">"], [])
        tracked = git("ls-files", "-z")
        tracked.check_returncode()
        forbidden = re.compile("<" + "char" + ">")
        for raw in tracked.stdout.split(b"\0"):
            if forbidden.search(os.fsdecode(raw)):
                print("prohibited pathname", os.fsdecode(raw))
                status = 1
        return status
    tracked = git("ls-files", "-z")
    tracked.check_returncode()
    sources = {}
    vendor_sources = {}
    workspace_members = None
    for raw_path in tracked.stdout.split(b"\0"):
        if not raw_path:
            continue
        path = pathlib.Path(os.fsdecode(raw_path))
        if path.parts[0] != "vendor" and path.suffix == ".rs":
            sources[path] = path.read_text()
        elif mode == "suppressions" and path.suffix == ".rs":
            if workspace_members is None:
                workspace_members = tuple(pathlib.Path(member) for member in tomllib.loads(pathlib.Path('Cargo.toml').read_text())['workspace']['members'])
            if any(path.is_relative_to(member) for member in workspace_members):
                vendor_sources[path] = path.read_text()
    tests = test_sources(sources)
    support = test_sources(sources, include_support=True)
    failed = False
    vendor_tests = test_sources(vendor_sources, include_support=True)
    for path, source in vendor_sources.items():
        for finding in compile_time_path_findings(path, source, path in vendor_tests):
            print(f"{path}: {finding}")
            failed = True
    exposures = []
    for path, source in sources.items():
        for finding in source_findings(path, source, mode, path in tests, path in support):
            print(f"{path}: {finding}")
            failed = True
        if mode == "suppressions":
            exposures.extend(exposure_sites(path, source)[0])
    if mode == "suppressions":
        unsafe_rows = tomllib.loads(pathlib.Path('ci/unsafe-sites.toml').read_text())['sites']
        unsafe_findings = unsafe_inventory(sources, unsafe_rows)
        for finding in unsafe_findings:
            print(finding)
        failed |= bool(unsafe_findings)
        print(f'UNSAFE-SITES sites={len(unsafe_rows)} findings={len(unsafe_findings)}')
        receiver_findings = credential_receiver_findings(sources)
        for finding in receiver_findings:
            print(finding)
        failed |= bool(receiver_findings)
        print(f'CREDENTIAL-RECEIVER-CENSUS sites=1 findings={len(receiver_findings)}')
        fixture_findings = credential_fixture_findings(sources)
        for finding in fixture_findings:
            print(finding)
        failed |= bool(fixture_findings)
        print(f'CREDENTIAL-FIXTURE-CENSUS findings={len(fixture_findings)}')
        generator_manifest = pathlib.Path('packages/credential-generator/Cargo.toml')
        if generator_manifest.exists():
            model_findings = credential_model_findings(sources, tomllib.loads(generator_manifest.read_text()))
            for finding in model_findings:
                print(finding)
            failed |= bool(model_findings)
            print(f'CREDENTIAL-MODEL-CENSUS findings={len(model_findings)}')
        labels = [row["label"] for row in exposures if row["label"]]
        if len(labels) != len(set(labels)):
            print("SECRET-EXPOSURES duplicate labels")
            failed = True
        register = tomllib.loads(pathlib.Path("docs/inputs/secret-exposures.toml").read_text())["rows"]
        for finding in exposure_registry_findings(exposures, register):
            print(finding)
            failed = True
        config = tomllib.loads(pathlib.Path("clippy.toml").read_text())
        required = {"pn_host::secret::Buffer::expose_bytes", "pn_host::secret::Buffer::expose_storage", "secrecy::ExposeSecret::expose_secret", "secrecy::ExposeSecretMut::expose_secret_mut",
                    "pn_host::config::Configuration::expose_field", "pn_host::config::Configuration::expose_text", "pn_host::config::Configuration::expose_port", "pn_host::scram::expose_auth",
                    "secrecy::SecretBox::init_with_mut", "secrecy::SecretBox::init_with", "secrecy::SecretBox::try_init_with"}
        manifest = tomllib.loads(pathlib.Path("Cargo.toml").read_text())
        if not required <= {row["path"] for row in config["disallowed-methods"]} or manifest["workspace"]["lints"]["clippy"].get("disallowed_methods") != "deny":
            print("SECRET-EXPOSURES deny configuration missing")
            failed = True
        pathlib.Path(".lane").mkdir(exist_ok=True)
        pathlib.Path(".lane/secret-exposures.json").write_text(json.dumps(exposures, indent=2) + "\n")
        print(f"SECRET-EXPOSURES sites={len(exposures)} labels={len(set(labels))} findings={int(failed)} artifact=.lane/secret-exposures.json")
        print(f"SUPPRESSIONS files={len(sources)} findings={int(failed)}")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
