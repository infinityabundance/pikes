#!/bin/sh
# Comparison candidate guest: Pikes standalone session on virtio-gpu
# 1280x720/llvmpipe, with pinned cage as the external viewer host for the
# replaceable nested presenter, plus pinned Omarchy v4.6.3 Quickshell shell.
# Executes the same shared workload and virtual hardware/limits as the
# reference guest. Headless QEMU; no VNC, host device/display/input/network.
#
# Equivalent session environment to deploy/pikes:
#   user             = pikes (uid 1000, gid 1000)
#   HOME             = /mnt/state/home (persisted state volume)
#   XDG_RUNTIME_DIR  = /run/user/1000 (private 0700 tmpfs user runtime dir)
# All desktop processes run as uid 1000 via setpriv. No /tmp session runtime.
set -u

STATE=/mnt/state
EVIDENCE=/mnt/evidence
DESKTOP_UID=1000
DESKTOP_GID=1000
RUNTIME=/run/user/$DESKTOP_UID
say() { printf 'PIKES-COMPARISON-CANDIDATE: %s\n' "$*"; }
ev() {
    printf '%s\n' "$*" >> "$EVIDENCE/observation.txt" 2>/dev/null || true
    say "$*"
}

mkdir -p "$STATE/home" "$STATE/cache" "$STATE/state" "$STATE/data" \
    "$STATE/tmp" "$EVIDENCE" 2>/dev/null || true
if [ ! -w "$STATE" ]; then
    STATE=/run/pikes-comparison-state
    mkdir -p "$STATE/home" "$STATE/cache" "$STATE/state" "$STATE/data" "$STATE/tmp"
fi
if [ ! -w "$EVIDENCE" ]; then
    EVIDENCE=/run/pikes-comparison-evidence
    mkdir -p "$EVIDENCE"
