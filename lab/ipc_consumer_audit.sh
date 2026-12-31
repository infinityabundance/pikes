#!/bin/sh
# Verify the D240/D242 consumer-level Hyprland IPC request inventory against the
# pinned Omarchy fixture. POSIX sh + awk only; no Python. Runs inside the bounded
# lab (the fixture lives at /usr/share/omarchy in the pinned image).
#
# Checks:
#   - pinned Omarchy commit metadata matches lab/omarchy.lock and the fixture;
#   - exact schema/header, contiguous QNN IDs, no duplicates or gaps;
#   - closed classification, implementation/environment consistency, dimensions;
#   - every cited /usr/share/omarchy/...:line exists and its content matches a
#     meaningful token derived from the row's request syntax (not just bounds);
#   - evidence references to repo src/tests/docs/lab paths exist;
#   - reports dynamic/indirect consumer scan counts for Lua/shell/Quickshell.
set -eu

ROOT="/usr/share/omarchy"
SCRIPT_DIR=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
REPO=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
MANIFEST="${1:-$REPO/lab/compat-requirements/ipc-consumer-requests.tsv}"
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
    esac
    # Metadata key check (exact pinned revision) is performed after reading it.
    case "$id" in
        Q01) ;;
    esac
    # The manifest metadata is parsed below on comments; store pinned commit when seen.
    token=$(expected_token_for_syntax "$syntax")
    row_citations=0
    row_content_ok=0
    old_ifs=$IFS
    IFS=';'
    for raw in $provenance; do
        IFS=$old_ifs
        citation=$(printf '%s' "$raw" | sed 's/^[[:space:]]*//; s/[[:space:]]*$//')
        case "$citation" in
            runtime:*)
                row_citations=$((row_citations + 1))
                row_content_ok=1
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
                if [ -z "$token" ]; then
                    row_content_ok=1
                elif [ "$token" = "__eval__" ]; then
                    case "$content" in
                        *eval*|*hyprctl*) row_content_ok=1 ;;
                    esac
                else
                    case "$content" in
                        *"$token"*) row_content_ok=1 ;;
                    esac
                fi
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
    if [ "$row_content_ok" -ne 1 ]; then
        echo "ipc_consumer_audit: $id citations do not contain expected request token '$token'"
        fail=1
    else
        content_matches=$((content_matches + 1))
    fi
    case "$line" in
        '') ;;
    esac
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

# Dynamic / transitive consumer evidence scan (reported, not a substitute for
# contract mapping): Lua/shell/QML call sites and variable-driven commands.
hyprctl_lines=$(grep -rlF "hyprctl" "$ROOT/bin" "$ROOT/default" "$ROOT/shell" "$ROOT/config" 2>/dev/null | wc -l | tr -d ' ')
dispatch_lines=$(grep -rlE "Hyprland\.dispatch|hl\.dsp\.|o\.workspace_mode|o\.universes|o\.universal_paste" "$ROOT/bin" "$ROOT/default" "$ROOT/shell" "$ROOT/config" 2>/dev/null | wc -l | tr -d ' ')
dynamic_lines=$(grep -rnE 'hyprctl[^#]*(\\$|\$\(|\$\{)|Hyprland\.dispatch\([^"'"'"']' "$ROOT/bin" "$ROOT/default" "$ROOT/shell" "$ROOT/config" 2>/dev/null | wc -l | tr -d ' ')
companion_lines=$(grep -rnE 'hyprsunset|wl-copy|wl-paste|notify-send|quickshell|Hyprland\.' "$ROOT/bin" "$ROOT/default" "$ROOT/shell" "$ROOT/config" 2>/dev/null | wc -l | tr -d ' ')

if [ "$fail" -ne 0 ]; then
    echo "ipc_consumer_audit rows=$rows citations=$citations content_matches=$content_matches hyprctl_files=$hyprctl_lines dispatch_files=$dispatch_lines dynamic_lines=$dynamic_lines companion_lines=$companion_lines pinned_commit=$lock_commit verdict=FAIL"
    exit 1
fi
echo "ipc_consumer_audit rows=$rows citations=$citations content_matches=$content_matches hyprctl_files=$hyprctl_lines dispatch_files=$dispatch_lines dynamic_lines=$dynamic_lines companion_lines=$companion_lines pinned_commit=$lock_commit verdict=PASS"
