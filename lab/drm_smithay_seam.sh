#!/bin/sh
# Runs the offline, bounded QEMU TCG guest M2(c) Smithay DRM seam experiment
# inside the lab container. The host launcher verifies guest pins before start;
# this script re-verifies them inside the container, builds the current
# feature-gated binary offline, stages it with its dynamic libraries on a
# read-only virtio-9p share, boots the pinned guest kernel, collects the serial
# receipt and tears down QEMU. No KVM, no host devices, no network. The guest
# initramfs is reused unchanged: `pikes drm-probe` reads the staged
# `court-config` with `mode=smith-seam` and runs the Smithay seam experiment.
set -eu

. /pikes/lab/manifest.env

OUT=/lab/out
GUEST=/lab/guest
RUNTIME=/lab/run/runtime
SERIAL="$OUT/serial.log"
SERIAL_MAX_BYTES=4194304

log() { printf 'drm-smithay-seam-inner: %s\n' "$*"; }
fail() {
    printf 'PIKES-DRM-SMITH-CONTAINER: status=HARNESS_FAIL reason=%s\n' "$*"
    printf 'drm-smithay-seam-inner: FAIL: %s\n' "$*" >&2
    exit 2
}

mkdir -p "$OUT"
[ -f /pikes/lab/guest.lock ] || fail "missing /pikes/lab/guest.lock"

# Re-verify immutable guest artifacts inside the execution container.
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
command -v qemu-img >/dev/null 2>&1 || fail "qemu-img not present in lab image"

qemu_version="$(qemu-system-x86_64 --version | head -n1)"
dev_kvm="$( [ -e /dev/kvm ] && echo present || echo absent )"
log "qemu: $qemu_version; /dev/kvm=$dev_kvm; accel=tcg; mem=$PIKES_GUEST_MEMORY cpus=$PIKES_GUEST_CPUS"

# Build the current Smithay seam binary offline from the locked dependency cache.
log "building current pikes drm-smithay-seam binary (feature drm-smithay-seam, offline, locked)"
build_start="$(date +%s)"
if ! cargo build --locked --offline -j "$CARGO_BUILD_JOBS" --features drm-smithay-seam --bin pikes \
    > "$OUT/cargo-build.log" 2>&1; then
    cat "$OUT/cargo-build.log" >&2
    fail "cargo build --features drm-smithay-seam failed"
fi
build_s=$(( $(date +%s) - build_start ))
BIN=/lab/target/debug/pikes
[ -x "$BIN" ] || fail "built seam binary missing at $BIN"

# Stage the current binary and its dynamic library closure on the runtime share.
rm -rf "$RUNTIME"
mkdir -p "$RUNTIME/lib"
cp "$BIN" "$RUNTIME/pikes"
chmod 755 "$RUNTIME/pikes"
if ! ldd "$BIN" > /tmp/pikes-ldd.txt 2>&1; then
    cat /tmp/pikes-ldd.txt >&2
    fail "ldd failed on built seam binary"
fi
# Mesa's GBM backend, DRI driver shim, EGL vendor library and the binary's
# own closure are needed at runtime (libEGL/libgbm are dlopen/NEEDED paths).
for extra in \
    /usr/lib/libEGL.so.1 \
    /usr/lib/libEGL_mesa.so.0 \
    /usr/lib/gbm/dri_gbm.so \
    /usr/lib/dri/libdril_dri.so
 do
    [ -r "$extra" ] || fail "Mesa runtime artifact missing in lab image: $extra"
    if ! ldd "$extra" >> /tmp/pikes-ldd.txt 2>&1; then
        cat /tmp/pikes-ldd.txt >&2
        fail "ldd failed on Mesa runtime artifact $extra"
    fi
done
awk '/=> \// { print $3 } /^[[:space:]]*\/.*ld-linux/ { print $1 }' /tmp/pikes-ldd.txt \
    | LC_ALL=C sort -u > /tmp/pikes-libs.txt
[ -s /tmp/pikes-libs.txt ] || fail "no dynamic libraries resolved for seam binary"
while IFS= read -r lib; do
    [ -n "$lib" ] || continue
    [ -r "$lib" ] || fail "runtime library not readable: $lib"
    cp -L "$lib" "$RUNTIME/lib/$(basename "$lib")"
