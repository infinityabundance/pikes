#!/bin/sh
# Oracle guest boot script. Runs as root inside the disposable QEMU TCG guest
# whose only writable shares are /mnt/state and /mnt/evidence. Starts the
# pinned unmodified Hyprland 0.57.2 package on virtio-gpu/llvmpipe and the
# unmodified pinned Omarchy v4.6.3 Quickshell shell (through the stock
# omarchy-launch-shell launcher path), then keeps the reference desktop alive
# for observation. No host display, input, GPU, bus or network is used; QEMU
# VNC is the optional isolated viewer.
#
# The oracle remains the unmodified upstream reference: the deployment QML
# software-renderer compatibility patch applied to the comparison images is
# NOT applied here. Session environment/runtime layout, services, fonts,
# stock theme/background assets, PAM lock config and the honest systemd-cat
# shim are equivalent to deploy/pikes:
#   user             = pikes (uid 1000, gid 1000)
#   HOME             = /mnt/state/home (persisted state volume)
#   XDG_RUNTIME_DIR  = /run/user/1000 (private 0700 tmpfs user runtime dir)
set -u

STATE=/mnt/state
EVIDENCE=/mnt/evidence
DESKTOP_UID=1000
DESKTOP_GID=1000
RUNTIME=/run/user/$DESKTOP_UID
say() { printf 'PIKES-ORACLE: %s\n' "$*"; }
ev() {
    printf '%s\n' "$*" >> "$EVIDENCE/observation.txt" 2>/dev/null || true
    say "$*"
}

mkdir -p "$STATE/home" "$STATE/cache" "$STATE/state" "$STATE/data" \
    "$STATE/tmp" "$EVIDENCE" 2>/dev/null || true
if [ ! -w "$STATE" ]; then
    STATE=/run/pikes-oracle-state
    mkdir -p "$STATE/home" "$STATE/cache" "$STATE/state" "$STATE/data" "$STATE/tmp"
fi
if [ ! -w "$EVIDENCE" ]; then
    EVIDENCE=/run/pikes-oracle-evidence
    mkdir -p "$EVIDENCE"
fi
: > "$EVIDENCE/observation.txt" 2>/dev/null || true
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
export PATH="$HOME/.local/bin:/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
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
export PIKES_ORACLE_EVIDENCE="$EVIDENCE"
unset WAYLAND_DISPLAY DISPLAY WAYLAND_SOCKET HYPRLAND_INSTANCE_SIGNATURE || true

mkdir -p "$HOME/.local/bin" "$HOME/.config" "$XDG_STATE_HOME/omarchy/current/theme" \
    "$XDG_CACHE_HOME" "$XDG_DATA_HOME/fonts/omarchy" "$TMPDIR"
if [ -f /usr/share/omarchy/default/fonts/omarchy/omarchy.ttf ]; then
    cp /usr/share/omarchy/default/fonts/omarchy/omarchy.ttf \
        "$XDG_DATA_HOME/fonts/omarchy/omarchy.ttf" 2>/dev/null || true
fi
if [ -d /usr/share/omarchy/config ]; then
    # Seed stock configuration once; never clobber user changes.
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
# Honest guest shim: no systemd/journald exists in the guest image. Parse the
# option subset used by the stock omarchy-launch-shell, append a bounded
# journald_absent record to evidence and exec the wrapped command unchanged.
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
log="${PIKES_ORACLE_EVIDENCE:-/mnt/evidence}/systemd-cat.log"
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
export AQ_NO_MODIFIERS=1
export HYPRLAND_NO_CRASHREPORTER=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_RT=1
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
ev "omarchy_release=$(cat /etc/pikes-omarchy-release 2>/dev/null || echo unknown)"
ev "hyprland_version=$(Hyprland --version 2>&1 | head -n1)"
ev "hyprland_binary_sha256=$(sha256sum /usr/bin/Hyprland 2>/dev/null | awk '{print $1}')"
ev "quickshell_version=$(quickshell --version 2>&1 | head -n1)"
ev "theme_colors_sha256=$(sha256sum "$XDG_STATE_HOME/omarchy/current/theme/colors.toml" 2>/dev/null | awk '{print $1}')"
ev "lock_pam_config=$([ -f /etc/pam.d/omarchy-lock-password ] && echo present || echo missing) lock_password_auth=pam"
ev "systemd_cat_shim=$([ -x "$HOME/.local/bin/systemd-cat" ] && echo present || echo missing) journald=absent"
ev "session_user=pikes uid=$DESKTOP_UID gid=$DESKTOP_GID"
ev "xdg_runtime_dir=$RUNTIME owner=$(stat -c '%u' "$RUNTIME") mode=$(stat -c '%a' "$RUNTIME")"
ev "reference_shell_patch=unmodified_upstream_oracle"

