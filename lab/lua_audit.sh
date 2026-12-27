#!/bin/sh
# Pinned Omarchy Hyprland Lua API audit (runs inside the bounded lab container,
# offline, read-only pinned fixture). Evaluates the unmodified pinned Omarchy
# config with real system Lua 5.5.1 and the bounded recording shim, then prints
# measured counts. POSIX sh + awk only; no Python.
set -eu

OUT="${PIKES_ARTIFACT_DIR:-/lab/out}"
mkdir -p "$OUT"
WORK=/tmp/lua-audit
rm -rf "$WORK"
mkdir -p "$WORK/home/.config" "$WORK/home/.local/state" "$WORK/run"
cp -r /usr/share/omarchy/config/hypr "$WORK/home/.config/hypr"
SHIM="${PIKES_LUA_SHIM:-/pikes/src/compat_adapter/hl_shim.lua}"
CFG="$WORK/home/.config/hypr/hyprland.lua"
LOG="$OUT/lua-audit.log"
SUMMARY="$OUT/lua-audit-summary.txt"

LUA_VERSION=$(lua -v 2>&1 | head -n1)
echo "lua_binary=$(command -v lua)" > "$SUMMARY"
echo "lua_version=$LUA_VERSION" >> "$SUMMARY"

if HOME="$WORK/home" \
   XDG_CONFIG_HOME="$WORK/home/.config" \
   XDG_STATE_HOME="$WORK/home/.local/state" \
   XDG_RUNTIME_DIR="$WORK/run" \
   OMARCHY_PATH=/usr/share/omarchy \
   PATH="/usr/share/omarchy/bin:$PATH" \
   PIKES_LUA_CONFIG_MODE=discovery \
   lua "$SHIM" "$CFG" "$LOG"; then
    echo "lua_exit=0" >> "$SUMMARY"
else
    echo "lua_exit=nonzero" >> "$SUMMARY"
fi

# Trusted live-config mode (external adapter mode): read-mode io.popen is
# bounded and executes; discovery/audit mode above must deny without running.
TRUSTED_LOG="$OUT/lua-audit-trusted.log"
if HOME="$WORK/home" \
   XDG_CONFIG_HOME="$WORK/home/.config" \
   XDG_STATE_HOME="$WORK/home/.local/state" \
   XDG_RUNTIME_DIR="$WORK/run" \
   OMARCHY_PATH=/usr/share/omarchy \
   PATH="/usr/share/omarchy/bin:$PATH" \
   PIKES_LUA_CONFIG_MODE=trusted \
   lua "$SHIM" "$CFG" "$TRUSTED_LOG"; then
    echo "trusted_lua_exit=0" >> "$SUMMARY"
else
    echo "trusted_lua_exit=nonzero" >> "$SUMMARY"
fi

status=$(awk -F'\t' '$1 == "status" { print $2 }' "$LOG")
echo "load_status=$status" >> "$SUMMARY"
awk -F'\t' '$1 == "error" { print "load_error=" $2 }' "$LOG" >> "$SUMMARY"
awk -F'\t' '$1 == "records" { print "records=" $2 }' "$LOG" >> "$SUMMARY"
awk -F'\t' '$1 == "bind_calls" { print "bind_calls=" $2 }' "$LOG" >> "$SUMMARY"
awk -F'\t' '$1 == "overflow" { print "overflow=" $2 }' "$LOG" >> "$SUMMARY"
tawk_status=$(awk -F'\t' '$1 == "status" { print $2 }' "$TRUSTED_LOG")
tawk_records=$(awk -F'\t' '$1 == "records" { print $2 }' "$TRUSTED_LOG")
tawk_binds=$(awk -F'\t' '$1 == "bind_calls" { print $2 }' "$TRUSTED_LOG")
tawk_popen=$(awk -F'\t' '$1 == "count" && $2 == "io.popen" { print $3 }' "$TRUSTED_LOG")
tawk_exec=$(awk -F'\t' '$1 == "count" && $2 == "io.popen_exec" { print $3 }' "$TRUSTED_LOG")
tawk_deny=$(awk -F'\t' '$1 == "count" && $2 == "io.popen_denied" { print $3 }' "$TRUSTED_LOG")
printf 'trusted_load_status=%s\n' "${tawk_status:-missing}" >> "$SUMMARY"
printf 'trusted_records=%s\n' "${tawk_records:-0}" >> "$SUMMARY"
printf 'trusted_bind_calls=%s\n' "${tawk_binds:-0}" >> "$SUMMARY"
printf 'trusted_host_io_popen=%s trusted_host_io_popen_exec=%s trusted_host_io_popen_denied=%s\n' "${tawk_popen:-0}" "${tawk_exec:-0}" "${tawk_deny:-0}" >> "$SUMMARY"

