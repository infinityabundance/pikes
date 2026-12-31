#!/bin/sh
# Pikes desktop session. Executed by the cage viewer host as its sole
# fullscreen client inside the disposable guest. Owns the Pikes authority
# process, the external compatibility adapters, the unmodified pinned Omarchy
# Quickshell shell and an initial terminal. Pikes renders the desktop through
# its replaceable nested presentation worker into the cage surface; cage is an
# external viewer host only and is not a compositor dependency of Pikes.
set -u

VIEWER_RUNTIME=/tmp/viewer-run
PIKES_RUNTIME=/tmp/pikes-run
STATE_HOME="${HOME:-/mnt/state/home}"
EVIDENCE="${PIKES_EVIDENCE:-/mnt/evidence}"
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

mkdir -p "$PIKES_RUNTIME" "$EVIDENCE" 2>/dev/null || true
chmod 700 "$PIKES_RUNTIME" 2>/dev/null || true

i=0
while [ "$i" -lt 200 ]; do
    if [ -S "$VIEWER_RUNTIME/wayland-0" ]; then break; fi
    for w in "$VIEWER_RUNTIME"/wayland-*; do
        [ -S "$w" ] && break 2
    done
    sleep 0.1
    i=$((i + 1))
done
[ -S "$VIEWER_RUNTIME/wayland-0" ] || die "cage_viewer_wayland_socket_missing"

export XDG_RUNTIME_DIR="$VIEWER_RUNTIME"
export WAYLAND_DISPLAY="$VIEWER_RUNTIME/wayland-0"
export HOME="$STATE_HOME"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_STATE_HOME="$HOME/.local/state"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_CACHE_HOME="$HOME/.cache"
export TMPDIR="$HOME/tmp"
export XDG_DATA_DIRS=/usr/local/share:/usr/share
export OMARCHY_PATH=/usr/share/omarchy
export PATH="/tmp/bin:/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PIKES_RUNTIME_DIR="$PIKES_RUNTIME"
export XDG_SESSION_TYPE=wayland
export XDG_CURRENT_DESKTOP=Hyprland
export XDG_SESSION_DESKTOP=Hyprland
export QT_QPA_PLATFORM=wayland
export QT_QUICK_BACKEND=software
export QT_LOGGING_RULES="*.debug=false"
export NO_AT_BRIDGE=1
export LANG=C.UTF-8 LC_ALL=C.UTF-8 TERM=xterm-256color
mkdir -p "$TMPDIR" "$HOME/.config/hypr" "$XDG_STATE_HOME/omarchy/current/theme" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"

/usr/bin/pikes session --runtime-dir "$PIKES_RUNTIME" \
    --presenter nested --output-size 1280x720 --wm \
    --theme /usr/share/omarchy/themes/tokyo-night/colors.toml \
    --trusted-data-control /usr/bin/wl-copy \
    --trusted-data-control /usr/bin/wl-paste \
    --trusted-input-source /usr/bin/pikes \
    --trusted-locker /usr/bin/pikes \
    --input-source > "$EVIDENCE/pikes-session.log" 2>&1 &
pikes_pid=$!
ev "pikes_session_pid=$pikes_pid presenter=nested output=1280x720"

i=0
while [ "$i" -lt 150 ]; do
    [ -S "$PIKES_RUNTIME/wayland-0" ] && [ -S "$PIKES_RUNTIME/ctl.sock" ] && break
    kill -0 "$pikes_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
[ -S "$PIKES_RUNTIME/wayland-0" ] && [ -S "$PIKES_RUNTIME/ctl.sock" ] \
    || die "pikes_session_not_ready"
ev "pikes_session_ready=yes wait_tenths=$i"

hypr_sig=pikes-desktop
/usr/bin/pikes-compat-hypr --runtime-dir "$PIKES_RUNTIME" --signature "$hypr_sig" \
    --interval-ms 20 --log "$EVIDENCE/hypr-adapter.log" \
    > "$EVIDENCE/hypr-adapter.out" 2>&1 &
hypr_pid=$!
i=0
while [ "$i" -lt 100 ]; do
    [ -S "$PIKES_RUNTIME/hypr/$hypr_sig/.socket.sock" ] && \
        [ -S "$PIKES_RUNTIME/hypr/$hypr_sig/.socket2.sock" ] && break
    kill -0 "$hypr_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
ev "hypr_adapter_pid=$hypr_pid sockets=$([ -S "$PIKES_RUNTIME/hypr/$hypr_sig/.socket.sock" ] && echo ready || echo missing) signature=$hypr_sig"

