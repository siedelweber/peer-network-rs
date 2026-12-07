#!/usr/bin/env bash
# Run the repository's direct, service-free checks with the selected compiler.
# Exit status: 0 green; 1 a tree check failed; 2 the entry refused before any step; 3 the tree is green and the environment failed.
set -u
TIMEFORMAT='%U %S'
cd "$(dirname "$0")/.." || exit 2

if [[ ${1:-} == --identity ]]; then
    rustc -vV
    a=$?
    cargo -V
    b=$?
    cargo clippy -V
    c=$?
    rustfmt -V
    d=$?
    exit $((a | b | c | d))
fi

if [[ ${1:-} == --compiler-age ]]; then
    commit_date=$(rustc -vV | sed -n 's/^commit-date: //p')
    if [[ ! $commit_date =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]]; then
        printf 'COMPILER-AGE refusal=missing-commit-date\n' >&2
        exit 2
    fi
    today=$(date -u +%F)
    today_day=$(date -u -d "$today" +%s) || { printf 'COMPILER-AGE refusal=utc-date-conversion\n' >&2; exit 2; }
    commit_day=$(date -u -d "$commit_date" +%s) || { printf 'COMPILER-AGE refusal=commit-date-conversion\n' >&2; exit 2; }
    age_days=$(((today_day - commit_day) / 86400))
    printf 'COMPILER-DATE=%s UTC-DATE=%s AGE-DAYS=%s\n' "$commit_date" "$today" "$age_days"
    if ((age_days < 0 || age_days > 2)); then exit 1; fi
    exit 0
fi

if [[ -z ${LINTER_BIN:-} ]]; then
    printf 'ENTRY-REFUSAL missing LINTER_BIN\n' >&2
    exit 2
fi
if [[ ! -x $LINTER_BIN ]]; then
    printf 'ENTRY-REFUSAL LINTER_BIN is not executable: %s\n' "$LINTER_BIN" >&2
    exit 2
fi
for tool_variable in CARGO_ABOUT_BIN CARGO_DENY_BIN; do
    if [[ -z ${!tool_variable:-} ]]; then
        printf 'ENTRY-REFUSAL missing %s\n' "$tool_variable" >&2
        exit 2
    fi
    if [[ ! -x ${!tool_variable} ]]; then
        printf 'ENTRY-REFUSAL %s is not executable: %s\n' "$tool_variable" "${!tool_variable}" >&2
        exit 2
    fi
done

export RUSTC
RUSTC=$(command -v rustc)
export RUSTDOC
RUSTDOC=$(command -v rustdoc)
export CARGO_NET_OFFLINE=true

cg_path=$(awk -F: '$1 == "0" { print $3; found = 1 } END { if (!found) print "unavailable" }' /proc/self/cgroup 2>/dev/null)
cg_root="/sys/fs/cgroup${cg_path}"
cg_scope=${PN_CHECK_CGROUP_SCOPE:-unstated}
case $cg_scope in
    own | shared | unstated) ;;
    *) printf 'ENTRY-REFUSAL PN_CHECK_CGROUP_SCOPE is not own or shared: %s\n' "$cg_scope" >&2; exit 2 ;;
