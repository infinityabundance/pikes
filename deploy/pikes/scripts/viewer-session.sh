#!/bin/sh
# Pikes desktop session. Executed by the cage viewer host as its sole
# fullscreen client inside the disposable guest. Owns the Pikes authority
# process, the external compatibility adapters, the unmodified pinned Omarchy
# Quickshell shell and an initial terminal.
#
# Session layout matches a Hyprland session inside a parent compositor:
#   XDG_RUNTIME_DIR          = /run/user/1000 (private tmpfs user runtime dir)
#   parent viewer socket     = $XDG_RUNTIME_DIR/wayland-0 (cage)
#   Pikes Wayland socket     = $XDG_RUNTIME_DIR/wayland-1 (first free name)
#   Pikes runtime files      = $XDG_RUNTIME_DIR (ready, ctl.sock, input.sock)
#   Hyprland IPC sockets     = $XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/
#   PIKES_RUNTIME_DIR        = $XDG_RUNTIME_DIR (native Pikes CLI discovery)
# All desktop processes share the session environment derived from the
# authority; no /tmp session runtime directory is used.
set -u

EVIDENCE="${PIKES_EVIDENCE:-/mnt/evidence}"
RUNTIME="${XDG_RUNTIME_DIR:-}"
HOME_DIR="${HOME:-/mnt/state/home}"
say() { printf 'PIKES-DESKTOP: %s\n' "$*"; }
ev() {
    printf '%s\n' "$*" >> "$EVIDENCE/observation.txt" 2>/dev/null || true
    say "$*"
}
die() {
    printf 'PIKES-DESKTOP: FAIL: %s\n' "$*" >&2
    ev "result=FAIL reason=$*"
    exit 1
}

[ -n "$RUNTIME" ] || die "missing_xdg_runtime_dir"
case "$RUNTIME" in
    /*) ;;
    *) die "invalid_xdg_runtime_dir" ;;
esac
[ -d "$RUNTIME" ] || die "xdg_runtime_dir_missing"
[ -O "$RUNTIME" ] || die "xdg_runtime_dir_not_owned"
[ "$(stat -c '%a' "$RUNTIME" 2>/dev/null)" = "700" ] || die "xdg_runtime_dir_not_private"

export XDG_RUNTIME_DIR="$RUNTIME"
export HOME="$HOME_DIR"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_STATE_HOME="$HOME/.local/state"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_CACHE_HOME="$HOME/.cache"
export TMPDIR="$HOME/tmp"
export XDG_DATA_DIRS=/usr/local/share:/usr/share
export OMARCHY_PATH=/usr/share/omarchy
export PATH="$HOME/.local/bin:/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PIKES_RUNTIME_DIR="$RUNTIME"
export XDG_SESSION_TYPE=wayland
export XDG_CURRENT_DESKTOP=Hyprland
export XDG_SESSION_DESKTOP=Hyprland
export QT_QPA_PLATFORM=wayland
export QT_QUICK_BACKEND=software
export QT_LOGGING_RULES="*.debug=false"
export NO_AT_BRIDGE=1
export LANG=C.UTF-8 LC_ALL=C.UTF-8 TERM=xterm-256color
export DBUS_SESSION_BUS_ADDRESS="unix:path=$RUNTIME/bus"
export PIPEWIRE_RUNTIME_DIR="$RUNTIME"
export PULSE_SERVER="unix:$RUNTIME/pulse/native"
mkdir -p "$TMPDIR" "$HOME/.config/hypr" "$XDG_STATE_HOME/omarchy/current/theme" \
    "$XDG_CACHE_HOME" "$XDG_DATA_HOME" 2>/dev/null || true

socket_exists() {
    case "$1" in
        /*) [ -S "$1" ] ;;
        *) [ -S "$RUNTIME/$1" ] ;;
    esac
}

# Parent viewer display: provided by cage for its child application, or the
# unique existing Wayland socket in the private runtime directory.
parent_display="${WAYLAND_DISPLAY:-}"
if [ -z "$parent_display" ] || ! socket_exists "$parent_display"; then
    parent_display=""
    for s in "$RUNTIME"/wayland-*; do
        case "$s" in *.lock) continue ;; esac
        [ -S "$s" ] || continue
        if [ -n "$parent_display" ]; then
            die "ambiguous_parent_wayland_sockets"
        fi
        parent_display="${s##*/}"
    done