if [ -x /usr/bin/pikes-compat-lua ] && [ -x /usr/bin/lua ] && \
        [ -f "$HOME/.config/hypr/hyprland.lua" ]; then
    XDG_RUNTIME_DIR="$PIKES_RUNTIME" \
    WAYLAND_DISPLAY="$PIKES_RUNTIME/wayland-0" \
    HYPRLAND_INSTANCE_SIGNATURE="$hypr_sig" \
    /usr/bin/pikes-compat-lua --runtime-dir "$PIKES_RUNTIME" \
        --config "$HOME/.config/hypr/hyprland.lua" --home "$HOME" \
        --omarchy-path /usr/share/omarchy --lua /usr/bin/lua \
        --log "$EVIDENCE/lua-adapter.log" --lua-timeout-ms 3000 \
        --config-mode trusted \
        > "$EVIDENCE/lua-adapter.out" 2>&1 &
    lua_pid=$!
    i=0
    while [ "$i" -lt 150 ]; do
        st="$(/usr/bin/pikes ctl --runtime-dir "$PIKES_RUNTIME" status 2>/dev/null || true)"
        if printf '%s\n' "$st" | grep -q '^bindings_installed=1' && \
                printf '%s\n' "$st" | grep -q '^bindings_mode=configured'; then
            break
        fi
        kill -0 "$lua_pid" 2>/dev/null || break
        sleep 0.1
        i=$((i + 1))
    done
    st="$(/usr/bin/pikes ctl --runtime-dir "$PIKES_RUNTIME" status 2>/dev/null || true)"
    ev "lua_adapter_pid=$lua_pid wait_tenths=$i configured=$(printf '%s\n' "$st" | grep '^bindings_mode=configured' >/dev/null 2>&1 && echo yes || echo no)"
else
    ev "lua_adapter=missing"
fi

export XDG_RUNTIME_DIR="$PIKES_RUNTIME"
export WAYLAND_DISPLAY="$PIKES_RUNTIME/wayland-0"
export HYPRLAND_INSTANCE_SIGNATURE="$hypr_sig"

/usr/bin/quickshell -n -p /usr/share/omarchy/shell \
    > "$EVIDENCE/quickshell.out" 2> "$EVIDENCE/quickshell.err" &
qs_pid=$!
i=0
stable=0
st=""
while [ "$i" -lt 200 ]; do
    kill -0 "$qs_pid" 2>/dev/null || break
    st="$(/usr/bin/pikes ctl --runtime-dir "$PIKES_RUNTIME" status 2>/dev/null || true)"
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
/usr/bin/pikes ctl --runtime-dir "$PIKES_RUNTIME" omarchy-state > "$EVIDENCE/omarchy-state.txt" 2>/dev/null || true

# Start one normal Omarchy terminal; users launch further stock applications
# from the Omarchy menu and shortcuts with the VNC keyboard/mouse.
/usr/bin/foot --app-id=pikes-desktop-terminal --title=Omarchy \
    -e /bin/sh -c 'printf "Omarchy powered by Pikes\\n"; exec /bin/bash -l' \
    > "$EVIDENCE/foot.log" 2>&1 &
foot_pid=$!
i=0
while [ "$i" -lt 120 ]; do
    kill -0 "$foot_pid" 2>/dev/null || break
    st2="$(/usr/bin/pikes ctl --runtime-dir "$PIKES_RUNTIME" status 2>/dev/null || true)"
    if printf '%s\n' "$st2" | grep -q '^wm_windows=1$'; then break; fi
    sleep 0.1
    i=$((i + 1))
done
ev "terminal_pid=$foot_pid mapped=$([ "$(printf '%s\n' "${st2:-}" | awk -F= '$1 == "wm_windows" { print $2; exit }')" = "1" ] && echo yes || echo no) wait_tenths=$i"
ev "native_cli=pikes present=$(command -v pikes >/dev/null 2>&1 && echo yes || echo no) ctl_socket=/tmp/pikes-run/ctl.sock"
ev "result=RAN"

# Keep the viewer session alive until the Pikes authority exits.
cleanup() {
    kill "$foot_pid" "$qs_pid" "${lua_pid:-}" "$hypr_pid" "$pikes_pid" 2>/dev/null || true
}
trap cleanup EXIT TERM INT
while kill -0 "$pikes_pid" 2>/dev/null; do
    sleep 5
done
ev "result=EXITED reason=pikes_session_terminated"
exit 1