fi
rm -f "$EVIDENCE"/* 2>/dev/null || true
: > "$EVIDENCE/observation.txt" 2>/dev/null || true
rm -f "$EVIDENCE/session-ready" "$EVIDENCE/session-env.txt" 2>/dev/null || true
chown "$DESKTOP_UID:$DESKTOP_GID" "$EVIDENCE/observation.txt" 2>/dev/null || true

mkdir -p /run/user 2>/dev/null || true
chown 0:0 /run/user 2>/dev/null || true
chmod 755 /run/user 2>/dev/null || true
rm -rf "$RUNTIME" 2>/dev/null || true
mkdir -p "$RUNTIME"
chown "$DESKTOP_UID:$DESKTOP_GID" "$RUNTIME"
chmod 700 "$RUNTIME"
chmod 1777 /tmp /dev/shm 2>/dev/null || true

export HOME="$STATE/home"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_STATE_HOME="$HOME/.local/state"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_CACHE_HOME="$HOME/.cache"
export XDG_RUNTIME_DIR="$RUNTIME"
export TMPDIR="$HOME/tmp"
export XDG_DATA_DIRS=/usr/local/share:/usr/share
export OMARCHY_PATH=/usr/share/omarchy
export PATH="$HOME/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/share/omarchy/bin"
export LANG=C.UTF-8 LC_ALL=C.UTF-8 TERM=xterm-256color

mkdir -p /run/pikes-auth 2>/dev/null || true
lock_shadow_bindmount=no
if [ -f /opt/pikes-auth/shadow.seed ]; then
    cp /opt/pikes-auth/shadow.seed /run/pikes-auth/shadow 2>/dev/null || true
    chown 0:0 /run/pikes-auth/shadow 2>/dev/null || true
    chmod 600 /run/pikes-auth/shadow 2>/dev/null || true
    if /usr/bin/mount --bind /run/pikes-auth/shadow /etc/shadow 2>/dev/null; then
        lock_shadow_bindmount=yes
    fi
fi
ev "lock_shadow_bindmount=$lock_shadow_bindmount"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$RUNTIME/bus"
export PIPEWIRE_RUNTIME_DIR="$RUNTIME"
export PULSE_SERVER="unix:$RUNTIME/pulse/native"
export PIKES_COMPARISON_EVIDENCE="$EVIDENCE"
unset WAYLAND_DISPLAY DISPLAY WAYLAND_SOCKET HYPRLAND_INSTANCE_SIGNATURE || true

mkdir -p "$HOME/.local/bin" "$HOME/.config" "$XDG_STATE_HOME/omarchy/current/theme" \
    "$XDG_CACHE_HOME" "$XDG_DATA_HOME/fonts/omarchy" "$TMPDIR"
if [ -f /usr/share/omarchy/default/fonts/omarchy/omarchy.ttf ]; then
    cp /usr/share/omarchy/default/fonts/omarchy/omarchy.ttf \
        "$XDG_DATA_HOME/fonts/omarchy/omarchy.ttf" 2>/dev/null || true
fi
if [ -d /usr/share/omarchy/config ]; then
    # Never clobber files the user changed from the stock menu; only seed
    # defaults that do not exist yet in the persisted home.
    cp -an /usr/share/omarchy/config/. "$HOME/.config/" 2>/dev/null || true
fi
if [ -f /usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list ] && \
        [ ! -e "$HOME/.config/xdg-terminals.list" ]; then
    cp -L /usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list \
        "$HOME/.config/xdg-terminals.list" 2>/dev/null || true
fi
THEME_SRC=/usr/share/omarchy/themes/tokyo-night
THEME_STATE="$XDG_STATE_HOME/omarchy/current"
THEME_SEEDED=0
if [ -f "$THEME_SRC/colors.toml" ] && [ ! -f "$THEME_STATE/theme/colors.toml" ]; then
    rm -rf "$THEME_STATE/theme" "$THEME_STATE/next-theme"
    mkdir -p "$THEME_STATE/theme" "$THEME_STATE/next-theme"
    cp -a "$THEME_SRC/." "$THEME_STATE/theme/" 2>/dev/null || true
    cp -a "$THEME_SRC/." "$THEME_STATE/next-theme/" 2>/dev/null || true
    printf 'tokyo-night\n' > "$THEME_STATE/theme.name"
    THEME_SEEDED=1
fi
if [ ! -s "$THEME_STATE/theme.name" ]; then
    printf 'tokyo-night\n' > "$THEME_STATE/theme.name"
fi
cat > "$HOME/.local/bin/uwsm-app" <<'UWSM_EOF'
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
chmod 755 "$HOME/.local/bin/uwsm-app"
# Honest guest shim: the image has no systemd/journald. Stock
# omarchy-launch-shell backgrounds `systemd-cat -t TAG -- cmd` and waits on
# it, so parse the used option subset, record bounded evidence that journald
# is absent, and exec the wrapped command unchanged (same PID/process group).
cat > "$HOME/.local/bin/systemd-cat" <<'SYSTEMD_CAT_EOF'
#!/bin/sh
tag=systemd-cat
prio=info
while [ $# -gt 0 ]; do
    case "$1" in
        -t|--identifier) [ $# -ge 2 ] || exit 2; tag="$2"; shift 2 ;;
        --identifier=*) tag="${1#*=}"; shift ;;
        -p|--priority) [ $# -ge 2 ] || exit 2; prio="$2"; shift 2 ;;
        --priority=*) prio="${1#*=}"; shift ;;
        --) shift; break ;;
        -*) printf 'systemd-cat shim: unsupported option: %s\n' "$1" >&2; exit 2 ;;
        *) break ;;
    esac
done
tag="$(printf '%s' "$tag" | tr -cd 'A-Za-z0-9_.:-')"
prio="$(printf '%s' "$prio" | tr -cd 'A-Za-z0-9_.:-')"
cmd="$(printf '%s' "${1:-stdin}" | tr -cd 'A-Za-z0-9_./:-')"
log="${PIKES_COMPARISON_EVIDENCE:-/mnt/evidence}/systemd-cat.log"
size="$(cat "$log" 2>/dev/null | wc -c)"
if [ "${size:-0}" -gt 16384 ]; then
    : > "$log" 2>/dev/null || true
fi
printf '%s systemd-cat_shim=journald_absent tag=%s priority=%s command=%s\n' \
    "$(date +%s 2>/dev/null || echo 0)" "$tag" "$prio" "$cmd" >> "$log" 2>/dev/null || true
if [ $# -eq 0 ]; then
    printf 'systemd-cat shim: no command (journald absent)\n' >&2
    exit 2
fi
exec "$@"
SYSTEMD_CAT_EOF
chmod 755 "$HOME/.local/bin/systemd-cat"
chown -R "$DESKTOP_UID:$DESKTOP_GID" "$HOME" 2>/dev/null || true
env HOME="$HOME" XDG_CACHE_HOME="$XDG_CACHE_HOME" XDG_DATA_HOME="$XDG_DATA_HOME" \
    /usr/sbin/setpriv --reuid="$DESKTOP_UID" --regid="$DESKTOP_GID" --clear-groups \
    fc-cache -f > "$EVIDENCE/fc-cache.log" 2>&1 || true

if [ "$THEME_SEEDED" = 1 ] && [ -x /usr/share/omarchy/bin/omarchy-theme-set-templates ] && [ -d "$THEME_STATE/next-theme" ]; then
    env HOME="$HOME" XDG_RUNTIME_DIR="$RUNTIME" XDG_CONFIG_HOME="$XDG_CONFIG_HOME" \
        XDG_STATE_HOME="$XDG_STATE_HOME" XDG_DATA_HOME="$XDG_DATA_HOME" \
        XDG_CACHE_HOME="$XDG_CACHE_HOME" OMARCHY_PATH="$OMARCHY_PATH" PATH="$PATH" \
        LANG="$LANG" LC_ALL="$LC_ALL" \
        /usr/sbin/setpriv --reuid="$DESKTOP_UID" --regid="$DESKTOP_GID" --clear-groups \
        /usr/bin/bash /usr/share/omarchy/bin/omarchy-theme-set-templates \
        > "$EVIDENCE/theme-templates.log" 2>&1 || true
    cp -a "$THEME_STATE/next-theme/." "$THEME_STATE/theme/" 2>/dev/null || true
    rm -rf "$THEME_STATE/next-theme"
    chown -R "$DESKTOP_UID:$DESKTOP_GID" "$THEME_STATE" 2>/dev/null || true
fi
if [ -e "$THEME_STATE/background" ]; then
    CUR_BG="$(readlink -f "$THEME_STATE/background" 2>/dev/null || true)"
    ev "theme_background=persisted file=${CUR_BG##*/} bytes=$(stat -c %s "$CUR_BG" 2>/dev/null || echo 0)"
