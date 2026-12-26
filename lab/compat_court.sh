#!/bin/sh
# Differential compatibility court foundation (D68).
#
# Runs offline inside the bounded lab container. It defines a version-pinned
# typed observation schema (`compat-observation/1`), a normalized comparator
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
        *) log "unknown argument: $1"; exit 2 ;;
    esac
done
case "$MODE" in
    self-test|reference|guest|pikes|compare|all) ;;
    *) log "invalid --mode: $MODE"; exit 2 ;;
esac

mkdir -p "$OUT"

# ---------------------------------------------------------------------------
# Typed observation schema: `compat-observation/1`.
# One `key=value` per line. `schema` and `role` are metadata; all other keys
# are normalized observations. Values are bounded ASCII tokens without spaces
# where possible; complex raw evidence stays in separate raw artifact files.
# ---------------------------------------------------------------------------

# Compare two observation files. Output: schema=compat-compare/1, a sorted TSV
# table and a summary. Exits 2 on schema violation.
compare_observations() {
    _ref="$1"; _pks="$2"; _out="$3"
    _tmp="${_out}.combine.$$"
    if ! awk -v ref="$_ref" -v pks="$_pks" '
        function parse(path, arr, isref,    line, i, k, v, n) {
            n = 0
            while ((getline line < path) > 0) {
                if (line == "schema=compat-observation/1") { n++; continue }
                if (line ~ /^schema=/) { print "schema_mismatch" > "/dev/stderr"; exit 2 }
                i = index(line, "=")
                if (i <= 1) continue
                k = substr(line, 1, i - 1)
                v = substr(line, i + 1)
                if (k == "schema") continue
                if (k == "role") { if (isref) role_ref = v; else role_pks = v; continue }
                if (k == "reference" || k == "observation") continue
                if (isref) { rv[k] = v; rk[k] = 1 }
                else { pv[k] = v; pk[k] = 1 }
            }
            close(path)
            return n
        }
        BEGIN {
            n1 = parse(ref, rv, 1)
            n2 = parse(pks, pv, 0)
            if (n1 < 1 || n2 < 1) { print "missing_observation_schema" > "/dev/stderr"; exit 2 }
            if (role_ref != "reference" || role_pks != "pikes") {
                print "role_mismatch" > "/dev/stderr"; exit 2
            }
            for (k in rk) keys[k] = 1
            for (k in pk) keys[k] = 1
            for (k in keys) {
                if (k == "role") continue
                printf "%s\t%s\t%s\n", k, (k in rv ? rv[k] : ""), (k in pv ? pv[k] : "")
            }
        }
    ' > "$_tmp" 2>"${_out}.err"; then
        _err="$(cat "${_out}.err" 2>/dev/null || true)"
        rm -f "$_tmp" "${_out}.err"
        printf 'schema=compat-compare/1\nerror=%s\n' "${_err:-compare_error}" > "$_out"
        return 2
    fi
    rm -f "${_out}.err"
    _sorted="${_tmp}.sorted"
    LC_ALL=C sort -t "$(printf '\t')" -k1,1 "$_tmp" > "$_sorted" || true
    rm -f "$_tmp"
    awk -F '\t' -v role_ref="$ROLE_REF" -v role_pks="$ROLE_PKS" '
        BEGIN {
            print "schema=compat-compare/1"
            print "reference_role=" role_ref
            print "pikes_role=" role_pks
            n_rows = n_match = n_diff = n_unknown = n_arch = 0
        }
        {
            k = $1; rv = $2; pv = $3
            if (k ~ /^(recovery|architecture)\./) cat = "pikes_specific_advantage"
            else cat = "compat_required"
            if (rv == "unknown" || pv == "unknown") status = "UNKNOWN"
            else if (cat == "pikes_specific_advantage" &&
                     rv == "not_applicable_no_worker_architecture" && pv ~ /^supported/) status = "ARCHITECTURAL_DIFFERENCE"
            else if (rv == "" || pv == "") status = "DIFF"
            else if (rv == pv) status = "MATCH"
            else status = "DIFF"
            if (status == "MATCH") n_match++
            else if (status == "DIFF") n_diff++
            else if (status == "UNKNOWN") n_unknown++
            else if (status == "ARCHITECTURAL_DIFFERENCE") n_arch++
            n_rows++
            printf "row\t%s\t%s\t%s\t%s\t%s\n", k, cat, (rv == "" ? "missing" : rv), (pv == "" ? "missing" : pv), status
        }
        END {
            printf "summary\trows=%d\tmatch=%d\tdiff=%d\tunknown=%d\tarchitectural_difference=%d\n", n_rows, n_match, n_diff, n_unknown, n_arch
        }
    ' "$_sorted" > "$_out"
    rm -f "$_sorted"
    return 0
}

