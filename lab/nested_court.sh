#!/bin/sh
# Offline bounded QEMU TCG guest nested presenter court inside the lab
# container. Runs the pinned unmodified parent Hyprland 0.57.2 on virtio-gpu
# (1280x720, llvmpipe), real uinput virtual keyboard/pointer devices, the
# current Pikes binary built with the non-default `nested-court` feature (which
# includes `nested-presenter`), and the guest-side Rust court coordinator.
# No host device, host display socket, network or physical GPU is used.
set -eu

. /pikes/lab/manifest.env

OUT=/lab/out
GUEST=/lab/guest
SERIAL="$OUT/serial.log"
SERIAL_MAX_BYTES=6291456
SEED="${PIKES_GUEST_NESTED_SEED:-20261225}"
MAX_SECONDS="${PIKES_GUEST_NESTED_MAX_SECONDS:-420}"
while [ $# -gt 0 ]; do
    case "$1" in
        --seed) [ $# -ge 2 ] || { echo "--seed requires a value" >&2; exit 2; }; SEED="$2"; shift 2 ;;
        --max-seconds) [ $# -ge 2 ] || { echo "--max-seconds requires a value" >&2; exit 2; }; MAX_SECONDS="$2"; shift 2 ;;
        *) echo "unknown nested-court argument: $1" >&2; exit 2 ;;
    esac
done
for _v in "$SEED" "$MAX_SECONDS"; do
    case "$_v" in ''|*[!0-9]*) echo "nested-court numeric argument expected: $_v" >&2; exit 2 ;; esac
done

log() { printf 'nested-court-inner: %s\n' "$*"; }
fail() {
    printf 'PIKES-NESTED-CONTAINER: status=HARNESS_FAIL reason=%s\n' "$*"
    printf 'nested-court-inner: FAIL: %s\n' "$*" >&2
    exit 2
}

mkdir -p "$OUT"
[ -f /pikes/lab/guest.lock ] || fail "missing /pikes/lab/guest.lock"
[ -f /pikes/lab/hyprland.lock ] || fail "missing /pikes/lab/hyprland.lock"

lock_val() {
    awk -F= -v k="$1" '$1 == k { sub(/^[^=]*=/, ""); print; exit }' "$2"
}
for pair in \
    "kernel_image_sha256:vmlinuz" \
    "initramfs_sha256:initramfs.cpio.zst" \
    "kernel_config_sha256:kernel-config.txt"
do
    field="${pair%%:*}"; file="${pair#*:}"
    [ -s "$GUEST/$file" ] || fail "missing guest artifact $GUEST/$file"
    want="$(lock_val "$field" /pikes/lab/guest.lock)"
    got="$(sha256sum "$GUEST/$file" | awk '{print $1}')"
    [ "$got" = "$want" ] || fail "guest artifact $file hash mismatch"
done
[ -s "$GUEST/vmlinuz" ] || fail "vmlinuz missing"
command -v qemu-system-x86_64 >/dev/null 2>&1 || fail "qemu-system-x86_64 not present"
_hypr_want="$(lock_val hyprland_binary_sha256 /pikes/lab/hyprland.lock)"
_hypr_got="$(sha256sum /usr/bin/Hyprland 2>/dev/null | awk '{print $1}')"
[ -n "$_hypr_want" ] && [ "$_hypr_got" = "$_hypr_want" ] || fail "Hyprland binary hash mismatch"
qemu_version="$(qemu-system-x86_64 --version | head -n1)"
dev_kvm="$( [ -e /dev/kvm ] && echo present || echo absent )"
log "qemu: $qemu_version; /dev/kvm=$dev_kvm; accel=tcg; mem=$PIKES_GUEST_COMPAT_MEMORY cpus=$PIKES_GUEST_CPUS"

log "building current pikes nested-court binary + external Lua adapter (offline, locked)"
build_start="$(date +%s)"
if ! cargo build --locked --offline -j "$CARGO_BUILD_JOBS" --features nested-court,lab-hooks \
        --bin pikes --bin pikes-compat-lua > "$OUT/cargo-build.log" 2>&1; then
    cat "$OUT/cargo-build.log" >&2
    fail "cargo build --features nested-court failed"
