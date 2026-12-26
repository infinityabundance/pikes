#!/bin/sh
# Pikes external journal export adapter (bounded, read-only, POSIX sh + awk).
#
# Consumes the authority's bounded redacted `diagnose` output (from `pikes ctl
# diagnose` / `pikes diagnose`) and emits one compact JSON record per run.
# Runs entirely outside the authority and presentation path; it is never a
# daemon and has no systemd/D-Bus dependency. A production integration may pipe
# its stdout into a log shipper or `systemd-cat` wrapper without changing Pikes.
#
# Every input line must be `ok`, `end`, or an allowlisted `key=value` pair with
# a plain `[A-Za-z0-9_.-]+` value; numeric fields must be unsigned decimals.
# Unknown/duplicate/malformed fields, forbidden value characters, oversized
# input or oversized output are rejected with a nonzero exit and no record.
# Values are treated strictly as data and never evaluated by the shell.
set -eu

usage() {
    printf '%s\n' "usage: journal-export.sh [--input PATH] [--output PATH] [--max-input-bytes N] [--max-output-bytes N]"
}

die() {
    printf 'journal-export: %s\n' "$*" >&2
    exit 2
}

input=""
output=""
max_input=8192
max_output=4096
while [ $# -gt 0 ]; do
    case "$1" in
        --input)
            [ $# -ge 2 ] || die "--input requires a path"
            input="$2"; shift 2 ;;
        --output)
            [ $# -ge 2 ] || die "--output requires a path"
            output="$2"; shift 2 ;;
        --max-input-bytes)
            [ $# -ge 2 ] || die "--max-input-bytes requires a value"
            max_input="$2"; shift 2 ;;
        --max-output-bytes)
            [ $# -ge 2 ] || die "--max-output-bytes requires a value"
            max_output="$2"; shift 2 ;;
        -h|--help)
            usage; exit 0 ;;
        *)
            die "unknown argument: $1" ;;
    esac
done

case "$max_input" in ''|*[!0-9]*) die "--max-input-bytes must be numeric" ;; esac
case "$max_output" in ''|*[!0-9]*) die "--max-output-bytes must be numeric" ;; esac
[ "$max_input" -ge 1 ] || die "--max-input-bytes must be >= 1"
[ "$max_output" -ge 64 ] || die "--max-output-bytes must be >= 64"
if [ -n "$input" ] && [ ! -r "$input" ]; then
    die "input not readable: $input"
fi

AWK_PROGRAM='
BEGIN {
    max_in = max_in + 0
    max_out = max_out + 0
    n_allowed = split("diagnose_version scope redaction component_authority presentation_mode worker_presenter worker_phase worker_epoch worker_output_epoch worker_retired worker_retired_cap worker_restarts worker_consecutive_failures worker_spawns worker_spawn_refusals fault_last_class recovery_in_progress recovery_last_event recovery_last_event_seq recovery_last_event_gen recovery_last_event_epoch recovery_last_detect_us recovery_last_recover_us recovery_restore_watermark recovery_presenter_transitions recovery_presenter_failures recovery_fallback_used recovery_fallback_reason recovery_fallback_epoch presented_seq scene_generation scene_acked_generation scene_pending restoring outstanding_in_flight outstanding_pending_callbacks outstanding_pending_removes outstanding_pending_scene_callbacks outstanding_snapshots live_snapshot_bytes retiring_arena_slots arena_bytes arena_free_bytes arena_allocations arena_reuses reader_epoch_entries accepted_connections active_connections commits rejected_commits stale_rejected duplicates_ignored lock_phase locked lock_owner_present lock_surfaces lock_outputs lock_outputs_secure lock_rejected_requests config_wm config_snapshot_transport config_snapshot_budget_bytes config_input_source_enabled config_input_source_policy config_input_source_trusted_sources config_trusted_locker_policy config_trusted_lockers config_theme_source journal_capacity journal_total journal_stored journal_dropped journal_last_seq", order_allowed, " ")
    for (i = 1; i <= n_allowed; i++) allowed[order_allowed[i]] = 1
    n_numeric = split("diagnose_version worker_epoch worker_output_epoch worker_retired worker_retired_cap worker_restarts worker_consecutive_failures worker_spawns worker_spawn_refusals recovery_in_progress recovery_last_event_seq recovery_last_event_gen recovery_last_event_epoch recovery_last_detect_us recovery_last_recover_us recovery_restore_watermark recovery_presenter_transitions recovery_presenter_failures recovery_fallback_used recovery_fallback_epoch presented_seq scene_generation scene_acked_generation scene_pending restoring outstanding_in_flight outstanding_pending_callbacks outstanding_pending_removes outstanding_pending_scene_callbacks outstanding_snapshots live_snapshot_bytes retiring_arena_slots arena_bytes arena_free_bytes arena_allocations arena_reuses reader_epoch_entries accepted_connections active_connections commits rejected_commits stale_rejected duplicates_ignored locked lock_owner_present lock_surfaces lock_outputs lock_outputs_secure lock_rejected_requests config_wm config_snapshot_budget_bytes config_input_source_enabled config_input_source_trusted_sources config_trusted_lockers journal_capacity journal_total journal_stored journal_dropped journal_last_seq", order_numeric, " ")
    for (i = 1; i <= n_numeric; i++) numeric[order_numeric[i]] = 1
    n_required = split("diagnose_version scope redaction presentation_mode worker_presenter worker_epoch worker_phase presented_seq scene_generation scene_acked_generation lock_phase locked config_wm config_theme_source journal_total journal_stored journal_dropped", order_required, " ")
    n_selected = split("diagnose_version scope redaction presentation_mode worker_presenter worker_phase worker_epoch worker_output_epoch fault_last_class recovery_in_progress recovery_last_event recovery_last_event_seq recovery_last_detect_us recovery_last_recover_us recovery_fallback_used recovery_fallback_reason presented_seq scene_generation scene_acked_generation outstanding_in_flight outstanding_pending_callbacks outstanding_snapshots live_snapshot_bytes retiring_arena_slots reader_epoch_entries worker_retired lock_phase locked lock_outputs_secure config_wm config_snapshot_transport config_input_source_policy config_trusted_locker_policy config_theme_source journal_capacity journal_total journal_stored journal_dropped journal_last_seq", order_selected, " ")
    total_in = 0
    error = 0
    seen_ok = 0
    seen_end = 0
}

