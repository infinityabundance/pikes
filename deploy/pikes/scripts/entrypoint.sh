#!/bin/sh
# Container entrypoint for the standalone distributable Omarchy powered by
# Pikes deployment. Runs an unprivileged QEMU TCG guest with no host devices,
# no host display/input/GPU/bus and no external network (guest -net none).
# The container root is shared read-only as 9p hostroot; only independent state
# and evidence volumes are writable. The desktop is exposed through QEMU's
# built-in isolated VNC virtual-display viewer; Compose publishes it on
# 127.0.0.1 by default. All desktop input enters through QEMU's virtual
# keyboard/mouse into the isolated guest, never from host input devices.
set -eu

STATE=/var/lib/pikes-desktop/state
EVIDENCE=/var/lib/pikes-desktop/evidence
GUEST=/opt/pikes/guest

log() { printf 'PIKES-DESKTOP: %s\n' "$*"; }
die() { printf 'PIKES-DESKTOP: FAIL: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" = "1000" ] || die "entrypoint must run as the unprivileged deployment user"
[ -x /usr/bin/qemu-system-x86_64 ] || die "qemu-system-x86_64 missing"
[ -x /usr/bin/pikes ] || die "pikes binary missing"
[ -x /usr/bin/pikes-compat-lua ] || die "pikes-compat-lua binary missing"
[ -x /usr/bin/pikes-compat-hypr ] || die "pikes-compat-hypr binary missing"
[ -s "$GUEST/vmlinuz" ] || die "guest kernel missing: $GUEST/vmlinuz"
[ -s "$GUEST/initramfs.cpio.zst" ] || die "guest initramfs missing: $GUEST/initramfs.cpio.zst"
[ -r /opt/pikes/guest-boot.sh ] || die "guest boot script missing"

mkdir -p "$STATE" "$EVIDENCE" 2>/dev/null || true
[ -w "$STATE" ] || die "state volume not writable by deployment user: $STATE"
[ -w "$EVIDENCE" ] || die "evidence volume not writable by deployment user: $EVIDENCE"

unset WAYLAND_DISPLAY DISPLAY WAYLAND_SOCKET XAUTHORITY XDG_RUNTIME_DIR \
    DBUS_SESSION_BUS_ADDRESS HYPRLAND_INSTANCE_SIGNATURE || true

GUEST_MEMORY="${PIKES_GUEST_MEMORY:-1024M}"
case "$GUEST_MEMORY" in
    *[!0-9M]*|'') die "invalid PIKES_GUEST_MEMORY (MiB suffix required): $GUEST_MEMORY" ;;
esac
mem_mib="$(printf '%s' "$GUEST_MEMORY" | sed 's/M$//')"
awk -v m="$mem_mib" 'BEGIN { exit !(m >= 256 && m <= 2048) }' \
    || die "PIKES_GUEST_MEMORY out of bounded range 256M..2048M: $GUEST_MEMORY"

VNC_ENABLE="${PIKES_VIEWER_VNC:-1}"
case "$VNC_ENABLE" in
    1) set -- -vnc 0.0.0.0:0 ;;
    0) set -- -display none ;;
    *) die "PIKES_VIEWER_VNC must be 0 or 1" ;;
esac

log "starting QEMU MTTCG guest (memory=$GUEST_MEMORY cpus=2 machine=pc,i8042=off, read-only root 9p, state/evidence volumes, guest network none)"
log "pikes=$(sha256sum /usr/bin/pikes | awk '{print $1}') omarchy=$(cat /etc/pikes-omarchy-release 2>/dev/null || echo unknown)"
log "viewer=vnc-container:5900 host-bind=127.0.0.1-default"
log "native-cli=pikes (inside desktop terminal; XDG_RUNTIME_DIR=/run/user/1000 PIKES_RUNTIME_DIR=/run/user/1000)"
exec /usr/bin/qemu-system-x86_64 \
    -accel tcg,thread=multi -machine pc,i8042=off -cpu qemu64 -smp 2 -m "$GUEST_MEMORY" \
    -nodefaults -no-user-config -monitor none \
    -serial stdio -no-reboot \
    "$@" \
    -kernel "$GUEST/vmlinuz" -initrd "$GUEST/initramfs.cpio.zst" \
    -append "console=ttyS0 quiet loglevel=3 rdinit=/init panic=1" \
    -device virtio-gpu-pci,xres=1280,yres=720 \
    -device virtio-keyboard-pci \
    -device virtio-tablet-pci \
    -virtfs "local,path=/,mount_tag=hostroot,security_model=none,readonly=on" \
    -virtfs "local,path=$STATE,mount_tag=state,security_model=none" \
    -virtfs "local,path=$EVIDENCE,mount_tag=evidence,security_model=none" \
    -net none
