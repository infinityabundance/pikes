#!/bin/sh
# Oracle guest boot script. Runs as root inside the disposable QEMU TCG guest
# whose only writable shares are /mnt/state and /mnt/evidence. Starts the
# pinned unmodified Hyprland 0.57.2 package on virtio-gpu/llvmpipe and the
# unmodified pinned Omarchy v4.6.3 Quickshell shell, then keeps the reference
# desktop alive for observation. No host display, input, GPU, bus or network
# is used; QEMU VNC is the optional isolated viewer.
set -u

DEPLOY=oracle
STATE=/mnt/state
EVIDENCE=/mnt/evidence
say() { printf 'PIKES-ORACLE: %s\n' "$*"; }
ev() {
    printf '%s\n' "$*" >> "$EVIDENCE/observation.txt" 2>/dev/null || true
    say "$*"
}

mkdir -p "$STATE/home" "$STATE/run" "$STATE/cache" "$STATE/state" "$STATE/data" \
    "$EVIDENCE" "$STATE/tmp" 2>/dev/null || true
if [ ! -w "$STATE" ]; then
    STATE=/tmp
    mkdir -p "$STATE/home" "$STATE/run" "$STATE/cache" "$STATE/state" "$STATE/data" "$STATE/tmp"
fi
if [ ! -w "$EVIDENCE" ]; then
    EVIDENCE=/tmp/evidence
    mkdir -p "$EVIDENCE"
fi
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
export PATH=/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export LANG=C.UTF-8 LC_ALL=C.UTF-8 TERM=xterm-256color
unset WAYLAND_DISPLAY DISPLAY WAYLAND_SOCKET HYPRLAND_INSTANCE_SIGNATURE || true

mkdir -p "$HOME/.config/hypr" "$XDG_STATE_HOME/omarchy/current/theme" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"
if [ -d /usr/share/omarchy/config/hypr ]; then
    cp -a /usr/share/omarchy/config/hypr/. "$HOME/.config/hypr/" 2>/dev/null || true
fi
if [ -f /usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list ]; then
    cp -L /usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list \
        "$HOME/.config/xdg-terminals.list" 2>/dev/null || true
fi
if [ -f /usr/share/omarchy/themes/tokyo-night/colors.toml ]; then
    cp /usr/share/omarchy/themes/tokyo-night/colors.toml "$XDG_STATE_HOME/omarchy/current/theme/colors.toml"
    printf 'tokyo-night\n' > "$XDG_STATE_HOME/omarchy/current/theme.name"
fi

[ -e /dev/ptmx ] || mknod /dev/ptmx c 5 2 2>/dev/null || true
chmod 666 /dev/ptmx 2>/dev/null || true
[ -d /usr/share/glvnd/egl_vendor.d ] || mkdir -p /usr/share/glvnd/egl_vendor.d
if [ -f /usr/share/glvnd/egl_vendor.d/50_mesa.json ]; then :; fi
export GALLIUM_DRIVER=llvmpipe
export MESA_LOADER_DRIVER_OVERRIDE=kms_swrast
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
        if [ "$(readlink -f "$c/device" 2>/dev/null || true)" = "$rdev" ]; then
            DRM_CARD="/dev/dri/${c##*/}"
            break
        fi
    done
    [ -n "$DRM_CARD" ] && break
done
if [ -z "$DRM_CARD" ]; then
    for c in /sys/class/drm/card[0-9]*; do
        [ -e "$c" ] || continue
        DRM_CARD="/dev/dri/${c##*/}"
        break
    done
fi
[ -n "$DRM_CARD" ] && export AQ_DRM_DEVICES="$DRM_CARD"
ev "drm_selected=${DRM_CARD:-none}"
ev "omarchy_release=$(cat /etc/pikes-omarchy-release 2>/dev/null || echo unknown)"
ev "hyprland_version=$(Hyprland --version 2>&1 | head -n1)"
ev "hyprland_binary_sha256=$(sha256sum /usr/bin/Hyprland 2>/dev/null | awk '{print $1}')"
ev "quickshell_version=$(quickshell --version 2>&1 | head -n1)"
ev "theme_colors_sha256=$(sha256sum "$XDG_STATE_HOME/omarchy/current/theme/colors.toml" 2>/dev/null | awk '{print $1}')"
ev "launcher_path=direct_quickshell_launch"
ev "systemd_prereq=$(command -v systemd-cat >/dev/null 2>&1 && echo present || echo missing) dbus_prereq=$([ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ] && echo present || echo missing)"

seatd -l info > /tmp/seatd.log 2>&1 &
seatd_pid=$!
i=0
while [ "$i" -lt 20 ]; do
    [ -S /run/seatd.sock ] && break
    sleep 1
    i=$((i + 1))
done
ev "seatd_socket=$([ -S /run/seatd.sock ] && echo ready || echo missing) pid=$seatd_pid"

