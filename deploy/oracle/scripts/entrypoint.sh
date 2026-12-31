#!/bin/sh
# Container entrypoint for the standalone Pikes oracle deployment.
# Runs an unprivileged QEMU TCG guest with no host devices, no host network
# (guest -net none) and no writable host mounts. The container root filesystem
# is shared read-only as 9p hostroot; only the independent state and evidence
# named volumes are writable shares. The optional VNC viewer binds inside the
# container only; Compose publishes it on 127.0.0.1 by default.
set -eu

DEPLOY=oracle
STATE=/var/lib/pikes-oracle/state
EVIDENCE=/var/lib/pikes-oracle/evidence
GUEST=/opt/pikes-oracle/guest

log() { printf 'PIKES-ORACLE: %s\n' "$*"; }
die() { printf 'PIKES-ORACLE: FAIL: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" = "1000" ] || die "entrypoint must run as the unprivileged deployment user"
[ -x /usr/bin/qemu-system-x86_64 ] || die "qemu-system-x86_64 missing"
[ -s "$GUEST/vmlinuz" ] || die "guest kernel missing: $GUEST/vmlinuz"
[ -s "$GUEST/initramfs.cpio.zst" ] || die "guest initramfs missing: $GUEST/initramfs.cpio.zst"
[ -r /opt/pikes-oracle/guest-boot.sh ] || die "guest boot script missing"

mkdir -p "$STATE" "$EVIDENCE" 2>/dev/null || true
[ -w "$STATE" ] || die "state volume not writable by deployment user: $STATE"
[ -w "$EVIDENCE" ] || die "evidence volume not writable by deployment user: $EVIDENCE"

# Never inherit host display/input/session discovery variables.
unset WAYLAND_DISPLAY DISPLAY WAYLAND_SOCKET XAUTHORITY XDG_RUNTIME_DIR \
    DBUS_SESSION_BUS_ADDRESS HYPRLAND_INSTANCE_SIGNATURE || true

GUEST_MEMORY="${PIKES_ORACLE_GUEST_MEMORY:-1024M}"
case "$GUEST_MEMORY" in
    *[!0-9M]*|'') die "invalid PIKES_ORACLE_GUEST_MEMORY (bytes MiB suffix required): $GUEST_MEMORY" ;;
esac
mem_mib="$(printf '%s' "$GUEST_MEMORY" | sed 's/M$//')"
awk -v m="$mem_mib" 'BEGIN { exit !(m >= 256 && m <= 2048) }' \
    || die "PIKES_ORACLE_GUEST_MEMORY out of bounded range 256M..2048M: $GUEST_MEMORY"

VNC_ENABLE="${PIKES_ORACLE_VNC:-1}"
case "$VNC_ENABLE" in
    1) set -- -vnc 0.0.0.0:0 ;;
    0) set -- -display none ;;
    *) die "PIKES_ORACLE_VNC must be 0 or 1" ;;
esac

log "starting QEMU TCG guest (memory=$GUEST_MEMORY cpus=2, read-only root 9p, state/evidence volumes, guest network none)"
log "hyprland=$(/usr/bin/Hyprland --version 2>&1 | head -n1)"
log "omarchy=$(cat /etc/pikes-omarchy-release 2>/dev/null || echo unknown)"
exec /usr/bin/qemu-system-x86_64 \
    -accel tcg -machine pc -cpu qemu64 -smp 2 -m "$GUEST_MEMORY" \
    -nodefaults -no-user-config -monitor none \
    -serial stdio -no-reboot \
    "$@" \
    -kernel "$GUEST/vmlinuz" -initrd "$GUEST/initramfs.cpio.zst" \
    -append "console=ttyS0 quiet loglevel=3 rdinit=/init panic=1" \
    -device virtio-gpu-pci,xres=1280,yres=720 \
    -device virtio-keyboard-pci \
    -device virtio-mouse-pci \
    -virtfs "local,path=/,mount_tag=hostroot,security_model=none,readonly=on" \
    -virtfs "local,path=$STATE,mount_tag=state,security_model=none" \
    -virtfs "local,path=$EVIDENCE,mount_tag=evidence,security_model=none" \
    -net none
