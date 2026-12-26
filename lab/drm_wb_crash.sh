#!/bin/sh
# Guest-only deterministic VKMS writeback pending-job failure-boundary
# reproduction. Runs the pinned offline QEMU TCG guest once per fixed case on
# the read-only virtio-9p runtime share (same boot/staging/serial contract as
# lab/drm_session_court.sh). No KVM, no host devices, no network. Each case
# boots a fresh guest so a wedged VKMS writeback state cannot contaminate
# another point. Observed kernel oopses are recorded as evidence.
set -eu

. /pikes/lab/manifest.env

OUT=/lab/out
GUEST=/lab/guest
RUNTIME=/lab/run/runtime
SERIAL_MAX_BYTES=2097152
CASE_TIMEOUT="${PIKES_GUEST_WB_CASE_TIMEOUT:-55}"
TOTAL_TIMEOUT="${PIKES_GUEST_WB_TOTAL_TIMEOUT:-600}"
CASE_MAX_SECONDS="${PIKES_GUEST_WB_MAX_SECONDS:-45}"

SELECTED=""
while [ $# -gt 0 ]; do
    case "$1" in
        --case)
            [ $# -ge 2 ] || { printf 'drm-wb-crash-inner: --case requires a value\n' >&2; exit 2; }
            if [ -z "$SELECTED" ]; then SELECTED="$2"; else SELECTED="$SELECTED
$2"; fi
            shift 2 ;;
        --case-timeout)
            [ $# -ge 2 ] || { printf 'drm-wb-crash-inner: --case-timeout requires a value\n' >&2; exit 2; }
            CASE_TIMEOUT="$2"; shift 2 ;;
        --case-max-seconds)
            [ $# -ge 2 ] || { printf 'drm-wb-crash-inner: --case-max-seconds requires a value\n' >&2; exit 2; }
            CASE_MAX_SECONDS="$2"; shift 2 ;;
        --total-timeout)
            [ $# -ge 2 ] || { printf 'drm-wb-crash-inner: --total-timeout requires a value\n' >&2; exit 2; }
            TOTAL_TIMEOUT="$2"; shift 2 ;;
        *) printf 'drm-wb-crash-inner: unknown argument: %s\n' "$1" >&2; exit 2 ;;
    esac
done
for v in "$CASE_TIMEOUT" "$TOTAL_TIMEOUT" "$CASE_MAX_SECONDS"; do
    case "$v" in ''|*[!0-9]*) printf 'drm-wb-crash-inner: numeric value expected: %s\n' "$v" >&2; exit 2 ;; esac
done
case "$CASE_MAX_SECONDS" in
    0|*[!0-9]*) printf 'drm-wb-crash-inner: invalid case max seconds: %s\n' "$CASE_MAX_SECONDS" >&2; exit 2 ;;
esac

log() { printf 'drm-wb-crash-inner: %s\n' "$*"; }
fail() {
    printf 'PIKES-DRM-WB-CRASH-CONTAINER: status=HARNESS_FAIL reason=%s\n' "$*"
    printf 'drm-wb-crash-inner: FAIL: %s\n' "$*" >&2
    exit 2
}

mkdir -p "$OUT"
[ -f /pikes/lab/guest.lock ] || fail "missing /pikes/lab/guest.lock"

lock_val() {
    awk -F= -v k="$1" '$1 == k { sub(/^[^=]*=/, ""); print; exit }' /pikes/lab/guest.lock
}
for pair in \
    "kernel_image_sha256:vmlinuz" \
    "initramfs_sha256:initramfs.cpio.zst" \
    "kernel_config_sha256:kernel-config.txt"
do
    field="${pair%%:*}"
    file="${pair#*:}"
    [ -s "$GUEST/$file" ] || fail "missing guest artifact $GUEST/$file"
    want="$(lock_val "$field")"
    [ -n "$want" ] || fail "guest.lock missing $field"
    got="$(sha256sum "$GUEST/$file" | awk '{print $1}')"
    [ "$got" = "$want" ] || fail "guest artifact $file hash mismatch (got=$got want=$want)"