Hyprland --i-am-really-stupid -c "$HOME/.config/hypr/hyprland.lua" > /tmp/hyprland.log 2>&1 &
hypr_pid=$!
sig=""
ready=0
i=0
while [ "$i" -lt 90 ]; do
    sig="$(ls "$XDG_RUNTIME_DIR/hypr" 2>/dev/null | head -n1 || true)"
    if [ -n "$sig" ] && [ -d "$XDG_RUNTIME_DIR/hypr/$sig" ]; then
        if HYPRLAND_INSTANCE_SIGNATURE="$sig" hyprctl -j version > /tmp/version.json 2>/tmp/version.err; then
            ready=1
            break
        fi
    fi
    kill -0 "$hypr_pid" 2>/dev/null || break
    sleep 1
    i=$((i + 1))
done
ev "hyprland_ready=$ready wait_s=$i signature=${sig:-none} pid=$hypr_pid"
if [ "$ready" != "1" ]; then
    ev "result=BLOCKED reason=hyprland_not_ready"
    tail -n 20 /tmp/hyprland.log >> "$EVIDENCE/observation.txt" 2>/dev/null || true
    tail -n 20 /tmp/hyprland.log >&2 || true
    kill "$hypr_pid" "$seatd_pid" 2>/dev/null || true
    exit 1
fi
export HYPRLAND_INSTANCE_SIGNATURE="$sig"
wl="$(ls "$XDG_RUNTIME_DIR"/wayland-* 2>/dev/null | head -n1 || true)"
if [ -n "$wl" ]; then
    export WAYLAND_DISPLAY="$wl"
fi
ev "wayland_socket=${wl:-missing}"
ev "hypr_sockets=$(ls -a "$XDG_RUNTIME_DIR/hypr/$sig" 2>/dev/null | tr '\n' ' ')"

quickshell -n -p /usr/share/omarchy/shell > /tmp/quickshell.out 2> /tmp/quickshell.err &
qs_pid=$!
i=0
while [ "$i" -lt 120 ]; do
    kill -0 "$qs_pid" 2>/dev/null || break
    if hyprctl -j layers 2>/dev/null | grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-bar"'; then
        break
    fi
    sleep 0.5
    i=$((i + 1))
done
ev "shell_pid=$qs_pid alive=$([ -d /proc/$qs_pid ] && echo yes || echo no) wait_halfs=$i"
hyprctl -j layers > "$EVIDENCE/layers.json" 2>/tmp/layers.err || true
hyprctl -j monitors > "$EVIDENCE/monitors.json" 2>/dev/null || true
hyprctl -j workspaces > "$EVIDENCE/workspaces.json" 2>/dev/null || true
ev "layer_namespaces=$(grep -oE '"namespace"[[:space:]]*:[[:space:]]*"[^"]*"' "$EVIDENCE/layers.json" 2>/dev/null | sed 's/.*"\([^"]*\)"$/\1/' | tr '\n' ',' | sed 's/,$//')"
ev "hyprctl_layers=$([ -s "$EVIDENCE/layers.json" ] && echo ok || echo unavailable)"

if [ -n "${WAYLAND_DISPLAY:-}" ] && command -v grim >/dev/null 2>&1; then
    if grim "$EVIDENCE/frame.png" > /tmp/grim.log 2>&1; then
        ev "frame_capture=ok bytes=$(stat -c %s "$EVIDENCE/frame.png" 2>/dev/null || echo 0) sha256=$(sha256sum "$EVIDENCE/frame.png" 2>/dev/null | awk '{print $1}')"
    else
        ev "frame_capture=failed reason=$(head -n1 /tmp/grim.log 2>/dev/null | tr '\n' ' ' | head -c 160)"
    fi
fi

if command -v foot >/dev/null 2>&1; then
    foot --app-id=oracle-foot --title=oracle-foot -e /bin/sh -c 'while :; do sleep 30; done' > /tmp/foot.log 2>&1 &
    foot_pid=$!
    i=0
    mapped=no
    while [ "$i" -lt 40 ]; do
        kill -0 "$foot_pid" 2>/dev/null || break
        if hyprctl clients 2>/dev/null | grep -q 'oracle-foot'; then mapped=yes; break; fi
        sleep 0.5
        i=$((i + 1))
    done
    ev "foot_pid=$foot_pid mapped=$mapped"
fi
ev "result=RAN"
ev "backend=qemu-tcg-virtio-gpu-llvmpipe-oracle"
ev "viewer=qemu-vnc-localhost"

cleanup() {
    kill "$qs_pid" "$hypr_pid" "$seatd_pid" 2>/dev/null || true
}
trap cleanup EXIT TERM INT
while kill -0 "$hypr_pid" 2>/dev/null; do
    sleep 5
done
ev "result=EXITED reason=hyprland_terminated"
exit 1
