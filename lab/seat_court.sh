#!/bin/sh
# Offline bounded QEMU TCG guest seat broker / virtual-device kernel input
# court. The guest-local seat broker creates real uinput virtual keyboard/mouse
# devices, reads kernel /dev/input/event* evdev and delivers normalized typed
# events to the persistent Pikes authority over its private input-source IPC.
# Guest-only seat fixture: no host input/devices, no seatd/logind/libseat/VT,
# no DRM-master mediation, no physical GPU. The immutable initramfs is reused:
# `pikes drm-probe` reads the staged `court-config` with `mode=seat-court`.
set -eu

. /pikes/lab/manifest.env

OUT=/lab/out
GUEST=/lab/guest
RUNTIME=/lab/run/runtime
SERIAL="$OUT/serial.log"
SERIAL_MAX_BYTES=4194304

SEED="${PIKES_GUEST_SEAT_SEED:-20261225}"
COUNT="${PIKES_GUEST_SEAT_COUNT:-2}"
MAX_SECONDS="${PIKES_GUEST_SEAT_MAX_SECONDS:-200}"
while [ $# -gt 0 ]; do
    case "$1" in
        --seed) SEED="${2:-}"; shift 2 ;;
        --count) COUNT="${2:-}"; shift 2 ;;
        --max-seconds) MAX_SECONDS="${2:-}"; shift 2 ;;
        *) printf 'seat-court-inner: unknown argument: %s\n' "$1" >&2; exit 2 ;;
    esac
done
for v in "$SEED" "$COUNT" "$MAX_SECONDS"; do
    case "$v" in ''|*[!0-9]*) printf 'seat-court-inner: numeric argument expected: %s\n' "$v" >&2; exit 2 ;; esac
done

