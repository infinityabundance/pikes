#!/bin/sh
# Builds the optional pinned Chromium browser layer on top of the existing
# pinned Omarchy lab image. This is the explicit network phase
# (`./lab/run browser-image`); execution (`./lab/run browser-court`) is offline.
#
# Inputs: pinned Arch snapshot pacman config at /etc/pacman.conf, base lab image
# filesystem, writable artifact directory at /lab/out.
# Outputs: installed unmodified extra/chromium package closure plus version,
# binary, size and package receipts under /lab/out.
#
# No Python, no host devices, no network during execution. The image build
# itself runs in the bounded container as root.
set -eu

. /pikes/lab/manifest.env

OUT=/lab/out
log() { printf 'browser-image: %s\n' "$*"; }
die() { printf 'browser-image: FAIL: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" = "0" ] || die "browser image builder must run as root inside its private container"
[ -d "$OUT" ] || die "missing output directory $OUT"
[ -r /etc/pacman.conf ] || die "missing pinned /etc/pacman.conf"
[ -f /etc/pikes-lab-omarchy ] || die "base image is not the pinned Omarchy lab image"

rm -f "$OUT/packages.txt" "$OUT/browser-packages.txt" \
    "$OUT/chromium-version.txt" "$OUT/binary-sha256.txt" \
    "$OUT/sizes.txt" "$OUT/build-info.txt"

log "base=$(cat /etc/pikes-lab-omarchy) snapshot=$PIKES_ARCH_SNAPSHOT packages=$PIKES_BROWSER_PACKAGES"
log "downloading pinned browser packages (bounded network phase)"
pacman -Sy --noconfirm --disable-download-timeout >"$OUT/pacman-sync.log" 2>&1 \
    || { cat "$OUT/pacman-sync.log" >&2; die "pacman -Sy failed"; }
# shellcheck disable=SC2086
pacman -S --noconfirm --needed --disable-download-timeout $PIKES_BROWSER_PACKAGES >"$OUT/pacman-install.log" 2>&1 \
    || { cat "$OUT/pacman-install.log" >&2; die "pacman install failed"; }

# No Python anywhere (same rule as the primary and compat lab images).
if command -v python3 >/dev/null 2>&1 || command -v python >/dev/null 2>&1 \
    || pacman -Q python >/dev/null 2>&1; then
    pacman -Rdd --noconfirm python python3 >/dev/null 2>&1 || true
fi
if command -v python3 >/dev/null 2>&1 || command -v python >/dev/null 2>&1 \
    || pacman -Q python >/dev/null 2>&1; then
    die "python still present in browser image"
fi

chromium_ver="$(pacman -Q "$PIKES_BROWSER_PACKAGE" 2>/dev/null | awk '{print $2}')"
[ -n "$chromium_ver" ] || die "$PIKES_BROWSER_PACKAGE package not installed"
[ "$chromium_ver" = "$PIKES_CHROMIUM_VERSION_PIN" ] \
    || die "chromium version mismatch: installed=$chromium_ver pinned=$PIKES_CHROMIUM_VERSION_PIN"
[ -x /usr/bin/chromium ] || die "/usr/bin/chromium missing or not executable"

{
    printf 'base=%s\n' "$(cat /etc/pikes-lab-omarchy)"
    printf 'snapshot=%s\n' "$PIKES_ARCH_SNAPSHOT"
    printf 'chromium_package=%s\n' "$PIKES_BROWSER_PACKAGE"
    printf 'chromium_version=%s\n' "$chromium_ver"
} > "$OUT/build-info.txt"

# Receipt of the Chromium runtime closure selected for bounded analysis.
{
    pacman -Q "$PIKES_BROWSER_PACKAGE" 2>/dev/null || true
    for p in mesa libdrm libglvnd systemd-libs gtk3 nss nspr alsa-lib \
             libx11 libxcb libxkbcommon wayland fontconfig freetype2 harfbuzz \
             pango cairo libsecret libcups libpulse ffmpeg
    do
        pacman -Q "$p" 2>/dev/null || true
    done
} > "$OUT/browser-packages.txt"

# Verify the pinned binary reports the pinned version (bounded, no display).
mkdir -p /tmp/chromium-version-home
: > "$OUT/chromium-version.txt"
if HOME=/tmp/chromium-version-home TMPDIR=/tmp \
    timeout 20 /usr/bin/chromium --no-sandbox --version > "$OUT/chromium-version.txt" 2>&1; then
    :
fi
if ! grep -q "Chromium" "$OUT/chromium-version.txt" 2>/dev/null; then
    HOME=/tmp/chromium-version-home TMPDIR=/tmp \
        timeout 20 /usr/bin/chromium --version > "$OUT/chromium-version.txt" 2>&1 || true
fi
version_base="${PIKES_CHROMIUM_VERSION_PIN%-*}"
grep -q "Chromium $version_base" "$OUT/chromium-version.txt" 2>/dev/null \
    || die "chromium --version did not report pinned version $version_base: $(cat "$OUT/chromium-version.txt" 2>/dev/null)"
rm -rf /tmp/chromium-version-home

pacman -Q > "$OUT/packages.txt"
sha256sum /usr/bin/chromium > "$OUT/binary-sha256.txt"
if [ -f /usr/lib/chromium/chromium ] && [ ! /usr/bin/chromium -ef /usr/lib/chromium/chromium ]; then
    sha256sum /usr/lib/chromium/chromium >> "$OUT/binary-sha256.txt"
fi

du -sh /usr/bin/chromium /usr/lib/chromium /usr/share/chromium /etc/chromium 2>/dev/null \
    > "$OUT/sizes.txt" || true
if [ -d /usr/lib/chromium ]; then
    du -sh /usr/lib/chromium/* 2>/dev/null | sort -h | tail -n 20 >> "$OUT/sizes.txt" || true
fi

# Keep the immutable layer bounded: drop downloaded package caches/scratch.
pacman -Scc --noconfirm >/dev/null 2>&1 || true
rm -rf /tmp/* /var/tmp/* /var/cache/pacman/pkg/* 2>/dev/null || true

log "installed chromium=$chromium_ver"
log "chromium version: $(head -n1 "$OUT/chromium-version.txt")"
log "chromium sizes: $(tr '\n' ';' < "$OUT/sizes.txt" | head -c 512)"
log "python absent, binaries present, receipts written to $OUT"
