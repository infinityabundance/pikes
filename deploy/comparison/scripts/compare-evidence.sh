#!/bin/sh
# Independent comparison harness: validates the two isolated observation sets
# and emits a bounded machine-readable differential report. It never invents
# missing values and does not claim pixel/visual/performance parity: raw
# frames and latency/memory readings are preserved for separate analysis.
set -u

REF="${PIKES_COMPARISON_REFERENCE:-/evidence/reference/observation.txt}"
CAND="${PIKES_COMPARISON_CANDIDATE:-/evidence/candidate/observation.txt}"
OUTDIR="${PIKES_COMPARISON_REPORT_DIR:-/report}"
OUT="$OUTDIR/comparison-report.txt"
mkdir -p "$OUTDIR" 2>/dev/null || true

log() { printf 'PIKES-COMPARISON-HARNESS: %s\n' "$*"; }
{
    printf 'schema=pikes-comparison-report/1\n'
    printf 'reference_file=%s\n' "$REF"
    printf 'candidate_file=%s\n' "$CAND"
    if [ ! -s "$REF" ] || [ ! -s "$CAND" ]; then
        printf 'comparison_complete=no\n'
        printf 'reason=missing_observation_file reference=%s candidate=%s\n' \
            "$([ -s "$REF" ] && echo present || echo missing)" \
            "$([ -s "$CAND" ] && echo present || echo missing)"
        printf 'pixel_comparison=NOT_RUN\n'
        printf 'visual_parity_claim=NO\n'
        printf 'performance_claim=NO\n'
        exit 1
    fi
    awk -v rfile="$REF" -v cfile="$CAND" -F= '
        function trim(v) { sub(/^[ \t\r]+/, "", v); sub(/[ \t\r]+$/, "", v); return v }
        function semantic(v) { sub(/ wait_tenths=[0-9]+$/, "", v); return v }
        function parse(file, map, meta,    line, k, v) {
            while ((getline line < file) > 0) {
                sub(/\r$/, "", line)
                if (line == "" || line ~ /^[ \t]*#/) continue
                k = line; sub(/=.*$/, "", k); v = line; sub(/^[^=]*=/, "", v)
                if (k == "") continue
                if (k in map) { duplicate = duplicate " " k; continue }
                map[k] = trim(v)
                if (k == "schema") meta["schema"] = trim(v)
                if (k == "role") meta["role"] = trim(v)
            }
            close(file)
        }
        BEGIN {
            parse(rfile, r, rm)
            parse(cfile, c, cm)
            printf "reference_schema=%s\n", (("schema" in rm) ? rm["schema"] : "missing")
            printf "candidate_schema=%s\n", (("schema" in cm) ? cm["schema"] : "missing")
            printf "reference_role=%s\n", (("role" in rm) ? rm["role"] : "missing")
            printf "candidate_role=%s\n", (("role" in cm) ? cm["role"] : "missing")
            print "reference_result=" ((("result" in r) ? r["result"] : "missing"))
            print "candidate_result=" ((("result" in c) ? c["result"] : "missing"))
            print "reference_complete=" ((("evidence_complete" in r) ? r["evidence_complete"] : "no"))
            print "candidate_complete=" ((("evidence_complete" in c) ? c["evidence_complete"] : "no"))
            print "reference_viewer_host=" ((("viewer_host" in r) ? r["viewer_host"] : "unknown"))
            print "candidate_viewer_host=" ((("viewer_host" in c) ? c["viewer_host"] : "unknown"))
            if (duplicate != "") print "duplicate_keys=" duplicate
            n = split("omarchy_release theme_name theme_colors_sha256 quickshell_version client_foot_mapped workspace_switch_result active_workspace_after workspace_count_before workspace_count_after client_count layer_namespaces protocol_count protocol_interfaces_sha256 binds_count floating_800x600_size env_before_reload env_after_reload launch_env_wayland_display launch_env_wayland_socket launch_env_wayland_connect launch_env_xdg_runtime launch_env_hypr_sockets launch_env_legacy_display launch_env_dbus_connect launch_env_pulse_connect launch_env_pipewire_sockets launch_env_before_reload launch_env_after_reload compositor_query_ready special_workspace_listed special_workspace_id_present special_workspace_type special_monitor_id_present special_monitor_name special_client_workspace_id_present special_client_workspace_name result evidence_complete", keys, " ")
            rows = 0; matched = 0; diffs = 0; unknown = 0
            for (i = 1; i <= n; i++) {
                k = keys[i]
                rv = (k in r) ? semantic(r[k]) : "missing"
                cv = (k in c) ? semantic(c[k]) : "missing"
                if (rv == "missing" || cv == "missing" || rv == "unknown" || cv == "unknown") {
                    st = "UNKNOWN"; unknown++
                } else if (rv == cv) {
                    st = "MATCH"; matched++
                } else {
                    st = "DIFF"; diffs++
                }
                rows++
                printf "row=%s reference=%s candidate=%s status=%s\n", k, rv, cv, st
            }
            printf "row=frame_before reference=%s candidate=%s status=%s\n", \
                ((("frame_before" in r) ? r["frame_before"] : "missing")), \
                ((("frame_before" in c) ? c["frame_before"] : "missing")), \
                (((("frame_before" in r) ? r["frame_before"] : "missing") ~ /^ok / && \
                   (("frame_before" in c) ? c["frame_before"] : "missing") ~ /^ok /) ? "CAPTURED_BOTH" : "UNKNOWN")
            printf "row=frame_after reference=%s candidate=%s status=%s\n", \
                ((("frame_after" in r) ? r["frame_after"] : "missing")), \
                ((("frame_after" in c) ? c["frame_after"] : "missing")), \
                (((("frame_after" in r) ? r["frame_after"] : "missing") ~ /^ok / && \
                   (("frame_after" in c) ? c["frame_after"] : "missing") ~ /^ok /) ? "CAPTURED_BOTH" : "UNKNOWN")
            rh = ((("frame_before" in r) ? r["frame_before"] : ""))
            ch = ((("frame_before" in c) ? c["frame_before"] : ""))
            sub(/.*sha256=/, "", rh); sub(/[ \t].*$/, "", rh)
            sub(/.*sha256=/, "", ch); sub(/[ \t].*$/, "", ch)
            printf "frame_before_hash_equality=%s\n", (rh != "" && rh == ch ? "yes" : "no")
            if (("workspace_switch_dispatch_ms" in r) || ("workspace_switch_dispatch_ms" in c)) {
                printf "timing key=workspace_switch_dispatch_ms reference=%s candidate=%s unit=ms note=single-emulated-tcg-observation-not-certification\n", \
                    ((("workspace_switch_dispatch_ms" in r) ? r["workspace_switch_dispatch_ms"] : "missing")), \
                    ((("workspace_switch_dispatch_ms" in c) ? c["workspace_switch_dispatch_ms"] : "missing"))
            }
            printf "rows=%d match=%d diff=%d unknown=%d\n", rows, matched, diffs, unknown
            ok = (rm["schema"] == "pikes-comparison-observation/1" && \
                  cm["schema"] == "pikes-comparison-observation/1" && \
                  rm["role"] == "reference" && cm["role"] == "candidate" && \
                  r["evidence_complete"] == "yes" && c["evidence_complete"] == "yes" && \
                  r["result"] == "RAN" && c["result"] == "RAN" && \
                  duplicate == "")
            printf "comparison_complete=%s\n", (ok ? "yes" : "no")
            printf "pixel_comparison=NOT_RUN raw_frames_preserved=yes\n"
            printf "visual_parity_claim=NO performance_claim=NO\n"
            printf "scope=bounded-qemu-tcg-virtio-gpu-llvmpipe-identical-workload-no-physical-gpu\n"
            exit (ok ? 0 : 1)
        }
    ' /dev/null
} > "$OUT" 2>&1
rc=$?
cat "$OUT"
log "report=$OUT exit=$rc"
exit "$rc"
