# Standalone oracle deployment image: complete pinned unmodified
# Omarchy v4.6.3 + Hyprland 0.57.2-5 reference on pinned Arch snapshot.
# Independent tag/context; shares only the pinned Arch base image digest and
# package snapshot with the other deployments. No profiles, no shared runtime.
ARG BASE_IMAGE=archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334
FROM ${BASE_IMAGE}

ARG ARCH_SNAPSHOT=2026/12/20
ARG OMARCHY_TAG=v4.6.3
ARG OMARCHY_COMMIT=470ba00c2fc246eaa5903863d9a81c48225687e1
ARG OMARCHY_REPO=https://github.com/omacom/omarchy.git
ARG HYPRLAND_VERSION=0.57.2-5
ARG QUICKSHELL_VERSION=0.3.2-1
ARG PACKAGES_LOCK_SHA256=ab1f9365ac2400269288840d61c7cf0b6ff8d95a583880902687549f40a3c755

ENV LANG=C.UTF-8 LC_ALL=C.UTF-8
COPY pacman.conf /etc/pacman.conf
COPY packages.lock /opt/pikes-oracle/packages.lock
COPY scripts/build-initramfs.sh /opt/pikes-oracle/build-initramfs.sh
COPY scripts/entrypoint.sh /opt/pikes-oracle/entrypoint.sh
COPY scripts/guest-boot.sh /opt/pikes-oracle/guest-boot.sh

RUN set -eu; \
    [ "$(sha256sum /opt/pikes-oracle/packages.lock | awk '{print $1}')" = "$PACKAGES_LOCK_SHA256" ]; \
    pacman -Syu --noconfirm --disable-download-timeout; \
    pacman -S --noconfirm --needed --disable-download-timeout \
        hyprland wayland-utils grim quickshell waybar foot wl-clipboard \
        jq perl lua util-linux bash coreutils findutils gawk sed grep diffutils \
        fontconfig ttf-dejavu mesa libdrm seatd systemd-libs libglvnd libinput \
        wayland wayland-protocols libxkbcommon xkeyboard-config glibc pam polkit \
        xorg-xwayland qemu-system-x86 qemu-hw-display-virtio-gpu \
        qemu-hw-display-virtio-gpu-pci cpio zstd libarchive kmod git shadow \
        desktop-file-utils shared-mime-info hicolor-icon-theme \
        xdg-utils xkeyboard-config; \
    pacman -Rdd --noconfirm python python3 llvm-lit >/dev/null 2>&1 || true; \
    if command -v python3 >/dev/null 2>&1 || command -v python >/dev/null 2>&1; then \
        echo "python present after image assembly" >&2; exit 1; \
    fi; \
    pacman -Q > /tmp/installed.txt; \
    awk 'NR==FNR { lock[$1]=$2; next } { if ($1 in lock) { if (lock[$1] != $2) { printf "version mismatch %s=%s expected=%s\n", $1, $2, lock[$1] > "/dev/stderr"; bad=1 } } else { printf "package not pinned in packages.lock: %s %s\n", $1, $2 > "/dev/stderr"; bad=1 } } END { exit bad }' \
        /opt/pikes-oracle/packages.lock /tmp/installed.txt; \
    [ "$(pacman -Q hyprland | awk '{print $2}')" = "$HYPRLAND_VERSION" ]; \
    [ "$(pacman -Q quickshell | awk '{print $2}')" = "$QUICKSHELL_VERSION" ]; \
    [ -x /usr/bin/Hyprland ] && [ -x /usr/bin/hyprctl ] && [ -x /usr/bin/quickshell ] && [ -x /usr/bin/foot ]; \
    mkdir -p /usr/share/omarchy; \
    git -C /usr/share/omarchy init -q; \
    git -C /usr/share/omarchy remote add origin "$OMARCHY_REPO"; \
    git -C /usr/share/omarchy fetch --depth 1 origin "$OMARCHY_COMMIT"; \
    git -C /usr/share/omarchy checkout -q FETCH_HEAD; \
    [ "$(git -C /usr/share/omarchy rev-parse HEAD)" = "$OMARCHY_COMMIT" ]; \
    rm -rf /usr/share/omarchy/.git; \
    test -x /usr/share/omarchy/bin/omarchy; \
    test -d /usr/share/omarchy/shell; \
    test -d /usr/share/omarchy/config/hypr; \
    test -f /usr/share/omarchy/themes/tokyo-night/colors.toml; \
    printf '%s %s\n' "$OMARCHY_TAG" "$OMARCHY_COMMIT" > /etc/pikes-omarchy-release; \
    (groupadd -g 1000 pikes 2>/dev/null || true); \
    (useradd -u 1000 -g 1000 -M -d /tmp -s /bin/sh pikes 2>/dev/null || true); \
    mkdir -p /opt/pikes-oracle/guest /opt/pikes-oracle/state /opt/pikes-oracle/evidence \
        /var/lib/pikes-oracle/state /var/lib/pikes-oracle/evidence \
        /mnt/state /mnt/evidence /proc /sys /dev /run /tmp /var/tmp; \
    chmod 755 /opt/pikes-oracle/build-initramfs.sh /opt/pikes-oracle/entrypoint.sh /opt/pikes-oracle/guest-boot.sh; \
    /opt/pikes-oracle/build-initramfs.sh oracle /opt/pikes-oracle/guest; \
    test -s /opt/pikes-oracle/guest/vmlinuz; \
    test -s /opt/pikes-oracle/guest/initramfs.cpio.zst; \
    chown 1000:1000 /opt/pikes-oracle/state /opt/pikes-oracle/evidence \
        /var/lib/pikes-oracle/state /var/lib/pikes-oracle/evidence; \
    pacman -Q > /opt/pikes-oracle/installed-packages.lock; \
    pacman -Scc --noconfirm >/dev/null; \
    rm -rf /tmp/* /var/tmp/* /var/cache/pacman/pkg/*

ENV OMARCHY_PATH=/usr/share/omarchy
ENV PATH=/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ENV HOME=/tmp
USER 1000:1000
WORKDIR /tmp
STOPSIGNAL SIGTERM
ENTRYPOINT ["/opt/pikes-oracle/entrypoint.sh"]
