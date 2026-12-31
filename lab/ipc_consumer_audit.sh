#!/bin/sh
# Verify the D240/D242 consumer-level Hyprland IPC request inventory against the
# pinned Omarchy fixture. POSIX sh + awk only; no Python. Runs inside the bounded
# lab (the fixture lives at /usr/share/omarchy in the pinned image).
#
# Checks:
#   - pinned Omarchy commit metadata matches lab/omarchy.lock and the fixture;
#   - exact schema/header, contiguous QNN IDs, no duplicates or gaps;
#   - closed classification, implementation/environment consistency, dimensions;
#   - every cited /usr/share/omarchy/...:line exists, is a non-comment consumer/
#     call line with a recognised marker (hyprctl, Hyprland, hl., o.) and at
#     least one citation per row matches the row's derived request token;
#   - every evidence reference is an existing src/tests/docs/lab path or
#     `working-day-court <scenario>` naming a scenario in
#     tests/working_day_court.rs (existence only; classification semantics are
#     still a human judgement and cannot be proved by this script);
#   - generates an explicit uncovered dynamic/transitive consumer report
#     (uncovered_dynamic / uncovered_companion counts and file:line candidates).
#     The report is informative by default; `--gate` or
#     PIKES_IPC_CENSUS_GATE=1 fails while uncovered candidates remain, to be
#     enabled once the exhaustive census reconciles every candidate.
set -eu

ROOT="/usr/share/omarchy"
SCRIPT_DIR=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
REPO=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
GATE="${PIKES_IPC_CENSUS_GATE:-0}"
MANIFEST="$REPO/lab/compat-requirements/ipc-consumer-requests.tsv"
for arg in "$@"; do
    case "$arg" in
        --gate) GATE=1 ;;
        *) MANIFEST="$arg" ;;
    esac
done
FIELDS=13
fail=0
rows=0
citations=0
content_matches=0
seen_ids=""
expected_index=1
pinned_commit=""
header_seen=0

if [ ! -d "$ROOT" ]; then
    echo "ipc_consumer_audit: fixture missing at $ROOT"
    exit 1
fi
[ -f "$MANIFEST" ] || { echo "ipc_consumer_audit: manifest missing: $MANIFEST"; exit 1; }
[ -f "$REPO/lab/omarchy.lock" ] || { echo "ipc_consumer_audit: lab/omarchy.lock missing"; exit 1; }

OUT="${PIKES_ARTIFACT_DIR:-/tmp}"
mkdir -p "$OUT"
REPORT="${PIKES_IPC_REPORT:-$OUT/ipc-consumer-uncovered.tsv}"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/ipc-audit.XXXXXX")
trap 'rm -rf "$WORK"' 0
TOKENS="$WORK/tokens.tsv"
CITED="$WORK/cited.tsv"
LOOKUP="$WORK/lookup.tsv"
DYNAMIC="$WORK/dynamic.raw"
COMPANION="$WORK/companion.raw"
UNCOVERED="$WORK/uncovered.tsv"
: > "$TOKENS"
: > "$CITED"
: > "$UNCOVERED"

lock_commit=$(awk -F= '$1=="omarchy_commit"{print $2}' "$REPO/lab/omarchy.lock" | head -n1)
[ -n "$lock_commit" ] || { echo "ipc_consumer_audit: omarchy_commit missing from lab/omarchy.lock"; exit 1; }
if [ -r /etc/pikes-lab-omarchy ]; then
    fixture_commit=$(awk '{print $2}' /etc/pikes-lab-omarchy | tr -d '()')
    if [ -n "$fixture_commit" ] && [ "$fixture_commit" != "$lock_commit" ]; then
        echo "ipc_consumer_audit: fixture commit $fixture_commit != lock $lock_commit"
        fail=1
    fi
fi

