#!/bin/sh
# Builds the pinned, immutable guest artifacts for the disposable QEMU TCG
# guest inside a bounded builder container. This is the explicit network phase
# (`./lab/run drm-image`); execution (`./lab/run drm-court`) is offline.
#
# Inputs: pinned Arch snapshot pacman config at /etc/pacman.conf, repository at
# /pikes (read-only), writable flat artifact directory at /lab/guest.
# Outputs under /lab/guest:
#   vmlinuz              pinned guest kernel bzImage
#   initramfs.cpio.zst   busybox static init + pinned kernel modules + init
#   kernel-config.txt    decompressed embedded kernel config
#   packages.txt         pinned guest package name/version manifest
#   guest-meta.txt       key=value build metadata consumed by the launcher
#
# No Python, no loop devices, no privileged tools. Scratch lives in /tmp.
set -eu

. /pikes/lab/manifest.env

OUT=/lab/guest
WORK=/tmp/pikes-guest-work
ROOT="$WORK/root"

log() { printf 'drm-image: %s\n' "$*"; }
die() { printf 'drm-image: FAIL: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" = "0" ] || die "guest image builder must run as root inside its private container"
[ -d "$OUT" ] || die "missing output directory $OUT"
[ -r /etc/pacman.conf ] || die "missing pinned /etc/pacman.conf"

rm -rf "$WORK"
mkdir -p "$WORK/pkg" "$WORK/ex" "$ROOT/bin" "$ROOT/dev" "$ROOT/proc" "$ROOT/sys" \
    "$ROOT/tmp" "$ROOT/mnt/runtime" "$ROOT/lib64" "$ROOT/usr/lib"
rm -f "$OUT/vmlinuz" "$OUT/initramfs.cpio.zst" "$OUT/kernel-config.txt" \
    "$OUT/packages.txt" "$OUT/guest-meta.txt"

log "snapshot=$PIKES_ARCH_SNAPSHOT packages=$PIKES_GUEST_PACKAGES"
log "downloading pinned guest packages (bounded network phase)"
pacman -Sy --noconfirm --disable-download-timeout >"$WORK/pacman-sync.log" 2>&1 \
    || { cat "$WORK/pacman-sync.log" >&2; die "pacman -Sy failed"; }
# shellcheck disable=SC2086
pacman -Sw --noconfirm --disable-download-timeout --cachedir "$WORK/pkg" \
    $PIKES_GUEST_PACKAGES >"$WORK/pacman-dl.log" 2>&1 \
    || { cat "$WORK/pacman-dl.log" >&2; die "pacman download failed"; }

linux_pkg=""
busybox_pkg=""
for f in "$WORK"/pkg/linux-[0-9]*.pkg.tar.zst; do
    [ -f "$f" ] && linux_pkg="$f" && break
done
for f in "$WORK"/pkg/busybox-[0-9]*.pkg.tar.zst; do
    [ -f "$f" ] && busybox_pkg="$f" && break
done
[ -n "$linux_pkg" ] || die "linux package not downloaded at snapshot $PIKES_ARCH_SNAPSHOT"
[ -n "$busybox_pkg" ] || die "busybox package not downloaded at snapshot $PIKES_ARCH_SNAPSHOT"

pkg_field() {
    bsdtar -xOf "$1" .PKGINFO | awk -F' = ' -v k="$2" '$1 == k { print $2; exit }'
}
linux_ver="$(pkg_field "$linux_pkg" pkgver)"
busybox_ver="$(pkg_field "$busybox_pkg" pkgver)"
[ -n "$linux_ver" ] || die "could not read linux pkgver"
[ -n "$busybox_ver" ] || die "could not read busybox pkgver"

vmlinuz_entry="$(bsdtar -tf "$linux_pkg" | awk '/\/vmlinuz$/ { print; exit }')"
[ -n "$vmlinuz_entry" ] || die "vmlinuz not found in linux package"
rel="$(printf '%s' "$vmlinuz_entry" | sed -n 's|^usr/lib/modules/\([^/]*\)/vmlinuz$|\1|p')"
[ -n "$rel" ] || die "could not derive kernel release from $vmlinuz_entry"
log "linux=$linux_ver release=$rel busybox=$busybox_ver"

# 1. Kernel image.
bsdtar -xOf "$linux_pkg" "$vmlinuz_entry" > "$OUT/vmlinuz"
[ -s "$OUT/vmlinuz" ] || die "extracted vmlinuz is empty"

# 2. Kernel config: decompress the zstd bzImage payload to vmlinux, then extract
#    the embedded gzip IKCFG_ST..IKCFG_ED blob. The payload is first located by
#    its zstd frame magic; a false match is skipped if the output is not ELF or
#    lacks IKCFG_ST.
zmagic="$(printf '\050\265\057\375')"
config_ok=0
for zoff in $(LC_ALL=C grep -aob "$zmagic" "$OUT/vmlinuz" | cut -d: -f1); do
    tmp_raw="$WORK/vmlinux.raw"
    rm -f "$tmp_raw"
    tail -c +"$((zoff + 1))" "$OUT/vmlinuz" | zstd -dc > "$tmp_raw" 2>/dev/null || true
    [ -s "$tmp_raw" ] || continue
    head4="$(dd if="$tmp_raw" bs=1 count=4 status=none | od -An -tx1 | tr -d ' \n')"
    [ "$head4" = "7f454c46" ] || continue
    st="$(LC_ALL=C grep -aob "IKCFG_ST" "$tmp_raw" | head -n1 | cut -d: -f1 || true)"
    ed="$(LC_ALL=C grep -aob "IKCFG_ED" "$tmp_raw" | head -n1 | cut -d: -f1 || true)"
    [ -n "$st" ] && [ -n "$ed" ] && [ "$ed" -gt "$st" ] || continue
    tail -c +"$((st + 9))" "$tmp_raw" | head -c "$((ed - st - 8))" | gzip -dc > "$OUT/kernel-config.txt"
    [ -s "$OUT/kernel-config.txt" ] || continue
    config_ok=1
    break
done
rm -f "$WORK/vmlinux.raw"
[ "$config_ok" = "1" ] || die "could not extract embedded kernel config from vmlinuz"
log "kernel config extracted ($(wc -l < "$OUT/kernel-config.txt") lines)"

# Verify the config symbols the guest qualification and future DRM courts rely on.
for sym in \
    CONFIG_DRM=y CONFIG_DRM_KMS_HELPER=y CONFIG_DRM_GEM_SHMEM_HELPER=y \
    CONFIG_DRM_VKMS=m CONFIG_DRM_VIRTIO_GPU=m \
    CONFIG_UDMABUF=y CONFIG_DMABUF_HEAPS=y CONFIG_DMABUF_HEAPS_SYSTEM=y \
    CONFIG_VIRTIO=y CONFIG_VIRTIO_PCI=y CONFIG_VIRTIO_BLK=y CONFIG_EXT4_FS=y \
    CONFIG_NET_9P=m CONFIG_NET_9P_VIRTIO=m CONFIG_9P_FS=m \
    CONFIG_DEVTMPFS=y CONFIG_DEVTMPFS_MOUNT=y CONFIG_BLK_DEV_INITRD=y \
    CONFIG_RD_ZSTD=y CONFIG_IKCONFIG=y CONFIG_IKCONFIG_PROC=y \
    CONFIG_SERIAL_8250=y CONFIG_SERIAL_8250_CONSOLE=y \
    CONFIG_INPUT=y CONFIG_INPUT_EVDEV=y CONFIG_INPUT_UINPUT=m
do
    grep -qx "$sym" "$OUT/kernel-config.txt" || die "guest kernel config missing required symbol: $sym"
done

# 3. Static busybox userspace (no dynamic loader needed by the base initramfs).
bsdtar -xOf "$busybox_pkg" usr/bin/busybox > "$ROOT/bin/busybox"
chmod 755 "$ROOT/bin/busybox"
if ldd "$ROOT/bin/busybox" >/dev/null 2>&1; then
    ldd "$ROOT/bin/busybox" >&2 || true
    die "busybox is dynamically linked; expected static busybox"
fi
ln -sf busybox "$ROOT/bin/sh"
for applet in mount insmod modprobe depmod mdev poweroff sync zcat sha256sum cut uname sleep ls cat echo mkdir cp chmod readlink; do
    "$ROOT/bin/busybox" --list | grep -qx "$applet" || die "busybox missing applet: $applet"
done

# 4. Minimal kernel module closure. Decompress modules at build time so the
#    guest kernel loads uncompressed .ko files with busybox insmod (no kmod).
mkdir -p "$ROOT/lib/modules/$rel"
mod_paths="
drivers/gpu/drm/vkms/vkms.ko.zst
drivers/gpu/drm/virtio/virtio-gpu.ko.zst
drivers/gpu/drm/ttm/ttm.ko.zst
drivers/gpu/drm/drm_ttm_helper.ko.zst
drivers/virtio/virtio_dma_buf.ko.zst
fs/9p/9p.ko.zst
net/9p/9pnet.ko.zst
net/9p/9pnet_virtio.ko.zst
fs/netfs/netfs.ko.zst
drivers/input/misc/uinput.ko.zst
"
for path in $mod_paths; do
    src="usr/lib/modules/$rel/kernel/$path"
    rm -rf "$WORK/ex"
    mkdir -p "$WORK/ex"
    bsdtar -xf "$linux_pkg" -C "$WORK/ex" "$src" || die "missing module in linux package: $src"
    out="$ROOT/lib/modules/$rel/kernel/${path%.zst}"
    mkdir -p "$(dirname "$out")"
    zstd -dq "$WORK/ex/$src" -o "$out" -f
    [ -s "$out" ] || die "failed to decompress module: $src"
done

depmod -b "$ROOT" "$rel" >"$WORK/depmod.log" 2>&1 || { cat "$WORK/depmod.log" >&2; die "depmod failed"; }
: > "$ROOT/modules.load"
for m in $PIKES_GUEST_KERNEL_MODULES drm_ttm_helper; do
    modname="$(printf '%s' "$m" | tr '-' '_')"
    modprobe -d "$ROOT" -S "$rel" --show-depends "$modname" 2>>"$WORK/depmod.log" \
        | awk '$1 == "insmod" { print $2 }' || true
done | awk -v root="$ROOT/" '!seen[$0]++ { sub("^" root, ""); print }' > "$ROOT/modules.load"
[ -s "$ROOT/modules.load" ] || { cat "$WORK/depmod.log" >&2; die "empty module load list"; }
log "module load order: $(tr '\n' ' ' < "$ROOT/modules.load")"

# 5. Guest init script. Mounts pseudo-filesystems, loads the DRM/9p modules,
#    mounts the read-only runtime share, copies its loader, runs the current
#    dynamically linked probe binary and powers off deterministically.
cat > "$ROOT/init" <<'EOF'
#!/bin/sh
# Pikes disposable guest init (ramfs). All evidence is synthetic/virtual-kernel.
export PATH=/bin
/bin/busybox mount -t proc none /proc 2>/dev/null || true
/bin/busybox mount -t sysfs none /sys 2>/dev/null || true
/bin/busybox mount -t devtmpfs none /dev 2>/dev/null || true
/bin/busybox mount -t devpts none /dev/pts 2>/dev/null || true
/bin/busybox mount -t tmpfs none /tmp 2>/dev/null || true
/bin/busybox mkdir -p /dev/input 2>/dev/null || true
echo "PIKES-DRM: init=start kernel=$(/bin/busybox uname -r) uid=$(id -u 2>/dev/null || echo 0)"
if [ -r /proc/config.gz ]; then
    /bin/busybox zcat /proc/config.gz > /tmp/kernel-config 2>/dev/null
    echo "PIKES-DRM: kernel_config_sha256=$(/bin/busybox sha256sum /tmp/kernel-config | /bin/busybox cut -d' ' -f1)"
fi
modfail=0
while IFS= read -r m; do
    [ -n "$m" ] || continue
    if /bin/busybox insmod "/$m"; then
        echo "PIKES-DRM: module_load=OK path=$m"
    else
        echo "PIKES-DRM: module_load=FAIL path=$m"
        modfail=1
    fi
done < /modules.load
i=0
while [ "$i" -lt 50 ]; do
    set -- /dev/dri/card*
    [ -e "$1" ] && break
    /bin/busybox sleep 1
    i=$((i + 1))
done
for n in /dev/dri/*; do
    [ -e "$n" ] && echo "PIKES-DRM: dev_dri=${n##*/}"
