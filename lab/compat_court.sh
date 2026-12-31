#!/bin/sh
# Differential compatibility court foundation (D68).
#
# Runs offline inside the bounded lab container. It defines a version-pinned
# typed observation schema (`compat-observation/2`), a normalized comparator
# and fixture-backed self-test, and attempts to execute the real pinned
# unmodified Hyprland binary as the reference implementation first in the
# unprivileged container (expected blocked: no DRM/seat/parent Wayland) and
# then in the disposable QEMU TCG guest.
#
# Honest labels:
#   - `self-test` proves only the harness/normalizer/comparator contract on
#     committed fixtures. It is NOT Hyprland or Pikes execution evidence.
#   - `reference`/`guest` are real execution attempts; a blocked result is an
#     explicit OPEN gate with captured errors, never a fabricated PASS.
#   - `pikes` observes the real current Pikes session authority.
#   - the comparator separates compatibility-required rows from
#     Pikes-specific architectural advantages (worker recovery).
set -eu

. /pikes/lab/manifest.env

OUT=/lab/out
GUEST=/lab/guest
MODE=all
REF_FILE=""
PIKES_FILE=""
BEHAVIOR_EVIDENCE_FILE=""
MANIFEST_REL=lab/compat-requirements/requirements-v3.tsv
MANIFEST_PATH="${PIKES_COMPAT_MANIFEST:-/pikes/$MANIFEST_REL}"
BEHAVIOR_EVIDENCE_MAX_AGE_S="${PIKES_COMPAT_BEHAVIOR_MAX_AGE_S:-900}"
BEHAVIOR_EVIDENCE_FILE=""

log() { printf 'compat-court-inner: %s\n' "$*"; }
receipt() { printf 'PIKES-COMPAT: %s\n' "$*"; }

lock_get_file() {
    awk -F= -v k="$2" '$1 == k { sub(/^[^=]*=/, ""); print; exit }' "$1" 2>/dev/null || true
}
guest_lock_get() { lock_get_file /pikes/lab/guest.lock "$1"; }
compat_lock_get() { lock_get_file /pikes/lab/hyprland.lock "$1"; }
sha256_of() { sha256sum "$1" 2>/dev/null | awk '{print $1}'; }

while [ $# -gt 0 ]; do
    case "$1" in
        --mode) [ $# -ge 2 ] || { log "missing --mode value"; exit 2; }; MODE="$2"; shift 2 ;;
        --reference) [ $# -ge 2 ] || { log "missing --reference value"; exit 2; }; REF_FILE="$2"; shift 2 ;;
        --pikes) [ $# -ge 2 ] || { log "missing --pikes value"; exit 2; }; PIKES_FILE="$2"; shift 2 ;;
        --behavioral-evidence) [ $# -ge 2 ] || { log "missing --behavioral-evidence value"; exit 2; }; BEHAVIOR_EVIDENCE_FILE="$2"; shift 2 ;;
        *) log "unknown argument: $1"; exit 2 ;;
    esac
done
case "$MODE" in
    self-test|reference|guest|pikes|compare|all|gate|gate-self-test) ;;
    *) log "invalid --mode: $MODE"; exit 2 ;;
esac

mkdir -p "$OUT"

# ---------------------------------------------------------------------------
# Typed observation schema: `compat-observation/2`.
# One `key=value` per line. `schema`, `role`, `observation`, `reference` and
# optional `behavioral_court_run` are metadata; all other keys are normalized
# observations. Values are bounded ASCII tokens without spaces where possible;
# complex raw evidence stays in separate raw artifact files.
# ---------------------------------------------------------------------------

