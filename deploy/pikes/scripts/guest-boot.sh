#!/bin/sh
# Pikes standalone desktop guest boot script. Runs as root inside the
# disposable QEMU TCG guest with no host device/display/input/network. Starts
# the pinned cage 0.3.1 wlroots viewer host on virtio-gpu/llvmpipe; cage runs
# exactly one fullscreen client, the Pikes desktop session, which connects its
# replaceable nested presentation worker to the cage viewer and starts the
# unmodified pinned Omarchy v4.6.3 Quickshell shell through Pikes-native
# compatibility adapters. There is no Hyprland binary or package in this image.
set -u

STATE=/mnt/state
EVIDENCE=/mnt/evidence
say() { printf 'PIKES-DESKTOP: %s\n' "$*"; }
ev() {
    printf '%s\n' "$*" >> "$EVIDENCE/observation.txt" 2>/dev/null || true
    say "$*"
}

mkdir -p "$STATE/home" "$STATE/run" "$STATE/cache" "$STATE/state" "$STATE/data" \
    "$STATE/tmp" "$EVIDENCE" 2>/dev/null || true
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
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/share/omarchy/bin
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
export GALLIUM_DRIVER=llvmpipe
export MESA_LOADER_DRIVER_OVERRIDE=kms_swrast
export LIBGL_DRIVERS_PATH=/usr/lib/dri
export __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
export WLR_RENDERER="${PIKES_WLR_RENDERER:-gles2}"
export WLR_BACKENDS="${PIKES_WLR_BACKENDS:-drm}"
export WLR_LIBINPUT_NO_DEVICES=0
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
export AQ_DRM_DEVICES="${DRM_CARD:-}"
ev "drm_selected=${DRM_CARD:-none}"
ev "omarchy_release=$(cat /etc/pikes-omarchy-release 2>/dev/null || echo unknown)"
ev "pikes_binary_sha256=$(sha256sum /usr/bin/pikes 2>/dev/null | awk '{print $1}')"
ev "quickshell_version=$(quickshell --version 2>&1 | head -n1)"
ev "cage_version=$(pacman -Q cage 2>/dev/null | awk '{print $2}')"
ev "theme_colors_sha256=$(sha256sum "$XDG_STATE_HOME/omarchy/current/theme/colors.toml" 2>/dev/null | awk '{print $1}')"
ev "compositor_engine=pikes-nested-presenter-via-cage-viewer"
ev "reference_compositor_runtime_dependency=none"
ev "viewer=qemu-vnc-localhost"
ev "launcher_path=direct_quickshell_launch"

seatd -l info > /tmp/seatd.log 2>&1 &
seatd_pid=$!
i=0
while [ "$i" -lt 20 ]; do
    [ -S /run/seatd.sock ] && break
    sleep 1
    i=$((i + 1))
done
ev "seatd_socket=$([ -S /run/seatd.sock ] && echo ready || echo missing) pid=$seatd_pid"

mkdir -p /tmp/viewer-run /tmp/pikes-run /tmp/bin
chmod 700 /tmp/viewer-run /tmp/pikes-run 2>/dev/null || true
if [ -x /usr/bin/pikes-compat-hypr ]; then
    ln -sf /usr/bin/pikes-compat-hypr /tmp/bin/hyprctl
fi
cat > /tmp/bin/uwsm-app <<'UWSM_EOF'
#!/bin/sh
while [ $# -gt 0 ]; do
    case "$1" in
        -p) shift 2 ;;
        --) shift; break ;;
        -*) shift ;;
        *) break ;;
    esac
done
exec "$@"
UWSM_EOF
chmod 755 /tmp/bin/uwsm-app
export PATH="/tmp/bin:$PATH"
export PIKES_EVIDENCE="$EVIDENCE"

cage -- /opt/pikes/scripts/viewer-session.sh > /tmp/cage.log 2>&1 &
cage_pid=$!
ev "viewer_pid=$cage_pid viewer_backend=cage-wlroots-headless-or-drm"
ev "result=RAN"
ev "backend=qemu-tcg-virtio-gpu-llvmpipe-pikes-standalone"

cleanup() {
    kill "$cage_pid" "$seatd_pid" 2>/dev/null || true
}
trap cleanup EXIT TERM INT

i=0
while [ "$i" -lt 180 ]; do
    [ -S /tmp/pikes-run/wayland-0 ] && [ -S /tmp/pikes-run/ctl.sock ] && break
    [ -S /mnt/evidence/session-ready ] && break
    kill -0 "$cage_pid" 2>/dev/null || break
    sleep 0.5
    i=$((i + 1))
done
ev "session_ready=$([ -S /tmp/pikes-run/ctl.sock ] && echo yes || echo no) wait_halfs=$i"
while kill -0 "$cage_pid" 2>/dev/null; do
    sleep 5
done
ev "result=EXITED reason=viewer_session_terminated"
exit 1