done
[ -s "$GUEST/vmlinuz" ] || fail "vmlinuz missing"
command -v qemu-system-x86_64 >/dev/null 2>&1 || fail "qemu-system-x86_64 not present in lab image"

qemu_version="$(qemu-system-x86_64 --version | head -n1)"
dev_kvm="$( [ -e /dev/kvm ] && echo present || echo absent )"
log "qemu: $qemu_version; /dev/kvm=$dev_kvm; accel=tcg; mem=$PIKES_GUEST_MEMORY cpus=$PIKES_GUEST_CPUS; case_timeout=${CASE_TIMEOUT}s total_timeout=${TOTAL_TIMEOUT}s"

log "building current pikes drm-wb-crash binary (feature drm-session-court, offline, locked)"
build_start="$(date +%s)"
if ! cargo build --locked --offline -j "$CARGO_BUILD_JOBS" --features drm-session-court,lab-hooks --bin pikes \
    > "$OUT/cargo-build.log" 2>&1; then
    cat "$OUT/cargo-build.log" >&2
    fail "cargo build --features drm-session-court failed"
fi
build_s=$(( $(date +%s) - build_start ))
BIN=/lab/target/debug/pikes
[ -x "$BIN" ] || fail "built binary missing at $BIN"

rm -rf "$RUNTIME"
mkdir -p "$RUNTIME/lib"
cp "$BIN" "$RUNTIME/pikes"
chmod 755 "$RUNTIME/pikes"
if ! ldd "$BIN" > /tmp/pikes-ldd.txt 2>&1; then
    cat /tmp/pikes-ldd.txt >&2
    fail "ldd failed on built binary"
fi
awk '/=> \// { print $3 } /^[[:space:]]*\/.*ld-linux/ { print $1 }' /tmp/pikes-ldd.txt \
    | LC_ALL=C sort -u > /tmp/pikes-libs.txt
[ -s /tmp/pikes-libs.txt ] || fail "no dynamic libraries resolved for built binary"
while IFS= read -r lib; do
    [ -n "$lib" ] || continue
    [ -r "$lib" ] || fail "runtime library not readable: $lib"
    cp -L "$lib" "$RUNTIME/lib/$(basename "$lib")"
done < /tmp/pikes-libs.txt
[ -f "$RUNTIME/lib/ld-linux-x86-64.so.2" ] || fail "dynamic loader was not staged"
{
    printf 'binary_sha256=%s\n' "$(sha256sum "$RUNTIME/pikes" | awk '{print $1}')"
    printf 'binary_bytes=%s\n' "$(stat -c %s "$RUNTIME/pikes")"
    printf 'libs=%s\n' "$(sed 's|.*/||' /tmp/pikes-libs.txt | tr '\n' ' ')"
} > "$OUT/runtime-manifest.txt"

# Fixed deterministic case list: id|point|action|source_owner|wb_owner|wb_target|holder_fd|expect_healthy
WB_CASES='control_scanout_sigkill|immediate|sigkill|actor|none|dma_heap|0|0
capture_immediate_sigkill|immediate|sigkill|actor|actor|dma_heap|0|0
capture_after_flip_sigkill|after_flip|sigkill|actor|actor|dma_heap|0|0
capture_at_vblank_sigkill|at_vblank|sigkill|actor|actor|dma_heap|0|0
capture_immediate_close_fd|immediate|close_fd|actor|actor|dma_heap|0|0
capture_immediate_drop_master_close|immediate|drop_master_close|actor|actor|dma_heap|0|0
capture_disable_wb_sigkill|after_flip|disable_wb_sigkill|actor|actor|dma_heap|0|0
capture_drain_wb_close|at_vblank|drain_close|actor|actor|dma_heap|0|0
keeper_owns_source_fb_sigkill|immediate|sigkill|keeper|actor|dma_heap|0|0
keeper_owns_wb_fb_sigkill|immediate|sigkill|actor|keeper|dma_heap|0|0
keeper_owns_both_sigkill|immediate|sigkill|keeper|keeper|dma_heap|0|0
holder_device_dmabuf_sigkill|immediate|sigkill|actor|actor|dma_heap|1|0
capture_dumb_target_sigkill|immediate|sigkill|actor|actor|dumb|0|0
keeper_source_after_flip_sigkill|after_flip|sigkill|keeper|actor|dma_heap|0|1
keeper_source_at_vblank_sigkill|at_vblank|sigkill|keeper|actor|dma_heap|0|1
keeper_source_pending_job_sigkill|pending_job|sigkill|keeper|actor|dma_heap|0|1
keeper_source_close_fd|immediate|close_fd|keeper|actor|dma_heap|0|1
keeper_source_disable_wb_sigkill|after_flip|disable_wb_sigkill|keeper|actor|dma_heap|0|0'

