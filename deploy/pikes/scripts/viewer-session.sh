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

quickshell_pids() {
    for p in /proc/[0-9]*; do
        [ -e "$p/exe" ] || continue
        [ "$(readlink "$p/exe" 2>/dev/null || true)" = "/usr/bin/quickshell" ] || continue
        printf '%s\n' "${p#/proc/}"
    done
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

quickshell_running() {
    [ -n "$(quickshell_pids)" ]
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

# Persisted theme selection: use the user's current theme colors when present;
# fall back to the stock Tokyo Night template only when none is persisted.
theme_state="$XDG_STATE_HOME/omarchy/current"
theme_colors="$theme_state/theme/colors.toml"
theme_source=persisted
if [ ! -f "$theme_colors" ]; then
    theme_colors=/usr/share/omarchy/themes/tokyo-night/colors.toml
    theme_source=stock_fallback
fi
[ -f "$theme_colors" ] || die "theme_colors_missing"
theme_name="$(head -n1 "$theme_state/theme.name" 2>/dev/null || true)"
if [ -z "$theme_name" ]; then
    if [ "$theme_source" = stock_fallback ]; then
        theme_name=tokyo-night
    else
        theme_name=unknown
    fi
fi
theme_sha="$(sha256sum "$theme_colors" 2>/dev/null | awk '{print $1}')"
ev "theme_colors=$theme_colors theme_name=$theme_name theme_source=$theme_source theme_sha256=${theme_sha:-none}"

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
# Quickshell is an allowlisted trusted locker; lock admission on the ordinary
# Wayland socket also requires the peer to be in the marked locker-launcher
# session-exec process group created by the stock omarchy-launch-shell launch.
env XDG_RUNTIME_DIR="$RUNTIME" WAYLAND_DISPLAY="$parent_display" \
    DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
    PIPEWIRE_RUNTIME_DIR="$PIPEWIRE_RUNTIME_DIR" PULSE_SERVER="$PULSE_SERVER" \
    /usr/bin/pikes session --runtime-dir "$RUNTIME" --socket "$pikes_socket" \
    --session-bus-address "$DBUS_SESSION_BUS_ADDRESS" \
    --worker-stall-ms "${PIKES_WORKER_STALL_MS:-8000}" \
    --presenter nested --output-size 1280x720 --wm \
    --theme "$theme_colors" \
    --trusted-data-control /usr/bin/wl-copy \
    --trusted-data-control /usr/bin/wl-paste \
    --trusted-input-source /usr/bin/pikes \
    --trusted-locker /usr/bin/pikes \
    --trusted-locker /usr/bin/quickshell \
    --input-source > "$EVIDENCE/pikes-session.log" 2>&1 &
pikes_pid=$!
ev "pikes_session_pid=$pikes_pid presenter=nested output=1280x720 runtime_dir=$RUNTIME socket=$pikes_socket trusted_lockers=/usr/bin/pikes,/usr/bin/quickshell"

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
hypr_sockets=no
hypr_alive=no
if [ -S "$hypr_dir/.socket.sock" ] && [ -S "$hypr_dir/.socket2.sock" ]; then
    hypr_sockets=yes
fi
if kill -0 "$hypr_pid" 2>/dev/null; then
    hypr_alive=yes
fi
ev "hypr_adapter_pid=$hypr_pid sockets=$hypr_sockets alive=$hypr_alive dir=$hypr_dir signature=$hypr_sig identity=${identity:-none}"
if [ "$hypr_sockets" != yes ] || [ "$hypr_alive" != yes ] || [ "$identity" != "$hypr_sig" ]; then
    die "hypr_adapter_not_ready"
fi

[ -x /usr/bin/pikes-compat-lua ] || die "lua_adapter_missing"
[ -x /usr/bin/lua ] || die "lua_runtime_missing"
[ -f "$HOME/.config/hypr/hyprland.lua" ] || die "lua_config_missing"
env XDG_RUNTIME_DIR="$RUNTIME" WAYLAND_DISPLAY="$WAYLAND_DISPLAY" \
    HYPRLAND_INSTANCE_SIGNATURE="$hypr_sig" PIKES_RUNTIME_DIR="$RUNTIME" \
    /usr/bin/pikes-compat-lua --runtime-dir "$RUNTIME" \
    --config "$HOME/.config/hypr/hyprland.lua" --home "$HOME" \
    --omarchy-path /usr/share/omarchy --lua /usr/bin/lua \
    --log "$EVIDENCE/lua-adapter.log" --lua-timeout-ms 20000 \
    --callback-timeout-ms 8000 --config-mode trusted \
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
lua_configured=no
if printf '%s\n' "$st" | grep -q '^bindings_installed=1' && \
        printf '%s\n' "$st" | grep -q '^bindings_mode=configured'; then
    lua_configured=yes
fi
ev "lua_adapter_pid=$lua_pid wait_tenths=$i configured=$lua_configured"
[ "$lua_configured" = yes ] || die "lua_adapter_not_configured"
kill -0 "$lua_pid" 2>/dev/null || die "lua_adapter_exited"

# Wait for the adapter's explicit positive startup completion marker. The
# adapter logs it once after the initial monitor.added/hyprland.start event
# queue drains (including the zero-callback case); runtime_ended is fatal.
i=0
startup_line=""
runtime_ended=no
while [ "$i" -lt 600 ]; do
    startup_line="$(grep -m1 'event startup_complete ' "$EVIDENCE/lua-adapter.log" 2>/dev/null || true)"
    [ -n "$startup_line" ] && break
    if grep -q 'event runtime_ended' "$EVIDENCE/lua-adapter.log" 2>/dev/null; then
        runtime_ended=yes
        break
    fi
    kill -0 "$lua_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
startup_callbacks="$(grep -c 'event callback_done .* event=hypr.*\.start' "$EVIDENCE/lua-adapter.log" 2>/dev/null || true)"
ev "lua_startup_callbacks=${startup_callbacks:-0} wait_tenths=$i runtime_ended=$runtime_ended"
if [ -n "$startup_line" ]; then
    ev "lua_startup_complete=yes line=$startup_line"
else
    ev "lua_startup_complete=no wait_tenths=$i runtime_ended=$runtime_ended"
    if [ "$runtime_ended" = yes ]; then
        die "lua_runtime_ended"
    fi
    die "lua_startup_timeout"
fi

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

# The stock Omarchy autostart launches the unmodified shell through
# omarchy-launch-shell via the Lua adapter's marked locker-launcher session
# role; never start a duplicate Quickshell here. If autostart did not launch
# it, dispatch the same stock launcher through the marked session-exec role.
shell_launcher=autostart_omarchy_launch_shell
if ! wait_main_shell 1200; then
    role_state="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null \
        | awk -F= '$1 == "session_locker_group" { print $2; exit }')"
    if [ -z "${role_state:-}" ] || [ "$role_state" = "-" ]; then
        shell_launcher=fallback_session_exec
        launcher_hex="$(printf '%s' omarchy-launch-shell | od -An -tx1 | tr -d ' \n')"
        fallback_reply="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" \
            session-exec "$launcher_hex" role locker-launcher 2>/dev/null || true)"
        ev "shell_launcher_fallback=session-exec reply=${fallback_reply:-none}"
        wait_main_shell 600 || true
    fi
fi
ev "shell_launcher=$shell_launcher main_shell_running=$(main_shell_pid >/dev/null 2>&1 && echo yes || echo no)"
main_shell_pid >/dev/null 2>&1 || die "omarchy_launch_shell_failed"

i=0
stable=0
st=""
while [ "$i" -lt 600 ]; do
    main_shell_pid >/dev/null 2>&1 || break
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
shell_pid="$(main_shell_pid 2>/dev/null || true)"
shell_alive=no
main_shell_pid >/dev/null 2>&1 && shell_alive=yes
ev "shell_pid=${shell_pid:-none} alive=$shell_alive wait_quarters=$i stable=$stable"
ev "pikes_status_layer_count=$(printf '%s\n' "$st" | awk -F= '$1 == "layer_count" { print $2; exit }') layer_mapped=$(printf '%s\n' "$st" | awk -F= '$1 == "layer_mapped" { print $2; exit }') global_shortcuts=$(printf '%s\n' "$st" | awk -F= '$1 == "global_shortcuts" { print $2; exit }')"
printf '%s\n' "$st" > "$EVIDENCE/pikes-status.txt"
/usr/bin/pikes ctl --runtime-dir "$RUNTIME" omarchy-state > "$EVIDENCE/omarchy-state.txt" 2>/dev/null || true
[ "$shell_alive" = yes ] || die "shell_not_running"
lc="$(printf '%s\n' "$st" | awk -F= '$1 == "layer_count" { print $2; exit }')"
lm="$(printf '%s\n' "$st" | awk -F= '$1 == "layer_mapped" { print $2; exit }')"
gs="$(printf '%s\n' "$st" | awk -F= '$1 == "global_shortcuts" { print $2; exit }')"
case "${lc:-}" in ''|*[!0-9]*) die "shell_layers_not_ready" ;; esac
if [ "$lc" -lt 4 ] || [ "${lm:-0}" -lt 4 ] || [ "${lm:-0}" -gt "$lc" ]; then
    die "shell_layers_not_ready"