done < /tmp/pikes-libs.txt
# Stage the dlopen roots under the exact names Mesa/glvnd request.
for extra in /usr/lib/libEGL.so.1 /usr/lib/libEGL_mesa.so.0 \
    /usr/lib/gbm/dri_gbm.so /usr/lib/dri/libdril_dri.so; do
    cp -L "$extra" "$RUNTIME/lib/$(basename "$extra")"
done
mkdir -p "$RUNTIME/lib/gbm" "$RUNTIME/lib/dri" "$RUNTIME/lib/glvnd/egl_vendor.d"
cp -L /usr/lib/gbm/dri_gbm.so "$RUNTIME/lib/gbm/dri_gbm.so"
cp -L /usr/lib/dri/libdril_dri.so "$RUNTIME/lib/dri/libdril_dri.so"
cp -L /usr/share/glvnd/egl_vendor.d/50_mesa.json "$RUNTIME/lib/glvnd/egl_vendor.d/50_mesa.json"
for driver in virtio_gpu_dri.so vkms_dri.so kms_swrast_dri.so swrast_dri.so; do
    ln -sf libdril_dri.so "$RUNTIME/lib/dri/$driver"
    ln -sf libdril_dri.so "$RUNTIME/lib/$driver"
done
[ -f "$RUNTIME/lib/ld-linux-x86-64.so.2" ] || fail "dynamic loader was not staged"
{
    printf 'binary_sha256=%s\n' "$(sha256sum "$RUNTIME/pikes" | awk '{print $1}')"
    printf 'binary_bytes=%s\n' "$(stat -c %s "$RUNTIME/pikes")"
    printf 'libs=%s\n' "$(sed 's|.*/||' /tmp/pikes-libs.txt | tr '\n' ' ')"
    printf 'mesa_runtime=gbm/dri_gbm.so dri/libdril_dri.so(virtio_gpu,vkms,kms_swrast,swrast symlinks) glvnd/egl_vendor.d/50_mesa.json libEGL.so.1 libEGL_mesa.so.0\n'
} > "$OUT/runtime-manifest.txt"
# The immutable guest initramfs always invokes `pikes drm-probe`, which reads
# this config to select the Smithay seam experiment.
printf 'mode=smith-seam\n' > "$RUNTIME/court-config"
chmod 644 "$RUNTIME/court-config"

# Boot the disposable TCG guest. All outputs are bounded by the single boot,
# the guest timeout and the serial size cap below.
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

grep -a '^PIKES-DRM' "$SERIAL" 2>/dev/null | tr -d '\r' > "$OUT/serial-receipt.txt" || true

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
    printf 'seam_mode=smith-seam\n'
} > "$OUT/guest-metrics.txt"

if [ "$oversize" = "yes" ]; then
    printf 'PIKES-DRM-SMITH-CONTAINER: status=SERIAL_OVERSIZE original_bytes=%s cap=%s\n' "$serial_bytes" "$SERIAL_MAX_BYTES"
fi
if [ "$qemu_exit" = "124" ] || { [ "$qemu_exit" = "137" ] && [ "$guest_wall" -ge "$PIKES_GUEST_TIMEOUT" ]; }; then
    printf 'PIKES-DRM-SMITH-CONTAINER: status=TIMEOUT guest_timeout_s=%s guest_wall_s=%s\n' "$PIKES_GUEST_TIMEOUT" "$guest_wall"
    cat "$OUT/serial-receipt.txt" 2>/dev/null || true
    exit 124
fi
if [ "$qemu_exit" != "0" ]; then
    printf 'PIKES-DRM-SMITH-CONTAINER: status=QEMU_EXIT exit=%s guest_wall_s=%s\n' "$qemu_exit" "$guest_wall"
    cat "$OUT/serial-receipt.txt" 2>/dev/null || true
    exit 2
fi
printf 'PIKES-DRM-SMITH-CONTAINER: status=RAN guest_wall_s=%s build_s=%s serial_bytes=%s\n' "$guest_wall" "$build_s" "$serial_bytes"
cat "$OUT/serial-receipt.txt" 2>/dev/null || true
exit 0
