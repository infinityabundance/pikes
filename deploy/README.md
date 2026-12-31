# Pikes deployment programme (D250 / D242 §H)

Three **independent** Docker Compose deployments. They are not profiles,
variants, or services of one Compose project or one shared runtime image. Each
owns its directory, Compose project name, image tag(s), Dockerfile(s),
entrypoint/guest scripts, lifecycle, state/evidence volumes, runtime
directories and resource limits. Only the pinned Arch base image digest and
pinned Arch snapshot package repositories are shared; no runtime image layer,
volume, socket, network or image tag crosses a deployment boundary.

| Deployment | Path | Purpose | Compose project | Image tag(s) |
|---|---|---|---|---|
| Oracle | `deploy/oracle/compose.yaml` | Complete pinned unmodified Omarchy v4.6.3 + Hyprland 0.57.2-5 reference (engineering infrastructure) | `pikes-oracle` | `pikes-oracle-omarchy:4.6.3-hyprland0.57.2-arch2026-12-20-d250` |
| Comparison | `deploy/comparison/compose.yaml` | Independent differential laboratory with isolated reference and candidate guests and a harness | `pikes-comparison` | `pikes-comparison-reference:4.6.3-hyprland0.57.2-arch2026-12-20-d250`, `pikes-comparison-candidate:4.6.3-pikes-d250-arch2026-12-20`, `pikes-comparison-harness:arch2026-12-20-d250` |
| Pikes | `deploy/pikes/compose.yaml` | Standalone distributable Omarchy powered by Pikes | `pikes-desktop` | `pikes-desktop-omarchy:4.6.3-pikes-d250-arch2026-12-20` |

## Shared pins

All deployments resolve packages from the pinned Arch snapshot `2026/12/20`
and build on `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`.
Pinned Omarchy `v4.6.3` commit
`470ba00c2fc246eaa5903863d9a81c48225687e1`, Quickshell `0.3.2-1`, Hyprland
`0.57.2-5` (reference deployments only), cage `0.3.1-1` (candidate/Pikes
viewer host), QEMU `11.1.4-1`, guest Linux `7.3.9.arch1-1`, busybox
`1.36.1-4`, Rust `1.100.1`. Each `deployment.lock` records image tags,
package-lock SHA-256 and resource ceilings; each package lock contains exact
package versions verified at image assembly. No `:latest` tag is used.

## Isolation contract (all deployments)

- No privileged containers (`privileged: false`, `cap_drop: ALL`,
  `no-new-privileges:true`), non-root user `1000:1000`, read-only container
  root, private `/tmp` and `/run` tmpfs.
- No host Wayland/X11 socket, input/seat, GPU/DRM, system/session bus,
  home-directory or Docker-socket mounts. Only deployment-owned named volumes
  are mounted. No host bind mounts.
- QEMU TCG guests run with `-accel tcg`, no `/dev/kvm`, `-net none`, no host
  devices and a read-only 9p share of the container root. Guest state and
  evidence are separate writable 9p shares backed by independent named volumes.
- Memory limits preserve the 16 GiB programme ceiling: oracle/Pikes 16 GiB
  (`17179869184` bytes), comparison reference/candidate 8 GiB each (aggregate
  16 GiB) plus a 512 MiB harness. `memswap_limit == mem_limit` (zero extra
  swap); 256 PIDs; 2 CPUs per instance (harness 1 CPU/128 PIDs); `nofile=4096`,
  `core=0`.
- Image assembly is the explicit authorized network phase (`pacman` snapshot,
  pinned Omarchy git commit, guest kernel/busybox download). Runtime guests
  and containers use no network; the bounded lab container itself has no
  Docker socket. Compose runtime/build execution is **NOT RUN** in this
  increment.

## Commands and lifecycle

Run static validation first (offline, inside the bounded lab):

```sh
./lab/run shell -- sh /pikes/deploy/validate.sh
```

After an authorized bounded image-build phase (see each deployment README;
never on the host, never outside the bounded lab safeguards):

```sh
docker compose -f deploy/oracle/compose.yaml config
docker compose -f deploy/oracle/compose.yaml build
docker compose -f deploy/oracle/compose.yaml up -d --no-build
docker compose -f deploy/oracle/compose.yaml logs -f
docker compose -f deploy/oracle/compose.yaml down
```

The same pattern applies to `deploy/pikes/compose.yaml` (default `up` starts
the standalone desktop; the VNC viewer is published on `127.0.0.1:5900` by
default) and `deploy/comparison/compose.yaml` (run to completion; the harness
waits for both isolated instances and writes `comparison-report.txt`). Reset
commands remove the deployment's own named volumes only; never run them
against another deployment's volumes.

## Honest status in D250

Implemented: three independent compose deployments, Dockerfiles, pinned
package locks and deployment locks, entrypoint/guest boot scripts, guest
initramfs builders, Pikes bounded build-context scripts, comparison workload
and harness, and `deploy/validate.sh` static contract validation (run PASS in
the bounded lab). Not built and not executed in D250: no Docker/Compose or
image build is possible inside the bounded lab container (the host Docker
socket is deliberately not mounted), the Pikes context binaries were not
built, and no interactive desktop, viewer, differential, visual, performance,
latency or parity result is claimed. See each deployment README/SECURITY for
its exact implemented-versus-unverified boundary.
