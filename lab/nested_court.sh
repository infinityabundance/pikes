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
SEED=""
MAX_SECONDS=""
SEED_SET=no
MAX_SET=no
TRIALS=""
MODE=court
while [ $# -gt 0 ]; do
    case "$1" in
        --seed) [ $# -ge 2 ] || { echo "--seed requires a value" >&2; exit 2; }; SEED="$2"; SEED_SET=yes; shift 2 ;;
        --max-seconds) [ $# -ge 2 ] || { echo "--max-seconds requires a value" >&2; exit 2; }; MAX_SECONDS="$2"; MAX_SET=yes; shift 2 ;;
        --trials) [ $# -ge 2 ] || { echo "--trials requires a value" >&2; exit 2; }; TRIALS="$2"; shift 2 ;;
        --mode) [ $# -ge 2 ] || { echo "--mode requires a value" >&2; exit 2; }; MODE="$2"; shift 2 ;;
        *) echo "unknown nested-court argument: $1" >&2; exit 2 ;;
    esac
done
case "$MODE" in court|bench) ;; *) echo "invalid nested-court mode: $MODE" >&2; exit 2 ;; esac
if [ "$MODE" = "bench" ]; then
    [ "$SEED_SET" = "yes" ] || SEED="${PIKES_GUEST_NESTED_BENCH_SEED:-20261225}"
    [ "$MAX_SET" = "yes" ] || MAX_SECONDS="${PIKES_GUEST_NESTED_BENCH_MAX_SECONDS:-900}"
    [ -n "$TRIALS" ] || TRIALS="${PIKES_GUEST_NESTED_BENCH_TRIALS:-10}"
    GUEST_TIMEOUT="${PIKES_GUEST_NESTED_BENCH_TIMEOUT:-1020}"
else
    [ "$SEED_SET" = "yes" ] || SEED="${PIKES_GUEST_NESTED_SEED:-20261225}"
    [ "$MAX_SET" = "yes" ] || MAX_SECONDS="${PIKES_GUEST_NESTED_MAX_SECONDS:-420}"
    GUEST_TIMEOUT="${PIKES_GUEST_NESTED_TIMEOUT:-600}"
fi
for _v in "$SEED" "$MAX_SECONDS"; do
    case "$_v" in ''|*[!0-9]*) echo "nested-court numeric argument expected: $_v" >&2; exit 2 ;; esac
done
if [ -n "$TRIALS" ]; then
    case "$TRIALS" in ''|*[!0-9]*) echo "nested-court numeric argument expected: $TRIALS" >&2; exit 2 ;; esac
    if [ "$TRIALS" -lt 1 ] || [ "$TRIALS" -gt 64 ]; then
        echo "nested-court --trials must be in 1..64: $TRIALS" >&2
        exit 2
    fi
fi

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
# Bench mode stages dbus-run-session/dbus-daemon for the Omarchy-PR-style
# private session bus around the nested Hyprland reference attempt.
if [ "$MODE" = "bench" ]; then
    for _b in /usr/bin/dbus-run-session /usr/bin/dbus-daemon /usr/bin/dbus-launch; do
        [ -e "$_b" ] || continue
        _magic="$(head -c 4 "$_b" 2>/dev/null | od -An -tx1 | tr -d ' \n')"
        if [ "$_magic" = "7f454c46" ]; then
            stage_lib_closure "$_b" "$HTTP_RUNTIME/bin" || true
        else
            cp -L "$_b" "$HTTP_RUNTIME/bin/$(basename "$_b")" 2>/dev/null || true
        fi
    done
fi
for _b in Hyprland hyprctl seatd foot wayland-info grim wl-copy wl-paste dbus-run-session dbus-daemon dbus-launch; do
    if [ -f "$HTTP_RUNTIME/bin/$_b" ]; then mv "$HTTP_RUNTIME/bin/$_b" "$HTTP_RUNTIME/$_b"; fi
done
chmod 755 "$HTTP_RUNTIME/pikes-bin" "$HTTP_RUNTIME/pikes-compat-lua" "$HTTP_RUNTIME"/Hyprland \
    "$HTTP_RUNTIME"/hyprctl "$HTTP_RUNTIME"/seatd "$HTTP_RUNTIME"/foot "$HTTP_RUNTIME"/wayland-info "$HTTP_RUNTIME"/grim \
    "$HTTP_RUNTIME"/wl-copy "$HTTP_RUNTIME"/wl-paste "$HTTP_RUNTIME"/dbus-run-session \
    "$HTTP_RUNTIME"/dbus-daemon "$HTTP_RUNTIME"/dbus-launch 2>/dev/null || true
