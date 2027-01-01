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
  etc. (`PIKES_RUNTIME_DIR=/run/user/1000` is exported in the desktop shell;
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

## Session layout

Inside the disposable guest the desktop runs as unprivileged user `pikes`
(uid/gid 1000) with a standard user runtime directory:

- `XDG_RUNTIME_DIR=/run/user/1000` (private 0700 tmpfs, owned by uid 1000)
- `HOME=/mnt/state/home` (persisted state volume)
- cage viewer host (parent compositor) serves `$XDG_RUNTIME_DIR/wayland-0`
- Pikes serves the first free `wayland-N` (normally `wayland-1`) with its
  authority runtime files (`ready`, `ctl.sock`, `input.sock`) in
  `$XDG_RUNTIME_DIR`
- `pikes-compat-hypr` binds `$XDG_RUNTIME_DIR/hypr/pikes-desktop/`
  (`.socket.sock` and `.socket2.sock`) and registers the session identity
  `pikes-desktop`; the unmodified Lua adapter, Quickshell shell and terminal
  share the same session environment (`XDG_RUNTIME_DIR`, `WAYLAND_DISPLAY`,
  `HYPRLAND_INSTANCE_SIGNATURE`, `PIKES_RUNTIME_DIR`)

The shipped Omarchy config tree and Tokyo Night theme templates are staged in
`$HOME`, `ttf-jetbrains-mono-nerd` + `noto-fonts-emoji` are pinned, and
`omarchy-font-set "JetBrainsMono Nerd Font"` sets the monospace alias. The
The package lock is the exact pinned image closure (no `waybar`/`gpsd` transitively
pulling Python; no Python package). `package-artifacts.lock` pins every
package filename and SHA-256 from the pinned Arch snapshot and Omarchy
databases (SHA-256
`f5fcf2f706ba1e689e8fbb783c0992fb29ae0f1fa8def76d7091e1d845aeea1a`); the
Dockerfile checks the lock hash and verifies every cached downloaded
`.pkg.tar.zst` plus the required pinned `omarchy-themes-backgrounds` artifact
before `pacman -Scc`. Static validation passes; the live image rebuild with
package download/digest verification PASSED (2027-01-01, authorized host
Docker phase) including the D257 stock command dependency additions and
expanded software-renderer QML fallback patch.

## Honest status (D251) — live deployment verified

**RUN and verified on the host at the user's explicit request** (host Docker
Compose build/up and local TigerVNC client; the bounded lab itself still has
no Docker socket): image build, `docker compose up -d --no-build`, QEMU TCG
guest boot over 9p, seatd + cage DRM/llvmpipe viewer, Pikes nested presenter
(`presented` frames), Pikes authority session runtime, Hyprland compatibility
adapter sockets/identity, unmodified Omarchy Lua config (232 bindings, 9
startup commands), Quickshell 0.3.2 shell (6 mapped layers, 46 global
shortcuts), foot terminal, and a `grim` capture of the composed desktop
showing the stock bar with Nerd Font icons, theme colors, Pikes cyan focus
border and terminal. Evidence mounts contain `observation.txt`,
`pikes-status.txt`, `omarchy-state.txt`, `desktop.png`,
`desktop-settled.png` and the process logs.

The theme's `colors.toml`/`hyprland.lua` exposed a real authority gap: border
colors were only accepted as `rgb(...)`/`rgba(...)`, so `#7aa2f7` caused the
entire Lua install to be rejected. `parse_color` now accepts Hyprland
`#RRGGBB` and `#AARRGGBB` in addition to `rgb()`/`rgba()`; regression coverage
asserts hex parsing plus invalid-form rejection.

Known remaining limitations (recorded honestly):

1. The bounded lab container has no Docker socket; its lab commands and
   `deploy/validate.sh` remain static. The host Compose run is deployment
   validation, not lab evidence for parity.
2. A browser-accessible noVNC viewer is not provided: pinned `wayvnc` pulls
   ffmpeg/vapoursynth/Python (violates no-Python). The viewer is the isolated
   QEMU VNC endpoint on `127.0.0.1:5900` (local VNC client).
3. Pikes has no direct production DRM/KMS presenter yet; output uses the
   feature-gated nested presenter with pinned cage as external viewer host.
   Input/interaction mapping is live through QEMU VNC but not yet a physical
   input-to-photon certification.
