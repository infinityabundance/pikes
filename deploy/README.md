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
package-lock and package-artifact-lock SHA-256 values, and resource ceilings;
each package lock contains exact package versions verified at image assembly,
and each artifact lock pins the exact downloaded package filename and SHA-256.
No `:latest` tag is used.

## Package artifact digest pinning (D257)

Every deployment has a package artifact lock alongside its package lock:

| File | Rows | Rows from `omarchy` | SHA-256 |
|---|---:|---|---|
| `pikes/package-artifacts.lock` | 382 | `omarchy-themes-backgrounds` | `f5fcf2f706ba1e689e8fbb783c0992fb29ae0f1fa8def76d7091e1d845aeea1a` |
| `comparison/candidate-artifacts.lock` | 382 | `omarchy-themes-backgrounds` | `f5fcf2f706ba1e689e8fbb783c0992fb29ae0f1fa8def76d7091e1d845aeea1a` |
| `comparison/reference-artifacts.lock` | 437 | `omarchy-themes-backgrounds` | `057b7e6f496c55b436180b5075f91138aad5d46364174a500974e6f85ea393d7` |
| `comparison/harness-artifacts.lock` | 360 | none | `48e19471a1ee937d5d693bc1c4a7121b8aa9d4653e71a88de98187dffcf9a0c7` |
| `oracle/package-artifacts.lock` | 437 | `omarchy-themes-backgrounds` | `057b7e6f496c55b436180b5075f91138aad5d46364174a500974e6f85ea393d7` |

Each data line is tab-separated
`<name>\t<version>\t<filename>\t<sha256>\t<repo>`, sorted by name then version.
Digests come from `%SHA256SUM%` of the pinned Arch snapshot `2026/12/20`
core+extra databases and the pinned Omarchy stable database
(`https://pkgs.omarchy.org/stable/x86_64/omarchy.db`); repository precedence
matches `pacman.conf` (`core`, then `extra`, then `omarchy`). Pikes and
candidate artifact locks are identical in content, as are reference and oracle.
The reference/oracle locks also pin the transient `python` package artifact
their pinned closure downloads and the Dockerfiles remove before image
finalisation; `deploy/validate.sh` permits artifact rows absent from the
package lock only for the explicitly named transient removal set (`python`,
`llvm-lit`) so the package lock itself can still forbid Python.

Each Dockerfile copies its artifact lock, fixes
`ARG PACKAGE_ARTIFACTS_LOCK_SHA256=<digest>` and checks the copied lock's
SHA-256 before use. After `pacman -Syu`/`pacman -S` and before
`pacman -Scc`/cache cleanup, the build fails if any cached
`/var/cache/pacman/pkg/*.pkg.tar.zst` has no exact pinned filename or its
SHA-256 differs, and requires every `repo == omarchy` artifact in the lock to
be present in the cache and verified. The Omarchy repository uses
`SigLevel = Optional TrustAll`, so its artifacts are never trusted without
digest verification. Packages inherited from the pinned base image are
covered by the `BASE_IMAGE` digest; the build verifies downloaded artifacts
and requires the pinned omarchy artifact(s). Existing installed
name/version checks are unchanged. Each `deployment.lock` records the
artifact lock filename and SHA-256 (`package_artifacts_lock` for Pikes/oracle;
`reference_`/`candidate_`/`harness_package_artifacts_lock` for comparison).

Offline/static checks in `deploy/validate.sh` (no network, no Python) verify
that every artifact lock exists, its SHA-256 matches both the Dockerfile ARG
and `deployment.lock`, every package-lock row has a matching artifact row with
a filename and 64-hex SHA-256, Pikes/candidate artifact locks are identical,
and every Dockerfile has the post-install cache verification and omarchy
artifact requirement before `pacman -Scc`. The cache-verification shell logic
was also exercised offline in the bounded lab with synthetic matched, unpinned,
tampered-digest and missing-omarchy cases. **Live image builds and package
download/digest verification were RUN on 2027-01-01 through the explicitly
authorized host Docker phase** for the standalone Pikes deployment, oracle
and all three comparison images (reference, candidate, harness); see each
deployment README and `docs/evidence.md` for the exact results. The bounded
lab container itself still has no Docker socket.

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

## Honest status in D250 / D257 port

Implemented: three independent compose deployments, Dockerfiles, pinned
package locks and deployment locks, entrypoint/guest boot scripts, guest
initramfs builders, Pikes bounded build-context scripts, comparison workload
and harness, and `deploy/validate.sh` static contract validation (run PASS in
the bounded lab).

D257 startup-equivalence port (sources updated, static checks only): the
comparison candidate/reference and oracle guests now use the same proven
per-user `/run/user/1000` runtime layout (uid 1000 desktop processes, no
`/tmp` session runtime directories), the same pinned session services (D-Bus,
PipeWire/WirePlumber/Pulse, GTK portals, activation environment), stock
configuration/theme/background/font seeding with persisted preferences, the
honest `systemd-cat` shim and PAM lock config with a documented real desktop
password (`PIKES_DESKTOP_PASSWORD`, default `pikes`, change after deployment;
no fake unlock). Quickshell is never launched directly: the candidate uses the
stock `omarchy-launch-shell` path via the marked locker-launcher role with
`/usr/bin/quickshell` in the trusted-locker allowlist; the reference and
oracle use the stock `omarchy-launch-shell` launcher under real Hyprland
(documented one-shot fallback only if autostart fails). The comparison
candidate and reference apply the same `software-renderer-effects.patch` and
run identical software-rendering settings so rendering conditions match;
the oracle remains the unmodified upstream reference and is deliberately not
patched. All package locks were reconciled with the pinned session/font/
theme/asset dependency closure (Pikes and candidate locks identical;
reference and oracle locks identical; hash fields updated). All three
deployments remain fully independent with no runtime coupling.

D257 package artifact digest pinning (static/offline only): all five artifact
locks were generated from the pinned Arch snapshot and Omarchy databases,
Dockerfiles verify the artifact lock and downloaded package `.pkg.tar.zst`
filenames/digests before cache cleanup plus required omarchy artifacts, and
deployment locks record the artifact lock SHA-256 values (see the table and
section above). `deploy/validate.sh` passes statically in the bounded lab
(PASS=139 FAIL=0) and the cache-verification shell logic passed synthetic
matched/unpinned/tampered/missing-omarchy offline checks. Live image rebuilds
and network package download verification were NOT RUN.

Not built and not executed here: no Docker/Compose or image build is possible
inside the bounded lab container (the host Docker socket is deliberately not
mounted), the Pikes context binaries were not built, and no interactive
desktop, viewer, differential, visual, performance, latency or parity result
is claimed. Only static checks (`sh -n`, `deploy/validate.sh`, offline
cache-verification shell exercise) were run for this increment. See each
deployment README/SECURITY for its exact implemented-versus-unverified
boundary.