fi
[ -n "$parent_display" ] || die "parent_wayland_socket_missing"
parent_name="${parent_display##*/}"
ev "parent_viewer_display=$parent_display"

# Pikes server socket: first free wayland-N distinct from the parent viewer.
pikes_socket=""
n=0
while [ "$n" -lt 32 ]; do
    candidate="wayland-$n"
    if [ "$candidate" != "$parent_name" ] && \
            [ ! -e "$RUNTIME/$candidate" ] && [ ! -e "$RUNTIME/$candidate.lock" ]; then
        pikes_socket="$candidate"
        break
    fi
    n=$((n + 1))
done
[ -n "$pikes_socket" ] || die "no_free_pikes_wayland_socket"
ev "pikes_socket=$pikes_socket"

# Session services: real D-Bus session bus, PipeWire/WirePlumber/PulseAudio
# compatibility and (after the app-facing display is ready) GTK portals.
dbus-daemon --session --nofork --nopidfile \
    --address="$DBUS_SESSION_BUS_ADDRESS" > "$EVIDENCE/dbus-session.log" 2>&1 &
dbus_pid=$!
i=0
while [ "$i" -lt 300 ]; do
    [ -S "$RUNTIME/bus" ] && break
    kill -0 "$dbus_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
[ -S "$RUNTIME/bus" ] || die "session_bus_not_ready"
ev "session_bus=ready pid=$dbus_pid address=$DBUS_SESSION_BUS_ADDRESS wait_tenths=$i"

# The authority inherits the parent viewer display for its replaceable nested
# presentation worker; the authority itself serves $pikes_socket to clients.
env XDG_RUNTIME_DIR="$RUNTIME" WAYLAND_DISPLAY="$parent_display" \
    DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
    PIPEWIRE_RUNTIME_DIR="$PIPEWIRE_RUNTIME_DIR" PULSE_SERVER="$PULSE_SERVER" \
    /usr/bin/pikes session --runtime-dir "$RUNTIME" --socket "$pikes_socket" \
    --session-bus-address "$DBUS_SESSION_BUS_ADDRESS" \
    --worker-stall-ms "${PIKES_WORKER_STALL_MS:-8000}" \
    --presenter nested --output-size 1280x720 --wm \
    --theme /usr/share/omarchy/themes/tokyo-night/colors.toml \
    --trusted-data-control /usr/bin/wl-copy \
    --trusted-data-control /usr/bin/wl-paste \
    --trusted-input-source /usr/bin/pikes \
    --trusted-locker /usr/bin/pikes \
    --input-source > "$EVIDENCE/pikes-session.log" 2>&1 &
pikes_pid=$!
ev "pikes_session_pid=$pikes_pid presenter=nested output=1280x720 runtime_dir=$RUNTIME socket=$pikes_socket"

i=0
while [ "$i" -lt 600 ]; do
    [ -S "$RUNTIME/$pikes_socket" ] && [ -S "$RUNTIME/ctl.sock" ] && break
    kill -0 "$pikes_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
[ -S "$RUNTIME/$pikes_socket" ] && [ -S "$RUNTIME/ctl.sock" ] \
    || die "pikes_session_not_ready"
ev "pikes_session_ready=yes wait_tenths=$i wayland_socket=$RUNTIME/$pikes_socket"

hypr_sig=pikes-desktop
export WAYLAND_DISPLAY="$pikes_socket"
export HYPRLAND_INSTANCE_SIGNATURE="$hypr_sig"

env XDG_RUNTIME_DIR="$RUNTIME" HYPRLAND_INSTANCE_SIGNATURE="$hypr_sig" \
    PIKES_RUNTIME_DIR="$RUNTIME" \
    /usr/bin/pikes-compat-hypr --runtime-dir "$RUNTIME" --signature "$hypr_sig" \
    --interval-ms 20 --log "$EVIDENCE/hypr-adapter.log" \
    > "$EVIDENCE/hypr-adapter.out" 2>&1 &
hypr_pid=$!
hypr_dir="$RUNTIME/hypr/$hypr_sig"
i=0
identity=""
while [ "$i" -lt 300 ]; do
    if [ -S "$hypr_dir/.socket.sock" ] && [ -S "$hypr_dir/.socket2.sock" ]; then
        st="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null || true)"
        identity="$(printf '%s\n' "$st" | awk -F= '$1 == "session_identity_signature" { print $2; exit }')"
        [ "$identity" = "$hypr_sig" ] && break
    fi
    kill -0 "$hypr_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
