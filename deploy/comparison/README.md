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
- `reference-packages.lock`, `candidate-packages.lock`,
  `harness-packages.lock`, `deployment.lock` — exact pins/versions.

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

One condition difference is recorded, not hidden: the reference runs
Hyprland directly on virtio-gpu, while the candidate runs Pikes through its
replaceable nested presenter into the pinned cage viewer host on the same
virtio-gpu/llvmpipe stack. This viewer-host overhead is part of the candidate
measurement and must be accounted for in any later analysis. Also **NOT RUN**
in D250: all image builds, Compose execution, QEMU boots and differential
measurements (bounded lab has no Docker socket). Pikes binaries were not
built in D250.