log() { printf 'seat-court-inner: %s\n' "$*"; }
fail() {
    printf 'PIKES-SEAT-CONTAINER: status=HARNESS_FAIL reason=%s\n' "$*"
    printf 'seat-court-inner: FAIL: %s\n' "$*" >&2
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
log "qemu: $qemu_version; /dev/kvm=$dev_kvm; accel=tcg; mem=$PIKES_GUEST_MEMORY cpus=$PIKES_GUEST_CPUS"

log "building current pikes seat-court binary (feature seat-court, offline, locked)"
build_start="$(date +%s)"
if ! cargo build --locked --offline -j "$CARGO_BUILD_JOBS" --features seat-court,lab-hooks --bin pikes \
    > "$OUT/cargo-build.log" 2>&1; then
    cat "$OUT/cargo-build.log" >&2
    fail "cargo build --features seat-court failed"
fi
build_s=$(( $(date +%s) - build_start ))
BIN=/lab/target/debug/pikes
[ -x "$BIN" ] || fail "built seat-court binary missing at $BIN"

rm -rf "$RUNTIME"
mkdir -p "$RUNTIME/lib"
cp "$BIN" "$RUNTIME/pikes"
chmod 755 "$RUNTIME/pikes"
if ! ldd "$BIN" > /tmp/pikes-ldd.txt 2>&1; then
    cat /tmp/pikes-ldd.txt >&2
    fail "ldd failed on built seat-court binary"
fi
awk '/=> \// { print $3 } /^[[:space:]]*\/.*ld-linux/ { print $1 }' /tmp/pikes-ldd.txt \
    | LC_ALL=C sort -u > /tmp/pikes-libs.txt
[ -s /tmp/pikes-libs.txt ] || fail "no dynamic libraries resolved for seat-court binary"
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
printf 'mode=seat-court\nseed=%s\ncount=%s\nmax_seconds=%s\n' \
    "$SEED" "$COUNT" "$MAX_SECONDS" > "$RUNTIME/court-config"
chmod 644 "$RUNTIME/court-config"

rm -f "$SERIAL"
log "booting QEMU TCG guest (timeout=${PIKES_GUEST_TIMEOUT}s)"
boot_start="$(date +%s)"
set +e
timeout -k 3 -s TERM "$PIKES_GUEST_TIMEOUT" qemu-system-x86_64 \
    -accel tcg \
    -machine pc \
    -cpu qemu64 \
    -smp "$PIKES_GUEST_CPUS" \
    -m "$PIKES_GUEST_MEMORY" \
    -nodefaults -no-user-config \
    -display none -monitor none \
    -serial "file:$SERIAL" \
    -no-reboot \
    -kernel "$GUEST/vmlinuz" \
    -initrd "$GUEST/initramfs.cpio.zst" \
    -append "console=ttyS0 quiet loglevel=3 rdinit=/init panic=1" \
    -device virtio-gpu-pci,xres=320,yres=240 \
    -virtfs "local,path=$RUNTIME,mount_tag=runtime,security_model=none,readonly=on" \
    -net none
qemu_exit=$?
set -e
guest_wall=$(( $(date +%s) - boot_start ))
serial_bytes=0
[ -f "$SERIAL" ] && serial_bytes="$(stat -c %s "$SERIAL" 2>/dev/null || echo 0)"
oversize=no
if [ "$serial_bytes" -gt "$SERIAL_MAX_BYTES" ]; then
    oversize=yes
    head -c "$SERIAL_MAX_BYTES" "$SERIAL" > "$SERIAL.bounded" && mv "$SERIAL.bounded" "$SERIAL"
fi

grep -aE '^PIKES-(SEAT|DRM)' "$SERIAL" 2>/dev/null | tr -d '\r' > "$OUT/serial-receipt.txt" || true

vmlinuz_sha="$(sha256sum "$GUEST/vmlinuz" | awk '{print $1}')"
initramfs_sha="$(sha256sum "$GUEST/initramfs.cpio.zst" | awk '{print $1}')"
binary_sha="$(sha256sum "$RUNTIME/pikes" | awk '{print $1}')"
{
    printf 'qemu_version=%s\n' "$qemu_version"
    printf 'accel=tcg\n'
    printf 'dev_kvm=%s\n' "$dev_kvm"
    printf 'guest_memory=%s\n' "$PIKES_GUEST_MEMORY"
    printf 'guest_cpus=%s\n' "$PIKES_GUEST_CPUS"
    printf 'guest_timeout_s=%s\n' "$PIKES_GUEST_TIMEOUT"
    printf 'guest_wall_s=%s\n' "$guest_wall"
    printf 'build_s=%s\n' "$build_s"
    printf 'qemu_exit=%s\n' "$qemu_exit"
    printf 'serial_bytes=%s\n' "$serial_bytes"
    printf 'guest_oversize=%s\n' "$oversize"
    printf 'serial_sha256=%s\n' "$(sha256sum "$SERIAL" 2>/dev/null | awk '{print $1}')"
    printf 'binary_sha256=%s\n' "$binary_sha"
    printf 'guest_kernel_image_sha256=%s\n' "$vmlinuz_sha"
    printf 'guest_initramfs_sha256=%s\n' "$initramfs_sha"
    printf 'seat_mode=seat-court\n'
    printf 'seat_seed=%s\n' "$SEED"
    printf 'seat_count=%s\n' "$COUNT"
    printf 'seat_max_seconds=%s\n' "$MAX_SECONDS"
} > "$OUT/guest-metrics.txt"

if [ "$oversize" = "yes" ]; then
    printf 'PIKES-SEAT-CONTAINER: status=SERIAL_OVERSIZE original_bytes=%s cap=%s\n' "$serial_bytes" "$SERIAL_MAX_BYTES"
fi
if [ "$qemu_exit" = "124" ] || { [ "$qemu_exit" = "137" ] && [ "$guest_wall" -ge "$PIKES_GUEST_TIMEOUT" ]; }; then
    printf 'PIKES-SEAT-CONTAINER: status=TIMEOUT guest_timeout_s=%s guest_wall_s=%s\n' "$PIKES_GUEST_TIMEOUT" "$guest_wall"
    cat "$OUT/serial-receipt.txt" 2>/dev/null || true
    exit 124
fi
if [ "$qemu_exit" != "0" ]; then
    printf 'PIKES-SEAT-CONTAINER: status=QEMU_EXIT exit=%s guest_wall_s=%s\n' "$qemu_exit" "$guest_wall"
    cat "$OUT/serial-receipt.txt" 2>/dev/null || true
    exit 2
fi
printf 'PIKES-SEAT-CONTAINER: status=RAN guest_wall_s=%s build_s=%s serial_bytes=%s\n' "$guest_wall" "$build_s" "$serial_bytes"
cat "$OUT/serial-receipt.txt" 2>/dev/null || true
exit 0
