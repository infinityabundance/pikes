#!/bin/sh
# Shared identical differential workload for the independent comparison
# deployment. Both the reference (pinned unmodified Hyprland/Omarchy) and the
# candidate (Pikes/Omarchy) guest images execute this same script with the
# same virtual hardware, resolution, packages, theme, workload and resource
# limits; the only intentional variable is the compositor implementation.
# It writes normalized key=value observations plus raw queries and frames.
set -u

MODE="${PIKES_COMPARISON_ROLE:-unknown}"
EVIDENCE="${PIKES_COMPARISON_EVIDENCE:-/mnt/evidence}"
COMPOSITOR_RUNTIME="${COMPOSITOR_RUNTIME:-${XDG_RUNTIME_DIR:-/run/user/1000}}"
COMPOSITOR_WAYLAND="${COMPOSITOR_WAYLAND:-$COMPOSITOR_RUNTIME/wayland-0}"
VIEWER_RUNTIME="${VIEWER_RUNTIME:-$COMPOSITOR_RUNTIME}"
VIEWER_WAYLAND="${VIEWER_WAYLAND:-$COMPOSITOR_WAYLAND}"
SIG="${HYPRLAND_INSTANCE_SIGNATURE:-}"
HOME="${HOME:-/mnt/state/home}"
export HOME XDG_CONFIG_HOME="$HOME/.config" XDG_STATE_HOME="$HOME/.local/state" \
    XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache" \
    XDG_DATA_DIRS=/usr/local/share:/usr/share OMARCHY_PATH=/usr/share/omarchy \
    PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/share/omarchy/bin" \
    LANG=C.UTF-8 LC_ALL=C.UTF-8 TERM=xterm-256color TMPDIR="${TMPDIR:-/tmp}"

mkdir -p "$EVIDENCE" 2>/dev/null || true
obs="$EVIDENCE/observation.txt"
say() { printf 'PIKES-COMPARISON-%s: %s\n' "$MODE" "$*"; }
put() {
    printf '%s\n' "$*" >> "$obs" 2>/dev/null || true
    say "$*"
}
hctl() {
    env XDG_RUNTIME_DIR="$COMPOSITOR_RUNTIME" \
        WAYLAND_DISPLAY="$COMPOSITOR_WAYLAND" \
        HYPRLAND_INSTANCE_SIGNATURE="$SIG" \
        HOME="$HOME" PATH="$PATH" hyprctl "$@"
}
# Bounded retry for the shared queries: under TCG the real reference compositor
# can legitimately exceed hyprctl's IPC timeout while the stock shell finishes
# its boot animation; a timed-out query is retried unchanged and never
# invented.
hctl_json() {
    dest="$1"
    shift
    tries=0
    while [ "$tries" -lt 60 ]; do
        if hctl "$@" > "$dest" 2>/dev/null && [ -s "$dest" ] \
                && ! grep -q "didn't respond\|Couldn't read" "$dest" 2>/dev/null; then
            return 0
        fi
        tries=$((tries + 1))
        sleep 0.5
    done
    return 1
}
grim_view() {
    env XDG_RUNTIME_DIR="$VIEWER_RUNTIME" \
        WAYLAND_DISPLAY="$VIEWER_WAYLAND" \
        HOME="$HOME" PATH="$PATH" grim -t png "$1"
}

put "schema=pikes-comparison-observation/1"
put "role=$MODE"
put "workload=comparison-identical-workload-v1"
put "theme_name=tokyo-night"
put "theme_colors_sha256=$(sha256sum "$XDG_STATE_HOME/omarchy/current/theme/colors.toml" 2>/dev/null | cut -c1-64)"
put "quickshell_version=$(quickshell --version 2>&1 | head -n1)"
put "compositor_query_ready=$(hctl_json "$EVIDENCE/hyprctl-version.json" -j version && grep -q 'compositor\|version\|commit\|date' "$EVIDENCE/hyprctl-version.json" && echo yes || echo no)"
hctl_json "$EVIDENCE/monitors-before.json" -j monitors || true
hctl_json "$EVIDENCE/workspaces-before.json" -j workspaces || true
put "workspace_count_before=$(jq 'length' "$EVIDENCE/workspaces-before.json" 2>/dev/null || echo unknown)"
env XDG_RUNTIME_DIR="$COMPOSITOR_RUNTIME" WAYLAND_DISPLAY="$COMPOSITOR_WAYLAND" \
    HOME="$HOME" PATH="$PATH" wayland-info > "$EVIDENCE/wayland-info.txt" 2>/dev/null || true