ev "hypr_adapter_pid=$hypr_pid sockets=$([ -S "$hypr_dir/.socket.sock" ] && [ -S "$hypr_dir/.socket2.sock" ] && echo ready || echo missing) dir=$hypr_dir signature=$hypr_sig identity=${identity:-none}"

if [ -x /usr/bin/pikes-compat-lua ] && [ -x /usr/bin/lua ] && \
        [ -f "$HOME/.config/hypr/hyprland.lua" ]; then
    env XDG_RUNTIME_DIR="$RUNTIME" WAYLAND_DISPLAY="$WAYLAND_DISPLAY" \
        HYPRLAND_INSTANCE_SIGNATURE="$hypr_sig" PIKES_RUNTIME_DIR="$RUNTIME" \
        /usr/bin/pikes-compat-lua --runtime-dir "$RUNTIME" \
        --config "$HOME/.config/hypr/hyprland.lua" --home "$HOME" \
        --omarchy-path /usr/share/omarchy --lua /usr/bin/lua \
        --log "$EVIDENCE/lua-adapter.log" --lua-timeout-ms 20000 \
        --config-mode trusted \
        > "$EVIDENCE/lua-adapter.out" 2>&1 &
    lua_pid=$!
    i=0
    while [ "$i" -lt 600 ]; do
        st="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null || true)"
        if printf '%s\n' "$st" | grep -q '^bindings_installed=1' && \
                printf '%s\n' "$st" | grep -q '^bindings_mode=configured'; then
            break
        fi
        kill -0 "$lua_pid" 2>/dev/null || break
        sleep 0.1
        i=$((i + 1))
    done
    st="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null || true)"
    ev "lua_adapter_pid=$lua_pid wait_tenths=$i configured=$(printf '%s\n' "$st" | grep -q '^bindings_mode=configured' && echo yes || echo no)"
else
    ev "lua_adapter=missing"
fi

# Wait for the Lua startup event callbacks to finish before starting the
# remaining services, avoiding callback-timeout CPU contention on TCG.
i=0
startup_callbacks=0
while [ "$i" -lt 100 ]; do
    startup_callbacks="$(grep -c 'event callback_done .* event=hypr.*\.start' "$EVIDENCE/lua-adapter.log" 2>/dev/null || true)"
    [ "${startup_callbacks:-0}" -ge 3 ] && break
    grep -q 'event runtime_ended' "$EVIDENCE/lua-adapter.log" 2>/dev/null && break
    sleep 0.1
    i=$((i + 1))
done
ev "lua_startup_callbacks=$startup_callbacks wait_tenths=$i runtime_ended=$(grep -q 'event runtime_ended' "$EVIDENCE/lua-adapter.log" 2>/dev/null && echo yes || echo no)"

# PipeWire/WirePlumber/PulseAudio compatibility and portals.
pipewire > "$EVIDENCE/pipewire.log" 2>&1 &
pipewire_pid=$!
i=0
while [ "$i" -lt 300 ]; do
    [ -S "$RUNTIME/pipewire-0" ] && break
    kill -0 "$pipewire_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
ev "pipewire_pid=$pipewire_pid socket=$([ -S "$RUNTIME/pipewire-0" ] && echo ready || echo missing) wait_tenths=$i"
wireplumber > "$EVIDENCE/wireplumber.log" 2>&1 &
wireplumber_pid=$!
pipewire-pulse > "$EVIDENCE/pipewire-pulse.log" 2>&1 &
pipewire_pulse_pid=$!
i=0
while [ "$i" -lt 300 ]; do
    [ -S "$RUNTIME/pulse/native" ] && break
    kill -0 "$pipewire_pulse_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
ev "wireplumber_pid=$wireplumber_pid pipewire_pulse_pid=$pipewire_pulse_pid pulse_socket=$([ -S "$RUNTIME/pulse/native" ] && echo ready || echo missing) wait_tenths=$i"

# Export the session environment to D-Bus activation (no systemd user manager).
if command -v dbus-update-activation-environment >/dev/null 2>&1; then
    dbus-update-activation-environment --all > "$EVIDENCE/dbus-activation-env.log" 2>&1 || true