else
    BG=""
    if [ -d "$THEME_STATE/theme/backgrounds" ]; then
        BG="$(find -L "$THEME_STATE/theme/backgrounds" -maxdepth 1 -type f \
            \( -iname '*.jpg' -o -iname '*.jpeg' -o -iname '*.png' -o -iname '*.gif' -o -iname '*.bmp' -o -iname '*.webp' \
               -o -iname '*.mp4' -o -iname '*.m4v' -o -iname '*.mov' -o -iname '*.webm' -o -iname '*.mkv' -o -iname '*.avi' \) \
            -print 2>/dev/null | LC_ALL=C sort | head -n1)"
    fi
    if [ -n "$BG" ] && [ -f "$BG" ]; then
        ln -nsf "$BG" "$THEME_STATE/background" 2>/dev/null || true
        chown -h "$DESKTOP_UID:$DESKTOP_GID" "$THEME_STATE/background" 2>/dev/null || true
        ev "theme_background=stock file=${BG##*/} bytes=$(stat -c %s "$BG" 2>/dev/null || echo 0)"
    else
        ev "theme_background=missing"
    fi
fi
FONT_CONF="$XDG_CONFIG_HOME/fontconfig/fonts.conf"
if [ -x /usr/share/omarchy/bin/omarchy-font-set ]; then
    if [ -f "$FONT_CONF" ]; then
        ev "font_seed=skipped font_persisted=yes conf=$FONT_CONF"
    else
        env HOME="$HOME" XDG_RUNTIME_DIR="$RUNTIME" XDG_CONFIG_HOME="$XDG_CONFIG_HOME" \
            XDG_STATE_HOME="$XDG_STATE_HOME" XDG_DATA_HOME="$XDG_DATA_HOME" \
            XDG_CACHE_HOME="$XDG_CACHE_HOME" OMARCHY_PATH="$OMARCHY_PATH" PATH="$PATH" \
            LANG="$LANG" LC_ALL="$LC_ALL" OMARCHY_FONT_HEADLESS=1 \
            /usr/sbin/setpriv --reuid="$DESKTOP_UID" --regid="$DESKTOP_GID" --clear-groups \
            /usr/bin/bash /usr/share/omarchy/bin/omarchy-font-set "JetBrainsMono Nerd Font" \
            > "$EVIDENCE/font-set.log" 2>&1 || true
        ev "font_seed=stock font_persisted=no conf=$FONT_CONF"
    fi
    ev "font_alias=$(env HOME="$HOME" XDG_CONFIG_HOME="$XDG_CONFIG_HOME" fc-match monospace -f '%{family[0]}' 2>/dev/null || echo unknown)"