4. Full stock Omarchy service integration (D-Bus, PipeWire, notifications,
   portals, systemd/uwsm, PAM login/lock) and complete wallpaper/background
   assets are not staged; the shell logs missing D-Bus/PipeWire/Python
   collectors. The launcher path is now the stock `omarchy-launch-shell`
   path as of D257 (see below); live lock-screen compatibility is not yet
   verified.
5. No differential parity, performance, latency or physical-GPU claim is
   made; Atlas remains **0 Verified parity** and existing D247–D249 bounded
   lab evidence remains the only executed compatibility-court evidence.

## Session services (D252)

The guest now runs pinned `pipewire 1:1.6.12-1`, `pipewire-pulse`,
`wireplumber 0.5.21-1`, `xdg-desktop-portal 1.22.2-1` and
`xdg-desktop-portal-gtk 1.15.3-2` (exact lock closure, no Python).
`viewer-session.sh` starts, as user 1000: `dbus-daemon` on
`$XDG_RUNTIME_DIR/bus`, then Pikes with `--session-bus-address` (so launched
apps inherit the bus), the Hyprland and Lua adapters, then PipeWire,
WirePlumber and `pipewire-pulse` (`$XDG_RUNTIME_DIR/pipewire-0`,
`$XDG_RUNTIME_DIR/pulse/native`, `PULSE_SERVER`), then GTK/portal backends
with `dbus-update-activation-environment --all` (no systemd user manager).
The live run verified 11 freedesktop bus names with
`org.freedesktop.Notifications` present, Quickshell notifications rendering
(the startup “Setup Wi-Fi / Learn Keybindings / Try a different theme”
notifications appear over D-Bus), `wpctl` PipeWire/WirePlumber status and a
Pulse-on-PipeWire server (`Dummy Output`). Remaining honest gaps: UPower,
PowerProfiles, NetworkManager/network (guest has `-net none`), Bluetooth,
Polkit/system bus, and systemd user services are not available; portal
document/FUSE and screenshot/screencast portals are unavailable or
unverified; portal GTK basic interfaces started but were not exercised
end-to-end; Python-based Omarchy collectors remain absent by policy.

## Stock visual assets (D253)

The deployment now installs the real pinned stock
`omarchy-themes-backgrounds 2026.12.21-1` from the official `[omarchy]`
repository (`https://pkgs.omarchy.org/stable/$arch`, official
`SigLevel = Optional TrustAll`; the repo is listed after the pinned Arch
snapshot repositories so it can never shadow snapshot packages). The guest
selects the stock sorted first background (`0-liftoff.webp` for
Tokyo Night), links it as `$HOME/.local/state/omarchy/current/background`, and
**does not generate a placeholder background**. Pinned `qt6-imageformats
6.12.1-2` enables Quickshell WebP decoding; `inotify-tools 4.26.298-1`
removes the plugin-watcher warning. The live capture shows the stock Tokyo
Night wallpaper, stock bar/icons and startup notifications.

Video backgrounds/intros (`owe`, `omarchy-themes-intros`,
`omarchy-themes-loops`) are **not** installed because stock `owe` depends on
`ffmpeg` -> `vapoursynth` -> `python`, violating the no-Python image rule;
this is recorded as an honest visual gap, not replaced with generated
assets. Full stock packages such as Hyprland-dependent titlebars and
Python-based collectors remain excluded for the same architectural/policy
reasons.

## Interactive input (D254)

Input is delivered end-to-end: QEMU VNC keyboard/absolute pointer →
virtio-keyboard/tablet → udev (`ID_INPUT_KEYBOARD`/`ID_INPUT_MOUSE`) →
seatd/libinput → cage `wl_seat` → Pikes nested input source → authority →
focused client. Root causes fixed: `WLR_BACKENDS=drm` had disabled the
libinput backend (now `drm,libinput`, with `systemd-udevd` + udev trigger in
the guest); the VNC pointer uses `virtio-tablet-pci` (absolute) instead of a
relative mouse. Verified: `input_source_events=42` and
`input_source_caps=keyboard,pointer`, terminal accepts typed commands and
the unmodified Omarchy shell opens its menu/shortcuts over the live VNC
session. TCG emits informational libinput lag warnings under heavy load;
no physical input/seat certification is claimed.

## Menu flash and top-bar responsiveness (D255)

Root causes found and fixed in the standalone desktop:

- **Menu flashed on `Super+Space`.** The guest exposed two keyboards:
  QEMU's emulated PS/2 keyboard (`AT Translated Set 2 keyboard`) and
  `virtio-keyboard-pci`. Each keypress was delivered twice, so one
  `Super+Space` toggled the Omarchy menu open and then closed it. The guest
  machine is now `-machine pc,i8042=off`; only `QEMU Virtio Keyboard` and
  `QEMU Virtio Tablet` remain, and one press opens the menu once and leaves
  it open.