fi
if [ -x /usr/lib/xdg-desktop-portal-gtk ]; then
    /usr/lib/xdg-desktop-portal-gtk > "$EVIDENCE/portal-gtk.log" 2>&1 &
    portal_gtk_pid=$!
    ev "portal_gtk_pid=$portal_gtk_pid"
fi
if [ -x /usr/lib/xdg-desktop-portal ]; then
    /usr/lib/xdg-desktop-portal > "$EVIDENCE/portal.log" 2>&1 &
    portal_pid=$!
    ev "portal_pid=$portal_pid"
fi

/usr/bin/quickshell -n -p /usr/share/omarchy/shell \
    > "$EVIDENCE/quickshell.out" 2> "$EVIDENCE/quickshell.err" &
qs_pid=$!
i=0
stable=0
st=""
while [ "$i" -lt 600 ]; do
    kill -0 "$qs_pid" 2>/dev/null || break
    st="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null || true)"
    lc="$(printf '%s\n' "$st" | awk -F= '$1 == "layer_count" { print $2; exit }')"
    lm="$(printf '%s\n' "$st" | awk -F= '$1 == "layer_mapped" { print $2; exit }')"
    gs="$(printf '%s\n' "$st" | awk -F= '$1 == "global_shortcuts" { print $2; exit }')"
    case "${lc:-}" in
        ''|*[!0-9]*) stable=0 ;;
        *)
            if [ "$lc" -ge 4 ] && [ "${lm:-0}" -ge 4 ] && [ "${lm:-0}" -le "$lc" ] && [ "${gs:-}" = "46" ]; then
                stable=$((stable + 1))
                [ "$stable" -ge 3 ] && break
            else
                stable=0
            fi
            ;;
    esac
    sleep 0.2
    i=$((i + 1))
done
ev "shell_pid=$qs_pid alive=$(kill -0 "$qs_pid" 2>/dev/null && echo yes || echo no) wait_quarters=$i"
ev "pikes_status_layer_count=$(printf '%s\n' "$st" | awk -F= '$1 == "layer_count" { print $2; exit }') layer_mapped=$(printf '%s\n' "$st" | awk -F= '$1 == "layer_mapped" { print $2; exit }') global_shortcuts=$(printf '%s\n' "$st" | awk -F= '$1 == "global_shortcuts" { print $2; exit }')"
printf '%s\n' "$st" > "$EVIDENCE/pikes-status.txt"
/usr/bin/pikes ctl --runtime-dir "$RUNTIME" omarchy-state > "$EVIDENCE/omarchy-state.txt" 2>/dev/null || true

if command -v grim >/dev/null 2>&1; then
    if env XDG_RUNTIME_DIR="$RUNTIME" WAYLAND_DISPLAY="$parent_display" \
            /usr/bin/grim "$EVIDENCE/desktop-shell.png" >/dev/null 2>&1; then
        ev "desktop_capture_shell=ok bytes=$(stat -c %s "$EVIDENCE/desktop-shell.png" 2>/dev/null || echo 0) sha256=$(sha256sum "$EVIDENCE/desktop-shell.png" 2>/dev/null | awk '{print $1}')"
    else
        ev "desktop_capture_shell=failed"
    fi
fi

# Start one normal Omarchy terminal; users launch further stock applications
# from the Omarchy menu and shortcuts with the VNC keyboard/mouse.
/usr/bin/foot --app-id=pikes-desktop-terminal --title=Omarchy \
    -e /bin/sh -c 'printf "Omarchy powered by Pikes\n"; exec /bin/bash -l' \
    > "$EVIDENCE/foot.log" 2>&1 &
foot_pid=$!
i=0
while [ "$i" -lt 300 ]; do
    kill -0 "$foot_pid" 2>/dev/null || break
    st2="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null || true)"
    if printf '%s\n' "$st2" | grep -q '^wm_windows=1$'; then break; fi
    sleep 0.1
    i=$((i + 1))
done
ev "terminal_pid=$foot_pid mapped=$([ "$(printf '%s\n' "${st2:-}" | awk -F= '$1 == "wm_windows" { print $2; exit }')" = "1" ] && echo yes || echo no) wait_tenths=$i"
ev "native_cli=pikes present=$(command -v pikes >/dev/null 2>&1 && echo yes || echo no) runtime_dir=$RUNTIME ctl_socket=$RUNTIME/ctl.sock"
if command -v busctl >/dev/null 2>&1; then
    busctl --user --no-pager list > "$EVIDENCE/session-bus-services.txt" 2>&1 || true
    ev "session_bus_services=$(grep -c 'org.freedesktop' "$EVIDENCE/session-bus-services.txt" 2>/dev/null || true) notifications=$(grep -q 'org.omarchy.Notifications\|org.freedesktop.Notifications' "$EVIDENCE/session-bus-services.txt" 2>/dev/null && echo present || echo not-listed)"
