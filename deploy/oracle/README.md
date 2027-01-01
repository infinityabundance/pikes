# Oracle deployment — pinned unmodified Omarchy + Hyprland reference

Engineering infrastructure for reference observation/compatibility evidence.
Independent Compose project `pikes-oracle`, image
`pikes-oracle-omarchy:4.6.3-hyprland0.57.2-arch2026-12-20-d250`.

## Contents

- `compose.yaml` — single `oracle` service, own network/volumes/limits.
- `Dockerfile` — pinned Arch base digest, pinned snapshot `pacman.conf`,
  `packages.lock` exact-version verification, unmodified Omarchy v4.6.3
  commit checkout, QEMU and pinned guest kernel/initramfs builder.
- `packages.lock` / `deployment.lock` — exact package versions and pins;
  includes the same pinned session/font/theme/asset dependency closure
  (`pipewire`, `wireplumber`, `xdg-desktop-portal*`, `socat`,
  `qt6-imageformats`, `inotify-tools`, `omarchy-themes-backgrounds`,
  `fastfetch`, `xdg-terminal-exec`, `yyjson`, `ttf-jetbrains-mono-nerd`,
  `noto-fonts-emoji`, and the Omarchy package repository).
- `pam/omarchy-lock-password` — PAM lock-password config installed in the
  image with a real `pikes` password (`--build-arg PIKES_DESKTOP_PASSWORD`,
  default `pikes`; change it after deployment; no fake unlock).
- `scripts/build-initramfs.sh` — builds pinned guest `vmlinuz` and initramfs
  with only busybox, virtio-gpu/9p/virtio-input modules and a chroot init.
- `scripts/entrypoint.sh` — starts unprivileged QEMU TCG with read-only
  container-root 9p, independent state/evidence volumes, `-net none`, and a
  QEMU VNC display bound inside the container only.
- `scripts/guest-boot.sh` — runs desktop processes as uid 1000 in the
  standard `/run/user/1000` runtime layout, starts pinned `seatd`, the real
  D-Bus session bus, unmodified real Hyprland 0.57.2-5 on
  virtio-gpu/llvmpipe, PipeWire/WirePlumber/`pipewire-pulse`, GTK portals and
  activation environment, unmodified Omarchy Quickshell shell through the
  stock `omarchy-launch-shell` path (no direct Quickshell invocation), a
  terminal, and records evidence/`grim` capture to the evidence volume. It
  also stages the pinned stock theme/background/font assets, persists the
  font preference once, installs the honest `systemd-cat` shim and emits
  fail-closed readiness evidence.

## Run

```sh
# Static contract (inside the bounded lab):
./lab/run shell -- sh /pikes/deploy/validate.sh

# Authorized network build phase after review — not run in D250:
docker compose -f deploy/oracle/compose.yaml config
docker compose -f deploy/oracle/compose.yaml build
docker compose -f deploy/oracle/compose.yaml up -d --no-build
docker compose -f deploy/oracle/compose.yaml logs -f
docker compose -f deploy/oracle/compose.yaml down
```

Viewer: VNC on `127.0.0.1:5901` by default (`ORACLE_VNC_BIND` /
`ORACLE_VNC_PORT` are explicit external-access overrides). State and evidence
live in `pikes-oracle-state` and `pikes-oracle-evidence`; reset with
`docker compose -f deploy/oracle/compose.yaml down -v` only for this project.

## Honest status (D257 port; live execution NOT RUN)

Static deployment contract is implemented and validated. The startup/session
environment was ported from the proven standalone Pikes corrections, keeping
this deployment fully independent (no shared runtime, volumes or tags): per-user
`/run/user/1000` runtime owned by uid 1000, no `/tmp` session runtime
directory, standard desktop-user process ownership (uid 1000 via `setpriv`),
D-Bus session bus, PipeWire/WirePlumber/Pulse, portals and activation
environment, stock theme/background/font seeding with persisted font/theme
preferences, honest `systemd-cat` shim, PAM lock config with a real password,
and the stock `omarchy-launch-shell` launcher path.

The oracle remains the **unmodified upstream reference**: the comparison
images' `software-renderer-effects.patch` QML compatibility patch is
deliberately NOT applied here. Equivalent pinned stock dependencies and
assets are installed for a fair environment; upstream shell behaviour is not
changed.

`package-artifacts.lock` pins every package filename and SHA-256 from the
pinned Arch snapshot and Omarchy databases (SHA-256
`057b7e6f496c55b436180b5075f91138aad5d46364174a500974e6f85ea393d7`); the
Dockerfile checks the lock hash and verifies every cached downloaded
`.pkg.tar.zst` plus the required pinned `omarchy-themes-backgrounds` artifact
before `pacman -Scc`. Static validation passes; live image rebuild/download
verification is NOT RUN.

The image build, Compose execution, QEMU guest boot, Hyprland/Quickshell run
and VNC viewer are **NOT RUN** here: the bounded lab container intentionally
has no Docker socket. Unverified specifics: direct 9p chroot boot, QEMU VNC
with virtio-gpu, Seatd/libinput virtual-keyboard/mouse input path inside the
guest, live stock lock-screen/PAM authentication and the live
`omarchy-launch-shell` autostart/fallback path. Only static `sh -n`,
`deploy/validate.sh` and `git diff --check` were run. No compatibility, visual
or performance result is claimed here; existing D247–D249 lab evidence remains
the only executed desktop evidence.