kv_of() {
    printf '%s\n' "$1" | tr ' ' '\n' | awk -F= -v k="$2" '$1 == k { sub(/^[^=]*=/, ""); print; exit }'
}

: > "$OUT/receipt.txt"
: > "$OUT/cases.txt"
: > "$OUT/host-summary.txt"
: > "$OUT/guest-metrics.txt"
: > "$OUT/observed-summary.txt"

start_epoch="$(date +%s)"
total=0; passed=0; failed=0; skipped=0
oops_cases=0; vkms_cases=0; panic_cases=0; wedge_cases=0
scanout_ok_cases=0; wb_ok_cases=0; unresponsive_cases=0
keeper_expected_cases=0; keeper_healthy_cases=0; writeback_exact_cases=0
pending_confirmed_cases=0
serial_total=0

while IFS='|' read -r cid point action src wb tgt holder expect_healthy; do
    [ -n "$cid" ] || continue
    expect_healthy="${expect_healthy:-0}"
    if [ -n "$SELECTED" ] && ! printf '%s\n' "$SELECTED" | grep -qx "$cid"; then
        continue
    fi
    total=$((total + 1))
    now="$(date +%s)"
    if [ $((now - start_epoch)) -ge "$TOTAL_TIMEOUT" ]; then
        printf 'PIKES-DRM-WB-CRASH-HOST: case=%s verdict=SKIP reason=total_timeout\n' "$cid" >> "$OUT/cases.txt"
        skipped=$((skipped + 1))
        failed=$((failed + 1))
        continue
    fi
    printf 'mode=wb-crash\ncase=%s\npoint=%s\naction=%s\nsource_owner=%s\nwb_owner=%s\nwb_target=%s\nholder_fd=%s\nexpect_healthy=%s\nmax_seconds=%s\n' \
        "$cid" "$point" "$action" "$src" "$wb" "$tgt" "$holder" "$expect_healthy" "$CASE_MAX_SECONDS" > "$RUNTIME/court-config"
    chmod 644 "$RUNTIME/court-config"
    serial="$OUT/serial-case-$cid.log"
    receipt="$OUT/receipt-case-$cid.txt"
    rm -f "$serial" "$receipt"
    boot_start="$(date +%s)"
    set +e
    timeout -k 3 -s TERM "$CASE_TIMEOUT" qemu-system-x86_64 \
        -accel tcg \
        -machine pc \
        -cpu qemu64 \
        -smp "$PIKES_GUEST_CPUS" \
        -m "$PIKES_GUEST_MEMORY" \
        -nodefaults -no-user-config \
        -display none -monitor none \
        -serial "file:$serial" \
        -no-reboot \
        -kernel "$GUEST/vmlinuz" \
        -initrd "$GUEST/initramfs.cpio.zst" \
        -append "console=ttyS0 quiet loglevel=3 rdinit=/init panic=1" \
        -device virtio-gpu-pci,xres=320,yres=240 \
        -virtfs "local,path=$RUNTIME,mount_tag=runtime,security_model=none,readonly=on" \
        -net none
    qemu_exit=$?
    set -e
    wall=$(( $(date +%s) - boot_start ))
    bytes=0
    [ -f "$serial" ] && bytes="$(stat -c %s "$serial" 2>/dev/null || echo 0)"
    oversize=no
    if [ "$bytes" -gt "$SERIAL_MAX_BYTES" ]; then
        oversize=yes
        head -c "$SERIAL_MAX_BYTES" "$serial" > "$serial.bounded" && mv "$serial.bounded" "$serial"
    fi
    serial_total=$((serial_total + bytes))
    grep -a '^PIKES-DRM' "$serial" 2>/dev/null | tr -d '\r' > "$receipt" || true
    {
        printf 'PIKES-DRM-WB-CRASH-HOST: case=%s point=%s action=%s source_owner=%s wb_owner=%s wb_target=%s holder_fd=%s expect_healthy=%s qemu_exit=%s wall_s=%s serial_bytes=%s oversize=%s\n' \
            "$cid" "$point" "$action" "$src" "$wb" "$tgt" "$holder" "$expect_healthy" "$qemu_exit" "$wall" "$bytes" "$oversize"
        cat "$receipt"
    } >> "$OUT/receipt.txt"

    result_line="$(grep -a '^PIKES-DRM-WB-CRASH: case_result=' "$receipt" | tail -n 1 || true)"
    verdict=""
    reason=""
    observation=""
    oops="no"
    vkms="0"
    panic="0"
    scanout="no"
    wb_ok="no"
    unresponsive="0"
    recovered="na"
    oops_fn="none"
    writeback_exact="na"
    actor_pending_confirmed="na"
    if [ -n "$result_line" ]; then
        verdict="$(kv_of "$result_line" verdict)"
        reason="$(kv_of "$result_line" reason)"
        observation="$(kv_of "$result_line" observation)"
        oops="$(kv_of "$result_line" oops_observed)"
        oops_fn="$(kv_of "$result_line" oops_function)"
        vkms="$(kv_of "$result_line" vkms_composer_worker)"
        panic="$(kv_of "$result_line" kernel_panic)"
        scanout="$(kv_of "$result_line" scanout_ok)"
        wb_ok="$(kv_of "$result_line" writeback_ok)"
        writeback_exact="$(kv_of "$result_line" writeback_exact)"
        actor_pending_confirmed="$(kv_of "$result_line" actor_pending_confirmed)"
        unresponsive="$(kv_of "$result_line" probe_unresponsive)"
        recovered="$(kv_of "$result_line" writeback_recovered_later)"
        [ -n "$oops" ] || oops=no
        [ -n "$oops_fn" ] || oops_fn=none
        [ -n "$vkms" ] || vkms=0
        [ -n "$panic" ] || panic=0
        [ -n "$scanout" ] || scanout=no
        [ -n "$wb_ok" ] || wb_ok=no
        [ -n "$writeback_exact" ] || writeback_exact=na
        [ -n "$actor_pending_confirmed" ] || actor_pending_confirmed=na
        [ -n "$unresponsive" ] || unresponsive=0
        [ -n "$verdict" ] || verdict=FAIL
        # Independence check: coordinator klog classification may miss a fault
        # when console/syslog access is limited. Scan the bounded raw serial too.
        if grep -aqE 'Oops:|BUG: unable to handle|general protection fault|Unable to handle kernel|kernel BUG at|Kernel panic' "$serial" 2>/dev/null; then
            if [ "$oops" != "yes" ]; then
                oops=yes
                [ "$oops_fn" = none ] && oops_fn=serial_kernel_fault
                observation="${observation:-none}+serial_kernel_fault"
            fi
            if grep -aq 'vkms_composer_worker' "$serial" 2>/dev/null; then vkms=1; fi
            if grep -aq 'Kernel panic' "$serial" 2>/dev/null; then panic=1; fi
            if [ "$vkms" = "1" ] && [ "$oops_fn" = "serial_kernel_fault" ]; then
                oops_fn="vkms_composer_worker_or_trace"
            fi
        fi
    else
        started="$(grep -ac '^PIKES-DRM-WB-CRASH: case_start=' "$receipt" || true)"
        raw_fault=no
        if grep -aqE 'Kernel panic|Oops:|BUG: unable to handle|general protection fault|Unable to handle kernel|kernel BUG at' "$serial" 2>/dev/null; then
            raw_fault=yes
        fi
        if [ "$started" -gt 0 ] && [ "$raw_fault" = yes ]; then
            verdict="PASS"
            observation="serial_kernel_fault_no_receipt"
            oops="yes"
            if grep -aq 'vkms_composer_worker' "$serial" 2>/dev/null; then vkms="1"; fi
            if grep -aq 'Kernel panic' "$serial" 2>/dev/null; then panic="1"; fi
            scanout="no"; wb_ok="no"; unresponsive="1"
            recovered="no"
        else
            verdict="FAIL"
            reason="no_case_result"
            if [ "$qemu_exit" = "124" ]; then reason="case_timeout_no_result"; fi
            [ "$started" -gt 0 ] || reason="boot_or_case_start_missing"
        fi
    fi
    if [ "$verdict" = "PASS" ]; then passed=$((passed + 1)); else failed=$((failed + 1)); fi
    if [ "$oops" = "yes" ]; then oops_cases=$((oops_cases + 1)); fi
    if [ "$vkms" = "1" ]; then vkms_cases=$((vkms_cases + 1)); fi
    if [ "$panic" = "1" ]; then panic_cases=$((panic_cases + 1)); fi
    if [ "$wb_ok" != "yes" ]; then wedge_cases=$((wedge_cases + 1)); fi
    if [ "$scanout" = "yes" ]; then scanout_ok_cases=$((scanout_ok_cases + 1)); fi
    if [ "$wb_ok" = "yes" ]; then wb_ok_cases=$((wb_ok_cases + 1)); fi
    if [ "$unresponsive" = "1" ]; then unresponsive_cases=$((unresponsive_cases + 1)); fi
    if [ "$writeback_exact" = "yes" ]; then writeback_exact_cases=$((writeback_exact_cases + 1)); fi
    if [ "$actor_pending_confirmed" = "yes" ]; then pending_confirmed_cases=$((pending_confirmed_cases + 1)); fi
    if [ "$expect_healthy" = "1" ]; then
        keeper_expected_cases=$((keeper_expected_cases + 1))
        if [ "$verdict" = "PASS" ] && [ "$scanout" = "yes" ] && [ "$wb_ok" = "yes" ] && [ "$writeback_exact" = "yes" ] && [ "$oops" != "yes" ] && [ "$panic" != "1" ]; then
            keeper_healthy_cases=$((keeper_healthy_cases + 1))
        fi
    fi

    printf 'PIKES-DRM-WB-CRASH-HOST: case=%s verdict=%s reason=%s observation=%s oops_observed=%s oops_function=%s vkms_composer_worker=%s kernel_panic=%s scanout_ok=%s writeback_ok=%s writeback_exact=%s actor_pending_confirmed=%s writeback_recovered_later=%s probe_unresponsive=%s expect_healthy=%s qemu_exit=%s wall_s=%s serial_bytes=%s artifact_serial=%s artifact_receipt=%s\n' \
        "$cid" "$verdict" "${reason:-none}" "${observation:-none}" "$oops" "$oops_fn" "$vkms" "$panic" "$scanout" "$wb_ok" "$writeback_exact" "$actor_pending_confirmed" "$recovered" "$unresponsive" "$expect_healthy" "$qemu_exit" "$wall" "$bytes" "$serial" "$receipt" >> "$OUT/cases.txt"
    printf 'PIKES-DRM-WB-CRASH-HOST: case=%s verdict=%s observation=%s oops_observed=%s oops_function=%s vkms_composer_worker=%s kernel_panic=%s scanout_ok=%s writeback_ok=%s probe_unresponsive=%s recovered_later=%s qemu_exit=%s wall_s=%s\n' \
        "$cid" "$verdict" "${observation:-none}" "$oops" "$oops_fn" "$vkms" "$panic" "$scanout" "$wb_ok" "$unresponsive" "$recovered" "$qemu_exit" "$wall"
    log "case=$cid verdict=$verdict oops=$oops fn=$oops_fn vkms_composer_worker=$vkms kernel_panic=$panic scanout_ok=$scanout writeback_ok=$wb_ok probe_unresponsive=$unresponsive wall=${wall}s qemu_exit=$qemu_exit"
