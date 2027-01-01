# Standalone distributable Omarchy powered by Pikes image.
# Independent tag/context; shares only the pinned Arch base image digest and
# package snapshot with the other deployments. Package list contains no
# Hyprland/Hyprland-support packages and no Python. Pikes authority/adapter
# binaries are produced by the bounded offline lab build (build-context.sh)
# and verified by SHA-256 at image assembly; no compiler runs in this image.
ARG BASE_IMAGE=archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334
FROM ${BASE_IMAGE}

ARG ARCH_SNAPSHOT=2026/12/20
ARG OMARCHY_TAG=v4.6.3
ARG OMARCHY_COMMIT=470ba00c2fc246eaa5903863d9a81c48225687e1
ARG OMARCHY_REPO=https://github.com/omacom/omarchy.git
ARG QUICKSHELL_VERSION=0.3.2-1
ARG CAGE_VERSION=0.3.1-1
ARG PACKAGES_LOCK_SHA256=b29d01533e1cd6e3b28f49b96fa22eea8fe3ff81f477fa0fc5b939f8b7d637da
ARG PACKAGE_ARTIFACTS_LOCK_SHA256=f5fcf2f706ba1e689e8fbb783c0992fb29ae0f1fa8def76d7091e1d845aeea1a
# Default desktop account password for the disposable guest (documented in
# README.md; change it with --build-arg. No fake unlock path is provided).
ARG PIKES_DESKTOP_PASSWORD=pikes

ENV LANG=C.UTF-8 LC_ALL=C.UTF-8
COPY pacman.conf /etc/pacman.conf
COPY packages.lock /opt/pikes/packages.lock
COPY package-artifacts.lock /opt/pikes/package-artifacts.lock
COPY context/context.lock /opt/pikes/context.lock
COPY context/bin/pikes /usr/bin/pikes
COPY context/bin/pikes-compat-lua /usr/bin/pikes-compat-lua
COPY context/bin/pikes-compat-hypr /usr/bin/pikes-compat-hypr
COPY scripts/build-initramfs.sh /opt/pikes/scripts/build-initramfs.sh
COPY scripts/entrypoint.sh /opt/pikes/scripts/entrypoint.sh
COPY scripts/guest-boot.sh /opt/pikes/guest-boot.sh
COPY scripts/viewer-session.sh /opt/pikes/scripts/viewer-session.sh
COPY pam/omarchy-lock-password /etc/pam.d/omarchy-lock-password
COPY patches/software-renderer-effects.patch /opt/pikes/patches/software-renderer-effects.patch