echo "== static source token inventory (grep, whole pinned config/default hypr) ==" >> "$SUMMARY"
cd /usr/share/omarchy
grep -rhoE 'hl\.[A-Za-z_][A-Za-z0-9_]*' config/hypr default/hypr | sort -u > "$OUT/lua-static-hl-functions.txt"
grep -rhoE 'hl\.[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)?' config/hypr default/hypr | sort -u > "$OUT/lua-static-hl-tokens.txt"
printf 'static_hl_function_names=%s\n' "$(wc -l < "$OUT/lua-static-hl-functions.txt" | tr -d ' ')" >> "$SUMMARY"
printf 'static_hl_tokens=%s\n' "$(wc -l < "$OUT/lua-static-hl-tokens.txt" | tr -d ' ')" >> "$SUMMARY"
awk '{ print "static_hl_function " $0 }' "$OUT/lua-static-hl-functions.txt" >> "$SUMMARY"
for pat in 'os.execute' 'io.popen' 'os.remove' 'io.open' 'dofile' 'loadfile' 'load(' 'require' 'package.' 'pcall'; do
    n=$(grep -rhoF -- "$pat" config/hypr default/hypr | wc -l | tr -d ' ')
    printf 'static_construct %s=%s\n' "$pat" "$n" >> "$SUMMARY"
done
cd /pikes

echo "== bind classes ==" >> "$SUMMARY"
awk -F'\t' '$1 == "bind" { print $4 }' "$LOG" | sort | uniq -c | sort -rn | while read -r n c; do
    printf 'bind_class %s %s\n' "$c" "$n" >> "$SUMMARY"
done

echo "== native bindings ==" >> "$SUMMARY"
awk -F'\t' '$1 == "bind" && $4 == "native" { print "native_bind keys=" $2 " action=" $5 " desc=" $3 }' "$LOG" | sort >> "$SUMMARY"

echo "== unsupported reasons ==" >> "$SUMMARY"
awk -F'\t' '$1 == "bind" && $4 == "unsupported" { print $5 }' "$LOG" \
    | sed 's/:.*//' | sort | uniq -c | sort -rn \
    | while read -r n c; do printf 'unsupported_bind %s %s\n' "$c" "$n" >> "$SUMMARY"; done

echo "== hl API call counts ==" >> "$SUMMARY"
awk -F'\t' '$1 == "count" && ($2 ~ /^hl\./ || $2 ~ /^count$/) { print $2 "=" $3 }' "$LOG" \
    | awk -F= '$1 ~ /^hl\./ && $1 !~ /^hl\.dsp\.window\.|^hl\.dsp\.workspace\.|^hl\.dsp\.group\./ { print }' \
    | sort >> "$SUMMARY"

echo "== hl.dsp groups ==" >> "$SUMMARY"
awk -F'\t' '$1 == "count" && $2 ~ /^hl\.dsp\./ {
    n = split($2, a, ".");
    key = (n >= 4) ? a[3] "." a[4] : a[3];
    sum[key] += $3
} END { for (k in sum) print "dsp_group " k "=" sum[k] }' "$LOG" | sort >> "$SUMMARY"

echo "== callbacks/events registered (not executed) ==" >> "$SUMMARY"
awk -F'\t' '$1 == "event" && $2 == "on" { print $3 }' "$LOG" | sort | uniq -c | sort -rn \
    | while read -r n c; do printf 'event_callback %s %s\n' "$c" "$n" >> "$SUMMARY"; done

echo "== host side-effect denials ==" >> "$SUMMARY"
for kind in io.popen os.execute os.remove io.open write; do
    n=$(awk -F'\t' -v k="$kind" '$1 == "count" && $2 == k { print $3 }' "$LOG")
    [ -n "$n" ] || n=0
    if [ "$kind" = "io.open" ]; then
        w=$(awk -F'\t' '$1 == "event" && $2 == "io.open" && $4 ~ /[wa+]/ { c++ } END { print c + 0 }' "$LOG")
        printf 'host_io_open_total=%s host_io_open_write_attempts=%s\n' "$n" "$w" >> "$SUMMARY"
    else
        printf 'host_%s=%s\n' "$(printf '%s' "$kind" | tr '.' '_')" "$n" >> "$SUMMARY"
    fi
done
awk -F'\t' '$1 == "event" && $2 == "io.popen" { print "popen_attempt " $3 }' "$LOG" >> "$SUMMARY"
awk -F'\t' '$1 == "event" && $2 == "io.popen" { print "trusted_popen_exec " $3 }' "$TRUSTED_LOG" >> "$SUMMARY"
awk -F'\t' '$1 == "count" && $2 == "io.popen_denied" { print "host_io_popen_denied=" $3 }' "$LOG" >> "$SUMMARY"
awk -F'\t' '$1 == "event" && $2 == "os.execute" { print "execute_attempt " $3 }' "$LOG" >> "$SUMMARY"
awk -F'\t' '$1 == "event" && $2 == "os.remove" { print "remove_attempt " $3 }' "$LOG" >> "$SUMMARY"

echo "== env reads ==" >> "$SUMMARY"
awk -F'\t' '$1 == "event" && $2 == "os.getenv" { print $3 }' "$LOG" | sort | uniq -c | sort -rn \
    | while read -r n c; do printf 'getenv %s %s\n' "$c" "$n" >> "$SUMMARY"; done

echo "== required modules ==" >> "$SUMMARY"
awk -F'\t' '$1 == "event" && $2 == "require" { print $3 }' "$LOG" | sort -u \
    | while read -r m; do printf 'require %s\n' "$m" >> "$SUMMARY"; done

cat "$SUMMARY"