expected_token_for_syntax() {
    case "$1" in
        runtime:*) printf '%s\n' "" ;;
        j/*)
            _rest=${1#j/}
            printf '%s\n' "${_rest%% *}"
            ;;
        dispatch\ *)
            _rest=${1#dispatch }
            _token=${_rest%%(*}
            printf '%s\n' "${_token%% *}"
            ;;
        eval\ *)
            _rest=${1#eval }
            _token=${_rest%%(*}
            _token=${_token%% *}
            case "$_token" in
                hl.*|o.*) printf '%s\n' "$_token" ;;
                *) printf '%s\n' "__eval__" ;;
            esac
            ;;
        *)
            printf '%s\n' "${1%% *}"
            ;;
    esac
}

token_matches() {
    _content="$1"
    _token="$2"
    if [ -z "$_token" ]; then
        return 0
    fi
    if [ "$_token" = "__eval__" ]; then
        case "$_content" in
            *eval*|*hyprctl*) return 0 ;;
        esac
        return 1
    fi
    case "$_content" in
        *"$_token"*) return 0 ;;
    esac
    return 1
}

classify=""
impl=""
envv=""
while IFS= read -r line; do
    case "$line" in
        ''|'#'*) continue ;;
    esac
    count=$(printf '%s\n' "$line" | awk -F '\t' '{ print NF }')
    if [ "$count" != "$FIELDS" ]; then
        echo "ipc_consumer_audit: bad field count $count (want $FIELDS): $line"
        fail=1
        continue
    fi
    id=$(printf '%s\n' "$line" | awk -F '\t' '{ print $1 }')
    if [ "$id" = "id" ] && [ "$rows" -eq 0 ] && [ "$header_seen" -eq 0 ]; then
        header=$(printf '%s\n' "$line" | awk -F '\t' '{ print $0 }')
        expected_header=$(printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s' \
            id syntax provenance classification implementation environment \
            cli_parse response_format compositor_behavior lua_semantics \
            companion_integration evidence note)
        if [ "$header" != "$expected_header" ]; then
            echo "ipc_consumer_audit: unexpected header"
            fail=1
        fi
        header_seen=1
        continue
    fi
    [ "$header_seen" -eq 1 ] || { echo "ipc_consumer_audit: missing header before $id"; fail=1; }
    syntax=$(printf '%s\n' "$line" | awk -F '\t' '{ print $2 }')
    provenance=$(printf '%s\n' "$line" | awk -F '\t' '{ print $3 }')
    classify=$(printf '%s\n' "$line" | awk -F '\t' '{ print $4 }')
    impl=$(printf '%s\n' "$line" | awk -F '\t' '{ print $5 }')
    envv=$(printf '%s\n' "$line" | awk -F '\t' '{ print $6 }')
    evidence=$(printf '%s\n' "$line" | awk -F '\t' '{ print $12 }')
    note=$(printf '%s\n' "$line" | awk -F '\t' '{ print $13 }')
    want_id=$(printf 'Q%02d' "$expected_index")
    if [ "$id" != "$want_id" ]; then
        echo "ipc_consumer_audit: expected contract $want_id, found $id (missing/duplicate/unclassified)"
        fail=1
    fi
    expected_index=$((expected_index + 1))
    case " $seen_ids " in
        *" $id "*) echo "ipc_consumer_audit: duplicate id $id"; fail=1 ;;
    esac
    seen_ids="$seen_ids $id"
    rows=$((rows + 1))
    if [ -z "$syntax" ] || [ -z "$provenance" ] || [ -z "$evidence" ] || [ -z "$note" ]; then
        echo "ipc_consumer_audit: $id empty syntax/provenance/evidence/note"
        fail=1
    fi
    case "$classify" in
        "Verified parity"|Implemented|Partial|Missing|Unverified|"Not applicable") ;;
        "Environment blocked")
            [ "$envv" = "Environment blocked" ] || { echo "ipc_consumer_audit: $id Environment blocked mismatch"; fail=1; } ;;
        *) echo "ipc_consumer_audit: $id unknown/unclassified classification '$classify'"; fail=1 ;;
    esac
    case "$classify:$impl" in
        "Verified parity:Implemented"|"Implemented:Implemented"|"Partial:Partial"|"Missing:Missing"|"Not applicable:Not applicable") ;;
        "Unverified:Partial"|"Unverified:Missing"|"Unverified:Not applicable") ;;
        "Environment blocked:Implemented"|"Environment blocked:Partial"|"Environment blocked:Missing"|"Environment blocked:Not applicable") ;;
        *) echo "ipc_consumer_audit: $id inconsistent classification/implementation $classify/$impl"; fail=1 ;;
    esac
    case "$envv" in
        "Not applicable"|"Environment blocked") ;;
        *) echo "ipc_consumer_audit: $id unknown environment '$envv'"; fail=1 ;;
    esac
    for dim_index in 7 8 9 10 11; do
        dim=$(printf '%s\n' "$line" | awk -F '\t' -v n="$dim_index" '{ print $n }')
        case "$dim" in
            yes|partial|no|blocked|n/a) ;;
            *) echo "ipc_consumer_audit: $id invalid dimension $dim_index '$dim'"; fail=1 ;;
        esac
    done
    case "$evidence" in
        src/*|tests/*|docs/*|lab/*)
            epath=${evidence%% *}
            [ -e "$REPO/$epath" ] || { echo "ipc_consumer_audit: $id evidence path missing: $epath"; fail=1; } ;;
        "working-day-court "*)
            scenario=${evidence#working-day-court }
            scenario=${scenario%% *}
            case "$scenario" in
                ''|*[!A-Za-z0-9_]*)
                    echo "ipc_consumer_audit: $id invalid working-day-court scenario '$scenario'"; fail=1 ;;
                *)
                    grep -Fq "scenario=$scenario" "$REPO/tests/working_day_court.rs" \
                        || { echo "ipc_consumer_audit: $id unknown working-day-court scenario '$scenario'"; fail=1; } ;;
            esac ;;
        *)
            echo "ipc_consumer_audit: $id unrecognised/bypass evidence '$evidence'"; fail=1 ;;
    esac
    # Metadata key check (exact pinned revision) is performed after reading it.
    case "$id" in
        Q01) ;;
    esac
    # The manifest metadata is parsed below on comments; store pinned commit when seen.
    token=$(expected_token_for_syntax "$syntax")
    printf '%s\t%s\n' "$id" "$token" >> "$TOKENS"
    row_citations=0
    row_token_ok=0
    old_ifs=$IFS
    IFS=';'
    for raw in $provenance; do
        IFS=$old_ifs
        citation=$(printf '%s' "$raw" | sed 's/^[[:space:]]*//; s/[[:space:]]*$//')
        case "$citation" in
            runtime:*)
                row_citations=$((row_citations + 1))
                if token_matches "$citation" "$token"; then
                    row_token_ok=1
                fi
                ;;
            "$ROOT/"*)
                spec=${citation#"$ROOT/"}
                file=${spec%:*}
                lineno=${spec##*:}
                case "$lineno" in
                    ''|*[!0-9]*)
                        echo "ipc_consumer_audit: $id invalid line number in $citation"
                        fail=1
                        continue ;;
                esac
                if [ ! -f "$ROOT/$file" ]; then
                    echo "ipc_consumer_audit: $id missing cited file $ROOT/$file"
                    fail=1
                    continue
                fi
                total=$(wc -l < "$ROOT/$file" | tr -d ' ')
                if [ "$lineno" -lt 1 ] || [ "$lineno" -gt "$total" ]; then
                    echo "ipc_consumer_audit: $id cited line $lineno outside $ROOT/$file (lines=$total)"
                    fail=1
                    continue
                fi
                content=$(sed -n "${lineno}p" "$ROOT/$file")
                trimmed=$(printf '%s' "$content" | sed 's/^[[:space:]]*//')
                case "$trimmed" in
                    '#'*)
                        echo "ipc_consumer_audit: $id citation points at a comment line: $citation"
                        fail=1 ;;
                    '')
                        echo "ipc_consumer_audit: $id citation points at a blank line: $citation"
                        fail=1 ;;
                esac
                case "$content" in
                    *hyprctl*|*Hyprland*|*hl.*|*o.*) ;;
                    *) echo "ipc_consumer_audit: $id citation lacks consumer marker: $citation"; fail=1 ;;
                esac
                if token_matches "$content" "$token"; then
                    row_token_ok=1
                fi
                printf '%s:%s\n' "$file" "$lineno" >> "$CITED"
                row_citations=$((row_citations + 1))
                citations=$((citations + 1))
                ;;
            *)
                echo "ipc_consumer_audit: $id unrecognised provenance token: $citation"
                fail=1 ;;
        esac
        IFS=';'
    done
    IFS=$old_ifs
    if [ "$row_citations" -lt 1 ]; then
        echo "ipc_consumer_audit: $id has no verified provenance citation"
        fail=1
    fi
    if [ "$row_token_ok" -ne 1 ]; then
        echo "ipc_consumer_audit: $id citations do not contain expected request token '$token'"
        fail=1
    else
        content_matches=$((content_matches + 1))
    fi