as_desktop() {
    /usr/sbin/setpriv --reuid="$DESKTOP_UID" --regid="$DESKTOP_GID" --clear-groups "$@"
}
main_shell_pid() {
    for p in /proc/[0-9]*; do
        [ -e "$p/exe" ] || continue
        [ "$(readlink "$p/exe" 2>/dev/null || true)" = "/usr/bin/quickshell" ] || continue
        cmd="$(tr '\0' ' ' < "$p/cmdline" 2>/dev/null || true)"
        case "$cmd" in
            *startup-cover*) continue ;;
        esac
        printf '%s\n' "${p#/proc/}"
        return 0
    done
    return 1
}
wait_main_shell() {
    wi=0
    while [ "$wi" -lt "$1" ]; do
        main_shell_pid >/dev/null 2>&1 && return 0
        sleep 0.1
        wi=$((wi + 1))
    done
    return 1
}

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

hypr_pid=""
dbus_pid=""
launcher_pid=""
shell_pid=""
foot_pid=""
cleanup() {
    kill "${foot_pid:-}" "${shell_pid:-}" "${launcher_pid:-}" "${hypr_pid:-}" \
        "${portal_pid:-}" "${portal_gtk_pid:-}" \
        "${pipewire_pulse_pid:-}" "${wireplumber_pid:-}" "${pipewire_pid:-}" \
        "${dbus_pid:-}" "${seatd_pid:-}" "${udev_pid:-}" 2>/dev/null || true
}
fail_guest() {
    ev "result=FAIL reason=$1"
    cleanup
    exit 1
}

as_desktop dbus-daemon --session --nofork --nopidfile \
    --address="$DBUS_SESSION_BUS_ADDRESS" > "$EVIDENCE/dbus-session.log" 2>&1 &
dbus_pid=$!
i=0
while [ "$i" -lt 300 ]; do
    [ -S "$RUNTIME/bus" ] && break
    kill -0 "$dbus_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
[ -S "$RUNTIME/bus" ] || fail_guest "session_bus_not_ready"
ev "session_bus=ready pid=$dbus_pid address=$DBUS_SESSION_BUS_ADDRESS wait_tenths=$i"

as_desktop /usr/bin/Hyprland --i-am-really-stupid \
    -c "$HOME/.config/hypr/hyprland.lua" > "$EVIDENCE/hyprland.log" 2>&1 &
hypr_pid=$!
sig=""
ready=0
i=0
while [ "$i" -lt 90 ]; do
    sig="$(ls "$RUNTIME/hypr" 2>/dev/null | head -n1 || true)"
    if [ -n "$sig" ] && [ -d "$RUNTIME/hypr/$sig" ]; then
        export HYPRLAND_INSTANCE_SIGNATURE="$sig"
        if as_desktop /usr/bin/hyprctl -j version > "$EVIDENCE/hyprland-hyprctl-version.json" 2>"$EVIDENCE/hyprland-hyprctl-version.err"; then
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
    tail -n 20 "$EVIDENCE/hyprland.log" >&2 || true
    fail_guest "hyprland_not_ready"
fi

wl=""
for s in "$RUNTIME"/wayland-*; do
    case "$s" in *.lock) continue ;; esac
    [ -S "$s" ] || continue
    if [ -n "$wl" ]; then
        fail_guest "ambiguous_wayland_sockets"
    fi
    wl="${s##*/}"
done
[ -n "$wl" ] || fail_guest "wayland_socket_missing"
export WAYLAND_DISPLAY="$wl"
ev "wayland_socket=$RUNTIME/$wl"
ev "hypr_sockets=$(ls -a "$RUNTIME/hypr/$sig" 2>/dev/null | tr '\n' ' ')"

