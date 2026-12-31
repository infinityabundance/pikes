# Oracle deployment — pinned unmodified Omarchy + Hyprland reference

Engineering infrastructure for reference observation/compatibility evidence.
Independent Compose project `pikes-oracle`, image
`pikes-oracle-omarchy:4.6.3-hyprland0.57.2-arch2026-12-20-d250`.

## Contents

- `compose.yaml` — single `oracle` service, own network/volumes/limits.
- `Dockerfile` — pinned Arch base digest, pinned snapshot `pacman.conf`,
  `packages.lock` exact-version verification, unmodified Omarchy v4.6.3
  commit checkout, QEMU and pinned guest kernel/initramfs builder.
- `packages.lock` / `deployment.lock` — exact package versions and pins.
- `scripts/build-initramfs.sh` — builds pinned guest `vmlinuz` and initramfs
  with only busybox, virtio-gpu/9p/virtio-input modules and a chroot init.
- `scripts/entrypoint.sh` — starts unprivileged QEMU TCG with read-only
  container-root 9p, independent state/evidence volumes, `-net none`, and a
  QEMU VNC display bound inside the container only.
- `scripts/guest-boot.sh` — starts pinned `seatd`, unmodified real Hyprland
  0.57.2-5 on virtio-gpu/llvmpipe, unmodified Omarchy Quickshell shell, a
  terminal and records evidence/`grim` capture to the evidence volume.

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

## Honest status (D250)

Static deployment contract is implemented and validated. The image build,
Compose execution, QEMU guest boot, Hyprland/Quickshell run and VNC viewer are
**NOT RUN** in D250: the bounded lab container intentionally has no Docker
socket. Unverified specifics: direct 9p chroot boot, QEMU VNC with
virtio-gpu, Seatd/libinput virtual-keyboard/mouse input path inside the guest,
and complete stock Omarchy package/application/theme asset coverage (the
pinned package lock is the existing pinned fixture closure, not a full
Omarchy installer package set). No compatibility, visual or performance result
is claimed here; existing D247–D249 lab evidence remains the only executed
desktop evidence.
