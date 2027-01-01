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
ARG PACKAGES_LOCK_SHA256=a1af9d171f1a242ec81c2429b0d3313e9b6e679d63345fd29d03838d89c92e00
ARG PACKAGE_ARTIFACTS_LOCK_SHA256=057b7e6f496c55b436180b5075f91138aad5d46364174a500974e6f85ea393d7
# Default desktop account password for the disposable guest (documented in
# README.md; change it with --build-arg. No fake unlock path is provided).
ARG PIKES_DESKTOP_PASSWORD=pikes

ENV LANG=C.UTF-8 LC_ALL=C.UTF-8
COPY pacman.conf /etc/pacman.conf
COPY packages.lock /opt/pikes-oracle/packages.lock
COPY package-artifacts.lock /opt/pikes-oracle/package-artifacts.lock
COPY scripts/build-initramfs.sh /opt/pikes-oracle/build-initramfs.sh
COPY scripts/entrypoint.sh /opt/pikes-oracle/entrypoint.sh
COPY scripts/guest-boot.sh /opt/pikes-oracle/guest-boot.sh
COPY pam/omarchy-lock-password /etc/pam.d/omarchy-lock-password

RUN set -eu; \
    [ "$(sha256sum /opt/pikes-oracle/packages.lock | awk '{print $1}')" = "$PACKAGES_LOCK_SHA256" ]; \
    [ "$(sha256sum /opt/pikes-oracle/package-artifacts.lock | awk '{print $1}')" = "$PACKAGE_ARTIFACTS_LOCK_SHA256" ]; \
    pacman -Syu --noconfirm --disable-download-timeout; \
    pacman -S --noconfirm --needed --disable-download-timeout \
        hyprland wayland-utils grim quickshell waybar foot wl-clipboard \
        jq perl lua util-linux bash coreutils findutils gawk sed grep diffutils \
        fontconfig ttf-dejavu ttf-jetbrains-mono-nerd noto-fonts-emoji \
        mesa libdrm seatd systemd-libs libglvnd libinput \
        wayland wayland-protocols libxkbcommon xkeyboard-config glibc pam polkit \
        pipewire pipewire-pulse wireplumber \
        xdg-desktop-portal xdg-desktop-portal-gtk inotify-tools \
        omarchy-themes-backgrounds qt6-imageformats \
        fastfetch xdg-terminal-exec yyjson socat \
        xorg-xwayland qemu-system-x86 qemu-hw-display-virtio-gpu \
        qemu-hw-display-virtio-gpu-pci cpio zstd libarchive kmod git shadow \
        desktop-file-utils shared-mime-info hicolor-icon-theme \
        xdg-utils xkeyboard-config; \
    for f in /var/cache/pacman/pkg/*.pkg.tar.zst; do \
        [ -e "$f" ] || continue; \
        b="${f##*/}"; \
        want="$(awk -F '\t' -v b="$b" '$3 == b { print $4; exit }' /opt/pikes-oracle/package-artifacts.lock)"; \
        [ -n "$want" ] || { echo "unpinned cached package artifact: $b" >&2; exit 1; }; \
        got="$(sha256sum "$f" | awk '{print $1}')"; \
        [ "$want" = "$got" ] || { echo "cached package artifact digest mismatch: $b expected=$want got=$got" >&2; exit 1; }; \
    done; \
    awk -F '\t' '$5 == "omarchy" { print $3 }' /opt/pikes-oracle/package-artifacts.lock | while IFS= read -r b; do \
        [ -f "/var/cache/pacman/pkg/$b" ] || { echo "missing pinned omarchy artifact: $b" >&2; exit 1; }; \
    done; \
    for p in python python3 llvm-lit; do \
        pacman -Rdd --noconfirm "$p" >/dev/null 2>&1 || true; \
    done; \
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
    mkdir -p /opt/pikes-oracle/guest /opt/pikes-oracle/state /opt/pikes-oracle/evidence \
        /var/lib/pikes-oracle/state /var/lib/pikes-oracle/evidence \
        /mnt/state /mnt/evidence /proc /sys /dev /run /tmp /var/tmp; \
    chmod 755 /opt/pikes-oracle/build-initramfs.sh /opt/pikes-oracle/entrypoint.sh /opt/pikes-oracle/guest-boot.sh; \
    /opt/pikes-oracle/build-initramfs.sh pikes-oracle /opt/pikes-oracle/guest; \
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