fi
if command -v wpctl >/dev/null 2>&1; then
    wpctl status > "$EVIDENCE/wireplumber-status.txt" 2>&1 || true
    ev "wireplumber_status=$(head -n1 "$EVIDENCE/wireplumber-status.txt" 2>/dev/null || echo unavailable)"
fi
if command -v pactl >/dev/null 2>&1; then
    pactl info > "$EVIDENCE/pulse-info.txt" 2>&1 || true
    ev "pulse_info=$(head -n1 "$EVIDENCE/pulse-info.txt" 2>/dev/null || echo unavailable)"
fi
if command -v grim >/dev/null 2>&1; then
    if env XDG_RUNTIME_DIR="$RUNTIME" WAYLAND_DISPLAY="$parent_display" \
            /usr/bin/grim "$EVIDENCE/desktop.png" >/dev/null 2>&1; then
        ev "desktop_capture=ok bytes=$(stat -c %s "$EVIDENCE/desktop.png" 2>/dev/null || echo 0) sha256=$(sha256sum "$EVIDENCE/desktop.png" 2>/dev/null | awk '{print $1}')"
    else
        ev "desktop_capture=failed"
    fi
fi
# Bounded guest activity sampler: top CPU processes, load and the authority
# presentation/input counters every few seconds, appended to the evidence
# volume for latency and idle-wakeup diagnosis.
(
    while kill -0 "$pikes_pid" 2>/dev/null; do
        {
            printf 'sample_at=%s load=%s\n' "$(date +%s)" "$(cat /proc/loadavg 2>/dev/null)"
            ps -eo pid,pcpu,pmem,etime,comm --sort=-pcpu 2>/dev/null | head -n 10 | sed 's/^/proc: /'
            /usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null \
                | awk -F= '$1 ~ /^(commits|epoch|worker_pid|restarts|worker_restarts|presenter_failures|presentation_accepted|presentation_parent_acknowledged|worker_damage_recomposes|worker_full_recomposes|worker_output_write_bytes|input_source_events|input_source_rejected|input_source_disconnects|input_source_epoch_fenced|keymap_installs|active_connections|layer_count|wm_windows)$/ { print "status: " $0 }'
        } >> "$EVIDENCE/activity.log" 2>/dev/null || true
        sleep 5
    done
) &
: > "$EVIDENCE/session-ready" 2>/dev/null || true
(
    sleep 15
    if env XDG_RUNTIME_DIR="$RUNTIME" WAYLAND_DISPLAY="$parent_display" \
            /usr/bin/grim "$EVIDENCE/desktop-settled.png" >/dev/null 2>&1; then
        printf 'desktop_capture_settled=ok bytes=%s sha256=%s\n' \
            "$(stat -c %s "$EVIDENCE/desktop-settled.png" 2>/dev/null || echo 0)" \
            "$(sha256sum "$EVIDENCE/desktop-settled.png" 2>/dev/null | awk '{print $1}')" \
            >> "$EVIDENCE/observation.txt" 2>/dev/null || true
    fi
    st="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" omarchy-state 2>/dev/null || true)"
    printf '%s\n' "$st" > "$EVIDENCE/omarchy-state-settled.txt" 2>/dev/null || true
) &
ev "result=RAN"

# Keep the viewer session alive until the Pikes authority exits.
cleanup() {
    kill "$foot_pid" "$qs_pid" "${lua_pid:-}" "$hypr_pid" "$pikes_pid" \
        "${portal_pid:-}" "${portal_gtk_pid:-}" \
        "${pipewire_pulse_pid:-}" "${wireplumber_pid:-}" "${pipewire_pid:-}" \
        "${dbus_pid:-}" 2>/dev/null || true
}
trap cleanup EXIT TERM INT
while kill -0 "$pikes_pid" 2>/dev/null; do
    sleep 5
done
ev "result=EXITED reason=pikes_session_terminated"
exit 1