done < "$MANIFEST"

# Read pinned commit metadata and compare with lock.
manifest_commit=$(awk -F= '/^#   pinned_omarchy_commit=/{print $2}' "$MANIFEST" | head -n1)
if [ -z "$manifest_commit" ] || [ "$manifest_commit" != "$lock_commit" ]; then
    echo "ipc_consumer_audit: manifest pinned_omarchy_commit='$manifest_commit' != lock '$lock_commit'"
    fail=1
fi
if [ "$header_seen" -ne 1 ]; then
    echo "ipc_consumer_audit: missing header"
    fail=1
fi
if [ "$rows" -lt 65 ]; then
    echo "ipc_consumer_audit: expected at least 65 consumer contracts, found $rows"
    fail=1
fi

# Build lookup of request tokens and exact cited file:line references.
{
    awk -F '\t' '{ print "T\t" $2 }' "$TOKENS"
    LC_ALL=C sort -u "$CITED" | awk '{ print "C\t" $0 }'
} > "$LOOKUP"

# Dynamic / transitive consumer evidence scan (reported, not a substitute for
# contract mapping): Lua/shell/QML call sites and variable-driven commands.
hyprctl_lines=$(grep -rlF "hyprctl" "$ROOT/bin" "$ROOT/default" "$ROOT/shell" "$ROOT/config" 2>/dev/null | wc -l | tr -d ' ')
dispatch_lines=$(grep -rlE "Hyprland\.dispatch|hl\.dsp\.|o\.workspace_mode|o\.universes|o\.universal_paste" "$ROOT/bin" "$ROOT/default" "$ROOT/shell" "$ROOT/config" 2>/dev/null | wc -l | tr -d ' ')