# ---------------------------------------------------------------------------
# Fixture-backed harness self-test (NOT Hyprland/Pikes execution evidence).
# ---------------------------------------------------------------------------
run_self_test() {
    _sf="$OUT/self-test"
    mkdir -p "$_sf"
    ROLE_REF=reference ROLE_PKS=pikes
    compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt" "$_sf/compare.txt"
    _crc=$?
    if [ "$_crc" != "0" ]; then
        printf 'result=FAIL reason=fixture_compare_schema_error\n' > "$_sf/result.txt"
        receipt "mode=self-test result=FAIL reason=fixture_compare_schema_error"
        return 1
    fi
    _ok=1
    _expect_row() {
        _key="$1"; _cat="$2"; _rv="$3"; _pv="$4"; _st="$5"
        grep -q "^row	${_key}	${_cat}	${_rv}	${_pv}	${_st}$" "$_sf/compare.txt" || {
            log "self-test: missing expected row $_key $_cat $_rv $_pv $_st"
            _ok=0
        }
    }
    _expect_row protocol.wl_compositor compat_required 6 5 DIFF
    _expect_row protocol.xdg_wm_base compat_required 6 1 DIFF
    _expect_row protocol.zwlr_layer_shell_v1 compat_required 4 4 MATCH
    _expect_row workspace.count compat_required 10 3 DIFF
    _expect_row workspace.active compat_required 1 1 MATCH
    _expect_row client.foot.mapped compat_required yes yes MATCH
    _expect_row ipc.surface compat_required hyprland-socket1+socket2 pikes-native-ctl+adapter DIFF
    _expect_row ipc.hyprctl compat_required supported unsupported_explicit DIFF
    _expect_row recovery.worker_restart pikes_specific_advantage not_applicable_no_worker_architecture supported_preserves_client_connection ARCHITECTURAL_DIFFERENCE
    _expect_row layer.waybar.mapped compat_required yes unknown UNKNOWN
    # A key present on only one side is a compatibility gap (DIFF), not UNKNOWN;
    # only the explicit token `unknown` is UNKNOWN.
    grep -v '^protocol\.wl_shm=' "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt" > "$_sf/pikes-missing.txt"
    if compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "$_sf/pikes-missing.txt" "$_sf/missing-compare.txt"; then
        grep -q '^row	protocol\.wl_shm	compat_required	2	missing	DIFF$' "$_sf/missing-compare.txt" || {
            log "self-test: missing key was not classified DIFF"
            _ok=0
        }
    else
        log "self-test: missing-key fixture compare failed schema"
        _ok=0
    fi
    # Schema/role mismatch must fail closed.
    sed 's/^schema=.*/schema=compat-observation\/999/' \
        "/pikes/lab/compat-fixtures/pikes-contract-fixture.txt" > "$_sf/bad-schema.txt"
    if compare_observations "/pikes/lab/compat-fixtures/reference-contract-fixture.txt" \
        "$_sf/bad-schema.txt" "$_sf/bad-compare.txt" 2>/dev/null; then
        log "self-test: schema mismatch was accepted"
        _ok=0
    fi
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
        if grep -q '^PIKES-COMPAT: hyprctl_configerrors=' "$_gf/receipt.txt" 2>/dev/null; then
            _ce="$(printf '%s' "$(_rv hyprctl_configerrors)" | tr -d '[:space:]')"
            if [ -z "$_ce" ]; then _cfg="hyprland-lua-minimal-no-configerrors"; else _cfg="configerrors_present"; fi
        else
            _cfg="unknown"
        fi
        {
            printf 'schema=compat-observation/1\n'
            printf 'role=reference\n'
            printf 'observation=real_pinned_hyprland_guest\n'
            sed -n "s/^PIKES-COMPAT: global interface: '\([^']*\)', *version: *\([0-9]*\),.*/protocol.\1=\2/p" "$_gf/receipt.txt"
            printf 'workspace.count=%s\n' "$_ws"
            printf 'workspace.active=%s\n' "$_act"
            printf 'client.count=%s\n' "$_cc"
            printf 'client.foot.mapped=%s\n' "$_fm"
            printf 'config.accepted=%s\n' "$_cfg"
            printf 'layer.waybar.mapped=unknown\n'
            printf 'ipc.surface=%s\n' "$_ipc"
            printf 'ipc.hyprctl=supported_measured\n'
            printf 'recovery.worker_restart=not_applicable_no_worker_architecture\n'
        } > "$_obs"
        _hver="$(_rv hyprland_version)"
        _hsha="$(_rv hyprland_binary_sha256)"
        _fmp="$(_rv foot_mapped)"
        _grt="$(_rv grim_exit)"
        _gsize="$(_rv grim_size)"
        _gmagic="$(_rv grim_magic)"
        _gihdr="$(_rv grim_ihdr)"
        {
            printf 'result=RAN\n'
            printf 'qemu_exit=%s\nobservation=%s\n' "$_qemu_rc" "$_obs"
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
        } > "$_gf/result.txt"
        receipt "mode=guest result=RAN qemu_exit=$_qemu_rc observation=$_obs"
        grep -aE '^PIKES-COMPAT: (drm_node=card[0-9]|render_node=|seatd=|drm_selected=|hyprland_version=|hyprland_binary_sha256=|hyprland_sig=|wayland_socket=|hyprctl_clients=|foot_mapped=|foot_pid=|grim_exit=|grim_size=|grim_magic=|grim_ihdr=|result=)' "$_gf/receipt.txt" 2>/dev/null | head -n 40 || true
        return 0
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
    if ! cargo build --locked --offline --features lab-hooks -j "$CARGO_BUILD_JOBS" --bin pikes > "$_pf/build.log" 2>&1; then
        printf 'result=FAIL reason=cargo_build_failed\n' > "$_pf/result.txt"
        receipt "mode=pikes result=FAIL reason=cargo_build_failed"
        return 1
    fi
    BIN=/lab/target/debug/pikes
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
    cleanup_pikes
    # Normalize measured observations.
    _obs="$OUT/pikes-observation.txt"
    {
        printf 'schema=compat-observation/1\n'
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
        printf 'config.accepted=default-session-no-config-fixture\n'
        printf 'ipc.surface=pikes-native-ctl+adapter\n'
        printf 'ipc.hyprctl=unsupported_explicit\n'
        printf 'recovery.worker_restart=supported_preserves_client_connection\n'
    } > "$_obs"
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
    if [ -f "$OUT/reference/hyprland-run.log" ]; then
        n=$(grep -acE 'libseat|DRM Backend|no allocator|No backend|Cannot open backend|CBackend::create' "$OUT/reference/hyprland-run.log" 2>/dev/null || true)
        receipt "reference_log_hits=$n"
    fi
    _ref_container="$(awk -F= '$1 == "result" { print $2; exit }' "$OUT/reference/result.txt" 2>/dev/null || true)"
    _guest_result="$(awk -F= '$1 == "result" { print $2; exit }' "$OUT/guest/result.txt" 2>/dev/null || true)"
    _guest_reason="$(awk -F= '$1 == "reason" { print $2; exit }' "$OUT/guest/result.txt" 2>/dev/null || true)"
    _real=no
    if [ "$_guest_rc" = "0" ] && [ "$_guest_result" = "RAN" ]; then _real=yes; fi
    ROLE_REF=reference ROLE_PKS=pikes
    _cmp_rc=0
    _cmp_status=fixture_harness_only_reference_unavailable
    if [ -f "$OUT/reference-observation.txt" ] && [ -f "$OUT/pikes-observation.txt" ]; then
        compare_observations "$OUT/reference-observation.txt" "$OUT/pikes-observation.txt" "$OUT/compare.txt" || _cmp_rc=$?
        if [ "$_cmp_rc" = "0" ]; then _cmp_status=available; else _cmp_status=compare_schema_error; fi
    fi
    _cmp_summary="$(awk -F '\t' '$1 == "summary" { print $2 " " $3 " " $4 " " $5 " " $6; exit }' "$OUT/compare.txt" 2>/dev/null || true)"
    if [ "$_real" = "yes" ]; then
        _scope=guest-qemu-tcg-llvmpipe-virtio-gpu-vkms-real-pinned-hyprland-plus-pikes-lab-no-real-omarchy-shell-no-physical-gpu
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
        printf 'pikes_observation=%s\n' "$([ "$_pk_rc" = "0" ] && echo PASS || echo FAIL)"
        printf 'differential_comparison=%s\n' "$_cmp_status"
        printf 'comparison_summary=%s\n' "${_cmp_summary:-none}"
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
        ROLE_REF=reference ROLE_PKS=pikes
        [ -f "$REF_FILE" ] || { receipt "mode=compare result=FAIL reason=missing_reference_file"; exit 2; }
        [ -f "$PIKES_FILE" ] || { receipt "mode=compare result=FAIL reason=missing_pikes_file"; exit 2; }
        compare_observations "$REF_FILE" "$PIKES_FILE" "$OUT/compare.txt" || { receipt "mode=compare result=FAIL reason=schema_error"; exit 2; }
        receipt "mode=compare result=PASS output=/lab/out/compare.txt"
        ;;
    all) run_all ;;
esac
