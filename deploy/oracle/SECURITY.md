# Oracle deployment security contract

- **Project independence.** Own `name: pikes-oracle`, own image tag, own
  `pikes-oracle-net` network, own `pikes-oracle-state` and
  `pikes-oracle-evidence` volumes. No reference to `deploy/pikes`,
  `deploy/comparison`, their tags, volumes or runtime.
- **Containers.** `privileged: false`, `cap_drop: [ALL]`,
  `security_opt: [no-new-privileges:true]`, `user: 1000:1000`,
  `read_only: true`, private tmpfs `/tmp` and `/run`, `init: true`.
- **No host access.** Named volumes only; no host Wayland/X11 socket, input,
  seat, DRM/GPU device, system/session bus, home directory or Docker socket.
  Environment-level host display/session variables are unset at entrypoint.
- **Guest isolation.** QEMU TCG (`-accel tcg`), no `/dev/kvm`, `-net none`,
  no host devices; container root shared read-only over 9p; only the two
  independent named volumes are writable shares inside the disposable guest.
  Guest root has no host authority beyond the read-only container filesystem
  and those volumes.
- **Resources.** 16 GiB memory ceiling with equal `memswap_limit` (zero extra
  swap), 256 PIDs, 2 CPUs, `nofile=4096`, `core=0`. Guest memory is bounded to
  1024 MiB by default and checked in the 256–2048 MiB range.
- **Viewer/network.** VNC is published only on `127.0.0.1:5901` by default.
  External binding requires explicitly setting `ORACLE_VNC_BIND`; the guest
  itself has no network (`-net none`). Image build is the authorized network
  phase; runtime uses no network fetch.
- **Pinned inputs.** Base image digest, Arch snapshot, Omarchy commit,
  Hyprland/Quickshell versions and every installed package version are pinned
  and verified at image assembly; no `:latest` and no Python.
- **Not verified in D250.** Docker/Compose/image execution and guest VNC
  input path were not executed inside the bounded lab (no Docker socket).