proto_count=$(grep -c '^interface:' "$EVIDENCE/wayland-info.txt" 2>/dev/null || true)
proto_count=${proto_count:-0}
proto_hash=unknown
if [ "$proto_count" -gt 0 ]; then
    proto_hash=$(grep '^interface:' "$EVIDENCE/wayland-info.txt" | sed "s/^interface: '\([^']*\)'.*/\1/" | LC_ALL=C sort | tr '\n' ',' | sha256sum | cut -c1-64)
fi
put "protocol_count=$proto_count"
put "protocol_interfaces_sha256=$proto_hash"
bind_count=$(hctl binds 2>/dev/null | grep -c '^bind' || true)
put "binds_count=${bind_count:-0}"
hctl_json "$EVIDENCE/layers.json" -j layers || true
put "layers_json_bytes=$(stat -c %s "$EVIDENCE/layers.json" 2>/dev/null || echo 0)"
put "layer_namespaces=$(grep -oE '"namespace"[[:space:]]*:[[:space:]]*"[^"]*"' "$EVIDENCE/layers.json" 2>/dev/null | sed 's/.*"\([^"]*\)"$/\1/' | tr '\n' ',' | sed 's/,$//')"

ACTIVE_BEFORE="$(tr '\n' ' ' < "$EVIDENCE/monitors-before.json" 2>/dev/null | sed -n 's/.*"activeWorkspace": *{[^}]*"id": *\([0-9]*\).*/\1/p' | head -n1)"
put "active_workspace_before=${ACTIVE_BEFORE:-unknown}"
if grim_view "$EVIDENCE/frame-before.png" >/dev/null 2>&1; then
    put "frame_before=ok bytes=$(stat -c %s "$EVIDENCE/frame-before.png" 2>/dev/null || echo 0) sha256=$(sha256sum "$EVIDENCE/frame-before.png" 2>/dev/null | cut -c1-64)"
else
    put "frame_before=failed"
fi

# Deterministic real terminal client.
env XDG_RUNTIME_DIR="$COMPOSITOR_RUNTIME" \
    WAYLAND_DISPLAY="$COMPOSITOR_WAYLAND" \
    HOME="$HOME" PATH="$PATH" \
    foot --app-id=comparison-foot --title=comparison-foot \
    -e /bin/sh -c 'printf "pikes-comparison-workload\\n"; while :; do sleep 30; done' \
    > "$EVIDENCE/foot.log" 2>&1 &
foot_pid=$!
i=0
mapped=no
while [ "$i" -lt 100 ]; do
    if hctl -j clients 2>/dev/null | grep -q 'comparison-foot'; then mapped=yes; break; fi
    kill -0 "$foot_pid" 2>/dev/null || break
    sleep 0.2
    i=$((i + 1))
done
put "client_foot_pid=$foot_pid"
put "client_foot_mapped=$mapped wait_tenths=$i"
hctl_json "$EVIDENCE/clients.json" -j clients || true
put "client_count=$(jq 'length' "$EVIDENCE/clients.json" 2>/dev/null || echo unknown)"
FOOT_ADDR="$(jq -r '.[] | select(.class == "comparison-foot") | .address' "$EVIDENCE/clients.json" 2>/dev/null | head -n1)"
float_size=unknown
if [ -n "$FOOT_ADDR" ]; then
    hctl dispatch "hl.dsp.window.float({ action = \"on\", window = \"address:$FOOT_ADDR\" })" >/dev/null 2>&1 || true
    hctl dispatch "hl.dsp.window.resize({ window = \"address:$FOOT_ADDR\", x = 800, y = 600 })" >/dev/null 2>&1 || true
    i=0
    while [ "$i" -lt 40 ]; do
        hctl_json "$EVIDENCE/clients-floating.json" -j clients || true
        float_size=$(jq -r '.[] | select(.class == "comparison-foot") | "\(.size[0])x\(.size[1])"' "$EVIDENCE/clients-floating.json" 2>/dev/null | head -n1)
        [ "$float_size" = "800x600" ] && break
        sleep 0.25
        i=$((i + 1))
    done