done <<EOF
$WB_CASES
EOF

result="FAIL"
reason="failed_cases=$failed"
if [ "$total" = "0" ]; then
    reason="no_cases_selected"
elif [ "$failed" = "0" ] && [ "$passed" -gt 0 ] && [ "$skipped" = "0" ]; then
    result="PASS"
    reason="experiment_completed_observed_oops_cases=$oops_cases"
fi
{
    printf 'result=%s\n' "$result"
    printf 'reason=%s\n' "$reason"
    printf 'cases_total=%s\n' "$total"
    printf 'cases_passed=%s\n' "$passed"
    printf 'cases_failed=%s\n' "$failed"
    printf 'cases_skipped=%s\n' "$skipped"
    printf 'observed_oops_cases=%s\n' "$oops_cases"
    printf 'observed_vkms_composer_oops_cases=%s\n' "$vkms_cases"
    printf 'observed_kernel_panic_cases=%s\n' "$panic_cases"
    printf 'observed_wedge_cases=%s\n' "$wedge_cases"
    printf 'observed_scanout_ok_cases=%s\n' "$scanout_ok_cases"
    printf 'observed_writeback_ok_cases=%s\n' "$wb_ok_cases"
    printf 'observed_writeback_exact_cases=%s\n' "$writeback_exact_cases"
    printf 'observed_pending_confirmed_cases=%s\n' "$pending_confirmed_cases"
    printf 'keeper_expected_healthy_cases=%s\n' "$keeper_expected_cases"
    printf 'keeper_healthy_cases=%s\n' "$keeper_healthy_cases"
    printf 'observed_probe_unresponsive_cases=%s\n' "$unresponsive_cases"
} > "$OUT/host-summary.txt"

