#!/bin/sh
# Behavioral compatibility court contracts (compat-requirements/2).
#
# Runs offline inside the bounded lab container against the pinned sparse
# Omarchy Quattro fixture and the current Pikes checkout. It defines one
# executable acceptance court per required behavioral row and reports honest
# statuses:
#   PASS  - an end-to-end behavioral probe actually executed and proved the
#           behavior (not implemented for any Pikes court yet).
#   OPEN  - the contract is defined, the pinned dependency was audited, and a
#           real behavioral probe is still required/blocked (honest failure).
# Presence of a protocol global, object graph or binary is never a PASS.
#
# This script never mutates the Omarchy fixture and never installs packages.
set -eu

. /pikes/lab/manifest.env

OUT=/lab/out
OM=/usr/share/omarchy
MANIFEST=/pikes/lab/compat-requirements/requirements-v3.tsv
mkdir -p "$OUT"

say() { printf 'PIKES-COMPAT: %s\n' "$*"; }
log() { printf '%s\n' "$*" >> "$OUT/behavior.txt"; }

if [ ! -f "$MANIFEST" ]; then
    printf 'result=FAIL reason=missing_manifest\n' > "$OUT/result.txt"
    say "mode=behavior result=FAIL reason=missing_manifest"
    exit 1
fi

: > "$OUT/behavior.txt"
printf 'schema=compat-behavior-courts/1\n' >> "$OUT/behavior.txt"
printf 'scope=contract-backed-real-probes-where-feasible-no-fake-pass\n' >> "$OUT/behavior.txt"

# Evidence audit helpers: record exact fixture lines backing each contract.
grep_ev() {
    _label="$1"; _pattern="$2"; _path="$3"
    _hits="$(grep -rInE "$_pattern" "$_path" 2>/dev/null | head -n 3 | tr '\n' ';' | sed 's/;*$//' || true)"
    [ -n "$_hits" ] || _hits="none"
    printf 'audit\t%s\t%s\n' "$_label" "$_hits" >> "$OUT/behavior.txt"
}

have() { command -v "$1" >/dev/null 2>&1 && echo yes || echo no; }

OPEN_COUNT=0
PASS_COUNT=0

emit_open() {
    _row="$1"; _reason="$2"
    OPEN_COUNT=$((OPEN_COUNT + 1))
    printf 'court\t%s\tstatus=OPEN\treason=%s\n' "$_row" "$_reason" >> "$OUT/behavior.txt"
}

emit_pass() {
    _row="$1"; _detail="$2"
    PASS_COUNT=$((PASS_COUNT + 1))
    printf 'court\t%s\tstatus=PASS\tdetail=%s\n' "$_row" "$_detail" >> "$OUT/behavior.txt"
}

# Audit the pinned fixture dependencies read-only (source facts, not execution).
grep_ev global_shortcut 'GlobalShortcut *\{' "$OM/shell/shell.qml"
grep_ev focus_grab 'HyprlandFocusGrab *\{' "$OM/shell"
grep_ev nightlight 'hyprctl.*hyprsunset' "$OM/shell/plugins/services/nightlight/Service.qml"
grep_ev layer_shell 'PanelWindow *\{' "$OM/shell/plugins/bar/Bar.qml"
grep_ev clipboard 'wl-paste|wl-copy' "$OM/shell/plugins/clipboard"
grep_ev idle 'IdleMonitor *\{' "$OM/shell"
grep_ev lock 'WlSessionLock *\{' "$OM/shell/plugins/lock/Service.qml"
grep_ev ipc_socket 'hyprctl' "$OM/shell"
grep_ev lua_subset 'hl\.config|hl\.bind|hl\.dispatch' "$OM/default/hypr"

WL_PASTE="$(have wl-paste)"
WL_COPY="$(have wl-copy)"
HYPRSUNSET="$(have hyprsunset)"
WAYBAR="$(have waybar)"
QUICKSHELL="$(have quickshell)"
printf 'tool\twl-paste=%s\n' "$WL_PASTE" >> "$OUT/behavior.txt"
printf 'tool\twl-copy=%s\n' "$WL_COPY" >> "$OUT/behavior.txt"
printf 'tool\thyprsunset=%s\n' "$HYPRSUNSET" >> "$OUT/behavior.txt"
printf 'tool\twaybar=%s\n' "$WAYBAR" >> "$OUT/behavior.txt"
printf 'tool\tquickshell=%s\n' "$QUICKSHELL" >> "$OUT/behavior.txt"

