# Comparison deployment — independent differential laboratory

Independent Compose project `pikes-comparison` with two isolated single-use
guest instances and a local comparison harness. It does not use the standalone
oracle or Pikes deployment images, volumes, tags, networks or runtime: it
builds its own `pikes-comparison-reference`, `pikes-comparison-candidate` and
`pikes-comparison-harness` images.

## Contents

- `compose.yaml` — `reference`, `candidate` and `harness` services. Both
  instances use identical pinned Arch/Omarchy/packages/theme/virtual hardware
  (QEMU TCG, virtio-gpu 1280x720, llvmpipe, 1024 MiB guest, 2 CPUs), identical
  per-service limits (8 GiB each, aggregate 16 GiB) and the same shared
  workload. Harness runs only after both instances complete successfully.
- `Dockerfile.reference` — pinned Hyprland 0.57.2-5 + Omarchy v4.6.3.
- `Dockerfile.candidate` — pinned Pikes release binaries (built in the bounded
  lab by `scripts/build-context.sh`) + pinned cage 0.3.1-1 viewer host +
  Omarchy v4.6.3; no reference-compositor package.
- `Dockerfile.harness` — minimal pinned Arch shell/awk/jq report normalizer.
- `scripts/build-initramfs.sh`, `scripts/entrypoint-{reference,candidate}.sh`,
  `scripts/guest-boot-{reference,candidate}.sh`,
  `scripts/candidate-session.sh`, `scripts/workload.sh`,
  `scripts/compare-evidence.sh`, `scripts/build-context.sh`.
- `pam/omarchy-lock-password` — PAM lock-password config installed in both
  images with a real `pikes` password (`--build-arg PIKES_DESKTOP_PASSWORD`,
  default `pikes`; change it after deployment; no fake unlock).
- `patches/software-renderer-effects.patch` — applied identically to both the
  candidate and reference images so controlled rendering conditions match.
- `reference-packages.lock`, `candidate-packages.lock`,
  `harness-packages.lock`, `deployment.lock` — exact pins/versions (candidate
  lock identical to `deploy/pikes/packages.lock`; reference lock includes the
  same pinned session/font/theme/asset dependency closure).
- `reference-artifacts.lock`, `candidate-artifacts.lock`,
  `harness-artifacts.lock` — pinned package filenames and SHA-256 digests from
  the pinned Arch snapshot and Omarchy databases (reference
  `a908ba748480d73c7217602ba4ad1b5fb30ed396b0e1982358e0459f0a8c8266`,
  candidate
  `dba8a9e0d4f46519816cf2817f0c695b60ef6463dc88bc31c7f865730e128323`,
  harness
  `e6fbc8ac184c426357f320a344efa2012374034e54d8fc7e112ff8c0f5eec722`).
  Each Dockerfile verifies its copied artifact lock, every cached downloaded
  `.pkg.tar.zst` filename/digest, and the required pinned
  `omarchy-themes-backgrounds` artifact (where present in the lock) before
  `pacman -Scc`. Static validation passes; live image rebuild/download
  verification is NOT RUN.

## Build/run

```sh
# Build the candidate Pikes binaries inside the bounded lab (offline compile):
sh deploy/comparison/scripts/build-context.sh

# Static contract inside the bounded lab:
./lab/run shell -- sh /pikes/deploy/validate.sh

# Authorized bounded network build phase — not run in D250:
docker compose -f deploy/comparison/compose.yaml config
docker compose -f deploy/comparison/compose.yaml build
docker compose -f deploy/comparison/compose.yaml up --abort-on-container-exit
docker compose -f deploy/comparison/compose.yaml logs
```

Evidence is written to `pikes-comparison-reference-evidence`,
`pikes-comparison-candidate-evidence` and `pikes-comparison-report`
(`comparison-report.txt`). Reset only these project volumes with
`docker compose -f deploy/comparison/compose.yaml down -v`.

## Evidence scope and honest limitations

The shared workload starts a deterministic foot terminal, queries monitors/
clients/workspaces/layers through the same `hyprctl` command name (real
`hyprctl` in reference; transparent external Pikes compatibility adapter in
candidate), switches workspace 1→2 and back, captures frames with `grim`, and
records process RSS. The harness compares normalized observations and
preserves raw JSON/frames; it does **not** claim pixel, visual, compatibility
or performance parity (no image decoder; pixel comparison is `NOT_RUN`).

## D257 equivalent pinned environment (sources only; live execution NOT RUN)

Both guest scripts were ported independently from the proven standalone Pikes
startup corrections without any runtime coupling:

- Both guests run desktop processes as uid 1000 (`pikes`) with the standard
  private runtime directory `XDG_RUNTIME_DIR=/run/user/1000` (mode 0700) and
  consistent Wayland socket discovery; all former `/tmp/viewer-run`,
  `/tmp/pikes-run` and `/tmp/run` session runtime paths are removed.
- Both start the same session services: `dbus-daemon` on `$XDG_RUNTIME_DIR/bus`,
  PipeWire/WirePlumber/`pipewire-pulse`, GTK portals and
  `dbus-update-activation-environment --all` (no systemd user manager).
- Both seed the pinned stock configuration, Tokyo Night theme/background
  assets (`omarchy-themes-backgrounds`, `qt6-imageformats`), Nerd/emoji fonts
  and the persisted `omarchy-font-set` preference once (no reset per boot),
  install the honest `$HOME/.local/bin/systemd-cat` shim (`journald_absent`
  evidence, bounded log, `exec "$@"`) and the shipped PAM config/password.
- Neither guest invokes Quickshell directly. The candidate uses the stock
  autostart `omarchy-launch-shell` path through the Lua adapter's marked
  `session-exec ... role locker-launcher` role (with the same bounded fallback)
  and admits `/usr/bin/quickshell` as a trusted locker; the reference uses the
  same stock `omarchy-launch-shell` launcher under real Hyprland and invokes it
  once with the identical desktop environment only if stock autostart did not
  start the shell, recording that fallback honestly.
- The candidate and reference images apply the same identical
  `patches/software-renderer-effects.patch` and run with the same
  `QT_QUICK_BACKEND=software` rendering environment. The unmodified upstream
  oracle is not patched (see `deploy/oracle`).

One condition difference is recorded, not hidden: the reference runs
Hyprland directly on virtio-gpu, while the candidate runs Pikes through its
replaceable nested presenter into the pinned cage viewer host on the same
virtio-gpu/llvmpipe stack. This viewer-host overhead is part of the candidate
measurement and must be accounted for in any later analysis. Also **NOT RUN**:
all image builds, Compose execution, QEMU boots and differential measurements
(bounded lab has no Docker socket). Pikes binaries were not built here; only
static `sh -n`, `deploy/validate.sh` and `git diff --check` verification ran.
