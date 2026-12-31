#!/bin/sh
# Bounded build-time guest artifact builder for a Pikes deployment image.
#
# Runs as root only inside the deployment image build phase. Inputs: pinned
# Arch snapshot /etc/pacman.conf, deployment name and output directory.
# Outputs: vmlinuz, initramfs.cpio.zst and guest-meta.txt. The generated
# initramfs contains only the pinned kernel, static busybox and the small
# virtio/9p input module closure. It mounts the container root read-only over
# 9p as /mnt/host, mounts private tmpfs/proc/sys/dev and writable state/evidence
# shares, then chroots to /mnt/host and runs the deployment guest boot script.
# No network is used at runtime by the guest or the container.
set -eu

DEPLOY="${1:-}"
OUT="${2:-}"
log() { printf 'build-initramfs(%s): %s\n' "${DEPLOY:-?}" "$*"; }
die() { printf 'build-initramfs(%s): FAIL: %s\n' "${DEPLOY:-?}" "$*" >&2; exit 1; }

[ -n "$DEPLOY" ] || die "deployment name argument required"
[ -n "$OUT" ] || die "output directory argument required"
[ "$(id -u)" = "0" ] || die "guest image builder must run as root inside its private build container"
[ -r /etc/pacman.conf ] || die "missing pinned /etc/pacman.conf"
[ -r "/opt/$DEPLOY/guest-boot.sh" ] || die "missing guest boot script /opt/$DEPLOY/guest-boot.sh"
for cmd in bsdtar zstd cpio depmod modprobe pacman sha256sum; do
    command -v "$cmd" >/dev/null 2>&1 || die "missing build tool: $cmd"
done

WORK="/tmp/$DEPLOY-guest-work"
ROOT="$WORK/root"
rm -rf "$WORK"
mkdir -p "$WORK/pkg" "$WORK/ex" "$ROOT/bin" "$ROOT/dev" "$ROOT/proc" "$ROOT/sys" \
    "$ROOT/tmp" "$ROOT/mnt/host" "$ROOT/lib/modules" "$OUT"

log "downloading pinned snapshot guest packages linux/busybox (authorized build network phase)"
pacman -Sy --noconfirm --disable-download-timeout >"$WORK/pacman-sync.log" 2>&1 \
    || { cat "$WORK/pacman-sync.log" >&2; die "pacman -Sy failed"; }
pacman -Sw --noconfirm --disable-download-timeout --cachedir "$WORK/pkg" linux busybox \
    >"$WORK/pacman-dl.log" 2>&1 \
    || { cat "$WORK/pacman-dl.log" >&2; die "pacman download failed"; }

linux_pkg="$(find "$WORK/pkg" -maxdepth 1 -name 'linux-[0-9]*.pkg.tar.zst' | head -n1 || true)"
busybox_pkg="$(find "$WORK/pkg" -maxdepth 1 -name 'busybox-[0-9]*.pkg.tar.zst' | head -n1 || true)"
[ -n "$linux_pkg" ] || die "linux package not found at pinned snapshot"
[ -n "$busybox_pkg" ] || die "busybox package not found at pinned snapshot"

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

bsdtar -xOf "$linux_pkg" "$vmlinuz_entry" > "$OUT/vmlinuz"
[ -s "$OUT/vmlinuz" ] || die "extracted vmlinuz is empty"

bsdtar -xOf "$busybox_pkg" usr/bin/busybox > "$ROOT/bin/busybox"
chmod 755 "$ROOT/bin/busybox"
ln -sf busybox "$ROOT/bin/sh"
for applet in mount insmod modprobe mdev poweroff sync sha256sum cut uname sleep ls cat echo mkdir cp chmod readlink ln chroot; do
    "$ROOT/bin/busybox" --list | grep -qx "$applet" || die "busybox missing applet: $applet"
done

mod_base="$ROOT/lib/modules/$rel"
mkdir -p "$mod_base"
wanted="9p 9pnet 9pnet_virtio netfs virtio virtio_ring virtio_pci virtio-gpu virtio_dma_buf ttm drm_ttm_helper vkms uinput virtio_input"
for mod in $wanted; do
    entry="$(bsdtar -tf "$linux_pkg" | awk -v b="$mod.ko.zst" '$0 ~ "\/"b"$" { print; exit }')"
    if [ -z "$entry" ]; then
        case "$mod" in
            9p|9pnet|9pnet_virtio|netfs|virtio-gpu|virtio_dma_buf|ttm|drm_ttm_helper|uinput|virtio_input)
                die "required kernel module missing from pinned linux package: $mod.ko.zst" ;;
            *) continue ;;
        esac
    fi
    rm -rf "$WORK/ex"
    mkdir -p "$WORK/ex"
    bsdtar -xf "$linux_pkg" -C "$WORK/ex" "$entry" || die "extract failed: $entry"
    dest="$mod_base/${entry#usr/lib/modules/$rel/}"
    dest="${dest%.zst}"
    mkdir -p "$(dirname "$dest")"
    zstd -dq "$WORK/ex/$entry" -o "$dest" -f
    [ -s "$dest" ] || die "failed to decompress module: $entry"
done

depmod -b "$ROOT" "$rel" >"$WORK/depmod.log" 2>&1 || { cat "$WORK/depmod.log" >&2; die "depmod failed"; }
: > "$ROOT/modules.load"
for mod in 9p 9pnet_virtio virtio-gpu virtio_input uinput; do
    modprobe -d "$ROOT" -S "$rel" --show-depends "$mod" 2>>"$WORK/depmod.log" \
        | awk '$1 == "insmod" { print $2 }' || true