# Compare two observation files. Output: schema=compat-compare/4 with
# manifest-classified rows (semantic/behavioral predicates from
# compat-requirements/3), per-category counts, provenance metadata and
# incompleteness reporting.
# Exits 2 on malformed/empty observations, duplicate keys or manifest/schema/
# predicate violations. Required-row DIFF/UNKNOWN/missing is reported
# (diagnostic), the release gate in gate_evaluate is what fails closed on those.
compare_observations() {
    _ref="$1"; _pks="$2"; _out="$3"; _manifest="${4:-$MANIFEST_PATH}"
    if [ ! -f "$_ref" ]; then
        printf 'schema=compat-compare/4\nvalidation=FAIL\nincomplete=yes\nerror=missing_reference_observation\n' > "$_out"
        return 2
    fi
    if [ ! -f "$_pks" ]; then
        printf 'schema=compat-compare/4\nvalidation=FAIL\nincomplete=yes\nerror=missing_pikes_observation\n' > "$_out"
        return 2
    fi
    if [ ! -f "$_manifest" ]; then
        printf 'schema=compat-compare/4\nvalidation=FAIL\nincomplete=yes\nerror=missing_classification_manifest\n' > "$_out"
        return 2
    fi
    _tmp="${_out}.combine.$$"
    if ! awk -v ref="$_ref" -v pks="$_pks" -v manifest="$_manifest" '
        function fail(msg) { print msg > "/dev/stderr"; exit 2 }
        function valid_predicate(p,    pp, np, kind) {
            if (p !~ /^[a-z_]+(:[A-Za-z0-9_.:+\/-]+)?$/) return 0
            np = split(p, pp, ":")
            kind = pp[1]
            if (kind == "exact") return np == 1
            if (kind == "behavioral") return np == 2 && pp[2] ~ /^[a-z][a-z0-9_]*([,][a-z][a-z0-9_]*)*$/
            if (kind == "version_ge") return np == 2 && pp[2] ~ /^[0-9]+$/
            return 0
        }
        function parse_manifest(path,    line, parts, k, cat, gate, pred, rat, n, nsch, nr) {
            nsch = 0; nr = 0
            while ((getline line < path) > 0) {
                if (line ~ /^[[:space:]]*$/) continue
                if (line ~ /^#/) continue
                if (line ~ /^schema=/) {
                    if (line != "schema=compat-requirements/3") fail("manifest_schema_mismatch")
                    nsch++; continue
                }
                n = split(line, parts, "\t")
                if (n != 5) fail("manifest_malformed_line")
                k = parts[1]; cat = parts[2]; gate = parts[3]; pred = parts[4]; rat = parts[5]
                if (k !~ /^[A-Za-z_][A-Za-z0-9_.-]*$/) fail("manifest_invalid_row_id")
                if (k in mcat) fail("manifest_duplicate_row_id:" k)
                if (!(cat in valid_cat)) fail("manifest_invalid_category:" k)
                if (gate != "yes" && gate != "no") fail("manifest_invalid_gate_flag:" k)
                if (gate == "yes" && cat != "required_omarchy" && cat != "required_app_interop") fail("manifest_gate_category_mismatch:" k)
                if (!valid_predicate(pred)) fail("manifest_invalid_predicate:" k)
                if (rat == "") fail("manifest_missing_rationale:" k)
                mcat[k] = cat; mgate[k] = gate; mrow[k] = 1; nr++
            }
            close(path)
            if (nsch != 1) fail("manifest_missing_or_duplicate_schema")
            if (nr < 1) fail("manifest_empty")
        }
        function parse_obs(path, vals, keyset, seen, isref, meta,    line, i, k, v, nsch, nrows, rolev, hasmeta) {
            nsch = 0; nrows = 0; rolev = ""; hasmeta = 0
            while ((getline line < path) > 0) {
                if (line == "") fail("malformed_blank_line")
                i = index(line, "=")
                if (i <= 1) fail("malformed_line")
                k = substr(line, 1, i - 1)
                v = substr(line, i + 1)
                if (k !~ /^[A-Za-z_][A-Za-z0-9_.-]*$/) fail("malformed_key")
                if (v == "") fail("empty_value:" k)
                if (k == "schema") {
                    if (v != "compat-observation/2") fail("schema_mismatch")
                    nsch++; continue
                }
                if (v !~ /^[A-Za-z0-9_.:+\/-]+$/) fail("malformed_value:" k)
                if (k == "role") {
                    if (rolev != "") fail("duplicate_key:role")
                    rolev = v; continue
                }
                if (k == "behavioral_court_run") {
                    if (v !~ /^[A-Za-z0-9_.-]+$/) fail("malformed_provenance_value")
                    if (k in meta) fail("duplicate_key:" k)
                    meta[k] = v; seen[k] = 1; hasmeta = 1; continue
                }
                if (k == "reference" || k == "observation") {
                    if (k in seen) fail("duplicate_key:" k)
                    seen[k] = 1; hasmeta = 1; continue
                }
                if (k in seen) fail("duplicate_key:" k)
                seen[k] = 1; vals[k] = v; keyset[k] = 1; nrows++
            }
            close(path)
            if (nsch != 1) fail("missing_or_duplicate_observation_schema")
            if (rolev == "") fail("missing_role")
            if (isref && rolev != "reference") fail("role_mismatch")
            if (!isref && rolev != "pikes") fail("role_mismatch")
            if (!hasmeta) fail("missing_observation_metadata")
            if (nrows < 1) fail("empty_observation")
        }
        BEGIN {
            valid_cat["required_omarchy"] = 1
            valid_cat["required_app_interop"] = 1
            valid_cat["optional"] = 1
            valid_cat["intentional_exclusion"] = 1
            valid_cat["pikes_advantage"] = 1
            parse_manifest(manifest)
            parse_obs(ref, rv, rk, seen_r, 1, meta_r)
            parse_obs(pks, pv, pk, seen_p, 0, meta_p)
            printf "@meta\tbehavioral_court_run_reference\t%s\n", (("behavioral_court_run" in meta_r) ? meta_r["behavioral_court_run"] : "-")
            printf "@meta\tbehavioral_court_run_pikes\t%s\n", (("behavioral_court_run" in meta_p) ? meta_p["behavioral_court_run"] : "-")
            for (k in rk) keys[k] = 1
            for (k in pk) keys[k] = 1
            for (k in keys) printf "%s\t%s\t%s\n", k, (k in rv ? rv[k] : ""), (k in pv ? pv[k] : "")
        }
    ' > "$_tmp" 2>"${_out}.err"; then
        _err="$(head -n1 "${_out}.err" 2>/dev/null || true)"
        rm -f "$_tmp" "${_out}.err"
        printf 'schema=compat-compare/4\nvalidation=FAIL\nincomplete=yes\nerror=%s\n' "${_err:-compare_error}" > "$_out"
        return 2
    fi
    rm -f "${_out}.err"
    _sorted="${_tmp}.sorted"
    LC_ALL=C sort -t "$(printf '\t')" -k1,1 "$_tmp" > "$_sorted" || true
    rm -f "$_tmp"
    _msha="$(sha256_of "$_manifest")"
    _rep="${_out}.rep.$$"
    if ! awk -F '\t' -v manifest="$_manifest" -v mrel="$MANIFEST_REL" -v msha="$_msha" '
        function fail(msg) { print msg > "/dev/stderr"; exit 2 }
        function valid_predicate(p,    pp, np, kind) {
            if (p !~ /^[a-z_]+(:[A-Za-z0-9_.:+\/-]+)?$/) return 0
            np = split(p, pp, ":")
            kind = pp[1]
            if (kind == "exact") return np == 1
            if (kind == "behavioral") return np == 2 && pp[2] ~ /^[a-z][a-z0-9_]*([,][a-z][a-z0-9_]*)*$/
            if (kind == "version_ge") return np == 2 && pp[2] ~ /^[0-9]+$/
            return 0
        }
        function parse_manifest(path,    line, parts, k, cat, gate, pred, rat, n, nsch, nr, pp, np) {
            nsch = 0; nr = 0
            while ((getline line < path) > 0) {
                if (line ~ /^[[:space:]]*$/) continue
                if (line ~ /^#/) continue
                if (line ~ /^schema=/) {
                    if (line != "schema=compat-requirements/3") fail("manifest_schema_mismatch")
                    nsch++; continue
                }
                n = split(line, parts, "\t")
                if (n != 5) fail("manifest_malformed_line")
                k = parts[1]; cat = parts[2]; gate = parts[3]; pred = parts[4]; rat = parts[5]
                if (k !~ /^[A-Za-z_][A-Za-z0-9_.-]*$/) fail("manifest_invalid_row_id")
                if (k in mcat) fail("manifest_duplicate_row_id:" k)
                if (!(cat in valid_cat)) fail("manifest_invalid_category:" k)
                if (gate != "yes" && gate != "no") fail("manifest_invalid_gate_flag:" k)
                if (gate == "yes" && cat != "required_omarchy" && cat != "required_app_interop") fail("manifest_gate_category_mismatch:" k)
                if (!valid_predicate(pred)) fail("manifest_invalid_predicate:" k)
                if (rat == "") fail("manifest_missing_rationale:" k)
                np = split(pred, pp, ":")
                mcat[k] = cat; mgate[k] = gate; mpred[k] = pred
                mkind[k] = pp[1]; marg[k] = (np == 2 ? pp[2] : "")
                mrow[k] = 1; nr++
                mlist[nr] = k
            }
            close(path)
            if (nsch != 1) fail("manifest_missing_or_duplicate_schema")
            if (nr < 1) fail("manifest_empty")
            mcount = nr
        }
        function behavior_outcome(v,    rest, i) {
            if (v !~ /^verified:/) return ""
            rest = substr(v, 10)
            i = index(rest, ":")
            if (i > 0) return substr(rest, 1, i - 1)
            return rest
        }
        function outcome_allowed(o, arg,    parts, n, i) {
            if (arg == "") return 0
            n = split(arg, parts, ",")
            for (i = 1; i <= n; i++) if (o == parts[i]) return 1
            return 0
        }
        function status_for(cat, kind, arg, rv, pv,    ro, po) {
            if (rv == "unknown" || pv == "unknown") return "UNKNOWN"
            if (cat == "pikes_advantage" && rv == "not_applicable_no_worker_architecture" && pv ~ /^supported/) return "ARCHITECTURAL_DIFFERENCE"
            if (rv == "" || pv == "" || rv == "missing" || pv == "missing") return "DIFF"
            if (kind == "exact") return (rv == pv ? "MATCH" : "DIFF")
            if (kind == "version_ge") {
                if (rv !~ /^[0-9]+$/ || pv !~ /^[0-9]+$/) return "DIFF"
                if ((rv + 0) < (arg + 0) || (pv + 0) < (arg + 0)) return "DIFF"
                return "MATCH"
            }
            if (kind == "behavioral") {
                if (rv !~ /^verified:[A-Za-z0-9_.+\/-]+(:[A-Za-z0-9_.+\/-]+)?$/) return "DIFF"
                if (pv !~ /^verified:[A-Za-z0-9_.+\/-]+(:[A-Za-z0-9_.+\/-]+)?$/) return "DIFF"
                ro = behavior_outcome(rv); po = behavior_outcome(pv)
                if (ro == "" || po == "") return "DIFF"
                if (!outcome_allowed(ro, arg) || !outcome_allowed(po, arg)) return "DIFF"
                return (ro == po ? "MATCH" : "DIFF")
            }
            return "DIFF"
        }
        BEGIN {
            valid_cat["required_omarchy"] = 1
            valid_cat["required_app_interop"] = 1
            valid_cat["optional"] = 1
            valid_cat["intentional_exclusion"] = 1
            valid_cat["pikes_advantage"] = 1
            cat_order[1] = "required_omarchy"
            cat_order[2] = "required_app_interop"
            cat_order[3] = "optional"
            cat_order[4] = "intentional_exclusion"
            cat_order[5] = "pikes_advantage"
            parse_manifest(manifest)
            print "schema=compat-compare/4"
            print "reference_role=reference"
            print "pikes_role=pikes"
            print "classification_manifest=" mrel
            print "classification_schema=compat-requirements/3"
            print "manifest_sha256=" msha
            n_rows = n_match = n_diff = n_unknown = n_arch = 0
            unclassified = 0
            unclassified_list = ""
            run_ref = "-"; run_pks = "-"
        }
        {
            if ($1 == "@meta") {
                if ($2 == "behavioral_court_run_reference") run_ref = $3
                else if ($2 == "behavioral_court_run_pikes") run_pks = $3
                next
            }
            k = $1; rv = $2; pv = $3
            if (k in seen_row) fail("duplicate_compare_row:" k)
            seen_row[k] = 1
            if (rv == "") row_ref_missing[k] = 1
            if (pv == "") row_pks_missing[k] = 1
            if (k in mcat) { cat = mcat[k]; gate = mgate[k]; kind = mkind[k]; arg = marg[k]; pred = mpred[k] }
            else { cat = "UNCLASSIFIED"; gate = "no"; kind = "exact"; arg = ""; pred = "unclassified" }
            status = status_for(cat, kind, arg, rv, pv)
            if (status == "MATCH") n_match++
            else if (status == "DIFF") n_diff++
            else if (status == "UNKNOWN") n_unknown++
            else if (status == "ARCHITECTURAL_DIFFERENCE") n_arch++
            n_rows++
            if (cat in valid_cat) {
                c_rows[cat]++
                if (status == "MATCH") c_match[cat]++
                else if (status == "DIFF") c_diff[cat]++
                else if (status == "UNKNOWN") c_unknown[cat]++
                else if (status == "ARCHITECTURAL_DIFFERENCE") c_arch[cat]++
                if (gate == "yes") c_gate[cat]++
            } else {
                unclassified++
                unclassified_list = (unclassified_list == "" ? k : unclassified_list "," k)
            }
            printf "row\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n", k, cat, gate, pred, (rv == "" ? "missing" : rv), (pv == "" ? "missing" : pv), status
        }
        END {
            for (i = 1; i <= 5; i++) {
                c = cat_order[i]
                printf "category\t%s\trows=%d\tmatch=%d\tdiff=%d\tunknown=%d\tarchitectural_difference=%d\trequired_for_gate=%d\n", \
                    c, c_rows[c] + 0, c_match[c] + 0, c_diff[c] + 0, c_unknown[c] + 0, c_arch[c] + 0, c_gate[c] + 0
            }
            miss = 0; miss_list = ""
            for (mi = 1; mi <= mcount; mi++) {
                k = mlist[mi]
                if (mgate[k] != "yes") continue
                if (!(k in seen_row)) {
                    miss++; miss_list = (miss_list == "" ? k ":both" : miss_list "," k ":both")
                } else {
                    if (row_ref_missing[k]) { miss++; miss_list = (miss_list == "" ? k ":reference" : miss_list "," k ":reference") }
                    if (row_pks_missing[k]) { miss++; miss_list = (miss_list == "" ? k ":pikes" : miss_list "," k ":pikes") }
                }
            }
            printf "behavioral_court_run_reference=%s\n", run_ref
            printf "behavioral_court_run_pikes=%s\n", run_pks
            printf "incompleteness\tunclassified=%d\tunclassified_rows=%s\tmissing_required=%d\tmissing_required_rows=%s\tempty_observation=no\tmalformed=no\tduplicate_keys=no\tschema_match=yes\n", \
                unclassified, (unclassified_list == "" ? "none" : unclassified_list), miss, (miss_list == "" ? "none" : miss_list)
            printf "summary\trows=%d\tmatch=%d\tdiff=%d\tunknown=%d\tarchitectural_difference=%d\n", n_rows, n_match, n_diff, n_unknown, n_arch
        }
    ' "$_sorted" > "$_rep" 2>"${_out}.err"; then
        _err="$(head -n1 "${_out}.err" 2>/dev/null || true)"
        rm -f "$_sorted" "$_rep" "${_out}.err"
        printf 'schema=compat-compare/4\nvalidation=FAIL\nincomplete=yes\nerror=%s\n' "${_err:-compare_error}" > "$_out"
        return 2
    fi
    rm -f "${_out}.err"
    mv "$_rep" "$_out"
    rm -f "$_sorted"
    return 0
}

# ---------------------------------------------------------------------------
# Fixture-backed harness self-test (NOT Hyprland/Pikes execution evidence).
# ---------------------------------------------------------------------------
run_self_test() {
    _sf="$OUT/self-test"
    mkdir -p "$_sf"
    if ! compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt" "$_sf/compare.txt"; then
        printf 'result=FAIL reason=fixture_compare_schema_error\n' > "$_sf/result.txt"
        receipt "mode=self-test result=FAIL reason=fixture_compare_schema_error"
        return 1
    fi
    _ok=1
    _expect_row() {
        _key="$1"; _cat="$2"; _gate="$3"; _pred="$4"; _rv="$5"; _pv="$6"; _st="$7"; _file="${8:-$_sf/compare.txt}"
        grep -q "^row	${_key}	${_cat}	${_gate}	${_pred}	${_rv}	${_pv}	${_st}$" "$_file" || {
            log "self-test: missing expected row $_key $_cat $_gate $_pred $_rv $_pv $_st in $_file"
            _ok=0
        }
    }
    grep -q '^schema=compat-compare/4$' "$_sf/compare.txt" || { log "self-test: missing compat-compare/4 schema"; _ok=0; }
    grep -q '^classification_schema=compat-requirements/3$' "$_sf/compare.txt" || { log "self-test: missing compat-requirements/3 schema"; _ok=0; }
    grep -q '^behavioral_court_run_reference=-$' "$_sf/compare.txt" || { log "self-test: missing behavioral provenance metadata"; _ok=0; }
    grep -q '^category	required_omarchy	rows=' "$_sf/compare.txt" || { log "self-test: missing category summary"; _ok=0; }
    grep -q '^incompleteness	unclassified=' "$_sf/compare.txt" || { log "self-test: missing incompleteness line"; _ok=0; }
    # Semantic version_ge: Pikes 5 >= floor 4 matches reference 6 (not exact equality).
    _expect_row protocol.wl_compositor required_app_interop yes version_ge:4 6 5 MATCH
    _expect_row protocol.xdg_wm_base required_app_interop yes version_ge:1 6 1 MATCH
    _expect_row protocol.zwlr_layer_shell_v1 required_omarchy yes version_ge:4 4 4 MATCH
    _expect_row protocol.wl_seat required_app_interop yes version_ge:5 9 5 MATCH
    _expect_row workspace.count required_omarchy yes exact 10 3 DIFF
    _expect_row workspace.active required_omarchy yes exact 1 1 MATCH
    _expect_row client.foot.mapped required_app_interop yes exact yes yes MATCH
    # Behavioral mechanism-different equivalence matches; presence-only never matches.
    _expect_row config.accepted required_omarchy yes behavioral:accepted verified:accepted:hyprland-lua-subset verified:accepted:pikes-translation MATCH
    _expect_row ipc.surface required_omarchy yes behavioral:available verified:available:hyprland-socket1+socket2 unverified:pikes-native-ctl+adapter DIFF
    _expect_row ipc.hyprctl required_omarchy yes behavioral:query_works verified:query_works:hyprland-hyprctl unverified:unsupported_explicit DIFF
    _expect_row behavior.subsurface.composition required_app_interop yes behavioral:commit_sync_works verified:commit_sync_works:reference-subsurface-probe presence_only:wl_subcompositor DIFF
    _expect_row behavior.layer_shell.stock_shell required_omarchy yes behavioral:displayed verified:displayed:reference-omarchy-shell presence_only:waybar-panel DIFF
    _expect_row behavior.clipboard.transfer required_app_interop yes behavioral:transfer_works verified:transfer_works:reference-clipboard-probe unknown UNKNOWN
    _expect_row recovery.worker_restart pikes_advantage no exact not_applicable_no_worker_architecture supported_preserves_client_connection ARCHITECTURAL_DIFFERENCE
    _expect_row layer.waybar.mapped required_omarchy yes exact yes unknown UNKNOWN
    # A key present on only one side is a compatibility gap (DIFF), not UNKNOWN;
    # only the explicit token `unknown` is UNKNOWN.
    grep -v '^protocol\.wl_shm=' "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt" > "$_sf/pikes-missing.txt"
    if compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "$_sf/pikes-missing.txt" "$_sf/missing-compare.txt"; then
        grep -q '^row	protocol\.wl_shm	required_app_interop	yes	version_ge:1	2	missing	DIFF$' "$_sf/missing-compare.txt" || {
            log "self-test: missing key was not classified DIFF"
            _ok=0
        }
    else
        log "self-test: missing-key fixture compare failed schema"
        _ok=0
    fi
    # Unknown/unsupported predicate in the manifest fails closed.
    awk -F '\t' -v OFS='\t' '$1 == "protocol.wl_compositor" { $4 = "fuzzy" } { print }' \
        "$MANIFEST_PATH" > "$_sf/bad-predicate-manifest.tsv"
    if compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt" "$_sf/bad-predicate-compare.txt" \
        "$_sf/bad-predicate-manifest.tsv" 2>/dev/null; then
        log "self-test: unknown predicate was accepted"
        _ok=0
    fi
    # Schema/role mismatch, malformed lines, duplicate keys and empty sets fail closed.
    sed 's/^schema=.*/schema=compat-observation\/999/' \
        "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt" > "$_sf/bad-schema.txt"
    if compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "$_sf/bad-schema.txt" "$_sf/bad-compare.txt" 2>/dev/null; then
        log "self-test: schema mismatch was accepted"
        _ok=0
    fi
    { cat "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt"; printf 'truncated_no_equals\n'; } > "$_sf/malformed.txt"
    if compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "$_sf/malformed.txt" "$_sf/malformed-compare.txt" 2>/dev/null; then
        log "self-test: malformed observation was accepted"
        _ok=0
    fi
    { cat "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt"; printf 'protocol.wl_shm=2\n'; } > "$_sf/dup.txt"
    if compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "$_sf/dup.txt" "$_sf/dup-compare.txt" 2>/dev/null; then
        log "self-test: duplicate observation key was accepted"
        _ok=0
    fi
    printf 'schema=compat-observation/2\nrole=pikes\nreference=empty-fixture\n' > "$_sf/empty.txt"
    if compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "$_sf/empty.txt" "$_sf/empty-compare.txt" 2>/dev/null; then
        log "self-test: empty observation was accepted"
        _ok=0
    fi
    # Matching non-success outcomes (timeout/error/fail on both sides) must DIFF.
    for _bad_outcome in timeout error fail; do
        sed "s/^config\.accepted=.*/config.accepted=verified:${_bad_outcome}:fixture/" \
            "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" > "$_sf/ref-${_bad_outcome}.txt"
        sed "s/^config\.accepted=.*/config.accepted=verified:${_bad_outcome}:fixture/" \
            "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt" > "$_sf/pks-${_bad_outcome}.txt"
        if compare_observations "$_sf/ref-${_bad_outcome}.txt" "$_sf/pks-${_bad_outcome}.txt" "$_sf/${_bad_outcome}-compare.txt"; then
            _expect_row config.accepted required_omarchy yes behavioral:accepted "verified:${_bad_outcome}:fixture" "verified:${_bad_outcome}:fixture" DIFF "$_sf/${_bad_outcome}-compare.txt"
        else
            log "self-test: matching non-success outcome ${_bad_outcome} compare failed schema"
            _ok=0
        fi
    done
    if [ "$_ok" = "1" ]; then
        printf 'result=PASS scope=harness-contract-only fixture_backed=yes real_hyprland_execution=no\n' > "$_sf/result.txt"
        receipt "mode=self-test result=PASS scope=harness-contract-only real_hyprland_execution=no"
        return 0
    fi
    printf 'result=FAIL scope=harness-contract-only\n' > "$_sf/result.txt"
    receipt "mode=self-test result=FAIL scope=harness-contract-only"
    return 1
}

# ---------------------------------------------------------------------------
# Release compatibility gate (fail-closed). Not part of diagnostic compare/all.
# ---------------------------------------------------------------------------
gate_evaluate() {
    _ge_cmp="$1"; _ge_manifest="$2"; _ge_out="$3"
    _ge_msha="${4:-$(sha256_of "$_ge_manifest")}"
    _ge_ev="${5:-}"
    _ge_now="${6:-$(date +%s)}"
    _ge_script_sha="${7:-$(sha256_of /pikes/lab/compat_behavior_court.sh)}"
    if ! awk -v cmp="$_ge_cmp" -v manifest="$_ge_manifest" -v out="$_ge_out" \
        -v mrel="$MANIFEST_REL" -v msha="$_ge_msha" \
        -v ev="$_ge_ev" -v now="$_ge_now" -v script_sha="$_ge_script_sha" \
        -v max_age="$BEHAVIOR_EVIDENCE_MAX_AGE_S" '
        function fail_out(msg) {
            printf "schema=compat-gate/2\nmanifest=%s\nmanifest_schema=compat-requirements/3\nmanifest_sha256=%s\nvalidation=FAIL\nstatus=FAIL\nreason=validation_failed\ndetail=%s\n", mrel, msha, msg > out
            close(out)
            exit 1
        }
        function valid_predicate(p,    pp, np, kind) {
            if (p !~ /^[a-z_]+(:[A-Za-z0-9_.:+\/-]+)?$/) return 0
            np = split(p, pp, ":")
            kind = pp[1]
            if (kind == "exact") return np == 1
            if (kind == "behavioral") return np == 2 && pp[2] ~ /^[a-z][a-z0-9_]*([,][a-z][a-z0-9_]*)*$/
            if (kind == "version_ge") return np == 2 && pp[2] ~ /^[0-9]+$/
            return 0
        }
        function parse_manifest(path,    line, parts, k, cat, gate, pred, rat, n, nsch, nr, pp, np) {
            nsch = 0; nr = 0; mreq_total = 0
            while ((getline line < path) > 0) {
                if (line ~ /^[[:space:]]*$/) continue
                if (line ~ /^#/) continue
                if (line ~ /^schema=/) {
                    if (line != "schema=compat-requirements/3") fail_out("manifest_schema_mismatch")
                    nsch++; continue
                }
                n = split(line, parts, "\t")
                if (n != 5) fail_out("manifest_malformed_line")
                k = parts[1]; cat = parts[2]; gate = parts[3]; pred = parts[4]; rat = parts[5]
                if (k !~ /^[A-Za-z_][A-Za-z0-9_.-]*$/) fail_out("manifest_invalid_row_id")
                if (k in mcat) fail_out("manifest_duplicate_row_id:" k)
                if (!(cat in valid_cat)) fail_out("manifest_invalid_category:" k)
                if (gate != "yes" && gate != "no") fail_out("manifest_invalid_gate_flag:" k)
                if (gate == "yes" && cat != "required_omarchy" && cat != "required_app_interop") fail_out("manifest_gate_category_mismatch:" k)
                if (!valid_predicate(pred)) fail_out("manifest_invalid_predicate:" k)
                if (rat == "") fail_out("manifest_missing_rationale:" k)
                np = split(pred, pp, ":")
                mcat[k] = cat; mgate[k] = gate; mpred[k] = pred
                mkind[k] = pp[1]; marg[k] = (np == 2 ? pp[2] : "")
                mrow[k] = 1; nr++
                mlist[nr] = k
                if (gate == "yes") mreq_total++
            }
            close(path)
            if (nsch != 1) fail_out("manifest_missing_or_duplicate_schema")
            if (nr < 1) fail_out("manifest_empty")
            mcount = nr
        }
        function parse_evidence(path,    line, rc, i, k, v, n, f, nr, passn, opn, nsch, nsum, sum_rows, sum_pass, sum_open, st, out, rv, pv, a) {
            ev_state = "missing"
            if (path == "") return
            rc = (getline line < path)
            if (rc < 0) return
            ev_invalid = 0; nr = 0; passn = 0; opn = 0; nsch = 0; nsum = 0
            ev_run_id = ""; ev_started = 0; ev_completed = 0; ev_started_set = 0; ev_completed_set = 0; ev_script = ""; ev_manifest = ""
            if (rc == 0) { close(path); ev_state = "invalid"; return }
            while (1) {
                if (line == "") ev_invalid = 1
                else if (index(line, "\t") > 0) {
                    n = split(line, f, "\t")
                    if (f[1] == "row") {
                        if (n != 6) ev_invalid = 1
                        else {
                            k = f[2]; st = f[3]; out = f[4]; rv = f[5]; pv = f[6]
                            if (k in ev_row) ev_invalid = 1
                            else if (!(k in mcat) || mkind[k] != "behavioral") ev_invalid = 1
                            else {
                                ev_row[k] = 1; ev_status[k] = st; ev_outcome[k] = out; ev_ref[k] = rv; ev_pks[k] = pv
                                if (st == "PASS") {
                                    if (!outcome_allowed(out, marg[k]) || rv !~ /^verified:/ || pv !~ /^verified:/) ev_invalid = 1
                                    passn++
                                } else if (st == "OPEN") {
                                    if (out != "-" || rv != "-" || pv != "-") ev_invalid = 1
                                    opn++
                                } else ev_invalid = 1
                                nr++
                            }
                        }
                    } else if (f[1] == "summary") {
                        if (n != 4 || f[2] !~ /^rows=[0-9]+$/ || f[3] !~ /^pass=[0-9]+$/ || f[4] !~ /^open=[0-9]+$/) ev_invalid = 1
                        else {
                            split(f[2], a, "="); sum_rows = a[2] + 0
                            split(f[3], a, "="); sum_pass = a[2] + 0
                            split(f[4], a, "="); sum_open = a[2] + 0
                            nsum++
                        }
                    } else ev_invalid = 1
                } else {
                    i = index(line, "=")
                    if (i <= 1) ev_invalid = 1
                    else {
                        k = substr(line, 1, i - 1); v = substr(line, i + 1)
                        if (k == "schema") { if (v != "compat-behavioral-evidence/1") ev_invalid = 1; nsch++ }
                        else if (k == "court_run_id") { if (ev_run_id != "" || v !~ /^[A-Za-z0-9_.-]+$/) ev_invalid = 1; ev_run_id = v }
                        else if (k == "court_started_at") { if (ev_started_set || v !~ /^[0-9]+$/) ev_invalid = 1; ev_started = v + 0; ev_started_set = 1 }
                        else if (k == "court_completed_at") { if (ev_completed_set || v !~ /^[0-9]+$/) ev_invalid = 1; ev_completed = v + 0; ev_completed_set = 1 }
                        else if (k == "court_script_sha256") { if (ev_script != "" || v !~ /^[0-9a-f]+$/ || length(v) != 64) ev_invalid = 1; ev_script = v }
                        else if (k == "manifest_sha256") { if (ev_manifest != "" || v !~ /^[0-9a-f]+$/ || length(v) != 64) ev_invalid = 1; ev_manifest = v }
                        else ev_invalid = 1
                    }
                }
                rc = (getline line < path)
                if (rc <= 0) break
            }
            close(path)
            if (nsch != 1 || nsum != 1 || nr < 1 || ev_run_id == "" || !ev_started_set || !ev_completed_set || ev_script == "" || ev_manifest == "") ev_invalid = 1
            if (nsum == 1 && (sum_rows != nr || sum_pass != passn || sum_open != opn)) ev_invalid = 1
            if (ev_invalid) { ev_state = "invalid"; return }
            if (ev_script != script_sha || ev_manifest != msha) { ev_state = "forged"; return }
            if (ev_completed < ev_started || ev_completed > now + 60 || (now - ev_completed) > max_age) { ev_state = "stale"; return }
            ev_state = "valid"
        }
        function provenance_reason(k, rv, pv,    ro, po) {
            if (ev_state == "missing") return "required_behavior_provenance_missing"
            if (ev_state == "stale") return "required_behavior_provenance_stale"
            if (ev_state != "valid") return "required_behavior_provenance_mismatch"
            if (run_ref == "-" || run_pks == "-" || run_ref != ev_run_id || run_pks != ev_run_id) return "required_behavior_provenance_mismatch"
            if (!(k in ev_row) || ev_status[k] != "PASS") return "required_behavior_provenance_mismatch"
            ro = behavior_outcome(rv); po = behavior_outcome(pv)
            if (ro == "" || po == "" || ro != po || !outcome_allowed(ro, marg[k])) return "required_behavior_provenance_mismatch"
            if (ev_outcome[k] != ro || ev_ref[k] != rv || ev_pks[k] != pv) return "required_behavior_provenance_mismatch"
            return ""
        }
        function field_val(fld, key,    a) {
            if (split(fld, a, "=") != 2) fail_out("malformed_count_field:" key)
            if (a[1] != key) fail_out("unexpected_count_field:" key)
            if (a[2] !~ /^[0-9]+$/) fail_out("non_numeric_count:" key)
            return a[2] + 0
        }
        function field_text(fld, key,    a, i) {
            i = index(fld, "=")
            if (i <= 1) fail_out("malformed_text_field:" key)
            if (substr(fld, 1, i - 1) != key) fail_out("unexpected_text_field:" key)
            return substr(fld, i + 1)
        }
        function behavior_outcome(v,    rest, i) {
            if (v !~ /^verified:/) return ""
            rest = substr(v, 10)
            i = index(rest, ":")
            if (i > 0) return substr(rest, 1, i - 1)
            return rest
        }
        function outcome_allowed(o, arg,    parts, n, i) {
            if (arg == "") return 0
            n = split(arg, parts, ",")
            for (i = 1; i <= n; i++) if (o == parts[i]) return 1
            return 0
        }
        function expected_status(cat, kind, arg, rv, pv,    ro, po) {
            if (rv == "unknown" || pv == "unknown") return "UNKNOWN"
            if (cat == "pikes_advantage" && rv == "not_applicable_no_worker_architecture" && pv ~ /^supported/) return "ARCHITECTURAL_DIFFERENCE"
            if (rv == "missing" || pv == "missing" || rv == "" || pv == "") return "DIFF"
            if (kind == "exact") return (rv == pv ? "MATCH" : "DIFF")
            if (kind == "version_ge") {
                if (rv !~ /^[0-9]+$/ || pv !~ /^[0-9]+$/) return "DIFF"
                if ((rv + 0) < (arg + 0) || (pv + 0) < (arg + 0)) return "DIFF"
                return "MATCH"
            }
            if (kind == "behavioral") {
                if (rv !~ /^verified:[A-Za-z0-9_.+\/-]+(:[A-Za-z0-9_.+\/-]+)?$/) return "DIFF"
                if (pv !~ /^verified:[A-Za-z0-9_.+\/-]+(:[A-Za-z0-9_.+\/-]+)?$/) return "DIFF"
                ro = behavior_outcome(rv); po = behavior_outcome(pv)
                if (ro == "" || po == "") return "DIFF"
                if (!outcome_allowed(ro, arg) || !outcome_allowed(po, arg)) return "DIFF"
                return (ro == po ? "MATCH" : "DIFF")
            }
            return "DIFF"
        }
        function failure_reason(kind, arg, rv, pv, st) {
            if (st == "UNKNOWN") return "required_unknown"
            if (st == "ARCHITECTURAL_DIFFERENCE") return "required_architectural_difference"
            if (kind == "version_ge") {
                if (pv ~ /^[0-9]+$/ && (pv + 0) < (arg + 0)) return "required_version_below_requirement"
                if (rv !~ /^[0-9]+$/ || pv !~ /^[0-9]+$/) return "required_version_unparseable"
                return "required_diff"
            }
            if (kind == "behavioral") {
                if (rv !~ /^verified:/ || pv !~ /^verified:/) return "required_behavior_not_proven"
                if (rv !~ /^verified:[A-Za-z0-9_.+\/-]+(:[A-Za-z0-9_.+\/-]+)?$/ || pv !~ /^verified:[A-Za-z0-9_.+\/-]+(:[A-Za-z0-9_.+\/-]+)?$/) return "required_behavior_not_proven"
                ro = behavior_outcome(rv); po = behavior_outcome(pv)
                if (ro == "" || po == "") return "required_behavior_not_proven"
                if (ro != po) return "required_behavior_diff"
                if (!outcome_allowed(ro, arg)) return "required_behavior_not_proven"
                return "required_behavior_diff"
            }
            if (st == "DIFF") return "required_diff"
            return "required_nonmatch"
        }
        BEGIN {
            FS = "\t"
            valid_cat["required_omarchy"] = 1
            valid_cat["required_app_interop"] = 1
            valid_cat["optional"] = 1
            valid_cat["intentional_exclusion"] = 1
            valid_cat["pikes_advantage"] = 1
            cat_order[1] = "required_omarchy"
            cat_order[2] = "required_app_interop"
            cat_order[3] = "optional"
            cat_order[4] = "intentional_exclusion"
            cat_order[5] = "pikes_advantage"
            parse_manifest(manifest)
            if (mreq_total < 1) fail_out("manifest_has_no_required_for_gate_rows")
            ev_state = "missing"
            parse_evidence(ev)
            n_schema = 0; n_summary = 0; n_inc = 0; n_ref_role = 0; n_pks_role = 0
            n_run_ref = 0; n_run_pks = 0
            n_rows = 0; n_cat_lines = 0
            t_match = 0; t_diff = 0; t_unknown = 0; t_arch = 0
            n_manifest_missing = 0
            line = ""
            while ((getline line < cmp) > 0) {
                if (line == "") fail_out("malformed_blank_line_in_compare")
                if (line ~ /^schema=/) {
                    if (line != "schema=compat-compare/4") fail_out("compare_schema_mismatch")
                    n_schema++; continue
                }
                if (line ~ /^reference_role=/) {
                    if (line != "reference_role=reference") fail_out("compare_reference_role_mismatch")
                    n_ref_role++; continue
                }
                if (line ~ /^pikes_role=/) {
                    if (line != "pikes_role=pikes") fail_out("compare_pikes_role_mismatch")
                    n_pks_role++; continue
                }
                if (line ~ /^classification_manifest=/) continue
                if (line ~ /^classification_schema=/) {
                    if (line != "classification_schema=compat-requirements/3") fail_out("compare_classification_schema_mismatch")
                    continue
                }
                if (line ~ /^manifest_sha256=/) {
                    if (line != "manifest_sha256=" msha) fail_out("compare_manifest_sha256_mismatch")
                    continue
                }
                if (line ~ /^behavioral_court_run_reference=/) {
                    run_ref = substr(line, length("behavioral_court_run_reference=") + 1)
                    if (run_ref != "-" && run_ref !~ /^[A-Za-z0-9_.-]+$/) fail_out("malformed_compare_provenance")
                    n_run_ref++; continue
                }
                if (line ~ /^behavioral_court_run_pikes=/) {
                    run_pks = substr(line, length("behavioral_court_run_pikes=") + 1)
                    if (run_pks != "-" && run_pks !~ /^[A-Za-z0-9_.-]+$/) fail_out("malformed_compare_provenance")
                    n_run_pks++; continue
                }
                n = split(line, f, "\t")
                if (f[1] == "row") {
                    if (n != 8) fail_out("malformed_compare_row")
                    k = f[2]; cat = f[3]; gate = f[4]; pred = f[5]; rv = f[6]; pv = f[7]; st = f[8]
                    if (k !~ /^[A-Za-z_][A-Za-z0-9_.-]*$/) fail_out("invalid_row_key")
                    if (k in seen_row) fail_out("duplicate_compare_row:" k)
                    seen_row[k] = 1
                    if (!(cat in valid_cat) && cat != "UNCLASSIFIED") fail_out("invalid_row_category:" k)
                    if (gate != "yes" && gate != "no") fail_out("invalid_row_gate_flag:" k)
                    if (st != "MATCH" && st != "DIFF" && st != "UNKNOWN" && st != "ARCHITECTURAL_DIFFERENCE") fail_out("invalid_row_status:" k)
                    if (rv == "" || pv == "") fail_out("empty_row_value:" k)
                    if (rv != "missing" && rv !~ /^[A-Za-z0-9_.:+\/-]+$/) fail_out("malformed_row_value:" k)
                    if (pv != "missing" && pv !~ /^[A-Za-z0-9_.:+\/-]+$/) fail_out("malformed_row_value:" k)
                    if (k in mcat) {
                        if (pred != mpred[k]) fail_out("row_predicate_manifest_mismatch:" k)
                        if (cat != mcat[k]) fail_out("row_category_manifest_mismatch:" k)
                        if (gate != mgate[k]) fail_out("row_gate_manifest_mismatch:" k)
                        kind = mkind[k]; arg = marg[k]
                    } else {
                        if (cat != "UNCLASSIFIED") fail_out("unlisted_row_not_unclassified:" k)
                        if (gate != "no") fail_out("unlisted_row_gate_flag_invalid:" k)
                        if (pred != "unclassified") fail_out("unlisted_row_predicate_invalid:" k)
                        kind = "exact"; arg = ""
                    }
                    if (st != expected_status(cat, kind, arg, rv, pv)) fail_out("inconsistent_row_status:" k)
                    r_key[++n_rows] = k
                    r_cat[k] = cat; r_gate[k] = gate; r_rv[k] = rv; r_pv[k] = pv; r_st[k] = st
                    if (st == "MATCH") t_match++
                    else if (st == "DIFF") t_diff++
                    else if (st == "UNKNOWN") t_unknown++
                    else if (st == "ARCHITECTURAL_DIFFERENCE") t_arch++
                    if (cat in valid_cat) {
                        c_rows[cat]++
                        if (st == "MATCH") c_match[cat]++
                        else if (st == "DIFF") c_diff[cat]++
                        else if (st == "UNKNOWN") c_unknown[cat]++
                        else if (st == "ARCHITECTURAL_DIFFERENCE") c_arch[cat]++
                        if (gate == "yes") c_gate[cat]++
                    } else {
                        unclassified_rows++
                    }
                } else if (f[1] == "category") {
                    if (n != 8) fail_out("malformed_category_line")
                    cname = f[2]
                    if (!(cname in valid_cat)) fail_out("invalid_category_line")
                    if (cname in cat_seen) fail_out("duplicate_category_line:" cname)
                    cat_seen[cname] = 1; n_cat_lines++
                    cat_l_rows[cname] = field_val(f[3], "rows")
                    cat_l_match[cname] = field_val(f[4], "match")
                    cat_l_diff[cname] = field_val(f[5], "diff")
                    cat_l_unknown[cname] = field_val(f[6], "unknown")
                    cat_l_arch[cname] = field_val(f[7], "architectural_difference")
                    cat_l_gate[cname] = field_val(f[8], "required_for_gate")
                } else if (f[1] == "incompleteness") {
                    if (n != 9) fail_out("malformed_incompleteness_line")
                    n_inc++
                    inc_unclassified = field_val(f[2], "unclassified")
                    inc_unclassified_rows = field_text(f[3], "unclassified_rows")
                    inc_missing_required = field_val(f[4], "missing_required")
                    inc_missing_rows = field_text(f[5], "missing_required_rows")
                    if (f[6] != "empty_observation=no" || f[7] != "malformed=no" || f[8] != "duplicate_keys=no" || f[9] != "schema_match=yes") fail_out("inconsistent_incompleteness_flags")
                } else if (f[1] == "summary") {
                    if (n != 6) fail_out("malformed_summary_line")
                    n_summary++
                    sum_rows = field_val(f[2], "rows")
                    sum_match = field_val(f[3], "match")
                    sum_diff = field_val(f[4], "diff")
                    sum_unknown = field_val(f[5], "unknown")
                    sum_arch = field_val(f[6], "architectural_difference")
                } else {
                    fail_out("unknown_compare_line")
                }
            }
            close(cmp)
            if (n_schema != 1) fail_out("missing_or_duplicate_compare_schema")
            if (n_ref_role != 1 || n_pks_role != 1) fail_out("missing_or_duplicate_compare_roles")
            if (n_run_ref != 1 || n_run_pks != 1) fail_out("missing_or_duplicate_compare_provenance")
            if (n_summary != 1) fail_out("missing_or_duplicate_summary")
            if (n_inc != 1) fail_out("missing_or_duplicate_incompleteness")
            if (n_cat_lines != 5) fail_out("missing_or_duplicate_category_lines")
            if (n_rows < 1) fail_out("empty_compare_rows")
            if (sum_rows != n_rows || sum_match != t_match || sum_diff != t_diff || sum_unknown != t_unknown || sum_arch != t_arch) fail_out("inconsistent_summary_counts")
            if (inc_unclassified != unclassified_rows) fail_out("inconsistent_unclassified_count")
            for (i = 1; i <= 5; i++) {
                c = cat_order[i]
                if (!(c in cat_seen)) fail_out("missing_category_line:" c)
                if (cat_l_rows[c] != c_rows[c] + 0) fail_out("inconsistent_category_rows:" c)
                if (cat_l_match[c] != c_match[c] + 0) fail_out("inconsistent_category_match:" c)
                if (cat_l_diff[c] != c_diff[c] + 0) fail_out("inconsistent_category_diff:" c)
                if (cat_l_unknown[c] != c_unknown[c] + 0) fail_out("inconsistent_category_unknown:" c)
                if (cat_l_arch[c] != c_arch[c] + 0) fail_out("inconsistent_category_arch:" c)
                if (cat_l_gate[c] != c_gate[c] + 0) fail_out("inconsistent_category_gate:" c)
            }
            missing_observed = 0
            for (mi = 1; mi <= mcount; mi++) {
                k = mlist[mi]
                if (mgate[k] != "yes") continue
                if (!(k in seen_row)) missing_observed++
                else if (r_rv[k] == "missing" || r_pv[k] == "missing") missing_observed++
            }
            if (inc_missing_required != missing_observed) fail_out("inconsistent_missing_required_count")

            # Gate evaluation: required rows must MATCH; unclassified and
            # missing required rows fail; optional/intentional/pikes advantage
            # non-match is reported but never gates.
            required_total = mreq_total
            req_match = 0; req_fail = 0; req_missing_value = 0; missing_manifest = 0
            n_fail = 0; n_missing = 0; n_unclass = 0; n_ng = 0
            opt_nonmatch = 0; int_nonmatch = 0; pikes_nonmatch = 0; other_nonmatch = 0
            req_exact = 0; req_version_ge = 0; req_behavioral = 0
            behavioral_proven = 0; behavioral_not_proven = 0; behavioral_provenance_failed = 0
            for (mi = 1; mi <= mcount; mi++) {
                k = mlist[mi]
                if (mgate[k] != "yes") continue
                kind = mkind[k]; arg = marg[k]; pred = mpred[k]
                if (kind == "exact") req_exact++
                else if (kind == "version_ge") req_version_ge++
                else if (kind == "behavioral") req_behavioral++
                if (!(k in seen_row)) {
                    missing_manifest++
                    miss_key[++n_missing] = k
                    if (kind == "behavioral") behavioral_not_proven++
                    continue
                }
                cat = r_cat[k]; rv = r_rv[k]; pv = r_pv[k]; st = r_st[k]
                if (rv == "missing" || pv == "missing") {
                    req_fail++; req_missing_value++; n_fail++
                    fail_key[n_fail] = k; fail_cat[n_fail] = cat; fail_pred[n_fail] = pred; fail_st[n_fail] = st; fail_rv[n_fail] = rv; fail_pv[n_fail] = pv; fail_reason[n_fail] = "missing_required_value"
                    if (kind == "behavioral") behavioral_not_proven++
                } else if (st != "MATCH") {
                    req_fail++; n_fail++
                    fail_key[n_fail] = k; fail_cat[n_fail] = cat; fail_pred[n_fail] = pred; fail_st[n_fail] = st; fail_rv[n_fail] = rv; fail_pv[n_fail] = pv
                    fail_reason[n_fail] = failure_reason(kind, arg, rv, pv, st)
                    if (kind == "behavioral") behavioral_not_proven++
                } else {
                    if (kind == "behavioral") {
                        pr = provenance_reason(k, rv, pv)
                        if (pr != "") {
                            req_fail++; n_fail++
                            fail_key[n_fail] = k; fail_cat[n_fail] = cat; fail_pred[n_fail] = pred; fail_st[n_fail] = st; fail_rv[n_fail] = rv; fail_pv[n_fail] = pv
                            fail_reason[n_fail] = pr
                            behavioral_not_proven++
                            behavioral_provenance_failed++
                            continue
                        }
                    }
                    req_match++
                    if (kind == "behavioral") behavioral_proven++
                }
            }
            for (i = 1; i <= n_rows; i++) {
                k = r_key[i]; cat = r_cat[k]; st = r_st[k]
                if (cat == "UNCLASSIFIED") {
                    n_unclass++; unclass_key[n_unclass] = k
                    continue
                }
                if (cat ~ /^required_/ && r_gate[k] == "yes") continue
                if (st != "MATCH") {
                    n_ng++; ng_key[n_ng] = k; ng_cat[n_ng] = cat; ng_st[n_ng] = st
                    if (cat == "optional") opt_nonmatch++
                    else if (cat == "intentional_exclusion") int_nonmatch++
                    else if (cat == "pikes_advantage") pikes_nonmatch++
                    else other_nonmatch++
                }
            }
            reason = "none"
            if (req_fail > 0) reason = "required_rows_failed"
            if (missing_manifest > 0) reason = (reason == "none" ? "missing_required_rows" : reason "+missing_required_rows")
            if (n_unclass > 0) reason = (reason == "none" ? "unclassified_rows" : reason "+unclassified_rows")
            failed = (req_fail > 0 || missing_manifest > 0 || n_unclass > 0)
            printf "schema=compat-gate/2\n" > out
            printf "manifest=%s\n", mrel > out
            printf "manifest_schema=compat-requirements/3\n" > out
            printf "manifest_sha256=%s\n", msha > out
            printf "compare_schema=compat-compare/4\n" > out
            printf "validation=PASS\n" > out
            printf "required_total=%d\n", required_total > out
            printf "required_match=%d\n", req_match > out
            printf "required_failed=%d\n", req_fail > out
            printf "required_missing_value=%d\n", req_missing_value > out
            printf "required_exact=%d\n", req_exact > out
            printf "required_version_ge=%d\n", req_version_ge > out
            printf "required_behavioral=%d\n", req_behavioral > out
            printf "behavioral_proven=%d\n", behavioral_proven > out
            printf "behavioral_not_proven=%d\n", behavioral_not_proven > out
            printf "behavioral_provenance_failed=%d\n", behavioral_provenance_failed > out
            printf "behavioral_provenance_evidence=%s\n", ev_state > out
            printf "behavioral_evidence_run_id=%s\n", (ev_state == "valid" ? ev_run_id : "-") > out
            printf "missing_required_rows=%d\n", missing_manifest > out
            printf "unclassified_rows=%d\n", n_unclass > out
            printf "optional_nonmatch=%d\n", opt_nonmatch > out
            printf "intentional_exclusion_nonmatch=%d\n", int_nonmatch > out
            printf "pikes_advantage_nonmatch=%d\n", pikes_nonmatch > out
            printf "other_non_gating_nonmatch=%d\n", other_nonmatch > out
            printf "summary\trows=%d\tmatch=%d\tdiff=%d\tunknown=%d\tarchitectural_difference=%d\n", n_rows, t_match, t_diff, t_unknown, t_arch > out
            for (i = 1; i <= 5; i++) {
                c = cat_order[i]
                printf "category\t%s\trows=%d\tmatch=%d\tdiff=%d\tunknown=%d\tarchitectural_difference=%d\trequired_for_gate=%d\n", \
                    c, c_rows[c] + 0, c_match[c] + 0, c_diff[c] + 0, c_unknown[c] + 0, c_arch[c] + 0, c_gate[c] + 0 > out
            }
            for (i = 1; i <= n_fail; i++) {
                printf "failed\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n", fail_key[i], fail_cat[i], "yes", fail_pred[i], fail_st[i], fail_rv[i], fail_pv[i], fail_reason[i] > out
            }
            for (i = 1; i <= n_missing; i++) {
                printf "missing_required\t%s\t%s\tboth\n", miss_key[i], (miss_key[i] in mcat ? mcat[miss_key[i]] : "UNCLASSIFIED") > out
            }
            for (i = 1; i <= n_unclass; i++) {
                printf "unclassified\t%s\t%s\n", unclass_key[i], r_st[unclass_key[i]] > out
            }
            for (i = 1; i <= n_ng; i++) {
                printf "non_gating\t%s\t%s\t%s\n", ng_key[i], ng_cat[i], ng_st[i] > out
            }
            if (failed) {
                printf "status=FAIL\n" > out
                printf "reason=%s\n", reason > out
                close(out)
                exit 1
            }
            printf "status=PASS\n" > out
            printf "reason=none\n" > out
            close(out)
            exit 0
        }
    '; then
        if [ ! -s "$_ge_out" ] || ! grep -q '^status=' "$_ge_out" 2>/dev/null; then
            printf 'schema=compat-gate/2\nmanifest=%s\nmanifest_schema=compat-requirements/3\nmanifest_sha256=%s\nvalidation=FAIL\nstatus=FAIL\nreason=validation_failed\ndetail=gate_evaluator_error\n' \
                "$MANIFEST_REL" "$_ge_msha" > "$_ge_out"
        fi
        return 1
    fi
    return 0
}

run_gate() {
    _g_ref="$1"; _g_pks="$2"; _g_dir="$3"; _g_manifest="${4:-$MANIFEST_PATH}"; _g_ev="${5:-}"
    mkdir -p "$_g_dir"
    _g_cmp="$_g_dir/compare.txt"; _g_gate="$_g_dir/gate.txt"
    _g_msha="$(sha256_of "$_g_manifest")"
    if [ ! -f "$_g_ref" ] || [ ! -f "$_g_pks" ] || [ ! -f "$_g_manifest" ]; then
        {
            printf 'schema=compat-gate/2\n'
            printf 'manifest=%s\n' "$MANIFEST_REL"
            printf 'manifest_sha256=%s\n' "$_g_msha"
            printf 'validation=FAIL\nstatus=FAIL\nreason=missing_input\n'
        } > "$_g_gate"
        return 1
    fi
    _g_cmp_rc=0
    compare_observations "$_g_ref" "$_g_pks" "$_g_cmp" "$_g_manifest" || _g_cmp_rc=$?
    if [ "$_g_cmp_rc" != "0" ]; then
        _g_err="$(awk -F= '$1 == "error" { print $2; exit }' "$_g_cmp" 2>/dev/null || true)"
        {
            printf 'schema=compat-gate/2\n'
            printf 'manifest=%s\nmanifest_schema=compat-requirements/3\nmanifest_sha256=%s\n' "$MANIFEST_REL" "$_g_msha"
            printf 'compare_schema=compat-compare/4\nvalidation=FAIL\nstatus=FAIL\nreason=observation_validation_failed\ndetail=%s\n' "${_g_err:-compare_failed}"
        } > "$_g_gate"
        return 1
    fi
    _g_script_sha="$(sha256_of /pikes/lab/compat_behavior_court.sh)"
    _g_rc=0
    gate_evaluate "$_g_cmp" "$_g_manifest" "$_g_gate" "$_g_msha" "$_g_ev" "$(date +%s)" "$_g_script_sha" || _g_rc=$?
    return "$_g_rc"
}

# Generate a complete gate self-test observation pair derived from the tracked
# manifest. Modes: pass, req_diff, req_version_match, req_version_incompatible,
# req_behavior_presence_only, req_behavior_match, req_behavior_diff,
# req_behavior_both_timeout, req_behavior_both_error, req_behavior_both_fail,
# req_config_equiv, req_config_diff, req_unknown, req_missing_one,
# req_missing_both, optional_diff, unclassified.
gate_fixture_gen() {
    _gm="$1"; _gr="$2"; _gp="$3"; _runid="${4:-bc-selftest-$_gm}"
    awk -F '\t' -v mode="$_gm" -v ref="$_gr" -v pks="$_gp" -v runid="$_runid" '
        function first_allowed(arg,    p, n) { n = split(arg, p, ","); return p[1] }
        BEGIN {
            printf "schema=compat-observation/2\nrole=reference\nreference=gate-selftest-fixture-not-hyprland-evidence\nbehavioral_court_run=%s\n", runid > ref
            printf "schema=compat-observation/2\nrole=pikes\nreference=gate-selftest-fixture-not-pikes-evidence\nbehavioral_court_run=%s\n", runid > pks
        }
        /^#/ || /^[[:space:]]*$/ { next }
        /^schema=/ { next }
        {
            k = $1; cat = $2; gate = $3; pred = $4
            np = split(pred, pp, ":"); kind = pp[1]; arg = (np == 2 ? pp[2] : ""); argn = (kind == "version_ge" ? arg + 0 : 0)
            if (cat == "pikes_advantage") { rv = "not_applicable_no_worker_architecture"; pv = "supported_preserves_client_connection" }
            else if (kind == "exact") { rv = "v"; pv = "v" }
            else if (kind == "version_ge") { rv = argn + 1; pv = argn }
            else if (kind == "behavioral") { a = first_allowed(arg); rv = "verified:" a ":reference-mechanism"; pv = "verified:" a ":pikes-mechanism" }
            if (mode == "req_diff" && k == "protocol.wl_compositor" && kind == "version_ge") pv = (argn > 0 ? argn - 1 : 0)
            if (mode == "req_version_match" && k == "protocol.wl_compositor" && kind == "version_ge") { rv = argn + 2; pv = argn }
            if (mode == "req_version_incompatible" && k == "protocol.wl_compositor" && kind == "version_ge") { rv = argn + 2; pv = (argn > 0 ? argn - 1 : 0) }
            if (mode == "req_unknown" && k == "protocol.wl_compositor") pv = "unknown"
            if (mode == "req_behavior_presence_only" && k == "config.accepted" && kind == "behavioral") pv = "presence_only:global_only"
            if (mode == "req_behavior_match" && kind == "behavioral") { a = first_allowed(arg); rv = "verified:" a ":reference-mechanism"; pv = "verified:" a ":pikes-mechanism" }
            if (mode == "req_behavior_diff" && k == "config.accepted" && kind == "behavioral") { a = first_allowed(arg); rv = "verified:" a ":reference-mechanism"; pv = "verified:different:pikes-mechanism" }
            if (mode == "req_config_equiv" && k == "config.accepted" && kind == "behavioral") { rv = "verified:accepted:hyprland-lua-subset"; pv = "verified:accepted:pikes-translation" }
            if (mode == "req_config_diff" && k == "config.accepted" && kind == "behavioral") { rv = "verified:accepted:hyprland-lua-subset"; pv = "verified:rejected:pikes-none" }
            if (mode == "req_behavior_both_timeout" && kind == "behavioral") { rv = "verified:timeout:reference-mechanism"; pv = "verified:timeout:pikes-mechanism" }
            if (mode == "req_behavior_both_error" && kind == "behavioral") { rv = "verified:error:reference-mechanism"; pv = "verified:error:pikes-mechanism" }
            if (mode == "req_behavior_both_fail" && kind == "behavioral") { rv = "verified:fail:reference-mechanism"; pv = "verified:fail:pikes-mechanism" }
            if (mode == "optional_diff" && (cat == "optional" || cat == "intentional_exclusion")) {
                if (kind == "exact") pv = "v2"
                else if (kind == "version_ge") pv = (argn > 0 ? argn - 1 : 0)
                else if (kind == "behavioral") pv = "verified:fail:fixture"
            }
            if (mode == "req_missing_one" && k == "protocol.wl_compositor") { printf "%s=%s\n", k, rv > ref; next }
            if (mode == "req_missing_both" && k == "protocol.wl_compositor") next
            printf "%s=%s\n", k, rv > ref
            printf "%s=%s\n", k, pv > pks
        }
        END {
            if (mode == "unclassified") {
                printf "protocol.unclassified_future=1\n" > ref
                printf "protocol.unclassified_future=1\n" > pks
            }
            close(ref); close(pks)
        }
    ' "$MANIFEST_PATH"
}

# Build a paired behavioral-court evidence artifact (`compat-behavioral-evidence/1`)
# from the generated observation pair for gate self-tests. Harness-contract only.
gate_evidence_gen() {
    _ge_mode="$1"; _ge_r="$2"; _ge_p="$3"; _ge_out_ev="$4"; _ge_runid="$5"; _ge_completed="${6:-$(date +%s)}"; _ge_started="${7:-$_ge_completed}"
    _ev_msha="$(sha256_of "$MANIFEST_PATH")"
    _ev_ssha="$(sha256_of /pikes/lab/compat_behavior_court.sh)"
    awk -F '\t' -v mode="$_ge_mode" -v reffile="$_ge_r" -v pksfile="$_ge_p" -v out="$_ge_out_ev" \
        -v runid="$_ge_runid" -v started="$_ge_started" -v completed="$_ge_completed" \
        -v msha="$_ev_msha" -v ssha="$_ev_ssha" -v manifest="$MANIFEST_PATH" '
        function allowed(o, arg,    p, n, i) { n = split(arg, p, ","); for (i = 1; i <= n; i++) if (o == p[i]) return 1; return 0 }
        function outcome(v,    rest, i) { if (v !~ /^verified:/) return ""; rest = substr(v, 10); i = index(rest, ":"); if (i > 0) return substr(rest, 1, i - 1); return rest }
        function load_obs(path, arr,    line, i, k, v) {
            while ((getline line < path) > 0) {
                i = index(line, "=")
                if (i > 1) {
                    k = substr(line, 1, i - 1); v = substr(line, i + 1)
                    if (k !~ /^(schema|role|reference|observation|behavioral_court_run)$/) arr[k] = v
                }
            }
            close(path)
        }
        BEGIN {
            load_obs(reffile, rv); load_obs(pksfile, pv)
            printf "schema=compat-behavioral-evidence/1\ncourt_run_id=%s\ncourt_started_at=%s\ncourt_completed_at=%s\ncourt_script_sha256=%s\nmanifest_sha256=%s\n", runid, started, completed, ssha, msha > out
            rows = 0; pass = 0; open = 0
            while ((getline line < manifest) > 0) {
                if (line ~ /^#/ || line ~ /^[[:space:]]*$/ || line ~ /^schema=/) continue
                n = split(line, f, "\t")
                if (n != 5) continue
                k = f[1]; pred = f[4]
                np = split(pred, pp, ":")
                if (pp[1] != "behavioral" || np != 2) continue
                arg = pp[2]
                st = "OPEN"; outv = "-"; rvv = "-"; pvv = "-"
                if ((k in rv) && (k in pv)) {
                    ro = outcome(rv[k]); po = outcome(pv[k])
                    if (rv[k] ~ /^verified:/ && pv[k] ~ /^verified:/ && ro != "" && ro == po && allowed(ro, arg)) {
                        st = "PASS"; outv = ro; rvv = rv[k]; pvv = pv[k]
                    }
                }
                if (st == "PASS") pass++; else open++
                rows++
                printf "row\t%s\t%s\t%s\t%s\t%s\n", k, st, outv, rvv, pvv > out
            }
            close(manifest)
            printf "summary\trows=%d\tpass=%d\topen=%d\n", rows, pass, open > out
            close(out)
        }
    '
}

# Gate self-test matrix (a)-(g) + report validation: harness-contract only.
run_gate_self_test() {
    _gst="$OUT/gate-self-test"
    mkdir -p "$_gst/cases"
    : > "$_gst/results.txt"
    _ok=1
    _gst_case() {
        _name="$1"; _expect="$2"; _ref="$3"; _pks="$4"; _detail="${5:-}"; _manifest="${6:-$MANIFEST_PATH}"; _evidence="${7:-}"
        _dir="$_gst/cases/$_name"
        mkdir -p "$_dir"
        _rc=0
        run_gate "$_ref" "$_pks" "$_dir" "$_manifest" "$_evidence" || _rc=$?
        _status="$(awk -F= '$1 == "status" { print $2; exit }' "$_dir/gate.txt" 2>/dev/null || true)"
        _reason="$(awk -F= '$1 == "reason" { print $2; exit }' "$_dir/gate.txt" 2>/dev/null || true)"
        printf 'case=%s expect=%s gate_rc=%s status=%s reason=%s\n' "$_name" "$_expect" "$_rc" "${_status:-none}" "${_reason:-none}" >> "$_gst/results.txt"
        if [ "$_expect" = "PASS" ]; then
            if [ "$_rc" != "0" ] || [ "$_status" != "PASS" ]; then
                log "gate-self-test: case $_name expected PASS got rc=$_rc status=${_status:-none}"
                _ok=0
            fi
        else
            if [ "$_rc" = "0" ] || [ "$_status" != "FAIL" ]; then
                log "gate-self-test: case $_name expected FAIL got rc=$_rc status=${_status:-none}"
                _ok=0
            fi
        fi
        if [ -n "$_detail" ]; then
            if ! grep -q -- "$_detail" "$_dir/gate.txt" 2>/dev/null; then
                log "gate-self-test: case $_name missing expected detail $_detail"
                _ok=0
            fi
        fi
    }
    _now="$(date +%s)"
    for _c in pass req_diff req_version_match req_version_incompatible req_behavior_presence_only req_behavior_match req_behavior_diff req_behavior_both_timeout req_behavior_both_error req_behavior_both_fail req_config_equiv req_config_diff req_unknown req_missing_one req_missing_both optional_diff unclassified; do
        mkdir -p "$_gst/cases/$_c"
        _runid="bc-selftest-${_c}-$$"
        gate_fixture_gen "$_c" "$_gst/cases/$_c/ref.txt" "$_gst/cases/$_c/pks.txt" "$_runid"
        gate_evidence_gen "$_c" "$_gst/cases/$_c/ref.txt" "$_gst/cases/$_c/pks.txt" "$_gst/cases/$_c/evidence.txt" "$_runid" "$_now"
        _exp=FAIL; _detail=""
        case "$_c" in
            pass|optional_diff|req_version_match|req_behavior_match|req_config_equiv) _exp=PASS ;;
            req_version_incompatible) _detail=required_version_below_requirement ;;
            req_behavior_presence_only) _detail=required_behavior_not_proven ;;
            req_behavior_both_timeout|req_behavior_both_error|req_behavior_both_fail) _detail=required_behavior_not_proven ;;
            req_behavior_diff) _detail=required_behavior_diff ;;
            req_config_diff) _detail=required_behavior_diff ;;
        esac
        _gst_case "$_c" "$_exp" "$_gst/cases/$_c/ref.txt" "$_gst/cases/$_c/pks.txt" "$_detail" "$MANIFEST_PATH" "$_gst/cases/$_c/evidence.txt"
    done
    _base_ref="$_gst/cases/pass/ref.txt"
    _base_pks="$_gst/cases/pass/pks.txt"
    _pass_ev="$_gst/cases/pass/evidence.txt"
    _script_sha="$(sha256_of /pikes/lab/compat_behavior_court.sh)"
    _msha="$(sha256_of "$MANIFEST_PATH")"
    # (d) empty observation set -> FAIL
    mkdir -p "$_gst/cases/empty"
    printf 'schema=compat-observation/2\nrole=pikes\nreference=gate-selftest-empty\n' > "$_gst/cases/empty/pks.txt"
    _gst_case empty FAIL "$_base_ref" "$_gst/cases/empty/pks.txt" "" "$MANIFEST_PATH" "$_pass_ev"
    # (e) truncated/malformed/schema mismatch/duplicate/missing role -> FAIL
    mkdir -p "$_gst/cases/schema_mismatch" "$_gst/cases/malformed" "$_gst/cases/duplicate_key" "$_gst/cases/missing_role" "$_gst/cases/truncated"
    sed 's/^schema=.*/schema=compat-observation\/999/' "$_base_pks" > "$_gst/cases/schema_mismatch/pks.txt"
    _gst_case schema_mismatch FAIL "$_base_ref" "$_gst/cases/schema_mismatch/pks.txt" "" "$MANIFEST_PATH" "$_pass_ev"
    { cat "$_base_pks"; printf 'truncated_no_equals\n'; } > "$_gst/cases/malformed/pks.txt"
    _gst_case malformed FAIL "$_base_ref" "$_gst/cases/malformed/pks.txt" "" "$MANIFEST_PATH" "$_pass_ev"
    { cat "$_base_pks"; printf 'protocol.wl_compositor=v\n'; } > "$_gst/cases/duplicate_key/pks.txt"
    _gst_case duplicate_key FAIL "$_base_ref" "$_gst/cases/duplicate_key/pks.txt" "" "$MANIFEST_PATH" "$_pass_ev"
    grep -v '^role=' "$_base_pks" > "$_gst/cases/missing_role/pks.txt"
    _gst_case missing_role FAIL "$_base_ref" "$_gst/cases/missing_role/pks.txt" "" "$MANIFEST_PATH" "$_pass_ev"
    head -n 4 "$_base_pks" > "$_gst/cases/truncated/pks.txt"
    _gst_case truncated FAIL "$_base_ref" "$_gst/cases/truncated/pks.txt" "" "$MANIFEST_PATH" "$_pass_ev"
    # Provenance/freshness: static comparison report alone (no evidence), stale,
    # forged script/row/run-id and static observation metadata must FAIL; fresh
    # matching paired-court evidence is accepted (pass case above).
    _gst_case provenance_missing FAIL "$_base_ref" "$_base_pks" "required_behavior_provenance_missing"
    sed -e "s/^court_completed_at=.*/court_completed_at=$((_now - 100000))/" \
        -e "s/^court_started_at=.*/court_started_at=$((_now - 100100))/" \
        "$_pass_ev" > "$_gst/cases/provenance_missing/stale-evidence.txt"
    _gst_case provenance_stale FAIL "$_base_ref" "$_base_pks" "required_behavior_provenance_stale" "$MANIFEST_PATH" "$_gst/cases/provenance_missing/stale-evidence.txt"
    sed 's/^court_script_sha256=.*/court_script_sha256=0000000000000000000000000000000000000000000000000000000000000000/' \
        "$_pass_ev" > "$_gst/cases/pass/forged-script-evidence.txt"
    _gst_case provenance_forged_script FAIL "$_base_ref" "$_base_pks" "required_behavior_provenance_mismatch" "$MANIFEST_PATH" "$_gst/cases/pass/forged-script-evidence.txt"
    awk -F '\t' -v OFS='\t' '$1 == "row" && $2 == "config.accepted" { $5 = "verified:accepted:forged-mechanism" } { print }' \
        "$_pass_ev" > "$_gst/cases/pass/forged-row-evidence.txt"
    _gst_case provenance_forged_row FAIL "$_base_ref" "$_base_pks" "required_behavior_provenance_mismatch" "$MANIFEST_PATH" "$_gst/cases/pass/forged-row-evidence.txt"
    sed 's/^court_run_id=.*/court_run_id=bc-forged-run-1/' "$_pass_ev" > "$_gst/cases/pass/forged-run-evidence.txt"
    _gst_case provenance_runid_mismatch FAIL "$_base_ref" "$_base_pks" "required_behavior_provenance_mismatch" "$MANIFEST_PATH" "$_gst/cases/pass/forged-run-evidence.txt"
    grep -v '^behavioral_court_run=' "$_base_ref" > "$_gst/cases/pass/static-ref.txt"
    grep -v '^behavioral_court_run=' "$_base_pks" > "$_gst/cases/pass/static-pks.txt"
    _gst_case provenance_static_observation FAIL "$_gst/cases/pass/static-ref.txt" "$_gst/cases/pass/static-pks.txt" "required_behavior_provenance_mismatch" "$MANIFEST_PATH" "$_pass_ev"
    # Inconsistent/truncated compare report must also be rejected by gate_evaluate.
    mkdir -p "$_gst/cases/report_bad_counts" "$_gst/cases/report_truncated"
    awk -F '\t' -v OFS='\t' '$1 == "summary" { $2 = "rows=999" } { print }' \
        "$_gst/cases/pass/compare.txt" > "$_gst/cases/report_bad_counts/compare.txt"
    _rc=0
    gate_evaluate "$_gst/cases/report_bad_counts/compare.txt" "$MANIFEST_PATH" "$_gst/cases/report_bad_counts/gate.txt" "$_msha" "$_pass_ev" "$_now" "$_script_sha" || _rc=$?
    _status="$(awk -F= '$1 == "status" { print $2; exit }' "$_gst/cases/report_bad_counts/gate.txt" 2>/dev/null || true)"
    printf 'case=report_bad_counts expect=FAIL gate_rc=%s status=%s\n' "$_rc" "${_status:-none}" >> "$_gst/results.txt"
    if [ "$_rc" = "0" ] || [ "$_status" != "FAIL" ]; then log "gate-self-test: report_bad_counts expected FAIL"; _ok=0; fi
    awk '$1 != "summary"' "$_gst/cases/pass/compare.txt" > "$_gst/cases/report_truncated/compare.txt"
    _rc=0
    gate_evaluate "$_gst/cases/report_truncated/compare.txt" "$MANIFEST_PATH" "$_gst/cases/report_truncated/gate.txt" "$_msha" "$_pass_ev" "$_now" "$_script_sha" || _rc=$?
    _status="$(awk -F= '$1 == "status" { print $2; exit }' "$_gst/cases/report_truncated/gate.txt" 2>/dev/null || true)"
    printf 'case=report_truncated expect=FAIL gate_rc=%s status=%s\n' "$_rc" "${_status:-none}" >> "$_gst/results.txt"
    if [ "$_rc" = "0" ] || [ "$_status" != "FAIL" ]; then log "gate-self-test: report_truncated expected FAIL"; _ok=0; fi
    # Static structural compare report alone (no paired-court evidence) FAILs.
    _rc=0
    gate_evaluate "$_gst/cases/pass/compare.txt" "$MANIFEST_PATH" "$_gst/cases/provenance_missing/static-gate.txt" "$_msha" "" "$_now" "$_script_sha" || _rc=$?
    _status="$(awk -F= '$1 == "status" { print $2; exit }' "$_gst/cases/provenance_missing/static-gate.txt" 2>/dev/null || true)"
    _detail_static="$(grep -c 'required_behavior_provenance_missing' "$_gst/cases/provenance_missing/static-gate.txt" 2>/dev/null || true)"
    printf 'case=provenance_static_report expect=FAIL gate_rc=%s status=%s\n' "$_rc" "${_status:-none}" >> "$_gst/results.txt"
    if [ "$_rc" = "0" ] || [ "$_status" != "FAIL" ] || [ "$_detail_static" = "0" ]; then log "gate-self-test: static compare report without evidence expected FAIL"; _ok=0; fi
    # Unknown/unsupported predicate in the manifest fails closed.
    mkdir -p "$_gst/cases/unknown_predicate"
    awk -F '\t' -v OFS='\t' '$1 == "protocol.wl_compositor" { $4 = "fuzzy" } { print }' \
        "$MANIFEST_PATH" > "$_gst/cases/unknown_predicate/manifest.tsv"
    _gst_case unknown_predicate FAIL "$_base_ref" "$_base_pks" "manifest_invalid_predicate" "$_gst/cases/unknown_predicate/manifest.tsv" "$_pass_ev"
    if [ "$_ok" = "1" ]; then
        printf 'result=PASS scope=harness-contract-only fixture_backed=yes real_hyprland_execution=no\n' > "$_gst/result.txt"
        receipt "mode=gate-self-test result=PASS scope=harness-contract-only real_hyprland_execution=no"
        return 0
    fi
    printf 'result=FAIL scope=harness-contract-only\n' > "$_gst/result.txt"
    receipt "mode=gate-self-test result=FAIL scope=harness-contract-only"
    return 1
}