vmlinuz_sha="$(sha256sum "$GUEST/vmlinuz" | awk '{print $1}')"
initramfs_sha="$(sha256sum "$GUEST/initramfs.cpio.zst" | awk '{print $1}')"
binary_sha="$(sha256sum "$RUNTIME/pikes" | awk '{print $1}')"
total_wall=$(( $(date +%s) - start_epoch ))
{
    printf 'qemu_version=%s\n' "$qemu_version"
    printf 'accel=tcg\n'
    printf 'dev_kvm=%s\n' "$dev_kvm"
    printf 'guest_memory=%s\n' "$PIKES_GUEST_MEMORY"
    printf 'guest_cpus=%s\n' "$PIKES_GUEST_CPUS"
    printf 'case_timeout_s=%s\n' "$CASE_TIMEOUT"
    printf 'total_timeout_s=%s\n' "$TOTAL_TIMEOUT"
    printf 'case_max_seconds=%s\n' "$CASE_MAX_SECONDS"
    printf 'total_wall_s=%s\n' "$total_wall"
    printf 'build_s=%s\n' "$build_s"
    printf 'serial_total_bytes=%s\n' "$serial_total"
    printf 'binary_sha256=%s\n' "$binary_sha"
    printf 'guest_kernel_image_sha256=%s\n' "$vmlinuz_sha"
    printf 'guest_initramfs_sha256=%s\n' "$initramfs_sha"
    printf 'mode=wb-crash\n'
} > "$OUT/guest-metrics.txt"

printf 'PIKES-DRM-WB-CRASH-HOST: result=%s reason=%s cases=%s passed=%s failed=%s skipped=%s observed_oops_cases=%s observed_vkms_composer_oops_cases=%s observed_kernel_panic_cases=%s observed_wedge_cases=%s observed_scanout_ok_cases=%s observed_writeback_ok_cases=%s observed_writeback_exact_cases=%s observed_pending_confirmed_cases=%s keeper_expected_healthy_cases=%s keeper_healthy_cases=%s observed_probe_unresponsive_cases=%s\n' \
    "$result" "$reason" "$total" "$passed" "$failed" "$skipped" \
    "$oops_cases" "$vkms_cases" "$panic_cases" "$wedge_cases" \
    "$scanout_ok_cases" "$wb_ok_cases" "$writeback_exact_cases" "$pending_confirmed_cases" \
    "$keeper_expected_cases" "$keeper_healthy_cases" "$unresponsive_cases" >> "$OUT/receipt.txt"
if [ "$result" = "PASS" ]; then
    exit 0
fi
exit 1