fi
[ "${gs:-}" = "46" ] || die "shell_global_shortcuts_not_ready"
[ "$stable" -ge 3 ] || die "shell_not_ready"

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
foot_mapped=no
st2=""
while [ "$i" -lt 300 ]; do
    kill -0 "$foot_pid" 2>/dev/null || break
    st2="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null || true)"
    wmw="$(printf '%s\n' "$st2" | awk -F= '$1 == "wm_windows" { print $2; exit }')"
    case "${wmw:-}" in
        ''|*[!0-9]*) ;;
        *)
            if [ "$wmw" -ge 1 ]; then
                foot_mapped=yes
                break
            fi
            ;;
    esac
    sleep 0.1
    i=$((i + 1))
done
ev "terminal_pid=$foot_pid mapped=$foot_mapped wait_tenths=$i"
[ "$foot_mapped" = yes ] || die "terminal_not_mapped"
kill -0 "$foot_pid" 2>/dev/null || die "terminal_exited"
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

# Launch-environment probe through Pikes' own session-exec interface (the
# hyprctl compatibility dispatch path), exercised as a normal application
# launch. Evidence only: it never gates session readiness.
cat > /tmp/pikes-launch-env-probe.sh <<'EOF'
#!/bin/sh
out="${1:-}"
[ -n "$out" ] || exit 0
tmp="$out.tmp"
exec >/dev/null 2>&1
runtime="${XDG_RUNTIME_DIR:-}"
display="${WAYLAND_DISPLAY:-}"
if [ -n "$display" ]; then wayland_display=set; else wayland_display=missing; fi
case "$display" in
    /*) wayland_socket_path="$display" ;;
    ?*) wayland_socket_path="$runtime/$display" ;;
    *) wayland_socket_path="" ;;
esac
if [ -n "$wayland_socket_path" ] && [ -S "$wayland_socket_path" ]; then
    wayland_socket=yes
else
    wayland_socket=no
fi
if timeout 5 wayland-info >/dev/null 2>&1; then
    wayland_connect=ok
else
    wayland_connect=failed
fi
if [ -n "$runtime" ] && [ -d "$runtime" ] && [ -w "$runtime" ]; then
    xdg_runtime=present
else
    xdg_runtime=missing
fi
signature="${HYPRLAND_INSTANCE_SIGNATURE:-}"
if [ -n "$signature" ] && [ -n "$runtime" ] \
        && [ -S "$runtime/hypr/$signature/.socket.sock" ] \
        && [ -S "$runtime/hypr/$signature/.socket2.sock" ]; then
    hypr_sockets=present
else
    hypr_sockets=missing
fi
if [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_SOCKET:-}" ]; then
    legacy_display=absent
else
    legacy_display=present
fi
if timeout 5 busctl --user --no-pager list >/dev/null 2>&1; then
    dbus_connect=ok
else
    dbus_connect=failed
fi
if timeout 5 pactl info >/dev/null 2>&1; then
    pulse_connect=ok
else
    pulse_connect=failed
fi
if [ -n "$runtime" ] && [ -S "$runtime/pipewire-0" ] \
        && [ -S "$runtime/pulse/native" ]; then
    pipewire_sockets=present
else
    pipewire_sockets=missing
fi
{
    printf 'wayland_display=%s\n' "$wayland_display"
    printf 'wayland_socket=%s\n' "$wayland_socket"
    printf 'wayland_connect=%s\n' "$wayland_connect"
    printf 'xdg_runtime=%s\n' "$xdg_runtime"
    printf 'hypr_sockets=%s\n' "$hypr_sockets"
    printf 'legacy_display=%s\n' "$legacy_display"
    printf 'dbus_connect=%s\n' "$dbus_connect"
    printf 'pulse_connect=%s\n' "$pulse_connect"
    printf 'pipewire_sockets=%s\n' "$pipewire_sockets"
} > "$tmp" 2>/dev/null && mv "$tmp" "$out" 2>/dev/null
exit 0
EOF
chmod 755 /tmp/pikes-launch-env-probe.sh 2>/dev/null || true
launch_env_probe() {
    rm -f "$EVIDENCE/$1" 2>/dev/null || true
    env XDG_RUNTIME_DIR="$RUNTIME" HYPRLAND_INSTANCE_SIGNATURE="$hypr_sig" \
        HOME="$HOME" PATH="$PATH" \
        /usr/local/bin/hyprctl dispatch "hl.dsp.exec_cmd(\"/bin/sh /tmp/pikes-launch-env-probe.sh $EVIDENCE/$1\")" \
        >/dev/null 2>&1 || true
    i=0
    while [ "$i" -lt 80 ] && [ ! -s "$EVIDENCE/$1" ]; do sleep 0.1; i=$((i + 1)); done
}
launch_env_row() {
    sed -n "s/^$2=//p" "$EVIDENCE/$1" 2>/dev/null | head -n1
}
launch_env_probe launch-env.txt
if [ -s "$EVIDENCE/launch-env.txt" ]; then
    ev "launch_env_probe=ran"
else
    ev "launch_env_probe=timeout"
fi
v="$(launch_env_row launch-env.txt wayland_display)"; ev "launch_env_wayland_display=${v:-unknown}"
v="$(launch_env_row launch-env.txt wayland_socket)"; ev "launch_env_wayland_socket=${v:-unknown}"
v="$(launch_env_row launch-env.txt wayland_connect)"; ev "launch_env_wayland_connect=${v:-unknown}"
v="$(launch_env_row launch-env.txt xdg_runtime)"; ev "launch_env_xdg_runtime=${v:-unknown}"
v="$(launch_env_row launch-env.txt hypr_sockets)"; ev "launch_env_hypr_sockets=${v:-unknown}"
v="$(launch_env_row launch-env.txt legacy_display)"; ev "launch_env_legacy_display=${v:-unknown}"
v="$(launch_env_row launch-env.txt dbus_connect)"; ev "launch_env_dbus_connect=${v:-unknown}"
v="$(launch_env_row launch-env.txt pulse_connect)"; ev "launch_env_pulse_connect=${v:-unknown}"
v="$(launch_env_row launch-env.txt pipewire_sockets)"; ev "launch_env_pipewire_sockets=${v:-unknown}"
ev "launch_env_via=hyprctl_exec_cmd"

# Final fail-closed readiness audit before any readiness/result evidence.
kill -0 "$pikes_pid" 2>/dev/null || die "authority_exited"
kill -0 "$hypr_pid" 2>/dev/null || die "hypr_adapter_exited"
kill -0 "$lua_pid" 2>/dev/null || die "lua_adapter_exited"
kill -0 "$dbus_pid" 2>/dev/null || die "session_bus_exited"
[ -S "$RUNTIME/bus" ] || die "session_bus_socket_missing"
[ -S "$hypr_dir/.socket.sock" ] && [ -S "$hypr_dir/.socket2.sock" ] \
    || die "hypr_adapter_sockets_lost"
main_shell_pid >/dev/null 2>&1 || die "shell_exited"
kill -0 "$foot_pid" 2>/dev/null || die "terminal_exited"
st_final="$(/usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null || true)"
final_identity="$(printf '%s\n' "$st_final" | awk -F= '$1 == "session_identity_signature" { print $2; exit }')"
[ "$final_identity" = "$hypr_sig" ] || die "session_identity_lost"

# Bounded opt-in guest activity sampler: off by default. When enabled it
# samples instantaneous /proc/stat and per-process utime+stime deltas for the
# authority, worker, Quickshell and cage PIDs, caps samples/bytes, and runs off
# the input/presentation paths. Never use sampler activity as idle evidence.
sampler_enabled="${PIKES_DIAGNOSTIC_SAMPLER:-0}"
if [ "$sampler_enabled" = "1" ]; then
    ev "activity_sampler=enabled opt_in=PIKES_DIAGNOSTIC_SAMPLER=1 max_samples=120 max_bytes=262144 interval_s=5 cpu_source=proc_stat_delta"
    cage_pid=""
    for p in /proc/[0-9]*; do
        [ -e "$p/exe" ] || continue
        if [ "$(readlink "$p/exe" 2>/dev/null || true)" = "/usr/bin/cage" ]; then
            cage_pid="${p#/proc/}"
            break
        fi
    done
    (
        sdir="$RUNTIME/pikes-activity-sampler.$$"
        mkdir -p "$sdir" 2>/dev/null || exit 0
        : > "$sdir/ticks.old" 2>/dev/null || exit 0
        clk_tck="$(getconf CLK_TCK 2>/dev/null || echo 100)"
        samples=0
        logf="$EVIDENCE/activity.log"
        while kill -0 "$pikes_pid" 2>/dev/null && [ "$samples" -lt 120 ]; do
            size="$(wc -c < "$logf" 2>/dev/null || echo 0)"
            if [ "${size:-0}" -gt 262144 ]; then
                : > "$logf" 2>/dev/null || true
                printf 'sample_log_rotated=truncate at=%s\n' "$(date +%s)" >> "$logf" 2>/dev/null || true
            fi
            now="$(date +%s)"
            st_s="$(timeout 2 /usr/bin/pikes ctl --runtime-dir "$RUNTIME" status 2>/dev/null || true)"
            worker_pid_s="$(printf '%s\n' "$st_s" | awk -F= '$1 == "worker_pid" { print $2; exit }')"
            {
                printf 'pid\trole\n'
                case "${pikes_pid:-}" in ''|*[!0-9]*) ;; *) printf '%s\tpikes\n' "$pikes_pid" ;; esac
                case "${worker_pid_s:-}" in ''|0|*[!0-9]*) ;; *) printf '%s\tworker\n' "$worker_pid_s" ;; esac
                for qpid in $(quickshell_pids); do printf '%s\tquickshell\n' "$qpid"; done
                case "${cage_pid:-}" in ''|*[!0-9]*) ;; *) printf '%s\tcage\n' "$cage_pid" ;; esac
            } > "$sdir/pids" 2>/dev/null || true
            awk -v now_epoch="$now" -v clk="$clk_tck" -v old="$sdir/ticks.old" -v new="$sdir/ticks.new" '
                function read_cpu(    line, f, i, t, idle) {
                    while ((getline line < "/proc/stat") > 0) {
                        if (line ~ /^cpu /) {
                            split(line, f, " ");
                            t = 0;
                            for (i = 2; i <= 9; i++) t += f[i] + 0;
                            idle = f[5] + f[6];
                            return t " " idle;
                        }
                    }
                    return "";
                }
                BEGIN {
                    getline up < "/proc/uptime";
                    split(up, u, " ");
                    uptime = u[1] + 0;
                    split(read_cpu(), c, " ");
                    total = c[1] + 0;
                    idle = c[2] + 0;
                    prev_total = -1;
                    prev_idle = 0;
                    prev_uptime = 0;
                    while ((getline line < old) > 0) {
                        split(line, f, " ");
                        if (f[1] == "cpu") {
                            prev_total = f[2] + 0;
                            prev_idle = f[3] + 0;
                            prev_uptime = f[4] + 0;
                        } else if (f[1] != "") {
                            prev_ticks[f[1]] = f[2] + 0;
                        }
                    }
                    delta = prev_total >= 0 ? total - prev_total : 0;
                    didle = prev_total >= 0 ? idle - prev_idle : 0;
                    busy = delta > 0 ? (delta - didle) * 100.0 / delta : 0;
                    elapsed = prev_uptime > 0 ? uptime - prev_uptime : 0;
                    printf "sample_at=%s uptime=%.0f cpu_total_delta=%.0f cpu_busy_pct=%.1f elapsed=%.2f\n", now_epoch, uptime, delta, busy, elapsed;
                    printf "cpu %s %s %.2f\n", total, idle, uptime > new;
                }
                FNR == 1 && $1 == "pid" { next }
                {
                    pid = $1;
                    role = $2;
                    if (pid == "" || pid == "0") next;
                    stat = "/proc/" pid "/stat";
                    if ((getline sline < stat) <= 0) next;
                    close(stat);
                    sub(/^.*\) /, "", sline);
                    split(sline, sf, " ");
                    ticks = sf[12] + sf[13];
                    oldt = (pid in prev_ticks) ? prev_ticks[pid] : ticks;
                    dt = ticks - oldt;
                    pct = (elapsed > 0 && clk > 0) ? dt * 100.0 / clk / elapsed : 0;
                    printf "proc: pid=%s role=%s ticks_delta=%.0f pct=%.2f\n", pid, role, dt, pct;
                    printf "%s %s\n", pid, ticks > new;
                }
            ' "$sdir/pids" >> "$logf" 2>/dev/null || true
            mv "$sdir/ticks.new" "$sdir/ticks.old" 2>/dev/null || true
            printf '%s\n' "$st_s" | awk -F= '$1 ~ /^(commits|epoch|worker_pid|restarts|worker_restarts|presenter_failures|presentation_accepted|presentation_parent_acknowledged|worker_damage_recomposes|worker_full_recomposes|worker_output_write_bytes|input_source_events|input_source_rejected|input_source_disconnects|input_source_epoch_fenced|keymap_installs|active_connections|layer_count|wm_windows)$/ { print "status: " $0 }' >> "$logf" 2>/dev/null || true
            samples=$((samples + 1))
            sleep 5
        done
        rm -rf "$sdir" 2>/dev/null || true
    ) &
else
    ev "activity_sampler=disabled opt_in=PIKES_DIAGNOSTIC_SAMPLER=1"
fi

printf 'status=ready\n' > "$EVIDENCE/session-ready" 2>/dev/null || die "session_ready_write_failed"
ev "session_ready=yes status=ready theme_source=$theme_source theme_name=$theme_name shell_pid=${shell_pid:-none}"
ev "result=RAN"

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
    # Real unmodified stock consumer against the Pikes display: grim must capture
    # through the authority's zwlr_screencopy_manager_v1 (wl_shm Xrgb8888 path).
    if timeout 12 env XDG_RUNTIME_DIR="$RUNTIME" WAYLAND_DISPLAY="$pikes_socket" \
            /usr/bin/grim "$EVIDENCE/pikes-screencopy.png" >"$EVIDENCE/pikes-screencopy.log" 2>&1; then
        printf 'pikes_screencopy_grim=ok bytes=%s sha256=%s\n' \
            "$(stat -c %s "$EVIDENCE/pikes-screencopy.png" 2>/dev/null || echo 0)" \
            "$(sha256sum "$EVIDENCE/pikes-screencopy.png" 2>/dev/null | awk '{print $1}')" \
            >> "$EVIDENCE/observation.txt" 2>/dev/null || true
    else
        printf 'pikes_screencopy_grim=fail\n' >> "$EVIDENCE/observation.txt" 2>/dev/null || true
    fi
) &

# Keep the viewer session alive until the Pikes authority exits.
cleanup() {
    kill "$foot_pid" "${lua_pid:-}" "$hypr_pid" "$pikes_pid" \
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