as_desktop pipewire > "$EVIDENCE/pipewire.log" 2>&1 &
pipewire_pid=$!
i=0
while [ "$i" -lt 300 ]; do
    [ -S "$RUNTIME/pipewire-0" ] && break
    kill -0 "$pipewire_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
ev "pipewire_pid=$pipewire_pid socket=$([ -S "$RUNTIME/pipewire-0" ] && echo ready || echo missing) wait_tenths=$i"
as_desktop wireplumber > "$EVIDENCE/wireplumber.log" 2>&1 &
wireplumber_pid=$!
as_desktop pipewire-pulse > "$EVIDENCE/pipewire-pulse.log" 2>&1 &
pipewire_pulse_pid=$!
i=0
while [ "$i" -lt 300 ]; do
    [ -S "$RUNTIME/pulse/native" ] && break
    kill -0 "$pipewire_pulse_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
ev "wireplumber_pid=$wireplumber_pid pipewire_pulse_pid=$pipewire_pulse_pid pulse_socket=$([ -S "$RUNTIME/pulse/native" ] && echo ready || echo missing) wait_tenths=$i"

if command -v dbus-update-activation-environment >/dev/null 2>&1; then
    as_desktop dbus-update-activation-environment --all \
        > "$EVIDENCE/dbus-activation-env.log" 2>&1 || true
fi
if [ -x /usr/lib/xdg-desktop-portal-gtk ]; then
    as_desktop /usr/lib/xdg-desktop-portal-gtk > "$EVIDENCE/portal-gtk.log" 2>&1 &
    portal_gtk_pid=$!
    ev "portal_gtk_pid=$portal_gtk_pid"
fi
if [ -x /usr/lib/xdg-desktop-portal ]; then
    as_desktop /usr/lib/xdg-desktop-portal > "$EVIDENCE/portal.log" 2>&1 &
    portal_pid=$!
    ev "portal_pid=$portal_pid"
fi

# Stock shell launcher path: the Omarchy autostart starts omarchy-launch-shell
# on hyprland.start; never invoke Quickshell directly here. If autostart did
# not produce a shell in the bounded grace window, invoke the same stock
# launcher script once with the identical desktop environment.
shell_launcher=autostart_omarchy_launch_shell
if ! wait_main_shell 1200; then
    shell_launcher=fallback_omarchy_launch_shell_once
    as_desktop /usr/share/omarchy/bin/omarchy-launch-shell \
        > "$EVIDENCE/omarchy-launch-shell.log" 2>&1 &
    launcher_pid=$!
    ev "shell_launcher_fallback=omarchy-launch-shell_once pid=$launcher_pid"
    wait_main_shell 600 || true
fi
shell_pid="$(main_shell_pid 2>/dev/null || true)"
ev "launcher_path=stock_omarchy_launch_shell"
ev "shell_launcher=$shell_launcher main_shell_running=$(main_shell_pid >/dev/null 2>&1 && echo yes || echo no)"
main_shell_pid >/dev/null 2>&1 || fail_guest "omarchy_launch_shell_failed"

i=0
shell_ready=no
while [ "$i" -lt 900 ]; do
    main_shell_pid >/dev/null 2>&1 || break
    layers_now="$(as_desktop /usr/bin/hyprctl -j layers 2>/dev/null || true)"
    if printf '%s' "$layers_now" | grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-bar"' \
            && printf '%s' "$layers_now" | grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-background"'; then
        shell_ready=yes
        break
    fi
    sleep 0.2
    i=$((i + 1))
done
shell_pid="$(main_shell_pid 2>/dev/null || true)"
shell_alive=no
main_shell_pid >/dev/null 2>&1 && shell_alive=yes
ev "shell_pid=${shell_pid:-none} alive=$shell_alive wait_quarters=$i"
[ "$shell_alive" = yes ] || fail_guest "shell_not_running"
[ "$shell_ready" = yes ] || fail_guest "shell_layers_not_ready"

