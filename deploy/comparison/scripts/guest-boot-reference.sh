#!/bin/sh
# Comparison reference guest: pinned unmodified Hyprland 0.57.2-5 + Omarchy
# v4.6.3 Quickshell shell on virtio-gpu 1280x720/llvmpipe, then the shared
# comparison workload. Headless QEMU; no VNC, no host device/display/input,
# no network. Exits by rebooting the disposable guest after evidence is written.
set -u

STATE=/mnt/state
EVIDENCE=/mnt/evidence
say() { printf 'PIKES-COMPARISON-REFERENCE: %s\n' "$*"; }
ev() { printf '%s\n' "$*" >> "$EVIDENCE/observation.txt" 2>/dev/null || true; say "$*"; }

mkdir -p "$STATE/home" "$STATE/tmp" "$EVIDENCE" 2>/dev/null || true
if [ ! -w "$STATE" ]; then STATE=/tmp; mkdir -p "$STATE/home" "$STATE/tmp"; fi
if [ ! -w "$EVIDENCE" ]; then EVIDENCE=/tmp/evidence; mkdir -p "$EVIDENCE"; fi
mkdir -p "$STATE/run" "$EVIDENCE"
: > "$EVIDENCE/observation.txt" 2>/dev/null || true

export HOME="$STATE/home"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_STATE_HOME="$HOME/.local/state"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_CACHE_HOME="$HOME/.cache"
export XDG_RUNTIME_DIR=/tmp/run
export TMPDIR="$STATE/tmp"
export XDG_DATA_DIRS=/usr/local/share:/usr/share
export OMARCHY_PATH=/usr/share/omarchy
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/share/omarchy/bin
export LANG=C.UTF-8 LC_ALL=C.UTF-8 TERM=xterm-256color
unset WAYLAND_DISPLAY DISPLAY WAYLAND_SOCKET HYPRLAND_INSTANCE_SIGNATURE || true
mkdir -p "$XDG_RUNTIME_DIR" "$HOME/.config/hypr" "$XDG_STATE_HOME/omarchy/current/theme" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"
if [ -d /usr/share/omarchy/config/hypr ]; then
    cp -a /usr/share/omarchy/config/hypr/. "$HOME/.config/hypr/" 2>/dev/null || true
fi
if [ -f /usr/share/omarchy/themes/tokyo-night/colors.toml ]; then
    cp /usr/share/omarchy/themes/tokyo-night/colors.toml "$XDG_STATE_HOME/omarchy/current/theme/colors.toml"
    printf 'tokyo-night\n' > "$XDG_STATE_HOME/omarchy/current/theme.name"
fi
[ -e /dev/ptmx ] || mknod /dev/ptmx c 5 2 2>/dev/null || true
chmod 666 /dev/ptmx 2>/dev/null || true

export GALLIUM_DRIVER=llvmpipe MESA_LOADER_DRIVER_OVERRIDE=kms_swrast
export LIBGL_DRIVERS_PATH=/usr/lib/dri
export __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
export AQ_NO_MODIFIERS=1
export HYPRLAND_NO_CRASHREPORTER=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_RT=1

DRM_CARD=""
for r in /sys/class/drm/renderD*; do
    [ -e "$r" ] || continue
    rdev="$(readlink -f "$r/device" 2>/dev/null || true)"
    [ -n "$rdev" ] || continue
    for c in /sys/class/drm/card[0-9]*; do
        [ -e "$c" ] || continue
        if [ "$(readlink -f "$c/device" 2>/dev/null || true)" = "$rdev" ]; then DRM_CARD="/dev/dri/${c##*/}"; break; fi
    done
    [ -n "$DRM_CARD" ] && break
done
[ -n "$DRM_CARD" ] && export AQ_DRM_DEVICES="$DRM_CARD"
say "drm_selected=${DRM_CARD:-none}"