# ---------------------------------------------------------------------------
# Real pinned Hyprland container attempt (unprivileged, no devices/network).
# ---------------------------------------------------------------------------
run_reference() {
    _rf="$OUT/reference"
    mkdir -p "$_rf/home" "$_rf/run" "$_rf/tmp" "$_rf/cfg"
    chmod 700 "$_rf/home" "$_rf/run" "$_rf/tmp" || true
    export HOME="$_rf/home"
    export XDG_RUNTIME_DIR="$_rf/run"
    export XDG_CACHE_HOME="$_rf/home/.cache"
    export XDG_CONFIG_HOME="$_rf/home/.config"
    export TMPDIR="$_rf/tmp"
    unset WAYLAND_DISPLAY DISPLAY HYPRLAND_INSTANCE_SIGNATURE || true

    Hyprland --version > "$_rf/hyprland-version.txt" 2>&1 || true
    {
        printf 'uid=%s\n' "$(id -u)"
        printf 'dev_dri=%s\n' "$([ -d /dev/dri ] && echo present || echo absent)"
        printf 'dev_input=%s\n' "$([ -d /dev/input ] && echo present || echo absent)"
        printf 'dev_kvm=%s\n' "$([ -e /dev/kvm ] && echo present || echo absent)"
        printf 'seatd_bin=%s\n' "$(command -v seatd 2>/dev/null || echo missing)"
        printf 'seatd_sock=%s\n' "$([ -S /run/seatd.sock ] && echo present || echo absent)"
        printf 'logind=%s\n' "$([ -S /run/systemd/private ] && echo present || echo absent)"
        printf 'wayland_display=%s\n' "${WAYLAND_DISPLAY-unset}"
        printf 'display=%s\n' "${DISPLAY-unset}"
        printf 'xdg_runtime_dir=%s\n' "${XDG_RUNTIME_DIR-unset}"
        printf 'swrast=%s\n' "$(readlink -f /usr/lib/dri/swrast_dri.so 2>/dev/null || echo missing)"
        printf 'swrast_bytes=%s\n' "$(stat -Lc %s /usr/lib/dri/swrast_dri.so 2>/dev/null || echo 0)"
        printf 'dri_dir_bytes=%s\n' "$(du -sbL /usr/lib/dri 2>/dev/null | awk '{print $1}' || echo 0)"
        printf 'aquamarine_lib=%s\n' "$(ls /usr/lib/libaquamarine.so* 2>/dev/null | head -n1 || echo missing)"
        printf 'egl_vendor=%s\n' "$(cat /usr/share/glvnd/egl_vendor.d/50_mesa.json 2>/dev/null | tr '\n' ' ' || echo missing)"
        printf 'hyprland_files=%s\n' "$(find /usr/share/hyprland -maxdepth 2 2>/dev/null | wc -l)"
        strings /usr/lib/libaquamarine.so.15 2>/dev/null | grep -aE 'Cannot open backend: no allocator available|libseat: failed to open a seat|Requested backend|No backend could be opened|DRM Backend failed' | sort -u | sed 's/^/aquamarine-string=/' || true
        for _d in /usr/lib/dri/*.so; do
            [ -e "$_d" ] && printf 'dri_file=%s:%s\n' "${_d##*/}" "$(stat -Lc %s "$_d" 2>/dev/null || echo 0)"
        done || true
    } > "$_rf/environment.txt"

    cat > "$_rf/cfg/hyprland.lua" <<'EOF'
hl.config({
  misc = {
    disable_hyprland_logo = true,
    disable_splash_rendering = true,
  },
  animations = {
    enabled = false,
  },
  debug = {
    enable_stdout_logs = true,
  },
})
EOF

    Hyprland --verify-config -c "$_rf/cfg/hyprland.lua" > "$_rf/verify-config.txt" 2>&1
    vc_rc=$?
    printf 'verify_config_exit=%s\n' "$vc_rc" >> "$_rf/environment.txt" || true

    set +e
    _stdbuf=""
    command -v stdbuf >/dev/null 2>&1 && _stdbuf="stdbuf -oL -eL"
    # shellcheck disable=SC2086
    timeout -k 2 -s TERM 20 $_stdbuf env \
        HYPRLAND_NO_CRASHREPORTER=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_RT=1 \
        Hyprland --i-am-really-stupid -c "$_rf/cfg/hyprland.lua" > "$_rf/hyprland-run.log" 2>&1 &
    hp=$!
    set -e
    wait "$hp" || exit_code=$?
    exit_code="${exit_code:-0}"
    # Copy any runtime log produced by Hyprland.
    _hlog="$(find "$XDG_RUNTIME_DIR/hypr" -name hyprland.log -type f 2>/dev/null | head -n1 || true)"
    if [ -n "$_hlog" ] && [ -f "$_hlog" ]; then
        cp "$_hlog" "$_rf/hyprland-runtime.log" 2>/dev/null || true
    fi
    _sock=no
    find "$XDG_RUNTIME_DIR" -type s 2>/dev/null | head -n 20 > "$_rf/sockets.txt" || true
    if grep -q 'wayland-' "$_rf/sockets.txt" 2>/dev/null; then _sock=yes; fi
    _err=""
    for _f in "$_rf/hyprland-run.log" "$_rf/hyprland-runtime.log"; do
        [ -f "$_f" ] || continue
        _e="$(grep -aE 'libseat|seatd|DRM Backend failed|no allocator|No backend could be opened|Cannot open backend|couldn.t start|Bailing out|failed to|CBackend::create|std::runtime_error|terminate called' "$_f" 2>/dev/null | head -n3 | tr '\n' ';' | sed 's/;*$//' | cut -c1-400 || true)"
        [ -n "$_e" ] && _err="$_err$_e;"
    done
    _err="$(printf '%s' "$_err" | sed 's/;*$//')"
    {
        printf 'mode=reference-container\n'
        printf 'version=%s\n' "$(head -n1 "$_rf/hyprland-version.txt" 2>/dev/null || echo unknown)"
        printf 'verify_config_exit=%s\n' "$vc_rc"
        printf 'exit_code=%s\n' "$exit_code"
        printf 'wayland_socket=%s\n' "$_sock"
        printf 'dev_dri=%s\n' "$([ -d /dev/dri ] && echo present || echo absent)"
        printf 'seatd_sock=%s\n' "$([ -S /run/seatd.sock ] && echo present || echo absent)"
    } > "$_rf/attempt.txt"
    if [ "$_sock" = "yes" ] && [ "$exit_code" = "0" ]; then
        printf 'result=RAN\n' > "$_rf/result.txt"
        receipt "mode=reference-container result=RAN exit_code=$exit_code wayland_socket=yes"
        return 0
    fi
    printf 'result=BLOCKED\n' > "$_rf/result.txt"
    printf 'reason=%s\n' "${_err:-hyprland_exited_without_wayland_socket}" > "$_rf/blocker.txt"
    receipt "mode=reference-container result=BLOCKED exit_code=$exit_code wayland_socket=$_sock dev_dri=$([ -d /dev/dri ] && echo present || echo absent) seatd_sock=$([ -S /run/seatd.sock ] && echo present || echo absent) reason=${_err:-exited_without_wayland_socket}"
    return 10
}

# ---------------------------------------------------------------------------
# Real pinned Hyprland QEMU TCG guest attempt.
# ---------------------------------------------------------------------------
stage_lib_closure() {
    _bin="$1"; _dst="$2"
    [ -x "$_bin" ] || return 1
    _ldd="$(mktemp)"
    ldd "$_bin" > "$_ldd" 2>/dev/null || true
    while IFS= read -r _line; do
        case "$_line" in
            *"=> /"*)
                _p="$(printf '%s' "$_line" | awk '{print $3}')" ;;
            /*)
                _p="$(printf '%s' "$_line" | awk '{print $1}')" ;;
            *) continue ;;
        esac
        [ -f "$_p" ] || continue
        cp -L "$_p" "$_dst/$(basename "$_p")" 2>/dev/null || true
    done < "$_ldd"
    rm -f "$_ldd"
    cp -L "$_bin" "$_dst/$(basename "$_bin")" 2>/dev/null || true
}

# Add the shared-library closure of every .so under a staged directory tree.
# Missing basenames are copied exactly once; this is bounded to the explicit
# runtime share and never touches the host.
stage_dir_so_closure() {
    _dir="$1"; _dst="$2"
    [ -d "$_dir" ] || return 0
    find "$_dir" -type f \( -name '*.so' -o -name '*.so.*' \) 2>/dev/null | while IFS= read -r _so; do
        _l="$(ldd "$_so" 2>/dev/null || true)"
        printf '%s\n' "$_l" | awk '/=> \// {print $3} /^[[:space:]]*\/.*ld-linux/ {print $1}' | while IFS= read -r _p; do
            [ -f "$_p" ] || continue
            _base="$(basename "$_p")"
            [ -e "$_dst/$_base" ] || cp -L "$_p" "$_dst/$_base" 2>/dev/null || true
        done
    done
}

run_guest() {
    _gf="$OUT/guest"
    mkdir -p "$_gf"
    [ -s "$GUEST/vmlinuz" ] || { printf 'result=SKIP reason=missing_guest_artifacts\n' > "$_gf/result.txt"; receipt "mode=guest result=SKIP reason=missing_guest_artifacts"; return 3; }
    [ -s "$GUEST/initramfs.cpio.zst" ] || { printf 'result=SKIP reason=missing_guest_artifacts\n' > "$_gf/result.txt"; return 3; }
    command -v qemu-system-x86_64 >/dev/null 2>&1 || { printf 'result=SKIP reason=qemu_missing\n' > "$_gf/result.txt"; return 3; }
    # Verify immutable guest artifacts and the pinned Hyprland binary before boot.
    [ -f /pikes/lab/guest.lock ] || { printf 'result=SKIP reason=guest_lock_missing\n' > "$_gf/result.txt"; receipt "mode=guest result=SKIP reason=guest_lock_missing"; return 3; }
    if [ "$(guest_lock_get guest_format)" != "1" ] || [ "$(guest_lock_get arch_snapshot)" != "$PIKES_ARCH_SNAPSHOT" ]; then
        printf 'result=FAIL reason=guest_lock_pin_mismatch\n' > "$_gf/result.txt"
        receipt "mode=guest result=FAIL reason=guest_lock_pin_mismatch"
        return 1
    fi
    for _pair in kernel_image_sha256:vmlinuz initramfs_sha256:initramfs.cpio.zst kernel_config_sha256:kernel-config.txt; do
        _fld="${_pair%%:*}"; _file="${_pair#*:}"
        [ -s "$GUEST/$_file" ] || { printf 'result=SKIP reason=missing_guest_artifacts file=%s\n' "$_file" > "$_gf/result.txt"; receipt "mode=guest result=SKIP reason=missing_guest_artifacts file=$_file"; return 3; }
        _want="$(guest_lock_get "$_fld")"
        _got="$(sha256_of "$GUEST/$_file")"
        if [ -z "$_want" ] || [ "$_got" != "$_want" ]; then
            printf 'result=FAIL reason=guest_artifact_hash_mismatch field=%s file=%s expected=%s got=%s\n' "$_fld" "$_file" "$_want" "$_got" > "$_gf/result.txt"
            receipt "mode=guest result=FAIL reason=guest_artifact_hash_mismatch file=$_file"
            return 1
        fi
    done
    _hwant="$(compat_lock_get hyprland_binary_sha256)"
    _hgot="$(sha256_of /usr/bin/Hyprland)"
    if [ -z "$_hwant" ] || [ "$_hgot" != "$_hwant" ]; then
        printf 'result=FAIL reason=hyprland_binary_hash_mismatch expected=%s got=%s\n' "$_hwant" "$_hgot" > "$_gf/result.txt"
        receipt "mode=guest result=FAIL reason=hyprland_binary_hash_mismatch"
        return 1
    fi

    _rt="$OUT/runtime"
    rm -rf "$_rt"
    trap 'rm -rf "$_rt"' EXIT
    mkdir -p "$_rt/lib" "$_rt/bin" "$_rt/dri" "$_rt/gbm" "$_rt/glvnd" "$_rt/share"
    chmod 755 "$_rt" "$_rt/lib" "$_rt/bin" "$_rt/dri" "$_rt/gbm" "$_rt/glvnd" "$_rt/share"
    # Build/stage the current Pikes binary so the real supervisor fallback path
    # can launch real Hyprland inside the guest with its exact role environment.
    _pikes_bin=/lab/target/debug/pikes
    if [ ! -x "$_pikes_bin" ]; then
        cargo build --locked --offline -j "$CARGO_BUILD_JOBS" --bin pikes > "$_gf/pikes-build.log" 2>&1 || true
    fi
    _pikes_stage=no
    [ -x "$_pikes_bin" ] && _pikes_stage=yes
    if [ "$_pikes_stage" = "yes" ]; then
        stage_lib_closure "$_pikes_bin" "$_rt/bin" || true
        [ -f "$_rt/bin/pikes" ] && mv "$_rt/bin/pikes" "$_rt/pikes-bin" && chmod 755 "$_rt/pikes-bin"
    fi
    cp /pikes/lab/session-supervisor-fixture.sh "$_rt/session-supervisor-fixture.sh" 2>/dev/null || true
    chmod 755 "$_rt/session-supervisor-fixture.sh" 2>/dev/null || true
    # Stage the real binaries and their shared-library closure.
    for _b in /usr/bin/Hyprland /usr/bin/hyprctl /usr/bin/seatd /usr/bin/foot /usr/bin/wayland-info /usr/bin/grim; do
        stage_lib_closure "$_b" "$_rt/bin" || true
    done
    # stage_lib_closure copied binaries into $_dst; move them to $_rt/bin and libs to $_rt/lib.
    for _b in Hyprland hyprctl seatd foot wayland-info grim; do
        [ -f "$_rt/bin/$_b" ] && mv "$_rt/bin/$_b" "$_rt/$_b" && chmod 755 "$_rt/$_b"
    done
    # Shared libraries are already basename-copied into $_rt/bin by the helper;
    # collect all ELF files that are not our six entry binaries as libs.
    for _f in "$_rt/bin"/*; do
        [ -f "$_f" ] || continue
        _n="$(basename "$_f")"
        case "$_n" in
            Hyprland|hyprctl|seatd|foot|wayland-info|grim) ;;
            *) mv "$_f" "$_rt/lib/$_n" 2>/dev/null || true ;;
        esac
    done
    [ -f "$_rt/lib/ld-linux-x86-64.so.2" ] || cp -L /lib64/ld-linux-x86-64.so.2 "$_rt/lib/" 2>/dev/null || true
    # Mesa DRI drivers / EGL vendor file (loadable by absolute path).
    # Mesa 26 on this snapshot uses a unified libdril DRI backend with symlinks;
    # dereference only the resolved software rasterizer driver to keep the
    # bounded guest runtime share small.
    _sw="$(readlink -f /usr/lib/dri/swrast_dri.so 2>/dev/null || true)"
    if [ -n "$_sw" ] && [ -f "$_sw" ]; then
        cp -L "$_sw" "$_rt/dri/swrast_dri.so" 2>/dev/null || true
    fi
    _ksw="$(readlink -f /usr/lib/dri/kms_swrast_dri.so 2>/dev/null || true)"
    if [ -n "$_ksw" ] && [ -f "$_ksw" ]; then
        cp -L "$_ksw" "$_rt/dri/kms_swrast_dri.so" 2>/dev/null || true
    fi
    _vg="$(readlink -f /usr/lib/dri/virtio_gpu_dri.so 2>/dev/null || true)"
    if [ -n "$_vg" ] && [ -f "$_vg" ]; then
        cp -L "$_vg" "$_rt/dri/virtio_gpu_dri.so" 2>/dev/null || true
    fi
    cp -L /usr/share/glvnd/egl_vendor.d/50_mesa.json "$_rt/glvnd/" 2>/dev/null || true
    cp -aL /usr/lib/gbm/. "$_rt/gbm/" 2>/dev/null || true
    for _d in "$_rt/gbm"/*.so; do
        [ -f "$_d" ] || continue
        _l="$(ldd "$_d" 2>/dev/null || true)"
        printf '%s\n' "$_l" | awk '/=> \// {print $3} /^[[:space:]]*\/.*ld-linux/ {print $1}' | while IFS= read -r _p; do
            [ -f "$_p" ] && cp -L "$_p" "$_rt/lib/$(basename "$_p")" 2>/dev/null || true
        done
    done
    mkdir -p "$_rt/share/fonts" "$_rt/share/fonts-conf" \
        "$_rt/locale" "$_rt/xkb" "$_rt/x11-locale" "$_rt/libinput"
    cp -aL /usr/share/fonts/. "$_rt/share/fonts/" 2>/dev/null || true
    cp -aL /etc/fonts/. "$_rt/share/fonts-conf/" 2>/dev/null || true
    cp -aL /usr/lib/locale/. "$_rt/locale/" 2>/dev/null || true
    cp -aL /usr/share/xkeyboard-config-2/. "$_rt/xkb/" 2>/dev/null || true
    cp -aL /usr/share/X11/locale/. "$_rt/x11-locale/" 2>/dev/null || true
    cp -aL /usr/share/libinput/. "$_rt/libinput/" 2>/dev/null || true
    # Native Rust deterministic xdg-shell probe client for reference configure
    # state and dwindle geometry observations (built offline in the bounded
    # container; never linked into Pikes).
    if cargo build --locked --offline -j "$CARGO_BUILD_JOBS" --example wmprobe \
            > "$_gf/wmprobe-build.log" 2>&1; then
        _wprobe="${CARGO_TARGET_DIR:-/lab/target}/debug/examples/wmprobe"
        if [ -x "$_wprobe" ]; then
            stage_lib_closure "$_wprobe" "$_rt/lib" || true
            if [ -f "$_rt/lib/wmprobe" ]; then
                mv "$_rt/lib/wmprobe" "$_rt/wmprobe"
                chmod 755 "$_rt/wmprobe"
            fi
        fi
    fi
    # Stage the pinned Omarchy Hyprland config (read-only fixture copy) so the
    # guest can attempt the actual pinned configuration alongside the minimal
    # default-config reference run.
    mkdir -p "$_rt/omarchy/config" "$_rt/omarchy/default/omarchy"
    cp -aL /usr/share/omarchy/config/hypr "$_rt/omarchy/config/" 2>/dev/null || true
    cp -aL /usr/share/omarchy/default/hypr "$_rt/omarchy/default/" 2>/dev/null || true
    cp -L /usr/share/omarchy/default/omarchy/shortcuts \
        "$_rt/omarchy/default/omarchy/shortcuts" 2>/dev/null || true
    # D247: stage the real unmodified Quickshell 0.3.2 binary, its Qt6
    # shared-library closure, QML modules and Qt plugins, plus the pinned
    # unmodified Omarchy shell/default/config/themes/bin trees so the disposable
    # guest can launch the stock Omarchy shell under real Hyprland. Only the
    # explicit runtime share is populated; size is recorded in the manifest.
    stage_lib_closure /usr/bin/quickshell "$_rt/lib" || true
    if [ -f "$_rt/lib/quickshell" ]; then
        mv "$_rt/lib/quickshell" "$_rt/quickshell" && chmod 755 "$_rt/quickshell"
    fi
    for _q in /usr/lib/libQt6*.so*; do
        [ -e "$_q" ] || continue
        _real="$(readlink -f "$_q" 2>/dev/null || true)"
        [ -f "$_real" ] || continue
        _base="$(basename "$_q")"; _rbase="$(basename "$_real")"
        [ -f "$_rt/lib/$_rbase" ] || cp -L "$_real" "$_rt/lib/$_rbase" 2>/dev/null || true
        [ "$_base" = "$_rbase" ] || ln -sf "$_rbase" "$_rt/lib/$_base" 2>/dev/null || true
    done
    mkdir -p "$_rt/qt6/qml" "$_rt/qt6/plugins"
    cp -aL /usr/lib/qt6/qml/. "$_rt/qt6/qml/" 2>/dev/null || true
    cp -aL /usr/lib/qt6/plugins/. "$_rt/qt6/plugins/" 2>/dev/null || true
    stage_dir_so_closure "$_rt/qt6" "$_rt/lib"
    for _d in shell config default themes bin; do
        [ -d "/usr/share/omarchy/$_d" ] || continue
        mkdir -p "$_rt/omarchy/$_d"
        cp -aL "/usr/share/omarchy/$_d/." "$_rt/omarchy/$_d/" 2>/dev/null || true
    done
    # Stock Omarchy helper scripts use #!/bin/bash; stage bash and its closure.
    if [ -x /usr/bin/bash ]; then
        stage_lib_closure /usr/bin/bash "$_rt/lib" || true
        if [ -f "$_rt/lib/bash" ]; then
            mv "$_rt/lib/bash" "$_rt/bash" && chmod 755 "$_rt/bash"
        fi
    fi
    # Fontconfig helpers used by the stock shell/Qt font discovery.
    for _fc in fc-match fc-list; do
        [ -x "/usr/bin/$_fc" ] || continue
        stage_lib_closure "/usr/bin/$_fc" "$_rt/lib" || true
        if [ -f "$_rt/lib/$_fc" ]; then
            mv "$_rt/lib/$_fc" "$_rt/$_fc" && chmod 755 "$_rt/$_fc"
        fi
    done
    # GNU find/sort for the stock shell plugin scan (BusyBox sort lacks -z).
    for _u in find sort; do
        [ -x "/usr/bin/$_u" ] || continue
        stage_lib_closure "/usr/bin/$_u" "$_rt/lib" || true
        if [ -f "$_rt/lib/$_u" ]; then
            mv "$_rt/lib/$_u" "$_rt/$_u" && chmod 755 "$_rt/$_u"
        fi
    done
    # D248: real wl-clipboard CLI roundtrip tools and png2pnm for observable
    # rendered-frame pixel sampling inside the guest (no new dependency added to
    # the pinned image; both are already present in the compat image).
    for _u in wl-copy wl-paste png2pnm; do
        [ -x "/usr/bin/$_u" ] || continue
        stage_lib_closure "/usr/bin/$_u" "$_rt/lib" || true
        if [ -f "$_rt/lib/$_u" ]; then
            mv "$_rt/lib/$_u" "$_rt/$_u" && chmod 755 "$_rt/$_u"
        fi
    done
    # D249: stage the stock Omarchy clipboard history helper closure so the
    # unmodified capture.sh watcher can run under the real guest reference.
    # jq/setpriv come from the pinned image; mktemp/timeout are GNU coreutils
    # because BusyBox mktemp lacks --tmpdir; perl needs its shared libperl plus
    # only the exact Encode/JSON::PP module files it loads, measured below.
    for _u in jq setpriv mktemp timeout; do
        _src="/usr/bin/$_u"
        [ -x "$_src" ] || _src="$(command -v "$_u" 2>/dev/null || true)"
        [ -n "$_src" ] && [ -x "$_src" ] || continue
        stage_lib_closure "$_src" "$_rt/lib" || true
        _base="$(basename "$_src")"
        if [ -f "$_rt/lib/$_base" ]; then
            mv "$_rt/lib/$_base" "$_rt/$_base" && chmod 755 "$_rt/$_base"
        fi
    done
    _cl_perl="$(command -v perl 2>/dev/null || true)"
    if [ -n "$_cl_perl" ] && [ -x "$_cl_perl" ]; then
        stage_lib_closure "$_cl_perl" "$_rt/lib" || true
        if [ -f "$_rt/lib/perl" ]; then
            mv "$_rt/lib/perl" "$_rt/perl" && chmod 755 "$_rt/perl"
        fi
        _cl_arch="$("$_cl_perl" -MConfig -e 'print $Config{archlibexp}' 2>/dev/null || true)"
        _cl_priv="$("$_cl_perl" -MConfig -e 'print $Config{privlibexp}' 2>/dev/null || true)"
        mkdir -p "$_rt/perl5/arch" "$_rt/perl5/share"
        _cl_mods="/tmp/clipboard-perlmods.$$"
        "$_cl_perl" -MEncode=decode,FB_CROAK,LEAVE_SRC -MJSON::PP=encode_json -e '
            encode_json("probe");
            decode("UTF-16LE", "p\0r\0");
            decode("UTF-16BE", "\0p\0r");
            decode("UTF-16", "\xFF\xFEp\0");
            decode("UTF-8", "probe");
            for my $k (sort keys %INC) { print "$INC{$k}\n" }
        ' > "$_cl_mods" 2>/dev/null || true
        while IFS= read -r _mf; do
            [ -f "$_mf" ] || continue
            if [ -n "$_cl_arch" ]; then
                case "$_mf" in
                    "$_cl_arch"/*)
                        _rel="${_mf#"$_cl_arch"/}"
                        mkdir -p "$_rt/perl5/arch/$(dirname "$_rel")"
                        cp -L "$_mf" "$_rt/perl5/arch/$_rel" 2>/dev/null || true
                        continue
                        ;;
                esac
            fi
            if [ -n "$_cl_priv" ]; then
                case "$_mf" in
                    "$_cl_priv"/*)
                        _rel="${_mf#"$_cl_priv"/}"
                        mkdir -p "$_rt/perl5/share/$(dirname "$_rel")"
                        cp -L "$_mf" "$_rt/perl5/share/$_rel" 2>/dev/null || true
                        ;;
                esac
            fi
        done < "$_cl_mods"
        rm -f "$_cl_mods"
        for _so in auto/Encode/Encode.so auto/Encode/Unicode/Unicode.so auto/Fcntl/Fcntl.so auto/List/Util/Util.so auto/Storable/Storable.so; do
            [ -n "$_cl_arch" ] || break
            _src="$_cl_arch/$_so"
            [ -f "$_src" ] || continue
            mkdir -p "$_rt/perl5/arch/$(dirname "$_so")"
            cp -L "$_src" "$_rt/perl5/arch/$_so" 2>/dev/null || true
        done
        stage_dir_so_closure "$_rt/perl5" "$_rt/lib"
    fi
    # Stage closure of Mesa EGL vendor and DRI swrast driver too.
    [ -f /usr/lib/libEGL_mesa.so.0 ] && stage_lib_closure /usr/lib/libEGL_mesa.so.0 "$_rt/lib" || true
    # Recent Mesa DRI drivers may be symlinks into /usr/lib/mesa-dri or contain
    # a libgallium dependency; stage any resolved driver dependencies.
    for _d in "$_rt/dri"/*.so; do
        [ -f "$_d" ] || continue
        _l="$(ldd "$_d" 2>/dev/null || true)"
        printf '%s\n' "$_l" | awk '/=> \// {print $3} /^[[:space:]]*\/.*ld-linux/ {print $1}' | while IFS= read -r _p; do
            [ -f "$_p" ] && cp -L "$_p" "$_rt/lib/$(basename "$_p")" 2>/dev/null || true
        done
    done
    # Hyprland runtime assets (if any) and configuration example.
    if [ -d /usr/share/hyprland ]; then
        cp -aL /usr/share/hyprland/. "$_rt/share/hyprland/" 2>/dev/null || true
    fi
    # Guest fallback-role wrapper: launched BY the real Pikes supervisor as the
    # fallback compositor role. It captures/checks the exact inherited role
    # environment, then starts real pinned Hyprland with guest determinism vars
    # only (never a parent-compositor WAYLAND_DISPLAY/HYPRLAND_* variable).
    cat > "$_rt/guest-fallback-hyprland.sh" <<'WRAP_EOF'
#!/bin/sh
set -u
R=/mnt/runtime
runtime_dir=""
proof_dir=""
while [ $# -gt 0 ]; do
    case "$1" in
        --runtime-dir) runtime_dir="$2"; shift 2 ;;
        --proof-dir) proof_dir="$2"; shift 2 ;;
        *) shift ;;
    esac
done
mkdir -p "$proof_dir" 2>/dev/null || true
{
    printf 'mode=guest-fallback-role\n'
    printf 'runtime_dir=%s\n' "${runtime_dir:-}"
    printf 'home=%s\n' "${HOME:-}"
    printf 'xdg_runtime_dir=%s\n' "${XDG_RUNTIME_DIR:-}"
    printf 'cwd=%s\n' "$(pwd)"
    env | LC_ALL=C sort | sed 's/^/env:/'
} > "$proof_dir/fallback-env.txt" 2>/dev/null || true
forbidden=no
if grep -qE '^env:(WAYLAND_|HYPRLAND_|PIKES_|DISPLAY=|XAUTHORITY=)' "$proof_dir/fallback-env.txt" 2>/dev/null; then
    forbidden=yes
fi
printf 'forbidden_env=%s\n' "$forbidden" > "$proof_dir/fallback-precheck.txt"
# Deterministic guest-only harness vars; never parent compositor discovery.
export HYPRLAND_NO_CRASHREPORTER=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_RT=1
state_dir=/tmp/run
hypr_pid=""
cleanup() { [ -n "$hypr_pid" ] && kill "$hypr_pid" 2>/dev/null || true; }
trap cleanup EXIT TERM INT
"$R/Hyprland" --i-am-really-stupid -c /tmp/home/.config/hypr/hyprland.lua > /tmp/fallback-hypr-run.log 2>&1 &
hypr_pid=$!
ready=no
sig=""
i=0
while [ "$i" -lt 90 ]; do
    sig=$(ls "$state_dir/hypr" 2>/dev/null | head -n1 || true)
    if [ -n "$sig" ] && [ -d "$state_dir/hypr/$sig" ]; then
        if XDG_RUNTIME_DIR="$state_dir" HYPRLAND_INSTANCE_SIGNATURE="$sig" "$R/hyprctl" -j version > /tmp/fallback-ctl-version.json 2>/tmp/fallback-ctl-version.err; then
            ready=yes
            break
        fi
    fi
    kill -0 "$hypr_pid" 2>/dev/null || break
    sleep 1
    i=$((i + 1))
done
if [ "$ready" = yes ]; then
    if [ -n "$runtime_dir" ] && [ -d "$runtime_dir" ]; then : > "$runtime_dir/ready"; fi
    wl=$(ls "$state_dir"/wayland-* 2>/dev/null | head -n1 || true)
    socket_name="${wl##*/}"
    hyprctl_ok=no
    foot_mapped=no
    grim_exit=1
    grim_size=0
    if [ -n "$socket_name" ]; then
        XDG_RUNTIME_DIR="$state_dir" HYPRLAND_INSTANCE_SIGNATURE="$sig" "$R/hyprctl" -j workspaces > /tmp/fallback-workspaces.json 2>/tmp/fallback-workspaces.err && hyprctl_ok=ok || hyprctl_ok=fail
        export HYPRLAND_INSTANCE_SIGNATURE="$sig" WAYLAND_DISPLAY="$socket_name"
        export TERM=xterm-256color LANG=C.UTF-8 LC_ALL=C.UTF-8 USER=root LOGNAME=root SHELL=/bin/sh
        [ -f /etc/passwd ] || printf 'root:x:0:0:root:/tmp/home:/bin/sh\n' > /etc/passwd 2>/dev/null || true
        "$R/foot" --app-id=compat-foot --title=compat-foot -e /bin/sh -c 'sleep 12' > /tmp/fallback-foot.log 2>&1 &
        foot_pid=$!
        j=0
        while [ "$j" -lt 20 ]; do
            if ! kill -0 "$foot_pid" 2>/dev/null; then break; fi
            if XDG_RUNTIME_DIR="$state_dir" HYPRLAND_INSTANCE_SIGNATURE="$sig" "$R/hyprctl" clients 2>/dev/null | grep -q 'compat-foot'; then foot_mapped=yes; break; fi
            sleep 0.5
            j=$((j + 1))
        done
        kill "$foot_pid" 2>/dev/null || true
        if XDG_RUNTIME_DIR="$state_dir" WAYLAND_DISPLAY="$socket_name" "$R/grim" /tmp/fallback-shot.png > /tmp/fallback-grim.log 2>&1; then grim_exit=0; fi
        grim_size=$(stat -c %s /tmp/fallback-shot.png 2>/dev/null || echo 0)
    fi
    {
        printf 'mode=guest-fallback-hyprland-result\n'
        printf 'ready=yes\n'
        printf 'sig=%s\n' "$sig"
        printf 'wayland_socket=%s\n' "${socket_name:-missing}"
        printf 'hyprctl=%s\n' "$hyprctl_ok"
        printf 'foot_mapped=%s\n' "$foot_mapped"
        printf 'grim_exit=%s\n' "$grim_exit"
        printf 'grim_size=%s\n' "$grim_size"
        printf 'forbidden_env=%s\n' "$forbidden"
        printf 'xdg_runtime_dir=%s\n' "${XDG_RUNTIME_DIR:-}"
    } > "$proof_dir/fallback-result.txt"
    kill "$hypr_pid" 2>/dev/null || true
    wait "$hypr_pid" 2>/dev/null || true
    hypr_pid=""
    exit 0
