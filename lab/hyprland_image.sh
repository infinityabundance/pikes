#!/bin/sh
# Builds the optional pinned compatibility-reference image layer on top of the
# existing pinned Omarchy lab image. This is the explicit network phase
# (`./lab/run compat-image`); execution (`./lab/run compat-court`) is offline.
#
# Inputs: pinned Arch snapshot pacman config at /etc/pacman.conf, base lab image
# filesystem, writable artifact directory at /lab/out.
# Outputs: installed unmodified extra/hyprland package closure plus small
# unmodified Wayland probe clients; version/package receipts under /lab/out.
#
# No Python, no host devices, no network during execution. The image build
# itself runs in the bounded container as root.
set -eu

. /pikes/lab/manifest.env

OUT=/lab/out
log() { printf 'hyprland-image: %s\n' "$*"; }
die() { printf 'hyprland-image: FAIL: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" = "0" ] || die "compat image builder must run as root inside its private container"
[ -d "$OUT" ] || die "missing output directory $OUT"
[ -r /etc/pacman.conf ] || die "missing pinned /etc/pacman.conf"
[ -f /etc/pikes-lab-omarchy ] || die "base image is not the pinned Omarchy lab image"

rm -f "$OUT/packages.txt" "$OUT/compat-packages.txt" \
    "$OUT/hyprland-version.txt" "$OUT/hyprctl-version.txt" \
    "$OUT/wayland-info-version.txt" "$OUT/grim-version.txt" \
    "$OUT/seatd-version.txt" "$OUT/hyprland-files.txt" \
    "$OUT/sizes.txt" "$OUT/binary-sha256.txt"

log "base=$(cat /etc/pikes-lab-omarchy) snapshot=$PIKES_ARCH_SNAPSHOT packages=$PIKES_HYPRLAND_PACKAGES"
log "downloading pinned compatibility packages (bounded network phase)"
pacman -Sy --noconfirm --disable-download-timeout >"$OUT/pacman-sync.log" 2>&1 \
    || { cat "$OUT/pacman-sync.log" >&2; die "pacman -Sy failed"; }
# shellcheck disable=SC2086
pacman -S --noconfirm --needed --disable-download-timeout $PIKES_HYPRLAND_PACKAGES >"$OUT/pacman-install.log" 2>&1 \
    || { cat "$OUT/pacman-install.log" >&2; die "pacman install failed"; }

# No Python anywhere (same rule as the primary lab image).
if command -v python3 >/dev/null 2>&1 || command -v python >/dev/null 2>&1; then
    pacman -Rdd --noconfirm python python3 >/dev/null 2>&1 || true
fi
if command -v python3 >/dev/null 2>&1 || command -v python >/dev/null 2>&1; then
    die "python still present in compat image"
fi

hypr_ver="$(pacman -Q hyprland 2>/dev/null | awk '{print $2}')"
[ -n "$hypr_ver" ] || die "hyprland package not installed"
[ "$hypr_ver" = "$PIKES_HYPRLAND_VERSION_PIN" ] \
    || die "hyprland version mismatch: installed=$hypr_ver pinned=$PIKES_HYPRLAND_VERSION_PIN"
[ -x /usr/bin/Hyprland ] || die "/usr/bin/Hyprland missing"
[ -x /usr/bin/hyprctl ] || die "/usr/bin/hyprctl missing"
[ -x /usr/bin/wayland-info ] || die "/usr/bin/wayland-info missing"
[ -x /usr/bin/grim ] || die "/usr/bin/grim missing"
[ -x /usr/bin/seatd ] || die "/usr/bin/seatd missing"
[ -x /usr/bin/foot ] || die "/usr/bin/foot missing"

{
    printf 'base=%s\n' "$(cat /etc/pikes-lab-omarchy)"
    printf 'snapshot=%s\n' "$PIKES_ARCH_SNAPSHOT"
} > "$OUT/build-info.txt"

Hyprland --version > "$OUT/hyprland-version.txt" 2>&1 || true
hyprctl --version > "$OUT/hyprctl-version.txt" 2>&1 || true
wayland-info --version > "$OUT/wayland-info-version.txt" 2>&1 || true
grim -h > "$OUT/grim-version.txt" 2>&1 || true
seatd -v > "$OUT/seatd-version.txt" 2>&1 || true
[ -s "$OUT/hyprland-version.txt" ] || die "Hyprland --version produced no output"

pacman -Q > "$OUT/packages.txt"
for p in hyprland aquamarine hyprutils hyprlang hyprwire hyprcursor \
         hyprgraphics hyprland-guiutils wayland-utils grim seatd mesa \
         libdrm libinput libglvnd systemd-libs foot wayland
do
    pacman -Q "$p" 2>/dev/null || true
done > "$OUT/compat-packages.txt"

# Record installed Hyprland asset/plugin-free file layout for reproducible
# guest staging and differential analysis (no plugin loading is implemented).
{
    find /usr/share/hyprland /usr/lib/hyprland /usr/share/wayland-protocols 2>/dev/null | sort || true
} > "$OUT/hyprland-files.txt"

sha256sum /usr/bin/Hyprland /usr/bin/hyprctl /usr/bin/seatd /usr/bin/foot \
    /usr/bin/wayland-info /usr/bin/grim > "$OUT/binary-sha256.txt"

du -sh /usr/bin/Hyprland /usr/bin/hyprctl /usr/share/hyprland \
    /usr/lib/dri /usr/lib/libgallium-*.so /usr/lib/libEGL_mesa.so.0 2>/dev/null \
    > "$OUT/sizes.txt" || true

log "installed hyprland=$hypr_ver aquamarine=$(awk '$1=="aquamarine"{print $2}' "$OUT/compat-packages.txt")"
log "hyprland version: $(head -n1 "$OUT/hyprland-version.txt")"
log "python absent, binaries present, receipts written to $OUT"