done
[ -e /dev/udmabuf ] && echo "PIKES-DRM: node_udmabuf=present" || echo "PIKES-DRM: node_udmabuf=absent"
[ -e /dev/uinput ] && echo "PIKES-DRM: node_uinput=present" || echo "PIKES-DRM: node_uinput=absent"
if [ -d /dev/dma_heap ]; then
    for h in /dev/dma_heap/*; do
        [ -e "$h" ] && echo "PIKES-DRM: node_dma_heap=${h##*/}"
    done
fi
if /bin/busybox mount -t 9p -o trans=virtio,version=9p2000.L,ro,msize=1048576 runtime /mnt/runtime; then
    echo "PIKES-DRM: runtime_mount=OK"
else
    echo "PIKES-DRM: runtime_mount=FAIL"
fi
if [ -x /mnt/runtime/pikes ]; then
    if [ -f /mnt/runtime/lib/ld-linux-x86-64.so.2 ]; then
        /bin/busybox mkdir -p /lib64
        /bin/busybox cp /mnt/runtime/lib/ld-linux-x86-64.so.2 /lib64/ld-linux-x86-64.so.2
        /bin/busybox chmod 755 /lib64/ld-linux-x86-64.so.2
    fi
    echo "PIKES-DRM: probe_start binary_sha256=$(/bin/busybox sha256sum /mnt/runtime/pikes | /bin/busybox cut -d' ' -f1)"
    echo 1 > /proc/sys/kernel/printk 2>/dev/null || true
    export LD_LIBRARY_PATH=/mnt/runtime/lib
    /mnt/runtime/pikes drm-probe
    echo "PIKES-DRM: probe_exit=$?"