seatd -l info > /tmp/seatd.log 2>&1 &
seatd_pid=$!
i=0
while [ "$i" -lt 20 ]; do [ -S /run/seatd.sock ] && break; sleep 1; i=$((i + 1)); done

start_ms="$(date +%s%3N 2>/dev/null || echo 0)"
Hyprland --i-am-really-stupid -c "$HOME/.config/hypr/hyprland.lua" > /tmp/hyprland.log 2>&1 &
hypr_pid=$!
sig=""
ready=0
i=0
while [ "$i" -lt 90 ]; do
    sig="$(ls "$XDG_RUNTIME_DIR/hypr" 2>/dev/null | head -n1 || true)"
    if [ -n "$sig" ] && [ -d "$XDG_RUNTIME_DIR/hypr/$sig" ]; then
        if HYPRLAND_INSTANCE_SIGNATURE="$sig" hyprctl -j version > /tmp/version.json 2>/tmp/version.err; then
            ready=1; break
        fi
    fi
    kill -0 "$hypr_pid" 2>/dev/null || break
    sleep 1
    i=$((i + 1))
done
end_ms="$(date +%s%3N 2>/dev/null || echo 0)"
startup_ms=0
[ "$start_ms" != "0" ] && [ "$end_ms" != "0" ] && startup_ms=$((end_ms - start_ms))
export HYPRLAND_INSTANCE_SIGNATURE="$sig"
wl="$(ls "$XDG_RUNTIME_DIR"/wayland-* 2>/dev/null | head -n1 || true)"
[ -n "$wl" ] && export WAYLAND_DISPLAY="$wl"

ev "compositor_kind=hyprland"
ev "compositor_version=$(Hyprland --version 2>&1 | head -n1)"
ev "compositor_binary_sha256=$(sha256sum /usr/bin/Hyprland 2>/dev/null | cut -c1-64)"
ev "compositor_ready=$ready wait_s=$i startup_ms=$startup_ms"
ev "omarchy_release=$(cat /etc/pikes-omarchy-release 2>/dev/null || echo unknown)"
ev "wayland_socket=${wl:-missing}"
ev "viewer_host=none-headless"

if [ "$ready" != "1" ]; then
    ev "result=BLOCKED reason=hyprland_not_ready"
    tail -n 20 /tmp/hyprland.log >&2 || true
    kill "$hypr_pid" "$seatd_pid" 2>/dev/null || true
    sync; reboot -f 2>/dev/null || true
    while :; do sleep 1; done
fi

quickshell -n -p /usr/share/omarchy/shell > /tmp/quickshell.out 2> /tmp/quickshell.err &
qs_pid=$!
i=0
while [ "$i" -lt 120 ]; do
    kill -0 "$qs_pid" 2>/dev/null || break
    if hyprctl -j layers 2>/dev/null | grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-bar"'; then break; fi
    sleep 0.5
    i=$((i + 1))
done
ev "shell_pid=$qs_pid alive=$(kill -0 "$qs_pid" 2>/dev/null && echo yes || echo no) wait_halfs=$i"
printf '%s\n' "$hypr_pid" > "$EVIDENCE/compositor-pids.txt"

export COMPOSITOR_RUNTIME="$XDG_RUNTIME_DIR"
export COMPOSITOR_WAYLAND="$wl"
export VIEWER_RUNTIME="$XDG_RUNTIME_DIR"
export VIEWER_WAYLAND="$wl"
export PIKES_COMPARISON_ROLE=reference
export PIKES_COMPARISON_EVIDENCE="$EVIDENCE"
if [ -x /opt/pikes-comparison/scripts/workload.sh ]; then
    /opt/pikes-comparison/scripts/workload.sh
else
    ev "result=FAIL reason=workload_script_missing"
fi
ev "role_complete=reference"
kill "$qs_pid" "$hypr_pid" "$seatd_pid" 2>/dev/null || true
sleep 1
sync
reboot -f 2>/dev/null || true
while :; do sleep 1; done