else
    {
        printf 'mode=guest-fallback-hyprland-result\n'
        printf 'ready=no\n'
        printf 'wayland_socket=missing\n'
        printf 'hyprctl=fail\n'
        printf 'foot_mapped=no\n'
        printf 'grim_exit=1\n'
        printf 'grim_size=0\n'
        printf 'forbidden_env=%s\n' "$forbidden"
    } > "$proof_dir/fallback-result.txt"
    tail -n 20 /tmp/fallback-hypr-run.log > "$proof_dir/fallback-hypr-tail.txt" 2>/dev/null || true
    exit 1
fi
WRAP_EOF
    chmod 755 "$_rt/guest-fallback-hyprland.sh"
    # Host-side script executed by the immutable guest init through the
    # staged `/mnt/runtime/pikes drm-probe` entry point.
    cat > "$_rt/pikes" <<'GUEST_EOF'
#!/bin/sh
# Guest-side orchestrator (POSIX sh / busybox) for the real pinned Hyprland
# attempt. Staged as `/mnt/runtime/pikes` so the immutable pinned initramfs can
# run it without rebuilding guest artifacts.
set -u
export PATH=/bin:/mnt/runtime
R=/mnt/runtime
say() { echo "PIKES-COMPAT: $*"; }
# Normalize hyprctl clients output for the fullscreen/focus reference probe.
emit_fs_clients() {
    _lbl=$1
    hyprctl clients > /tmp/fs-clients.txt 2>/dev/null || true
    awk -v lbl="$_lbl" '
      function emit() {
        if (cls ~ /^compat-fs-/) {
          printf "PIKES-COMPAT: %s_client class=%s mapped=%s hidden=%s fullscreen=%s at=%s size=%s focusHistoryID=%s\n", lbl, cls, mapped, hidden, fs, at, size, fh
        }
      }
      /^Window / { emit(); cls=""; mapped=""; hidden=""; fs=""; at=""; size=""; fh=""; next }
      /^[ \t]*class:/ { v=$0; sub(/^[ \t]*class:[ \t]*/, "", v); cls=v }
      /^[ \t]*mapped:/ { v=$0; sub(/^[ \t]*mapped:[ \t]*/, "", v); mapped=v }
      /^[ \t]*hidden:/ { v=$0; sub(/^[ \t]*hidden:[ \t]*/, "", v); hidden=v }
      /^[ \t]*fullscreen:/ { v=$0; sub(/^[ \t]*fullscreen:[ \t]*/, "", v); fs=v }
      /^[ \t]*at:/ { v=$0; sub(/^[ \t]*at:[ \t]*/, "", v); at=v }
      /^[ \t]*size:/ { v=$0; sub(/^[ \t]*size:[ \t]*/, "", v); size=v }
      /^[ \t]*focusHistoryID:/ { v=$0; sub(/^[ \t]*focusHistoryID:[ \t]*/, "", v); fh=v }
      END { emit() }
    ' /tmp/fs-clients.txt 2>/dev/null || true
}
emit_probe_clients() {
    _lbl=$1
    hyprctl clients > /tmp/probe-clients.txt 2>/dev/null || true
    awk -v lbl="$_lbl" '
      function emit() {
        if (cls ~ /^compat-(dw|dm)-/) {
          printf "PIKES-COMPAT: %s_wm class=%s mapped=%s at=%s size=%s floating=%s fullscreen=%s focusHistoryID=%s\n", lbl, cls, mapped, at, size, fl, fs, fh
        }
      }
      /^Window / { emit(); cls=""; mapped=""; fs=""; fl=""; at=""; size=""; fh=""; next }
      /^[ \t]*class:/ { v=$0; sub(/^[ \t]*class:[ \t]*/, "", v); cls=v }
      /^[ \t]*mapped:/ { v=$0; sub(/^[ \t]*mapped:[ \t]*/, "", v); mapped=v }
      /^[ \t]*floating:/ { v=$0; sub(/^[ \t]*floating:[ \t]*/, "", v); fl=v }
      /^[ \t]*fullscreen:/ { v=$0; sub(/^[ \t]*fullscreen:[ \t]*/, "", v); fs=v }
      /^[ \t]*at:/ { v=$0; sub(/^[ \t]*at:[ \t]*/, "", v); at=v }
      /^[ \t]*size:/ { v=$0; sub(/^[ \t]*size:[ \t]*/, "", v); size=v }
      /^[ \t]*focusHistoryID:/ { v=$0; sub(/^[ \t]*focusHistoryID:[ \t]*/, "", v); fh=v }
      END { emit() }
    ' /tmp/probe-clients.txt 2>/dev/null || true
}
# D248: count exact rendered theme colors in a grim PNG by converting it to
# an ASCII PPM with the staged png2pnm and streaming RGB triples through awk.
# Emits only measured counts; unavailable/convert_failed stays honest.
say_png_pixels() {
    _lbl=$1; _png=$2
    if [ ! -x "$R/png2pnm" ] || [ ! -f "$_png" ]; then
        say "omarchy_pixels_${_lbl}_status=unavailable"
        return 0
    fi
    if ! "$R/png2pnm" -n "$_png" "/tmp/ppm-${_lbl}.txt" >/dev/null 2>&1; then
        say "omarchy_pixels_${_lbl}_status=convert_failed"
        return 0
    fi
    set -- $(awk '
      NR <= 3 { next }
      {
        for (i = 1; i <= NF; i++) {
          v[n] = $i; n++
          if (n == 3) {
            r = v[0] + 0; g = v[1] + 0; b = v[2] + 0
            total++
            if (r == 26 && g == 27 && b == 38) bg++
            if (r == 16 && g == 19 && b == 21) defbg++
            if (r == 169 && g == 177 && b == 214) fg++
            if (r == 122 && g == 162 && b == 247) accent++
            n = 0
          }
        }
      }
      END { printf "%d %d %d %d %d\n", total, bg + 0, defbg + 0, fg + 0, accent + 0 }
    ' "/tmp/ppm-${_lbl}.txt" 2>/dev/null)
    say "omarchy_pixels_${_lbl}_status=ok"
    say "omarchy_pixels_${_lbl}_total=${1:-0}"
    say "omarchy_pixels_${_lbl}_theme_bg=${2:-0}"
    say "omarchy_pixels_${_lbl}_default_bg=${3:-0}"
    say "omarchy_pixels_${_lbl}_theme_fg=${4:-0}"
    say "omarchy_pixels_${_lbl}_theme_accent=${5:-0}"
}
decoration_probe() {
    _p=$1
    say "${_p}_decoration_probe=start"
    if [ ! -x "$R/wmprobe" ]; then
        say "${_p}_decoration_probe=no_probe_client"
        return 0
    fi
    for _m in observe client server unset; do
        timeout 3 "$R/wmprobe" "compat-dec-${_p}-${_m}" "$_m" > "/tmp/dec-${_p}-${_m}.log" 2>&1 || true
        _dlog=$(tr '\n' '|' < "/tmp/dec-${_p}-${_m}.log" 2>/dev/null | head -c 400)
        say "${_p}_decoration_${_m}=${_dlog:-none}"
    done
    say "${_p}_decoration_probe=done"
    return 0
}
dwindle_probe() {
    _p=$1
    _tag=$2
    say "${_p}_dwindle_probe=start"
    for _opt in general:gaps_in general:gaps_out general:border_size general:layout dwindle:force_split dwindle:preserve_split; do
        _key=$(printf '%s' "$_opt" | tr ':' '_')
        _v=$(hyprctl getoption "$_opt" 2>/dev/null | tr '\n' ' ' | head -c 160)
        say "${_p}_opt_${_key}=${_v:-missing}"
    done
    if [ ! -x "$R/wmprobe" ]; then
        say "${_p}_dwindle_probe=no_probe_client"
        return 0
    fi
    _pids=""
    _i=1
    while [ "$_i" -le 5 ]; do
        "$R/wmprobe" "compat-${_tag}-w${_i}" > "/tmp/probe-${_tag}-${_i}.log" 2>&1 &
        _pids="$_pids $!"
        _w=0
        while [ "$_w" -lt 30 ]; do
            hyprctl clients 2>/dev/null | grep -q "compat-${_tag}-w${_i}" && break
            sleep 0.2
            _w=$((_w + 1))
        done
        sleep 0.5
        _cfg=$(tr '\n' '|' < "/tmp/probe-${_tag}-${_i}.log" 2>/dev/null | head -c 400)
        say "${_p}_w${_i}_cfgs=${_cfg:-none}"
        emit_probe_clients "${_p}_n${_i}"
        _i=$((_i + 1))
    done
    kill $_pids 2>/dev/null || true
    sleep 0.5
    say "${_p}_dwindle_probe=done"
}
fullscreen_probe() {
    _p=$1
    say "${_p}_probe=start"
    _opt=$(hyprctl getoption misc:on_focus_under_fullscreen 2>/dev/null | tr '\n' ' ' | head -c 200)
    say "${_p}_option_on_focus_under_fullscreen=${_opt:-missing}"
    foot --app-id=compat-fs-a --title=compat-fs-a -e /bin/sh -c 'sleep 90' >/tmp/fs-a.log 2>&1 &
    _pa=$!
    _w=0; while [ "$_w" -lt 30 ]; do hyprctl clients 2>/dev/null | grep -q 'compat-fs-a' && break; sleep 0.5; _w=$((_w + 1)); done
    foot --app-id=compat-fs-b --title=compat-fs-b -e /bin/sh -c 'sleep 90' >/tmp/fs-b.log 2>&1 &
    _pb=$!
    _w=0; while [ "$_w" -lt 30 ]; do hyprctl clients 2>/dev/null | grep -q 'compat-fs-b' && break; sleep 0.5; _w=$((_w + 1)); done
    sleep 1
    emit_fs_clients "${_p}_initial"
    _out=$(hyprctl dispatch 'hl.dsp.window.fullscreen({ mode = "fullscreen", action = "set", window = "class:compat-fs-b" })' 2>&1 | tr '\n' ' ' | head -c 200)
    say "${_p}_dispatch_fullscreen_b=${_out:-empty}"
    sleep 1
    emit_fs_clients "${_p}_fullscreen_b"
    # Explicit focus of A while B is fullscreen (no new mapping involved).
    _out=$(hyprctl dispatch 'hl.dsp.focus({ window = "class:compat-fs-a" })' 2>&1 | tr '\n' ' ' | head -c 200)
    say "${_p}_dispatch_focus_a_from_fullscreen_b=${_out:-empty}"
    sleep 1
    emit_fs_clients "${_p}_focus_a_from_fullscreen_b"
    # Put B back focused and fullscreen before mapping a new client behind it.
    _out=$(hyprctl dispatch 'hl.dsp.focus({ window = "class:compat-fs-b" })' 2>&1 | tr '\n' ' ' | head -c 200)
    say "${_p}_dispatch_refocus_b=${_out:-empty}"
    sleep 0.5
    _out=$(hyprctl dispatch 'hl.dsp.window.fullscreen({ mode = "fullscreen", action = "set", window = "class:compat-fs-b" })' 2>&1 | tr '\n' ' ' | head -c 200)
    say "${_p}_dispatch_refullscreen_b=${_out:-empty}"
    sleep 1
    emit_fs_clients "${_p}_refullscreen_b"
    foot --app-id=compat-fs-c --title=compat-fs-c -e /bin/sh -c 'sleep 90' >/tmp/fs-c.log 2>&1 &
    _pc=$!
    _w=0; while [ "$_w" -lt 30 ]; do hyprctl clients 2>/dev/null | grep -q 'compat-fs-c' && break; sleep 0.5; _w=$((_w + 1)); done
    sleep 1
    emit_fs_clients "${_p}_mapped_c"
    _out=$(hyprctl dispatch 'hl.dsp.focus({ window = "class:compat-fs-a" })' 2>&1 | tr '\n' ' ' | head -c 200)
    say "${_p}_dispatch_focus_a_from_mapped_c=${_out:-empty}"
    sleep 1
    emit_fs_clients "${_p}_focus_a"
    say "${_p}_active=$(hyprctl activewindow 2>/dev/null | sed -n 's/^[[:space:]]*class: *//p' | head -n1)"
    say "${_p}_clients_raw=$(hyprctl -j clients 2>/dev/null | head -c 1800 | tr '\n' ' ')"
    kill "$_pa" "$_pb" "$_pc" 2>/dev/null || true
    sleep 0.3
    say "${_p}_probe=done"
}
omarchy_shell_probe() {
    say "omarchy_shell_probe=start"
    if [ ! -x "$R/quickshell" ] || [ ! -f "$R/omarchy/shell/shell.qml" ]; then
        say "omarchy_shell_staged=no quickshell=$([ -x "$R/quickshell" ] && echo yes || echo no) shell_qml=$([ -f "$R/omarchy/shell/shell.qml" ] && echo yes || echo no)"
        say "omarchy_shell_probe=blocked_not_staged"
        return 0
    fi
    say "omarchy_shell_staged=yes"
    _qs_ver=$(LD_LIBRARY_PATH="$R/lib" "$R/quickshell" --version 2>&1 | head -n1)
    say "omarchy_shell_version=${_qs_ver:-unknown}"
    mkdir -p /usr/lib /usr/bin /bin /usr/share 2>/dev/null || true
    [ -e /usr/lib/qt6 ] || /bin/busybox ln -s "$R/qt6" /usr/lib/qt6 2>/dev/null || true
    if [ -x "$R/bash" ]; then
        [ -e /bin/bash ] || /bin/busybox ln -s "$R/bash" /bin/bash 2>/dev/null || true
        [ -e /usr/bin/bash ] || /bin/busybox ln -s "$R/bash" /usr/bin/bash 2>/dev/null || true
    fi
    [ -e /usr/bin/env ] || /bin/busybox ln -s /bin/busybox /usr/bin/env 2>/dev/null || true
    # Quickshell spawns helpers (bash/find/sort/mkdir/fc-match/...) as real
    # executables; expose the static BusyBox applets through a private PATH.
    mkdir -p /tmp/bb-bin 2>/dev/null || true
    for _a in $(/bin/busybox --list 2>/dev/null); do
        [ -e "/tmp/bb-bin/$_a" ] || /bin/busybox ln -s /bin/busybox "/tmp/bb-bin/$_a" 2>/dev/null || true
    done
    [ -e /dev/fd ] || /bin/busybox ln -s /proc/self/fd /dev/fd 2>/dev/null || true
    cat > /tmp/omarchy-shell-run.sh <<'QSENV'
#!/bin/sh
export HOME=/tmp/omarchy-home
export XDG_CONFIG_HOME=/tmp/omarchy-home/.config
export XDG_STATE_HOME=/tmp/omarchy-home/.local/state
export XDG_DATA_HOME=/tmp/omarchy-home/.local/share
export XDG_CACHE_HOME=/tmp/omarchy-home/.cache
export XDG_RUNTIME_DIR=/tmp/run
export XDG_DATA_DIRS=/mnt/runtime/share:/mnt/runtime/omarchy:/usr/share
export XDG_CURRENT_DESKTOP=Hyprland
export OMARCHY_PATH=/mnt/runtime/omarchy
export PATH=/bin:/mnt/runtime:/tmp/bb-bin:/mnt/runtime/omarchy/bin:/usr/bin:/sbin:/usr/bin
export LD_LIBRARY_PATH=/mnt/runtime/lib
export PERL5LIB=/mnt/runtime/perl5/arch:/mnt/runtime/perl5/share
export QT_QPA_PLATFORM=wayland
export QT_PLUGIN_PATH=/mnt/runtime/qt6/plugins
export QT_QPA_PLATFORM_PLUGIN_PATH=/mnt/runtime/qt6/plugins/platforms
export QML_IMPORT_PATH=/mnt/runtime/qt6/qml
export QML2_IMPORT_PATH=/mnt/runtime/qt6/qml
export QT_QUICK_BACKEND=software
export QT_LOGGING_RULES='*.debug=false'
export QS_DISABLE_FILE_WATCHER=1 QS_NO_RELOAD_POPUP=1 QS_DISABLE_CRASH_HANDLER=1
export NO_AT_BRIDGE=1 LANG=C.UTF-8 LC_ALL=C.UTF-8 TERM=xterm-256color
export USER=root LOGNAME=root SHELL=/bin/bash TMPDIR=/tmp/tmp
exec "$@"
QSENV
    chmod 755 /tmp/omarchy-shell-run.sh
    # D248: activate the pinned unmodified tokyo-night Omarchy theme state in
    # the private home exactly as omarchy-theme-set stages
    # ~/.local/state/omarchy/current/theme/colors.toml + theme.name. The sparse
    # pinned fixture ships only colors.toml files (no wallpaper/font assets), so
    # no background link is invented; record the exact asset absence.
    mkdir -p /tmp/omarchy-home/.local/state/omarchy/current/theme 2>/dev/null || true
    _theme_src="$R/omarchy/themes/tokyo-night/colors.toml"
    _theme_state=absent
    if [ -f "$_theme_src" ]; then
        cp "$_theme_src" /tmp/omarchy-home/.local/state/omarchy/current/theme/colors.toml 2>/dev/null || true
        printf 'tokyo-night\n' > /tmp/omarchy-home/.local/state/omarchy/current/theme.name 2>/dev/null || true
        _theme_state=active
    fi
    _theme_find="$R/find"
    [ -x "$_theme_find" ] || _theme_find=find
    _theme_files=$("$_theme_find" "$R/omarchy/themes" -type f 2>/dev/null | wc -l | tr -d ' ')
    _theme_assets=$("$_theme_find" "$R/omarchy/themes" -type f ! -name 'colors.toml' 2>/dev/null | wc -l | tr -d ' ')
    say "omarchy_theme_state=$_theme_state"
    say "omarchy_theme_name=tokyo-night"
    say "omarchy_theme_colors_sha256=$(sha256sum /tmp/omarchy-home/.local/state/omarchy/current/theme/colors.toml 2>/dev/null | cut -d' ' -f1)"
    say "omarchy_theme_assets_present=${_theme_assets:-0}"
    say "omarchy_theme_files=${_theme_files:-0}"
    say "omarchy_theme_background_link=$([ -e /tmp/omarchy-home/.local/state/omarchy/current/background ] && echo present || echo absent)"
    # D249: record the staged clipboard helper closure and stock launcher
    # prerequisites before starting the unmodified shell. The launcher path is
    # not fabricated: systemd-cat/journald, uwsm and a session bus are absent.
    _cl_perl_probe=$(/tmp/omarchy-shell-run.sh "$R/perl" -MEncode=decode,FB_CROAK,LEAVE_SRC -MJSON::PP=encode_json -e 'print encode_json(decode("UTF-8","ok"))' 2>&1 | head -c 120)
    say "omarchy_clipboard_perl_probe=${_cl_perl_probe:-failed}"
    say "omarchy_clipboard_jq_version=$(/tmp/omarchy-shell-run.sh "$R/jq" --version 2>&1 | head -n1)"
    say "omarchy_clipboard_setpriv_version=$(/tmp/omarchy-shell-run.sh "$R/setpriv" --version 2>&1 | head -n1)"
    say "omarchy_clipboard_tool_source_setpriv=$(command -v setpriv 2>/dev/null || echo missing)"
    say "omarchy_clipboard_tool_source_perl=$(command -v perl 2>/dev/null || echo missing)"
    say "omarchy_clipboard_tool_source_jq=$(command -v jq 2>/dev/null || echo missing)"
    say "omarchy_clipboard_tool_source_mktemp=$(command -v mktemp 2>/dev/null || echo missing)"
    say "omarchy_clipboard_tool_source_timeout=$(command -v timeout 2>/dev/null || echo missing)"
    say "omarchy_launch_shell_file=$([ -f "$R/omarchy/bin/omarchy-launch-shell" ] && echo present || echo absent)"
    say "omarchy_launch_shell_sha256=$(sha256sum "$R/omarchy/bin/omarchy-launch-shell" 2>/dev/null | cut -d' ' -f1)"
    say "omarchy_launch_shell_prereq_systemd_cat=$(command -v systemd-cat >/dev/null 2>&1 && echo present || echo missing)"
    say "omarchy_launch_shell_prereq_logger=$(command -v logger >/dev/null 2>&1 && echo present || echo missing)"
    say "omarchy_launch_shell_prereq_systemd_runtime=$([ -d /run/systemd ] && echo present || echo missing)"
    say "omarchy_launch_shell_prereq_uwsm=$(command -v uwsm >/dev/null 2>&1 && echo present || echo missing)"
    say "omarchy_launch_shell_prereq_dbus=$([ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ] && echo present || echo missing)"
    say "omarchy_launch_shell_used=direct_quickshell_launch"
    /tmp/omarchy-shell-run.sh "$R/quickshell" -n -p "$R/omarchy/shell" > /tmp/qs.out 2> /tmp/qs.err &
    _qs_pid=$!
    say "omarchy_shell_pid=$_qs_pid"
    _j=0; _qs_layers=no
    while [ "$_j" -lt 120 ]; do
        kill -0 "$_qs_pid" 2>/dev/null || break
        hyprctl -j layers > /tmp/qs-layers.json 2>/tmp/qs-layers.err || true
        if grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-bar"' /tmp/qs-layers.json 2>/dev/null && \
           grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-background"' /tmp/qs-layers.json 2>/dev/null; then
            _qs_layers=yes
            break
        fi
        sleep 1; _j=$((_j + 1))
    done
    _qs_alive=no; kill -0 "$_qs_pid" 2>/dev/null && _qs_alive=yes
    say "omarchy_shell_wait_s=$_j"
    say "omarchy_shell_layers=$_qs_layers"
    say "omarchy_shell_alive=$_qs_alive"
    say "omarchy_shell_layer_namespaces=$(grep -oE '"namespace"[[:space:]]*:[[:space:]]*"[^"]*"' /tmp/qs-layers.json 2>/dev/null | sed 's/.*"\([^"]*\)"$/\1/' | tr '\n' ',' | sed 's/,$//')"
    say "omarchy_shell_layers_json=$(tr '\n' ' ' < /tmp/qs-layers.json 2>/dev/null | head -c 2400)"
    _ping=$(/tmp/omarchy-shell-run.sh "$R/quickshell" ipc -n -p "$R/omarchy/shell" call -- shell ping 2>/tmp/qs-ping.err | tr '\n' ' ' | head -c 200)
    say "omarchy_shell_ipc_ping=${_ping:-empty}"
    say "omarchy_shell_ipc_ping_err=$(head -c 300 /tmp/qs-ping.err 2>/dev/null | tr '\n' ' ')"
    _plugins=$(/tmp/omarchy-shell-run.sh "$R/quickshell" ipc -n -p "$R/omarchy/shell" call -- shell listPlugins 2>/dev/null | head -c 1500)
    say "omarchy_shell_list_plugins=$(printf '%s' "$_plugins" | tr '\n' ' ')"
    # D249: stock shell shortcut list and Hyprland bind inventory.
    _sc_file="$R/omarchy/default/omarchy/shortcuts"
    _sc_entries=0; _sc_sha=unknown
    if [ -f "$_sc_file" ]; then
        _sc_entries=$(grep -cvE '^[[:space:]]*(#|$)' "$_sc_file" 2>/dev/null || true)
        _sc_sha=$(sha256sum "$_sc_file" 2>/dev/null | cut -d' ' -f1)
    fi
    say "omarchy_shortcuts_file_entries=${_sc_entries:-0}"
    say "omarchy_shortcuts_file_sha256=${_sc_sha:-unknown}"
    hyprctl -j binds > /tmp/shortcut-binds.json 2> /tmp/shortcut-binds.err || true
    _sc_binds=$(grep -o '"dispatcher"' /tmp/shortcut-binds.json 2>/dev/null | wc -l | tr -d ' ')
    _sc_gbinds=$(grep -oE '"dispatcher"[[:space:]]*:[[:space:]]*"global"' /tmp/shortcut-binds.json 2>/dev/null | wc -l | tr -d ' ')
    say "omarchy_shortcuts_hypr_binds=${_sc_binds:-0}"
    say "omarchy_shortcuts_hypr_global_binds=${_sc_gbinds:-0}"
    say "omarchy_shortcuts_hypr_binds_err=$(head -c 120 /tmp/shortcut-binds.err 2>/dev/null | tr '\n' ' ')"
    _ws_before=$(hyprctl -j monitors 2>/dev/null | tr '\n' ' ' | sed -n 's/.*"activeWorkspace": *{[^}]*"id": *\([0-9]*\).*/\1/p' | head -n1)
    say "omarchy_shell_workspace_before=${_ws_before:-unknown}"
    /tmp/omarchy-shell-run.sh "$R/foot" --app-id=compat-shell-foot --title=compat-shell-foot -e /bin/sh -c 'sleep 40' > /tmp/shell-foot.log 2>&1 &
    _foot_pid=$!
    _m=0; _foot_mapped=no
    while [ "$_m" -lt 20 ]; do
        kill -0 "$_foot_pid" 2>/dev/null || break
        if hyprctl -j clients 2>/dev/null | grep -q 'compat-shell-foot'; then _foot_mapped=yes; break; fi
        sleep 0.5; _m=$((_m + 1))
    done
    say "omarchy_shell_foot_pid=$_foot_pid wait_halfs=$_m"
    say "omarchy_shell_foot_mapped=$_foot_mapped"
    say "omarchy_shell_activewindow=$(hyprctl -j activewindow 2>/dev/null | tr '\n' ' ' | head -c 400)"
    grim /tmp/shell-before.png > /tmp/shell-grim-before.log 2>&1; _gb_rc=$?
    say "omarchy_shell_grim_before_exit=$_gb_rc"
    say "omarchy_shell_grim_before_size=$(stat -c %s /tmp/shell-before.png 2>/dev/null || echo 0)"
    say "omarchy_shell_grim_before_sha256=$(sha256sum /tmp/shell-before.png 2>/dev/null | cut -d' ' -f1)"
    say_png_pixels before /tmp/shell-before.png
    _disp=$(hyprctl dispatch 'hl.dsp.focus({ workspace = "2" })' 2>&1 | tr '\n' ' ' | head -c 160)
    say "omarchy_shell_dispatch_workspace2=${_disp:-empty}"
    _w=0; _ws_after=""
    while [ "$_w" -lt 20 ]; do
        hyprctl -j monitors > /tmp/qs-monitors-after.json 2>/dev/null || true
        _ws_after=$(tr '\n' ' ' < /tmp/qs-monitors-after.json 2>/dev/null | sed -n 's/.*"activeWorkspace": *{[^}]*"id": *\([0-9]*\).*/\1/p' | head -n1)
        [ "$_ws_after" = "2" ] && break
        sleep 0.5; _w=$((_w + 1))
    done
    say "omarchy_shell_workspace_after=${_ws_after:-unknown}"
    say "omarchy_shell_workspace_wait_halfs=$_w"
    hyprctl -j workspaces > /tmp/qs-workspaces-after.json 2>/dev/null || true
    say "omarchy_shell_workspace_count=$(tr -cd '{' < /tmp/qs-workspaces-after.json 2>/dev/null | wc -c | tr -d ' ')"
    _cc=$(hyprctl clients 2>/dev/null | grep -c '^Window ' || true)
    say "omarchy_shell_client_count=${_cc:-0}"
    say "omarchy_shell_clients_json=$(hyprctl -j clients 2>/dev/null | tr '\n' ' ' | head -c 1200)"
    grim /tmp/shell-after.png > /tmp/shell-grim-after.log 2>&1; _ga_rc=$?
    say "omarchy_shell_grim_after_exit=$_ga_rc"
    say "omarchy_shell_grim_after_size=$(stat -c %s /tmp/shell-after.png 2>/dev/null || echo 0)"
    say "omarchy_shell_grim_after_sha256=$(sha256sum /tmp/shell-after.png 2>/dev/null | cut -d' ' -f1)"
    # D248: workspace-2 baseline frame for real shell menu-overlay comparison.
    grim /tmp/shell-ws2.png > /tmp/shell-grim-ws2.log 2>&1; _gw_rc=$?
    _ws2_sha=$(sha256sum /tmp/shell-ws2.png 2>/dev/null | cut -d' ' -f1)
    say "omarchy_shell_grim_ws2_exit=$_gw_rc"
    say "omarchy_shell_grim_ws2_size=$(stat -c %s /tmp/shell-ws2.png 2>/dev/null || echo 0)"
    say "omarchy_shell_grim_ws2_sha256=$_ws2_sha"
    say_png_pixels ws2 /tmp/shell-ws2.png
    # D248: real unmodified shell IPC menu overlay open/hide workflow.
    /tmp/omarchy-shell-run.sh "$R/quickshell" ipc -n -p "$R/omarchy/shell" call -- shell toggle omarchy.menu '{"menu":"root"}' > /tmp/menu-open.out 2> /tmp/menu-open.err; _open_rc=$?
    say "omarchy_menu_open_ipc_exit=$_open_rc"
    say "omarchy_menu_open_ipc_err=$(head -c 160 /tmp/menu-open.err 2>/dev/null | tr '\n' ' ')"
    _mw=0; _menu_open=no
    while [ "$_mw" -lt 40 ]; do
        hyprctl -j layers > /tmp/menu-layers.json 2>/dev/null || true
        if grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-menu"' /tmp/menu-layers.json 2>/dev/null; then
            _menu_open=yes
            break
        fi
        kill -0 "$_qs_pid" 2>/dev/null || break
        sleep 0.5; _mw=$((_mw + 1))
    done
    say "omarchy_menu_open_layer=$_menu_open wait_halfs=$_mw"
    say "omarchy_menu_open_geometry=$(tr '\n' ' ' < /tmp/menu-layers.json 2>/dev/null | tr -s ' ' | tr '{' '\n' | grep '"namespace": "omarchy-menu"' | head -n1 | tr -d '\n' | cut -c1-240)"
    grim /tmp/shell-menu-open.png > /tmp/shell-grim-menu-open.log 2>&1; _gmo=$?
    _menu_open_sha=$(sha256sum /tmp/shell-menu-open.png 2>/dev/null | cut -d' ' -f1)
    say "omarchy_menu_open_grim_exit=$_gmo"
    say "omarchy_menu_open_size=$(stat -c %s /tmp/shell-menu-open.png 2>/dev/null || echo 0)"
    say "omarchy_menu_open_sha256=$_menu_open_sha"
    say "omarchy_menu_open_changed=$([ -n "$_menu_open_sha" ] && [ "$_menu_open_sha" != "$_ws2_sha" ] && echo yes || echo no)"
    say_png_pixels menu_open /tmp/shell-menu-open.png
    /tmp/omarchy-shell-run.sh "$R/quickshell" ipc -n -p "$R/omarchy/shell" call -- shell hide omarchy.menu > /tmp/menu-hide.out 2> /tmp/menu-hide.err; _hide_rc=$?
    say "omarchy_menu_hide_ipc_exit=$_hide_rc"
    say "omarchy_menu_hide_ipc_err=$(head -c 160 /tmp/menu-hide.err 2>/dev/null | tr '\n' ' ')"
    _mw=0; _menu_gone=no
    while [ "$_mw" -lt 40 ]; do
        hyprctl -j layers > /tmp/menu-layers-closed.json 2>/dev/null || true
        if ! grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-menu"' /tmp/menu-layers-closed.json 2>/dev/null; then
            _menu_gone=yes
            break
        fi
        kill -0 "$_qs_pid" 2>/dev/null || break
        sleep 0.5; _mw=$((_mw + 1))
    done
    say "omarchy_menu_hide_layer_gone=$_menu_gone wait_halfs=$_mw"
    grim /tmp/shell-menu-closed.png > /tmp/shell-grim-menu-closed.log 2>&1; _gmc=$?
    _menu_closed_sha=$(sha256sum /tmp/shell-menu-closed.png 2>/dev/null | cut -d' ' -f1)
    say "omarchy_menu_hide_grim_exit=$_gmc"
    say "omarchy_menu_hide_sha256=$_menu_closed_sha"
    say "omarchy_menu_hide_restored=$([ -n "$_menu_closed_sha" ] && [ "$_menu_closed_sha" = "$_ws2_sha" ] && echo yes || echo no)"
    _menu_alive=no; kill -0 "$_qs_pid" 2>/dev/null && _menu_alive=yes
    say "omarchy_menu_shell_alive=$_menu_alive"
    # D249: real wl-clipboard roundtrip under the guest Hyprland compositor
    # plus the unmodified stock clipboard plugin capture path. The staged
    # jq/setpriv/perl+mktemp/timeout closure lets the stock watcher write the
    # real clipboard-history.json; record exact capture evidence, never fake it.
    _clip_ok=no; _clip_wait=0; _clip_hist=no; _clip_hw=0
    if [ -x "$R/wl-copy" ] && [ -x "$R/wl-paste" ]; then
        _clip_payload="pikes-guest-clipboard-d249"
        printf '%s' "$_clip_payload" | /tmp/omarchy-shell-run.sh "$R/wl-copy" --type text/plain > /tmp/clip-copy.log 2>&1 || true
        _got=""
        while [ "$_clip_wait" -lt 20 ]; do
            _got=$(/tmp/omarchy-shell-run.sh "$R/wl-paste" --no-newline 2>/tmp/clip-paste.err | head -c 120)
            if [ "$_got" = "$_clip_payload" ]; then _clip_ok=yes; break; fi
            sleep 0.25; _clip_wait=$((_clip_wait + 1))
        done
        printf '%s' "$_clip_payload" | /tmp/omarchy-shell-run.sh "$R/omarchy/shell/plugins/clipboard/capture.sh" text > /tmp/clip-capture.out 2> /tmp/clip-capture.err; _cap_rc=$?
        _cap_out=$(head -c 240 /tmp/clip-capture.out 2>/dev/null)
        say "omarchy_clipboard_capture_direct=$([ "$_cap_rc" = 0 ] && printf '%s' "$_cap_out" | grep -q "$_clip_payload" && echo ok || echo failed)"
        say "omarchy_clipboard_capture_direct_err=$(head -c 300 /tmp/clip-capture.err 2>/dev/null | tr '\n' ' ')"
        while [ "$_clip_hw" -lt 40 ]; do
            if [ -f /tmp/omarchy-home/.local/state/omarchy/clipboard-history.json ] && \
                    grep -q "$_clip_payload" /tmp/omarchy-home/.local/state/omarchy/clipboard-history.json 2>/dev/null; then
                _clip_hist=yes; break
            fi
            sleep 0.25; _clip_hw=$((_clip_hw + 1))
        done
        /tmp/omarchy-shell-run.sh "$R/wl-copy" --clear >/dev/null 2>&1 || true
        say "omarchy_clipboard_roundtrip=$_clip_ok wait_quarters=$_clip_wait"
        say "omarchy_clipboard_stock_history_captured=$_clip_hist history_wait_quarters=$_clip_hw"
        say "omarchy_clipboard_copy_log=$(head -c 160 /tmp/clip-copy.log 2>/dev/null | tr '\n' ' ')"
        say "omarchy_clipboard_paste_err=$(head -c 160 /tmp/clip-paste.err 2>/dev/null | tr '\n' ' ')"
    else
        say "omarchy_clipboard_roundtrip=no_tools"
    fi
    say "omarchy_clipboard_history_file=$([ -f /tmp/omarchy-home/.local/state/omarchy/clipboard-history.json ] && echo present || echo absent)"
    say "omarchy_clipboard_history_sha256=$(sha256sum /tmp/omarchy-home/.local/state/omarchy/clipboard-history.json 2>/dev/null | cut -d' ' -f1)"
    say "omarchy_clipboard_history_head=$(head -c 240 /tmp/omarchy-home/.local/state/omarchy/clipboard-history.json 2>/dev/null | tr '\n' ' ')"
    say "omarchy_clipboard_helper_setpriv=$(command -v setpriv >/dev/null 2>&1 && echo present || echo missing)"
    say "omarchy_clipboard_helper_perl=$(command -v perl >/dev/null 2>&1 && echo present || echo missing)"
    say "omarchy_clipboard_helper_jq=$(command -v jq >/dev/null 2>&1 && echo present || echo missing)"
    say "omarchy_clipboard_qs_capture_errors=$(grep -cE 'capture\.sh|Can.t locate|perl: not found|jq: not found|setpriv: not found|wl-paste: not found' /tmp/qs.err 2>/dev/null || true)"
    # D249: trigger the stock shell's registered omarchy:menu.root global
    # shortcut through Hyprland's real Lua dispatcher (the same action the
    # pinned SUPER+SPACE binding runs) and observe the real menu overlay.
    say "omarchy_shortcut_shell_alive_before=$(kill -0 "$_qs_pid" 2>/dev/null && echo yes || echo no)"
    _sc_disp=$(hyprctl dispatch 'hl.dsp.global("omarchy:menu.root")' 2>&1 | tr '\n' ' ' | head -c 160)
    say "omarchy_shortcut_dispatch=${_sc_disp:-empty}"
    _sw=0; _sc_menu=no
    while [ "$_sw" -lt 40 ]; do
        hyprctl -j layers > /tmp/shortcut-layers.json 2>/dev/null || true
        if grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-menu"' /tmp/shortcut-layers.json 2>/dev/null; then
            _sc_menu=yes; break
        fi
        kill -0 "$_qs_pid" 2>/dev/null || break
        sleep 0.5; _sw=$((_sw + 1))
    done
    say "omarchy_shortcut_menu_open=$_sc_menu wait_halfs=$_sw"
    say "omarchy_shortcut_shell_alive_open=$(kill -0 "$_qs_pid" 2>/dev/null && echo yes || echo no)"
    grim /tmp/shell-shortcut-menu.png > /tmp/shell-grim-shortcut.log 2>&1; _gsc=$?
    _sc_menu_sha=$(sha256sum /tmp/shell-shortcut-menu.png 2>/dev/null | cut -d' ' -f1)
    say "omarchy_shortcut_menu_grim_exit=$_gsc"
    say "omarchy_shortcut_menu_sha256=$_sc_menu_sha"
    say "omarchy_shortcut_menu_changed=$([ -n "$_sc_menu_sha" ] && [ -n "$_ws2_sha" ] && [ "$_sc_menu_sha" != "$_ws2_sha" ] && echo yes || echo no)"
    say_png_pixels shortcut_menu /tmp/shell-shortcut-menu.png
    # The stock menu shortcut toggles; dispatch the same global shortcut again
    # to close it and observe the real shell restore its baseline layer stack.
    _sc_hide=$(hyprctl dispatch 'hl.dsp.global("omarchy:menu.root")' 2>&1 | tr '\n' ' ' | head -c 160)
    say "omarchy_shortcut_hide_dispatch=${_sc_hide:-empty}"
    _sw=0; _sc_gone=no
    while [ "$_sw" -lt 40 ]; do
        hyprctl -j layers > /tmp/shortcut-layers-closed.json 2>/dev/null || true
        if ! grep -Eq '"namespace"[[:space:]]*:[[:space:]]*"omarchy-menu"' /tmp/shortcut-layers-closed.json 2>/dev/null; then
            _sc_gone=yes; break
        fi
        kill -0 "$_qs_pid" 2>/dev/null || break
        sleep 0.5; _sw=$((_sw + 1))
    done
    say "omarchy_shortcut_hide_layer_gone=$_sc_gone wait_halfs=$_sw"
    say "omarchy_shortcut_shell_alive=$(kill -0 "$_qs_pid" 2>/dev/null && echo yes || echo no)"
    _theme_failed=$(cat /tmp/qs.out /tmp/qs.err 2>/dev/null | grep -c 'theme.name failed' || true)
    say "omarchy_theme_name_failed=${_theme_failed:-0}"
    say "omarchy_shell_stdout_head=$(head -c 1200 /tmp/qs.out 2>/dev/null | tr '\n' ' ')"
    say "omarchy_shell_stdout_tail=$(tail -n 20 /tmp/qs.out 2>/dev/null | tr '\n' ' ' | head -c 1600)"
    say "omarchy_shell_stderr_head=$(head -c 1200 /tmp/qs.err 2>/dev/null | tr '\n' ' ')"
    say "omarchy_shell_stderr_tail=$(tail -n 12 /tmp/qs.err 2>/dev/null | tr '\n' ' ' | head -c 1200)"
    kill "$_foot_pid" 2>/dev/null || true
    kill "$_qs_pid" 2>/dev/null || true
    _k=0
    while [ "$_k" -lt 10 ]; do
        kill -0 "$_qs_pid" 2>/dev/null || break
        sleep 0.5; _k=$((_k + 1))
    done
    kill -9 "$_qs_pid" 2>/dev/null || true
    wait "$_qs_pid" 2>/dev/null || true
    _qs_gone=yes; kill -0 "$_qs_pid" 2>/dev/null && _qs_gone=no
    say "omarchy_shell_stopped=$_qs_gone"
    say "omarchy_shell_probe=done"
}
say "mode=guest start kernel=$(uname -r) uid=$(id -u 2>/dev/null || echo 0)"
export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/run XDG_CACHE_HOME=/tmp/home/.cache XDG_CONFIG_HOME=/tmp/home/.config
export LD_LIBRARY_PATH="$R/lib"
export MAIN=/tmp/home
mkdir -p /tmp/home/.cache /tmp/home/.config/hypr /tmp/run /run /tmp/tmp /dev/pts /dev/shm 2>/dev/null || true
chmod 700 /tmp/run /tmp/home 2>/dev/null || true
chmod 1777 /dev/shm 2>/dev/null || true
/bin/busybox mount -t tmpfs -o mode=1777 tmpfs /dev/shm 2>/dev/null || true
/bin/busybox mount -t devpts -o newinstance,ptmxmode=0666 devpts /dev/pts 2>/dev/null || /bin/busybox mount -t devpts none /dev/pts 2>/dev/null || true
[ -e /dev/ptmx ] || /bin/busybox mknod /dev/ptmx c 5 2 2>/dev/null || true
chmod 666 /dev/ptmx /dev/pts/ptmx 2>/dev/null || true
export TMPDIR=/tmp/tmp
unset WAYLAND_DISPLAY DISPLAY HYPRLAND_INSTANCE_SIGNATURE || true
# Identify DRM nodes (log sysfs evidence; card*-Virtual-* children are ignored).
for c in /sys/class/drm/card[0-9]*; do
    [ -e "$c" ] || continue
    n=${c##*/}
    drv=$(basename "$(readlink -f "$c/device/driver" 2>/dev/null || echo unknown)")
    uev=$(tr '\n' ' ' < "$c/device/uevent" 2>/dev/null | head -c 200)
    say "drm_node=$n driver=$drv uevent=$uev"
done
for r in /sys/class/drm/renderD*; do
    [ -e "$r" ] || continue
    say "render_node=${r##*/} device=$(readlink -f "$r/device" 2>/dev/null || echo unknown)"
done
# Seat daemon inside the disposable guest (root-run; synthetic, no host devices).
SEATD_LOG=/tmp/seatd.log
"$R/seatd" -l info > "$SEATD_LOG" 2>&1 &
seatd_pid=$!
i=0
while [ "$i" -lt 20 ]; do
    [ -S /run/seatd.sock ] && break
    sleep 1
    i=$((i + 1))
done
if [ -S /run/seatd.sock ]; then say "seatd=socket_ready pid=$seatd_pid"; else say "seatd=socket_missing pid=$seatd_pid"; fi
# Pick the card that owns the render node (virtio-gpu), else a KMS card.
DRM_CARD=""
for r in /sys/class/drm/renderD*; do
    [ -e "$r" ] || continue
    rdev=$(readlink -f "$r/device" 2>/dev/null || true)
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
say "drm_selected=${DRM_CARD:-none}"
[ -n "$DRM_CARD" ] && export AQ_DRM_DEVICES="$DRM_CARD"
# Minimal Hyprland Lua config (same shape as pinned Omarchy headless test).
cat > /tmp/home/.config/hypr/hyprland.lua <<'EOF'
hl.config({
  misc = {
    disable_hyprland_logo = true,
    disable_splash_rendering = true,
  },
  animations = {
    enabled = false,
  },
  debug = {
    enable_stdout_logs = true,
  },
})
EOF
say "hyprland_version=$(LD_LIBRARY_PATH="$R/lib" "$R/Hyprland" --version 2>&1 | head -n1)"
say "hyprland_binary_sha256=$(sha256sum "$R/Hyprland" 2>/dev/null | cut -d' ' -f1 || echo none)"
export HYPRLAND_NO_CRASHREPORTER=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_RT=1
export GALLIUM_DRIVER=llvmpipe MESA_LOADER_DRIVER_OVERRIDE=kms_swrast
export LIBGL_DRIVERS_PATH="$R/dri"
export __EGL_VENDOR_LIBRARY_FILENAMES="$R/glvnd/50_mesa.json"
export MESA_DEBUG=1 LIBGL_DEBUG=verbose EGL_LOG_LEVEL=debug
export AQ_NO_MODIFIERS=1
[ -e /dev/ptmx ] || mknod /dev/ptmx c 5 2 2>/dev/null || true
chmod 666 /dev/ptmx 2>/dev/null || true
export XDG_DATA_DIRS="$R/share:/usr/share"
# Fonts/fontconfig for the real unmodified foot client.
mkdir -p /usr/share/fonts /etc/fonts /usr/share/glvnd/egl_vendor.d 2>/dev/null || true
cp -a "$R/share/fonts/." /usr/share/fonts/ 2>/dev/null || true
cp -a "$R/share/fonts-conf/." /etc/fonts/ 2>/dev/null || true
cp -a "$R/glvnd/50_mesa.json" /usr/share/glvnd/egl_vendor.d/ 2>/dev/null || true
mkdir -p /usr/lib/dri /usr/lib/gbm /usr/lib/locale /usr/share/xkeyboard-config-2 /usr/share/X11/locale /usr/share/libinput 2>/dev/null || true
cp -a "$R/dri/." /usr/lib/dri/ 2>/dev/null || true
cp -a "$R/gbm/." /usr/lib/gbm/ 2>/dev/null || true
cp -a "$R/locale/." /usr/lib/locale/ 2>/dev/null || true
cp -a "$R/xkb/." /usr/share/xkeyboard-config-2/ 2>/dev/null || true
cp -a "$R/x11-locale/." /usr/share/X11/locale/ 2>/dev/null || true
cp -a "$R/libinput/." /usr/share/libinput/ 2>/dev/null || true
export LOCPATH=/usr/lib/locale
"$R/Hyprland" --i-am-really-stupid -c /tmp/home/.config/hypr/hyprland.lua > /tmp/hypr-run.log 2>&1 &
hypr_pid=$!
say "hyprland_started pid=$hypr_pid"
ready=0
sig=""
i=0
while [ "$i" -lt 90 ]; do
    sig=$(ls /tmp/run/hypr 2>/dev/null | head -n1 || true)
    if [ -n "$sig" ] && [ -d "/tmp/run/hypr/$sig" ]; then
        if XDG_RUNTIME_DIR=/tmp/run HYPRLAND_INSTANCE_SIGNATURE="$sig" "$R/hyprctl" -j version >/tmp/ctl-version.json 2>/tmp/ctl-version.err; then
            ready=1
            break
        fi
    fi
    if ! kill -0 "$hypr_pid" 2>/dev/null; then break; fi
    sleep 1
    i=$((i + 1))
done
say "hyprland_sig=${sig:-none} ready=$ready wait_s=$i"
if [ "$ready" = "1" ]; then
    export HYPRLAND_INSTANCE_SIGNATURE="$sig"
    hyprctl -j monitors > /tmp/monitors.json 2>/tmp/monitors.err || true
    hyprctl -j workspaces > /tmp/workspaces.json 2>/tmp/workspaces.err || true
    hyprctl workspaces > /tmp/workspaces.txt 2>/dev/null || true
    hyprctl configerrors > /tmp/configerrors.txt 2>/dev/null || true
    say "hyprctl_version=$(head -c 300 /tmp/ctl-version.json 2>/dev/null | tr '\n' ' ')"
    say "hyprctl_monitors=$(head -c 600 /tmp/monitors.json 2>/dev/null | tr '\n' ' ')"
    say "hyprctl_workspaces_json=$(head -c 800 /tmp/workspaces.json 2>/dev/null | tr '\n' ' ')"
    say "hyprctl_workspaces_count=$(head -c 4000 /tmp/workspaces.json 2>/dev/null | tr -cd '{' | wc -c | tr -d ' ')"
    say "hyprctl_configerrors=$(head -c 300 /tmp/configerrors.txt 2>/dev/null | tr '\n' ' ')"
    say "hyprctl_active_workspace=$(tr '\n' ' ' < /tmp/monitors.json 2>/dev/null | sed -n 's/.*"activeWorkspace": *{[^}]*"id": *\([0-9]*\).*/\1/p' | head -n1)"
    say "hypr_sockets=$(ls -a /tmp/run/hypr/$sig 2>/dev/null | tr '\n' ' ')"
    # Probe exposed Wayland globals from a real unmodified client.
    wl=$(ls /tmp/run/wayland-* 2>/dev/null | head -n1 || true)
    if [ -n "$wl" ]; then
        export WAYLAND_DISPLAY="${wl##*/}"
        say "wayland_socket=${wl##*/}"
        wayland-info 2>/tmp/wayland-info.err | grep '^interface:' | while IFS= read -r l; do
            printf 'PIKES-COMPAT: global %s\n' "$l"
        done
        # Connect one real unmodified client (foot) and inspect via IPC.
        export TERM=xterm-256color LANG=C.UTF-8 LC_ALL=C.UTF-8 USER=root LOGNAME=root SHELL=/bin/sh
        printf 'root:x:0:0:root:/tmp/home:/bin/sh\n' > /etc/passwd 2>/dev/null || true
        printf 'root:x:0:\n' > /etc/group 2>/dev/null || true
        say "pty_nodes=$(ls -la /dev/ptmx /dev/pts 2>&1 | tr '\n' ' ')"
        foot --app-id=compat-foot --title=compat-foot -e /bin/sh -c 'sleep 20' > /tmp/foot.log 2>&1 &
        foot_pid=$!
        i=0
        mapped=0
        while [ "$i" -lt 20 ]; do
            if ! kill -0 "$foot_pid" 2>/dev/null; then break; fi
            if hyprctl clients 2>/dev/null | grep -q 'compat-foot'; then mapped=1; break; fi
            sleep 0.5
            i=$((i + 1))
        done
        alive=no; kill -0 "$foot_pid" 2>/dev/null && alive=yes
        if [ "$alive" = "no" ]; then
            if wait "$foot_pid" 2>/dev/null; then foot_rc=0; else foot_rc=$?; fi
            say "foot_exit=$foot_rc"
        fi
        say "foot_pid=$foot_pid alive=$alive mapped=$mapped wait_halfs=$i"
        say "foot_log=$(head -c 500 /tmp/foot.log 2>/dev/null | tr '\n' ' ')"
        hyprctl clients > /tmp/clients.txt 2>/tmp/clients.err || true
        _c=$(grep -c '^Window ' /tmp/clients.txt 2>/dev/null || true)
        say "hyprctl_clients=${_c:-0}"
        foot_m=$(awk '/^Window /{w=$0} /mapped: 1/{if (w ~ /compat-foot/) {print "yes"; exit}}' /tmp/clients.txt 2>/dev/null || true)
        say "foot_mapped=${foot_m:-no}"
        say "hyprctl_clients_head=$(head -c 1000 /tmp/clients.txt 2>/dev/null | tr '\n' ' ')"
        say "hyprctl_clients_err=$(head -c 200 /tmp/clients.err 2>/dev/null | tr '\n' ' ')"
        grep -aE 'WARN|ERR|ERROR|CRITICAL|failed|Failed|MESA|EGL|egl|DRM|drm|renderer|gbm|GBM|loader|driver' /tmp/hypr-run.log 2>/dev/null | head -n 30 | while IFS= read -r l; do say "hyprwarn $l"; done
        for lg in /tmp/run/hypr/*/hyprland.log; do
            [ -f "$lg" ] || continue
            grep -aE 'WARN|ERR|ERROR|CRITICAL|failed|Failed|renderer|EGL|egl|DRM|drm|MESA|GBM|gbm|Vendor|Renderer|Using:|Loaded|loader|CDRMRenderer' "$lg" 2>/dev/null | head -n 90 | while IFS= read -r l; do say "hyprruntime $l"; done
        done
        # Capture a real screenshot through Hyprland's screencopy protocol.
        grim -o Virtual-2 /tmp/shot.png > /tmp/grim.log 2>&1; grim_rc=$?
        if [ "$grim_rc" != "0" ]; then
            grim /tmp/shot.png > /tmp/grim2.log 2>&1; grim_rc=$?
            say "grim_retry_exit=$grim_rc log=$(head -c 300 /tmp/grim2.log 2>/dev/null | tr '\n' ' ')"
        fi
        say "grim_exit=$grim_rc"
        say "grim_log=$(head -c 300 /tmp/grim.log 2>/dev/null | tr '\n' ' ')"
        say "grim_size=$(stat -c %s /tmp/shot.png 2>/dev/null || echo 0)"
        say "grim_sha256=$(sha256sum /tmp/shot.png 2>/dev/null | cut -d' ' -f1 || echo none)"
        say "grim_magic=$(head -c 8 /tmp/shot.png 2>/dev/null | od -An -tx1 | tr -d ' \n')"
        say "grim_ihdr=$(head -c 24 /tmp/shot.png 2>/dev/null | tail -c 8 | od -An -tx1 | tr -d ' \n')"
        kill "$foot_pid" 2>/dev/null || true
        sleep 0.5
        # Default pinned Hyprland reference fullscreen/focus probe (minimal config).
        fullscreen_probe default
        dwindle_probe default dw
        decoration_probe defaultdec
    else
        say "wayland_socket=missing"
    fi
    say "result=RAN"
else
    say "result=BLOCKED"
    if kill -0 "$hypr_pid" 2>/dev/null; then
        say "hyprland_alive=yes"
    else
        say "hyprland_alive=no"
    fi
    grep -aE 'libseat|DRM Backend|no allocator|No backend|Cannot open backend|failed|Failed|ERROR|CRITICAL|WARN' /tmp/hypr-run.log 2>/dev/null | head -n 20 | while IFS= read -r l; do
        say "log $l"
    done
    tail -n 12 /tmp/hypr-run.log 2>/dev/null | while IFS= read -r l; do say "logtail $l"; done
    for lg in /tmp/run/hypr/*/hyprland.log; do
        [ -f "$lg" ] || continue
        tail -n 12 "$lg" 2>/dev/null | while IFS= read -r l; do say "runtime $l"; done
    done
    tail -n 8 /tmp/seatd.log 2>/dev/null | while IFS= read -r l; do say "seatdlog $l"; done
fi
if [ -n "$(ls /tmp/run/hypr/*/hyprland.log 2>/dev/null || true)" ]; then
    say "runtime_log_present=yes"
fi
kill "$hypr_pid" 2>/dev/null || true
sleep 1
# Pinned Omarchy-config fullscreen/focus reference phase: run pinned Hyprland
# over the unmodified pinned Omarchy config staged in $_rt/omarchy. If that
# full config cannot start, report it honestly; otherwise probe the actual
# configured behavior under the same workload.
rm -rf /tmp/run/hypr /tmp/run/wayland-* /tmp/omarchy-home 2>/dev/null || true
mkdir -p /tmp/omarchy-home/.config/hypr /tmp/omarchy-home/.local/state /tmp/omarchy-home/.cache /tmp/run 2>/dev/null || true
if [ -d "$R/omarchy/config/hypr" ]; then
    cp -a "$R/omarchy/config/hypr/." /tmp/omarchy-home/.config/hypr/ 2>/dev/null || true
fi
_old_home=$HOME; _old_xdg_cfg=$XDG_CONFIG_HOME; _old_xdg_state=${XDG_STATE_HOME:-}; _old_omarchy=${OMARCHY_PATH:-}
_old_hypr_sig=${HYPRLAND_INSTANCE_SIGNATURE:-}
export HOME=/tmp/omarchy-home XDG_CONFIG_HOME=/tmp/omarchy-home/.config XDG_STATE_HOME=/tmp/omarchy-home/.local/state OMARCHY_PATH="$R/omarchy"
unset HYPRLAND_INSTANCE_SIGNATURE WAYLAND_DISPLAY || true
"$R/Hyprland" --i-am-really-stupid -c /tmp/omarchy-home/.config/hypr/hyprland.lua > /tmp/hypr-omarchy.log 2>&1 &
_om_pid=$!
_om_ready=0; _om_sig=""; _j=0
while [ "$_j" -lt 90 ]; do
    _om_sig=$(ls /tmp/run/hypr 2>/dev/null | head -n1 || true)
    if [ -n "$_om_sig" ] && [ -d "/tmp/run/hypr/$_om_sig" ]; then
        if XDG_RUNTIME_DIR=/tmp/run HYPRLAND_INSTANCE_SIGNATURE="$_om_sig" "$R/hyprctl" -j version >/tmp/om-version.json 2>/tmp/om-version.err; then
            _om_ready=1; break
        fi
    fi
    if ! kill -0 "$_om_pid" 2>/dev/null; then break; fi
    sleep 1; _j=$((_j + 1))
done
say "omarchy_config_ready=$_om_ready wait_s=$_j sig=${_om_sig:-none}"
if [ "$_om_ready" = "1" ]; then
    export HYPRLAND_INSTANCE_SIGNATURE="$_om_sig"
    hyprctl configerrors > /tmp/om-configerrors.txt 2>/dev/null || true
    _om_ce=$(tr '\n' ' ' < /tmp/om-configerrors.txt 2>/dev/null | head -c 400)
    say "omarchy_config_errors=${_om_ce:-none}"
    _om_wl=$(ls /tmp/run/wayland-* 2>/dev/null | head -n1 || true)
    if [ -n "$_om_wl" ]; then
        export WAYLAND_DISPLAY="${_om_wl##*/}"
        say "omarchy_wayland_socket=${_om_wl##*/}"
        fullscreen_probe omarchyfull
        dwindle_probe omarchyfull dm
        decoration_probe omarchydec
        omarchy_shell_probe
    else
        say "omarchy_wayland_socket=missing"
    fi
else
    say "omarchy_config_tail=$(tail -n 8 /tmp/hypr-omarchy.log 2>/dev/null | tr '\n' ' ' | head -c 500)"
fi
kill "$_om_pid" 2>/dev/null || true
_k=0
while [ "$_k" -lt 20 ]; do
    kill -0 "$_om_pid" 2>/dev/null || break
    sleep 0.5; _k=$((_k + 1))
done
kill -9 "$_om_pid" 2>/dev/null || true
wait "$_om_pid" 2>/dev/null || true
export HOME="$_old_home" XDG_CONFIG_HOME="$_old_xdg_cfg"
if [ -n "$_old_xdg_state" ]; then export XDG_STATE_HOME="$_old_xdg_state"; else unset XDG_STATE_HOME || true; fi
if [ -n "$_old_omarchy" ]; then export OMARCHY_PATH="$_old_omarchy"; else unset OMARCHY_PATH || true; fi
if [ -n "$_old_hypr_sig" ]; then export HYPRLAND_INSTANCE_SIGNATURE="$_old_hypr_sig"; else unset HYPRLAND_INSTANCE_SIGNATURE || true; fi
unset WAYLAND_DISPLAY || true
# Supervisor fallback-role real Hyprland verification (D79): run the real
# Pikes session-supervisor early-exit fallback path in the guest and launch
# real pinned Hyprland as the fallback compositor role via a wrapper.
rm -rf /tmp/run/hypr /tmp/run/wayland-* 2>/dev/null || true
if [ -x "$R/pikes-bin" ]; then
    sup_root=/tmp/sup-root
    proof=/tmp/sup-proof
    rm -rf "$sup_root" "$proof"
    mkdir -p "$sup_root" "$proof"
    export WAYLAND_DISPLAY=wayland-nonexistent-parent
    export WAYLAND_SOCKET=99
    export DISPLAY=:99
    export XAUTHORITY=/nonexistent/xauthority
    export HYPRLAND_INSTANCE_SIGNATURE=stale-parent-hyprland
    export PIKES_STALE_TOKEN=stale
    timeout -s TERM 150 "$R/pikes-bin" session-supervisor \
        --runtime-root "$sup_root" --freshly-authenticated-startup \
        --authority /bin/sh --authority-arg "$R/session-supervisor-fixture.sh" \
        --authority-arg authority-pre-admission-exit --authority-arg --runtime-dir --authority-arg '{runtime-dir}' \
        --fallback /bin/sh --fallback-arg "$R/guest-fallback-hyprland.sh" \
        --fallback-arg --runtime-dir --fallback-arg '{runtime-dir}' \
        --fallback-arg --proof-dir --fallback-arg "$proof" \
        --fallback-ready-file ready --fallback-start-timeout-ms 60000 \
        --probe-interval-ms 5000 --probe-timeout-ms 500 > /tmp/sup-run.log 2>&1
    sup_rc=$?
    say "fallback_supervisor_exit=$sup_rc"
    rec=""
    for r in "$sup_root"/l-*/supervisor-receipt.txt; do [ -f "$r" ] && rec="$r" && break; done
    if [ -n "$rec" ]; then
        for k in outcome admission session_begun fallback_used fallback_healthy startup_fallback_proof env_policy retirement_check cleanup_retirement; do
            v=$(awk -F= -v k="$k" '$1 == k { print $2; exit }' "$rec" 2>/dev/null || true)
            say "fallback_receipt_${k}=${v:-missing}"
        done
    else
        say "fallback_receipt=missing"
    fi
    envfile="$proof/fallback-env.txt"
    if [ -f "$envfile" ]; then
        say "fallback_env_present=yes"
        say "fallback_env_wayland_display=$(grep -c '^env:WAYLAND_DISPLAY=' "$envfile" 2>/dev/null || true)"
        say "fallback_env_wayland_socket=$(grep -c '^env:WAYLAND_SOCKET=' "$envfile" 2>/dev/null || true)"
        say "fallback_env_hyprland=$(grep -c '^env:HYPRLAND_' "$envfile" 2>/dev/null || true)"
        say "fallback_env_pikes=$(grep -c '^env:PIKES_' "$envfile" 2>/dev/null || true)"
        say "fallback_env_display=$(grep -c '^env:DISPLAY=' "$envfile" 2>/dev/null || true)"
        say "fallback_env_xauthority=$(grep -c '^env:XAUTHORITY=' "$envfile" 2>/dev/null || true)"
        say "fallback_env_forbidden_total=$(grep -cE '^env:(WAYLAND_|HYPRLAND_|PIKES_|DISPLAY=|XAUTHORITY=)' "$envfile" 2>/dev/null || true)"
        say "fallback_env_xdg_runtime_dir=$(sed -n 's/^env:XDG_RUNTIME_DIR=//p' "$envfile" | head -n1)"
        say "fallback_env_home=$(sed -n 's/^env:HOME=//p' "$envfile" | head -n1)"
    else
        say "fallback_env_present=no"
    fi
    if [ -f "$proof/fallback-precheck.txt" ]; then
        while IFS= read -r l; do say "fallback_precheck_$l"; done < "$proof/fallback-precheck.txt"
    fi
    if [ -f "$proof/fallback-result.txt" ]; then
        while IFS= read -r l; do say "fallback_result_$l"; done < "$proof/fallback-result.txt"
    else
        say "fallback_result=missing"
    fi
    if [ "$sup_rc" != "0" ]; then
        say "fallback_sup_tail=$(tail -n 20 /tmp/sup-run.log 2>/dev/null | tr '\n' ' ' | head -c 600)"
        for lg in "$sup_root"/l-*/fallback-1.log; do
            [ -f "$lg" ] && say "fallback_child_log=$(tail -n 20 "$lg" 2>/dev/null | tr '\n' ' ' | head -c 600)"
        done
    fi
    unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY XAUTHORITY HYPRLAND_INSTANCE_SIGNATURE PIKES_STALE_TOKEN
else
    say "fallback_supervisor=not_staged"
fi
kill "$seatd_pid" 2>/dev/null || true
say "done"
exit 0
GUEST_EOF
    chmod 755 "$_rt/pikes"
    # Stage a fallback dynamic loader expected by the immutable init.
    [ -f "$_rt/lib/ld-linux-x86-64.so.2" ] || cp -L /lib64/ld-linux-x86-64.so.2 "$_rt/lib/" 2>/dev/null || true
    {
        printf 'binary_sha256=%s\n' "$(sha256sum "$_rt/pikes" | awk '{print $1}')"
        printf 'runtime_entries=%s\n' "$(find "$_rt" -type f | wc -l)"
        printf 'runtime_bytes=%s\n' "$(du -sb "$_rt" 2>/dev/null | awk '{print $1}')"
        printf 'libs=%s\n' "$(find "$_rt/lib" -type f | wc -l)"
        printf 'hyprland_binary_sha256=%s\n' "$_hgot"
        printf 'guest_kernel_release=%s\n' "$(guest_lock_get kernel_release)"
        printf 'guest_kernel_image_sha256=%s\n' "$(guest_lock_get kernel_image_sha256)"
        printf 'guest_initramfs_sha256=%s\n' "$(guest_lock_get initramfs_sha256)"
        printf 'guest_kernel_config_sha256=%s\n' "$(guest_lock_get kernel_config_sha256)"
        printf 'compat_image_tag=%s\n' "$(compat_lock_get compat_image_tag)"
        printf 'compat_image_id=%s\n' "$(compat_lock_get compat_image_id)"
    } > "$_gf/runtime-manifest.txt"

    _serial="$_gf/serial.log"
    rm -f "$_serial"
    set +e
    timeout -k 3 -s TERM "$PIKES_GUEST_COMPAT_TIMEOUT" qemu-system-x86_64 \
        -accel tcg -machine pc -cpu qemu64 -smp "$PIKES_GUEST_CPUS" \
        -m "$PIKES_GUEST_COMPAT_MEMORY" \
        -nodefaults -no-user-config -display none -monitor none \
        -serial "file:$_serial" -no-reboot \
        -kernel "$GUEST/vmlinuz" -initrd "$GUEST/initramfs.cpio.zst" \
        -append "console=ttyS0 quiet loglevel=3 rdinit=/init panic=1" \
        -device virtio-gpu-pci,xres=320,yres=240 \
        -virtfs "local,path=$_rt,mount_tag=runtime,security_model=none,readonly=on" \
        -net none
    _qemu_rc=$?
    set -e
    grep -a '^PIKES-COMPAT:' "$_serial" 2>/dev/null | tr -d '\r' > "$_gf/receipt.txt" || true
    _rv() { grep -a "^PIKES-COMPAT: $1=" "$_gf/receipt.txt" 2>/dev/null | tail -n1 | sed 's/^[^=]*=//'; }
    if grep -q '^PIKES-COMPAT: result=RAN$' "$_gf/receipt.txt" 2>/dev/null; then
        _obs="$OUT/reference-observation.txt"
        _ws="$(_rv hyprctl_workspaces_count)"; [ -n "$_ws" ] || _ws=unknown
        _act="$(_rv hyprctl_active_workspace)"; [ -n "$_act" ] || _act=unknown
        _cc="$(_rv hyprctl_clients)"; [ -n "$_cc" ] || _cc=unknown
        _fm="$(_rv foot_mapped)"; [ -n "$_fm" ] || _fm=unknown
        _socks="$(_rv hypr_sockets)"
        _ipc="unknown"
        case "$_socks" in *".socket.sock"*) _ipc="hyprland-socket1" ;; esac
        case "$_socks" in *".socket2.sock"*) _ipc="${_ipc}+socket2" ;; esac
        if [ "$_ipc" != "unknown" ]; then _ipcsurf="verified:available:$_ipc"; else _ipcsurf="unknown"; fi
        if grep -q '^PIKES-COMPAT: hyprctl_configerrors=' "$_gf/receipt.txt" 2>/dev/null; then
            _ce="$(printf '%s' "$(_rv hyprctl_configerrors)" | tr -d '[:space:]')"
            if [ -z "$_ce" ]; then _cfg="verified:accepted:hyprland-lua-minimal-no-configerrors"; else _cfg="verified:rejected:configerrors_present"; fi
        else
            _cfg="unknown"
        fi
        _hyprctl_ev="unknown"
        [ -n "$(_rv hyprctl_version)" ] && _hyprctl_ev="verified:query_works:hyprland-hyprctl"
        {
            printf 'schema=compat-observation/2\n'
            printf 'role=reference\n'
            printf 'observation=real_pinned_hyprland_guest\n'
            sed -n "s/^PIKES-COMPAT: global interface: '\([^']*\)', *version: *\([0-9]*\),.*/protocol.\1=\2/p" "$_gf/receipt.txt"
            printf 'workspace.count=%s\n' "$_ws"
            printf 'workspace.active=%s\n' "$_act"
            printf 'client.count=%s\n' "$_cc"
            printf 'client.foot.mapped=%s\n' "$_fm"
            printf 'config.accepted=%s\n' "$_cfg"
            printf 'layer.waybar.mapped=unknown\n'
            printf 'ipc.surface=%s\n' "$_ipcsurf"
            printf 'ipc.hyprctl=%s\n' "$_hyprctl_ev"
            printf 'behavior.clipboard.transfer=unknown\n'
            printf 'behavior.subsurface.composition=unknown\n'
            printf 'behavior.global_shortcuts.workflow=unknown\n'
            printf 'behavior.focus_grab.interaction=unknown\n'
            printf 'behavior.night_light.color_adjust=unknown\n'
            printf 'behavior.layer_shell.stock_shell=unknown\n'
            printf 'recovery.worker_restart=not_applicable_no_worker_architecture\n'
        } > "$_obs"
        # D247: real unmodified Quickshell/Omarchy shell desktop workflow
        # evidence. Kept separate from the pre-existing reference observation
        # so the established guest compatibility contract is unchanged; the
        # new observation uses only manifest-classified keys.
        _ds_staged="$(_rv omarchy_shell_staged)"; [ -n "$_ds_staged" ] || _ds_staged=no
        _ds_layers="$(_rv omarchy_shell_layers)"; [ -n "$_ds_layers" ] || _ds_layers=no
        _ds_alive="$(_rv omarchy_shell_alive)"; [ -n "$_ds_alive" ] || _ds_alive=no
        _ds_foot="$(_rv omarchy_shell_foot_mapped)"; [ -n "$_ds_foot" ] || _ds_foot=no
        _ds_wsb="$(_rv omarchy_shell_workspace_before)"; [ -n "$_ds_wsb" ] || _ds_wsb=unknown
        _ds_wsa="$(_rv omarchy_shell_workspace_after)"; [ -n "$_ds_wsa" ] || _ds_wsa=unknown
        _ds_wsc="$(_rv omarchy_shell_workspace_count)"; [ -n "$_ds_wsc" ] || _ds_wsc=unknown
        _ds_cc="$(_rv omarchy_shell_client_count)"; [ -n "$_ds_cc" ] || _ds_cc=unknown
        _ds_ns="$(_rv omarchy_shell_layer_namespaces)"
        _ds_ver="$(_rv omarchy_shell_version)"
        _ds_pid="$(_rv omarchy_shell_pid)"
        _ds_ping="$(_rv omarchy_shell_ipc_ping)"
        _ds_stopped="$(_rv omarchy_shell_stopped)"
        _ds_gb_rc="$(_rv omarchy_shell_grim_before_exit)"; [ -n "$_ds_gb_rc" ] || _ds_gb_rc=unknown
        _ds_gb_size="$(_rv omarchy_shell_grim_before_size)"; [ -n "$_ds_gb_size" ] || _ds_gb_size=unknown
        _ds_ga_rc="$(_rv omarchy_shell_grim_after_exit)"; [ -n "$_ds_ga_rc" ] || _ds_ga_rc=unknown
        _ds_ga_size="$(_rv omarchy_shell_grim_after_size)"; [ -n "$_ds_ga_size" ] || _ds_ga_size=unknown
        _ds_theme_state="$(_rv omarchy_theme_state)"; [ -n "$_ds_theme_state" ] || _ds_theme_state=unknown
        _ds_theme_sha="$(_rv omarchy_theme_colors_sha256)"; [ -n "$_ds_theme_sha" ] || _ds_theme_sha=unknown
        _ds_theme_assets="$(_rv omarchy_theme_assets_present)"; [ -n "$_ds_theme_assets" ] || _ds_theme_assets=unknown
        _ds_theme_failed="$(_rv omarchy_theme_name_failed)"; [ -n "$_ds_theme_failed" ] || _ds_theme_failed=unknown
        _ds_menu_open="$(_rv omarchy_menu_open_layer)"; _ds_menu_open="${_ds_menu_open%% *}"; [ -n "$_ds_menu_open" ] || _ds_menu_open=no
        _ds_menu_changed="$(_rv omarchy_menu_open_changed)"; [ -n "$_ds_menu_changed" ] || _ds_menu_changed=unknown
        _ds_menu_gone="$(_rv omarchy_menu_hide_layer_gone)"; _ds_menu_gone="${_ds_menu_gone%% *}"; [ -n "$_ds_menu_gone" ] || _ds_menu_gone=no
        _ds_menu_restored="$(_rv omarchy_menu_hide_restored)"; [ -n "$_ds_menu_restored" ] || _ds_menu_restored=unknown
        _ds_clip_rt="$(_rv omarchy_clipboard_roundtrip)"; _ds_clip_rt="${_ds_clip_rt%% *}"; [ -n "$_ds_clip_rt" ] || _ds_clip_rt=unknown
        _ds_pix_ws2_bg="$(_rv omarchy_pixels_ws2_theme_bg)"; [ -n "$_ds_pix_ws2_bg" ] || _ds_pix_ws2_bg=unknown
        _ds_pix_ws2_defbg="$(_rv omarchy_pixels_ws2_default_bg)"; [ -n "$_ds_pix_ws2_defbg" ] || _ds_pix_ws2_defbg=unknown
        _ds_pix_menu_bg="$(_rv omarchy_pixels_menu_open_theme_bg)"; [ -n "$_ds_pix_menu_bg" ] || _ds_pix_menu_bg=unknown
        _ds_pix_menu_defbg="$(_rv omarchy_pixels_menu_open_default_bg)"; [ -n "$_ds_pix_menu_defbg" ] || _ds_pix_menu_defbg=unknown
        _ds_pix_menu_fg="$(_rv omarchy_pixels_menu_open_theme_fg)"; [ -n "$_ds_pix_menu_fg" ] || _ds_pix_menu_fg=unknown
        _ds_pix_menu_accent="$(_rv omarchy_pixels_menu_open_theme_accent)"; [ -n "$_ds_pix_menu_accent" ] || _ds_pix_menu_accent=unknown
        _ds_clip_history="$(_rv omarchy_clipboard_history_file)"; [ -n "$_ds_clip_history" ] || _ds_clip_history=unknown
        _ds_clip_setpriv="$(_rv omarchy_clipboard_helper_setpriv)"; [ -n "$_ds_clip_setpriv" ] || _ds_clip_setpriv=unknown
        _ds_clip_perl="$(_rv omarchy_clipboard_helper_perl)"; [ -n "$_ds_clip_perl" ] || _ds_clip_perl=unknown
        _ds_clip_jq="$(_rv omarchy_clipboard_helper_jq)"; [ -n "$_ds_clip_jq" ] || _ds_clip_jq=unknown
        _ds_clip_histcap="$(_rv omarchy_clipboard_stock_history_captured)"; _ds_clip_histcap="${_ds_clip_histcap%% *}"; [ -n "$_ds_clip_histcap" ] || _ds_clip_histcap=unknown
        _ds_clip_cap_direct="$(_rv omarchy_clipboard_capture_direct)"; [ -n "$_ds_clip_cap_direct" ] || _ds_clip_cap_direct=unknown
        _ds_clip_perl_probe="$(_rv omarchy_clipboard_perl_probe)"; [ -n "$_ds_clip_perl_probe" ] || _ds_clip_perl_probe=unknown
        _ds_clip_jq_ver="$(_rv omarchy_clipboard_jq_version)"; [ -n "$_ds_clip_jq_ver" ] || _ds_clip_jq_ver=unknown
        _ds_clip_setpriv_ver="$(_rv omarchy_clipboard_setpriv_version)"; [ -n "$_ds_clip_setpriv_ver" ] || _ds_clip_setpriv_ver=unknown
        _ds_clip_qs_err="$(_rv omarchy_clipboard_qs_capture_errors)"; [ -n "$_ds_clip_qs_err" ] || _ds_clip_qs_err=unknown
        _ds_sc_entries="$(_rv omarchy_shortcuts_file_entries)"; [ -n "$_ds_sc_entries" ] || _ds_sc_entries=unknown
        _ds_sc_sha="$(_rv omarchy_shortcuts_file_sha256)"; [ -n "$_ds_sc_sha" ] || _ds_sc_sha=unknown
        _ds_sc_binds="$(_rv omarchy_shortcuts_hypr_binds)"; [ -n "$_ds_sc_binds" ] || _ds_sc_binds=unknown
        _ds_sc_gbinds="$(_rv omarchy_shortcuts_hypr_global_binds)"; [ -n "$_ds_sc_gbinds" ] || _ds_sc_gbinds=unknown
        _ds_sc_disp="$(_rv omarchy_shortcut_dispatch)"; [ -n "$_ds_sc_disp" ] || _ds_sc_disp=unknown
        _ds_sc_menu="$(_rv omarchy_shortcut_menu_open)"; _ds_sc_menu="${_ds_sc_menu%% *}"; [ -n "$_ds_sc_menu" ] || _ds_sc_menu=no
        _ds_sc_changed="$(_rv omarchy_shortcut_menu_changed)"; [ -n "$_ds_sc_changed" ] || _ds_sc_changed=unknown
        _ds_sc_gone="$(_rv omarchy_shortcut_hide_layer_gone)"; _ds_sc_gone="${_ds_sc_gone%% *}"; [ -n "$_ds_sc_gone" ] || _ds_sc_gone=no
        _ds_sc_alive="$(_rv omarchy_shortcut_shell_alive)"; [ -n "$_ds_sc_alive" ] || _ds_sc_alive=no
        _ds_sc_alive_before="$(_rv omarchy_shortcut_shell_alive_before)"; [ -n "$_ds_sc_alive_before" ] || _ds_sc_alive_before=unknown
        _ds_sc_alive_open="$(_rv omarchy_shortcut_shell_alive_open)"; [ -n "$_ds_sc_alive_open" ] || _ds_sc_alive_open=unknown
        _ds_sc_hide_disp="$(_rv omarchy_shortcut_hide_dispatch)"; [ -n "$_ds_sc_hide_disp" ] || _ds_sc_hide_disp=unknown
        _ds_launch_file="$(_rv omarchy_launch_shell_file)"; [ -n "$_ds_launch_file" ] || _ds_launch_file=unknown
        _ds_launch_scat="$(_rv omarchy_launch_shell_prereq_systemd_cat)"; [ -n "$_ds_launch_scat" ] || _ds_launch_scat=unknown
        _ds_launch_srt="$(_rv omarchy_launch_shell_prereq_systemd_runtime)"; [ -n "$_ds_launch_srt" ] || _ds_launch_srt=unknown
        _ds_launch_uwsm="$(_rv omarchy_launch_shell_prereq_uwsm)"; [ -n "$_ds_launch_uwsm" ] || _ds_launch_uwsm=unknown
        _ds_launch_dbus="$(_rv omarchy_launch_shell_prereq_dbus)"; [ -n "$_ds_launch_dbus" ] || _ds_launch_dbus=unknown
        _ds_launch_used="$(_rv omarchy_launch_shell_used)"; [ -n "$_ds_launch_used" ] || _ds_launch_used=unknown
        _ds_clip_obs=unknown
        if [ "$_ds_clip_rt" = "yes" ] && [ "$_ds_clip_histcap" = "yes" ]; then
            _ds_clip_obs="verified:transfer_works:wl-copy-wl-paste-and-stock-history"
        elif [ "$_ds_clip_rt" = "yes" ]; then
            _ds_clip_obs="verified:transfer_works:wl-copy-wl-paste-roundtrip"
        fi
        _ds_sc_obs=unknown
        if [ "$_ds_sc_menu" = "yes" ] && [ "$_ds_sc_changed" = "yes" ] && [ "$_ds_sc_alive" = "yes" ]; then
            _ds_sc_obs="verified:shortcut_executes:hyprland-global-dispatcher-stock-shell-menu"
        fi
        _om_ready="$(_rv omarchy_config_ready)"
        _om_ready="${_om_ready%% *}"
        _om_ce="$(_rv omarchy_config_errors)"
        _om_ce="$(printf '%s' "$_om_ce" | tr -d '[:space:]')"
        _ds_cfg="unknown"
        if [ "$_om_ready" = "1" ] && { [ -z "$_om_ce" ] || [ "$_om_ce" = "none" ]; }; then
            _ds_cfg="verified:accepted:hyprland-omarchy-config-no-configerrors"
        fi
        _ds_shell="unknown"
        if [ "$_ds_staged" = "yes" ] && [ "$_ds_layers" = "yes" ]; then
            _has_bar=no; _has_bg=no
            case ",$_ds_ns," in *,omarchy-bar,*) _has_bar=yes ;; esac
            case ",$_ds_ns," in *,omarchy-background,*) _has_bg=yes ;; esac
            if [ "$_has_bar" = "yes" ] && [ "$_has_bg" = "yes" ] && [ "$_ds_alive" = "yes" ]; then
                _ds_shell="verified:displayed:guest-stock-omarchy-quickshell"
            else
                _ds_shell="unverified:guest_shell_not_displayed"
            fi
        elif [ "$_ds_staged" = "yes" ]; then
            _ds_shell="unverified:guest_shell_not_displayed"
        fi
        {
            printf 'schema=compat-observation/2\n'
            printf 'role=reference\n'
            printf 'observation=real_pinned_omarchy_shell_guest_desktop\n'
            sed -n "s/^PIKES-COMPAT: global interface: '\([^']*\)', *version: *\([0-9]*\),.*/protocol.\1=\2/p" "$_gf/receipt.txt"
            printf 'workspace.count=%s\n' "$(printf '%s' "$_ds_wsc" | grep -Eq '^[0-9]+$' && printf '%s' "$_ds_wsc" || printf unknown)"
            printf 'workspace.active=%s\n' "$(printf '%s' "$_ds_wsa" | grep -Eq '^[0-9]+$' && printf '%s' "$_ds_wsa" || printf unknown)"
            printf 'client.count=%s\n' "$(printf '%s' "$_ds_cc" | grep -Eq '^[0-9]+$' && printf '%s' "$_ds_cc" || printf unknown)"
            printf 'client.foot.mapped=%s\n' "$_ds_foot"
            printf 'config.accepted=%s\n' "$_ds_cfg"
            printf 'layer.waybar.mapped=unknown\n'
            printf 'ipc.surface=%s\n' "$_ipcsurf"
            printf 'ipc.hyprctl=%s\n' "$_hyprctl_ev"
            printf 'behavior.clipboard.transfer=%s\n' "$_ds_clip_obs"
            printf 'behavior.subsurface.composition=unknown\n'
            printf 'behavior.global_shortcuts.workflow=%s\n' "$_ds_sc_obs"
            printf 'behavior.focus_grab.interaction=unknown\n'
            printf 'behavior.night_light.color_adjust=unknown\n'
            printf 'behavior.layer_shell.stock_shell=%s\n' "$_ds_shell"
            printf 'recovery.worker_restart=not_applicable_no_worker_architecture\n'
        } > "$_gf/desktop-observation.txt"
        grep -aE '^PIKES-COMPAT: (omarchy_shell_|omarchy_config_|omarchy_theme_|omarchy_pixels_|omarchy_menu_|omarchy_clipboard_|omarchy_shortcuts_|omarchy_shortcut_|omarchy_launch_shell_|omarchy_wayland_socket=|hyprland_version=|hyprland_binary_sha256=|global interface:)' "$_gf/receipt.txt" > "$_gf/desktop-evidence.txt" 2>/dev/null || true
        _hver="$(_rv hyprland_version)"
        _hsha="$(_rv hyprland_binary_sha256)"
        _fmp="$(_rv foot_mapped)"
        _grt="$(_rv grim_exit)"
        _gsize="$(_rv grim_size)"
        _gmagic="$(_rv grim_magic)"
        _gihdr="$(_rv grim_ihdr)"
        _fb_sup="$(_rv fallback_supervisor_exit)"
        _fb_outcome="$(_rv fallback_receipt_outcome)"
        _fb_used="$(_rv fallback_receipt_fallback_used)"
        _fb_proof="$(_rv fallback_receipt_startup_fallback_proof)"
        _fb_env_policy="$(_rv fallback_receipt_env_policy)"
        _fb_cleanup="$(_rv fallback_receipt_cleanup_retirement)"
        _fb_ret="$(_rv fallback_receipt_retirement_check)"
        _fb_env_present="$(_rv fallback_env_present)"
        _fb_wd="$(_rv fallback_env_wayland_display)"
        _fb_ws="$(_rv fallback_env_wayland_socket)"
        _fb_hypr="$(_rv fallback_env_hyprland)"
        _fb_pikes="$(_rv fallback_env_pikes)"
        _fb_disp="$(_rv fallback_env_display)"
        _fb_xauth="$(_rv fallback_env_xauthority)"
        _fb_forbidden="$(_rv fallback_env_forbidden_total)"
        _fb_xdg="$(_rv fallback_env_xdg_runtime_dir)"
        _fb_home="$(_rv fallback_env_home)"
        _fb_ready="$(_rv fallback_result_ready)"
        _fb_sock="$(_rv fallback_result_wayland_socket)"
        _fb_ctl="$(_rv fallback_result_hyprctl)"
        _fb_foot="$(_rv fallback_result_foot_mapped)"
        _fb_grim="$(_rv fallback_result_grim_exit)"
        _fb_pre="$(_rv fallback_precheck_forbidden_env)"
        _fb_res_forb="$(_rv fallback_result_forbidden_env)"
        _fb_ok=yes
        for _chk in "_fb_sup:0" "_fb_outcome:fallback_exited_clean" "_fb_used:1" "_fb_proof:pre_admission_unreleased" "_fb_env_policy:production" "_fb_cleanup:proven" "_fb_ret:proven" "_fb_env_present:yes" "_fb_wd:0" "_fb_ws:0" "_fb_hypr:0" "_fb_pikes:0" "_fb_disp:0" "_fb_xauth:0" "_fb_forbidden:0" "_fb_ready:yes" "_fb_ctl:ok" "_fb_foot:yes" "_fb_pre:no" "_fb_res_forb:no" "_fb_xdg:/tmp/run" "_fb_home:/tmp/home" "_fb_grim:0"; do
            _var="${_chk%%:*}"; _want="${_chk#*:}"
            eval "_got=\${$_var:-}"
            [ "$_got" = "$_want" ] || _fb_ok=no
        done
        case "${_fb_sock:-}" in wayland-*) ;; *) _fb_ok=no ;; esac
        {
            printf 'result=RAN\n'
            printf 'qemu_exit=%s\nobservation=%s\n' "$_qemu_rc" "$_obs"
            printf 'desktop_observation=%s/desktop-observation.txt\n' "$_gf"
            printf 'desktop_shell_staged=%s\n' "$_ds_staged"
            printf 'desktop_shell_displayed=%s\n' "$([ "$_ds_shell" = "verified:displayed:guest-stock-omarchy-quickshell" ] && echo yes || echo no)"
            printf 'desktop_shell_quickshell_version=%s\n' "${_ds_ver:-unknown}"
            printf 'desktop_shell_pid=%s\n' "${_ds_pid:-unknown}"
            printf 'desktop_shell_ipc_ping=%s\n' "${_ds_ping:-unknown}"
            printf 'desktop_shell_layers=%s\n' "$_ds_layers"
            printf 'desktop_shell_layer_namespaces=%s\n' "${_ds_ns:-none}"
            printf 'desktop_shell_foot_mapped=%s\n' "$_ds_foot"
            printf 'desktop_shell_workspace_before=%s\n' "$_ds_wsb"
            printf 'desktop_shell_workspace_after=%s\n' "$_ds_wsa"
            printf 'desktop_shell_workspace_count=%s\n' "$_ds_wsc"
            printf 'desktop_shell_client_count=%s\n' "$_ds_cc"
            printf 'desktop_shell_grim_before_exit=%s\n' "$_ds_gb_rc"
            printf 'desktop_shell_grim_before_size=%s\n' "$_ds_gb_size"
            printf 'desktop_shell_grim_after_exit=%s\n' "$_ds_ga_rc"
            printf 'desktop_shell_grim_after_size=%s\n' "$_ds_ga_size"
            printf 'desktop_shell_stopped=%s\n' "${_ds_stopped:-unknown}"
            printf 'desktop_theme_state=%s\n' "$_ds_theme_state"
            printf 'desktop_theme_name=tokyo-night\n'
            printf 'desktop_theme_colors_sha256=%s\n' "$_ds_theme_sha"
            printf 'desktop_theme_assets_present=%s\n' "$_ds_theme_assets"
            printf 'desktop_theme_name_failed=%s\n' "$_ds_theme_failed"
            printf 'desktop_menu_open_layer=%s\n' "$_ds_menu_open"
            printf 'desktop_menu_open_changed=%s\n' "$_ds_menu_changed"
            printf 'desktop_menu_hide_layer_gone=%s\n' "$_ds_menu_gone"
            printf 'desktop_menu_hide_restored=%s\n' "$_ds_menu_restored"
            printf 'desktop_clipboard_roundtrip=%s\n' "$_ds_clip_rt"
            printf 'desktop_clipboard_stock_history_file=%s\n' "$_ds_clip_history"
            printf 'desktop_clipboard_stock_history_captured=%s\n' "$_ds_clip_histcap"
            printf 'desktop_clipboard_capture_direct=%s\n' "$_ds_clip_cap_direct"
            printf 'desktop_clipboard_perl_probe=%s\n' "$_ds_clip_perl_probe"
            printf 'desktop_clipboard_jq_version=%s\n' "$_ds_clip_jq_ver"
            printf 'desktop_clipboard_setpriv_version=%s\n' "$_ds_clip_setpriv_ver"
            printf 'desktop_clipboard_qs_capture_errors=%s\n' "$_ds_clip_qs_err"
            printf 'desktop_clipboard_helper_setpriv=%s\n' "$_ds_clip_setpriv"
            printf 'desktop_clipboard_helper_perl=%s\n' "$_ds_clip_perl"
            printf 'desktop_clipboard_helper_jq=%s\n' "$_ds_clip_jq"
            printf 'desktop_shortcuts_file_entries=%s\n' "$_ds_sc_entries"
            printf 'desktop_shortcuts_file_sha256=%s\n' "$_ds_sc_sha"
            printf 'desktop_shortcuts_hypr_binds=%s\n' "$_ds_sc_binds"
            printf 'desktop_shortcuts_hypr_global_binds=%s\n' "$_ds_sc_gbinds"
            printf 'desktop_shortcut_dispatch=%s\n' "$_ds_sc_disp"
            printf 'desktop_shortcut_menu_open=%s\n' "$_ds_sc_menu"
            printf 'desktop_shortcut_menu_changed=%s\n' "$_ds_sc_changed"
            printf 'desktop_shortcut_hide_dispatch=%s\n' "$_ds_sc_hide_disp"
            printf 'desktop_shortcut_hide_layer_gone=%s\n' "$_ds_sc_gone"
            printf 'desktop_shortcut_shell_alive_before=%s\n' "$_ds_sc_alive_before"
            printf 'desktop_shortcut_shell_alive_open=%s\n' "$_ds_sc_alive_open"
            printf 'desktop_shortcut_shell_alive=%s\n' "$_ds_sc_alive"
            printf 'desktop_launch_shell_file=%s\n' "$_ds_launch_file"
            printf 'desktop_launch_shell_systemd_cat=%s\n' "$_ds_launch_scat"
            printf 'desktop_launch_shell_systemd_runtime=%s\n' "$_ds_launch_srt"
            printf 'desktop_launch_shell_uwsm=%s\n' "$_ds_launch_uwsm"
            printf 'desktop_launch_shell_dbus=%s\n' "$_ds_launch_dbus"
            printf 'desktop_launch_shell_used=%s\n' "$_ds_launch_used"
            printf 'desktop_pixels_ws2_theme_bg=%s\n' "$_ds_pix_ws2_bg"
            printf 'desktop_pixels_ws2_default_bg=%s\n' "$_ds_pix_ws2_defbg"
            printf 'desktop_pixels_menu_open_theme_bg=%s\n' "$_ds_pix_menu_bg"
            printf 'desktop_pixels_menu_open_default_bg=%s\n' "$_ds_pix_menu_defbg"
            printf 'desktop_pixels_menu_open_theme_fg=%s\n' "$_ds_pix_menu_fg"
            printf 'desktop_pixels_menu_open_theme_accent=%s\n' "$_ds_pix_menu_accent"
            printf 'hyprland_version=%s\n' "${_hver:-unknown}"
            printf 'hyprland_binary_sha256=%s\n' "${_hsha:-unknown}"
            printf 'guest_kernel_release=%s\n' "$(guest_lock_get kernel_release)"
            printf 'guest_kernel_image_sha256=%s\n' "$(guest_lock_get kernel_image_sha256)"
            printf 'guest_initramfs_sha256=%s\n' "$(guest_lock_get initramfs_sha256)"
            printf 'client_foot_mapped=%s\n' "${_fmp:-unknown}"
            printf 'grim_exit=%s\n' "${_grt:-unknown}"
            printf 'grim_size=%s\n' "${_gsize:-unknown}"
            printf 'grim_magic=%s\n' "${_gmagic:-unknown}"
            printf 'grim_ihdr=%s\n' "${_gihdr:-unknown}"
            printf 'fallback_hyprland_env_verified=%s\n' "$_fb_ok"
            printf 'fallback_supervisor_exit=%s\n' "${_fb_sup:-unknown}"
            printf 'fallback_receipt_outcome=%s\n' "${_fb_outcome:-unknown}"
            printf 'fallback_receipt_fallback_used=%s\n' "${_fb_used:-unknown}"
            printf 'fallback_receipt_startup_fallback_proof=%s\n' "${_fb_proof:-unknown}"
            printf 'fallback_receipt_env_policy=%s\n' "${_fb_env_policy:-unknown}"
            printf 'fallback_receipt_retirement_check=%s\n' "${_fb_ret:-unknown}"
            printf 'fallback_receipt_cleanup_retirement=%s\n' "${_fb_cleanup:-unknown}"
            printf 'fallback_env_forbidden_total=%s\n' "${_fb_forbidden:-unknown}"
            printf 'fallback_env_xdg_runtime_dir=%s\n' "${_fb_xdg:-unknown}"
            printf 'fallback_env_wayland_display_count=%s\n' "${_fb_wd:-unknown}"
            printf 'fallback_env_wayland_socket_count=%s\n' "${_fb_ws:-unknown}"
            printf 'fallback_env_hyprland_count=%s\n' "${_fb_hypr:-unknown}"
            printf 'fallback_env_pikes_count=%s\n' "${_fb_pikes:-unknown}"
            printf 'fallback_result_ready=%s\n' "${_fb_ready:-unknown}"
            printf 'fallback_result_wayland_socket=%s\n' "${_fb_sock:-unknown}"
            printf 'fallback_result_hyprctl=%s\n' "${_fb_ctl:-unknown}"
            printf 'fallback_result_foot_mapped=%s\n' "${_fb_foot:-unknown}"
            printf 'fallback_result_grim_exit=%s\n' "${_fb_grim:-unknown}"
        } > "$_gf/result.txt"
        receipt "mode=guest result=RAN qemu_exit=$_qemu_rc observation=$_obs fallback_hyprland_env_verified=$_fb_ok"
        grep -aE '^PIKES-COMPAT: (drm_node=card[0-9]|render_node=|seatd=|drm_selected=|hyprland_version=|hyprland_binary_sha256=|hyprland_sig=|wayland_socket=|hyprctl_clients=|foot_mapped=|foot_pid=|grim_exit=|grim_size=|grim_magic=|grim_ihdr=|fallback_result_|fallback_env_|fallback_supervisor_exit=|fallback_receipt_|result=)' "$_gf/receipt.txt" 2>/dev/null | head -n 70 || true
        [ "$_fb_ok" = "yes" ] && return 0
        receipt "mode=guest result=FAIL reason=fallback_hyprland_env_verification_failed fallback_ok=$_fb_ok"
        return 1
    fi
    if [ "$_qemu_rc" = "124" ]; then
        printf 'result=BLOCKED\nreason=guest_timeout_%ss\nqemu_exit=124\n' "$PIKES_GUEST_COMPAT_TIMEOUT" > "$_gf/result.txt"
        receipt "mode=guest result=BLOCKED reason=guest_timeout qemu_exit=124"
        return 10
    fi
    printf 'result=BLOCKED\nreason=guest_exited_without_ready_hyprland\nqemu_exit=%s\n' "$_qemu_rc" > "$_gf/result.txt"
    receipt "mode=guest result=BLOCKED reason=guest_exited_without_ready_hyprland qemu_exit=$_qemu_rc"
    return 10
}