esac
cpu_sample() {
    if [[ ! -r $cg_root/cpu.stat ]]; then printf 'unavailable\n'; return; fi
    awk -v key="$1" '$1 == key { print $2; found = 1 } END { if (!found) print "unavailable" }' "$cg_root/cpu.stat" 2>/dev/null
}
mem_sample() {
    if [[ -r $cg_root/$1 ]]; then cat "$cg_root/$1"; else printf 'unavailable\n'; fi
}
pressure_sample() {
    local kind=$1 phase=$2 field=$3
    if [[ ! -r $cg_root/$kind.pressure ]]; then printf 'unavailable\n'; return; fi
    awk -v phase="$phase" -v field="$field" '$1 == phase { for (i = 2; i <= NF; i++) { split($i, pair, "="); if (pair[1] == field) { print pair[2]; found = 1; exit } } } END { if (!found) print "unavailable" }' "$cg_root/$kind.pressure"
}
delta() {
    if [[ $1 =~ ^[0-9]+$ && $2 =~ ^[0-9]+$ ]]; then printf '%s' "$(( $2 - $1 ))"; else printf 'unavailable'; fi
}
declare -A run_before run_after before after
sample_resources() {
    local -n sample=$1
    local key kind phase field
    for key in usage_usec user_usec system_usec nr_periods nr_throttled throttled_usec; do
        sample["$key"]=$(cpu_sample "$key")
    done
    sample[memory_current]=$(mem_sample memory.current)
    sample[memory_peak]=$(mem_sample memory.peak)
    for kind in cpu memory io; do
        for phase in some full; do
            for field in avg10 avg60 avg300 total; do
                key="${kind}_${phase}_${field}"
                sample["$key"]=$(pressure_sample "$kind" "$phase" "$field")
            done
        done
    done
}
print_resources() {
    local -n first=$1 last=$2
    local key
    printf ' CGROUP_PATH=%s CGROUP_SCOPE=%s' "$cg_path" "$cg_scope"
    for key in usage_usec user_usec system_usec nr_periods nr_throttled throttled_usec memory_current; do
        printf ' %s_START=%s %s_END=%s %s_DELTA=%s' "$key" "${first[$key]}" "$key" "${last[$key]}" "$key" "$(delta "${first[$key]}" "${last[$key]}")"
    done
    for key in cpu_some cpu_full memory_some memory_full io_some io_full; do
        printf ' %s_AVG10_START=%s %s_AVG10_END=%s %s_AVG60_START=%s %s_AVG60_END=%s %s_AVG300_START=%s %s_AVG300_END=%s %s_TOTAL_START=%s %s_TOTAL_END=%s %s_TOTAL_DELTA=%s' \
            "$key" "${first[${key}_avg10]}" "$key" "${last[${key}_avg10]}" \
            "$key" "${first[${key}_avg60]}" "$key" "${last[${key}_avg60]}" \
            "$key" "${first[${key}_avg300]}" "$key" "${last[${key}_avg300]}" \
            "$key" "${first[${key}_total]}" "$key" "${last[${key}_total]}" \
            "$key" "$(delta "${first[${key}_total]}" "${last[${key}_total]}")"
    done
    printf ' MEM_PEAK_LIFETIME_START_B=%s MEM_PEAK_LIFETIME_END_B=%s MEM_PEAK_LIFETIME_RISE_B=%s' "${first[memory_peak]}" "${last[memory_peak]}" "$(delta "${first[memory_peak]}" "${last[memory_peak]}")"
}
load_sample() {
    cut -d' ' -f1 /proc/loadavg
}
seconds() {
    printf '%d.%03d' "$(( $1 / 1000000000 ))" "$(( ($1 % 1000000000) / 1000000 ))"
}
add_decimal() {
    awk -v a="$1" -v b="$2" 'BEGIN { printf "%.3f", a + b }'
}
record_cpu_field() {
    local value=$1 field_var=$2 total_var=$3
    if [[ $value =~ ^[0-9]+([.][0-9]+)?$ ]]; then
        printf -v "$total_var" '%s' "$(add_decimal "${!total_var}" "$value")"
    else
        printf -v "$field_var" '%s' unavailable
        own_time_missing_fields=$((own_time_missing_fields + 1))
    fi
}

run_start=$(date -u +%s%N)
run_load_start=$(load_sample)
sample_resources run_before
total_own_user=0
total_own_sys=0
own_time_missing_fields=0
failed=0
environment_failed=0