RUN set -eu; \
    [ "$(sha256sum /opt/pikes/packages.lock | awk '{print $1}')" = "$PACKAGES_LOCK_SHA256" ]; \
    [ "$(sha256sum /opt/pikes/package-artifacts.lock | awk '{print $1}')" = "$PACKAGE_ARTIFACTS_LOCK_SHA256" ]; \
    chmod 755 /usr/bin/pikes /usr/bin/pikes-compat-lua /usr/bin/pikes-compat-hypr; \
    grep -qx 'features=nested-presenter' /opt/pikes/context.lock; \
    for b in pikes pikes-compat-lua pikes-compat-hypr; do \
        want="$(awk -F= -v k="${b}_sha256" '$1 == k { print $2; exit }' /opt/pikes/context.lock)"; \
        [ -n "$want" ] || { echo "missing context hash for $b" >&2; exit 1; }; \
        got="$(sha256sum "/usr/bin/$b" | awk '{print $1}')"; \
        [ "$want" = "$got" ] || { echo "context binary hash mismatch: $b" >&2; exit 1; }; \
    done; \
    pacman -Syu --noconfirm --disable-download-timeout; \
    pacman -S --noconfirm --needed --disable-download-timeout \
        wayland wayland-protocols libxkbcommon mesa libdrm seatd systemd-libs \
        libglvnd libinput foot ttf-dejavu ttf-jetbrains-mono-nerd noto-fonts-emoji \
        quickshell wl-clipboard pipewire pipewire-pulse wireplumber \
        xdg-desktop-portal xdg-desktop-portal-gtk inotify-tools \
        omarchy-themes-backgrounds qt6-imageformats \
        fastfetch xdg-terminal-exec yyjson socat playerctl upower wayland-utils \
        lua jq perl util-linux bash coreutils findutils gawk sed grep diffutils \
        fontconfig xkeyboard-config glibc pam polkit xorg-xwayland \
        qemu-system-x86 qemu-hw-display-virtio-gpu qemu-hw-display-virtio-gpu-pci \
        cpio zstd libarchive kmod git shadow cage desktop-file-utils \
        shared-mime-info hicolor-icon-theme xdg-utils gtk-update-icon-cache \
        cairo pixman grim; \
    for f in /var/cache/pacman/pkg/*.pkg.tar.zst; do \
        [ -e "$f" ] || continue; \
        b="${f##*/}"; \
        want="$(awk -F '\t' -v b="$b" '$3 == b { print $4; exit }' /opt/pikes/package-artifacts.lock)"; \
        [ -n "$want" ] || { echo "unpinned cached package artifact: $b" >&2; exit 1; }; \
        got="$(sha256sum "$f" | awk '{print $1}')"; \
        [ "$want" = "$got" ] || { echo "cached package artifact digest mismatch: $b expected=$want got=$got" >&2; exit 1; }; \
    done; \
    awk -F '\t' '$5 == "omarchy" { print $3 }' /opt/pikes/package-artifacts.lock | while IFS= read -r b; do \
        [ -f "/var/cache/pacman/pkg/$b" ] || { echo "missing pinned omarchy artifact: $b" >&2; exit 1; }; \
    done; \
    if command -v python3 >/dev/null 2>&1 || command -v python >/dev/null 2>&1; then \
        echo "python present after image assembly" >&2; exit 1; \
    fi; \
    pacman -Q > /tmp/installed.txt; \
    awk 'NR==FNR { lock[$1]=$2; next } { if ($1 in lock) { if (lock[$1] != $2) { printf "version mismatch %s=%s expected=%s\n", $1, $2, lock[$1] > "/dev/stderr"; bad=1 } } else { printf "package not pinned in packages.lock: %s %s\n", $1, $2 > "/dev/stderr"; bad=1 } } END { exit bad }' \
        /opt/pikes/packages.lock /tmp/installed.txt; \
    [ "$(pacman -Q quickshell | awk '{print $2}')" = "$QUICKSHELL_VERSION" ]; \
    [ "$(pacman -Q cage | awk '{print $2}')" = "$CAGE_VERSION" ]; \
    [ -x /usr/bin/pikes ] && [ -x /usr/bin/pikes-compat-lua ] && [ -x /usr/bin/pikes-compat-hypr ]; \
    [ -x /usr/bin/quickshell ] && [ -x /usr/bin/foot ] && [ -x /usr/bin/cage ]; \
    ln -sf /usr/bin/pikes-compat-hypr /usr/local/bin/hyprctl; \
    mkdir -p /usr/share/omarchy; \
    git -C /usr/share/omarchy init -q; \
    git -C /usr/share/omarchy remote add origin "$OMARCHY_REPO"; \
    git -C /usr/share/omarchy fetch --depth 1 origin "$OMARCHY_COMMIT"; \
    git -C /usr/share/omarchy checkout -q FETCH_HEAD; \
    [ "$(git -C /usr/share/omarchy rev-parse HEAD)" = "$OMARCHY_COMMIT" ]; \
    git -C /usr/share/omarchy apply /opt/pikes/patches/software-renderer-effects.patch; \
    rm -rf /usr/share/omarchy/.git; \
    test -x /usr/share/omarchy/bin/omarchy; \
    test -d /usr/share/omarchy/shell; \
    test -d /usr/share/omarchy/config/hypr; \
    test -f /usr/share/omarchy/themes/tokyo-night/colors.toml; \
    printf '%s %s\n' "$OMARCHY_TAG" "$OMARCHY_COMMIT" > /etc/pikes-omarchy-release; \
    (groupadd -g 1000 pikes 2>/dev/null || true); \
    (useradd -u 1000 -g 1000 -M -d /tmp -s /bin/sh pikes 2>/dev/null || true); \
    [ -n "$PIKES_DESKTOP_PASSWORD" ] || { echo "PIKES_DESKTOP_PASSWORD must not be empty" >&2; exit 1; }; \
    printf 'pikes:%s\n' "$PIKES_DESKTOP_PASSWORD" | chpasswd; \
    chown root:root /etc/pam.d/omarchy-lock-password; \
    chmod 644 /etc/pam.d/omarchy-lock-password; \
    mkdir -p /opt/pikes-auth; \
    cp -p /etc/shadow /opt/pikes-auth/shadow.seed; \
    chown 0:1234 /opt/pikes-auth/shadow.seed; \
    chmod 640 /opt/pikes-auth/shadow.seed; \
    [ -f /etc/pam.d/system-local-login ] || { echo "missing /etc/pam.d/system-local-login" >&2; exit 1; }; \
    for m in pam_faillock pam_unix pam_permit pam_env; do \
        [ -f "/usr/lib/security/$m.so" ] || { echo "missing PAM module $m" >&2; exit 1; }; \
    done; \
    mkdir -p /opt/pikes/guest /opt/pikes/state /opt/pikes/evidence \
        /var/lib/pikes-desktop/state /var/lib/pikes-desktop/evidence \
        /mnt/state /mnt/evidence /proc /sys /dev /run /tmp /var/tmp; \
    chmod 755 /opt/pikes/scripts/build-initramfs.sh /opt/pikes/scripts/entrypoint.sh \
        /opt/pikes/guest-boot.sh /opt/pikes/scripts/viewer-session.sh; \
    /opt/pikes/scripts/build-initramfs.sh pikes /opt/pikes/guest; \
    test -s /opt/pikes/guest/vmlinuz; \
    test -s /opt/pikes/guest/initramfs.cpio.zst; \
    chown 1000:1000 /opt/pikes/state /opt/pikes/evidence \
        /var/lib/pikes-desktop/state /var/lib/pikes-desktop/evidence; \
    pacman -Q > /opt/pikes/installed-packages.lock; \
    pacman -Scc --noconfirm >/dev/null; \
    rm -rf /tmp/* /var/tmp/* /var/cache/pacman/pkg/*

ENV OMARCHY_PATH=/usr/share/omarchy
ENV PATH=/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ENV HOME=/tmp
USER 1000:1000
WORKDIR /tmp
STOPSIGNAL SIGTERM
ENTRYPOINT ["/opt/pikes/scripts/entrypoint.sh"]
