#!/bin/sh
# Verify the D240 consumer-level Hyprland IPC request inventory against the
# pinned Omarchy fixture. POSIX sh + awk only; no Python. Runs inside the
# bounded lab (the fixture lives at /usr/share/omarchy in the pinned image).
set -eu

ROOT="/usr/share/omarchy"
MANIFEST="${1:-/pikes/lab/compat-requirements/ipc-consumer-requests.tsv}"
FIELDS=13
fail=0
rows=0
citations=0
seen_ids=""

if [ ! -d "$ROOT" ]; then
    echo "ipc_consumer_audit: fixture missing at $ROOT"
    exit 1
fi
[ -f "$MANIFEST" ] || { echo "ipc_consumer_audit: manifest missing: $MANIFEST"; exit 1; }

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
    if [ "$id" = "id" ] && [ "$rows" -eq 0 ]; then
        continue
    fi
    syntax=$(printf '%s\n' "$line" | awk -F '\t' '{ print $2 }')
    provenance=$(printf '%s\n' "$line" | awk -F '\t' '{ print $3 }')
    if [ -z "$id" ] || [ -z "$syntax" ] || [ -z "$provenance" ]; then
        echo "ipc_consumer_audit: empty id/syntax/provenance at row $((rows + 1))"
        fail=1
    fi
    case " $seen_ids " in
        *" $id "*)
            echo "ipc_consumer_audit: duplicate id $id"
            fail=1
            ;;
    esac
    seen_ids="$seen_ids $id"
    rows=$((rows + 1))
    row_citations=0
    old_ifs=$IFS
    IFS=';'
    for raw in $provenance; do
        IFS=$old_ifs
        token=$(printf '%s' "$raw" | sed 's/^[[:space:]]*//; s/[[:space:]]*$//')
        case "$token" in
            runtime:*)
                row_citations=$((row_citations + 1))
                ;;
            "$ROOT/"*)
                spec=${token#"$ROOT/"}
                file=${spec%:*}
                lineno=${spec##*:}
                case "$lineno" in
                    ''|*[!0-9]*)
                        echo "ipc_consumer_audit: $id invalid line number in $token"
                        fail=1
                        continue
                        ;;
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
                row_citations=$((row_citations + 1))
                citations=$((citations + 1))
                ;;
            *)
                echo "ipc_consumer_audit: $id unrecognised provenance token: $token"
                fail=1
                ;;
        esac
        IFS=';'
    done
    IFS=$old_ifs
    if [ "$row_citations" -lt 1 ]; then
        echo "ipc_consumer_audit: $id has no verified provenance citation"
        fail=1
    fi
done < "$MANIFEST"

if [ "$fail" -ne 0 ]; then
    echo "ipc_consumer_audit rows=$rows citations=$citations verdict=FAIL"
    exit 1
fi
echo "ipc_consumer_audit rows=$rows citations=$citations verdict=PASS"