step() {
    local name=$1
    shift
    local started ended load_start load_end own_user own_sys status time_file
    started=$(date -u +%s%N)
    load_start=$(load_sample)
    sample_resources before
    printf 'STEP-COMMAND=%s ARGV=%s\n' "$name" "${*@Q}"
    time_file=$(mktemp "${TMPDIR:-/tmp}/pn-check-time.XXXXXX") || {
        failed=1
        own_time_missing_fields=$((own_time_missing_fields + 2))
        ended=$(date -u +%s%N)
        load_end=$(load_sample)
        sample_resources after
        printf 'STEP=%s STATUS=2 WALL=%s LOAD_START=%s LOAD_END=%s REASON=no-time-file' "$name" "$(seconds "$((ended - started))")" "$load_start" "$load_end"
        print_resources before after
        printf ' OWN_USER_S=unavailable OWN_SYS_S=unavailable\n'
        return 2
    }
    { time "$@" 2>&3; } 3>&2 2>"$time_file"
    status=$?
    read -r own_user own_sys < "$time_file"
    rm -f "$time_file"
    ended=$(date -u +%s%N)
    load_end=$(load_sample)
    sample_resources after
    record_cpu_field "${own_user:-}" own_user total_own_user
    record_cpu_field "${own_sys:-}" own_sys total_own_sys
    if ((status != 0)); then failed=1; fi
    printf 'STEP=%s STATUS=%s WALL=%s LOAD_START=%s LOAD_END=%s' "$name" "$status" "$(seconds "$((ended - started))")" "$load_start" "$load_end"
    print_resources before after
    printf ' OWN_USER_S=%s OWN_SYS_S=%s\n' "${own_user:-unavailable}" "${own_sys:-unavailable}"
}