fi
put "floating_800x600_size=${float_size:-unknown}"
hctl eval 'hl.env("OMARCHY_COMPARE_ENV", "one", true)' >/dev/null 2>&1 || true
probe_env() {
    rm -f "$EVIDENCE/$1" 2>/dev/null || true
    hctl dispatch "hl.dsp.exec_cmd(\"printenv OMARCHY_COMPARE_ENV > $EVIDENCE/$1 || echo unset > $EVIDENCE/$1\")" >/dev/null 2>&1 || true
    i=0
    while [ "$i" -lt 40 ] && [ ! -s "$EVIDENCE/$1" ]; do sleep 0.1; i=$((i + 1)); done
    if [ -f "$EVIDENCE/$1" ]; then tr -d '\n' < "$EVIDENCE/$1"; else printf 'missing'; fi
}
put "env_before_reload=$(probe_env env-before-reload.txt)"
hctl reload >/dev/null 2>&1 || true
sleep 1
put "env_after_reload=$(probe_env env-after-reload.txt)"

t0=$(date +%s%3N)
DISP="$(hctl dispatch 'hl.dsp.focus({ workspace = "2" })' 2>&1 | tr '\n' ' ' | sed 's/[[:space:]]*$//' | head -c 120)"
t1=$(date +%s%3N)
put "workspace_switch_result=${DISP:-empty}"
put "workspace_switch_dispatch_ms=$((t1 - t0))"
i=0
ACTIVE_AFTER=""
while [ "$i" -lt 120 ]; do
    hctl_json "$EVIDENCE/monitors-after.json" -j monitors || true
    ACTIVE_AFTER="$(tr '\n' ' ' < "$EVIDENCE/monitors-after.json" 2>/dev/null | sed -n 's/.*"activeWorkspace": *{[^}]*"id": *\([0-9]*\).*/\1/p' | head -n1)"
    [ "$ACTIVE_AFTER" = "2" ] && break
    sleep 0.2
    i=$((i + 1))
done
put "active_workspace_after=${ACTIVE_AFTER:-unknown} wait_tenths=$i"
hctl_json "$EVIDENCE/workspaces-after.json" -j workspaces || true
put "workspace_count_after=$(jq 'length' "$EVIDENCE/workspaces-after.json" 2>/dev/null || echo unknown)"
if grim_view "$EVIDENCE/frame-after.png" >/dev/null 2>&1; then
    b="$(sha256sum "$EVIDENCE/frame-before.png" 2>/dev/null | cut -c1-64)"
    a="$(sha256sum "$EVIDENCE/frame-after.png" 2>/dev/null | cut -c1-64)"
    changed=no
    [ -n "$b" ] && [ -n "$a" ] && [ "$b" != "$a" ] && changed=yes
    put "frame_after=ok bytes=$(stat -c %s "$EVIDENCE/frame-after.png" 2>/dev/null || echo 0) sha256=$a changed=$changed"
else
    put "frame_after=failed"
fi
hctl dispatch 'hl.dsp.focus({ workspace = "1" })' >/dev/null 2>&1 || true

rss=0
pcount=0
if [ -f "$EVIDENCE/compositor-pids.txt" ]; then
    while IFS= read -r pid; do
        case "$pid" in ''|*[!0-9]*) continue ;; esac
        [ -r "/proc/$pid/status" ] || continue
        kb="$(awk '/^VmRSS:/ { print $2; exit }' "/proc/$pid/status" 2>/dev/null || true)"
        case "$kb" in ''|*[!0-9]*) kb=0 ;; esac
        rss=$((rss + kb))
        pcount=$((pcount + 1))
    done < "$EVIDENCE/compositor-pids.txt"
fi
put "compositor_process_count=$pcount"
put "compositor_rss_kb=$rss"

kill "$foot_pid" 2>/dev/null || true
wait "$foot_pid" 2>/dev/null || true
put "evidence_complete=yes"
put "result=RAN"