fi

[ -e /dev/ptmx ] || mknod /dev/ptmx c 5 2 2>/dev/null || true
chmod 666 /dev/ptmx 2>/dev/null || true
export GALLIUM_DRIVER=llvmpipe
export MESA_LOADER_DRIVER_OVERRIDE=kms_swrast
export LIBGL_DRIVERS_PATH=/usr/lib/dri
export __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
export WLR_RENDERER="${PIKES_WLR_RENDERER:-pixman}"
export WLR_BACKENDS="${PIKES_WLR_BACKENDS:-drm,libinput}"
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
for node in /dev/dri/card* /dev/dri/renderD*; do
    [ -e "$node" ] || continue
    chown "root:$DESKTOP_GID" "$node" 2>/dev/null || true
    chmod 660 "$node" 2>/dev/null || true
done
ev "drm_selected=${DRM_CARD:-none} node_access=root:$DESKTOP_GID:660"
ev "compositor_kind=pikes"
ev "compositor_version=pikes-d250-nested-presenter"
ev "compositor_binary_sha256=$(sha256sum /usr/bin/pikes 2>/dev/null | cut -c1-64)"
ev "omarchy_release=$(cat /etc/pikes-omarchy-release 2>/dev/null || echo unknown)"
ev "viewer_host=cage-0.3.1-wlroots-viewer"
ev "compositor_engine=pikes-nested-presenter-via-cage-viewer"
ev "reference_compositor_runtime_dependency=none"
ev "launcher_path=stock_omarchy_launch_shell_via_pikes_session_exec"
ev "lock_pam_config=$([ -f /etc/pam.d/omarchy-lock-password ] && echo present || echo missing) lock_password_auth=pam"
ev "systemd_cat_shim=$([ -x "$HOME/.local/bin/systemd-cat" ] && echo present || echo missing) journald=absent"
ev "session_user=pikes uid=$DESKTOP_UID gid=$DESKTOP_GID"
ev "xdg_runtime_dir=$RUNTIME owner=$(stat -c '%u' "$RUNTIME") mode=$(stat -c '%a' "$RUNTIME")"

mkdir -p /run/faillock 2>/dev/null || true
chown 0:0 /run/faillock 2>/dev/null || true
chmod 700 /run/faillock 2>/dev/null || true
ev "lock_faillock_dir=$([ -d /run/faillock ] && echo present || echo missing) owner=$(stat -c '%u:%g' /run/faillock 2>/dev/null || echo none) mode=$(stat -c '%a' /run/faillock 2>/dev/null || echo none)"

mkdir -p /run/udev 2>/dev/null || true
/usr/lib/systemd/systemd-udevd --daemon > "$EVIDENCE/udevd.log" 2>&1 &
udev_pid=$!
i=0
while [ "$i" -lt 50 ]; do
    [ -S /run/udev/control ] && break
    sleep 0.2
    i=$((i + 1))