first_party=(pn pn-credential-generator pn-interchange documents execwrap pn-records pn-verification pn-host pn-wallet pn-graph pn-epoch pn-act-profile pn-secret-home pn-act-authentication pn-credential-derivation pn-fixtures pn-hash pn-cbor-serde pn-cddl-serde pn-document pn-envelope pn-document-derive pn-domain-types pn-oracle-consumer pn-oracle-mock)
package_args=()
for package in "${first_party[@]}"; do package_args+=(-p "$package"); done
PN_TEST_WORKSPACE_METADATA=$(mktemp "${TMPDIR:-/tmp}/pn-workspace-metadata.XXXXXX") || exit 2
export PN_TEST_WORKSPACE_METADATA
trap 'rm -f "$PN_TEST_WORKSPACE_METADATA"' EXIT
guard_members() {
    local members expected
    cargo metadata --no-deps --format-version 1 --offline --locked > "$PN_TEST_WORKSPACE_METADATA" || return 2
    members=$(python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); ids=set(d["workspace_members"]); ps=[p for p in d["packages"] if p["id"] in ids]; print("\n".join(sorted(p["name"] for p in ps))); print("pn-features=" + ",".join(sorted(f for p in ps if p["name"] == "pn" for f in p["features"])))' "$PN_TEST_WORKSPACE_METADATA") || return 2
    expected=$(printf '%s\n' "${first_party[@]}" | LC_ALL=C sort; printf 'pn-features=debug-observation,fixture\n')
    if [[ $members != "$expected" ]]; then printf 'MEMBERS-DECLARED refusal=members-or-node-features-differ\n' >&2; return 1; fi
    printf 'MEMBERS-DECLARED count=%s\n' "${#first_party[@]}"
}
check_approval_fixtures() {
    local test_name
    cargo run --offline --locked --profile gate -p pn-act-authentication --example common_approval_fixtures -- --check || return $?
    python3 -B ci/authentication_bip340.py --common-approvals || return $?
    cargo run --offline --locked --profile gate -p pn-act-authentication --example key_tweak_fixtures -- --check || return $?
    python3 -B ci/authentication_bip340.py --key-tweaks || return $?
    PYTHONPATH=ci python3 -B -c "from pathlib import Path; import authentication_crypto, wallet_boundary; wallet_boundary.check(Path('.')); authentication_crypto.check_tweak_controls(Path('.'))" || return $?
    run_exact_test() {
        local expected=$1 output
        shift
        output=$("$@" 2>&1) || { printf '%s\n' "$output"; return 1; }
        if ! grep -Fq "test $expected ... ok" <<< "$output" || ! grep -Fq 'test result: ok. 1 passed; 0 failed;' <<< "$output"; then
            printf '%s\n' "$output"
            printf 'EXACT-TEST refusal=%s\n' "$expected" >&2
            return 1
        fi
        grep -F "test $expected ... ok" <<< "$output"
        grep -F 'test result: ok. 1 passed; 0 failed;' <<< "$output"
    }
    for test_name in independent_derivation witness_binding derived_signature; do
        run_exact_test "$test_name" cargo test --offline --locked --release -p pn-act-authentication --test key_document -- "$test_name" --exact || return $?
    done
    run_exact_test key_document::tests::scalar_and_point_edges cargo test --offline --locked --profile gate -p pn-act-authentication --lib -- key_document::tests::scalar_and_point_edges --exact || return $?
    for test_name in key_authority::tests::preparation key_authority::tests::preparation_limits; do
        run_exact_test "$test_name" cargo test --offline --locked --profile gate -p pn-host --lib -- "$test_name" --exact || return $?
    done
}
check_domain_feature_off() {
    local output status
    output=$(cargo check -p pn-domain-types --lib --no-default-features --offline --locked --profile gate 2>&1)
    status=$?
    printf '%s\n' "$output"
    if ((status == 0)) || [[ $output != *'pn-domain-types requires pre-v1 before the first stable release'* ]]; then
        printf 'DOMAIN-PRE-V1 refusal=expected-feature-off-diagnostic\n' >&2
        return 1
    fi
    printf 'DOMAIN-PRE-V1 expected-feature-off-refusal=matched cargo_exit=%s\n' "$status"
}
check_domain_publications() {
    cargo run --offline --locked --profile gate -p pn-domain-types --example common_schema -- --check || return $?
    cargo run --offline --locked --profile gate -p pn-domain-types --example common_documents -- --check
}
check_dependency_notices() {
    local manifest output tmp status
    for scope in root wallet-fuzz interchange-fuzz; do
        case $scope in
            root) manifest=Cargo.toml; output=docs/DEPENDENCY-NOTICES ;;
            wallet-fuzz) manifest=packages/wallet/fuzz/Cargo.toml; output=packages/wallet/fuzz/NOTICE-DEPENDENCIES ;;
            interchange-fuzz) manifest=packages/interchange/fuzz/Cargo.toml; output=packages/interchange/fuzz/NOTICE-DEPENDENCIES ;;
        esac
        tmp=$(mktemp "${TMPDIR:-/tmp}/pn-notices.XXXXXX") || return 2
        if [[ $scope == root ]]; then
            "$CARGO_ABOUT_BIN" generate --frozen --all-features --workspace \
                --manifest-path "$manifest" --config about.toml --fail \
                --output-file "$tmp" docs/dependency-notices.hbs
        else
            "$CARGO_ABOUT_BIN" generate --frozen --all-features \
                --manifest-path "$manifest" --config about.toml --fail \
                --output-file "$tmp" docs/dependency-notices.hbs
        fi
        status=$?
        if ((status == 0)) && ! cmp -s "$tmp" "$output"; then
            printf 'NOTICE-FIXED-POINT refusal=%s\n' "$output" >&2
            status=1
        fi
        rm -f "$tmp"
        if ((status != 0)); then return "$status"; fi
        printf 'NOTICE-FIXED-POINT scope=%s file=%s status=equal\n' "$scope" "$output"
    done
    PYTHONPATH=ci python3 -B - <<'PY'
from pathlib import Path
import re

from provision_vendor import git, selected_lock_packages

root = Path.cwd()
commit = git(root, 'rev-parse', 'HEAD').decode().strip()
selected = {(row['name'], row['version']) for row in selected_lock_packages(root, commit, offline=True)}
credited = set()
for path in (
    'docs/DEPENDENCY-NOTICES',
    'packages/wallet/fuzz/NOTICE-DEPENDENCIES',
    'packages/interchange/fuzz/NOTICE-DEPENDENCIES',
):
    for line in (root / path).read_text().splitlines():
        if line == '## Licence texts and source notices':
            break
        match = re.fullmatch(r'## (\S+) (\S+)', line)
        if match:
            credited.add(match.groups())