- **Top bar / menu were extremely slow.** The guest ran single-threaded TCG
  and the cage viewer used the GLES2/llvmpipe software GL path. The guest
  now uses multi-threaded TCG (`-accel tcg,thread=multi`, 2 vCPUs) and the
  wlroots pixman software renderer (`WLR_RENDERER=pixman`). In repeated
  host-side VNC screenshot trials (about 60–100 ms sampling overhead) a
  menu click became visible in 934–1,335 ms (median 1,201 ms) and one
  `Super+Space` in 880–1,164 ms (median 902 ms); the menu stayed open and
  closed on Escape every time (emulated guest, not a benchmark).
- **Worker false stall-retirements.** The authority's default 500 ms worker
  stall budget was exceeded by legitimate TCG frame work; the authority
  fenced the live worker's input source (`input source write: Broken pipe`)
  and respawned it (observed worker epochs 1–5). The deployment now passes
  `--worker-stall-ms 8000`. With it, menu and About interactions keep
  `epoch=1`, `restarts=0`, `input_source_disconnects=0` and
  `input_source_epoch_fenced=0`.
- **Stock application launching.** `xdg-terminal-exec`, `fastfetch` and
  `yyjson` are now pinned in the candidate/Pikes package locks (exact
  versions in `packages.lock`); `omarchy launch about` opens the stock About
  TUI instead of failing with `xdg-terminal-exec: not found`.
- **Stock command dependency audit (D257).** Diffing the oracle and Pikes
  pinned package locks showed `playerctl` (stock media widgets), `upower`
  (battery/power panels and scripts) and `wayland-utils` (`wayland-info`) were
  absent from the standalone/candidate closure. They are now pinned in both
  Pikes and comparison-candidate package and artifact locks with their pinned
  transitive closure (`libimobiledevice`, `libimobiledevice-glue`, `libplist`,
  `libusbmuxd`, `libtatsu`, `openssl-3`); the rebuilt live image provides
  `/usr/sbin/playerctl`, `/usr/sbin/upower` and `/usr/sbin/wayland-info`.
  Remaining reference-only packages are Hyprland/QEMU/waybar/old-toolkit
  closure and are not stock Quickshell runtime commands; no other stock
  command gap was identified in the audited scripts.
- **Expanded software-renderer fallbacks.** The deployment patch now also
  covers Toast thumbnails/icons, symbolic tray icons, BackgroundIntro theme
  transitions (opacity crossfade), LockView wallpaper wash, Bar poof cloud and
  Avatar image, and adds the missing `import Quickshell` in LockView. The
  rebuilt standalone image applied the patch and booted `result=RAN`; this is
  not yet a visual parity claim for those effects.

A bounded sampler writes top CPU processes, load and Pikes counters to
`evidence/activity.log`, and the Hyprland adapter logs the peer pid of
`drain_timeout` request connections (observed: Quickshell). Remaining honest
gaps: the compatibility adapter still issues synchronous authority requests
and Quickshell request connections hit the 250 ms consistency hold; Pikes
does not yet implement implicit pointer grab; TCG latency is far above
physical hardware and no performance or differential parity claim is made.

## Background picker and stock shell IPC (D256)

Three defects were found and fixed:

- **`omarchy-shell` CLI failed with `omarchy-shell is not responding`.**
  The stock shell IPC client uses `socat` first, and `socat` was not in the
  pinned package closure. Added `socat 1.8.1.3-2` (dependencies `openssl`,
  `readline`, `glibc` already present); `omarchy-shell shell ping` now
  returns `ok`. This also unblocks the stock **Appearance → Background**
  menu action, which is `omarchy-shell shell summon omarchy.image-picker
  '{"source":"backgrounds"}'`.
- **The background/themes image picker rendered empty under the software
  Qt Quick backend.** `QT_QUICK_BACKEND=software` does not render the
  layered `MultiEffect` masks used by `ImagePicker.qml` and
  `Background.qml`'s transition layer. A minimal deployment patch
  (`deploy/pikes/patches/software-renderer-effects.patch`) adds a
  `softwareRenderer` property and disables only the layered mask when
  `QT_QUICK_BACKEND === "software"`; GPU sessions keep the stock masked
  carousel and wipe reveal. The stock picker now shows the theme's
  wallpapers, navigates them, and applies a selection; the same patch is
  applied to the comparison candidate image.