# ---------------------------------------------------------------------------
# Pikes observation (real current session authority, bounded, offline).
# ---------------------------------------------------------------------------
run_pikes() {
    _pf="$OUT/pikes"
    mkdir -p "$_pf/home" "$_pf/run" "$_pf/tmp"
    chmod 700 "$_pf/home" "$_pf/run" "$_pf/tmp" || true
    if ! cargo build --locked --offline --features lab-hooks -j "$CARGO_BUILD_JOBS" \
            --bin pikes --bin pikes-compat-lua --bin pikes-compat-hypr --example wmprobe > "$_pf/build.log" 2>&1; then
        printf 'result=FAIL reason=cargo_build_failed\n' > "$_pf/result.txt"
        receipt "mode=pikes result=FAIL reason=cargo_build_failed"
        return 1
    fi
    _target="${CARGO_TARGET_DIR:-/lab/target}"
    BIN="$_target/debug/pikes"
    ADAPTER_BIN="$_target/debug/pikes-compat-lua"
    HYPR_BIN="$_target/debug/pikes-compat-hypr"
    WMPROBE_BIN="$_target/debug/examples/wmprobe"
    LUA_BIN="$(command -v lua 2>/dev/null || command -v lua5.5 2>/dev/null || true)"
    [ -x "$BIN" ] || { printf 'result=FAIL reason=binary_missing\n' > "$_pf/result.txt"; return 1; }
    export HOME="$_pf/home" XDG_RUNTIME_DIR="$_pf/run" XDG_CACHE_HOME="$_pf/home/.cache" TMPDIR="$_pf/tmp"
    PIKES_PID=""
    FOOT_PID=""
    WB_PID=""
    cleanup_pikes() {
        [ -n "$FOOT_PID" ] && kill "$FOOT_PID" 2>/dev/null || true
        [ -n "$WB_PID" ] && kill "$WB_PID" 2>/dev/null || true
        if [ -n "$PIKES_PID" ] && kill -0 "$PIKES_PID" 2>/dev/null; then
            "$BIN" ctl --runtime-dir "$_pf/run" quit >/dev/null 2>&1 || true
            sleep 0.5
            kill "$PIKES_PID" 2>/dev/null || true
        fi
    }
    "$BIN" session --runtime-dir "$_pf/run" --presenter software --wm > "$_pf/session.log" 2>&1 &
    PIKES_PID=$!
    i=0
    while [ "$i" -lt 80 ]; do
        if [ -S "$_pf/run/wayland-0" ] && [ -S "$_pf/run/ctl.sock" ]; then break; fi
        if ! kill -0 "$PIKES_PID" 2>/dev/null; then break; fi
        sleep 0.25
        i=$((i + 1))
    done
    if [ ! -S "$_pf/run/wayland-0" ] || [ ! -S "$_pf/run/ctl.sock" ]; then
        cleanup_pikes
        printf 'result=FAIL reason=session_not_ready\n' > "$_pf/result.txt"
        receipt "mode=pikes result=FAIL reason=session_not_ready"
        return 1
    fi
    export WAYLAND_DISPLAY=wayland-0
    foot --app-id=compat-foot --title=compat-foot -e /bin/sh -c 'sleep 20' > "$_pf/foot.log" 2>&1 &
    FOOT_PID=$!
    _i=0
    while [ "$_i" -lt 20 ]; do
        "$BIN" omarchy-adapter --runtime-dir "$_pf/run" --once > "$_pf/adapter-once.txt" 2>&1 || true
        if grep -q '"appId":"compat-foot"' "$_pf/adapter-once.txt" 2>/dev/null; then break; fi
        kill -0 "$FOOT_PID" 2>/dev/null || break
        sleep 0.25
        _i=$((_i + 1))
    done
    "$BIN" ctl --runtime-dir "$_pf/run" status > "$_pf/status.txt" 2>&1 || true
    if command -v wayland-info >/dev/null 2>&1; then
        timeout 8 wayland-info > "$_pf/wayland-info.txt" 2> "$_pf/wayland-info.err" || true
    fi
    for _m in observe client server unset; do
        timeout 2 "$WMPROBE_BIN" "compat-pikes-dec-${_m}" "$_m" > "$_pf/dec-${_m}.log" 2>&1 || true
        _dlog=$(tr '\n' '|' < "$_pf/dec-${_m}.log" 2>/dev/null | head -c 400)
        receipt "pikes_decoration_${_m}=${_dlog:-none}"
    done
    cleanup_pikes
    # Configured dwindle/gaps/border differential probe against the real pinned
    # Omarchy config through the external Lua adapter (headless software WM).
    _dwfile="$OUT/pikes-dwindle.txt"
    : > "$_dwfile"
    dwindle_say() {
        receipt "$*"
        printf 'PIKES-COMPAT: %s\n' "$*" >> "$_dwfile"
    }
    dwindle_pikes_probe() {
        _sz="$1"; _tag="$2"; _mode="$3"
        _dir="$_pf/dw-$_tag"
        rm -rf "$_dir"
        mkdir -p "$_dir/home/.config/hypr" "$_dir/home/.local/state" "$_dir/home/.local/share" \
            "$_dir/home/.cache" "$_dir/home/bin" "$_dir/run" "$_dir/tmp"
        chmod 700 "$_dir/home" "$_dir/run" "$_dir/tmp" || true
        if [ "$_mode" = "configured" ]; then
            cp -aL /usr/share/omarchy/config/hypr/. "$_dir/home/.config/hypr/" 2>/dev/null || true
            [ -f /usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list ] && \
                cp -L /usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list \
                    "$_dir/home/.config/xdg-terminals.list" 2>/dev/null || true
            cat > "$_dir/home/bin/uwsm-app" <<'UWSM_EOF'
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
            chmod 755 "$_dir/home/bin/uwsm-app"
        fi
        export HOME="$_dir/home" XDG_RUNTIME_DIR="$_dir/run" XDG_CACHE_HOME="$_dir/home/.cache" \
            XDG_CONFIG_HOME="$_dir/home/.config" XDG_STATE_HOME="$_dir/home/.local/state" \
            XDG_DATA_HOME="$_dir/home/.local/share" TMPDIR="$_dir/tmp"
        unset WAYLAND_DISPLAY || true
        "$BIN" session --runtime-dir "$_dir/run" --output-size "$_sz" --presenter software --wm \
            > "$_dir/session.log" 2>&1 &
        _spid=$!
        _i=0
        while [ "$_i" -lt 100 ]; do
            if [ -S "$_dir/run/wayland-0" ] && [ -S "$_dir/run/ctl.sock" ]; then break; fi
            kill -0 "$_spid" 2>/dev/null || break
            sleep 0.1; _i=$((_i + 1))
        done
        if [ ! -S "$_dir/run/wayland-0" ] || [ ! -S "$_dir/run/ctl.sock" ]; then
            dwindle_say "pikes_dwindle_${_tag}=session_not_ready"
            kill "$_spid" 2>/dev/null || true
            return 0
        fi
        _apid=""
        if [ "$_mode" = "configured" ]; then
            if [ -z "$LUA_BIN" ] || [ ! -x "$ADAPTER_BIN" ]; then
                dwindle_say "pikes_dwindle_${_tag}=adapter_unavailable"
                "$BIN" ctl --runtime-dir "$_dir/run" quit >/dev/null 2>&1 || true
                sleep 0.2; kill "$_spid" 2>/dev/null || true
                return 0
            fi
            env -i \
                PATH="$_dir/home/bin:/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
                HOME="$_dir/home" XDG_CONFIG_HOME="$_dir/home/.config" \
                XDG_STATE_HOME="$_dir/home/.local/state" XDG_CACHE_HOME="$_dir/home/.cache" \
                XDG_DATA_HOME="$_dir/home/.local/share" XDG_RUNTIME_DIR="$_dir/run" \
                WAYLAND_DISPLAY=wayland-0 XDG_CURRENT_DESKTOP=Hyprland \
                OMARCHY_PATH=/usr/share/omarchy SHELL=/bin/sh LANG=C.UTF-8 LC_ALL=C.UTF-8 \
                TMPDIR="$_dir/tmp" \
                "$ADAPTER_BIN" --runtime-dir "$_dir/run" \
                --config "$_dir/home/.config/hypr/hyprland.lua" --home "$_dir/home" \
                --omarchy-path /usr/share/omarchy --lua "$LUA_BIN" --log "$_dir/adapter.log" \
                --lua-timeout-ms 3000 --config-mode trusted \
                < /dev/null > "$_dir/adapter.out" 2>&1 &
            _apid=$!
            _i=0
            while [ "$_i" -lt 150 ]; do
                _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
                if printf '%s\n' "$_st" | grep -q '^bindings_installed=1' && \
                        printf '%s\n' "$_st" | grep -q '^wm_gaps_in=5'; then
                    break
                fi
                kill -0 "$_apid" 2>/dev/null || break
                sleep 0.1; _i=$((_i + 1))
            done
            _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
            _cfg="$(printf '%s\n' "$_st" | grep -E '^(bindings_mode|bindings_generation|bindings_records|wm_layout_policy|wm_gaps_in|wm_gaps_out|wm_border_size|wm_col_active_border|wm_col_inactive_border)=' | tr '\n' ' ')"
            dwindle_say "pikes_dwindle_${_tag}_config=${_cfg:-missing}"
            if ! printf '%s\n' "$_st" | grep -q '^wm_gaps_in=5'; then
                dwindle_say "pikes_dwindle_${_tag}_adapter_log=$(tail -n 4 "$_dir/adapter.log" 2>/dev/null | tr '\n' ' ' | head -c 500)"
            fi
        fi
        export WAYLAND_DISPLAY=wayland-0
        _pids=""
        _i=1
        while [ "$_i" -le 5 ]; do
            "$WMPROBE_BIN" "compat-pk-${_tag}-w${_i}" > "$_dir/probe-w${_i}.log" 2>&1 &
            _pids="$_pids $!"
            _w=0
            while [ "$_w" -lt 60 ]; do
                _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
                printf '%s\n' "$_st" | grep -q "^wm_windows=${_i}$" && break
                kill -0 "$_spid" 2>/dev/null || break
                sleep 0.1; _w=$((_w + 1))
            done
            sleep 0.2
            _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
            _cfg="$(tr '\n' '|' < "$_dir/probe-w${_i}.log" 2>/dev/null | head -c 400)"
            dwindle_say "pikes_dwindle_${_tag}_w${_i}_cfgs=${_cfg:-none}"
            printf '%s\n' "$_st" | awk -v n="$_i" -v tag="$_tag" '
              /^wm_layout=/ {
                s = substr($0, 11)
                count = split(s, rows, ";")
                for (idx = 1; idx <= count && idx <= n; idx++) {
                  split(rows[idx], f, ":")
                  printf "pikes_dwindle_%s_n%d_w%d at=%s,%s size=%s,%s focused=%s\n", tag, n, idx, f[4], f[5], f[6], f[7], f[13]
                }
              }' > "$_dir/layout-${_i}.txt"
            while IFS= read -r _line; do
                [ -n "$_line" ] && dwindle_say "$_line"
            done < "$_dir/layout-${_i}.txt"
            _i=$((_i + 1))
        done
        kill $_pids 2>/dev/null || true
        if [ -n "$_apid" ]; then kill "$_apid" 2>/dev/null || true; fi
        "$BIN" ctl --runtime-dir "$_dir/run" quit >/dev/null 2>&1 || true
        sleep 0.2
        kill "$_spid" 2>/dev/null || true
        wait "$_spid" 2>/dev/null || true
        export HOME="$_pf/home" XDG_RUNTIME_DIR="$_pf/run" XDG_CACHE_HOME="$_pf/home/.cache" \
            TMPDIR="$_pf/tmp"
        unset WAYLAND_DISPLAY || true
    }
    dwindle_pikes_probe 320x240 dm320 configured
    dwindle_pikes_probe 1280x720 dm1280 configured
    # Normalize measured observations.
    _obs="$OUT/pikes-observation.txt"
    {
        printf 'schema=compat-observation/2\n'
        printf 'role=pikes\n'
        printf 'observation=measured_in_bounded_lab\n'
        if [ -f "$_pf/wayland-info.txt" ]; then
            awk '/^interface:/ {
                line=$0
                sub(/^interface: *'\''/, "", line)
                name=line
                sub(/'\''.*$/, "", name)
                ver=""
                if (match(line, /version: *[0-9]+/)) {
                    ver=substr(line, RSTART, RLENGTH)
                    sub(/^version: */, "", ver)
                }
                if (name != "" && ver != "") printf "protocol.%s=%s\n", name, ver
            }' "$_pf/wayland-info.txt"
        fi
        # Extract measured fields from the closed omarchy-adapter JSON. Never
        # claim a value that the adapter did not report (use `unknown`).
        _ws="$(grep -oE '"workspaceCount":[[:space:]]*[0-9]+' "$_pf/adapter-once.txt" 2>/dev/null | head -n1 | grep -oE '[0-9]+$' || true)"
        [ -n "$_ws" ] && printf 'workspace.count=%s\n' "$_ws" || printf 'workspace.count=unknown\n'
        _act="$(grep -oE '"workspace":[[:space:]]*[0-9]+' "$_pf/adapter-once.txt" 2>/dev/null | head -n1 | grep -oE '[0-9]+$' || true)"
        [ -n "$_act" ] && printf 'workspace.active=%s\n' "$_act" || printf 'workspace.active=unknown\n'
        _cc="$(grep -oE '"windowsTotal":[[:space:]]*[0-9]+' "$_pf/adapter-once.txt" 2>/dev/null | head -n1 | grep -oE '[0-9]+$' || true)"
        [ -n "$_cc" ] && printf 'client.count=%s\n' "$_cc" || printf 'client.count=unknown\n'
        _win_json="$(grep -oE '"windows":\[[^]]*\]' "$_pf/adapter-once.txt" 2>/dev/null | head -n1 || true)"
        if [ -n "$_win_json" ]; then
            if printf '%s' "$_win_json" | grep -q '"appId":"compat-foot"'; then printf 'client.foot.mapped=yes\n'; else printf 'client.foot.mapped=no\n'; fi
        else
            printf 'client.foot.mapped=unknown\n'
        fi
        printf 'layer.waybar.mapped=unknown\n'
        printf 'config.accepted=unverified:default-session-no-config-fixture\n'
        printf 'ipc.surface=unverified:not_hyprland_surface:pikes-native-ctl+adapter\n'
        printf 'ipc.hyprctl=unverified:unsupported_explicit:pikes-native-only\n'
        printf 'behavior.clipboard.transfer=unknown\n'
        printf 'behavior.subsurface.composition=unknown\n'
        printf 'behavior.global_shortcuts.workflow=unknown\n'
        printf 'behavior.focus_grab.interaction=unknown\n'
        printf 'behavior.night_light.color_adjust=unknown\n'
        printf 'behavior.layer_shell.stock_shell=unknown\n'
        printf 'recovery.worker_restart=supported_preserves_client_connection\n'
    } > "$_obs"
    # D247: Pikes-side first desktop workflow with the real unmodified stock
    # Omarchy shell (Quickshell 0.3.2) under the current Pikes authority.
    pikes_desktop_workflow() {
        _dir="$_pf/desktop"
        rm -rf "$_dir"
        mkdir -p "$_dir/home/.config" "$_dir/home/.local/state" "$_dir/home/.local/share" \
            "$_dir/home/.cache" "$_dir/run" "$_dir/tmp" "$_dir/bin"
        chmod 700 "$_dir/home" "$_dir/run" "$_dir/tmp" 2>/dev/null || true
        : > "$OUT/pikes-desktop-evidence.txt"
        pdesk_say() {
            receipt "pikes_desktop_$*"
            printf 'PIKES-COMPAT: pikes_desktop_%s\n' "$*" >> "$OUT/pikes-desktop-evidence.txt"
        }
        if [ ! -x /usr/bin/quickshell ] || [ ! -f /usr/share/omarchy/shell/shell.qml ]; then
            pdesk_say "staged=no"
            return 0
        fi
        pdesk_say "staged=yes quickshell_version=$(quickshell --version 2>&1 | head -n1)"
        pdesk_say "launcher_path=direct_quickshell_launch"
        if [ -x "$HYPR_BIN" ]; then
            ln -sf "$HYPR_BIN" "$_dir/bin/hyprctl" 2>/dev/null || true
        fi
        # D248: pin the real unmodified Omarchy config copy and helper stub for
        # the external Lua adapter, and activate the pinned tokyo-night theme
        # state in the private home exactly as omarchy-theme-set stages it.
        if [ -d /usr/share/omarchy/config/hypr ]; then
            mkdir -p "$_dir/home/.config/hypr"
            cp -aL /usr/share/omarchy/config/hypr/. "$_dir/home/.config/hypr/" 2>/dev/null || true
        fi
        [ -f /usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list ] && \
            cp -L /usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list \
                "$_dir/home/.config/xdg-terminals.list" 2>/dev/null || true
        cat > "$_dir/bin/uwsm-app" <<'UWSM_EOF'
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
        chmod 755 "$_dir/bin/uwsm-app"
        _theme_src=/usr/share/omarchy/themes/tokyo-night/colors.toml
        mkdir -p "$_dir/home/.local/state/omarchy/current/theme"
        _theme_state=absent
        if [ -f "$_theme_src" ]; then
            cp "$_theme_src" "$_dir/home/.local/state/omarchy/current/theme/colors.toml"
            printf 'tokyo-night\n' > "$_dir/home/.local/state/omarchy/current/theme.name"
            _theme_state=active
        fi
        _theme_files=$(find /usr/share/omarchy/themes -type f 2>/dev/null | wc -l | tr -d ' ')
        _theme_assets=$(find /usr/share/omarchy/themes -type f ! -name colors.toml 2>/dev/null | wc -l | tr -d ' ')
        pdesk_say "theme_state=$_theme_state"
        pdesk_say "theme_name=tokyo-night"
        pdesk_say "theme_colors_sha256=$(sha256_of "$_theme_src")"
        pdesk_say "theme_assets_present=${_theme_assets:-0}"
        pdesk_say "theme_files=${_theme_files:-0}"
        pdesk_say "theme_background_link=$([ -e "$_dir/home/.local/state/omarchy/current/background" ] && echo present || echo absent)"
        "$BIN" session --runtime-dir "$_dir/run" --output-size 320x240 --presenter software --wm \
            --theme /usr/share/omarchy/themes/tokyo-night/colors.toml \
            --trusted-data-control /usr/bin/wl-copy --trusted-data-control /usr/bin/wl-paste \
            > "$_dir/session.log" 2>&1 &
        _dpid=$!
        _i=0
        while [ "$_i" -lt 120 ]; do
            if [ -S "$_dir/run/wayland-0" ] && [ -S "$_dir/run/ctl.sock" ]; then break; fi
            kill -0 "$_dpid" 2>/dev/null || break
            sleep 0.1; _i=$((_i + 1))
        done
        if [ ! -S "$_dir/run/wayland-0" ] || [ ! -S "$_dir/run/ctl.sock" ]; then
            pdesk_say "result=session_not_ready"
            kill "$_dpid" 2>/dev/null || true
            wait "$_dpid" 2>/dev/null || true
            return 0
        fi
        # D248: start the bounded external Hyprland IPC adapter and the pinned
        # Omarchy Lua config adapter in the same Pikes session (reusing the
        # established external adapter binaries; no authority reimplementation).
        _hsig=pikes-compat-desktop
        _hypr_pid=""
        _hypr_ready=no
        _hypr_query=no
        _disp_method=none
        if [ -x "$HYPR_BIN" ]; then
            env -i \
                PATH="$_dir/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
                HOME="$_dir/home" XDG_RUNTIME_DIR="$_dir/run" \
                "$HYPR_BIN" --runtime-dir "$_dir/run" --signature "$_hsig" \
                --interval-ms 20 --log "$_dir/hypr-adapter.log" \
                < /dev/null > "$_dir/hypr-adapter.out" 2>&1 &
            _hypr_pid=$!
            _i=0
            while [ "$_i" -lt 100 ]; do
                if [ -S "$_dir/run/hypr/$_hsig/.socket.sock" ] && [ -S "$_dir/run/hypr/$_hsig/.socket2.sock" ]; then
                    _stv=$(env -i PATH="$_dir/bin:/usr/bin:/bin" HOME="$_dir/home" \
                        XDG_RUNTIME_DIR="$_dir/run" HYPRLAND_INSTANCE_SIGNATURE="$_hsig" \
                        "$_dir/bin/hyprctl" -j status 2>/dev/null | tr '\n' ' ' | head -c 120)
                    case "$_stv" in *configProvider*) _hypr_ready=yes; break ;; esac
                fi
                kill -0 "$_hypr_pid" 2>/dev/null || break
                sleep 0.1; _i=$((_i + 1))
            done
        fi
        _hypr_sockets=no
        if [ -S "$_dir/run/hypr/$_hsig/.socket.sock" ] && [ -S "$_dir/run/hypr/$_hsig/.socket2.sock" ]; then _hypr_sockets=yes; fi
        pdesk_say "hypr_adapter_ready=$_hypr_ready sockets=$_hypr_sockets signature=$_hsig wait_tenths=$_i"
        _lua_pid=""
        _lua_ok=no
        if [ -n "$LUA_BIN" ] && [ -x "$ADAPTER_BIN" ] && [ -f "$_dir/home/.config/hypr/hyprland.lua" ]; then
            env -i \
                PATH="$_dir/bin:/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
                HOME="$_dir/home" XDG_CONFIG_HOME="$_dir/home/.config" \
                XDG_STATE_HOME="$_dir/home/.local/state" XDG_CACHE_HOME="$_dir/home/.cache" \
                XDG_DATA_HOME="$_dir/home/.local/share" XDG_RUNTIME_DIR="$_dir/run" \
                WAYLAND_DISPLAY=wayland-0 XDG_CURRENT_DESKTOP=Hyprland \
                OMARCHY_PATH=/usr/share/omarchy SHELL=/bin/sh LANG=C.UTF-8 LC_ALL=C.UTF-8 \
                TMPDIR="$_dir/tmp" \
                "$ADAPTER_BIN" --runtime-dir "$_dir/run" \
                --config "$_dir/home/.config/hypr/hyprland.lua" --home "$_dir/home" \
                --omarchy-path /usr/share/omarchy --lua "$LUA_BIN" --log "$_dir/lua-adapter.log" \
                --lua-timeout-ms 3000 --config-mode trusted \
                < /dev/null > "$_dir/lua-adapter.out" 2>&1 &
            _lua_pid=$!
            _i=0
            while [ "$_i" -lt 150 ]; do
                _lst="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
                if printf '%s\n' "$_lst" | grep -q '^bindings_installed=1' && \
                        printf '%s\n' "$_lst" | grep -q '^bindings_mode=configured'; then
                    _lua_ok=yes; break
                fi
                kill -0 "$_lua_pid" 2>/dev/null || break
                sleep 0.1; _i=$((_i + 1))
            done
        fi
        _lst="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
        _lcfg="$(printf '%s\n' "$_lst" | grep -E '^(bindings_mode|bindings_records|bindings_native|bindings_aliases|bindings_globals|bindings_installed|adapter_config_error)=' | tr '\n' ' ')"
        pdesk_say "lua_adapter_configured=$_lua_ok wait_tenths=$_i config=${_lcfg:-missing}"
        _hypr_sig_env="$_hsig"
        pdesk_run() {
            env -i \
                PATH="$_dir/bin:/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
                HOME="$_dir/home" XDG_RUNTIME_DIR="$_dir/run" \
                XDG_CONFIG_HOME="$_dir/home/.config" XDG_CACHE_HOME="$_dir/home/.cache" \
                XDG_DATA_HOME="$_dir/home/.local/share" XDG_STATE_HOME="$_dir/home/.local/state" \
                XDG_DATA_DIRS="/usr/local/share:/usr/share" XDG_CURRENT_DESKTOP=Hyprland \
                WAYLAND_DISPLAY=wayland-0 OMARCHY_PATH=/usr/share/omarchy \
                QT_QPA_PLATFORM=wayland QT_QUICK_BACKEND=software QT_LOGGING_RULES="*.debug=false" \
                NO_AT_BRIDGE=1 LANG=C.UTF-8 LC_ALL=C.UTF-8 TMPDIR="$_dir/tmp" SHELL=/bin/sh \
                TERM=xterm-256color \
                HYPRLAND_INSTANCE_SIGNATURE="$_hypr_sig_env" \
                "$@"
        }
        env -i \
            PATH="$_dir/bin:/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
            HOME="$_dir/home" XDG_RUNTIME_DIR="$_dir/run" \
            XDG_CONFIG_HOME="$_dir/home/.config" XDG_CACHE_HOME="$_dir/home/.cache" \
            XDG_DATA_HOME="$_dir/home/.local/share" XDG_STATE_HOME="$_dir/home/.local/state" \
            XDG_DATA_DIRS="/usr/local/share:/usr/share" XDG_CURRENT_DESKTOP=Hyprland \
            WAYLAND_DISPLAY=wayland-0 OMARCHY_PATH=/usr/share/omarchy \
            QT_QPA_PLATFORM=wayland QT_QUICK_BACKEND=software QT_LOGGING_RULES="*.debug=false" \
            NO_AT_BRIDGE=1 LANG=C.UTF-8 LC_ALL=C.UTF-8 TMPDIR="$_dir/tmp" SHELL=/bin/sh \
            TERM=xterm-256color HYPRLAND_INSTANCE_SIGNATURE="$_hypr_sig_env" \
            quickshell -n -p /usr/share/omarchy/shell > "$_dir/qs.out" 2> "$_dir/qs.err" &
        _qspid=$!
        _i=0; _st=""; _stable=0
        while [ "$_i" -lt 200 ]; do
            kill -0 "$_qspid" 2>/dev/null || break
            _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
            _lc="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_count"{print $2; exit}')"
            _lm="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_mapped"{print $2; exit}')"
            _gs0="$(printf '%s\n' "$_st" | awk -F= '$1=="global_shortcuts"{print $2; exit}')"
            case "${_lc:-}" in
                ''|*[!0-9]*) _stable=0 ;;
                *)
                    if [ "$_lc" -ge 4 ] && [ "${_lm:-0}" -ge 4 ] && [ "${_lm:-0}" -le "$_lc" ] && [ "${_gs0:-}" = "46" ]; then
                        _stable=$((_stable + 1))
                        if [ "$_stable" -ge 3 ]; then break; fi
                    else
                        _stable=0
                    fi
                    ;;
            esac
            sleep 0.2; _i=$((_i + 1))
        done
        _alive=no; kill -0 "$_qspid" 2>/dev/null && _alive=yes
        _lc="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_count"{print $2; exit}')"
        _lm="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_mapped"{print $2; exit}')"
        _gs="$(printf '%s\n' "$_st" | awk -F= '$1=="global_shortcuts"{print $2; exit}')"
        _ua="$(printf '%s\n' "$_st" | awk -F= '$1=="usable_area"{print $2; exit}')"
        _ll="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_layout"{print $2; exit}')"
        pdesk_say "shell_pid=$_qspid alive=$_alive wait_quarters=$_i"
        pdesk_say "layer_count=${_lc:-unknown} layer_mapped=${_lm:-unknown} global_shortcuts=${_gs:-unknown} usable_area=${_ua:-unknown}"
        pdesk_say "layer_layout=${_ll:-unknown}"
        _th="$(printf '%s\n' "$_st" | grep -E '^(theme_background|theme_foreground|theme_accent|theme_source)=' | tr '\n' ' ')"
        pdesk_say "authority_theme=${_th:-missing}"
        printf '%s\n' "$_st" > "$_dir/status-base.txt"
        "$BIN" ctl --runtime-dir "$_dir/run" omarchy-state > "$_dir/state-base.txt" 2>/dev/null || true
        pdesk_say "state_layers=$(grep '^layer=' "$_dir/state-base.txt" 2>/dev/null | head -n 8 | tr '\n' ';' | cut -c1-1200)"
        # D248: external Hyprland IPC query/command evidence through the real
        # hyprctl shim (mirrors the guest reference queries).
        _qmon=""; _qclients=""; _qws=""; _qmon_rc=1; _qclients_rc=1; _qws_rc=1
        if [ "$_hypr_ready" = "yes" ]; then
            if _qmon=$(env -i PATH="$_dir/bin:/usr/bin:/bin" HOME="$_dir/home" \
                    XDG_RUNTIME_DIR="$_dir/run" HYPRLAND_INSTANCE_SIGNATURE="$_hsig" \
                    "$_dir/bin/hyprctl" -j monitors 2>/dev/null); then _qmon_rc=0; fi
            if _qclients=$(env -i PATH="$_dir/bin:/usr/bin:/bin" HOME="$_dir/home" \
                    XDG_RUNTIME_DIR="$_dir/run" HYPRLAND_INSTANCE_SIGNATURE="$_hsig" \
                    "$_dir/bin/hyprctl" -j clients 2>/dev/null); then _qclients_rc=0; fi
            if _qws=$(env -i PATH="$_dir/bin:/usr/bin:/bin" HOME="$_dir/home" \
                    XDG_RUNTIME_DIR="$_dir/run" HYPRLAND_INSTANCE_SIGNATURE="$_hsig" \
                    "$_dir/bin/hyprctl" -j workspaces 2>/dev/null); then _qws_rc=0; fi
        fi
        if [ "$_qmon_rc" = "0" ] && [ "$_qclients_rc" = "0" ] && [ "$_qws_rc" = "0" ]; then _hypr_query=yes; fi
        pdesk_say "hypr_queries=monitors_rc=$_qmon_rc clients_rc=$_qclients_rc workspaces_rc=$_qws_rc ok=$_hypr_query monitors_head=$(printf '%s' "$_qmon" | tr '\n' ' ' | head -c 160)"
        _ping="$(pdesk_run qs ipc -n -p /usr/share/omarchy/shell call -- shell ping 2>/dev/null | tr '\n' ' ' | head -c 160)"
        pdesk_say "ipc_ping=${_ping:-empty}"
        env -i \
            PATH="$_dir/bin:/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
            HOME="$_dir/home" XDG_RUNTIME_DIR="$_dir/run" \
            XDG_CONFIG_HOME="$_dir/home/.config" XDG_CACHE_HOME="$_dir/home/.cache" \
            XDG_DATA_HOME="$_dir/home/.local/share" XDG_STATE_HOME="$_dir/home/.local/state" \
            XDG_DATA_DIRS="/usr/local/share:/usr/share" XDG_CURRENT_DESKTOP=Hyprland \
            WAYLAND_DISPLAY=wayland-0 OMARCHY_PATH=/usr/share/omarchy \
            QT_QPA_PLATFORM=wayland QT_QUICK_BACKEND=software QT_LOGGING_RULES="*.debug=false" \
            NO_AT_BRIDGE=1 LANG=C.UTF-8 LC_ALL=C.UTF-8 TMPDIR="$_dir/tmp" SHELL=/bin/sh \
            TERM=xterm-256color HYPRLAND_INSTANCE_SIGNATURE="$_hypr_sig_env" \
            foot --app-id=compat-shell-foot --title=compat-shell-foot -e /bin/sh -c 'sleep 30' \
            > "$_dir/foot.log" 2>&1 &
        _fpid=$!
        _i=0; _fmap=no
        while [ "$_i" -lt 120 ]; do
            kill -0 "$_fpid" 2>/dev/null || break
            _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
            if printf '%s\n' "$_st" | grep -q '^wm_windows=1$'; then _fmap=yes; break; fi
            sleep 0.1; _i=$((_i + 1))
        done
        "$BIN" omarchy-adapter --runtime-dir "$_dir/run" --once > "$_dir/adapter-once.txt" 2>&1 || true
        if grep -q '"appId":"compat-shell-foot"' "$_dir/adapter-once.txt" 2>/dev/null; then _fmap=yes; fi
        _cc="$(printf '%s\n' "$_st" | awk -F= '$1=="wm_windows"{print $2; exit}')"
        pdesk_say "foot_pid=$_fpid mapped=$_fmap wait_tenths=$_i client_count=${_cc:-unknown}"
        _wsa="$(printf '%s\n' "$_st" | awk -F= '$1=="workspace"{print $2; exit}')"
        pdesk_say "workspace_before=${_wsa:-unknown}"
        _disp=""
        _disp_method=none
        if [ "$_hypr_ready" = "yes" ]; then
            _disp=$(env -i PATH="$_dir/bin:/usr/bin:/bin" HOME="$_dir/home" \
                XDG_RUNTIME_DIR="$_dir/run" HYPRLAND_INSTANCE_SIGNATURE="$_hsig" \
                "$_dir/bin/hyprctl" dispatch 'hl.dsp.focus({ workspace = "2" })' 2>&1 | tr '\n' ' ' | sed 's/[[:space:]]*$//' | head -c 160)
            if [ "$_disp" = "ok" ]; then _disp_method=hyprctl-shim; fi
        fi
        if [ "$_disp_method" != "hyprctl-shim" ]; then
            _disp="$("$BIN" ctl --runtime-dir "$_dir/run" omarchy-workspace 2 2>&1 | tr '\n' ' ' | head -c 160)"
            _disp_method=native-ctl
        fi
        pdesk_say "dispatch_workspace2=${_disp:-empty} method=$_disp_method"
        _i=0; _wsa=""
        while [ "$_i" -lt 80 ]; do
            _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
            _wsa="$(printf '%s\n' "$_st" | awk -F= '$1=="workspace"{print $2; exit}')"
            [ "$_wsa" = "2" ] && break
            sleep 0.1; _i=$((_i + 1))
        done
        _wsc_capacity="$(printf '%s\n' "$_st" | awk -F= '$1=="workspace_count"{print $2; exit}')"
        _cc="$(printf '%s\n' "$_st" | awk -F= '$1=="wm_windows"{print $2; exit}')"
        # Match the reference consumer observation: Hyprland's `hyprctl -j
        # workspaces` lists active plus occupied workspaces, not the fixed
        # shortcut capacity (Pikes status `workspace_count` is capacity 10).
        _wsc=unknown
        if [ "$_hypr_ready" = "yes" ]; then
            _qws_after="$(env -i PATH="$_dir/bin:/usr/bin:/bin" HOME="$_dir/home" \
                XDG_RUNTIME_DIR="$_dir/run" HYPRLAND_INSTANCE_SIGNATURE="$_hsig" \
                "$_dir/bin/hyprctl" -j workspaces 2>/dev/null || true)"
            if [ -n "$_qws_after" ]; then
                _wsc="$(printf '%s' "$_qws_after" | tr -cd '{' | wc -c | tr -d ' ')"
            fi
        fi
        pdesk_say "workspace_after=${_wsa:-unknown} workspace_count=${_wsc:-unknown} workspace_capacity=${_wsc_capacity:-unknown} client_count_after=${_cc:-unknown}"
        printf '%s\n' "$_st" > "$_dir/status-after.txt"
        # D248: sample the real software output frame pixels for the pinned
        # active theme colors (XRGB8888 slots after the 64-byte header).
        _last_phash=""
        pdesk_frame_pixels() {
            _lbl=$1
            _frame="$_dir/run/headless-0.frame"
            _last_phash=""
            if [ ! -f "$_frame" ]; then
                pdesk_say "pixels_${_lbl}=unavailable"
                return 0
            fi
            _slot=$(od -An -tu1 -j 36 -N 1 "$_frame" 2>/dev/null | tr -d ' ')
            case "$_slot" in
                0|1)
                    _off=$((64 + _slot * 307200))
                    _stats=$(od -An -tu1 -v -j "$_off" -N 307200 "$_frame" 2>/dev/null | awk '
                      {
                        for (i = 1; i <= NF; i++) {
                          v[n] = $i; n++
                          if (n == 4) {
                            b = v[0] + 0; g = v[1] + 0; r = v[2] + 0
                            total++
                            if (r == 26 && g == 27 && b == 38) bg++
                            if (r == 16 && g == 19 && b == 21) defbg++
                            if (r == 169 && g == 177 && b == 214) fg++
                            if (r == 122 && g == 162 && b == 247) accent++
                            n = 0
                          }
                        }
                      }
                      END { printf "%d %d %d %d %d", total, bg + 0, defbg + 0, fg + 0, accent + 0 }
                    ')
                    set -- $_stats
                    _last_phash=$(dd if="$_frame" bs=64 skip=$((_off / 64)) count=4800 2>/dev/null | sha256sum | awk '{print $1}')
                    pdesk_say "pixels_${_lbl}=ok slot=$_slot total=${1:-0} theme_bg=${2:-0} default_bg=${3:-0} theme_fg=${4:-0} theme_accent=${5:-0} hash=$_last_phash"
                    ;;
                *) pdesk_say "pixels_${_lbl}=unavailable" ;;
            esac
        }
        _base_lc="${_lc:-0}"
        _base_lm="${_lm:-0}"
        pdesk_frame_pixels ws2_base
        _ws2_hash="$_last_phash"
        _seq_pre=$(printf '%s\n' "$_st" | awk -F= '$1=="presented_seq"{print $2; exit}')
        if pdesk_run qs ipc -n -p /usr/share/omarchy/shell call -- shell toggle omarchy.menu '{"menu":"root"}' > "$_dir/menu-open.out" 2> "$_dir/menu-open.err"; then _open_rc=0; else _open_rc=$?; fi
        pdesk_say "menu_open_ipc_exit=$_open_rc err=$(head -c 160 "$_dir/menu-open.err" 2>/dev/null | tr '\n' ' ')"
        _mw=0; _menu_present=no; _menu_entry=""
        while [ "$_mw" -lt 80 ]; do
            _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
            _mcount="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_count"{print $2; exit}')"
            _mmapped="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_mapped"{print $2; exit}')"
            case "${_mcount:-}" in
                ''|*[!0-9]*) ;;
                *)
                    if [ "$_mcount" -gt "$_base_lc" ] && [ "${_mmapped:-0}" -gt "$_base_lm" ] 2>/dev/null; then
                        _menu_present=yes
                        _menu_entry=$(printf '%s\n' "$_st" | awk -F= '$1=="layer_layout"{print $2}' | tr ';' '\n' | tail -n1)
                        break
                    fi
                    ;;
            esac
            kill -0 "$_qspid" 2>/dev/null || break
            sleep 0.1; _mw=$((_mw + 1))
        done
        pdesk_say "menu_open_layer=$_menu_present wait_tenths=$_mw entry=${_menu_entry:-none}"
        if [ "$_menu_present" = yes ]; then
            _sw=0
            while [ "$_sw" -lt 30 ]; do
                _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
                _seq_now=$(printf '%s\n' "$_st" | awk -F= '$1=="presented_seq"{print $2; exit}')
                case "${_seq_now:-}" in ''|*[!0-9]*) ;; *) if [ "$_seq_now" -gt "${_seq_pre:-0}" ]; then break; fi ;; esac
                sleep 0.1; _sw=$((_sw + 1))
            done
            sleep 0.2
        fi
        pdesk_frame_pixels menu_open
        _menu_open_hash="$_last_phash"
        _menu_changed=no
        if [ -n "$_menu_open_hash" ] && [ -n "$_ws2_hash" ] && [ "$_menu_open_hash" != "$_ws2_hash" ]; then _menu_changed=yes; fi
        pdesk_say "menu_open_changed=$_menu_changed hash=${_menu_open_hash:-none}"
        _seq_pre=$(printf '%s\n' "$_st" | awk -F= '$1=="presented_seq"{print $2; exit}')
        if pdesk_run qs ipc -n -p /usr/share/omarchy/shell call -- shell hide omarchy.menu > "$_dir/menu-hide.out" 2> "$_dir/menu-hide.err"; then _hide_rc=0; else _hide_rc=$?; fi
        pdesk_say "menu_hide_ipc_exit=$_hide_rc err=$(head -c 160 "$_dir/menu-hide.err" 2>/dev/null | tr '\n' ' ')"
        _mw=0; _menu_gone=no
        while [ "$_mw" -lt 80 ]; do
            _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
            _mcount="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_count"{print $2; exit}')"
            _mmapped="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_mapped"{print $2; exit}')"
            if [ "${_mcount:-x}" = "$_base_lc" ] && [ "${_mmapped:-x}" = "$_base_lm" ]; then _menu_gone=yes; break; fi
            kill -0 "$_qspid" 2>/dev/null || break
            sleep 0.1; _mw=$((_mw + 1))
        done
        pdesk_say "menu_hide_layer_gone=$_menu_gone wait_tenths=$_mw"
        if [ "$_menu_gone" = yes ]; then
            _sw=0
            while [ "$_sw" -lt 30 ]; do
                _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
                _seq_now=$(printf '%s\n' "$_st" | awk -F= '$1=="presented_seq"{print $2; exit}')
                case "${_seq_now:-}" in ''|*[!0-9]*) ;; *) if [ "$_seq_now" -gt "${_seq_pre:-0}" ]; then break; fi ;; esac
                sleep 0.1; _sw=$((_sw + 1))
            done
            sleep 0.2
        fi
        pdesk_frame_pixels menu_closed
        _menu_closed_hash="$_last_phash"
        _menu_restored=no
        if [ -n "$_menu_closed_hash" ] && [ -n "$_ws2_hash" ] && [ "$_menu_closed_hash" = "$_ws2_hash" ]; then _menu_restored=yes; fi
        pdesk_say "menu_hide_restored=$_menu_restored hash=${_menu_closed_hash:-none}"
        _menu_alive=no; kill -0 "$_qspid" 2>/dev/null && _menu_alive=yes
        pdesk_say "menu_shell_alive=$_menu_alive"
        # D249: trigger the pinned Omarchy SUPER+SPACE global shortcut binding
        # through the existing authority synthetic input hook. The configured
        # Lua adapter installed the pinned bindings; the unmodified shell
        # registered omarchy:menu.root over hyprland_global_shortcuts_v1.
        _pk_sc_menu=no; _pk_sc_changed=no; _pk_sc_hide_gone=no; _pk_sc_entry=""
        _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
        _seq_pre=$(printf '%s\n' "$_st" | awk -F= '$1=="presented_seq"{print $2; exit}')
        _pk_sc_mod=$("$BIN" ctl --runtime-dir "$_dir/run" synthetic-modifiers 64 0 0 0 2>&1 | tr ' \n' '__' | head -c 120)
        sleep 0.05
        _pk_sc_press=$("$BIN" ctl --runtime-dir "$_dir/run" synthetic-key 57 pressed 2>&1 | tr ' \n' '__' | head -c 120)
        _pk_sc_release=$("$BIN" ctl --runtime-dir "$_dir/run" synthetic-key 57 released 2>&1 | tr ' \n' '__' | head -c 120)
        _pk_sc_reset=$("$BIN" ctl --runtime-dir "$_dir/run" synthetic-modifiers 0 0 0 0 2>&1 | tr ' \n' '__' | head -c 120)
        pdesk_say "shortcut_key=mod=$_pk_sc_mod press=$_pk_sc_press release=$_pk_sc_release reset=$_pk_sc_reset"
        _ksw=0
        while [ "$_ksw" -lt 80 ]; do
            _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
            _mcount="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_count"{print $2; exit}')"
            _mmapped="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_mapped"{print $2; exit}')"
            case "${_mcount:-}" in
                ''|*[!0-9]*) ;;
                *)
                    if [ "$_mcount" -gt "$_base_lc" ] && [ "${_mmapped:-0}" -gt "$_base_lm" ] 2>/dev/null; then
                        _pk_sc_menu=yes
                        _pk_sc_entry=$(printf '%s\n' "$_st" | awk -F= '$1=="layer_layout"{print $2}' | tr ';' '\n' | tail -n1)
                        break
                    fi
                    ;;
            esac
            kill -0 "$_qspid" 2>/dev/null || break
            sleep 0.1; _ksw=$((_ksw + 1))
        done
        if [ "$_pk_sc_menu" = yes ]; then
            _sw=0
            while [ "$_sw" -lt 30 ]; do
                _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
                _seq_now=$(printf '%s\n' "$_st" | awk -F= '$1=="presented_seq"{print $2; exit}')
                case "${_seq_now:-}" in ''|*[!0-9]*) ;; *) if [ "$_seq_now" -gt "${_seq_pre:-0}" ]; then break; fi ;; esac
                sleep 0.1; _sw=$((_sw + 1))
            done
            sleep 0.2
        fi
        pdesk_frame_pixels shortcut_menu
        if [ -n "$_last_phash" ] && [ -n "$_ws2_hash" ] && [ "$_last_phash" != "$_ws2_hash" ]; then _pk_sc_changed=yes; fi
        pdesk_say "shortcut_triggered_menu=$_pk_sc_menu wait_tenths=$_ksw changed=$_pk_sc_changed hash=${_last_phash:-none} entry=${_pk_sc_entry:-none}"
        if [ "$_pk_sc_menu" = yes ]; then
            pdesk_run qs ipc -n -p /usr/share/omarchy/shell call -- shell hide omarchy.menu > "$_dir/shortcut-hide.out" 2> "$_dir/shortcut-hide.err" || true
            _ksw=0
            while [ "$_ksw" -lt 80 ]; do
                _st="$("$BIN" ctl --runtime-dir "$_dir/run" status 2>/dev/null || true)"
                _mcount="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_count"{print $2; exit}')"
                _mmapped="$(printf '%s\n' "$_st" | awk -F= '$1=="layer_mapped"{print $2; exit}')"
                if [ "${_mcount:-x}" = "$_base_lc" ] && [ "${_mmapped:-x}" = "$_base_lm" ]; then _pk_sc_hide_gone=yes; break; fi
                kill -0 "$_qspid" 2>/dev/null || break
                sleep 0.1; _ksw=$((_ksw + 1))
            done
        fi
        pdesk_say "shortcut_hide_gone=$_pk_sc_hide_gone wait_tenths=$_ksw"
        # D249: real wl-copy/wl-paste roundtrip with the trusted data-control
        # allowlist; the unmodified stock shell clipboard watcher can also
        # capture it into the stock history file.
        _pclip_ok=no; _pclip_history=no; _pclip_wait=0
        if [ -x /usr/bin/wl-copy ] && [ -x /usr/bin/wl-paste ]; then
            _pclip_payload="pikes-pikes-clipboard-d249"
            printf '%s' "$_pclip_payload" | pdesk_run /usr/bin/wl-copy --type text/plain > "$_dir/clip-copy.log" 2>&1 || true
            _got=""
            while [ "$_pclip_wait" -lt 40 ]; do
                _got=$(pdesk_run /usr/bin/wl-paste --no-newline 2>/dev/null | head -c 120)
                if [ "$_got" = "$_pclip_payload" ]; then _pclip_ok=yes; break; fi
                sleep 0.25; _pclip_wait=$((_pclip_wait + 1))
            done
            _hw=0
            while [ "$_hw" -lt 40 ]; do
                if [ -f "$_dir/home/.local/state/omarchy/clipboard-history.json" ] && \
                        grep -q "$_pclip_payload" "$_dir/home/.local/state/omarchy/clipboard-history.json" 2>/dev/null; then
                    _pclip_history=yes; break
                fi
                sleep 0.25; _hw=$((_hw + 1))
            done
            pdesk_run /usr/bin/wl-copy --clear >/dev/null 2>&1 || true
            pdesk_say "clipboard_roundtrip=$_pclip_ok wait_quarters=$_pclip_wait stock_history_captured=$_pclip_history history_wait_quarters=$_hw"
            pdesk_say "clipboard_copy_log=$(head -c 160 "$_dir/clip-copy.log" 2>/dev/null | tr '\n' ' ')"
        else
            pdesk_say "clipboard_roundtrip=no_tools"
        fi
        _theme_failed=$(cat "$_dir/qs.out" "$_dir/qs.err" 2>/dev/null | grep -c 'theme.name failed' || true)
        pdesk_say "theme_name_failed=${_theme_failed:-0}"
        XDG_RUNTIME_DIR="$_dir/run" WAYLAND_DISPLAY=wayland-0 timeout 8 wayland-info > "$_dir/wayland-info.txt" 2>"$_dir/wayland-info.err" || true
        pdesk_say "stderr_head=$(head -c 1000 "$_dir/qs.err" 2>/dev/null | tr '\n' ' ')"
        pdesk_say "stdout_head=$(head -c 1000 "$_dir/qs.out" 2>/dev/null | tr '\n' ' ')"
        pdesk_say "stdout_tail=$(tail -n 10 "$_dir/qs.out" 2>/dev/null | tr '\n' ' ' | head -c 1000)"
        kill "$_fpid" 2>/dev/null || true
        kill "$_qspid" 2>/dev/null || true
        sleep 0.5
        _qgone=yes; kill -0 "$_qspid" 2>/dev/null && _qgone=no
        kill -9 "$_qspid" 2>/dev/null || true
        wait "$_qspid" 2>/dev/null || true
        [ -n "$_lua_pid" ] && kill "$_lua_pid" 2>/dev/null || true
        [ -n "$_hypr_pid" ] && kill "$_hypr_pid" 2>/dev/null || true
        pdesk_say "stopped=$_qgone"
        "$BIN" ctl --runtime-dir "$_dir/run" quit >/dev/null 2>&1 || true
        sleep 0.3
        kill "$_dpid" 2>/dev/null || true
        wait "$_dpid" 2>/dev/null || true
        cp "$_dir/status-base.txt" "$OUT/pikes-desktop-status-base.txt" 2>/dev/null || true
        cp "$_dir/status-after.txt" "$OUT/pikes-desktop-status-after.txt" 2>/dev/null || true
        cp "$_dir/state-base.txt" "$OUT/pikes-desktop-state-base.txt" 2>/dev/null || true
        cp "$_dir/adapter-once.txt" "$OUT/pikes-desktop-adapter-once.txt" 2>/dev/null || true
        cp "$_dir/qs.out" "$OUT/pikes-desktop-qs.out" 2>/dev/null || true
        cp "$_dir/qs.err" "$OUT/pikes-desktop-qs.err" 2>/dev/null || true
        cp "$_dir/lua-adapter.log" "$OUT/pikes-desktop-lua-adapter.log" 2>/dev/null || true
        cp "$_dir/hypr-adapter.log" "$OUT/pikes-desktop-hypr-adapter.log" 2>/dev/null || true
        cp "$_dir/home/.local/state/omarchy/clipboard-history.json" "$OUT/pikes-desktop-clipboard-history.json" 2>/dev/null || true
        _ds_shell=unknown
        if [ "$_alive" = yes ] && [ "${_lc:-0}" -ge 4 ] 2>/dev/null && [ "${_lm:-0}" -ge 4 ] 2>/dev/null; then
            case "${_gs:-0}" in ''|*[!0-9]*) _gs=0 ;; esac
            if [ "$_gs" -ge 40 ]; then _ds_shell="verified:displayed:pikes-stock-omarchy-shell"; fi
        fi
        if [ "$_ds_shell" = unknown ]; then _ds_shell="unverified:pikes_stock_shell_not_displayed"; fi
        _fmap_obs=unknown
        case "$_fmap" in yes|no) _fmap_obs="$_fmap" ;; esac
        _cfg_obs=unknown
        if [ "$_lua_ok" = yes ]; then _cfg_obs="verified:accepted:pikes-lua-adapter-pinned-omarchy-config"; fi
        _surface_obs=unknown
        if [ "$_hypr_ready" = yes ] && [ "$_hypr_sockets" = yes ]; then _surface_obs="verified:available:pikes-compat-hypr-socket1+socket2"; fi
        _hyprctl_obs=unknown
        if [ "$_hypr_query" = yes ] && [ "$_disp_method" = hyprctl-shim ] && [ "$_disp" = ok ]; then
            _hyprctl_obs="verified:query_works:pikes-compat-hypr-shim"
        fi
        _clip_obs=unknown
        if [ "$_pclip_ok" = yes ] && [ "$_pclip_history" = yes ]; then
            _clip_obs="verified:transfer_works:wl-copy-wl-paste-and-stock-history"
        elif [ "$_pclip_ok" = yes ]; then
            _clip_obs="verified:transfer_works:wl-copy-wl-paste-roundtrip"
        fi
        _pdesk_sc_obs=unknown
        if [ "$_pk_sc_menu" = yes ] && [ "$_pk_sc_changed" = yes ]; then
            _pdesk_sc_obs="verified:shortcut_executes:pikes-synthetic-super-space-stock-shell-menu"
        fi
        {
            printf 'schema=compat-observation/2\n'
            printf 'role=pikes\n'
            printf 'observation=real_pikes_stock_omarchy_shell_desktop\n'
            if [ -f "$_dir/wayland-info.txt" ]; then
                awk '/^interface:/ {
                    line=$0
                    sub(/^interface: *'\''/, "", line)
                    name=line
                    sub(/'\''.*$/, "", name)
                    ver=""
                    if (match(line, /version: *[0-9]+/)) {
                        ver=substr(line, RSTART, RLENGTH)
                        sub(/^version: */, "", ver)
                    }
                    if (name != "" && ver != "") printf "protocol.%s=%s\n", name, ver
                }' "$_dir/wayland-info.txt"
            fi
            printf 'workspace.count=%s\n' "$(printf '%s' "${_wsc:-}" | grep -Eq '^[0-9]+$' && printf '%s' "$_wsc" || printf unknown)"
            printf 'workspace.active=%s\n' "$(printf '%s' "${_wsa:-}" | grep -Eq '^[0-9]+$' && printf '%s' "$_wsa" || printf unknown)"
            printf 'client.count=%s\n' "$(printf '%s' "${_cc:-}" | grep -Eq '^[0-9]+$' && printf '%s' "$_cc" || printf unknown)"
            printf 'client.foot.mapped=%s\n' "$_fmap_obs"
            printf 'config.accepted=%s\n' "$_cfg_obs"
            printf 'layer.waybar.mapped=unknown\n'
            printf 'ipc.surface=%s\n' "$_surface_obs"
            printf 'ipc.hyprctl=%s\n' "$_hyprctl_obs"
            printf 'behavior.clipboard.transfer=%s\n' "$_clip_obs"
            printf 'behavior.subsurface.composition=unknown\n'
            printf 'behavior.global_shortcuts.workflow=%s\n' "$_pdesk_sc_obs"
            printf 'behavior.focus_grab.interaction=unknown\n'
            printf 'behavior.night_light.color_adjust=unknown\n'
            printf 'behavior.layer_shell.stock_shell=%s\n' "$_ds_shell"
            printf 'recovery.worker_restart=unknown\n'
        } > "$OUT/pikes-desktop-observation.txt"
        pdesk_say "result=complete observation=$OUT/pikes-desktop-observation.txt"
        export HOME="$_pf/home" XDG_RUNTIME_DIR="$_pf/run" XDG_CACHE_HOME="$_pf/home/.cache" TMPDIR="$_pf/tmp"
        unset WAYLAND_DISPLAY || true
    }
    pikes_desktop_workflow
    printf 'result=PASS observation=%s\n' "$_obs" > "$_pf/result.txt"
    receipt "mode=pikes result=PASS observation=measured wayland_info_lines=$(wc -l < "$_pf/wayland-info.txt" 2>/dev/null || echo 0)"
    return 0
}

