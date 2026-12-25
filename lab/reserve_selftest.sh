#!/bin/sh
# Mocked small-host reserve-policy test for lab/budget.awk.
#
# Runs inside the bounded lab container (network disabled) against synthetic
# meminfo/cgroup files; it never reads or exhausts the real host. The launcher
# uses the same budget.awk on /proc/meminfo and /sys/fs/cgroup.
set -eu

AWK=/pikes/lab/budget.awk
ROOT="/tmp/pikes-reserve-selftest-$$"
CG="$ROOT/cg"
MI="$ROOT/meminfo"
mkdir -p "$CG/limit/child"
trap 'rm -rf "$ROOT"' EXIT INT TERM

_fail=0
fail_count=0

expect() {
    if [ "$2" = "$3" ]; then
        printf 'reserve-selftest: PASS %s=%s\n' "$1" "$3"
    else
        printf 'reserve-selftest: FAIL %s got=%s want=%s\n' "$1" "$2" "$3"
        _fail=1
        fail_count=$((fail_count + 1))
    fi
}

run_case() {
    awk -v meminfo="$1" -v cgroot="$2" -v cgrel="$3" -v requested="$4" \
        -v cpus=2 -v pids=256 -f "$AWK"
}

val() {
    printf '%s\n' "$1" | awk -F= -v k="$2" '$1 == k { print $2; exit }'
}

# --- Case A: 8 GiB host, 6 GiB available, no cgroup limits (request 4g). -----
# usable=6 GiB, headroom=max(4 GiB, 1.8 GiB)=4 GiB, ceiling=2 GiB.
printf 'MemTotal:       8388608 kB\nMemAvailable:   6291456 kB\n' > "$MI"
A="$(run_case "$MI" "$CG" / 4g)"
expect A_ceiling "$(val "$A" BUDGET_MEM_BYTES)" 2147483648
expect A_usable "$(val "$A" BUDGET_USABLE_BYTES)" 6442450944
expect A_headroom "$(val "$A" BUDGET_HEADROOM_BYTES)" 4294967296
expect A_total "$(val "$A" BUDGET_HOST_TOTAL_BYTES)" 8589934592
expect A_avail "$(val "$A" BUDGET_HOST_AVAIL_BYTES)" 6442450944
expect A_parent_max "$(val "$A" BUDGET_PARENT_MAX)" -1
expect A_parent_avail "$(val "$A" BUDGET_PARENT_AVAIL)" -1

# --- Case A2: a non-numeric cgroup memory.max ("max") is ignored. ------------
printf 'max\n' > "$CG/memory.max"
printf '999999999\n' > "$CG/memory.current"
A2="$(run_case "$MI" "$CG" / 4g)"
expect A2_ceiling "$(val "$A2" BUDGET_MEM_BYTES)" 2147483648
expect A2_parent_max "$(val "$A2" BUDGET_PARENT_MAX)" -1
rm -f "$CG/memory.max" "$CG/memory.current"

# --- Case B: tiny 2 GiB host, 1 GiB available: ceiling collapses to 0 and the
# launcher's refuse_budget floor (1 GiB) rejects heavy work. -----------------
printf 'MemTotal:       2097152 kB\nMemAvailable:   1048576 kB\n' > "$MI"
B="$(run_case "$MI" "$CG" / 4g)"
expect B_ceiling "$(val "$B" BUDGET_MEM_BYTES)" 0
expect B_usable "$(val "$B" BUDGET_USABLE_BYTES)" 1073741824
expect B_headroom "$(val "$B" BUDGET_HEADROOM_BYTES)" 4294967296

# --- Case C: parent/child cgroup limits cap usable memory (request 4g). -----
# mem total=32 GiB avail=24 GiB; parent max=12 GiB cur=2 GiB (10 GiB left);
# child max=8 GiB cur=1 GiB (7 GiB left) => usable=7 GiB, headroom=4 GiB,
# ceiling=3 GiB. Root "max" is ignored.
printf 'MemTotal:       33554432 kB\nMemAvailable:   25165824 kB\n' > "$MI"
printf 'max\n' > "$CG/memory.max"
mkdir -p "$CG/parent/child"
printf '12884901888\n' > "$CG/parent/memory.max"
printf '2147483648\n' > "$CG/parent/memory.current"
printf '8589934592\n' > "$CG/parent/child/memory.max"
printf '1073741824\n' > "$CG/parent/child/memory.current"
C="$(run_case "$MI" "$CG" /parent/child 4g)"
expect C_ceiling "$(val "$C" BUDGET_MEM_BYTES)" 3221225472
expect C_usable "$(val "$C" BUDGET_USABLE_BYTES)" 7516192768
expect C_headroom "$(val "$C" BUDGET_HEADROOM_BYTES)" 4294967296
expect C_parent_max "$(val "$C" BUDGET_PARENT_MAX)" 8589934592
expect C_parent_avail "$(val "$C" BUDGET_PARENT_AVAIL)" 7516192768

# --- Case D: 5 GiB parent limit leaves exactly the 1 GiB floor accepted. -----
printf 'MemTotal:       16777216 kB\nMemAvailable:   12582912 kB\n' > "$MI"
printf '5368709120\n' > "$CG/limit/memory.max"
printf '0\n' > "$CG/limit/memory.current"
D="$(run_case "$MI" "$CG" /limit/child 4g)"
expect D_ceiling "$(val "$D" BUDGET_MEM_BYTES)" 1073741824
expect D_usable "$(val "$D" BUDGET_USABLE_BYTES)" 5368709120
expect D_headroom "$(val "$D" BUDGET_HEADROOM_BYTES)" 4294967296

# --- Case E: explicit request below headroom cap (1536m on 6 GiB host). -------
printf 'MemTotal:       8388608 kB\nMemAvailable:   6291456 kB\n' > "$MI"
E="$(run_case "$MI" "$CG" / 1536m)"
expect E_ceiling "$(val "$E" BUDGET_MEM_BYTES)" 1610612736
expect E_requested "$(val "$E" BUDGET_REQUESTED_BYTES)" 1610612736

if [ "$_fail" -eq 0 ]; then
    printf 'reserve-selftest: PASS all mocked cases (0 failures)\n'
    exit 0
fi
printf 'reserve-selftest: FAIL failures=%s\n' "$fail_count"
exit 1