scan_candidates() {
    _pattern="$1"
    _out="$2"
    grep -rnE "$_pattern" "$ROOT/bin" "$ROOT/default" "$ROOT/shell" "$ROOT/config" 2>/dev/null \
        | sed "s#^$ROOT/##" \
        | awk '
            {
                line=$0
                i=index(line, ":")
                file=substr(line, 1, i-1)
                sub(/^[^:]*:[^:]*:/, "", line)
                trimmed=line
                sub(/^[[:space:]]+/, "", trimmed)
                if (trimmed == "" || trimmed ~ /^#/ || trimmed ~ /^\/\//) next
                if (file ~ /(^|\/)(i18n|agents)\// || file ~ /\.(json|md|toml|conf|hook)$/) next
                print $0
            }' \
        | LC_ALL=C sort -u > "$_out"
}

scan_candidates 'hyprctl[[:space:]]+[^#]*\$|Hyprland\.dispatch\([^"]' "$DYNAMIC"
scan_candidates 'hyprsunset|wl-copy|wl-paste|notify-send|quickshell' "$COMPANION"

reconcile() {
    _kind="$1"
    _raw="$2"
    awk -F '\t' -v kind="$_kind" '
        FNR == NR {
            if ($1 == "T") {
                if ($2 != "" && $2 != "__eval__") {
                    n++
                    toks[n] = $2
                }
            } else if ($1 == "C") {
                cited[$2] = 1
            }
            next
        }
        {
            line=$0
            i=index(line, ":")
            file=substr(line, 1, i-1)
            rest=substr(line, i+1)
            j=index(rest, ":")
            lineno=substr(rest, 1, j-1)
            content=substr(rest, j+1)
            covered=((file ":" lineno) in cited)
            if (!covered) {
                for (k = 1; k <= n; k++) {
                    if (index(content, toks[k]) > 0) {
                        covered=1
                        break
                    }
                }
            }
            if (!covered) print kind "\t" file "\t" lineno "\t" content
        }
    ' "$LOOKUP" "$_raw" >> "$UNCOVERED"
}

reconcile dynamic "$DYNAMIC"
reconcile companion "$COMPANION"
LC_ALL=C sort -u "$UNCOVERED" -o "$UNCOVERED"
dynamic_lines=$(wc -l < "$DYNAMIC" | tr -d ' ')
companion_lines=$(wc -l < "$COMPANION" | tr -d ' ')
uncovered_dynamic=$(awk -F '\t' '$1 == "dynamic" { c++ } END { print c + 0 }' "$UNCOVERED")
uncovered_companion=$(awk -F '\t' '$1 == "companion" { c++ } END { print c + 0 }' "$UNCOVERED")

mkdir -p "$(dirname "$REPORT")"
{
    printf '# D246 uncovered dynamic/transitive consumer candidates (generated by lab/ipc_consumer_audit.sh)\n'
    printf 'kind\tfile\tline\tcontent\n'
    cat "$UNCOVERED"
} > "$REPORT"

if [ "$GATE" = "1" ] && [ $((uncovered_dynamic + uncovered_companion)) -gt 0 ]; then
    echo "ipc_consumer_audit: census gate: uncovered_dynamic=$uncovered_dynamic uncovered_companion=$uncovered_companion report=$REPORT"
    fail=1
fi

if [ "$fail" -ne 0 ]; then
    echo "ipc_consumer_audit rows=$rows citations=$citations content_matches=$content_matches hyprctl_files=$hyprctl_lines dispatch_files=$dispatch_lines dynamic_lines=$dynamic_lines companion_lines=$companion_lines uncovered_dynamic=$uncovered_dynamic uncovered_companion=$uncovered_companion report=$REPORT pinned_commit=$lock_commit verdict=FAIL"
    exit 1
fi
echo "ipc_consumer_audit rows=$rows citations=$citations content_matches=$content_matches hyprctl_files=$hyprctl_lines dispatch_files=$dispatch_lines dynamic_lines=$dynamic_lines companion_lines=$companion_lines uncovered_dynamic=$uncovered_dynamic uncovered_companion=$uncovered_companion report=$REPORT pinned_commit=$lock_commit verdict=PASS"