missing = sorted(selected - credited)
if missing:
    raise SystemExit(f'NOTICE-COVERAGE refusal=uncredited-selected-sources missing={missing}')
print(f'NOTICE-COVERAGE selected={len(selected)} credited={len(credited & selected)} status=covered')
PY
}
require_dependency_license_summary() {
    local graph=$1 output=$2
    if ! grep -Fxq 'licenses ok, sources ok' <<< "$output"; then
        printf 'DEPENDENCY-LICENSES refusal=missing-licenses-or-sources-ok graph=%s\n' "$graph" >&2
        return 1
    fi
}
check_dependency_licenses() {
    local graph manifest output status
    for graph in root wallet-fuzz interchange-fuzz; do
        case $graph in
            root) manifest=Cargo.toml ;;
            wallet-fuzz) manifest=packages/wallet/fuzz/Cargo.toml ;;
            interchange-fuzz) manifest=packages/interchange/fuzz/Cargo.toml ;;
        esac
        if [[ $graph == root ]]; then
            output=$("$CARGO_DENY_BIN" --config deny.toml --manifest-path "$manifest" --workspace \
                --all-features --frozen check licenses sources 2>&1)
        else
            output=$("$CARGO_DENY_BIN" --config deny.toml --manifest-path "$manifest" \
                --all-features --frozen check licenses sources 2>&1)
        fi
        status=$?
        printf '%s\n' "$output"
        if ((status != 0)); then return "$status"; fi
        require_dependency_license_summary "$graph" "$output" || return $?
        printf 'DEPENDENCY-LICENSES graph=%s status=accepted\n' "$graph"
    done
}

step compiler-identity bash ci/check.sh --identity
tree_failed=$failed
failed=0
step compiler-age bash ci/check.sh --compiler-age
environment_failed=$failed
failed=$tree_failed
step members-declared guard_members
step format cargo fmt "${package_args[@]}" -- --check
step lint-workspace cargo clippy --workspace --all-targets \
    --no-deps --offline --locked --profile gate -- -D warnings
step lint-oracle-consumer cargo clippy -p pn-oracle-consumer --all-targets --no-deps \
    --offline --locked --profile gate -- -D warnings
step lint-oracle-mock cargo clippy -p pn-oracle-mock --all-targets --no-deps \
    --offline --locked --profile gate -- -D warnings
step lint-oracle-service cargo clippy -p pn-verification --test oracle_mock_service \
    --example reading_movements --no-default-features --features oracle-mock-service \
    --no-deps --offline --locked --profile gate -- -D warnings
step lint-generator-debug cargo clippy -p pn-credential-generator --all-targets --no-deps \
    --features debug-observation --offline --locked --profile gate -- -D warnings
step lint-documents-debug cargo clippy -p documents --all-targets --no-deps \
    --features debug-observation --offline --locked --profile gate -- -D warnings
step lint-node-default cargo clippy -p pn --all-targets --no-deps \
    --offline --locked --profile gate -- -D warnings
step lint-node-no-default cargo clippy -p pn --all-targets --no-deps \
    --no-default-features --offline --locked --profile gate -- -D warnings
step lint-node-debug cargo clippy -p pn --all-targets --no-deps \
    --no-default-features --features debug-observation --offline --locked --profile gate -- -D warnings
step lint-node-fixture cargo clippy -p pn --all-targets --no-deps \
    --no-default-features --features fixture --offline --locked --profile gate -- -D warnings
step lint-node-fixture-debug cargo clippy -p pn --all-targets --no-deps \
    --no-default-features --features debug-observation,fixture --offline --locked --profile gate -- -D warnings
step lint-interchange-lib cargo clippy -p pn-interchange --lib --no-deps \
    --offline --locked --profile gate -- -D warnings