function fail(code, message) {
    print "journal-export: " message > "/dev/stderr"
    error = code
}

{
    if (error) next
    total_in += length($0) + 1
    if (total_in > max_in) {
        fail(3, "input exceeds max bytes")
        next
    }
    if ($0 == "ok") { seen_ok = 1; next }
    if ($0 == "end") { seen_end = 1; next }
    if ($0 == "") next
    if (index($0, "=") == 0) { fail(2, "malformed line"); next }
    n_kv = split($0, kv, "=")
    if (n_kv != 2) { fail(2, "malformed key=value line"); next }
    k = kv[1]
    v = kv[2]
    if (!(k in allowed)) { fail(2, "unknown field"); next }
    if (k in seen) { fail(2, "duplicate field"); next }
    if (v !~ /^[A-Za-z0-9_.-]+$/) { fail(2, "invalid value characters"); next }
    if ((k in numeric) && (v !~ /^[0-9]+$/)) { fail(2, "non-numeric field"); next }
    seen[k] = 1
    val[k] = v
}

END {
    if (error) { exit error }
    if (!seen_ok || !seen_end) {
        print "journal-export: missing ok/end framing" > "/dev/stderr"
        exit 2
    }
    for (i = 1; i <= n_required; i++) {
        if (!(order_required[i] in seen)) {
            print "journal-export: missing required field" > "/dev/stderr"
            exit 2
        }
    }
    if (val["diagnose_version"] != "1") {
        print "journal-export: unsupported diagnose version" > "/dev/stderr"
        exit 2
    }
    out = "{\"type\":\"pikes.diagnose\""
    for (i = 1; i <= n_selected; i++) {
        k = order_selected[i]
        if (!(k in seen)) continue
        if (k in numeric) {
            out = out ",\"" k "\":" val[k]
        } else {
            out = out ",\"" k "\":\"" val[k] "\""
        }
    }
    out = out "}"
    if (length(out) + 1 > max_out) {
        print "journal-export: output exceeds max bytes" > "/dev/stderr"
        exit 4
    }
    printf "%s\n", out
}
'

run_awk() {
    if [ -n "$input" ]; then
        awk -v max_in="$max_input" -v max_out="$max_output" "$AWK_PROGRAM" "$input"
    else
        awk -v max_in="$max_input" -v max_out="$max_output" "$AWK_PROGRAM"
    fi
}

if [ -n "$output" ]; then
    tmp="${output}.tmp.$$"
    trap 'rm -f "$tmp"' EXIT HUP INT TERM
    rc=0
    run_awk > "$tmp" || rc=$?
    if [ "$rc" -ne 0 ]; then
        rm -f "$tmp"
        exit "$rc"
    fi
    size="$(wc -c < "$tmp" | tr -d ' ')"
    if [ "$size" -gt "$max_output" ]; then
        rm -f "$tmp"
        die "output exceeds max bytes"
    fi
    mv -f "$tmp" "$output"
    trap - EXIT HUP INT TERM
else
    run_awk
fi