fi
build_s=$(( $(date +%s) - build_start ))
PIKES_BIN=/lab/target/debug/pikes
ADAPTER_BIN=/lab/target/debug/pikes-compat-lua
[ -x "$PIKES_BIN" ] || fail "built nested-court binary missing"
[ -x "$ADAPTER_BIN" ] || fail "built pikes-compat-lua binary missing"
FEATURE_BIN_UNSTRIPPED="$(stat -c %s "$PIKES_BIN")"
FEATURE_BIN_STRIPPED="$FEATURE_BIN_UNSTRIPPED"
if command -v strip >/dev/null 2>&1; then
    cp "$PIKES_BIN" "$OUT/pikes-nested-stripped"
    if strip "$OUT/pikes-nested-stripped" 2>/dev/null; then
        FEATURE_BIN_STRIPPED="$(stat -c %s "$OUT/pikes-nested-stripped")"
    fi
    rm -f "$OUT/pikes-nested-stripped"
fi
log "feature binary (debug nested-court+lab-hooks) unstripped=$FEATURE_BIN_UNSTRIPPED stripped=$FEATURE_BIN_STRIPPED"

HTTP_RUNTIME="$OUT/runtime"
rm -rf "$HTTP_RUNTIME"
trap 'rm -rf "$HTTP_RUNTIME"' EXIT
mkdir -p "$HTTP_RUNTIME/lib" "$HTTP_RUNTIME/bin" "$HTTP_RUNTIME/dri" "$HTTP_RUNTIME/gbm" \
    "$HTTP_RUNTIME/glvnd" "$HTTP_RUNTIME/share" "$HTTP_RUNTIME/omarchy"
