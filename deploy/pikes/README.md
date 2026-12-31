# Pikes deployment — standalone Omarchy powered by Pikes

Independent distributable deployment: Compose project `pikes-desktop`, image
`pikes-desktop-omarchy:4.6.3-pikes-d250-arch2026-12-20`. It has no
reference-compositor runtime dependency, no hidden reference instance and no
oracle/comparison coupling. Its package lock and image contain no Hyprland or
Hyprland-support packages; the transparent external `pikes-compat-hypr`
adapter and `hyprctl` shim expose the stock Omarchy compatibility interface
without running Hyprland.

## Architecture

- `Dockerfile` — pinned Arch base digest + snapshot, exact-version package
  verification, full pinned Omarchy v4.6.3 checkout, pinned QEMU/cage/
  Quickshell/Omarchy runtime, and Pikes release binaries from
  `context/bin/` verified against `context/context.lock` (no compiler runs in
  the image; binaries are built in the bounded lab by
  `scripts/build-context.sh` with the existing `nested-presenter` feature).
- `scripts/build-initramfs.sh` — pinned guest kernel + static busybox +
  virtio-gpu/virtio-input/9p module closure; read-only container-root 9p
  chroot init.
- `scripts/entrypoint.sh` — unprivileged QEMU TCG guest with virtio-gpu
  1280x720, virtio keyboard/mouse, `-net none`, no host devices/display/input;
  QEMU VNC viewer published on `127.0.0.1:5900` by default.
- `scripts/guest-boot.sh` — starts pinned cage 0.3.1-1 as an external
  wlroots viewer host on the isolated virtual display and launches the Pikes
  desktop session.
- `scripts/viewer-session.sh` — starts the Pikes authority with its
  replaceable nested presentation worker, the external Hyprland-IPC and Lua
  config adapters, the unmodified Omarchy Quickshell shell and a terminal.
  The Pikes CLI/API is real inside the desktop: open the terminal and run
  `pikes status`, `pikes ctl status`, `pikes diagnose`, `pikes events --json`,
  etc. (`PIKES_RUNTIME_DIR=/tmp/pikes-run` is exported in the desktop shell;
  the authority owns `ctl.sock`).

## Build and run

The Pikes deployment image requires bounded lab built binaries first (never
compile on the host):

```sh
sh deploy/pikes/scripts/build-context.sh          # bounded lab offline build
./lab/run shell -- sh /pikes/deploy/validate.sh   # static contract

# Authorized bounded network build phase — not run in D250:
docker compose -f deploy/pikes/compose.yaml config
docker compose -f deploy/pikes/compose.yaml build
docker compose -f deploy/pikes/compose.yaml up -d --no-build
docker compose -f deploy/pikes/compose.yaml logs -f
```

Viewer: VNC client to `127.0.0.1:5900` (default). Input enters through QEMU's
virtual keyboard/mouse into the isolated guest's evdev/seatd/libinput/cage path
and then Pikes's trusted nested input source; lock/input isolation remains in
the Pikes authority. No host display/input/GPU is used. External viewer access
requires explicitly setting `PIKES_VIEWER_BIND` (for example `0.0.0.0`) and/or
`PIKES_VIEWER_PORT`; the default stays `127.0.0.1`. Reset only this project:
`docker compose -f deploy/pikes/compose.yaml down -v`.

## Honest status (D250) — implemented vs blocked/unverified

Implemented and statically validated: compose/Dockerfile/scripts/package
pins, independence/non-dependency checks, context build helper, guest
initramfs builder, VNC localhost-default port contract and evidence mounts.

**NOT RUN / NOT VERIFIED in D250:** image assembly, Compose `up`, QEMU guest
boot (9p chroot path), cage/seatd/libinput virtual input, Pikes nested
presenter rendering into cage, interactive desktop, VNC viewer access and
real Pikes/Rust code change (none; production authority/deps/budgets are
unchanged). Known blockers/gaps recorded honestly:

1. The bounded lab container has no Docker socket, so Docker/Compose image
   build/run cannot execute here (host Docker socket must stay outside).
2. A browser-accessible noVNC viewer is not provided: the available pinned
   `wayvnc` package pulls ffmpeg/vapoursynth/Python, which violates the
   project "no Python anywhere" rule; the implemented viewer is an isolated
   virtual-display QEMU VNC endpoint (any local VNC client), not a browser UI.
3. Pikes has no direct production DRM/KMS presenter yet; standalone output
   uses the existing feature-gated nested presenter with pinned cage as an
   external viewer host (cage is not a Pikes dependency of the authority).
   This viewer-host path and its input mapping are unverified.
4. The package lock is the existing pinned Omarchy fixture closure plus the
   pinned cage/grim viewer closure; full stock Omarchy application set,
   wallpaper/theme assets and D-Bus/PAM/systemd/uwsm services are not staged
   or verified here (stock launcher remains direct Quickshell as in D249).
5. No compatibility, visual, performance, latency or parity claim is made.
   Existing D247–D249 bounded lab evidence remains the only executed desktop
   evidence.