# Under TCG emulation the first Lua config load can exceed Hyprland's
# config-reload budget and leave the stock error overlay up even though the
# configuration is valid. Perform a bounded clean reload and record the
# resulting stock configerrors state before capturing the reference desktop.
reload_attempts=0
config_errors="$(as_desktop /usr/bin/hyprctl configerrors 2>/dev/null | tr -d '\n' || true)"
while [ -n "$config_errors" ] && [ "$reload_attempts" -lt 3 ]; do
    reload_attempts=$((reload_attempts + 1))
    as_desktop /usr/bin/hyprctl reload >/dev/null 2>&1 || true
    sleep 4
    config_errors="$(as_desktop /usr/bin/hyprctl configerrors 2>/dev/null | tr -d '\n' || true)"
done
ev "config_reload_attempts=$reload_attempts config_errors=${config_errors:-none}"

if command -v foot >/dev/null 2>&1; then
    as_desktop /usr/bin/foot --app-id=oracle-foot --title=oracle-foot \
        -e /bin/sh -c 'while :; do sleep 30; done' > "$EVIDENCE/foot.log" 2>&1 &
    foot_pid=$!
    i=0
    mapped=no
    while [ "$i" -lt 40 ]; do
        kill -0 "$foot_pid" 2>/dev/null || break
        if as_desktop /usr/bin/hyprctl clients 2>/dev/null | grep -q 'oracle-foot'; then mapped=yes; break; fi
        sleep 0.5
        i=$((i + 1))
    done
    ev "foot_pid=$foot_pid mapped=$mapped"
fi

# Let stock startup notifications, wallpaper decode and shell plugins settle
# before capturing the complete reference desktop state.
sleep 5
as_desktop /usr/bin/hyprctl -j layers > "$EVIDENCE/layers.json" 2>"$EVIDENCE/layers.err" || true
as_desktop /usr/bin/hyprctl -j monitors > "$EVIDENCE/monitors.json" 2>/dev/null || true
as_desktop /usr/bin/hyprctl -j workspaces > "$EVIDENCE/workspaces.json" 2>/dev/null || true
as_desktop /usr/bin/hyprctl -j clients > "$EVIDENCE/clients.json" 2>/dev/null || true
as_desktop /usr/bin/hyprctl -j activewindow > "$EVIDENCE/activewindow.json" 2>/dev/null || true
as_desktop /usr/bin/hyprctl binds > "$EVIDENCE/binds.txt" 2>/dev/null || true
as_desktop /usr/sbin/wayland-info > "$EVIDENCE/protocols.txt" 2>/dev/null || true
ev "layer_namespaces=$(grep -oE '"namespace"[[:space:]]*:[[:space:]]*"[^"]*"' "$EVIDENCE/layers.json" 2>/dev/null | sed 's/.*"\([^"]*\)"$/\1/' | tr '\n' ',' | sed 's/,$//')"
ev "hyprctl_layers=$([ -s "$EVIDENCE/layers.json" ] && echo ok || echo unavailable)"
ev "workspace_count=$(as_desktop /usr/sbin/jq -r 'length' "$EVIDENCE/workspaces.json" 2>/dev/null || echo unavailable) client_count=$(as_desktop /usr/sbin/jq -r 'length' "$EVIDENCE/clients.json" 2>/dev/null || echo unavailable) protocol_count=$(grep -c '^interface:' "$EVIDENCE/protocols.txt" 2>/dev/null || echo 0) bind_count=$(grep -c '^bind' "$EVIDENCE/binds.txt" 2>/dev/null || echo 0)"

if [ -n "${WAYLAND_DISPLAY:-}" ] && command -v grim >/dev/null 2>&1; then
    if as_desktop /usr/bin/grim "$EVIDENCE/frame.png" > "$EVIDENCE/grim.log" 2>&1; then
        ev "frame_capture=ok bytes=$(stat -c %s "$EVIDENCE/frame.png" 2>/dev/null || echo 0) sha256=$(sha256sum "$EVIDENCE/frame.png" 2>/dev/null | awk '{print $1}')"
    else
        ev "frame_capture=failed reason=$(head -n1 "$EVIDENCE/grim.log" 2>/dev/null | tr '\n' ' ' | head -c 160)"
    fi
fi
ev "result=RAN"
ev "backend=qemu-tcg-virtio-gpu-llvmpipe-oracle"
ev "viewer=qemu-vnc-localhost"

trap cleanup EXIT TERM INT
while kill -0 "$hypr_pid" 2>/dev/null; do
    sleep 5
done
ev "result=EXITED reason=hyprland_terminated"
exit 1