chmod 755 "$HTTP_RUNTIME" "$HTTP_RUNTIME"/*

stage_lib_closure() {
    _bin="$1"; _dst="$2"
    [ -x "$_bin" ] || return 1
    _ldd="$(mktemp)"
    ldd "$_bin" > "$_ldd" 2>/dev/null || true
    while IFS= read -r _line; do
        case "$_line" in
            *"=> /"*) _p="$(printf '%s' "$_line" | awk '{print $3}')" ;;
            /*) _p="$(printf '%s' "$_line" | awk '{print $1}')" ;;
            *) continue ;;
        esac
        [ -f "$_p" ] || continue
        cp -L "$_p" "$_dst/$(basename "$_p")" 2>/dev/null || true
    done < "$_ldd"
    rm -f "$_ldd"
    cp -L "$_bin" "$_dst/$(basename "$_bin")" 2>/dev/null || true
}

# Current Pikes binaries + external adapter + pinned Lua interpreter.
stage_lib_closure "$PIKES_BIN" "$HTTP_RUNTIME/bin" || fail "stage pikes"
if [ -f "$HTTP_RUNTIME/bin/pikes" ]; then mv "$HTTP_RUNTIME/bin/pikes" "$HTTP_RUNTIME/pikes-bin"; fi
stage_lib_closure "$ADAPTER_BIN" "$HTTP_RUNTIME/bin" || fail "stage pikes-compat-lua"
if [ -f "$HTTP_RUNTIME/bin/pikes-compat-lua" ]; then mv "$HTTP_RUNTIME/bin/pikes-compat-lua" "$HTTP_RUNTIME/pikes-compat-lua"; fi
_lua_bin="$(command -v lua 2>/dev/null || command -v lua5.5 2>/dev/null || true)"
if [ -n "$_lua_bin" ] && [ -x "$_lua_bin" ]; then
    stage_lib_closure "$_lua_bin" "$HTTP_RUNTIME/bin" || true
    if [ -f "$HTTP_RUNTIME/bin/$(basename "$_lua_bin")" ]; then
        mv "$HTTP_RUNTIME/bin/$(basename "$_lua_bin")" "$HTTP_RUNTIME/lua"
    fi
fi
[ -x "$HTTP_RUNTIME/lua" ] || log "warning: lua binary not staged; Lua binding phase will fail explicitly"

for _b in /usr/bin/Hyprland /usr/bin/hyprctl /usr/bin/seatd /usr/bin/foot /usr/bin/wayland-info /usr/bin/grim /usr/bin/wl-copy /usr/bin/wl-paste; do
    stage_lib_closure "$_b" "$HTTP_RUNTIME/bin" || true
done
for _b in Hyprland hyprctl seatd foot wayland-info grim wl-copy wl-paste; do
    if [ -f "$HTTP_RUNTIME/bin/$_b" ]; then mv "$HTTP_RUNTIME/bin/$_b" "$HTTP_RUNTIME/$_b"; fi
done
chmod 755 "$HTTP_RUNTIME/pikes-bin" "$HTTP_RUNTIME/pikes-compat-lua" "$HTTP_RUNTIME"/Hyprland \
    "$HTTP_RUNTIME"/hyprctl "$HTTP_RUNTIME"/seatd "$HTTP_RUNTIME"/foot "$HTTP_RUNTIME"/wayland-info "$HTTP_RUNTIME"/grim \
    "$HTTP_RUNTIME"/wl-copy "$HTTP_RUNTIME"/wl-paste 2>/dev/null || true
if [ -x "$HTTP_RUNTIME/lua" ]; then chmod 755 "$HTTP_RUNTIME/lua"; fi
for _f in "$HTTP_RUNTIME/bin"/*; do
    [ -f "$_f" ] || continue
    mv "$_f" "$HTTP_RUNTIME/lib/$(basename "$_f")" 2>/dev/null || true
done
[ -f "$HTTP_RUNTIME/lib/ld-linux-x86-64.so.2" ] || cp -L /lib64/ld-linux-x86-64.so.2 "$HTTP_RUNTIME/lib/" 2>/dev/null || true

_sw="$(readlink -f /usr/lib/dri/swrast_dri.so 2>/dev/null || true)"
if [ -n "$_sw" ] && [ -f "$_sw" ]; then cp -L "$_sw" "$HTTP_RUNTIME/dri/swrast_dri.so" 2>/dev/null || true; fi
_ksw="$(readlink -f /usr/lib/dri/kms_swrast_dri.so 2>/dev/null || true)"
if [ -n "$_ksw" ] && [ -f "$_ksw" ]; then cp -L "$_ksw" "$HTTP_RUNTIME/dri/kms_swrast_dri.so" 2>/dev/null || true; fi
_vg="$(readlink -f /usr/lib/dri/virtio_gpu_dri.so 2>/dev/null || true)"
if [ -n "$_vg" ] && [ -f "$_vg" ]; then cp -L "$_vg" "$HTTP_RUNTIME/dri/virtio_gpu_dri.so" 2>/dev/null || true; fi
cp -L /usr/share/glvnd/egl_vendor.d/50_mesa.json "$HTTP_RUNTIME/glvnd/" 2>/dev/null || true
cp -aL /usr/lib/gbm/. "$HTTP_RUNTIME/gbm/" 2>/dev/null || true
for _d in "$HTTP_RUNTIME/gbm"/*.so "$HTTP_RUNTIME/dri"/*.so; do
    [ -f "$_d" ] || continue
    printf '%s\n' "$(ldd "$_d" 2>/dev/null || true)" | awk '/=> \// {print $3} /^[[:space:]]*\/.*ld-linux/ {print $1}' | while IFS= read -r _p; do
        [ -f "$_p" ] && cp -L "$_p" "$HTTP_RUNTIME/lib/$(basename "$_p")" 2>/dev/null || true
    done
done
if [ -f /usr/lib/libEGL_mesa.so.0 ]; then stage_lib_closure /usr/lib/libEGL_mesa.so.0 "$HTTP_RUNTIME/lib" || true; fi
mkdir -p "$HTTP_RUNTIME/share/fonts" "$HTTP_RUNTIME/share/fonts-conf" \
    "$HTTP_RUNTIME/locale" "$HTTP_RUNTIME/xkb" "$HTTP_RUNTIME/x11-locale" "$HTTP_RUNTIME/libinput" \
    "$HTTP_RUNTIME/share/hyprland"
cp -aL /usr/share/fonts/. "$HTTP_RUNTIME/share/fonts/" 2>/dev/null || true
cp -aL /etc/fonts/. "$HTTP_RUNTIME/share/fonts-conf/" 2>/dev/null || true
cp -aL /usr/lib/locale/. "$HTTP_RUNTIME/locale/" 2>/dev/null || true
cp -aL /usr/share/xkeyboard-config-2/. "$HTTP_RUNTIME/xkb/" 2>/dev/null || true
cp -aL /usr/share/X11/locale/. "$HTTP_RUNTIME/x11-locale/" 2>/dev/null || true
cp -aL /usr/share/libinput/. "$HTTP_RUNTIME/libinput/" 2>/dev/null || true
if [ -d /usr/share/hyprland ]; then cp -aL /usr/share/hyprland/. "$HTTP_RUNTIME/share/hyprland/" 2>/dev/null || true; fi
printf 'seed=%s\nmax_seconds=%s\n' "$SEED" "$MAX_SECONDS" > "$HTTP_RUNTIME/court-config"

cat > "$HTTP_RUNTIME/pikes" <<'GUEST_EOF'
#!/bin/sh
# Guest-side nested court orchestrator (POSIX sh / busybox). Stages the parent
# Hyprland session, starts the uinput input fixture, then runs the Rust nested
# court coordinator against it.
set -u
export PATH=/bin:/mnt/runtime
R=/mnt/runtime
export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/run XDG_CACHE_HOME=/tmp/home/.cache XDG_CONFIG_HOME=/tmp/home/.config
export LD_LIBRARY_PATH="$R/lib"
mkdir -p /tmp/home/.cache /tmp/home/.config/hypr /tmp/run /run /tmp/tmp /dev/pts /dev/shm /mnt/guestout 2>/dev/null || true
chmod 700 /tmp/run /tmp/home 2>/dev/null || true
chmod 1777 /dev/shm 2>/dev/null || true
/bin/busybox mount -t tmpfs -o mode=1777 tmpfs /dev/shm 2>/dev/null || true
/bin/busybox mount -t devpts -o newinstance,ptmxmode=0666 devpts /dev/pts 2>/dev/null || /bin/busybox mount -t devpts none /dev/pts 2>/dev/null || true
[ -e /dev/ptmx ] || /bin/busybox mknod /dev/ptmx c 5 2 2>/dev/null || true
chmod 666 /dev/ptmx /dev/pts/ptmx 2>/dev/null || true
export TMPDIR=/tmp/tmp
unset WAYLAND_DISPLAY DISPLAY HYPRLAND_INSTANCE_SIGNATURE || true
mkdir -p /usr/share/fonts /etc/fonts /usr/share/glvnd/egl_vendor.d /usr/lib/dri /usr/lib/gbm \
    /usr/lib/locale /usr/share/xkeyboard-config-2 /usr/share/X11/locale /usr/share/libinput 2>/dev/null || true
cp -a "$R/share/fonts/." /usr/share/fonts/ 2>/dev/null || true
cp -a "$R/share/fonts-conf/." /etc/fonts/ 2>/dev/null || true
cp -a "$R/glvnd/50_mesa.json" /usr/share/glvnd/egl_vendor.d/ 2>/dev/null || true
cp -a "$R/dri/." /usr/lib/dri/ 2>/dev/null || true
cp -a "$R/gbm/." /usr/lib/gbm/ 2>/dev/null || true
cp -a "$R/locale/." /usr/lib/locale/ 2>/dev/null || true
cp -a "$R/xkb/." /usr/share/xkeyboard-config-2/ 2>/dev/null || true
cp -a "$R/x11-locale/." /usr/share/X11/locale/ 2>/dev/null || true
cp -a "$R/libinput/." /usr/share/libinput/ 2>/dev/null || true
export LOCPATH=/usr/lib/locale XDG_DATA_DIRS="$R/share:/usr/share"
printf 'root:x:0:0:root:/tmp/home:/bin/sh\n' > /etc/passwd 2>/dev/null || true
printf 'root:x:0:\n' > /etc/group 2>/dev/null || true
for _a in cat mkdir rm mktemp chmod cp mv ln sleep; do
    [ -e "/bin/$_a" ] || ln -s /bin/busybox "/bin/$_a" 2>/dev/null || true
done

ART_DIR=""
if /bin/busybox mount -t 9p -o trans=virtio,version=9p2000.L guestout /mnt/guestout 2>/dev/null; then
    ART_DIR="/mnt/guestout"
    echo "PIKES-NESTED: guest_artifacts_mount=yes"
else
    echo "PIKES-NESTED: guest_artifacts_mount=no"
fi

# Seat daemon (guest-local, synthetic; no host devices).
"$R/seatd" -l info > /tmp/seatd.log 2>&1 &
seatd_pid=$!
i=0
while [ "$i" -lt 20 ]; do
    [ -S /run/seatd.sock ] && break
    sleep 1
    i=$((i + 1))
done

# Pick the DRM card that owns the render node (virtio-gpu), else any card.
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
echo "PIKES-NESTED: drm_selected=${DRM_CARD:-none} seatd_socket=$([ -S /run/seatd.sock ] && echo yes || echo no)"
[ -n "$DRM_CARD" ] && export AQ_DRM_DEVICES="$DRM_CARD"

# uinput virtual keyboard/pointer stimulus fixture (created BEFORE Hyprland so
# libinput enumerates the real kernel devices at startup).
rm -f /tmp/nested-input.fifo /tmp/nested-input.ready /tmp/nested-input.stats
/bin/busybox mkfifo /tmp/nested-input.fifo 2>/dev/null || mknod /tmp/nested-input.fifo p
"$R/pikes-bin" nested-input --fifo /tmp/nested-input.fifo --ready /tmp/nested-input.ready --stats /tmp/nested-input.stats > /tmp/nested-input.log 2>&1 &
input_pid=$!
i=0
while [ "$i" -lt 50 ]; do
    [ -s /tmp/nested-input.ready ] && break
    kill -0 "$input_pid" 2>/dev/null || break
    sleep 0.2
    i=$((i + 1))
done
echo "PIKES-NESTED: input_fixture_ready=$(cat /tmp/nested-input.ready 2>/dev/null | tr '\n' ' ')"
# Minimal libudev database tags for the guest-local uinput devices: the
# disposable initramfs has no udevd/udev rules package, so libinput would not
# see ID_INPUT properties without these entries. Kernel devices/devnodes remain
# real evdev nodes created by the kernel from /dev/uinput.
mkdir -p /run/udev/data 2>/dev/null || true
for _ev in /sys/class/input/event*; do
    [ -e "$_ev" ] || continue
    _nm=$(cat "$_ev/device/name" 2>/dev/null || true)
    case "$_nm" in
        pikes-vkbd|pikes-vmouse)
            _dev=$(cat "$_ev/dev" 2>/dev/null || true)
            _maj=${_dev%%:*}; _min=${_dev##*:}
            if [ "$_nm" = "pikes-vkbd" ]; then
                printf 'E:ID_INPUT=1\nE:ID_SEAT=seat0\nE:ID_INPUT_KEYBOARD=1\nE:ID_INPUT_KEY=1\n' > "/run/udev/data/c${_maj}:${_min}"
            else
                printf 'E:ID_INPUT=1\nE:ID_SEAT=seat0\nE:ID_INPUT_MOUSE=1\nE:ID_INPUT_POINTER=1\n' > "/run/udev/data/c${_maj}:${_min}"
            fi
            echo "PIKES-NESTED: input_device name=$_nm node=${_ev##*/} dev=$_dev udev_db=written"
            ;;
    esac
