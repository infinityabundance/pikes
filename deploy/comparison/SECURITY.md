# Comparison deployment security contract

- **Project independence.** Own `name: pikes-comparison`, three dedicated
  image tags, own volumes `pikes-comparison-reference-state`,
  `pikes-comparison-reference-evidence`, `pikes-comparison-candidate-state`,
  `pikes-comparison-candidate-evidence`, `pikes-comparison-report`. It never
  references the standalone oracle or Pikes deployment tags/volumes/runtime.
- **Containers.** All services: `privileged: false`, `cap_drop: [ALL]`,
  `security_opt: [no-new-privileges:true]`, `user: 1000:1000`,
  `read_only: true`, private tmpfs `/tmp` and `/run`, `init: true`, no ports,
  `network_mode: none`.
- **No host access.** Named volumes only; no host Wayland/X11, input, seat,
  GPU/DRM, system/session bus, home directory or Docker socket. No host bind
  mounts; container entrypoints unset host display/session variables.
- **Guest isolation.** Each instance runs its own unprivileged QEMU TCG guest
  (`-accel tcg`, no `/dev/kvm`, `-net none`, no host devices) with read-only
  9p container root and its own state/evidence named volumes. The two
  instances do not share guest state or sockets; only the harness reads the
  two evidence volumes read-only after both complete.
- **Resources.** Reference and candidate each 8 GiB (`8589934592` bytes;
  aggregate 16 GiB ceiling), equal `memswap_limit` (zero extra swap), 256
  PIDs, 2 CPUs, `nofile=4096`, `core=0`. Harness 512 MiB, 128 PIDs, 1 CPU,
  equal swap limit. Guest memory bounded to 1024 MiB.
- **Pinned inputs.** Base image digest, Arch snapshot, Omarchy commit,
  packages and Pikes context SHA-256 values are verified at build; no
  `:latest`, no Python. Candidate package lock and runtime contain no
  reference-compositor dependency or hidden instance.
- **Not verified in D250.** No Docker/Compose/image/QEMU execution happened
  in the bounded lab (no Docker socket); static validation only.