# ---------------------------------------------------------------------------
# Dispatch.
# ---------------------------------------------------------------------------
run_all() {
    _ok=1
    run_self_test || _ok=0
    _ref_rc=0
    run_reference || _ref_rc=$?
    _guest_rc=0
    run_guest || _guest_rc=$?
    _pk_rc=0
    run_pikes || _pk_rc=$?
    _dw_cmp=none
    if [ -f "$OUT/guest/receipt.txt" ] && [ -f "$OUT/pikes-dwindle.txt" ]; then
        awk -v out="$OUT/dwindle-compare.txt" '
          /^PIKES-COMPAT: omarchyfull_n[0-9]+_wm / {
            n=$2; sub(/^omarchyfull_n/, "", n); sub(/_wm$/, "", n)
            at=""; size=""; w=""
            for (i=1; i<=NF; i++) {
              if ($i ~ /^class=compat-dm-w/) { w=$i; sub(/^class=compat-dm-w/, "", w) }
              if ($i ~ /^at=/) at=$i
              if ($i ~ /^size=/) size=$i
            }
            if (n != "" && w != "" && at != "" && size != "") ref[n SUBSEP w] = at " " size
          }
          /^PIKES-COMPAT: pikes_dwindle_dm320_n[0-9]+_w[0-9]+ / {
            tag=$2
            n=tag; sub(/^pikes_dwindle_dm320_n/, "", n); sub(/_w[0-9]+$/, "", n)
            w=tag; sub(/^.*_w/, "", w)
            pks[n SUBSEP w] = $3 " " $4
          }
          END {
            matched=0; mismatched=0; missing=0
            for (k in ref) {
              split(k, a, SUBSEP)
              if (!(k in pks)) {
                missing++; printf "missing n=%s w=%s ref=%s\n", a[1], a[2], ref[k] >> out
              } else if (ref[k] == pks[k]) {
                matched++; printf "match n=%s w=%s %s\n", a[1], a[2], ref[k] >> out
              } else {
                mismatched++; printf "mismatch n=%s w=%s ref=%s pikes=%s\n", a[1], a[2], ref[k], pks[k] >> out
              }
            }
            printf "reference_rows=%d matched=%d mismatched=%d missing=%d\n", length(ref), matched, mismatched, missing >> out
            printf "matched=%d mismatched=%d missing=%d reference_rows=%d\n", matched, mismatched, missing, length(ref)
          }' "$OUT/guest/receipt.txt" "$OUT/pikes-dwindle.txt" > "$OUT/dwindle-compare-summary.txt"
        _dw_cmp="$(cat "$OUT/dwindle-compare-summary.txt" 2>/dev/null)"
        receipt "dwindle_reference_compare=${_dw_cmp:-none}"
    fi
    if [ -f "$OUT/reference/hyprland-run.log" ]; then
        n=$(grep -acE 'libseat|DRM Backend|no allocator|No backend|Cannot open backend|CBackend::create' "$OUT/reference/hyprland-run.log" 2>/dev/null || true)
        receipt "reference_log_hits=$n"
    fi
    _ref_container="$(awk -F= '$1 == "result" { print $2; exit }' "$OUT/reference/result.txt" 2>/dev/null || true)"
    _guest_result="$(awk -F= '$1 == "result" { print $2; exit }' "$OUT/guest/result.txt" 2>/dev/null || true)"
    _guest_reason="$(awk -F= '$1 == "reason" { print $2; exit }' "$OUT/guest/result.txt" 2>/dev/null || true)"
    _real=no
    if [ "$_guest_rc" = "0" ] && [ "$_guest_result" = "RAN" ]; then _real=yes; fi
    _guest_fb="$(awk -F= '$1 == "fallback_hyprland_env_verified" { print $2; exit }' "$OUT/guest/result.txt" 2>/dev/null || true)"
    _guest_fb_sock="$(awk -F= '$1 == "fallback_result_wayland_socket" { print $2; exit }' "$OUT/guest/result.txt" 2>/dev/null || true)"
    _guest_fb_foot="$(awk -F= '$1 == "fallback_result_foot_mapped" { print $2; exit }' "$OUT/guest/result.txt" 2>/dev/null || true)"
    _guest_fb_ctl="$(awk -F= '$1 == "fallback_result_hyprctl" { print $2; exit }' "$OUT/guest/result.txt" 2>/dev/null || true)"
    _guest_fb_forb="$(awk -F= '$1 == "fallback_env_forbidden_total" { print $2; exit }' "$OUT/guest/result.txt" 2>/dev/null || true)"
    ROLE_REF=reference ROLE_PKS=pikes
    _cmp_rc=0
    _cmp_status=fixture_harness_only_reference_unavailable
    if [ -f "$OUT/reference-observation.txt" ] && [ -f "$OUT/pikes-observation.txt" ]; then
        compare_observations "$OUT/reference-observation.txt" "$OUT/pikes-observation.txt" "$OUT/compare.txt" || _cmp_rc=$?
        if [ "$_cmp_rc" = "0" ]; then _cmp_status=available; else _cmp_status=compare_schema_error; fi
    fi
    _cmp_summary="$(awk -F '\t' '$1 == "summary" { print $2 " " $3 " " $4 " " $5 " " $6; exit }' "$OUT/compare.txt" 2>/dev/null || true)"
    _cmp_classification="$(awk -F '\t' '$1 == "category" { for (i = 3; i <= 8; i++) { split($i, a, "="); v[a[1]] = a[2] } printf "%s%s[rows=%s match=%s diff=%s unknown=%s arch=%s gate=%s]", (n++ ? ";" : ""), $2, v["rows"], v["match"], v["diff"], v["unknown"], v["architectural_difference"], v["required_for_gate"] }' "$OUT/compare.txt" 2>/dev/null || true)"
    _cmp_incomplete="$(awk -F '\t' '$1 == "incompleteness" { print $2 " " $3 " " $4 " " $5; exit }' "$OUT/compare.txt" 2>/dev/null || true)"
    _dsk_cmp=none
    _dsk_summary=none
    _dsk_ref_displayed=no
    _dsk_pks_displayed=no
    if [ -f "$OUT/guest/desktop-observation.txt" ] && [ -f "$OUT/pikes-desktop-observation.txt" ]; then
        _dsk_rc=0
        compare_observations "$OUT/guest/desktop-observation.txt" "$OUT/pikes-desktop-observation.txt" "$OUT/desktop-compare.txt" || _dsk_rc=$?
        if [ "$_dsk_rc" = "0" ]; then _dsk_cmp=available; else _dsk_cmp=schema_error; fi
        _dsk_summary="$(awk -F '\t' '$1 == "summary" { print $2 " " $3 " " $4 " " $5 " " $6; exit }' "$OUT/desktop-compare.txt" 2>/dev/null || true)"
        grep -q '^behavior.layer_shell.stock_shell=verified:displayed:' "$OUT/guest/desktop-observation.txt" 2>/dev/null && _dsk_ref_displayed=yes
        grep -q '^behavior.layer_shell.stock_shell=verified:displayed:' "$OUT/pikes-desktop-observation.txt" 2>/dev/null && _dsk_pks_displayed=yes
    fi
    _gr() { awk -v k="$1" 'index($0, k "=") == 1 { print substr($0, length(k) + 2); exit }' "$OUT/guest/result.txt" 2>/dev/null || true; }
    _pe() { awk -v p="PIKES-COMPAT: pikes_desktop_$1=" 'index($0, p) == 1 { print substr($0, length(p) + 1); exit }' "$OUT/pikes-desktop-evidence.txt" 2>/dev/null || true; }
    _pfield() { printf '%s' "$1" | tr ' ' '\n' | awk -F= -v k="$2" '$1 == k { print $2; exit }'; }
    _pfirst() { printf '%s' "$1" | awk '{ print $1 }'; }
    _dsk_theme_ref="state_$(_gr desktop_theme_state):name_$(_gr desktop_theme_name):assets_$(_gr desktop_theme_assets_present):name_failed_$(_gr desktop_theme_name_failed):colors_sha256_$(_gr desktop_theme_colors_sha256)"
    _dsk_theme_pks="state_$(_pe theme_state):name_$(_pe theme_name):assets_$(_pe theme_assets_present):name_failed_$(_pe theme_name_failed):colors_sha256_$(_pe theme_colors_sha256)"
    _dsk_pix_ref="ws2_theme_bg_$(_gr desktop_pixels_ws2_theme_bg):ws2_default_bg_$(_gr desktop_pixels_ws2_default_bg):menu_theme_bg_$(_gr desktop_pixels_menu_open_theme_bg):menu_default_bg_$(_gr desktop_pixels_menu_open_default_bg):menu_theme_fg_$(_gr desktop_pixels_menu_open_theme_fg):menu_theme_accent_$(_gr desktop_pixels_menu_open_theme_accent)"
    _dsk_pix_pks_line="$(_pe pixels_ws2_base)"
    _dsk_pix_pks_menu_line="$(_pe pixels_menu_open)"
    _dsk_pix_pks="ws2_theme_bg_$(_pfield "$_dsk_pix_pks_line" theme_bg):ws2_default_bg_$(_pfield "$_dsk_pix_pks_line" default_bg):menu_theme_bg_$(_pfield "$_dsk_pix_pks_menu_line" theme_bg):menu_default_bg_$(_pfield "$_dsk_pix_pks_menu_line" default_bg):menu_theme_fg_$(_pfield "$_dsk_pix_pks_menu_line" theme_fg):menu_theme_accent_$(_pfield "$_dsk_pix_pks_menu_line" theme_accent)"
    _dsk_menu_ref="open_$(_gr desktop_menu_open_layer):changed_$(_gr desktop_menu_open_changed):hide_gone_$(_gr desktop_menu_hide_layer_gone):restored_$(_gr desktop_menu_hide_restored)"
    _dsk_menu_pks="open_$(_pfirst "$(_pe menu_open_layer)"):changed_$(_pfirst "$(_pe menu_open_changed)"):hide_gone_$(_pfirst "$(_pe menu_hide_layer_gone)"):restored_$(_pfirst "$(_pe menu_hide_restored)")"
    _dsk_clip_ref="roundtrip_$(_gr desktop_clipboard_roundtrip):stock_history_file_$(_gr desktop_clipboard_stock_history_file):stock_history_captured_$(_gr desktop_clipboard_stock_history_captured):capture_direct_$(_gr desktop_clipboard_capture_direct):helpers_setpriv_$(_gr desktop_clipboard_helper_setpriv)_perl_$(_gr desktop_clipboard_helper_perl)_jq_$(_gr desktop_clipboard_helper_jq)"
    _dsk_clip_pks_line="$(_pe clipboard_roundtrip)"
    _dsk_clip_pks="roundtrip_$(_pfirst "$_dsk_clip_pks_line"):stock_history_$(_pfield "$_dsk_clip_pks_line" stock_history_captured)"
    _dsk_short_ref="file_entries_$(_gr desktop_shortcuts_file_entries):hypr_binds_$(_gr desktop_shortcuts_hypr_binds):global_binds_$(_gr desktop_shortcuts_hypr_global_binds):menu_open_$(_gr desktop_shortcut_menu_open):menu_changed_$(_gr desktop_shortcut_menu_changed):hide_gone_$(_gr desktop_shortcut_hide_layer_gone):alive_$(_gr desktop_shortcut_shell_alive)"
    _dsk_short_pks_line="$(_pe shortcut_triggered_menu)"
    _dsk_short_pks="global_shortcuts_$(_pfield "$(_pe layer_count)" global_shortcuts):menu_open_$(_pfirst "$_dsk_short_pks_line"):menu_changed_$(_pfield "$_dsk_short_pks_line" changed):hide_gone_$(_pfirst "$(_pe shortcut_hide_gone)"):press_$(_pfield "$(_pe shortcut_key)" press):release_$(_pfield "$(_pe shortcut_key)" release)"
    _dsk_launch_ref="file_$(_gr desktop_launch_shell_file):systemd_cat_$(_gr desktop_launch_shell_systemd_cat):systemd_runtime_$(_gr desktop_launch_shell_systemd_runtime):uwsm_$(_gr desktop_launch_shell_uwsm):dbus_$(_gr desktop_launch_shell_dbus):used_$(_gr desktop_launch_shell_used)"
    _dsk_hypr_line="$(_pe hypr_adapter_ready)"
    _dsk_disp_line="$(_pe dispatch_workspace2)"
    if [ "$_real" = "yes" ]; then
        if [ "$_dsk_ref_displayed" = "yes" ]; then
            _scope=guest-qemu-tcg-llvmpipe-virtio-gpu-vkms-real-pinned-hyprland-plus-real-unmodified-omarchy-quickshell-desktop-workflow-plus-pikes-lab-no-physical-gpu
        else
            _scope=guest-qemu-tcg-llvmpipe-virtio-gpu-vkms-real-pinned-hyprland-plus-pikes-lab-no-real-omarchy-shell-no-physical-gpu
        fi
    else
        _scope=harness-contract-only-plus-pikes-lab-observation-no-real-hyprland
    fi
    {
        printf 'mode=all\n'
        printf 'harness_self_test=%s\n' "$([ "$_ok" = "1" ] && echo PASS || echo FAIL)"
        printf 'harness_self_test_scope=harness-contract-only-fixture-backed-not-execution-evidence\n'
        printf 'reference_container=%s\n' "${_ref_container:-NOT_RUN}"
        printf 'reference_guest=%s\n' "${_guest_result:-NOT_RUN}"
        if [ -n "$_guest_reason" ]; then printf 'reference_guest_reason=%s\n' "$_guest_reason"; fi
        printf 'real_hyprland_executed=%s\n' "$_real"
        printf 'reference_guest_fallback_hyprland_env=%s\n' "${_guest_fb:-NOT_RUN}"
        printf 'reference_guest_fallback_wayland_socket=%s\n' "${_guest_fb_sock:-unknown}"
        printf 'reference_guest_fallback_hyprctl=%s\n' "${_guest_fb_ctl:-unknown}"
        printf 'reference_guest_fallback_foot_mapped=%s\n' "${_guest_fb_foot:-unknown}"
        printf 'reference_guest_fallback_forbidden_env_total=%s\n' "${_guest_fb_forb:-unknown}"
        printf 'pikes_observation=%s\n' "$([ "$_pk_rc" = "0" ] && echo PASS || echo FAIL)"
        printf 'differential_comparison=%s\n' "$_cmp_status"
        printf 'comparison_schema=compat-compare/4\n'
        printf 'comparison_summary=%s\n' "${_cmp_summary:-none}"
        printf 'comparison_classification=%s\n' "${_cmp_classification:-none}"
        printf 'comparison_incompleteness=%s\n' "${_cmp_incomplete:-none}"
        printf 'dwindle_reference_compare=%s\n' "${_dw_cmp:-none}"
        printf 'desktop_comparison=%s\n' "$_dsk_cmp"
        printf 'desktop_comparison_summary=%s\n' "$_dsk_summary"
        printf 'desktop_reference_stock_shell_displayed=%s\n' "$_dsk_ref_displayed"
        printf 'desktop_pikes_stock_shell_displayed=%s\n' "$_dsk_pks_displayed"
        printf 'desktop_theme_reference=%s\n' "$_dsk_theme_ref"
        printf 'desktop_theme_pikes=%s\n' "$_dsk_theme_pks"
        printf 'desktop_theme_pixels_reference=%s\n' "$_dsk_pix_ref"
        printf 'desktop_theme_pixels_pikes=%s\n' "$_dsk_pix_pks"
        printf 'desktop_menu_reference=%s\n' "$_dsk_menu_ref"
        printf 'desktop_menu_pikes=%s\n' "$_dsk_menu_pks"
        printf 'desktop_clipboard_reference=%s\n' "$_dsk_clip_ref"
        printf 'desktop_clipboard_pikes=%s\n' "$_dsk_clip_pks"
        printf 'desktop_shortcuts_reference=%s\n' "$_dsk_short_ref"
        printf 'desktop_shortcuts_pikes=%s\n' "$_dsk_short_pks"
        printf 'desktop_launcher_reference=%s\n' "$_dsk_launch_ref"
        printf 'desktop_launcher_pikes=%s\n' "$(_pe launcher_path)"
        printf 'desktop_wallpaper_assets=absent_pinned_sparse_fixture_colors_toml_only\n'
        printf 'desktop_pikes_external_adapters=hypr_%s:sockets_%s:lua_%s:dispatch_%s\n' "$(_pfirst "$_dsk_hypr_line")" "$(_pfield "$_dsk_hypr_line" sockets)" "$(_pfirst "$(_pe lua_adapter_configured)")" "$(_pfield "$_dsk_disp_line" method)"
        printf 'classification_manifest=%s\n' "$MANIFEST_REL"
        printf 'release_gate=separate_command_compat-gate_not_run_by_diagnostic_all\n'
        printf 'evidence_scope=%s\n' "$_scope"
    } > "$OUT/summary.txt"
    if [ "$_ok" != "1" ] || [ "$_pk_rc" != "0" ] || [ "$_cmp_rc" != "0" ] || [ "$_guest_rc" = "1" ]; then
        receipt "mode=all result=FAIL scope=compat-court real_hyprland_executed=$_real"
        return 1
    fi
    if [ "$_real" = "yes" ] && [ "$_cmp_status" = "available" ]; then
        receipt "mode=all result=PASS real_hyprland_executed=yes comparison=available scope=$_scope"
        return 0
    fi
    receipt "mode=all result=BLOCKED real_hyprland_executed=no guest=${_guest_result:-NOT_RUN} reason=${_guest_reason:-unknown} comparison=$_cmp_status"
    return 10
}