done

cat > /tmp/home/.config/hypr/hyprland.lua <<'LUA_EOF'
hl.config({
  misc = {
    disable_hyprland_logo = true,
    disable_splash_rendering = true,
  },
  animations = { enabled = false },
  general = { border_size = 0, gaps_in = 0, gaps_out = 0 },
  decoration = { rounding = 0 },
  cursor = { invisible = true },
  debug = { enable_stdout_logs = true },
})
hl.bind("SUPER + G", hl.dsp.exec_cmd("/bin/busybox touch /tmp/parent-shortcut-leak"))
LUA_EOF
rm -f /tmp/parent-shortcut-leak /tmp/inner-shortcut-received
export HYPRLAND_NO_CRASHREPORTER=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_RT=1
export GALLIUM_DRIVER=llvmpipe MESA_LOADER_DRIVER_OVERRIDE=kms_swrast
export LIBGL_DRIVERS_PATH="$R/dri"
export __EGL_VENDOR_LIBRARY_FILENAMES="$R/glvnd/50_mesa.json"
export AQ_NO_MODIFIERS=1
"$R/Hyprland" --i-am-really-stupid -c /tmp/home/.config/hypr/hyprland.lua > /tmp/hypr-run.log 2>&1 &
hypr_pid=$!
ready=0
sig=""
i=0
while [ "$i" -lt 120 ]; do
    sig=$(ls /tmp/run/hypr 2>/dev/null | head -n1 || true)
    if [ -n "$sig" ] && [ -d "/tmp/run/hypr/$sig" ]; then
        if XDG_RUNTIME_DIR=/tmp/run HYPRLAND_INSTANCE_SIGNATURE="$sig" "$R/hyprctl" -j version >/tmp/ctl-version.json 2>/tmp/ctl-version.err; then
            ready=1
            break
        fi
    fi
    kill -0 "$hypr_pid" 2>/dev/null || break
    sleep 1
    i=$((i + 1))
