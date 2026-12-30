#!/bin/sh
# Permanent architecture regression budget gate. Runs inside the bounded lab
# container (see `./lab/run budget`). POSIX sh + awk only; no Python.
#
# These are lab regression gates, not hardware or hard real-time guarantees.
set -eu

. /pikes/lab/budgets.env
OUT="${PIKES_ARTIFACT_DIR:-/lab/out}"
mkdir -p "$OUT"
FAIL=0

check_le() {
    _name="$1"
    _value="$2"
    _limit="$3"
    if [ "$_value" -le "$_limit" ]; then
        _status=yes
    else
        _status=no
        FAIL=1
    fi
    printf 'budget_%s=%s value=%s limit=%s\n' "$_name" "$_status" "$_value" "$_limit"
}

# --- Trusted production source size ----------------------------------------
cd /pikes
find src -name '*.rs' ! -path 'src/backend/*' ! -path 'src/compat_adapter/*' ! -path 'src/bin/*' ! -path 'src/cli/*' ! -name 'lock_fixture.rs' | sort > /tmp/budget-prod-files.txt
awk '
FNR == 1 {
    if (NR > 1) print n, raw, prev
    prev = FILENAME
    n = 0
    raw = 0
    skip = 0
}
{
    raw++
    if (skip) next
    t = $0
    sub(/^[ \t]+/, "", t)
    if (t ~ /^#\[cfg\(test\)\]/) { skip = 1; next }
    if (t == "" || t ~ /^\/\// || t ~ /^\/\*/) next
    n++
}
END { if (NR > 0) print n, raw, prev }
' $(cat /tmp/budget-prod-files.txt) > /tmp/budget-sloc-raw.txt
sort -nr /tmp/budget-sloc-raw.txt > /tmp/budget-sloc.txt
awk 'NR <= 12 { printf "budget_top_sloc=%s path=%s raw=%s\n", $1, $3, $2 }' /tmp/budget-sloc.txt
TOTAL_SLOC=$(awk '{ s += $1 } END { print s + 0 }' /tmp/budget-sloc.txt)
MAX_MODULE_SLOC=$(awk 'NR == 1 { print $1 + 0 }' /tmp/budget-sloc.txt)
check_le source_total_sloc "$TOTAL_SLOC" "$SOURCE_TOTAL_SLOC_BUDGET"
check_le source_max_module_sloc "$MAX_MODULE_SLOC" "$SOURCE_MAX_MODULE_SLOC_BUDGET"
check_sloc_file() {
    _file="$1"
    _limit="$2"
    _value=$(awk -v f="$_file" '$3 == f { print $1; found = 1 } END { if (!found) print 999999 }' /tmp/budget-sloc.txt)
    check_le "source_${_file}" "$_value" "$_limit"
}
check_sloc_file src/core/control.rs "$SOURCE_CONTROL_SLOC_BUDGET"
check_sloc_file src/core/control_presentation.rs "$SOURCE_CONTROL_PRESENTATION_SLOC_BUDGET"
check_sloc_file src/session/control_plane.rs "$SOURCE_CONTROL_PLANE_SLOC_BUDGET"
check_sloc_file src/control_cli.rs "$SOURCE_CONTROL_CLI_SLOC_BUDGET"
SESSION_RAW=$(wc -l < src/session/mod.rs | tr -d ' ')
check_le source_session_mod_raw_lines "$SESSION_RAW" "$SOURCE_SESSION_MOD_MAX_RAW_LINES_BUDGET"

# --- Renderer/worker production source size (separate from authority) -------
RENDERER_SLOC=$(awk '
    FNR == 1 { skip = 0 }
    /^[ \t]*#\[cfg\(test\)\]/ { skip = 1; next }
    skip { next }
    {
        t = $0
        sub(/^[ \t]+/, "", t)
        if (t == "" || t ~ /^\/\// || t ~ /^\/\*/) next
        n++
    }
    END { print n + 0 }
' src/backend/software.rs src/backend/worker.rs)
check_le renderer_sloc "$RENDERER_SLOC" "$RENDERER_SLOC_BUDGET"

# --- Replaceable nested presenter production source (separate, D98) ---------
NESTED_PRESENTER_SLOC=$(awk '
    FNR == 1 { skip = 0 }
    /^[ \t]*#\[cfg\(test\)\]/ { skip = 1; next }
    skip { next }
    {
        t = $0
        sub(/^[ \t]+/, "", t)
        if (t == "" || t ~ /^\/\// || t ~ /^\/\*/) next
        n++
    }
    END { print n + 0 }
' src/backend/nested_worker.rs)
check_le nested_presenter_sloc "$NESTED_PRESENTER_SLOC" "$NESTED_PRESENTER_SLOC_BUDGET"

# --- External compatibility adapters (separate from authority) --------------
find src/compat_adapter src/bin -name '*.rs' | sort > /tmp/budget-adapter-files.txt
awk '
FNR == 1 {
    if (NR > 1) print n, raw, prev
    prev = FILENAME
    n = 0
    raw = 0
    skip = 0
}
{
    raw++
    if (skip) next
    t = $0
    sub(/^[ \t]+/, "", t)
    if (t ~ /^#\[cfg\(test\)\]/) { skip = 1; next }
    if (t == "" || t ~ /^\/\// || t ~ /^\/\*/) next
    n++
}
END { if (NR > 0) print n, raw, prev }
' $(cat /tmp/budget-adapter-files.txt) > /tmp/budget-adapter-sloc.txt
sort -nr /tmp/budget-adapter-sloc.txt > /tmp/budget-adapter-sloc-ranked.txt
awk 'NR <= 8 { printf "budget_adapter_sloc=%s path=%s raw=%s\n", $1, $3, $2 }' /tmp/budget-adapter-sloc-ranked.txt
ADAPTER_RUST_SLOC=$(awk '{ s += $1 } END { print s + 0 }' /tmp/budget-adapter-sloc-ranked.txt)
check_le adapter_rust_sloc "$ADAPTER_RUST_SLOC" "$ADAPTER_RUST_SLOC_BUDGET"
ADAPTER_LUA_SHIM_LINES=$(wc -l < src/compat_adapter/hl_shim.lua | tr -d ' ')
check_le adapter_lua_shim_lines "$ADAPTER_LUA_SHIM_LINES" "$ADAPTER_LUA_SHIM_LINES_BUDGET"

# --- Client presentation module (binary-only, separate from authority, D145) --
find src/cli -name '*.rs' | sort > /tmp/budget-cli-files.txt
awk '
FNR == 1 {
    if (NR > 1) print n, raw, prev
    prev = FILENAME
    n = 0
    raw = 0
    skip = 0
}
{
    raw++
    if (skip) next
    t = $0
    sub(/^[ \t]+/, "", t)
    if (t ~ /^#\[cfg\(test\)\]/) { skip = 1; next }
    if (t == "" || t ~ /^\/\// || t ~ /^\/\*/) next
    n++
}
END { if (NR > 0) print n, raw, prev }
' $(cat /tmp/budget-cli-files.txt) > /tmp/budget-cli-sloc-raw.txt
sort -nr /tmp/budget-cli-sloc-raw.txt > /tmp/budget-cli-sloc.txt
awk 'NR <= 8 { printf "client_presentation_top_sloc=%s path=%s raw=%s\n", $1, $3, $2 }' /tmp/budget-cli-sloc.txt
CLIENT_PRESENTATION_SLOC=$(awk '{ s += $1 } END { print s + 0 }' /tmp/budget-cli-sloc.txt)
check_le client_presentation_sloc "$CLIENT_PRESENTATION_SLOC" "$CLIENT_PRESENTATION_SLOC_BUDGET"
DEPLOYMENT_SLOC=$((TOTAL_SLOC + RENDERER_SLOC + NESTED_PRESENTER_SLOC + ADAPTER_RUST_SLOC + CLIENT_PRESENTATION_SLOC))
check_le deployment_sloc "$DEPLOYMENT_SLOC" "$DEPLOYMENT_SLOC_BUDGET"
printf 'budget_deployment_sloc_breakdown=authority_%s renderer_%s nested_%s adapter_%s client_presentation_%s\n' "$TOTAL_SLOC" "$RENDERER_SLOC" "$NESTED_PRESENTER_SLOC" "$ADAPTER_RUST_SLOC" "$CLIENT_PRESENTATION_SLOC"

# --- Dependency count -------------------------------------------------------
LOCK_PACKAGES=$(grep -c '^\[\[package\]\]' Cargo.lock)
check_le lock_packages "$LOCK_PACKAGES" "$LOCK_PACKAGE_BUDGET"
DEPS_NORMAL=$(cargo tree --locked --offline --edges normal --prefix none 2>/dev/null | awk 'NF { print $1 }' | sort -u | wc -l | tr -d ' ')
DEPS_ALL=$(cargo tree --locked --offline --edges all --prefix none 2>/dev/null | awk 'NF { print $1 }' | sort -u | wc -l | tr -d ' ')
check_le deps_normal_unique "$DEPS_NORMAL" "$DEPS_NORMAL_BUDGET"
check_le deps_all_unique "$DEPS_ALL" "$DEPS_ALL_BUDGET"

# --- Default-suite source/dependency/protocol budget test -------------------
cargo test --locked --offline --test architecture_budget -j "$CARGO_BUILD_JOBS" -- --nocapture

# --- Release binary size ----------------------------------------------------
cargo build --locked --offline --release -j "$CARGO_BUILD_JOBS"
BIN="$CARGO_TARGET_DIR/release/pikes"
cp "$BIN" /tmp/pikes-budget-unstripped
cp "$BIN" /tmp/pikes-budget-stripped
strip /tmp/pikes-budget-stripped
UNSTRIPPED=$(stat -c %s /tmp/pikes-budget-unstripped)
STRIPPED=$(stat -c %s /tmp/pikes-budget-stripped)
# Unstripped binary size is a non-gating diagnostic metric; stripped
# deployment/executable size remains the strict budget.
printf 'diagnostic_binary_unstripped_bytes=%s reference=%s\n' "$UNSTRIPPED" "$BINARY_UNSTRIPPED_BYTES_BUDGET"
check_le binary_stripped_bytes "$STRIPPED" "$BINARY_STRIPPED_BYTES_BUDGET"
ADAPTER_BIN="$CARGO_TARGET_DIR/release/pikes-compat-lua"
cp "$ADAPTER_BIN" /tmp/pikes-adapter-unstripped
cp "$ADAPTER_BIN" /tmp/pikes-adapter-stripped
strip /tmp/pikes-adapter-stripped
ADAPTER_UNSTRIPPED=$(stat -c %s /tmp/pikes-adapter-unstripped)
ADAPTER_STRIPPED=$(stat -c %s /tmp/pikes-adapter-stripped)
printf 'diagnostic_adapter_binary_unstripped_bytes=%s reference=%s\n' "$ADAPTER_UNSTRIPPED" "$ADAPTER_BINARY_UNSTRIPPED_BYTES_BUDGET"
check_le adapter_binary_stripped_bytes "$ADAPTER_STRIPPED" "$ADAPTER_BINARY_STRIPPED_BYTES_BUDGET"
printf 'budget_adapter_binary=stripped_%s\n' "$ADAPTER_STRIPPED"
HYPR_ADAPTER_BIN="$CARGO_TARGET_DIR/release/pikes-compat-hypr"
cp "$HYPR_ADAPTER_BIN" /tmp/pikes-hypr-adapter-unstripped
cp "$HYPR_ADAPTER_BIN" /tmp/pikes-hypr-adapter-stripped
strip /tmp/pikes-hypr-adapter-stripped
HYPR_ADAPTER_UNSTRIPPED=$(stat -c %s /tmp/pikes-hypr-adapter-unstripped)
HYPR_ADAPTER_STRIPPED=$(stat -c %s /tmp/pikes-hypr-adapter-stripped)
printf 'hypr_adapter_unstripped_bytes=%s\n' "$HYPR_ADAPTER_UNSTRIPPED"
printf 'hypr_adapter_stripped_bytes=%s\n' "$HYPR_ADAPTER_STRIPPED"
printf 'diagnostic_hypr_adapter_binary_unstripped_bytes=%s reference=%s\n' "$HYPR_ADAPTER_UNSTRIPPED" "$HYPR_ADAPTER_BINARY_UNSTRIPPED_BYTES_BUDGET"
check_le hypr_adapter_binary_stripped_bytes "$HYPR_ADAPTER_STRIPPED" "$HYPR_ADAPTER_BINARY_STRIPPED_BYTES_BUDGET"
printf 'budget_hypr_adapter_binary=stripped_%s\n' "$HYPR_ADAPTER_STRIPPED"
DEPLOYMENT_STRIPPED=$((STRIPPED + ADAPTER_STRIPPED + HYPR_ADAPTER_STRIPPED))
check_le deployment_stripped_bytes "$DEPLOYMENT_STRIPPED" "$DEPLOYMENT_STRIPPED_BYTES_BUDGET"
printf 'budget_deployment_binary=stripped_%s\n' "$DEPLOYMENT_STRIPPED"

# --- Authority ready RSS and idle CPU/context switches ----------------------
rm -rf /tmp/budget-run /tmp/budget-session.log
mkdir -p /tmp/budget-run
"$BIN" session --runtime-dir /tmp/budget-run --worker-stall-ms 1000 --worker-retire-grace-ms 3000 > /tmp/budget-session.log 2>&1 &
SPID=$!
_i=0
while [ ! -f /tmp/budget-run/ready ] && [ "$_i" -lt 100 ]; do sleep 0.05; _i=$((_i + 1)); done
_i=0
while [ "$_i" -lt 100 ]; do
    if "$BIN" ctl --runtime-dir /tmp/budget-run status 2>/dev/null | grep -q '^phase=running'; then break; fi
    sleep 0.05
    _i=$((_i + 1))
done
sleep 0.1
RSS_KIB=$(awk '/^VmRSS:/ { print $2 }' "/proc/$SPID/status" 2>/dev/null || echo 0)
T0=$(awk '{ print $14 + $15 }' "/proc/$SPID/stat" 2>/dev/null || echo 0)
C0=$(awk '/^voluntary_ctxt_switches:/ { v = $2 } /^nonvoluntary_ctxt_switches:/ { n = $2 } END { print v + n }' "/proc/$SPID/status" 2>/dev/null || echo 0)
SLEEP_S=$(awk -v ms="$IDLE_WINDOW_MS" 'BEGIN { printf "%.3f", ms / 1000.0 }')
sleep "$SLEEP_S"
T1=$(awk '{ print $14 + $15 }' "/proc/$SPID/stat" 2>/dev/null || echo 0)
C1=$(awk '/^voluntary_ctxt_switches:/ { v = $2 } /^nonvoluntary_ctxt_switches:/ { n = $2 } END { print v + n }' "/proc/$SPID/status" 2>/dev/null || echo 0)
IDLE_CPU_NS=$(( (T1 - T0) * 10000000 ))
IDLE_CTX=$(( C1 - C0 ))
"$BIN" ctl --runtime-dir /tmp/budget-run quit >/dev/null 2>&1 || true
wait "$SPID" 2>/dev/null || true
printf 'budget_authority_idle_window_ms=%s\n' "$IDLE_WINDOW_MS"
check_le authority_ready_rss_kib "$RSS_KIB" "$AUTHORITY_READY_RSS_KIB_BUDGET"
check_le authority_idle_cpu_ns "$IDLE_CPU_NS" "$IDLE_CPU_NS_BUDGET"
check_le authority_idle_ctx_switches "$IDLE_CTX" "$IDLE_CTX_SWITCH_BUDGET"

# --- Allocation and control-plane interference benches (release, bounded) ---
cargo test --locked --offline --features lab-hooks --release -j "$CARGO_BUILD_JOBS" --test bench -- --exact --test-threads=1 --nocapture monolithic_vs_split_worker_same_backend
cargo test --locked --offline --features lab-hooks --release -j "$CARGO_BUILD_JOBS" --test bench -- --exact --test-threads=1 --nocapture workload5_static_desktop_idle
cargo test --locked --offline --features lab-hooks --release -j "$CARGO_BUILD_JOBS" --test bench -- --exact --test-threads=1 --nocapture control_plane_interference_bound

# --- Tighter statistical performance court targets (D73) -------------------
cargo test --locked --offline --features lab-hooks --release -j "$CARGO_BUILD_JOBS" --test perf_court -- --ignored --exact --test-threads=1 --nocapture control_plane_performance_court

if [ "$FAIL" = "0" ]; then
    printf 'budget_verdict=PASS\n'
else
    printf 'budget_verdict=FAIL\n'
    exit 1
fi