if [ -x "$HTTP_RUNTIME/lua" ]; then chmod 755 "$HTTP_RUNTIME/lua"; fi
for _f in "$HTTP_RUNTIME/bin"/*; do
    [ -f "$_f" ] || continue
    mv "$_f" "$HTTP_RUNTIME/lib/$(basename "$_f")" 2>/dev/null || true
done
[ -f "$HTTP_RUNTIME/lib/ld-linux-x86-64.so.2" ] || cp -L /lib64/ld-linux-x86-64.so.2 "$HTTP_RUNTIME/lib/" 2>/dev/null || true

for _d in /usr/lib/dri/*_dri.so; do
    [ -e "$_d" ] || continue
    cp -L "$_d" "$HTTP_RUNTIME/dri/$(basename "$_d")" 2>/dev/null || true
done
[ -e /usr/lib/dri/libdril_dri.so ] && cp -L /usr/lib/dri/libdril_dri.so "$HTTP_RUNTIME/dri/libdril_dri.so" 2>/dev/null || true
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
if [ "$MODE" = "bench" ]; then
    mkdir -p "$HTTP_RUNTIME/share/dbus-1" "$HTTP_RUNTIME/etc-dbus-1"
    cat > /tmp/eglway-probe.c <<'EGLPROBE_EOF'
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <stdio.h>
int main(void) {
  PFNEGLGETPLATFORMDISPLAYEXTPROC getpd = (PFNEGLGETPLATFORMDISPLAYEXTPROC)eglGetProcAddress("eglGetPlatformDisplayEXT");
  EGLDisplay d = getpd ? getpd(EGL_PLATFORM_WAYLAND_KHR, EGL_DEFAULT_DISPLAY, NULL) : EGL_NO_DISPLAY;
  if (d == EGL_NO_DISPLAY) { printf("display=none err=0x%x\n", eglGetError()); return 1; }
  EGLint maj, min;
  if (!eglInitialize(d, &maj, &min)) { printf("init=fail err=0x%x\n", eglGetError()); return 2; }
  EGLint n=0; eglGetConfigs(d, NULL, 0, &n);
  printf("init=ok egl=%d.%d vendor=%s version=%s apis=%s configs=%d\n", maj, min, eglQueryString(d, EGL_VENDOR), eglQueryString(d, EGL_VERSION), eglQueryString(d, EGL_CLIENT_APIS), n);
  return 0;
}
EGLPROBE_EOF
    gcc -O0 /tmp/eglway-probe.c -o "$HTTP_RUNTIME/eglway-probe" -lEGL 2>/dev/null || true
    chmod 755 "$HTTP_RUNTIME/eglway-probe" 2>/dev/null || true
    cat > /tmp/egldmabuf-probe.c <<'EGLDMABUF_EOF'
#define _GNU_SOURCE
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <unistd.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <errno.h>
#define PROBE_FOURCC_XR24 0x34325258
#define PROBE_GBM_FORMAT_XRGB8888 0x34325258u
#define PROBE_GBM_BO_USE_RENDERING (1u << 2)
#define PROBE_GBM_BO_USE_LINEAR (1u << 4)
struct gbm_device;
struct gbm_bo;
typedef struct gbm_device *(*gbm_create_device_t)(int);
typedef const char *(*gbm_device_get_backend_name_t)(struct gbm_device *);
typedef struct gbm_bo *(*gbm_bo_create_t)(struct gbm_device *, uint32_t, uint32_t, uint32_t, uint32_t);
typedef int (*gbm_bo_get_fd_t)(struct gbm_bo *);
typedef uint32_t (*gbm_bo_get_stride_t)(struct gbm_bo *);
typedef uint64_t (*gbm_bo_get_modifier_t)(struct gbm_bo *);
typedef uint32_t (*gbm_bo_get_format_t)(struct gbm_bo *);
typedef int (*drm_prime_fd_to_handle_t)(int, int, uint32_t *);
typedef int (*drm_close_buffer_handle_t)(int, uint32_t);
int main(void) {
  void *glib = dlopen("libgbm.so.1", RTLD_NOW | RTLD_LOCAL);
  if (!glib) { printf("gbm_dlopen=fail %s\n", dlerror()); return 1; }
  void *drmlib = dlopen("libdrm.so.2", RTLD_NOW | RTLD_LOCAL);
  drm_prime_fd_to_handle_t p_prime_to_handle = NULL;
  drm_close_buffer_handle_t p_close_handle = NULL;
  if (drmlib) {
    p_prime_to_handle = (drm_prime_fd_to_handle_t)dlsym(drmlib, "drmPrimeFDToHandle");
    p_close_handle = (drm_close_buffer_handle_t)dlsym(drmlib, "drmCloseBufferHandle");
  }
  printf("drm_dlsym prime=%d close=%d\n", p_prime_to_handle != NULL, p_close_handle != NULL);
  gbm_create_device_t p_gbm_create_device = (gbm_create_device_t)dlsym(glib, "gbm_create_device");
  gbm_device_get_backend_name_t p_gbm_backend = (gbm_device_get_backend_name_t)dlsym(glib, "gbm_device_get_backend_name");
  gbm_bo_create_t p_gbm_bo_create = (gbm_bo_create_t)dlsym(glib, "gbm_bo_create");
  gbm_bo_get_fd_t p_gbm_bo_get_fd = (gbm_bo_get_fd_t)dlsym(glib, "gbm_bo_get_fd");
  gbm_bo_get_stride_t p_gbm_bo_get_stride = (gbm_bo_get_stride_t)dlsym(glib, "gbm_bo_get_stride");
  gbm_bo_get_modifier_t p_gbm_bo_get_modifier = (gbm_bo_get_modifier_t)dlsym(glib, "gbm_bo_get_modifier");
  gbm_bo_get_format_t p_gbm_bo_get_format = (gbm_bo_get_format_t)dlsym(glib, "gbm_bo_get_format");
  if (!p_gbm_create_device || !p_gbm_backend || !p_gbm_bo_create || !p_gbm_bo_get_fd || !p_gbm_bo_get_stride) {
    printf("gbm_dlsym=fail\n");
    return 1;
  }
  const char *alloc_node = getenv("PROBE_ALLOC_NODE");
  if (!alloc_node) alloc_node = "/dev/dri/card1";
  const char *egl_node = getenv("PROBE_EGL_NODE");
  if (!egl_node) egl_node = "/dev/dri/renderD128";
  int afd = open(alloc_node, O_RDWR | O_CLOEXEC);
  if (afd < 0) { printf("alloc_open=fail errno=%d %s\n", errno, strerror(errno)); return 1; }
  struct gbm_device *agbm = p_gbm_create_device(afd);
  if (!agbm) { printf("alloc_gbm=fail errno=%d %s\n", errno, strerror(errno)); return 1; }
  printf("alloc_node=%s alloc_backend=%s\n", alloc_node, p_gbm_backend(agbm));
  errno = 0;
  struct gbm_bo *bo = p_gbm_bo_create(agbm, 1280, 720, PROBE_GBM_FORMAT_XRGB8888, PROBE_GBM_BO_USE_LINEAR | PROBE_GBM_BO_USE_RENDERING);
  if (!bo) { errno = 0; bo = p_gbm_bo_create(agbm, 1280, 720, PROBE_GBM_FORMAT_XRGB8888, PROBE_GBM_BO_USE_LINEAR); }
  if (!bo) { printf("bo_create=fail errno=%d %s\n", errno, strerror(errno)); return 1; }
  int bfd = p_gbm_bo_get_fd(bo);
  unsigned stride = p_gbm_bo_get_stride(bo);
  uint64_t mod = p_gbm_bo_get_modifier ? p_gbm_bo_get_modifier(bo) : 0;
  unsigned fourcc = p_gbm_bo_get_format ? p_gbm_bo_get_format(bo) : PROBE_GBM_FORMAT_XRGB8888;
  printf("bo=ok fd=%d stride=%u fourcc=0x%x modifier=0x%llx\n", bfd, stride, fourcc, (unsigned long long)mod);
  if (p_prime_to_handle) {
    const char *nodes[2] = { "/dev/dri/renderD128", "/dev/dri/card1" };
    for (int i = 0; i < 2; i++) {
      int pfd = open(nodes[i], O_RDWR | O_CLOEXEC);
      if (pfd < 0) { printf("prime_import node=%s open_errno=%d\n", nodes[i], errno); continue; }
      uint32_t handle = 0;
      errno = 0;
      int rc = p_prime_to_handle(pfd, bfd, &handle);
      printf("prime_import node=%s rc=%d errno=%d handle=%u\n", nodes[i], rc, errno, handle);
      if (rc == 0 && p_close_handle) p_close_handle(pfd, handle);
      close(pfd);
    }
  }
  int efd = open(egl_node, O_RDWR | O_CLOEXEC);
  if (efd < 0) { printf("egl_open=fail errno=%d %s\n", errno, strerror(errno)); return 1; }
  struct gbm_device *egbm = p_gbm_create_device(efd);
  if (!egbm) { printf("egl_gbm=fail errno=%d %s\n", errno, strerror(errno)); return 1; }
  printf("egl_node=%s egl_backend=%s\n", egl_node, p_gbm_backend(egbm));
  PFNEGLGETPLATFORMDISPLAYEXTPROC getpd = (PFNEGLGETPLATFORMDISPLAYEXTPROC)eglGetProcAddress("eglGetPlatformDisplayEXT");
  EGLDisplay d = getpd ? getpd(EGL_PLATFORM_GBM_KHR, egbm, NULL) : EGL_NO_DISPLAY;
  if (d == EGL_NO_DISPLAY) { printf("egl_display=none err=0x%x\n", eglGetError()); return 2; }
  EGLint maj = 0, min = 0;
  if (!eglInitialize(d, &maj, &min)) { printf("egl_init=fail err=0x%x\n", eglGetError()); return 3; }
  const char *exts = eglQueryString(d, EGL_EXTENSIONS);
  printf("ext_dma_import=%d ext_dma_import_modifiers=%d\n", exts && strstr(exts, "EGL_EXT_image_dma_buf_import") != NULL, exts && strstr(exts, "EGL_EXT_image_dma_buf_import_modifiers") != NULL);
  PFNEGLCREATEIMAGEKHRPROC createImage = (PFNEGLCREATEIMAGEKHRPROC)eglGetProcAddress("eglCreateImageKHR");
  PFNEGLDESTROYIMAGEKHRPROC destroyImage = (PFNEGLDESTROYIMAGEKHRPROC)eglGetProcAddress("eglDestroyImageKHR");
  if (!createImage) { printf("create_image_proc=missing\n"); return 4; }
  EGLint attrs_mod[] = {
    EGL_WIDTH, 1280, EGL_HEIGHT, 720,
    EGL_LINUX_DRM_FOURCC_EXT, (EGLint)PROBE_FOURCC_XR24,
    EGL_DMA_BUF_PLANE0_FD_EXT, bfd,
    EGL_DMA_BUF_PLANE0_OFFSET_EXT, 0,
    EGL_DMA_BUF_PLANE0_PITCH_EXT, (EGLint)stride,
    EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT, (EGLint)(mod & 0xffffffffu),
    EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT, (EGLint)(mod >> 32),
    EGL_NONE,
  };
  eglGetError();
  EGLImage img_mod = createImage(d, EGL_NO_CONTEXT, EGL_LINUX_DMA_BUF_EXT, NULL, attrs_mod);
  printf("import_with_modifier=%s err=0x%x\n", img_mod != EGL_NO_IMAGE_KHR ? "ok" : "fail", eglGetError());
  if (img_mod != EGL_NO_IMAGE_KHR && destroyImage) destroyImage(d, img_mod);
  EGLint attrs_nomod[] = {
    EGL_WIDTH, 1280, EGL_HEIGHT, 720,
    EGL_LINUX_DRM_FOURCC_EXT, (EGLint)PROBE_FOURCC_XR24,
    EGL_DMA_BUF_PLANE0_FD_EXT, bfd,
    EGL_DMA_BUF_PLANE0_OFFSET_EXT, 0,
    EGL_DMA_BUF_PLANE0_PITCH_EXT, (EGLint)stride,
    EGL_NONE,
  };
  eglGetError();
  EGLImage img_nomod = createImage(d, EGL_NO_CONTEXT, EGL_LINUX_DMA_BUF_EXT, NULL, attrs_nomod);
  printf("import_no_modifier=%s err=0x%x\n", img_nomod != EGL_NO_IMAGE_KHR ? "ok" : "fail", eglGetError());
  if (img_nomod != EGL_NO_IMAGE_KHR && destroyImage) destroyImage(d, img_nomod);
  return 0;
}
EGLDMABUF_EOF
    if gcc -O0 /tmp/egldmabuf-probe.c -o "$HTTP_RUNTIME/egldmabuf-probe" -lEGL >/tmp/egldmabuf-probe.log 2>&1; then
        log "egldmabuf-probe compiled"
    else
        log "warning: egldmabuf-probe compile failed: $(tail -n 4 /tmp/egldmabuf-probe.log | tr '\n' ' ')"
    fi
    chmod 755 "$HTTP_RUNTIME/egldmabuf-probe" 2>/dev/null || true
    cat > /tmp/aqlogshim.c <<'AQSHIM_EOF'
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
typedef void (*setlvl_t)(void *, int);
typedef void (*log_t)(void *, int, const void *);
__attribute__((constructor)) static void aqshim_init(void) {
  const char msg[] = "AQSHIM loaded\n";
  if (write(2, msg, sizeof(msg) - 1) < 0) {}
}
void _ZN9Hyprutils3CLI17CLoggerConnection11setLogLevelENS0_9eLogLevelE(void *self, int lvl) {
  static setlvl_t real;
  if (!real) real = (setlvl_t)dlsym(RTLD_NEXT, "_ZN9Hyprutils3CLI17CLoggerConnection11setLogLevelENS0_9eLogLevelE");
  const char msg[] = "AQSHIM setLogLevel\n";
  if (write(2, msg, sizeof(msg) - 1) < 0) {}
  if (real) real(self, 10); else { (void)lvl; }
}
void _ZN9Hyprutils3CLI7CLogger11setLogLevelENS0_9eLogLevelE(void *self, int lvl) {
  static setlvl_t real;
  if (!real) real = (setlvl_t)dlsym(RTLD_NEXT, "_ZN9Hyprutils3CLI7CLogger11setLogLevelENS0_9eLogLevelE");
  if (real) real(self, 10); else { (void)lvl; }
}
void _ZN9Hyprutils3CLI17CLoggerConnection3logENS0_9eLogLevelERKSt17basic_string_viewIcSt11char_traitsIcEE(void *self, int lvl, const void *sv) {
  static log_t real;
  static int printed;
  if (!real) real = (log_t)dlsym(RTLD_NEXT, "_ZN9Hyprutils3CLI17CLoggerConnection3logENS0_9eLogLevelERKSt17basic_string_viewIcSt11char_traitsIcEE");
  if (printed < 160 && sv) {
    size_t len = *(const size_t *)sv;
    const char *const *p = (const char *const *)((const char *)sv + sizeof(size_t));
    if (p && p[0] && len > 0) {
      char buf[280];
      size_t n = len > 200 ? 200 : len;
      int k = snprintf(buf, sizeof(buf), "AQSHIM[%d] %.*s\n", lvl, (int)n, p[0]);
      if (k > 0) { printed++; if (write(2, buf, (size_t)k) < 0) {} }
    }
  }
  if (real) real(self, lvl, sv);
}
AQSHIM_EOF
    gcc -shared -fPIC -O0 /tmp/aqlogshim.c -o "$HTTP_RUNTIME/aqlogshim.so" -ldl 2>/dev/null || true
    chmod 755 "$HTTP_RUNTIME/aqlogshim.so" 2>/dev/null || true
    cp -aL /usr/share/dbus-1/. "$HTTP_RUNTIME/share/dbus-1/" 2>/dev/null || true
    cp -aL /etc/dbus-1/. "$HTTP_RUNTIME/etc-dbus-1/" 2>/dev/null || true
fi
if [ "$MODE" = "bench" ]; then
    printf 'seed=%s\nmax_seconds=%s\nmode=%s\ntrials=%s\n' "$SEED" "$MAX_SECONDS" "$MODE" "$TRIALS" > "$HTTP_RUNTIME/court-config"
else
    printf 'seed=%s\nmax_seconds=%s\nmode=%s\n' "$SEED" "$MAX_SECONDS" "$MODE" > "$HTTP_RUNTIME/court-config"
fi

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
    /usr/lib/locale /usr/share/xkeyboard-config-2 /usr/share/X11/locale /usr/share/libinput \
    /usr/share/dbus-1 /etc/dbus-1 2>/dev/null || true
cp -a "$R/share/dbus-1/." /usr/share/dbus-1/ 2>/dev/null || true
cp -a "$R/etc-dbus-1/." /etc/dbus-1/ 2>/dev/null || true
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
mode_arg=$(awk -F= '$1 == "mode" { print $2; exit }' "$R/court-config" 2>/dev/null || echo court)
case "$mode_arg" in
    bench)
        trials_arg=$(awk -F= '$1 == "trials" { print $2; exit }' "$R/court-config" 2>/dev/null || echo 10)
        set -- --base /tmp/nested-bench --input-fifo /tmp/nested-input.fifo --input-ready /tmp/nested-input.ready \
            --seed "$seed_arg" --max-seconds "$max_arg" --trials "$trials_arg"
        if [ -n "$ART_DIR" ]; then
            set -- "$@" --artifacts-dir "$ART_DIR"
        fi
        "$R/pikes-bin" nested-bench "$@"
        rc=$?
        echo "PIKES-NESTED: coordinator_exit=$rc"
        echo "PIKES-NESTED: input_fixture_log=$(tail -n 6 /tmp/nested-input.log 2>/dev/null | tr '\n' ' ' | head -c 400)"
        echo "PIKES-NESTED: hypr_nested_log=$(tail -n 10 /tmp/hypr-nested.log 2>/dev/null | tr '\n' ' ' | head -c 600)"
        ;;
    *)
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
        ;;
esac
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
    printf 'mode=%s\n' "$MODE"
    printf 'dbus_run_session_staged=%s\n' "$([ -e "$HTTP_RUNTIME/dbus-run-session" ] && echo yes || echo no)"
    printf 'dbus_daemon_staged=%s\n' "$([ -e "$HTTP_RUNTIME/dbus-daemon" ] && echo yes || echo no)"
    printf 'dbus_share_staged=%s\n' "$([ -d "$HTTP_RUNTIME/share/dbus-1" ] && echo yes || echo no)"
    printf 'dri_files=%s\n' "$(find "$HTTP_RUNTIME/dri" -type f 2>/dev/null | wc -l | tr -d ' ')"
    printf 'dri_bytes=%s\n' "$(du -sb "$HTTP_RUNTIME/dri" 2>/dev/null | awk '{print $1}')"
    printf 'swrast_dri_staged=%s\n' "$([ -e "$HTTP_RUNTIME/dri/swrast_dri.so" ] && echo yes || echo no)"
    printf 'libdril_dri_staged=%s\n' "$([ -e "$HTTP_RUNTIME/dri/libdril_dri.so" ] && echo yes || echo no)"
    printf 'gallium_staged=%s\n' "$(ls "$HTTP_RUNTIME/lib"/libgallium* 2>/dev/null | head -n1 | sed 's#.*/##' || true)"
} > "$OUT/runtime-manifest.txt"