done
echo "PIKES-NESTED: parent_hyprland ready=$ready wait_s=$i sig=${sig:-none}"
if [ "$ready" != "1" ]; then
    tail -n 30 /tmp/hypr-run.log 2>/dev/null | while IFS= read -r l; do echo "PIKES-NESTED: hypr_tail $l"; done
    kill "$hypr_pid" "$input_pid" "$seatd_pid" 2>/dev/null || true
    echo "PIKES-NESTED: result=FAIL"
    exit 1
fi
export HYPRLAND_INSTANCE_SIGNATURE="$sig"
wl=$(ls /tmp/run/wayland-* 2>/dev/null | head -n1 || true)
if [ -z "$wl" ]; then
    echo "PIKES-NESTED: parent_wayland=missing"
    kill "$hypr_pid" "$input_pid" "$seatd_pid" 2>/dev/null || true
    echo "PIKES-NESTED: result=FAIL"
    exit 1
fi
export WAYLAND_DISPLAY="${wl##*/}"
echo "PIKES-NESTED: parent_wayland=${wl##*/}"
"$R/hyprctl" -j monitors > /tmp/monitors.json 2>/dev/null || true
echo "PIKES-NESTED: parent_monitor=$(head -c 400 /tmp/monitors.json 2>/dev/null | tr '\n' ' ')"
"$R/hyprctl" devices > /tmp/hypr-devices.txt 2>&1 || true
echo "PIKES-NESTED: parent_devices=$(head -c 700 /tmp/hypr-devices.txt 2>/dev/null | tr '\n' ' ')"