- **Theme/background choices were reset on every boot.** `guest-boot.sh`
  overwrote `~/.config` and re-seeded the theme and background each start.
  It now seeds only when the persisted state is missing, copies default
  config with no-clobber (`cp -an`), and keeps a valid existing
  `current/background` link (logged as `theme_background=persisted`).

Honest limits: the software fallback draws previews unmasked (rectangular
instead of skewed slices) and the background reveal has no wipe; other
`MultiEffect` uses in the stock shell (notification photos, lock view,
tray colourisation, background intros) are not yet audited under software
rendering. No differential parity or hardware/performance claim is made.

## Desktop image correctness (D257)

Implemented in the deployment sources and checked statically / in the lab
adapter tests; not yet re-run live on this host (no Docker build/run here):

- **Stock shell launch and lock admission.** `viewer-session.sh` no longer
  launches `/usr/bin/quickshell` directly. The unmodified stock
  `omarchy-launch-shell` is started by stock `autostart.lua` through the Lua
  adapter's exact `session-exec ... role locker-launcher` path; if autostart
  did not start it within the grace window, the viewer dispatches the same
  stock launcher once via `pikes ctl ... session-exec <hex of
  omarchy-launch-shell> role locker-launcher` and fails closed if no shell
  starts. Quickshell is now also in the trusted-locker allowlist
  (`--trusted-locker /usr/bin/quickshell`) so lock admission matches the
  allowlist plus marked locker-launcher process-group rule.
- **Real PAM password auth.** `pam/omarchy-lock-password` reproduces the
  pinned `omarchy-apply-lock` PAM directives (`pam_faillock`, optional
  `pam_systemd_home`, `pam_unix try_first_pass nullok`, `pam_env`,
  `system-local-login`) and is installed at image build. The build creates
  the `pikes` account with a real password from
  `--build-arg PIKES_DESKTOP_PASSWORD=...` (default `pikes`; change it after
  deployment — it is a documented test default, not a fake unlock).
- **Honest `systemd-cat` shim.** The guest image has no journald/systemd;
  `guest-boot.sh` installs `$HOME/.local/bin/systemd-cat` which parses the
  stock `-t TAG -p PRIO --` subset, appends a bounded (`16 KiB` truncation)
  `journald_absent` record to `$EVIDENCE/systemd-cat.log`, and `exec`s the
  wrapped command so PIDs and the marked process group are preserved. No
  fake journald or shell is provided.
- **Persistent preferences.** `guest-boot.sh` seeds the font alias only when
  `$XDG_CONFIG_HOME/fontconfig/fonts.conf` is absent (logging
  `font_seed=skipped font_persisted=yes` otherwise) and keeps the existing
  persisted theme/background/config paths. `viewer-session.sh` uses
  `$XDG_STATE_HOME/omarchy/current/theme/colors.toml` when present and falls
  back to stock Tokyo Night only when absent, logging
  `theme_colors/theme_name/theme_source/theme_sha256`.
- **Positive startup barrier and fail-closed readiness.** The Lua adapter
  logs `event startup_complete ok=<n> error=<n>` once after the initial
  `monitor.added`/`hyprland.start` event queue drains (including with zero
  event callbacks). `viewer-session.sh` waits for that marker (fails on
  timeout or `runtime_ended`) and validates Hyprland adapter sockets/identity,
  configured Lua bindings, session bus, shell process plus layer/shortcut
  readiness, and terminal mapping before writing `session-ready`
  (`status=ready`) / `result=RAN`; failures call `die` and write no readiness.
  `guest-boot.sh` emits `result=RAN` only after `session-ready` appears and
  emits `result=FAIL` with the viewer failure detail on timeout/early exit.
- **Bounded opt-in activity sampler.** `activity.log` sampling is disabled
  unless `PIKES_DIAGNOSTIC_SAMPLER=1` (`activity_sampler=disabled` is logged
  by default). When enabled it is capped at 120 samples and 256 KiB per log,
  uses instantaneous `/proc/stat` total deltas and per-process
  `utime+stime` deltas for the authority/worker/Quickshell/cage PIDs instead
  of `ps` lifetime averages, and runs off the input/presentation paths. Any
  run with the sampler enabled is excluded from idle-performance claims.
- **Verification scope.** Static `sh -n`, `deploy/validate.sh` and lab
  `compat_lua_adapter` tests for the startup marker have been run; a live
  image rebuild, stock lock-screen lock/unlock, PAM authentication, and
  menu-change persistence across a real restart remain NOT RUN here and are
  not claimed as proven.