case "$MODE" in
    self-test) run_self_test ;;
    reference) run_reference ;;
    guest) run_guest ;;
    pikes) run_pikes ;;
    compare)
        [ -f "$REF_FILE" ] || { receipt "mode=compare result=FAIL reason=missing_reference_file"; exit 2; }
        [ -f "$PIKES_FILE" ] || { receipt "mode=compare result=FAIL reason=missing_pikes_file"; exit 2; }
        compare_observations "$REF_FILE" "$PIKES_FILE" "$OUT/compare.txt" || { receipt "mode=compare result=FAIL reason=schema_error"; exit 2; }
        receipt "mode=compare result=PASS output=/lab/out/compare.txt"
        ;;
    gate)
        [ -f "$REF_FILE" ] || { receipt "mode=gate result=FAIL reason=missing_reference_file"; exit 2; }
        [ -f "$PIKES_FILE" ] || { receipt "mode=gate result=FAIL reason=missing_pikes_file"; exit 2; }
        _g_rc=0
        run_gate "$REF_FILE" "$PIKES_FILE" "$OUT" "$MANIFEST_PATH" "$BEHAVIOR_EVIDENCE_FILE" || _g_rc=$?
        _g_status="$(awk -F= '$1 == "status" { print $2; exit }' "$OUT/gate.txt" 2>/dev/null || true)"
        _g_reason="$(awk -F= '$1 == "reason" { print $2; exit }' "$OUT/gate.txt" 2>/dev/null || true)"
        _g_req="$(awk -F= '$1 == "required_total" { print $2; exit }' "$OUT/gate.txt" 2>/dev/null || true)"
        _g_rf="$(awk -F= '$1 == "required_failed" { print $2; exit }' "$OUT/gate.txt" 2>/dev/null || true)"
        _g_uc="$(awk -F= '$1 == "unclassified_rows" { print $2; exit }' "$OUT/gate.txt" 2>/dev/null || true)"
        _g_prov="$(awk -F= '$1 == "behavioral_provenance_evidence" { print $2; exit }' "$OUT/gate.txt" 2>/dev/null || true)"
        if [ "$_g_rc" = "0" ]; then
            receipt "mode=gate result=PASS required_total=${_g_req:-unknown} required_failed=${_g_rf:-unknown} unclassified=${_g_uc:-unknown} provenance=${_g_prov:-unknown}"
            exit 0
        fi
        receipt "mode=gate result=FAIL reason=${_g_reason:-unknown} required_total=${_g_req:-unknown} required_failed=${_g_rf:-unknown} unclassified=${_g_uc:-unknown} provenance=${_g_prov:-unknown}"
        exit 1
        ;;
    gate-self-test) run_gate_self_test ;;
    all) run_all ;;
esac