seed_arg=$(awk -F= '$1 == "seed" { print $2; exit }' "$R/court-config" 2>/dev/null || echo 20261225)
max_arg=$(awk -F= '$1 == "max_seconds" { print $2; exit }' "$R/court-config" 2>/dev/null || echo 420)
set -- --base /tmp/nested-court --input-fifo /tmp/nested-input.fifo --input-ready /tmp/nested-input.ready \
    --seed "$seed_arg" --max-seconds "$max_arg"
if [ -n "$ART_DIR" ]; then
    set -- "$@" --artifacts-dir "$ART_DIR"
fi
"$R/pikes-bin" nested-court "$@"
rc=$?
echo "PIKES-NESTED: coordinator_exit=$rc"
echo "PIKES-NESTED: input_fixture_log=$(tail -n 6 /tmp/nested-input.log 2>/dev/null | tr '\n' ' ' | head -c 400)"
echo "PIKES-NESTED: adapter_log=$(tail -n 8 /tmp/nested-court/lua/adapter.log 2>/dev/null | tr '\n' ' ' | head -c 500)"
kill "$hypr_pid" "$input_pid" "$seatd_pid" 2>/dev/null || true
sleep 1
exit "$rc"
GUEST_EOF
chmod 755 "$HTTP_RUNTIME/pikes"