done
udevadm trigger --action=add --subsystem-match=input >/dev/null 2>&1 || true
udevadm trigger --action=add --subsystem-match=drm >/dev/null 2>&1 || true
udevadm settle --timeout=10 >/dev/null 2>&1 || true
ev "udevd_socket=$([ -S /run/udev/control ] && echo ready || echo missing) pid=$udev_pid"
ev "guest_input_devices=$(ls /dev/input 2>/dev/null | tr '\n' ',' | sed 's/,$//')"
ev "guest_input_names=$(awk -F': ' '/^N: / { gsub(/^Name="/, "", $2); gsub(/"$/, "", $2); printf "%s;", $2 }' /proc/bus/input/devices 2>/dev/null)"

seatd -u pikes -g pikes -l info > "$EVIDENCE/seatd.log" 2>&1 &
seatd_pid=$!
i=0
while [ "$i" -lt 20 ]; do
    [ -S /run/seatd.sock ] && break
    sleep 1
    i=$((i + 1))
done
ev "seatd_socket=$([ -S /run/seatd.sock ] && echo ready || echo missing) owner=$(stat -c '%u:%g' /run/seatd.sock 2>/dev/null || echo none) pid=$seatd_pid"

cleanup() {
    kill "$cage_pid" "$seatd_pid" "${udev_pid:-}" 2>/dev/null || true
}
fail_guest() {
    reason="$1"
    if ! grep -q '^result=' "$EVIDENCE/observation.txt" 2>/dev/null; then
        ev "result=FAIL reason=$reason"
    else
        ev "session_failure_detail=$reason"
    fi
    cleanup
    sync
    reboot -f 2>/dev/null || true
    while :; do sleep 1; done
}

env HOME="$HOME" XDG_RUNTIME_DIR="$RUNTIME" XDG_CONFIG_HOME="$XDG_CONFIG_HOME" \
    XDG_STATE_HOME="$XDG_STATE_HOME" XDG_DATA_HOME="$XDG_DATA_HOME" \
    XDG_CACHE_HOME="$XDG_CACHE_HOME" TMPDIR="$TMPDIR" \
    XDG_DATA_DIRS="$XDG_DATA_DIRS" OMARCHY_PATH="$OMARCHY_PATH" \
    PATH="$PATH" LANG="$LANG" LC_ALL="$LC_ALL" TERM="$TERM" \
    DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
    PIPEWIRE_RUNTIME_DIR="$PIPEWIRE_RUNTIME_DIR" PULSE_SERVER="$PULSE_SERVER" \
    PIKES_COMPARISON_EVIDENCE="$EVIDENCE" \
    GALLIUM_DRIVER="$GALLIUM_DRIVER" MESA_LOADER_DRIVER_OVERRIDE="$MESA_LOADER_DRIVER_OVERRIDE" \
    LIBGL_DRIVERS_PATH="$LIBGL_DRIVERS_PATH" \
    __EGL_VENDOR_LIBRARY_FILENAMES="$__EGL_VENDOR_LIBRARY_FILENAMES" \
    WLR_RENDERER="$WLR_RENDERER" WLR_BACKENDS="$WLR_BACKENDS" \
    WLR_LIBINPUT_NO_DEVICES="$WLR_LIBINPUT_NO_DEVICES" \
    LIBSEAT_BACKEND="$LIBSEAT_BACKEND" SEATD_SOCK="$SEATD_SOCK" \
    XDG_SESSION_TYPE="$XDG_SESSION_TYPE" XDG_CURRENT_DESKTOP="$XDG_CURRENT_DESKTOP" \
    XDG_SESSION_DESKTOP="$XDG_SESSION_DESKTOP" \
    QT_QPA_PLATFORM="$QT_QPA_PLATFORM" QT_QUICK_BACKEND="$QT_QUICK_BACKEND" \
    QT_LOGGING_RULES="$QT_LOGGING_RULES" NO_AT_BRIDGE="$NO_AT_BRIDGE" \
    AQ_DRM_DEVICES="$AQ_DRM_DEVICES" \
    /usr/sbin/setpriv --reuid="$DESKTOP_UID" --regid="$DESKTOP_GID" --clear-groups \
    cage -- /opt/pikes-comparison/scripts/candidate-session.sh > "$EVIDENCE/cage.log" 2>&1 &
cage_pid=$!
ev "viewer_pid=$cage_pid viewer_backend=cage-wlroots-drm-seatd user=$DESKTOP_UID runtime_dir=$RUNTIME"
ev "backend=qemu-tcg-virtio-gpu-llvmpipe-pikes-comparison-candidate"

i=0
while [ "$i" -lt 600 ]; do
    [ -f "$EVIDENCE/session-ready" ] && break
    kill -0 "$cage_pid" 2>/dev/null || break
    sleep 0.5
    i=$((i + 1))
done
if [ ! -f "$EVIDENCE/session-ready" ]; then
    detail="$(grep -m1 '^result=FAIL reason=' "$EVIDENCE/observation.txt" 2>/dev/null || true)"
    if kill -0 "$cage_pid" 2>/dev/null; then
        fail_guest "session_ready_timeout detail=${detail:-none}"
    else
        fail_guest "viewer_exited_before_ready detail=${detail:-none}"
    fi
fi
if ! kill -0 "$cage_pid" 2>/dev/null; then
    fail_guest "viewer_exited_after_ready"
fi
ev "viewer_session_ready=yes wait_halfs=$i"

comp_wayland="$(sed -n 's/^compositor_wayland=//p' "$EVIDENCE/session-env.txt" 2>/dev/null | head -n1)"
viewer_wayland="$(sed -n 's/^viewer_wayland=//p' "$EVIDENCE/session-env.txt" 2>/dev/null | head -n1)"
session_sig="$(sed -n 's/^session_signature=//p' "$EVIDENCE/session-env.txt" 2>/dev/null | head -n1)"
[ -n "$comp_wayland" ] || fail_guest "session_env_missing"
[ -S "$RUNTIME/$comp_wayland" ] || fail_guest "compositor_wayland_socket_missing"
ev "wayland_socket=$RUNTIME/$comp_wayland"
ev "viewer_socket=$RUNTIME/${viewer_wayland:-missing}"

if [ -x /opt/pikes-comparison/scripts/workload.sh ]; then
    env HOME="$HOME" XDG_RUNTIME_DIR="$RUNTIME" XDG_CONFIG_HOME="$XDG_CONFIG_HOME" \
        XDG_STATE_HOME="$XDG_STATE_HOME" XDG_DATA_HOME="$XDG_DATA_HOME" \
        XDG_CACHE_HOME="$XDG_CACHE_HOME" TMPDIR="$TMPDIR" \
        XDG_DATA_DIRS="$XDG_DATA_DIRS" OMARCHY_PATH="$OMARCHY_PATH" \
        PATH="$PATH" LANG="$LANG" LC_ALL="$LC_ALL" TERM="$TERM" \
        DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
        PIPEWIRE_RUNTIME_DIR="$PIPEWIRE_RUNTIME_DIR" PULSE_SERVER="$PULSE_SERVER" \
        COMPOSITOR_RUNTIME="$RUNTIME" \
        COMPOSITOR_WAYLAND="$RUNTIME/$comp_wayland" \
        VIEWER_RUNTIME="$RUNTIME" \
        VIEWER_WAYLAND="$RUNTIME/${viewer_wayland:-$comp_wayland}" \
        HYPRLAND_INSTANCE_SIGNATURE="${session_sig:-comparison-pikes}" \
        PIKES_COMPARISON_ROLE=candidate \
        PIKES_COMPARISON_EVIDENCE="$EVIDENCE" \
        /usr/sbin/setpriv --reuid="$DESKTOP_UID" --regid="$DESKTOP_GID" --clear-groups \
        /opt/pikes-comparison/scripts/workload.sh
else
    ev "result=FAIL reason=workload_script_missing"
fi
ev "role_complete=candidate"
cleanup
sleep 1
sync
reboot -f 2>/dev/null || true
while :; do sleep 1; done