step lint-hash-bare cargo clippy -p pn-hash --all-targets --no-default-features --no-deps --offline --locked --profile gate -- -D warnings
step lint-hash-backend cargo clippy -p pn-hash --all-targets --no-default-features --features blake3 --no-deps --offline --locked --profile gate -- -D warnings
step lint-hash-adapter cargo clippy -p pn-hash --all-targets --no-default-features --features std-adapter --no-deps --offline --locked --profile gate -- -D warnings
step test-hash-options cargo test -p pn-hash --no-default-features --features blake3,std-adapter --offline --locked --profile gate
step lint-cbor-bare cargo clippy -p pn-cbor-serde --all-targets --no-default-features --no-deps --offline --locked --profile gate -- -D warnings
step lint-cbor-alloc-bare cargo clippy -p pn-cbor-serde --all-targets --no-default-features --features alloc --no-deps --offline --locked --profile gate -- -D warnings
step lint-cbor-value cargo clippy -p pn-cbor-serde --all-targets --no-default-features --features value --no-deps --offline --locked --profile gate -- -D warnings
step lint-cddl-notation cargo clippy -p pn-cddl-serde --all-targets --no-deps --offline --locked --profile gate -- -D warnings
step lint-cbor-serde cargo clippy -p pn-cbor-serde --all-targets --no-default-features --features serde --no-deps --offline --locked --profile gate -- -D warnings
step lint-cbor-alloc cargo clippy -p pn-cbor-serde --all-targets --no-default-features --features serde,alloc --no-deps --offline --locked --profile gate -- -D warnings
step lint-cbor-derive cargo clippy -p pn-cbor-serde --all-targets --no-default-features --features serde,derive --no-deps --offline --locked --profile gate -- -D warnings
step test-cbor-serde-only cargo test -p pn-cbor-serde --no-default-features --features serde --test profiles --offline --locked --profile gate
step test-cbor-profiles cargo test -p pn-cbor-serde --no-default-features --features serde,alloc,value,derive --offline --locked --profile gate
step test-cbor-profiles-release cargo test -p pn-cbor-serde --no-default-features --features serde,alloc,value,derive --offline --locked --release
step lint-document cargo clippy -p pn-document --all-targets --no-deps --offline --locked --profile gate -- -D warnings
step lint-document-naming cargo clippy -p pn-document --all-targets --no-default-features --features naming --no-deps --offline --locked --profile gate -- -D warnings
step lint-document-native cargo clippy -p pn-document --all-targets --no-default-features --features hash-protocol --no-deps --offline --locked --profile gate -- -D warnings
step lint-document-derive cargo clippy -p pn-document --all-targets --features derive --no-deps --offline --locked --profile gate -- -D warnings
step test-document-native cargo test -p pn-document --no-default-features --features hash-protocol --lib --test native --offline --locked --profile gate
step test-document-native-release cargo test -p pn-document --no-default-features --features hash-protocol --lib --test native --offline --locked --release
step test-document-native-doc cargo test -p pn-document --no-default-features --features hash-protocol --doc --offline --locked --profile gate
step test-document-naming cargo test -p pn-document --no-default-features --features naming --lib --test native --offline --locked --profile gate
step test-document-naming-doc cargo test -p pn-document --no-default-features --features naming --doc --offline --locked --profile gate
step test-document-declarations cargo test -p pn-document --features derive --offline --locked --profile gate
step test-document-declarations-release cargo test -p pn-document --features derive --test declarations --offline --locked --release
step lint-envelope cargo clippy -p pn-envelope --all-targets --no-deps --offline --locked --profile gate -- -D warnings
step lint-envelope-declarations cargo clippy -p pn-envelope --all-targets --no-default-features --features derive --no-deps --offline --locked --profile gate -- -D warnings
step test-envelope-declarations cargo test -p pn-envelope --no-default-features --features derive,naming --offline --locked --profile gate
step test-envelope-declarations-release cargo test -p pn-envelope --no-default-features --features derive,naming --offline --locked --release --test declarations_release --test declarations
step test-domain-pre-v1-on cargo check -p pn-domain-types --lib --no-default-features --features pre-v1 --offline --locked --profile gate
step test-domain-pre-v1-off check_domain_feature_off
step test-domain-release cargo test -p pn-domain-types --release --offline --locked
step build-workspace cargo build --workspace --offline --locked --profile gate
step check-workspace-release cargo check --workspace --release --offline --locked
step build-node-default cargo build -p pn --offline --locked --profile gate
step build-node-no-default cargo build -p pn --no-default-features --offline --locked --profile gate
step build-node-debug cargo build -p pn --no-default-features --features debug-observation \
    --offline --locked --profile gate