{
    printf 'binary_sha256=%s\n' "$(sha256sum "$HTTP_RUNTIME/pikes-bin" | awk '{print $1}')"
    printf 'adapter_sha256=%s\n' "$(sha256sum "$HTTP_RUNTIME/pikes-compat-lua" | awk '{print $1}')"
    printf 'runtime_entries=%s\n' "$(find "$HTTP_RUNTIME" -type f | wc -l)"
    printf 'runtime_bytes=%s\n' "$(du -sb "$HTTP_RUNTIME" 2>/dev/null | awk '{print $1}')"
    printf 'libs=%s\n' "$(find "$HTTP_RUNTIME/lib" -type f | wc -l)"
    printf 'hyprland_binary_sha256=%s\n' "$_hypr_got"
    printf 'guest_kernel_release=%s\n' "$(lock_val kernel_release /pikes/lab/guest.lock)"
    printf 'guest_kernel_image_sha256=%s\n' "$(lock_val kernel_image_sha256 /pikes/lab/guest.lock)"
    printf 'guest_initramfs_sha256=%s\n' "$(lock_val initramfs_sha256 /pikes/lab/guest.lock)"
    printf 'guest_kernel_config_sha256=%s\n' "$(lock_val kernel_config_sha256 /pikes/lab/guest.lock)"
    printf 'compat_image_tag=%s\n' "$PIKES_COMPAT_IMAGE_TAG"
    printf 'compat_image_id=%s\n' "$(lock_val compat_image_id /pikes/lab/hyprland.lock)"
    printf 'lua_staged=%s\n' "$([ -x "$HTTP_RUNTIME/lua" ] && echo yes || echo no)"
    printf 'wl_clipboard_version=%s\n' "$(lock_val wl_clipboard_version /pikes/lab/image.lock)"
    printf 'wl_clipboard_banner=%s\n' "$(lock_val wl_clipboard_banner /pikes/lab/image.lock)"
    printf 'wl_copy_staged=%s\n' "$([ -x "$HTTP_RUNTIME/wl-copy" ] && echo yes || echo no)"
    printf 'wl_paste_staged=%s\n' "$([ -x "$HTTP_RUNTIME/wl-paste" ] && echo yes || echo no)"
    printf 'wl_copy_sha256=%s\n' "$(sha256sum "$HTTP_RUNTIME/wl-copy" 2>/dev/null | awk '{print $1}')"
    printf 'wl_paste_sha256=%s\n' "$(sha256sum "$HTTP_RUNTIME/wl-paste" 2>/dev/null | awk '{print $1}')"
} > "$OUT/runtime-manifest.txt"

# Prepare writable guest artifact share (optional evidence output).
GUEST_OUT="$OUT/guest-out"
rm -rf "$GUEST_OUT"
mkdir -p "$GUEST_OUT" "$HTTP_RUNTIME"
chmod 0777 "$GUEST_OUT"

rm -f "$SERIAL"
log "booting QEMU TCG guest (timeout=${PIKES_GUEST_NESTED_TIMEOUT}s) with virtio-gpu 1280x720"
boot_start="$(date +%s)"
set +e
timeout -k 3 -s TERM "$PIKES_GUEST_NESTED_TIMEOUT" qemu-system-x86_64 \
    -accel tcg -machine pc -cpu qemu64 -smp "$PIKES_GUEST_CPUS" \
    -m "$PIKES_GUEST_COMPAT_MEMORY" \
    -nodefaults -no-user-config -display none -monitor none \
    -serial "file:$SERIAL" -no-reboot \
    -kernel "$GUEST/vmlinuz" -initrd "$GUEST/initramfs.cpio.zst" \
    -append "console=ttyS0 quiet loglevel=3 rdinit=/init panic=1" \
    -device virtio-gpu-pci,xres=1280,yres=720 \
    -virtfs "local,path=$HTTP_RUNTIME,mount_tag=runtime,security_model=none,readonly=on" \
    -virtfs "local,path=$GUEST_OUT,mount_tag=guestout,security_model=none" \
    -net none
