#!/bin/sh
# Container entrypoint for the comparison candidate instance. Runs a bounded
# unprivileged QEMU TCG guest headless with the standalone Pikes candidate
# (pinned cage viewer host + Pikes nested presenter + Omarchy shell) and the
# shared comparison workload, then exits after writing evidence. No VNC, no
# host device/display/input/network and no host writable mounts.
set -eu

STATE=/var/lib/pikes-comparison/state
EVIDENCE=/var/lib/pikes-comparison/evidence
GUEST=/opt/pikes-comparison/guest

log() { printf 'PIKES-COMPARISON-CANDIDATE: %s\n' "$*"; }
die() { printf 'PIKES-COMPARISON-CANDIDATE: FAIL: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" = "1000" ] || die "entrypoint must run as the unprivileged deployment user"
[ -x /usr/bin/qemu-system-x86_64 ] || die "qemu-system-x86_64 missing"
[ -x /usr/bin/pikes ] || die "pikes binary missing"
[ -x /usr/bin/pikes-compat-lua ] || die "pikes-compat-lua binary missing"
[ -x /usr/bin/pikes-compat-hypr ] || die "pikes-compat-hypr binary missing"
[ -s "$GUEST/vmlinuz" ] || die "guest kernel missing"
[ -s "$GUEST/initramfs.cpio.zst" ] || die "guest initramfs missing"
[ -r /opt/pikes-comparison/guest-boot.sh ] || die "guest boot script missing"
mkdir -p "$STATE" "$EVIDENCE" 2>/dev/null || true
[ -w "$STATE" ] || die "state volume not writable: $STATE"
[ -w "$EVIDENCE" ] || die "evidence volume not writable: $EVIDENCE"
unset WAYLAND_DISPLAY DISPLAY WAYLAND_SOCKET XAUTHORITY XDG_RUNTIME_DIR \
    DBUS_SESSION_BUS_ADDRESS HYPRLAND_INSTANCE_SIGNATURE || true

GUEST_MEMORY="${PIKES_GUEST_MEMORY:-1024M}"
case "$GUEST_MEMORY" in
    *[!0-9M]*|'') die "invalid PIKES_GUEST_MEMORY: $GUEST_MEMORY" ;;
esac
mem_mib="$(printf '%s' "$GUEST_MEMORY" | sed 's/M$//')"
awk -v m="$mem_mib" 'BEGIN { exit !(m >= 256 && m <= 2048) }' \
    || die "PIKES_GUEST_MEMORY out of bounded range 256M..2048M: $GUEST_MEMORY"

log "starting headless QEMU TCG candidate guest (memory=$GUEST_MEMORY cpus=2, guest network none)"
log "pikes=$(sha256sum /usr/bin/pikes | cut -c1-64)"
exec /usr/bin/qemu-system-x86_64 \
    -accel tcg -machine pc -cpu qemu64 -smp 2 -m "$GUEST_MEMORY" \
    -nodefaults -no-user-config -display none -monitor none \
    -serial stdio -no-reboot \
    -kernel "$GUEST/vmlinuz" -initrd "$GUEST/initramfs.cpio.zst" \
    -append "console=ttyS0 quiet loglevel=3 rdinit=/init panic=1" \
    -device virtio-gpu-pci,xres=1280,yres=720 \
    -device virtio-keyboard-pci \
    -device virtio-tablet-pci \
    -virtfs "local,path=/,mount_tag=hostroot,security_model=none,readonly=on" \
    -virtfs "local,path=$STATE,mount_tag=state,security_model=none" \
    -virtfs "local,path=$EVIDENCE,mount_tag=evidence,security_model=none" \
    -net none