step build-node-fixture cargo build -p pn --no-default-features --features fixture \
    --offline --locked --profile gate
step build-node-fixture-debug cargo build -p pn --no-default-features \
    --features debug-observation,fixture --offline --locked --profile gate
step check-no-default cargo check "${package_args[@]}" --no-default-features --offline --locked --profile gate
step check-epoch-test-support cargo check -p pn-epoch --lib --no-default-features \
    --features test-support --offline --locked --profile gate
# The feature guard reads the reviewed dependency rows, and the operation
# vocabulary reads the indexed observation declarations.
step unsafe-sites python3 -B ci/discipline.py suppressions
step protected-packages python3 -B ci/protected_packages.py --tests
step cargo-config python3 -B ci/discipline.py cargo-config
step vendor-set python3 -B ci/discipline.py vendor-set
step dependency-notices check_dependency_notices
step dependency-licenses check_dependency_licenses
step feature-classification python3 -B ci/testkit_guard.py --tests
step observation-vocabulary python3 -B ci/observe.py --check-operation-vocabulary
step tests-no-services cargo test --workspace --exclude pn-host --exclude pn-wallet \
    --offline --locked --profile gate --no-fail-fast
step act-approval-fixtures check_approval_fixtures
step domain-publications check_domain_publications
step tests-host-read-end cargo test -p pn-host --lib storage::store_error_tests \
    --offline --locked --profile gate
step tests-host-database-observation cargo test -p pn-host --lib database_observation::tests \
    --offline --locked --profile gate
step tests-host-public cargo test -p pn-host --test public --offline --locked --profile gate --no-fail-fast
step test-host-mock-pure cargo test -p pn-host --lib storage::oracle_mock::tests \
    --no-default-features --features oracle-mock --offline --locked --profile gate
step tests-wallet-direct cargo test -p pn-wallet --lib --test layout --test wire --test allocation \
    --offline --locked --profile gate --no-fail-fast
step tests-node-no-default cargo test -p pn --no-default-features --offline --locked --profile gate --no-fail-fast
step tests-node-debug cargo test -p pn --no-default-features --features debug-observation \
    --offline --locked --profile gate --no-fail-fast
step tests-node-fixture cargo test -p pn --no-default-features --features fixture \
    --offline --locked --profile gate --no-fail-fast
step tests-node-fixture-debug cargo test -p pn --no-default-features --features debug-observation,fixture \
    --offline --locked --profile gate --no-fail-fast
printf 'TESTS-OMITTED=pn-host:lib,doctests:service-or-unreviewed;pn-wallet:test-rpc:elements-service\n'
step documents-generate cargo run -p documents --offline --locked --profile gate -- generate check
step documents-render cargo run -p documents --offline --locked --profile gate -- render check
step control-register-publication cargo run -p pn --example control_register --offline --locked --profile gate -- . check
step labels-check "$LINTER_BIN" check --root .

run_end=$(date -u +%s%N)
run_load_end=$(load_sample)
sample_resources run_after
if ((failed)); then gate_exit=1; elif ((environment_failed)); then gate_exit=3; else gate_exit=0; fi
printf 'ENVIRONMENT-EXIT=%s\n' "$environment_failed"
printf 'GATE-EXIT=%s WALL=%s LOAD_START=%s LOAD_END=%s' "$gate_exit" "$(seconds "$((run_end - run_start))")" "$run_load_start" "$run_load_end"
print_resources run_before run_after
printf ' OWN_USER_S=%s OWN_SYS_S=%s OWN_TIME_PARTIAL=%s OWN_TIME_MISSING_FIELDS=%s\n' \
    "$total_own_user" "$total_own_sys" "$((own_time_missing_fields > 0))" "$own_time_missing_fields"
exit "$gate_exit"
