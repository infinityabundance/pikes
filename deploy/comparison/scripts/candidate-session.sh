#!/bin/sh
# Comparison candidate session inside the disposable guest. Executed by the
# pinned cage 0.3.1 wlroots viewer host as its sole fullscreen client. Starts
# the Pikes authority with its replaceable nested presentation worker, the
# external Hyprland-IPC and Lua config compatibility adapters and the
# unmodified pinned Omarchy Quickshell shell. No reference compositor package
# or binary exists in this image.
set -u

VIEWER_RUNTIME=/tmp/viewer-run
PIKES_RUNTIME=/tmp/pikes-run
EVIDENCE="${PIKES_COMPARISON_EVIDENCE:-/mnt/evidence}"
say() { printf 'PIKES-COMPARISON-CANDIDATE: %s\n' "$*"; }
ev() { printf '%s\n' "$*" >> "$EVIDENCE/observation.txt" 2>/dev/null || true; say "$*"; }
die() { ev "result=FAIL reason=$*"; exit 1; }

mkdir -p "$PIKES_RUNTIME" "$EVIDENCE" 2>/dev/null || true
chmod 700 "$PIKES_RUNTIME" 2>/dev/null || true
i=0
while [ "$i" -lt 200 ]; do
    [ -S "$VIEWER_RUNTIME/wayland-0" ] && break
    sleep 0.1
    i=$((i + 1))
done
[ -S "$VIEWER_RUNTIME/wayland-0" ] || die "cage_viewer_wayland_socket_missing"

export XDG_RUNTIME_DIR="$VIEWER_RUNTIME"
export WAYLAND_DISPLAY="$VIEWER_RUNTIME/wayland-0"
export HOME="${HOME:-/mnt/state/home}"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_STATE_HOME="$HOME/.local/state"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_CACHE_HOME="$HOME/.cache"
export XDG_DATA_DIRS=/usr/local/share:/usr/share
export OMARCHY_PATH=/usr/share/omarchy
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/share/omarchy/bin
export PIKES_RUNTIME_DIR="$PIKES_RUNTIME"
export XDG_SESSION_TYPE=wayland
export XDG_CURRENT_DESKTOP=Hyprland
export XDG_SESSION_DESKTOP=Hyprland
export QT_QPA_PLATFORM=wayland
export QT_QUICK_BACKEND=software
export QT_LOGGING_RULES="*.debug=false"
export NO_AT_BRIDGE=1
export LANG=C.UTF-8 LC_ALL=C.UTF-8 TERM=xterm-256color
export TMPDIR="${TMPDIR:-/tmp}"

start_ms="$(date +%s%3N 2>/dev/null || echo 0)"
/usr/bin/pikes session --runtime-dir "$PIKES_RUNTIME" \
    --presenter nested --output-size 1280x720 --wm \
    --theme /usr/share/omarchy/themes/tokyo-night/colors.toml \
    --trusted-data-control /usr/bin/wl-copy \
    --trusted-data-control /usr/bin/wl-paste \
    --trusted-input-source /usr/bin/pikes \
    --trusted-locker /usr/bin/pikes \
    --input-source > "$EVIDENCE/pikes-session.log" 2>&1 &
pikes_pid=$!
i=0
while [ "$i" -lt 150 ]; do
    [ -S "$PIKES_RUNTIME/wayland-0" ] && [ -S "$PIKES_RUNTIME/ctl.sock" ] && break
    kill -0 "$pikes_pid" 2>/dev/null || break
    sleep 0.1
    i=$((i + 1))
done
[ -S "$PIKES_RUNTIME/wayland-0" ] && [ -S "$PIKES_RUNTIME/ctl.sock" ] || die "pikes_session_not_ready"
end_ms="$(date +%s%3N 2>/dev/null || echo 0)"
startup_ms=0
[ "$start_ms" != "0" ] && [ "$end_ms" != "0" ] && startup_ms=$((end_ms - start_ms))
ev "compositor_ready=yes wait_tenths=$i startup_ms=$startup_ms"

hypr_sig=comparison-pikes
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

lua_pid=""
if [ -x /usr/bin/pikes-compat-lua ] && [ -x /usr/bin/lua ] && [ -f "$HOME/.config/hypr/hyprland.lua" ]; then
    XDG_RUNTIME_DIR="$PIKES_RUNTIME" \
    WAYLAND_DISPLAY="$PIKES_RUNTIME/wayland-0" \
    HYPRLAND_INSTANCE_SIGNATURE="$hypr_sig" \
    /usr/bin/pikes-compat-lua --runtime-dir "$PIKES_RUNTIME" \
        --config "$HOME/.config/hypr/hyprland.lua" --home "$HOME" \
        --omarchy-path /usr/share/omarchy --lua /usr/bin/lua \
        --log "$EVIDENCE/lua-adapter.log" --lua-timeout-ms 3000 \
        --config-mode trusted > "$EVIDENCE/lua-adapter.out" 2>&1 &
    lua_pid=$!
    i=0
    while [ "$i" -lt 150 ]; do
        st="$(/usr/bin/pikes ctl --runtime-dir "$PIKES_RUNTIME" status 2>/dev/null || true)"
        if printf '%s\n' "$st" | grep -q '^bindings_installed=1' && \
                printf '%s\n' "$st" | grep -q '^bindings_mode=configured'; then break; fi
        kill -0 "$lua_pid" 2>/dev/null || break
        sleep 0.1
        i=$((i + 1))
    done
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
printf '%s\n' "$st" > "$EVIDENCE/pikes-status.txt"
worker_pid="$(printf '%s\n' "$st" | awk -F= '$1 == "worker_pid" { print $2; exit }')"
{
    printf '%s\n' "$pikes_pid"
    [ -n "${worker_pid:-}" ] && printf '%s\n' "$worker_pid"
    printf '%s\n' "$hypr_pid"
    [ -n "${lua_pid:-}" ] && printf '%s\n' "$lua_pid"
} > "$EVIDENCE/compositor-pids.txt"
ev "compositor_pids=pikes:$pikes_pid worker:${worker_pid:-none} hypr_adapter:$hypr_pid lua_adapter:${lua_pid:-none}"
ev "layer_count=$(printf '%s\n' "$st" | awk -F= '$1 == "layer_count" { print $2; exit }') layer_mapped=$(printf '%s\n' "$st" | awk -F= '$1 == "layer_mapped" { print $2; exit }') global_shortcuts=$(printf '%s\n' "$st" | awk -F= '$1 == "global_shortcuts" { print $2; exit }')"

# Hand off to guest-boot for the shared workload; remain the cage client until
# the viewer session is torn down.
: > /tmp/candidate-session.ready
cleanup() { kill "$qs_pid" "${lua_pid:-}" "$hypr_pid" "$pikes_pid" 2>/dev/null || true; }
trap cleanup EXIT TERM INT
while kill -0 "$pikes_pid" 2>/dev/null; do sleep 5; done
exit 1