else
    echo "PIKES-DRM: probe_start=FAIL reason=missing_binary"
fi
echo "PIKES-DRM: init=poweroff modfail=$modfail"
/bin/busybox sync
/bin/busybox poweroff -f
EOF
chmod 755 "$ROOT/init"

# 6. Deterministic newc initramfs (sorted names, zero mtimes/ownership,
#    device-independent cpio output, single-threaded zstd).
find "$ROOT" -exec touch -h -d @0 {} + 2>/dev/null || true
(cd "$ROOT" && find . -mindepth 1 -print | LC_ALL=C sort \
    | cpio -o -H newc --reproducible --owner=0:0 --quiet) \
    | zstd -q -T1 -19 -o "$OUT/initramfs.cpio.zst" -f
[ -s "$OUT/initramfs.cpio.zst" ] || die "initramfs was not created"

# 7. Package manifest and metadata.
{
    printf 'busybox %s\n' "$busybox_ver"
    printf 'linux %s\n' "$linux_ver"
} > "$OUT/packages.txt"
{
    printf 'guest_format=1\n'
    printf 'arch_snapshot=%s\n' "$PIKES_ARCH_SNAPSHOT"
    printf 'kernel_package=linux\n'
    printf 'kernel_package_version=%s\n' "$linux_ver"
    printf 'kernel_release=%s\n' "$rel"
    printf 'busybox_package=busybox\n'
    printf 'busybox_package_version=%s\n' "$busybox_ver"
    printf 'guest_packages=%s\n' "$PIKES_GUEST_PACKAGES"
    printf 'guest_modules=%s\n' "$(tr '\n' ' ' < "$ROOT/modules.load" | sed 's/ *$//')"
} > "$OUT/guest-meta.txt"

log "packages.txt: $(tr '\n' ';' < "$OUT/packages.txt")"
sha256sum "$OUT/vmlinuz" "$OUT/initramfs.cpio.zst" "$OUT/kernel-config.txt" "$OUT/packages.txt"
log "artifacts written to $OUT"
