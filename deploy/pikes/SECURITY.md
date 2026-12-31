# Pikes deployment security contract

- **Standalone independence.** Own `name: pikes-desktop`, own image tag,
  `pikes-desktop-net`, `pikes-desktop-state` and `pikes-desktop-evidence`
  volumes. No oracle/comparison/lab runtime references, no Hyprland package
  or binary, no hidden reference compositor instance. The only compatibility
  adapters are the transparent external `pikes-compat-hypr` (Hyprland IPC
  compatibility) and `pikes-compat-lua` (stock Omarchy Lua config) binaries.
- **Container hardening.** `privileged: false`, `cap_drop: [ALL]`,
  `security_opt: [no-new-privileges:true]`, `user: 1000:1000`,
  `read_only: true`, private tmpfs `/tmp` and `/run`, `init: true`,
  `nofile=4096`, `core=0`.
- **No host access.** Named volumes only; no host Wayland/X11 socket, input,
  seat, GPU/DRM, system/session bus, home directory or Docker socket. No host
  display/session variables are inherited (entrypoint unsets them).
- **Guest isolation.** Unprivileged QEMU TCG (`-accel tcg`, no `/dev/kvm`,
  `-net none`, no host devices). Container root is shared read-only over 9p;
  only the independent state/evidence named volumes are writable shares in
  the disposable guest. Input reaches the desktop only through QEMU's virtual
  keyboard/mouse into the isolated guest; lock/input isolation remains owned
  by the Pikes authority.
- **Resources.** 16 GiB memory ceiling (`17179869184` bytes) with equal
  `memswap_limit` (zero extra swap), 256 PIDs, 2 CPUs, private tmpfs caps.
  Guest memory bounded to 1024 MiB (checked 256–2048 MiB).
- **Viewer binding.** The isolated QEMU VNC viewer publishes on
  `127.0.0.1:5900` by default. External access requires explicit
  `PIKES_VIEWER_BIND` (e.g. `0.0.0.0`) or `PIKES_VIEWER_PORT` selection; no
  host display/input/GPU is ever passed through.
- **Supply chain.** Base image digest, Arch snapshot, Omarchy commit,
  Quickshell/cage/QEMU/guest versions and every installed package version are
  pinned and verified; Pikes binaries are built only in the bounded lab and
  SHA-256 verified at image assembly; no `:latest`, no Python.
- **Not verified in D250.** Docker/Compose/image build, guest boot, viewer
  access, input path and interactive desktop were not executed inside the
  bounded lab (no Docker socket).