# Behavioral court contracts. A PASS requires an actually executed end-to-end
# behavioral probe; none exists yet for these required capabilities, so every
# court is honestly OPEN. The contracts define what must be observed:
#  - clipboard: unmodified app A copies distinct text/image; unmodified app B
#    pastes exact bytes via wl-copy/wl-paste and Omarchy clipboard capture.sh;
#    isolated Pikes wl-clipboard utility transfer is proven in clipboard-court
#    and D184 proves the stock Omarchy clipboard plugin fresh-history text path
#    in the real unmodified shell (omarchy-court), but the differential gate
#    still lacks an unmodified app A->B image/sweep/persist reference pass;
#  - subsurface: client commits positioned subsurfaces with synchronized
#    parent/subsurface commits; independent output oracle matches composition;
#  - global shortcuts: stock Omarchy shell registers default/omarchy/shortcuts
#    entries and a pressed shortcut yields the expected workflow effect;
#  - focus grab: stock dock menu/popup opens and outside click clears focus
#    grab and closes the popup while input stays authority-routed;
#  - night light: renderer/backend applies a verifiable color transform for
#    the nightlight workflow and restores identity;
#  - layer shell: stock Omarchy shell (quickshell shell.qml + plugins) maps bar
#    and panels with correct layer/anchors/exclusive zone and behaves;
#  - config acceptance / IPC: validated translated config produces equivalent
#    observable behavior and observed shell IPC workflows complete.
emit_open behavior.clipboard.transfer "real_wl_clipboard_utilities_proven_in_isolated_pikes_session_and_stock_omarchy_clipboard_plugin_text_path_proven_in_real_shell_D184_but_differential_app_transfer_image_sweep_persist_not_proven;wl_paste=${WL_PASTE};wl_copy=${WL_COPY}"
emit_open behavior.subsurface.composition "deterministic_real_client_synchronized_subsurface_evidence_exists_but_full_toolkit_shell_behavioral_probe_not_run"
emit_open behavior.global_shortcuts.workflow "unmodified_shell_registers_46_shortcuts_and_combined_real_shell_lua_super_space_trigger_proven_but_full_stock_shortcut_workflow_not_proven"
emit_open behavior.focus_grab.interaction "unmodified_shell_dock_settings_outside_click_dismissal_proven_but_full_stock_popup_workflow_not_proven"
emit_open behavior.night_light.color_adjust "requires_renderer_backend_color_transform_probe;hyprsunset=${HYPRSUNSET}"
emit_open behavior.layer_shell.stock_shell "unmodified_shell_base_layers_and_ipc_partial_proof_but_full_stock_shell_plugin_and_menu_workflow_not_proven;waybar_real_panel_subset_lives_in_separate_layer-court;quickshell=${QUICKSHELL}"
emit_open config.accepted "real_pinned_lua_config_translated_and_installed_with_native_binding_effects_proven_but_full_config_acceptance_behavior_probe_not_run"
emit_open ipc.surface "real_unmodified_shell_consumed_closed_hyprland_socket_adapter_but_full_observed_shell_ipc_workflow_not_proven"
emit_open ipc.hyprctl "bounded_hyprctl_shim_claims_six_options_devices_j_queries_activewindow_activeworkspace_cursorpos_and_dispatch_but_general_observed_hyprctl_workflow_not_proven"

# Cross-check that every required behavioral row in the manifest has a court line.
MISSING="$(awk -F '\t' 'NR == FNR { if ($1 == "court") have[$2] = 1; next } /^#/ || /^schema=/ || /^[[:space:]]*$/ { next } $2 ~ /^required_/ && $3 == "yes" && $4 ~ /^behavioral:/ && !($1 in have) { print $1 }' "$OUT/behavior.txt" "$MANIFEST")"
if [ -n "$MISSING" ]; then
    for _m in $MISSING; do
        printf 'court\t%s\tstatus=OPEN\treason=missing_court_definition\n' "$_m" >> "$OUT/behavior.txt"
        OPEN_COUNT=$((OPEN_COUNT + 1))
    done
fi

printf 'summary\tcourts_open=%d\tcourts_pass=%d\n' "$OPEN_COUNT" "$PASS_COUNT" >> "$OUT/behavior.txt"

# Emit paired-behavioral-court evidence (`compat-behavioral-evidence/1`):
# honest OPEN rows now, with a run id/timestamps and tracked script/manifest
# hashes so the release gate can reject stale/forged/static evidence later.
RUN_ID="bc-behavior-$(date +%s)-$$"
STARTED_AT="$(date +%s)"
MSHA="$(sha256sum "$MANIFEST" 2>/dev/null | awk '{print $1}')"
SSHA="$(sha256sum /pikes/lab/compat_behavior_court.sh 2>/dev/null | awk '{print $1}')"
{
    printf 'schema=compat-behavioral-evidence/1\n'
    printf 'court_run_id=%s\n' "$RUN_ID"
    printf 'court_started_at=%s\n' "$STARTED_AT"
    printf 'court_completed_at=%s\n' "$(date +%s)"
    printf 'court_script_sha256=%s\n' "$SSHA"
    printf 'manifest_sha256=%s\n' "$MSHA"
    awk -F '\t' '$2 ~ /^required_/ && $3 == "yes" && $4 ~ /^behavioral:/ { printf "row\t%s\tOPEN\t-\t-\t-\n", $1; rows++ } END { printf "summary\trows=%d\tpass=0\topen=%d\n", rows + 0, rows + 0 }' "$MANIFEST"
} > "$OUT/behavioral-evidence.txt"
printf 'evidence=behavioral-evidence.txt\n' >> "$OUT/behavior.txt"
if [ "$PASS_COUNT" -gt 0 ] && [ "$OPEN_COUNT" -eq 0 ]; then
    printf 'result=PASS scope=behavioral-courts\n' > "$OUT/result.txt"
    say "mode=behavior result=PASS open=0 pass=$PASS_COUNT"
    exit 0
fi
printf 'result=OPEN reason=behavioral_courts_not_proven open=%d pass=%d scope=behavioral-courts-open-not-fake-pass\n' "$OPEN_COUNT" "$PASS_COUNT" > "$OUT/result.txt"
say "mode=behavior result=OPEN open=$OPEN_COUNT pass=$PASS_COUNT scope=behavioral-courts-open-not-fake-pass"
exit 3