done | awk -v root="$ROOT/" '!seen[$0]++ { sub("^" root, ""); print }' > "$ROOT/modules.load"
[ -s "$ROOT/modules.load" ] || { cat "$WORK/depmod.log" >&2; die "empty module load list"; }
log "module load order: $(tr '\n' ' ' < "$ROOT/modules.load")"

cat > "$ROOT/init" <<'__INIT_EOF__'
#!/bin/sh
# Disposable deployment guest init. No host device, display, network or
# writable host mount is used: the container root is a read-only 9p share.
export PATH=/bin
/bin/busybox mount -t proc proc /proc 2>/dev/null || true
/bin/busybox mount -t sysfs sys /sys 2>/dev/null || true
/bin/busybox mount -t devtmpfs dev /dev 2>/dev/null || true
/bin/busybox mount -t devpts devpts /dev/pts 2>/dev/null || true
/bin/busybox mount -t tmpfs tmpfs /tmp 2>/dev/null || true
/bin/busybox mkdir -p /dev/input /mnt/host 2>/dev/null || true
echo "PIKES-GUEST: init=start kernel=$(/bin/busybox uname -r)"
while IFS= read -r m; do
    [ -n "$m" ] || continue
    if ! /bin/busybox insmod "/$m"; then
        echo "PIKES-GUEST: module_load=FAIL path=$m"
    fi
done < /modules.load
i=0
while [ "$i" -lt 100 ]; do
    set -- /dev/dri/card*
    [ -e "$1" ] && break
    /bin/busybox sleep 1
    i=$((i + 1))
done
for n in /dev/dri/*; do
    [ -e "$n" ] && echo "PIKES-GUEST: dev_dri=${n##*/}"
done
if ! /bin/busybox mount -t 9p -o trans=virtio,version=9p2000.L,ro,msize=1048576 hostroot /mnt/host; then
    echo "PIKES-GUEST: hostroot_mount=FAIL"
    /bin/busybox poweroff -f
fi
echo "PIKES-GUEST: hostroot_mount=OK"
for d in proc sys dev run tmp mnt/state mnt/evidence; do
    /bin/busybox mkdir -p "/mnt/host/$d" 2>/dev/null || true
done
/bin/busybox mount -t proc proc /mnt/host/proc 2>/dev/null || true
/bin/busybox mount -t sysfs sys /mnt/host/sys 2>/dev/null || true
/bin/busybox mount -t devtmpfs dev /mnt/host/dev 2>/dev/null || true
/bin/busybox mkdir -p /mnt/host/dev/pts /mnt/host/dev/shm /mnt/host/dev/input 2>/dev/null || true
/bin/busybox mount -t devpts devpts /mnt/host/dev/pts 2>/dev/null || true
/bin/busybox mount -t tmpfs -o size=512m tmpfs /mnt/host/tmp 2>/dev/null || true
/bin/busybox mount -t tmpfs -o size=128m tmpfs /mnt/host/run 2>/dev/null || true
/bin/busybox mount -t tmpfs -o size=64m tmpfs /mnt/host/dev/shm 2>/dev/null || true
/bin/busybox ln -sf /proc/self/fd /mnt/host/dev/fd 2>/dev/null || true
/bin/busybox mount -t 9p -o trans=virtio,version=9p2000.L,rw,msize=1048576 state /mnt/host/mnt/state 2>/dev/null \
    || echo "PIKES-GUEST: state_mount=FAIL"
/bin/busybox mount -t 9p -o trans=virtio,version=9p2000.L,rw,msize=1048576 evidence /mnt/host/mnt/evidence 2>/dev/null \
    || echo "PIKES-GUEST: evidence_mount=FAIL"
echo "PIKES-GUEST: init=exec /opt/__DEPLOY__/guest-boot.sh"
exec chroot /mnt/host /opt/__DEPLOY__/guest-boot.sh
__INIT_EOF__
sed -i "s|__DEPLOY__|$DEPLOY|g" "$ROOT/init"
chmod 755 "$ROOT/init"

find "$ROOT" -exec touch -h -d @0 {} + 2>/dev/null || true
(cd "$ROOT" && find . -mindepth 1 -print | LC_ALL=C sort \
    | cpio -o -H newc --reproducible --owner=0:0 --quiet) \
    | zstd -q -T1 -19 -o "$OUT/initramfs.cpio.zst" -f
[ -s "$OUT/initramfs.cpio.zst" ] || die "initramfs was not created"

{
    printf 'guest_format=1\n'
    printf 'deployment=%s\n' "$DEPLOY"
    printf 'kernel_package=linux\n'
    printf 'kernel_package_version=%s\n' "$linux_ver"
    printf 'kernel_release=%s\n' "$rel"
    printf 'busybox_package=busybox\n'
    printf 'busybox_package_version=%s\n' "$busybox_ver"
    printf 'kernel_image_sha256=%s\n' "$(sha256sum "$OUT/vmlinuz" | awk '{print $1}')"
    printf 'initramfs_sha256=%s\n' "$(sha256sum "$OUT/initramfs.cpio.zst" | awk '{print $1}')"
} > "$OUT/guest-meta.txt"

log "built $OUT/vmlinuz and $OUT/initramfs.cpio.zst (linux=$linux_ver busybox=$busybox_ver)"
rm -rf "$WORK"
