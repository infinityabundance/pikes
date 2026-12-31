#!/bin/sh
# Comparison candidate guest: Pikes standalone session on virtio-gpu
# 1280x720/llvmpipe, with pinned cage as the external viewer host for the
# replaceable nested presenter, plus pinned Omarchy v4.6.3 Quickshell shell.
# Executes the same shared workload and virtual hardware/limits as the
# reference guest. Headless QEMU; no VNC, host device/display/input/network.
set -u

STATE=/mnt/state
EVIDENCE=/mnt/evidence
say() { printf 'PIKES-COMPARISON-CANDIDATE: %s\n' "$*"; }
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
export XDG_RUNTIME_DIR="$STATE/run"
export TMPDIR="$STATE/tmp"
export XDG_DATA_DIRS=/usr/local/share:/usr/share
export OMARCHY_PATH=/usr/share/omarchy
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/share/omarchy/bin
export LANG=C.UTF-8 LC_ALL=C.UTF-8 TERM=xterm-256color
unset WAYLAND_DISPLAY DISPLAY WAYLAND_SOCKET HYPRLAND_INSTANCE_SIGNATURE || true
mkdir -p "$HOME/.config/hypr" "$XDG_STATE_HOME/omarchy/current/theme" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"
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
export WLR_RENDERER="${PIKES_WLR_RENDERER:-gles2}"
export WLR_BACKENDS=drm
export LIBSEAT_BACKEND=seatd
export SEATD_SOCK=/run/seatd.sock
export XDG_SESSION_TYPE=wayland
export XDG_CURRENT_DESKTOP=Hyprland
export XDG_SESSION_DESKTOP=Hyprland
export QT_QPA_PLATFORM=wayland
export QT_QUICK_BACKEND=software
export QT_LOGGING_RULES="*.debug=false"
export NO_AT_BRIDGE=1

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

mkdir -p /tmp/viewer-run /tmp/pikes-run
chmod 700 /tmp/viewer-run /tmp/pikes-run 2>/dev/null || true
export PIKES_COMPARISON_EVIDENCE="$EVIDENCE"
ev "compositor_kind=pikes"
ev "compositor_version=pikes-d250-nested-presenter"
ev "compositor_binary_sha256=$(sha256sum /usr/bin/pikes 2>/dev/null | cut -c1-64)"
ev "omarchy_release=$(cat /etc/pikes-omarchy-release 2>/dev/null || echo unknown)"
ev "wayland_socket=/tmp/pikes-run/wayland-0"
ev "viewer_host=cage-0.3.1-wlroots-viewer"

cage -- /opt/pikes-comparison/scripts/candidate-session.sh > /tmp/cage.log 2>&1 &
cage_pid=$!
i=0
while [ "$i" -lt 220 ]; do
    [ -f /tmp/candidate-session.ready ] && break
    kill -0 "$cage_pid" 2>/dev/null || break
    sleep 0.25
    i=$((i + 1))
done
if [ ! -f /tmp/candidate-session.ready ]; then
    ev "result=BLOCKED reason=candidate_session_not_ready"
    tail -n 20 /tmp/cage.log >&2 || true
    kill "$cage_pid" "$seatd_pid" 2>/dev/null || true
    sync; reboot -f 2>/dev/null || true
    while :; do sleep 1; done
fi

export COMPOSITOR_RUNTIME=/tmp/pikes-run
export COMPOSITOR_WAYLAND=/tmp/pikes-run/wayland-0
export VIEWER_RUNTIME=/tmp/viewer-run
export VIEWER_WAYLAND=/tmp/viewer-run/wayland-0
export HYPRLAND_INSTANCE_SIGNATURE=comparison-pikes
export PIKES_COMPARISON_ROLE=candidate
export PIKES_COMPARISON_EVIDENCE="$EVIDENCE"
if [ -x /opt/pikes-comparison/scripts/workload.sh ]; then
    /opt/pikes-comparison/scripts/workload.sh
else
    ev "result=FAIL reason=workload_script_missing"
fi
ev "role_complete=candidate"
kill "$cage_pid" "$seatd_pid" 2>/dev/null || true
sleep 1
sync
reboot -f 2>/dev/null || true
while :; do sleep 1; done