qemu_exit=$?
set -e
guest_wall=$(( $(date +%s) - boot_start ))
serial_bytes=0
[ -f "$SERIAL" ] && serial_bytes="$(stat -c %s "$SERIAL" 2>/dev/null || echo 0)"
oversize=no
if [ "$serial_bytes" -gt "$SERIAL_MAX_BYTES" ]; then
    oversize=yes
    head -c "$SERIAL_MAX_BYTES" "$SERIAL" > "$SERIAL.bounded" && mv "$SERIAL.bounded" "$SERIAL"
fi
grep -a '^PIKES-NESTED' "$SERIAL" 2>/dev/null | tr -d '\r' > "$OUT/receipt.txt" || true
binary_sha="$(sha256sum "$HTTP_RUNTIME/pikes-bin" | awk '{print $1}')"
{
    printf 'qemu_version=%s\n' "$qemu_version"
    printf 'accel=tcg\n'
    printf 'dev_kvm=%s\n' "$dev_kvm"
    printf 'guest_memory=%s\n' "$PIKES_GUEST_COMPAT_MEMORY"
    printf 'guest_cpus=%s\n' "$PIKES_GUEST_CPUS"
    printf 'guest_timeout_s=%s\n' "$PIKES_GUEST_NESTED_TIMEOUT"
    printf 'guest_wall_s=%s\n' "$guest_wall"
    printf 'build_s=%s\n' "$build_s"
    printf 'qemu_exit=%s\n' "$qemu_exit"
    printf 'serial_bytes=%s\n' "$serial_bytes"
    printf 'guest_oversize=%s\n' "$oversize"
    printf 'serial_sha256=%s\n' "$(sha256sum "$SERIAL" 2>/dev/null | awk '{print $1}')"
    printf 'binary_sha256=%s\n' "$binary_sha"
    printf 'feature_binary_unstripped_bytes=%s\n' "$FEATURE_BIN_UNSTRIPPED"
    printf 'feature_binary_stripped_bytes=%s\n' "$FEATURE_BIN_STRIPPED"
    printf 'guest_kernel_image_sha256=%s\n' "$(sha256sum "$GUEST/vmlinuz" | awk '{print $1}')"
    printf 'guest_initramfs_sha256=%s\n' "$(sha256sum "$GUEST/initramfs.cpio.zst" | awk '{print $1}')"
    printf 'nested_mode=nested-court\n'
    printf 'nested_seed=%s\n' "$SEED"
    printf 'nested_max_seconds=%s\n' "$MAX_SECONDS"
    printf 'guest_artifacts=%s\n' "$GUEST_OUT"
} > "$OUT/guest-metrics.txt"

if [ "$oversize" = "yes" ]; then
    printf 'PIKES-NESTED-CONTAINER: status=SERIAL_OVERSIZE original_bytes=%s cap=%s\n' "$serial_bytes" "$SERIAL_MAX_BYTES"
fi
if [ "$qemu_exit" = "124" ] || { [ "$qemu_exit" = "137" ] && [ "$guest_wall" -ge "$PIKES_GUEST_NESTED_TIMEOUT" ]; }; then
    printf 'PIKES-NESTED-CONTAINER: status=TIMEOUT guest_timeout_s=%s guest_wall_s=%s\n' "$PIKES_GUEST_NESTED_TIMEOUT" "$guest_wall"
    cat "$OUT/receipt.txt" 2>/dev/null || true
    exit 124
fi
if [ "$qemu_exit" != "0" ]; then
    printf 'PIKES-NESTED-CONTAINER: status=QEMU_EXIT exit=%s guest_wall_s=%s\n' "$qemu_exit" "$guest_wall"
    cat "$OUT/receipt.txt" 2>/dev/null || true
    exit 2
fi
printf 'PIKES-NESTED-CONTAINER: status=RAN guest_wall_s=%s build_s=%s serial_bytes=%s\n' "$guest_wall" "$build_s" "$serial_bytes"
cat "$OUT/receipt.txt" 2>/dev/null || true
exit 0