# Prepare writable guest artifact share (optional evidence output).
GUEST_OUT="$OUT/guest-out"
rm -rf "$GUEST_OUT"
mkdir -p "$GUEST_OUT" "$HTTP_RUNTIME"
chmod 0777 "$GUEST_OUT"

rm -f "$SERIAL"
log "booting QEMU TCG guest (timeout=${GUEST_TIMEOUT}s) with virtio-gpu 1280x720"
boot_start="$(date +%s)"
set +e
timeout -k 3 -s TERM "$GUEST_TIMEOUT" qemu-system-x86_64 \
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
    printf 'guest_timeout_s=%s\n' "$GUEST_TIMEOUT"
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
    printf 'nested_mode=nested-%s\n' "$MODE"
    printf 'nested_seed=%s\n' "$SEED"
    printf 'nested_max_seconds=%s\n' "$MAX_SECONDS"
    if [ "$MODE" = "bench" ]; then
        printf 'nested_trials=%s\n' "$TRIALS"
    fi
    printf 'guest_artifacts=%s\n' "$GUEST_OUT"
} > "$OUT/guest-metrics.txt"

if [ "$oversize" = "yes" ]; then
    printf 'PIKES-NESTED-CONTAINER: status=SERIAL_OVERSIZE original_bytes=%s cap=%s\n' "$serial_bytes" "$SERIAL_MAX_BYTES"
fi
if [ "$qemu_exit" = "124" ] || { [ "$qemu_exit" = "137" ] && [ "$guest_wall" -ge "$GUEST_TIMEOUT" ]; }; then
    printf 'PIKES-NESTED-CONTAINER: status=TIMEOUT guest_timeout_s=%s guest_wall_s=%s\n' "$GUEST_TIMEOUT" "$guest_wall"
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
