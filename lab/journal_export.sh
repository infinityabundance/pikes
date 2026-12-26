#!/bin/sh
# Pikes lab journal export fixture (bounded, read-only, POSIX sh + awk).
#
# LAB FIXTURE, NOT A PRODUCTION PROTOCOL: this script consumes the authority's
# bounded redacted `diagnose` output (`pikes ctl diagnose` / `pikes diagnose`)
# and emits one compact JSON record per run. It is exercised offline in the
# bounded lab only; it is never a daemon and has no systemd/D-Bus dependency.
#
# Every field list (allowlist, numeric set, required set and JSON projection)
# is derived from the canonical Rust schema emitted by `pikes diagnose --schema`
# and passed with `--schema PATH`. There is no second hardcoded field list
# here; schema or input malformation fails with a nonzero exit and no record.
# Values are treated strictly as data and never evaluated by the shell.
set -eu

usage() {
    printf '%s\n' "usage: journal-export.sh --schema PATH [--input PATH] [--output PATH] [--max-input-bytes N] [--max-output-bytes N]"
}

die() {
    printf 'journal-export: %s\n' "$*" >&2
    exit 2
}

schema=""
input=""
output=""
max_input=8192
max_output=4096
while [ $# -gt 0 ]; do
    case "$1" in
        --schema)
            [ $# -ge 2 ] || die "--schema requires a path"
            schema="$2"; shift 2 ;;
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

[ -n "$schema" ] || die "--schema PATH is required (from pikes diagnose --schema)"
[ -r "$schema" ] || die "schema not readable: $schema"
case "$max_input" in ''|*[!0-9]*) die "--max-input-bytes must be numeric" ;; esac
case "$max_output" in ''|*[!0-9]*) die "--max-output-bytes must be numeric" ;; esac
[ "$max_input" -ge 1 ] || die "--max-input-bytes must be >= 1"
[ "$max_output" -ge 64 ] || die "--max-output-bytes must be >= 64"
if [ -n "$input" ] && [ ! -r "$input" ]; then
    die "input not readable: $input"
fi

AWK_PROGRAM='
function schema_fail(message) {
    print "journal-export: schema " message > "/dev/stderr"
    schema_error = 1
}

BEGIN {
    max_in = max_in + 0
    max_out = max_out + 0
    schema_ok = 0
    schema_end = 0
    schema_error = 0
    schema_fields = 0
    field_count_declared = ""
    expected_version = ""
    version_field = ""
    n_allowed = 0
    n_required = 0
    n_selected = 0
    while ((getline sline < schema_path) > 0) {
        if (sline == "ok") { schema_ok = 1; continue }
        if (sline == "end") { schema_end = 1; continue }
        if (sline == "") continue
        eq = index(sline, "=")
        if (eq == 0) { schema_fail("malformed line"); continue }
        sk = substr(sline, 1, eq - 1)
        sv = substr(sline, eq + 1)
        if (sk == "schema_version") {
            if (sv != "1") schema_fail("unsupported version")
        } else if (sk == "diagnose_version") {
            expected_version = sv
        } else if (sk == "max_diagnose_bytes") {
            if (sv !~ /^[0-9]+$/) schema_fail("invalid max bytes")
        } else if (sk == "version_field") {
            version_field = sv
        } else if (sk == "field_count") {
            if (sv !~ /^[0-9]+$/) { schema_fail("invalid field count"); continue }
            field_count_declared = sv + 0
        } else if (sk == "field") {
            n = split(sv, parts, ":")
            if (n != 4) { schema_fail("malformed field"); continue }
            name = parts[1]
            kind = parts[2]
            req = parts[3]
            exp_flag = parts[4]
            if (name == "" || (name in allowed)) {
                schema_fail("invalid or duplicate field")
                continue
            }
            if (kind != "numeric" && kind != "label") {
                schema_fail("invalid field kind")
                continue
            }
            if ((req != "0" && req != "1") || (exp_flag != "0" && exp_flag != "1")) {
                schema_fail("invalid field flags")
                continue
            }
            n_allowed++
            order_allowed[n_allowed] = name
            allowed[name] = 1
            if (kind == "numeric") numeric[name] = 1
            if (req == "1") {
                n_required++
                order_required[n_required] = name
            }
            if (exp_flag == "1") {
                n_selected++
                order_selected[n_selected] = name
            }
            schema_fields++
        } else {
            schema_fail("unknown key")
        }
    }
    close(schema_path)
    if (schema_error) exit 2
    if (!schema_ok || !schema_end) {
        print "journal-export: schema missing ok/end framing" > "/dev/stderr"
        exit 2
    }
    if (expected_version == "" || (expected_version !~ /^[0-9]+$/)) {
        print "journal-export: schema missing diagnose version" > "/dev/stderr"
        exit 2
    }
    if (version_field == "" || !(version_field in allowed)) {
        print "journal-export: schema missing version field" > "/dev/stderr"
        exit 2
    }
    if (field_count_declared == "" || field_count_declared != schema_fields) {
        print "journal-export: schema field count mismatch" > "/dev/stderr"
        exit 2
    }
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
    if (schema_error) { exit 2 }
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
    if (val[version_field] != expected_version) {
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
        awk -v schema_path="$schema" -v max_in="$max_input" -v max_out="$max_output" "$AWK_PROGRAM" "$input"
    else
        awk -v schema_path="$schema" -v max_in="$max_input" -v max_out="$max_output" "$AWK_PROGRAM"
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
