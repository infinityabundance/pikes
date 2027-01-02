//! Shared test harness: bounded session launcher, control client and a real
//! Wayland SHM client fixture with a deterministic changing frame pattern.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File};
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{symlink, DirBuilderExt, FileExt, PermissionsExt};

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use pikes::core::control::JsonValue;
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::ctl;
use pikes::output::{read_frame, OutputHeader};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::{kill_process, Pid, Signal};

use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{
    delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1,
};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1, zwp_keyboard_shortcuts_inhibitor_v1,
};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1;
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1;
use wayland_protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1, zwp_relative_pointer_v1,
};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::ZwpRelativePointerV1;
use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_confined_pointer_v1, zwp_locked_pointer_v1, zwp_pointer_constraints_v1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_confined_pointer_v1::ZwpConfinedPointerV1;
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_locked_pointer_v1::ZwpLockedPointerV1;
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_pointer_constraints_v1::ZwpPointerConstraintsV1;
use wayland_protocols::xdg::shell::client::{
    xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1, zwlr_virtual_pointer_v1,
};

pub mod capture;
pub mod data_control;
pub mod perf;
pub mod surface;

/// Startup commands executed by the pinned Omarchy `default/hypr/autostart.lua`
/// plus the generic shell helpers used by its deferred lines. The bounded lab
/// fixtures replace these names in a private Omarchy root mirror with logging
/// stubs; every other pinned script stays reachable by its real name/absolute
/// path through symlinks. Stock Omarchy files are never modified.
pub const OMARCHY_AUTOSTART_STUB_COMMANDS: &[&str] = &[
    "dbus-update-activation-environment",
    "omarchy-launch-shell",
    "omarchy-provision-first-run",
    "omarchy-provision-next-boot",
    "systemctl",
    "omarchy-powerprofiles-init",
    "omarchy-hyprland-software-rendering",
    "omarchy-hyprland-monitor-watch",
    "omarchy-drive-automount",
    "omarchy-hook",
    "sleep",
];

pub struct OmarchyStubs {
    pub root: PathBuf,
    pub record: PathBuf,
}

/// Seed the authority's per-session base environment for a private fixture
/// (replaces the old adapter-inherited child environment). Values are hex
/// encoded so spaces/colons survive the bounded `session-env` control line.
pub fn configure_session_env(
    sess: &SessionProc,
    home: &Path,
    bin_dir: &Path,
    omarchy_path: &Path,
    shell: &Path,
) {
    let display = sess
        .socket_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let path = format!(
        "{}:{}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        bin_dir.display(),
        omarchy_path.display()
    );
    let entries = [
        ("PATH", path),
        ("HOME", home.to_string_lossy().to_string()),
        (
            "XDG_CONFIG_HOME",
            home.join(".config").to_string_lossy().to_string(),
        ),
        (
            "XDG_STATE_HOME",
            home.join(".local/state").to_string_lossy().to_string(),
        ),
        (
            "XDG_CACHE_HOME",
            home.join(".cache").to_string_lossy().to_string(),
        ),
        (
            "XDG_DATA_HOME",
            home.join(".local/share").to_string_lossy().to_string(),
        ),
        (
            "XDG_RUNTIME_DIR",
            sess.runtime_dir.to_string_lossy().to_string(),
        ),
        ("WAYLAND_DISPLAY", display),
        ("XDG_CURRENT_DESKTOP", "Hyprland".to_string()),
        ("OMARCHY_PATH", omarchy_path.to_string_lossy().to_string()),
        ("SHELL", shell.to_string_lossy().to_string()),
        ("LANG", "C.UTF-8".to_string()),
        ("LC_ALL", "C.UTF-8".to_string()),
        ("TMPDIR", "/tmp".to_string()),
    ];
    for (name, value) in entries {
        let hex: String = if value.is_empty() {
            "-".to_string()
        } else {
            value.bytes().map(|byte| format!("{byte:02x}")).collect()
        };
        let response = sess.ctl(&format!("session-env {name} {hex}"));
        assert!(
            response.starts_with("ok env"),
            "session-env {name} failed: {response}"
        );
    }
}

/// Build a private Omarchy root mirror under `base`: every top-level entry of
/// `/usr/share/omarchy` is symlinked except `bin`, whose non-stubbed entries
/// are symlinked individually and whose startup command names are replaced by
/// recording stubs that exit 0. The record file only receives command name and
/// argv, never environment contents.
pub fn setup_omarchy_stubs(base: &Path) -> OmarchyStubs {
    let source = Path::new("/usr/share/omarchy");
    let root = base.join("omarchy-stub");
    let bin = root.join("bin");
    let record = base.join("autostart-stub-calls.txt");
    fs::create_dir_all(&bin).expect("create stub omarchy bin");
    for entry in fs::read_dir(source).expect("read pinned omarchy root") {
        let entry = entry.expect("pinned omarchy entry");
        if entry.file_name() == "bin" {
            continue;
        }
        let link = root.join(entry.file_name());
        if !link.exists() {
            symlink(entry.path(), &link).expect("symlink pinned omarchy entry");
        }
    }
    if let Ok(entries) = fs::read_dir(source.join("bin")) {
        for entry in entries {
            let entry = entry.expect("pinned omarchy bin entry");
            let name = entry.file_name();
            let name = name.to_string_lossy().to_string();
            if OMARCHY_AUTOSTART_STUB_COMMANDS.contains(&name.as_str()) {
                continue;
            }
            symlink(entry.path(), bin.join(&name)).expect("symlink pinned omarchy script");
        }
    }
    let quoted_record = record.to_string_lossy().replace('\'', "'\\''");
    for name in OMARCHY_AUTOSTART_STUB_COMMANDS {
        let path = bin.join(name);
        let _ = fs::remove_file(&path);
        let script = if *name == "sleep" {
            format!(
                "#!/bin/sh\nif [ \"$#\" -eq 1 ] && [ \"$1\" = \"2\" ]; then\n  printf '%s\\n' 'CMD:sleep 2' >> '{quoted_record}'\n  exit 0\nfi\nexec /usr/bin/sleep \"$@\"\n"
            )
        } else {
            format!(
                "#!/bin/sh\nline='CMD:{name}'\nfor a in \"$@\"; do line=\"$line $a\"; done\nprintf '%s\\n' \"$line\" >> '{quoted_record}'\nexit 0\n"
            )
        };
        fs::write(&path, script).expect("write autostart stub");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .expect("chmod autostart stub");
    }
    OmarchyStubs { root, record }
}

pub const FIXTURE_WIDTH: u32 = 160;
pub const FIXTURE_HEIGHT: u32 = 120;
pub const FIXTURE_STRIDE: u32 = FIXTURE_WIDTH * 4;

/// Deterministic, unique, frame-dependent pattern in XRGB8888 byte order.
pub fn fixture_pixels(frame: u32, width: u32, height: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let b = x.wrapping_add(frame.wrapping_mul(7)) as u8;
            let g = y.wrapping_add(frame.wrapping_mul(13)) as u8;
            let r = frame.wrapping_mul(29).wrapping_add(17) as u8;
            v.extend_from_slice(&[b, g, r, 0xFF]);
        }
    }
    v
}

/// Independent prediction of the empty-scene headless output.
pub fn expected_empty_output() -> Vec<u8> {
    expected_empty_output_sized(OUTPUT_WIDTH, OUTPUT_HEIGHT)
}

pub fn expected_empty_output_sized(width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0u8; (width * height * 4) as usize];
    for chunk in out.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&pikes::backend::software::BACKGROUND);
    }
    out
}

/// Independent prediction of the headless output for one committed fixture frame.
pub fn expected_output(frame: u32) -> Vec<u8> {
    let mut out = expected_empty_output();
    let src = fixture_pixels(frame, FIXTURE_WIDTH, FIXTURE_HEIGHT);
    for y in 0..FIXTURE_HEIGHT {
        for x in 0..FIXTURE_WIDTH {
            let si = ((y * FIXTURE_WIDTH + x) * 4) as usize;
            let di = ((y * OUTPUT_WIDTH + x) * 4) as usize;
            out[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    out
}

/// Deterministic solid XRGB8888 pixel buffer in little-endian B,G,R,A bytes.
pub fn solid_pixels(color: [u8; 4], width: u32, height: u32) -> Vec<u8> {
    let pixel = [color[0], color[1], color[2], 0xFF];
    let mut out = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for _ in 0..(width as usize) * (height as usize) {
        out.extend_from_slice(&pixel);
    }
    out
}

/// One solid layer for the independent tiled-scene oracle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolidLayer {
    pub x: i32,
    pub y: i32,
    pub tile_w: u32,
    pub tile_h: u32,
    pub src_w: u32,
    pub src_h: u32,
    pub color: [u8; 4],
}

/// Independent prediction of a solid-color tiled scene. Each layer is drawn in
/// order clipped to the output and to its destination tile rect; the effective
/// drawn size is `min(source, tile)` at the tile origin, matching the software
/// composer and GL worker contract.
pub fn dim_color(color: [u8; 4], dim: u8) -> [u8; 4] {
    let keep = 255 - u32::from(dim);
    let channel = |v: u8| ((u32::from(v) * keep + 127) / 255) as u8;
    [
        channel(color[0]),
        channel(color[1]),
        channel(color[2]),
        color[3],
    ]
}

/// Independent prediction of a solid scene with per-layer black-overlay dim
/// (`0` normal, `153` = 0.6) and a background dimmed by the maximum layer dim.
pub fn expected_solid_scene_dims(layers: &[(SolidLayer, u8)]) -> Vec<u8> {
    let max_dim = layers.iter().map(|(_, dim)| *dim).max().unwrap_or(0);
    let mut out = expected_empty_output();
    if max_dim != 0 {
        let bg = dim_color(pikes::backend::software::BACKGROUND, max_dim);
        for chunk in out.as_chunks_mut::<4>().0 {
            chunk.copy_from_slice(&bg);
        }
    }
    for (layer, dim) in layers {
        let color = if *dim == 0 {
            layer.color
        } else {
            dim_color(layer.color, *dim)
        };
        let w = layer.tile_w.min(layer.src_w) as i32;
        let h = layer.tile_h.min(layer.src_h) as i32;
        for oy in layer.y..layer.y.saturating_add(h) {
            if oy < 0 || oy >= OUTPUT_HEIGHT as i32 {
                continue;
            }
            for ox in layer.x..layer.x.saturating_add(w) {
                if ox < 0 || ox >= OUTPUT_WIDTH as i32 {
                    continue;
                }
                let i = ((oy as usize) * OUTPUT_WIDTH as usize + ox as usize) * 4;
                out[i..i + 4].copy_from_slice(&[color[0], color[1], color[2], 0xFF]);
            }
        }
    }
    out
}

pub fn expected_solid_scene(layers: &[SolidLayer]) -> Vec<u8> {
    expected_solid_scene_sized(layers, OUTPUT_WIDTH, OUTPUT_HEIGHT)
}

pub fn expected_solid_scene_sized(layers: &[SolidLayer], output_w: u32, output_h: u32) -> Vec<u8> {
    let mut out = expected_empty_output_sized(output_w, output_h);
    for layer in layers {
        let w = layer.tile_w.min(layer.src_w) as i32;
        let h = layer.tile_h.min(layer.src_h) as i32;
        for oy in layer.y..layer.y.saturating_add(h) {
            if oy < 0 || oy >= output_h as i32 {
                continue;
            }
            for ox in layer.x..layer.x.saturating_add(w) {
                if ox < 0 || ox >= output_w as i32 {
                    continue;
                }
                let i = ((oy as usize) * output_w as usize + ox as usize) * 4;
                out[i] = layer.color[0];
                out[i + 1] = layer.color[1];
                out[i + 2] = layer.color[2];
                out[i + 3] = 0xFF;
            }
        }
    }
    out
}

/// Independent prediction of a solid scene with optional solid border rings
/// `(border_width, 0xRRGGBB)` around each layer's destination tile.
pub fn expected_solid_scene_with_borders(layers: &[(SolidLayer, Option<(u32, u32)>)]) -> Vec<u8> {
    let mut out = expected_empty_output();
    let out_w = OUTPUT_WIDTH as i32;
    let out_h = OUTPUT_HEIGHT as i32;
    let mut paint = |x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3]| {
        for oy in y0.max(0)..y1.min(out_h) {
            for ox in x0.max(0)..x1.min(out_w) {
                let i = ((oy as usize) * OUTPUT_WIDTH as usize + ox as usize) * 4;
                out[i..i + 4].copy_from_slice(&[color[0], color[1], color[2], 0xFF]);
            }
        }
    };
    for (layer, border) in layers {
        if let Some((bw, rgb)) = border.filter(|(bw, _)| *bw > 0) {
            let b = bw as i32;
            let ix0 = layer.x;
            let iy0 = layer.y;
            let ix1 = ix0 + layer.tile_w as i32;
            let iy1 = iy0 + layer.tile_h as i32;
            let color = [
                (rgb & 0xFF) as u8,
                ((rgb >> 8) & 0xFF) as u8,
                ((rgb >> 16) & 0xFF) as u8,
            ];
            paint(ix0 - b, iy0 - b, ix1 + b, iy0, color);
            paint(ix0 - b, iy1, ix1 + b, iy1 + b, color);
            paint(ix0 - b, iy0, ix0, iy1, color);
            paint(ix1, iy0, ix1 + b, iy1, color);
        }
        let w = layer.tile_w.min(layer.src_w) as i32;
        let h = layer.tile_h.min(layer.src_h) as i32;
        paint(
            layer.x,
            layer.y,
            layer.x + w,
            layer.y + h,
            [layer.color[0], layer.color[1], layer.color[2]],
        );
    }
    out
}

/// One `zwlr_layer_surface_v1.configure` event observed by a client fixture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerConfigureRecord {
    pub serial: u32,
    pub width: u32,
    pub height: u32,
}

/// One `ext_session_lock_surface_v1.configure` event observed by a fixture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockConfigureRecord {
    pub serial: u32,
    pub width: u32,
    pub height: u32,
}

/// Parsed `wm_layout` status entry (see docs/contracts.md §21).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WmLayoutEntry {
    pub connection: u64,
    pub surface: u64,
    pub workspace: usize,
    pub x: i32,
    pub y: i32,
    pub tile_w: u32,
    pub tile_h: u32,
    pub src_w: u32,
    pub src_h: u32,
    pub configured_w: u32,
    pub configured_h: u32,
    pub configured_active: bool,
    pub focused: bool,
    pub visible: bool,
}

impl WmLayoutEntry {
    pub fn key(&self) -> String {
        format!("{}:{}", self.connection, self.surface)
    }
}

pub fn parse_wm_layout(status: &BTreeMap<String, String>) -> Result<Vec<WmLayoutEntry>, String> {
    let raw = status
        .get("wm_layout")
        .ok_or_else(|| "missing wm_layout status".to_string())?;
    if raw == "-" || raw.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in raw.split(';') {
        let fields: Vec<&str> = entry.split(':').collect();
        if fields.len() != 14 {
            return Err(format!("malformed wm_layout entry {entry:?}"));
        }
        let parse_u = |idx: usize| -> Result<u64, String> {
            fields[idx]
                .parse::<u64>()
                .map_err(|_| format!("bad wm_layout field {idx} in {entry:?}"))
        };
        let parse_i = |idx: usize| -> Result<i32, String> {
            fields[idx]
                .parse::<i32>()
                .map_err(|_| format!("bad wm_layout field {idx} in {entry:?}"))
        };
        let flag = |idx: usize| -> Result<bool, String> { Ok(parse_u(idx)? != 0) };
        out.push(WmLayoutEntry {
            connection: parse_u(0)?,
            surface: parse_u(1)?,
            workspace: parse_u(2)? as usize,
            x: parse_i(3)?,
            y: parse_i(4)?,
            tile_w: parse_u(5)? as u32,
            tile_h: parse_u(6)? as u32,
            src_w: parse_u(7)? as u32,
            src_h: parse_u(8)? as u32,
            configured_w: parse_u(9)? as u32,
            configured_h: parse_u(10)? as u32,
            configured_active: flag(11)?,
            focused: flag(12)?,
            visible: flag(13)?,
        });
    }
    Ok(out)
}

/// Parsed `layer_layout` status entry (see docs/contracts.md §23).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerLayoutEntry {
    pub connection: u64,
    pub surface: u64,
    pub order: u64,
    pub layer: u32,
    pub anchors: u32,
    pub req_w: u32,
    pub req_h: u32,
    pub exclusive_zone: i32,
    pub margin_top: i32,
    pub margin_right: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub keyboard: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub mapped: bool,
    pub initial_configured: bool,
    pub configured: bool,
    pub serial: u32,
    pub acked_serial: Option<u32>,
    pub namespace_len: usize,
}

impl LayerLayoutEntry {
    pub fn key(&self) -> String {
        format!("{}:{}", self.connection, self.surface)
    }
}

pub fn parse_layer_layout(
    status: &BTreeMap<String, String>,
) -> Result<Vec<LayerLayoutEntry>, String> {
    let raw = status
        .get("layer_layout")
        .ok_or_else(|| "missing layer_layout status".to_string())?;
    if raw == "-" || raw.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in raw.split(';') {
        let fields: Vec<&str> = entry.split(':').collect();
        if fields.len() != 23 {
            return Err(format!("malformed layer_layout entry {entry:?}"));
        }
        let parse_u = |idx: usize| -> Result<u64, String> {
            fields[idx]
                .parse::<u64>()
                .map_err(|_| format!("bad layer_layout field {idx} in {entry:?}"))
        };
        let parse_i = |idx: usize| -> Result<i32, String> {
            fields[idx]
                .parse::<i32>()
                .map_err(|_| format!("bad layer_layout field {idx} in {entry:?}"))
        };
        let flag = |idx: usize| -> Result<bool, String> { Ok(parse_u(idx)? != 0) };
        out.push(LayerLayoutEntry {
            connection: parse_u(0)?,
            surface: parse_u(1)?,
            order: parse_u(2)?,
            layer: parse_u(3)? as u32,
            anchors: parse_u(4)? as u32,
            req_w: parse_u(5)? as u32,
            req_h: parse_u(6)? as u32,
            exclusive_zone: parse_i(7)?,
            margin_top: parse_i(8)?,
            margin_right: parse_i(9)?,
            margin_bottom: parse_i(10)?,
            margin_left: parse_i(11)?,
            keyboard: parse_u(12)? as u32,
            x: parse_i(13)?,
            y: parse_i(14)?,
            width: parse_u(15)? as u32,
            height: parse_u(16)? as u32,
            mapped: flag(17)?,
            initial_configured: flag(18)?,
            configured: flag(19)?,
            serial: parse_u(20)? as u32,
            acked_serial: if fields[21] == "-" {
                None
            } else {
                Some(
                    fields[21]
                        .parse::<u32>()
                        .map_err(|_| format!("bad acked serial in {entry:?}"))?,
                )
            },
            namespace_len: parse_u(22)? as usize,
        });
    }
    Ok(out)
}

/// Parse `usable_area=x,y,w,h` from status.
pub fn parse_usable_area(
    status: &BTreeMap<String, String>,
) -> Result<(i32, i32, u32, u32), String> {
    let raw = status
        .get("usable_area")
        .ok_or_else(|| "missing usable_area status".to_string())?;
    let fields: Vec<&str> = raw.split(',').collect();
    if fields.len() != 4 {
        return Err(format!("malformed usable_area {raw:?}"));
    }
    let parse_i = |idx: usize| -> Result<i32, String> {
        fields[idx]
            .parse::<i32>()
            .map_err(|_| format!("bad usable_area field {idx}"))
    };
    let parse_u = |idx: usize| -> Result<u32, String> {
        fields[idx]
            .parse::<u32>()
            .map_err(|_| format!("bad usable_area field {idx}"))
    };
    Ok((parse_i(0)?, parse_i(1)?, parse_u(2)?, parse_u(3)?))
}

/// wl_shm pool/buffer geometry supplied by hostile-input tests.
#[derive(Clone, Copy, Debug)]
pub struct BufferSpec {
    pub pool_size: i32,
    pub offset: i32,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub format: wl_shm::Format,
}

/// Create a memfd-backed client SHM segment of `size` bytes.
pub fn make_memfd(name: &str, size: u64) -> File {
    let fd = rustix::fs::memfd_create(
        name,
        rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
    )
    .expect("memfd_create");
    rustix::fs::ftruncate(&fd, size).expect("ftruncate memfd");
    File::from(fd)
}

pub fn run_pikes_cli(args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args(args)
        .output()
        .expect("run pikes CLI");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

pub fn wait_until<F: FnMut() -> bool>(
    mut f: F,
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if f() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("timeout waiting for {what}"));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

pub struct SessionProc {
    pub runtime_dir: PathBuf,
    pub socket_path: PathBuf,
    pub lock_socket_path: PathBuf,
    pub output_path: PathBuf,
    child: Child,
    pub pid: u32,
}

fn default_trusted_lockers() -> Vec<PathBuf> {
    let mut out = vec![PathBuf::from(env!("CARGO_BIN_EXE_pikes"))];
    if let Ok(exe) = std::env::current_exe() {
        if !out.contains(&exe) {
            out.push(exe);
        }
    }
    out
}

/// Default trusted input-source allowlist: the test binary process itself
/// (the fake broker connects from the test process). The `pikes` helper binary
/// is deliberately *not* trusted so a same-uid untrusted-executable probe is
/// possible in tests.
fn default_trusted_input_sources() -> Vec<PathBuf> {
    match std::env::current_exe() {
        Ok(exe) => vec![exe],
        Err(_) => vec![PathBuf::from(env!("CARGO_BIN_EXE_pikes"))],
    }
}

struct LaunchSpec<'a> {
    stall_ms: u64,
    retire_ms: u64,
    worker_fault: Option<&'a str>,
    snapshot_budget_bytes: Option<u64>,
    snapshot_transport: Option<&'a str>,
    in_process_presenter: bool,
    output_fault: Option<&'a str>,
    presenter: Option<&'a str>,
    wm: bool,
    theme_path: Option<&'a Path>,
    output_size: Option<(u32, u32)>,
    trusted_lockers: Vec<PathBuf>,
    trusted_input_sources: Vec<PathBuf>,
    trusted_data_control: Vec<PathBuf>,
    capture_controllers: Vec<PathBuf>,
    controller_specs: Vec<String>,
    quarantine_hold: Option<PathBuf>,
    input_source: bool,
    test_input_epoch_fence: bool,
    test_presenter_fail: Option<&'a str>,
    test_presenter_failure_budget: Option<&'a str>,
}

impl<'a> LaunchSpec<'a> {
    fn new(stall_ms: u64, retire_ms: u64) -> Self {
        Self {
            stall_ms,
            retire_ms,
            worker_fault: None,
            snapshot_budget_bytes: None,
            snapshot_transport: None,
            in_process_presenter: false,
            output_fault: None,
            presenter: None,
            wm: false,
            theme_path: None,
            output_size: None,
            trusted_lockers: default_trusted_lockers(),
            trusted_input_sources: default_trusted_input_sources(),
            trusted_data_control: Vec::new(),
            capture_controllers: Vec::new(),
            controller_specs: Vec::new(),
            quarantine_hold: None,
            input_source: false,
            test_input_epoch_fence: false,
            test_presenter_fail: None,
            test_presenter_failure_budget: None,
        }
    }
}

impl SessionProc {
    pub fn launch(stall_ms: u64, retire_ms: u64, worker_fault: Option<&str>) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.worker_fault = worker_fault;
        Self::launch_internal(spec)
    }

    /// Feature-gated accelerated/software-GL presenter worker. The caller must
    /// build the binary with `--features accelerated-gl`.
    pub fn launch_gl(stall_ms: u64, retire_ms: u64, worker_fault: Option<&str>) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.worker_fault = worker_fault;
        spec.presenter = Some("accelerated");
        Self::launch_internal(spec)
    }

    /// Feature-gated accelerated presenter with an explicit lab-only failure
    /// rate budget override (used by the 101-recovery accelerated court).
    pub fn launch_gl_with_failure_budget(stall_ms: u64, retire_ms: u64, budget_spec: &str) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.presenter = Some("accelerated");
        spec.test_presenter_failure_budget = Some(budget_spec);
        Self::launch_internal(spec)
    }

    /// Launch with an explicit neutral presenter selection (`software`,
    /// `accelerated`, `auto`, `guest`).
    pub fn launch_with_presenter(
        stall_ms: u64,
        retire_ms: u64,
        presenter: &str,
        worker_fault: Option<&str>,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.worker_fault = worker_fault;
        spec.presenter = Some(presenter);
        Self::launch_internal(spec)
    }

    /// Default software presenter with a bounded test-only spawn/startup
    /// failure injection (default-suite bounded recovery tests).
    pub fn launch_with_test_presenter_fail(stall_ms: u64, retire_ms: u64, fail_spec: &str) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.test_presenter_fail = Some(fail_spec);
        Self::launch_internal(spec)
    }

    /// Feature-gated accelerated presenter with a bounded test-only
    /// spawn/startup failure injection.
    pub fn launch_gl_with_test_presenter_fail(
        stall_ms: u64,
        retire_ms: u64,
        fail_spec: &str,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.presenter = Some("accelerated");
        spec.test_presenter_fail = Some(fail_spec);
        Self::launch_internal(spec)
    }

    /// Feature-gated accelerated presenter with the M1.2/M1.3 WM+theme, for
    /// real panel/terminal fallback courts.
    pub fn launch_gl_wm_with_theme(theme_path: &Path, fail_spec: Option<&str>) -> Self {
        let mut spec = LaunchSpec::new(1000, 3000);
        spec.presenter = Some("accelerated");
        spec.wm = true;
        spec.theme_path = Some(theme_path);
        spec.test_presenter_fail = fail_spec;
        Self::launch_internal(spec)
    }

    /// Launch the WM with an explicit trusted-locker executable allowlist.
    pub fn launch_wm_with_trusted_lockers(
        stall_ms: u64,
        retire_ms: u64,
        trusted_lockers: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.wm = true;
        spec.trusted_lockers = trusted_lockers.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch the WM/theme with explicit trusted-locker and controller
    /// allowlists (D226 session-locker provenance tests).
    pub fn launch_wm_with_theme_lockers_and_controllers(
        theme_path: &Path,
        trusted_lockers: &[PathBuf],
        controller_specs: &[String],
    ) -> Self {
        let mut spec = LaunchSpec::new(1000, 3000);
        spec.wm = true;
        spec.theme_path = Some(theme_path);
        spec.trusted_lockers = trusted_lockers.to_vec();
        spec.controller_specs = controller_specs.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch the M1.2 authority-owned minimal tiling/focus/workspace WM.
    pub fn launch_wm(stall_ms: u64, retire_ms: u64, worker_fault: Option<&str>) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.worker_fault = worker_fault;
        spec.wm = true;
        Self::launch_internal(spec)
    }

    /// Launch the M1.2/M1.3 authority WM with an Omarchy `colors.toml` theme
    /// file for the output background.
    pub fn launch_wm_with_theme(theme_path: &Path) -> Self {
        let mut spec = LaunchSpec::new(1000, 3000);
        spec.wm = true;
        spec.theme_path = Some(theme_path);
        Self::launch_internal(spec)
    }

    /// Launch the M1.2/M1.3 authority WM/theme with an explicit data-control
    /// executable allowlist for a real stock-shell clipboard plugin court.
    pub fn launch_wm_with_theme_and_data_control_allowlist(
        theme_path: &Path,
        allowlist: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(1000, 3000);
        spec.wm = true;
        spec.theme_path = Some(theme_path);
        spec.trusted_data_control = allowlist.to_vec();
        Self::launch_internal(spec)
    }

    pub fn launch_wm_with_output_size(width: u32, height: u32) -> Self {
        let mut spec = LaunchSpec::new(1000, 3000);
        spec.wm = true;
        spec.output_size = Some((width, height));
        Self::launch_internal(spec)
    }

    pub fn launch_wm_with_transport(transport: &str) -> Self {
        let mut spec = LaunchSpec::new(1000, 3000);
        spec.snapshot_transport = Some(transport);
        spec.wm = true;
        Self::launch_internal(spec)
    }

    pub fn launch_wm_with_transport_and_timing(
        stall_ms: u64,
        retire_ms: u64,
        transport: &str,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.snapshot_transport = Some(transport);
        spec.wm = true;
        Self::launch_internal(spec)
    }

    pub fn launch_wm_arena_with_budget(stall_ms: u64, retire_ms: u64, budget: u64) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.snapshot_budget_bytes = Some(budget);
        spec.snapshot_transport = Some("arena");
        spec.wm = true;
        Self::launch_internal(spec)
    }

    pub fn launch_with_output_fault(stall_ms: u64, retire_ms: u64, output_fault: &str) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.output_fault = Some(output_fault);
        Self::launch_internal(spec)
    }

    pub fn launch_with_snapshot_transport(transport: &str) -> Self {
        let mut spec = LaunchSpec::new(1000, 3000);
        spec.snapshot_transport = Some(transport);
        Self::launch_internal(spec)
    }

    pub fn launch_with_transport_and_worker_fault(
        stall_ms: u64,
        retire_ms: u64,
        transport: &str,
        worker_fault: &str,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.worker_fault = Some(worker_fault);
        spec.snapshot_transport = Some(transport);
        Self::launch_internal(spec)
    }

    pub fn launch_with_transport_timing(stall_ms: u64, retire_ms: u64, transport: &str) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.snapshot_transport = Some(transport);
        Self::launch_internal(spec)
    }

    pub fn launch_arena_with_budget(stall_ms: u64, retire_ms: u64, budget: u64) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.snapshot_budget_bytes = Some(budget);
        spec.snapshot_transport = Some("arena");
        Self::launch_internal(spec)
    }

    pub fn launch_with_snapshot_budget(
        stall_ms: u64,
        retire_ms: u64,
        worker_fault: Option<&str>,
        snapshot_budget_bytes: Option<u64>,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.worker_fault = worker_fault;
        spec.snapshot_budget_bytes = snapshot_budget_bytes;
        Self::launch_internal(spec)
    }

    /// Launch with no trusted-locker policy configured at all (production
    /// default fail-closed: every lock request must be rejected).
    pub fn launch_no_trusted_lockers(stall_ms: u64, retire_ms: u64) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.trusted_lockers.clear();
        Self::launch_internal(spec)
    }

    /// Launch with an explicit trusted-locker executable allowlist.
    pub fn launch_with_trusted_lockers(
        stall_ms: u64,
        retire_ms: u64,
        trusted_lockers: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.trusted_lockers = trusted_lockers.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch with an explicit trusted data-control executable allowlist
    /// (empty default = globals omitted, fail-closed).
    pub fn launch_with_data_control_allowlist(
        stall_ms: u64,
        retire_ms: u64,
        allowlist: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.trusted_data_control = allowlist.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch with an explicit `--trusted-agent-capture` executable allowlist.
    pub fn launch_with_capture_controller(
        stall_ms: u64,
        retire_ms: u64,
        controller: &Path,
    ) -> Self {
        Self::launch_with_capture_controllers(stall_ms, retire_ms, &[controller.to_path_buf()])
    }

    /// Non-WM capture-authorized session with an explicit stall deadline.
    pub fn launch_with_capture_controller_stall(
        stall_ms: u64,
        retire_ms: u64,
        controller: &Path,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.capture_controllers = vec![controller.to_path_buf()];
        Self::launch_internal(spec)
    }

    pub fn launch_with_capture_controllers(
        stall_ms: u64,
        retire_ms: u64,
        controllers: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.capture_controllers = controllers.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch the WM with an explicit capture controller executable.
    pub fn launch_wm_with_capture_controller(
        stall_ms: u64,
        retire_ms: u64,
        controller: &Path,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.wm = true;
        spec.capture_controllers = vec![controller.to_path_buf()];
        Self::launch_internal(spec)
    }

    /// Launch the WM with multiple explicit capture controller executables.
    pub fn launch_wm_with_capture_controllers(
        stall_ms: u64,
        retire_ms: u64,
        controllers: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.wm = true;
        spec.capture_controllers = controllers.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch the WM with a raw `--trusted-controller PATH,caps` specification.
    pub fn launch_wm_with_controller_spec(
        stall_ms: u64,
        retire_ms: u64,
        controller_spec: &str,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.wm = true;
        spec.controller_specs = vec![controller_spec.to_string()];
        Self::launch_internal(spec)
    }

    pub fn launch_wm_with_output_size_and_capture_controller(
        stall_ms: u64,
        retire_ms: u64,
        width: u32,
        height: u32,
        controller: &Path,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.wm = true;
        spec.output_size = Some((width, height));
        spec.capture_controllers = vec![controller.to_path_buf()];
        Self::launch_internal(spec)
    }

    /// Launch a WM session at an explicit output geometry with the private
    /// input-source IPC, trusted controller specs and capture controller
    /// allowlist (resolution-aware accounting court, D228).
    pub fn launch_wm_with_output_size_input_controllers_and_capture(
        stall_ms: u64,
        retire_ms: u64,
        width: u32,
        height: u32,
        controller_specs: &[String],
        capture_controllers: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.input_source = true;
        spec.trusted_input_sources = default_trusted_input_sources();
        spec.wm = true;
        spec.output_size = Some((width, height));
        spec.controller_specs = controller_specs.to_vec();
        spec.capture_controllers = capture_controllers.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch with an explicit presenter and capture controller executable.
    pub fn launch_with_presenter_and_capture_controller(
        stall_ms: u64,
        retire_ms: u64,
        presenter: &str,
        controller: &Path,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.presenter = Some(presenter);
        spec.wm = true;
        spec.capture_controllers = vec![controller.to_path_buf()];
        Self::launch_internal(spec)
    }

    /// Launch with a raw `--trusted-controller PATH,caps` specification.
    pub fn launch_with_controller_spec(
        stall_ms: u64,
        retire_ms: u64,
        controller_spec: &str,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.controller_specs = vec![controller_spec.to_string()];
        Self::launch_internal(spec)
    }

    /// Launch with a capture controller and a persistent lab-hooks worker fault.
    pub fn launch_with_capture_controller_and_worker_fault(
        stall_ms: u64,
        retire_ms: u64,
        controller: &Path,
        worker_fault: &str,
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.capture_controllers = vec![controller.to_path_buf()];
        spec.worker_fault = Some(worker_fault);
        Self::launch_internal(spec)
    }

    /// Launch with the optional private input-source IPC bound at `input.sock`
    /// and the test binary process as the trusted input-source executable.
    pub fn launch_with_input_source(stall_ms: u64, retire_ms: u64) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.input_source = true;
        spec.trusted_input_sources = default_trusted_input_sources();
        Self::launch_internal(spec)
    }

    /// Launch with the input-source IPC bound and an explicit trusted executable
    /// allowlist (empty allowlist = default fail-closed policy).
    pub fn launch_with_input_source_allowlist(
        stall_ms: u64,
        retire_ms: u64,
        allowlist: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.input_source = true;
        spec.trusted_input_sources = allowlist.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch with the input-source IPC bound and no trusted executable policy
    /// (production default fail-closed: every connection is rejected).
    pub fn launch_input_source_no_policy(stall_ms: u64, retire_ms: u64) -> Self {
        Self::launch_with_input_source_allowlist(stall_ms, retire_ms, &[])
    }

    /// Launch with the private input-source IPC and lab-only worker-epoch
    /// token fencing (software presenter; simulates nested worker ownership).
    pub fn launch_with_input_source_epoch_fence(stall_ms: u64, retire_ms: u64) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.input_source = true;
        spec.test_input_epoch_fence = true;
        Self::launch_internal(spec)
    }

    /// Launch with the optional private input-source IPC and the M1.2 WM.
    pub fn launch_with_input_source_wm(stall_ms: u64, retire_ms: u64) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.input_source = true;
        spec.trusted_input_sources = default_trusted_input_sources();
        spec.wm = true;
        Self::launch_internal(spec)
    }

    /// Launch with the private input-source IPC, the M1.2 WM and explicit
    /// trusted controller executable/capability specifications.
    pub fn launch_with_input_source_wm_and_controllers(
        stall_ms: u64,
        retire_ms: u64,
        controller_specs: &[String],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.input_source = true;
        spec.trusted_input_sources = default_trusted_input_sources();
        spec.wm = true;
        spec.controller_specs = controller_specs.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch with the private input-source IPC, the M1.2 WM, explicit
    /// trusted controllers and an explicit trusted data-control allowlist.
    pub fn launch_with_input_source_wm_controllers_and_data_control(
        stall_ms: u64,
        retire_ms: u64,
        controller_specs: &[String],
        allowlist: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.input_source = true;
        spec.trusted_input_sources = default_trusted_input_sources();
        spec.wm = true;
        spec.controller_specs = controller_specs.to_vec();
        spec.trusted_data_control = allowlist.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch with private input-source IPC, the M1.2 WM, explicit trusted
    /// controllers, an explicit capture-controller allowlist and data-control
    /// allowlist (bounded Performance Atlas deployment baseline, D217).
    pub fn launch_with_input_source_wm_controllers_capture_and_data_control(
        stall_ms: u64,
        retire_ms: u64,
        controller_specs: &[String],
        capture_controllers: &[PathBuf],
        data_control_allowlist: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.input_source = true;
        spec.trusted_input_sources = default_trusted_input_sources();
        spec.wm = true;
        spec.controller_specs = controller_specs.to_vec();
        spec.capture_controllers = capture_controllers.to_vec();
        spec.trusted_data_control = data_control_allowlist.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch with private input-source IPC, the WM and an explicit trusted
    /// data-control executable allowlist (real wl-clipboard selection access).
    pub fn launch_with_input_source_wm_and_data_control(
        stall_ms: u64,
        retire_ms: u64,
        allowlist: &[PathBuf],
    ) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.input_source = true;
        spec.trusted_input_sources = default_trusted_input_sources();
        spec.wm = true;
        spec.trusted_data_control = allowlist.to_vec();
        Self::launch_internal(spec)
    }

    /// Launch with the test-only deterministic quarantine-hold simulation path.
    pub fn launch_quarantine_hold(stall_ms: u64, retire_ms: u64, hold_path: &Path) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.quarantine_hold = Some(hold_path.to_path_buf());
        Self::launch_internal(spec)
    }

    /// Arena transport with the test-only quarantine-hold simulation path.
    pub fn launch_arena_quarantine_hold(stall_ms: u64, retire_ms: u64, hold_path: &Path) -> Self {
        let mut spec = LaunchSpec::new(stall_ms, retire_ms);
        spec.snapshot_transport = Some("arena");
        spec.quarantine_hold = Some(hold_path.to_path_buf());
        Self::launch_internal(spec)
    }

    /// Benchmark-only monolith: same authority/protocol/snapshot/compose path
    /// with presentation in-process (no worker process, memfd or IPC).
    pub fn launch_bench_in_process() -> Self {
        let mut spec = LaunchSpec::new(1000, 3000);
        spec.in_process_presenter = true;
        Self::launch_internal(spec)
    }

    /// Benchmark-only monolith with the opt-in authority WM enabled.
    pub fn launch_bench_in_process_wm() -> Self {
        let mut spec = LaunchSpec::new(1000, 3000);
        spec.in_process_presenter = true;
        spec.wm = true;
        Self::launch_internal(spec)
    }

    fn launch_internal(spec: LaunchSpec<'_>) -> Self {
        let LaunchSpec {
            stall_ms,
            retire_ms,
            worker_fault,
            snapshot_budget_bytes,
            snapshot_transport,
            in_process_presenter,
            output_fault,
            presenter,
            wm,
            theme_path,
            output_size,
            trusted_lockers,
            trusted_input_sources,
            trusted_data_control,
            capture_controllers,
            controller_specs,
            quarantine_hold,
            input_source,
            test_input_epoch_fence,
            test_presenter_fail,
            test_presenter_failure_budget,
        } = spec;
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let name = format!(
            "pikes-test-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        );
        let runtime_dir = base.join(name);
        let _ = fs::remove_dir_all(&runtime_dir);
        DirBuilder::new()
            .mode(0o700)
            .create(&runtime_dir)
            .expect("create test runtime dir");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes"));
        cmd.arg("session")
            .arg("--runtime-dir")
            .arg(&runtime_dir)
            .arg("--worker-stall-ms")
            .arg(stall_ms.to_string())
            .arg("--worker-retire-grace-ms")
            .arg(retire_ms.to_string());
        if let Some(budget) = snapshot_budget_bytes {
            cmd.arg("--snapshot-budget-bytes").arg(budget.to_string());
        }
        if let Some(transport) = snapshot_transport {
            cmd.arg("--snapshot-transport").arg(transport);
        }
        if let Some(fault) = worker_fault {
            cmd.arg("--worker-fault").arg(fault);
        }
        if in_process_presenter {
            cmd.arg("--bench-in-process-presenter");
        }
        if let Some(fault) = output_fault {
            cmd.arg("--fault-output-rotate").arg(fault);
        }
        if let Some(presenter) = presenter {
            cmd.arg("--presenter").arg(presenter);
        }
        if wm {
            cmd.arg("--wm");
        }
        if let Some((width, height)) = output_size {
            cmd.arg("--output-size").arg(format!("{width}x{height}"));
        }
        if let Some(theme_path) = theme_path {
            cmd.arg("--theme").arg(theme_path);
        }
        for trusted in &trusted_lockers {
            cmd.arg("--trusted-locker").arg(trusted);
        }
        for trusted in &trusted_input_sources {
            cmd.arg("--trusted-input-source").arg(trusted);
        }
        for trusted in &trusted_data_control {
            cmd.arg("--trusted-data-control").arg(trusted);
        }
        for controller in &capture_controllers {
            cmd.arg("--trusted-agent-capture").arg(controller);
        }
        for controller in &controller_specs {
            cmd.arg("--trusted-controller").arg(controller);
        }
        if let Some(hold) = quarantine_hold {
            cmd.arg("--test-quarantine-hold").arg(hold);
        }
        if input_source {
            cmd.arg("--input-source");
        }
        if test_input_epoch_fence {
            cmd.arg("--test-input-epoch-fence");
        }
        if let Some(fail_spec) = test_presenter_fail {
            cmd.arg("--test-presenter-fail").arg(fail_spec);
        }
        if let Some(budget_spec) = test_presenter_failure_budget {
            cmd.arg("--test-presenter-failure-budget").arg(budget_spec);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        let child = cmd.spawn().expect("spawn pikes session");
        let pid = child.id();
        let socket_path = runtime_dir.join("wayland-0");
        let lock_socket_path = runtime_dir.join("wayland-0-lock");
        let output_path = runtime_dir.join("headless-0.frame");
        let ready = runtime_dir.join("ready");
        wait_until(
            || ready.exists(),
            Duration::from_secs(10),
            "session ready marker",
        )
        .expect("session did not become ready");
        Self {
            runtime_dir,
            socket_path,
            lock_socket_path,
            output_path,
            child,
            pid,
        }
    }

    pub fn status(&self) -> BTreeMap<String, String> {
        ctl::status(&self.runtime_dir).expect("ctl status")
    }

    pub fn input_socket_path(&self) -> PathBuf {
        self.runtime_dir.join("input.sock")
    }

    pub fn ctl(&self, command: &str) -> String {
        ctl::ctl_request(&self.runtime_dir, command).expect("ctl request")
    }

    /// Forward one generic authority `session-exec` control request.
    pub fn session_exec(
        &self,
        command: &str,
        startup: Option<u32>,
        locker_launcher: bool,
    ) -> String {
        let hex: String = command.bytes().map(|byte| format!("{byte:02x}")).collect();
        let mut request = format!("session-exec {hex}");
        if let Some(index) = startup {
            request.push_str(&format!(" startup {index}"));
        }
        if locker_launcher {
            request.push_str(" role locker-launcher");
        }
        self.ctl(&request)
    }

    /// Set one session base environment value for future session-exec children.
    pub fn session_env(&self, name: &str, value: &str) -> String {
        let hex: String = if value.is_empty() {
            "-".to_string()
        } else {
            value.bytes().map(|byte| format!("{byte:02x}")).collect()
        };
        self.ctl(&format!("session-env {name} {hex}"))
    }

    /// Send one canonical `control <json>` request over the private socket.
    pub fn control(&self, request_json: &str) -> String {
        self.ctl(&format!("control {request_json}"))
    }

    pub fn control_json(&self, request_json: &str) -> pikes::core::control::JsonValue {
        let response = self.control(request_json);
        pikes::core::control::parse_json(&response, 32 * 1024)
            .unwrap_or_else(|e| panic!("invalid control response JSON: {e}: {response:?}"))
    }

    pub fn control_cmd(
        &self,
        command: &pikes::core::control::ControlCommand,
    ) -> pikes::core::control::JsonValue {
        self.control_json(&command.render_request_json())
    }

    pub fn arm_fault(&self, name: &str) {
        let r = self.ctl(&format!("arm-fault {name}"));
        assert!(r.starts_with("ok"), "arm-fault failed: {r}");
    }

    pub fn release_fault(&self) {
        let r = self.ctl("release-fault");
        assert!(r.starts_with("ok"), "release-fault failed: {r}");
    }

    pub fn set_test_presenter_fail(&self, spec: &str) {
        let r = self.ctl(&format!("test-presenter-fail {spec}"));
        assert!(r.starts_with("ok"), "test-presenter-fail failed: {r}");
    }

    /// Read the current worker's single-use input epoch token from its spawn
    /// command line (same-uid /proc visibility is part of the documented trust
    /// boundary; the token is never logged or exposed in status).
    pub fn input_epoch_token_args(&self, pid: u32) -> Option<(u64, String)> {
        let cmdline = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let args: Vec<String> = cmdline
            .split(|b| *b == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).to_string())
            .collect();
        let mut epoch = None;
        let mut token = None;
        for pair in args.windows(2) {
            if pair[0] == "--epoch" {
                epoch = pair[1].parse().ok();
            } else if pair[0] == "--input-token" {
                token = Some(pair[1].clone());
            }
        }
        Some((epoch?, token?))
    }

    pub fn worker_pid(&self) -> u32 {
        self.status()
            .get("worker_pid")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    pub fn epoch(&self) -> u64 {
        self.status()
            .get("epoch")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    pub fn phase(&self) -> String {
        self.status()
            .get("phase")
            .cloned()
            .unwrap_or_else(|| "unknown".to_string())
    }

    pub fn val_u64(&self, key: &str) -> u64 {
        self.status()
            .get(key)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    pub fn wait_status<F: FnMut(&BTreeMap<String, String>) -> bool>(
        &self,
        mut pred: F,
        timeout: Duration,
        what: &str,
    ) -> BTreeMap<String, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let status = self.status();
            if pred(&status) {
                return status;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timeout waiting for {what}; diagnostic status: {}",
                    diagnostic_status(&status)
                );
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn wait_running(&self, timeout: Duration) -> BTreeMap<String, String> {
        self.wait_status(
            |s| s.get("phase").map(|p| p == "running").unwrap_or(false),
            timeout,
            "worker running",
        )
    }

    pub fn wait_epoch_running(
        &self,
        min_epoch: u64,
        timeout: Duration,
    ) -> BTreeMap<String, String> {
        self.wait_status(
            |s| {
                s.get("phase").map(|p| p == "running").unwrap_or(false)
                    && s.get("epoch")
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or(0)
                        >= min_epoch
            },
            timeout,
            &format!("epoch >= {min_epoch} running"),
        )
    }

    pub fn wait_fault_marker(&self, timeout: Duration) -> PathBuf {
        let mut found: Option<PathBuf> = None;
        self.wait_status(
            |s| {
                if let Some(marker) = s.get("fault_marker") {
                    if marker != "-" {
                        let path = PathBuf::from(marker);
                        if path.exists() {
                            found = Some(path);
                            return true;
                        }
                    }
                }
                false
            },
            timeout,
            "fault marker file",
        );
        found.expect("marker path")
    }

    pub fn read_output(&self) -> Option<(OutputHeader, Vec<u8>)> {
        let file = File::open(&self.output_path).ok()?;
        read_frame(&file, pikes::core::MAX_OUTPUT_FRAME_BYTES)
            .ok()
            .flatten()
    }

    pub fn wait_output(
        &self,
        min_epoch: u64,
        expected_frame: u32,
        timeout: Duration,
    ) -> (OutputHeader, Vec<u8>) {
        let expected = expected_output(expected_frame);
        self.wait_output_raw(
            min_epoch,
            &expected,
            timeout,
            &format!("frame {expected_frame}"),
        )
    }

    pub fn wait_output_raw(
        &self,
        min_epoch: u64,
        expected: &[u8],
        timeout: Duration,
        what: &str,
    ) -> (OutputHeader, Vec<u8>) {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some((header, pixels)) = self.read_output() {
                if header.epoch >= min_epoch && header.seq > 0 && pixels == expected {
                    return (header, pixels);
                }
            }
            if Instant::now() >= deadline {
                let got = self.read_output().map(|(h, _)| h);
                panic!(
                    "timeout waiting for output {what} epoch>={min_epoch}; got header {:?}",
                    got
                );
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn kill_worker(&self, signal: Signal) {
        let pid = self.worker_pid();
        assert!(pid > 0, "no current worker pid to signal");
        let pid = Pid::from_raw(pid as i32).expect("valid pid");
        kill_process(pid, signal).expect("kill worker");
    }

    pub fn fd_count(&self) -> usize {
        fs::read_dir(format!("/proc/{}/fd", self.pid))
            .map(|rd| rd.count())
            .unwrap_or(0)
    }

    pub fn rss_kib(&self) -> u64 {
        let status = fs::read_to_string(format!("/proc/{}/status", self.pid)).unwrap_or_default();
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                return rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
            }
        }
        0
    }

    /// Total user+system CPU time of the authority process in clock ticks.
    pub fn cpu_ticks(&self) -> u64 {
        let stat = fs::read_to_string(format!("/proc/{}/stat", self.pid)).unwrap_or_default();
        let Some(end) = stat.rfind(')') else {
            return 0;
        };
        let fields: Vec<&str> = stat[end + 1..].split_whitespace().collect();
        let utime = fields
            .get(11)
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let stime = fields
            .get(12)
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        utime.saturating_add(stime)
    }

    /// Non-blocking authority child liveness check (true while running).
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Wait for the authority child to exit with a clean success status,
    /// without sending another control request. Used when an IPC dispatch
    /// itself terminates the real authority.
    pub fn wait_exit_success(&mut self, timeout: Duration, what: &str) {
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait().expect("try_wait session child") {
                Some(status) => {
                    assert!(status.success(), "{what}: authority exit {status:?}");
                    return;
                }
                None => {
                    assert!(Instant::now() < deadline, "{what}: authority did not exit");
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    pub fn quit(&mut self) {
        let _ = ctl::ctl_request(&self.runtime_dir, "quit");
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
    }
}

impl Drop for SessionProc {
    fn drop(&mut self) {
        let _ = ctl::ctl_request(&self.runtime_dir, "quit");
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                Ok(None) | Err(_) => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
        let _ = fs::remove_dir_all(&self.runtime_dir);
    }
}

/// Bounded allowlist of non-sensitive authority status fields for failure
/// evidence: counters, closed labels and opaque ids only. Pixels, hashes,
/// app ids/titles, focus labels, keycodes and raw input are never included.
/// `input_source_name` is excluded because it is a client-supplied label.
pub fn diagnostic_status(status: &BTreeMap<String, String>) -> String {
    const KEYS: &[&str] = &[
        "phase",
        "epoch",
        "restarts",
        "last_worker_error",
        "restoring",
        "in_flight",
        "pending_callbacks",
        "wm_tx_pending",
        "authority_state_generation",
        "layout_generation",
        "lock_phase",
        "locked",
        "lock_owner",
        "lock_surfaces",
        "lock_surface_keys",
        "lock_content_layers",
        "lock_required_generation",
        "lock_rejected_requests",
        "lock_rejected_unauthorized",
        "lock_rejected_quarantine",
        "lock_takeover_challenges",
        "lock_takeover_authorized",
        "lock_takeover_rejected_auth",
        "lock_takeovers",
        "lock_unlocks",
        "lock_surface_commits",
        "capture_pending",
        "capture_done",
        "capture_next_seq",
        "capture_pending_ids",
        "capture_done_ids",
        "control_pending",
        "keymap_generation",
        "keymap_installs",
        "keymap_rejected",
        "keymap_last_error",
        "input_source_enabled",
        "input_source_connected",
        "input_source_caps",
        "input_source_accepted",
        "input_source_events",
        "input_source_rejected",
        "input_source_disconnects",
        "input_source_policy",
        "input_source_trusted_sources",
        "input_source_pending",
        "input_source_token_epoch",
        "input_source_epoch",
        "input_source_epoch_fenced",
        "input_source_token_rejected",
    ];
    let mut parts = Vec::new();
    for key in KEYS {
        if let Some(value) = status.get(*key) {
            parts.push(format!("{key}={value}"));
        }
    }
    for (key, value) in status {
        if !KEYS.contains(&key.as_str())
            && (key.starts_with("lock_outputs") || key.starts_with("lock_rejected_"))
        {
            parts.push(format!("{key}={value}"));
        }
    }
    let mut text = parts.join(" ");
    if text.len() > 4096 {
        let mut cut = 4096;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("...");
    }
    text
}

/// Bounded capture/session-lock event tail from the existing control events
/// command. Emits only seq, epoch, kind, outcome/event, window_id, width,
/// height and record codes a..d; never pixels, hashes or raw input.
pub fn diagnostic_events(sess: &SessionProc) -> String {
    let request = pikes::core::control::ControlCommand::Events { since: 0 }.render_request_json();
    let raw = match ctl::ctl_request(&sess.runtime_dir, &format!("control {request}")) {
        Ok(raw) => raw,
        Err(error) => return format!("<events unavailable: {error}>"),
    };
    let response = match pikes::core::control::parse_json(&raw, 32 * 1024) {
        Ok(value) => value,
        Err(error) => return format!("<events invalid: {error}>"),
    };
    let mut lines = Vec::new();
    for event in capture::array_field(&response, "events") {
        let kind = event
            .field("kind")
            .and_then(JsonValue::as_str)
            .unwrap_or("-");
        if kind != "capture" && kind != "session_lock" {
            continue;
        }
        let mut line = format!(
            "seq={} epoch={} kind={kind}",
            event.field("seq").and_then(JsonValue::as_u64).unwrap_or(0),
            event
                .field("epoch")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
        );
        if let Some(outcome) = event.field("outcome").and_then(JsonValue::as_str) {
            line.push_str(&format!(" outcome={outcome}"));
        }
        if let Some(name) = event.field("event").and_then(JsonValue::as_str) {
            line.push_str(&format!(" event={name}"));
        }
        for key in ["window_id", "width", "height", "a", "b", "c", "d"] {
            if let Some(value) = event.field(key).and_then(JsonValue::as_u64) {
                line.push_str(&format!(" {key}={value}"));
            }
        }
        lines.push(line);
    }
    if lines.len() > 32 {
        lines.drain(..lines.len() - 32);
    }
    let mut text = lines.join("\n");
    if text.len() > 4096 {
        let mut cut = 4096;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n...");
    }
    if text.is_empty() {
        "-".to_string()
    } else {
        text
    }
}

// ---------------------------------------------------------------------------
// Real Wayland client fixture (never reconnects; holds one Connection).
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeymapRecord {
    pub format: u32,
    pub size: u32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardEnterRecord {
    pub serial: u32,
    pub surface_id: u32,
    pub keys: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardLeaveRecord {
    pub serial: u32,
    pub surface_id: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRecord {
    pub serial: u32,
    pub time: u32,
    pub key: u32,
    pub state: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifierRecord {
    pub serial: u32,
    pub depressed: u32,
    pub latched: u32,
    pub locked: u32,
    pub group: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointerEnterRecord {
    pub serial: u32,
    pub surface_id: u32,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointerLeaveRecord {
    pub serial: u32,
    pub surface_id: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointerMotionRecord {
    pub time: u32,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointerButtonRecord {
    pub serial: u32,
    pub time: u32,
    pub button: u32,
    pub state: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointerAxisRecord {
    pub time: u32,
    pub axis: u32,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RelativeMotionRecord {
    pub utime_hi: u32,
    pub utime_lo: u32,
    pub dx: f64,
    pub dy: f64,
    pub dx_unaccel: f64,
    pub dy_unaccel: f64,
}

impl RelativeMotionRecord {
    pub fn utime(&self) -> u64 {
        (u64::from(self.utime_hi) << 32) | u64::from(self.utime_lo)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToplevelConfigureRecord {
    pub width: i32,
    pub height: i32,
    pub states: Vec<u32>,
}

#[derive(Default)]
struct ClientState {
    configured: bool,
    configure_count: u32,
    configure_serials: Vec<u32>,
    toplevel_configures: Vec<ToplevelConfigureRecord>,
    toplevel_closes: u32,
    released: u64,
    released_buffers: Vec<usize>,
    callbacks_done: Vec<u64>,
    seat_capabilities: Option<u32>,
    seat_name: Option<String>,
    keymaps: Vec<KeymapRecord>,
    repeat_info: Option<(i32, i32)>,
    keyboard_enters: Vec<KeyboardEnterRecord>,
    keyboard_leaves: Vec<KeyboardLeaveRecord>,
    key_events: Vec<KeyRecord>,
    modifier_events: Vec<ModifierRecord>,
    pointer_enters: Vec<PointerEnterRecord>,
    pointer_leaves: Vec<PointerLeaveRecord>,
    pointer_motions: Vec<PointerMotionRecord>,
    pointer_buttons: Vec<PointerButtonRecord>,
    pointer_axes: Vec<PointerAxisRecord>,
    pointer_frames: u32,
    layer_configures: Vec<LayerConfigureRecord>,
    layer_closed: u32,
    lock_configures: Vec<LockConfigureRecord>,
    lock_locked: u32,
    lock_finished: u32,
    data_selections: Vec<Option<u32>>,
    activation_tokens: Vec<String>,
    activation_syncs: u64,
    shortcuts_inhibitor_events: BTreeMap<u32, Vec<bool>>,
    relative_motions: BTreeMap<u32, Vec<RelativeMotionRecord>>,
    locked_pointer_events: BTreeMap<u32, Vec<bool>>,
    confined_pointer_events: BTreeMap<u32, Vec<bool>>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            state.released += 1;
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, usize> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            state.released += 1;
            state.released_buffers.push(*data);
        }
    }
}

impl Dispatch<wl_callback::WlCallback, u64> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_callback::WlCallback,
        event: wl_callback::Event,
        data: &u64,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let _ = event;
        state.callbacks_done.push(*data);
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for ClientState {
    fn event(
        _state: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for ClientState {
    fn event(
        state: &mut Self,
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg_surface.ack_configure(serial);
            state.configured = true;
            state.configure_count = state.configure_count.saturating_add(1);
            state.configure_serials.push(serial);
        }
    }
}

impl Dispatch<zwlr_layer_shell_v1::ZwlrLayerShellV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &zwlr_layer_shell_v1::ZwlrLayerShellV1,
        _event: zwlr_layer_shell_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => state.layer_configures.push(LayerConfigureRecord {
                serial,
                width,
                height,
            }),
            zwlr_layer_surface_v1::Event::Closed => {
                state.layer_closed = state.layer_closed.saturating_add(1);
            }
            _ => {}
        }
    }
}

delegate_noop!(ClientState: ignore wl_compositor::WlCompositor);
delegate_noop!(ClientState: ignore wl_surface::WlSurface);
delegate_noop!(ClientState: ignore wl_shm::WlShm);
delegate_noop!(ClientState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(ClientState: ignore wl_output::WlOutput);

delegate_noop!(ClientState: ignore ext_session_lock_manager_v1::ExtSessionLockManagerV1);

impl Dispatch<ext_session_lock_v1::ExtSessionLockV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &ext_session_lock_v1::ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_session_lock_v1::Event::Locked => {
                state.lock_locked = state.lock_locked.saturating_add(1);
            }
            ext_session_lock_v1::Event::Finished => {
                state.lock_finished = state.lock_finished.saturating_add(1);
            }
            _ => {}
        }
    }
}

impl Dispatch<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &ext_session_lock_surface_v1::ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            state.lock_configures.push(LockConfigureRecord {
                serial,
                width,
                height,
            });
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for ClientState {
    fn event(
        state: &mut Self,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => state.toplevel_configures.push(ToplevelConfigureRecord {
                width,
                height,
                states: states
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|chunk| u32::from_ne_bytes(*chunk))
                    .collect(),
            }),
            xdg_toplevel::Event::Close => {
                state.toplevel_closes = state.toplevel_closes.saturating_add(1);
            }
            _ => {}
        }
    }
}

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &xdg_activation_token_v1::XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            state.activation_tokens.push(token);
        }
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitManagerV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwpKeyboardShortcutsInhibitManagerV1,
        _event: zwp_keyboard_shortcuts_inhibit_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &ZwpKeyboardShortcutsInhibitorV1,
        event: zwp_keyboard_shortcuts_inhibitor_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let active = match event {
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Active => true,
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Inactive => false,
            _ => return,
        };
        state
            .shortcuts_inhibitor_events
            .entry(proxy.id().protocol_id())
            .or_default()
            .push(active);
    }
}

impl Dispatch<ZwpRelativePointerManagerV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwpRelativePointerManagerV1,
        _event: zwp_relative_pointer_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpRelativePointerV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion {
            utime_hi,
            utime_lo,
            dx,
            dy,
            dx_unaccel,
            dy_unaccel,
        } = event
        {
            state
                .relative_motions
                .entry(proxy.id().protocol_id())
                .or_default()
                .push(RelativeMotionRecord {
                    utime_hi,
                    utime_lo,
                    dx,
                    dy,
                    dx_unaccel,
                    dy_unaccel,
                });
        }
    }
}

impl Dispatch<ZwpLockedPointerV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let locked = match event {
            zwp_locked_pointer_v1::Event::Locked => true,
            zwp_locked_pointer_v1::Event::Unlocked => false,
            _ => return,
        };
        state
            .locked_pointer_events
            .entry(proxy.id().protocol_id())
            .or_default()
            .push(locked);
    }
}

impl Dispatch<ZwpConfinedPointerV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &ZwpConfinedPointerV1,
        event: zwp_confined_pointer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let confined = match event {
            zwp_confined_pointer_v1::Event::Confined => true,
            zwp_confined_pointer_v1::Event::Unconfined => false,
            _ => return,
        };
        state
            .confined_pointer_events
            .entry(proxy.id().protocol_id())
            .or_default()
            .push(confined);
    }
}

delegate_noop!(ClientState: ignore zwp_pointer_constraints_v1::ZwpPointerConstraintsV1);
delegate_noop!(ClientState: ignore xdg_activation_v1::XdgActivationV1);
delegate_noop!(ClientState: ignore zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1);
delegate_noop!(ClientState: ignore zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1);
delegate_noop!(ClientState: ignore xdg_popup::XdgPopup);
delegate_noop!(ClientState: ignore xdg_positioner::XdgPositioner);
delegate_noop!(ClientState: ignore wl_region::WlRegion);
delegate_noop!(ClientState: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(ClientState: ignore wl_data_source::WlDataSource);
delegate_noop!(ClientState: ignore wl_data_offer::WlDataOffer);

impl Dispatch<wl_data_device::WlDataDevice, ()> for ClientState {
    fn event(
        state: &mut Self,
        _device: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_data_device::Event::Selection { id } = event {
            state
                .data_selections
                .push(id.map(|offer| offer.id().protocol_id()));
        }
    }

    event_created_child!(ClientState, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_seat::WlSeat, ()> for ClientState {
    fn event(
        state: &mut Self,
        _seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_seat::Event::Capabilities { capabilities } => {
                state.seat_capabilities = Some(match capabilities {
                    WEnum::Value(value) => value.bits(),
                    WEnum::Unknown(value) => value,
                });
            }
            wl_seat::Event::Name { name } => state.seat_name = Some(name),
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for ClientState {
    fn event(
        state: &mut Self,
        _keyboard: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                let format = match format {
                    WEnum::Value(value) => value as u32,
                    WEnum::Unknown(value) => value,
                };
                let mut bytes = Vec::new();
                let mut file = File::from(fd);
                let _ = (&mut file).take(65_536).read_to_end(&mut bytes);
                state.keymaps.push(KeymapRecord {
                    format,
                    size,
                    bytes,
                });
            }
            wl_keyboard::Event::Enter {
                serial,
                surface,
                keys,
            } => {
                let keys = keys
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|chunk| u32::from_ne_bytes(*chunk))
                    .collect();
                state.keyboard_enters.push(KeyboardEnterRecord {
                    serial,
                    surface_id: surface.id().protocol_id(),
                    keys,
                });
            }
            wl_keyboard::Event::Leave { serial, surface } => {
                state.keyboard_leaves.push(KeyboardLeaveRecord {
                    serial,
                    surface_id: surface.id().protocol_id(),
                });
            }
            wl_keyboard::Event::Key {
                serial,
                time,
                key,
                state: key_state,
            } => {
                let key_state_value = match key_state {
                    WEnum::Value(wl_keyboard::KeyState::Released) => 0,
                    WEnum::Value(wl_keyboard::KeyState::Pressed) => 1,
                    WEnum::Value(_) => 2,
                    WEnum::Unknown(value) => value,
                };
                state.key_events.push(KeyRecord {
                    serial,
                    time,
                    key,
                    state: key_state_value,
                });
            }
            wl_keyboard::Event::Modifiers {
                serial,
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            } => {
                state.modifier_events.push(ModifierRecord {
                    serial,
                    depressed: mods_depressed,
                    latched: mods_latched,
                    locked: mods_locked,
                    group,
                });
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.repeat_info = Some((rate, delay));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for ClientState {
    fn event(
        state: &mut Self,
        _pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                state.pointer_enters.push(PointerEnterRecord {
                    serial,
                    surface_id: surface.id().protocol_id(),
                    x: surface_x,
                    y: surface_y,
                });
            }
            wl_pointer::Event::Leave { serial, surface } => {
                state.pointer_leaves.push(PointerLeaveRecord {
                    serial,
                    surface_id: surface.id().protocol_id(),
                });
            }
            wl_pointer::Event::Motion {
                time,
                surface_x,
                surface_y,
            } => {
                state.pointer_motions.push(PointerMotionRecord {
                    time,
                    x: surface_x,
                    y: surface_y,
                });
            }
            wl_pointer::Event::Button {
                serial,
                time,
                button,
                state: button_state,
            } => {
                let button_state_value = match button_state {
                    WEnum::Value(wl_pointer::ButtonState::Released) => 0,
                    WEnum::Value(wl_pointer::ButtonState::Pressed) => 1,
                    WEnum::Value(_) => 2,
                    WEnum::Unknown(value) => value,
                };
                state.pointer_buttons.push(PointerButtonRecord {
                    serial,
                    time,
                    button,
                    state: button_state_value,
                });
            }
            wl_pointer::Event::Axis { time, axis, value } => {
                let axis = match axis {
                    WEnum::Value(wl_pointer::Axis::VerticalScroll) => 0,
                    WEnum::Value(wl_pointer::Axis::HorizontalScroll) => 1,
                    WEnum::Value(_) => 2,
                    WEnum::Unknown(value) => value,
                };
                state
                    .pointer_axes
                    .push(PointerAxisRecord { time, axis, value });
            }
            wl_pointer::Event::Frame => {
                state.pointer_frames = state.pointer_frames.saturating_add(1);
            }
            _ => {}
        }
    }
}

pub struct FixtureClient {
    conn: Connection,
    event_queue: EventQueue<ClientState>,
    state: ClientState,
    qh: QueueHandle<ClientState>,
    compositor: wl_compositor::WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    shm: wl_shm::WlShm,
    file: File,
    surface: wl_surface::WlSurface,
    _xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    buffer: wl_buffer::WlBuffer,
    _pool: wl_shm_pool::WlShmPool,
    next_frame: u64,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
}

impl FixtureClient {
    pub fn connect(socket_path: &Path) -> Result<Self, String> {
        Self::connect_internal(socket_path, None)
    }

    /// Connect and bind `wl_seat` (up to `seat_version`), requesting keyboard
    /// and pointer objects. The client never reconnects.
    pub fn connect_with_seat(socket_path: &Path, seat_version: u32) -> Result<Self, String> {
        Self::connect_internal(socket_path, Some(seat_version))
    }

    fn connect_internal(socket_path: &Path, seat_version: Option<u32>) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, mut event_queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let mut state = ClientState::default();

        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_wm_base: {e:?}"))?;
        let (seat, keyboard, pointer) = if let Some(version) = seat_version {
            let seat: wl_seat::WlSeat = globals
                .bind(&qh, 1..=version, ())
                .map_err(|e| format!("bind wl_seat: {e:?}"))?;
            let keyboard = seat.get_keyboard(&qh, ());
            let pointer = seat.get_pointer(&qh, ());
            (Some(seat), Some(keyboard), Some(pointer))
        } else {
            (None, None, None)
        };

        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-fixture".to_string());
        toplevel.set_app_id("pikes.fixture".to_string());
        surface.commit();
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;

        pump_until(
            &conn,
            &mut event_queue,
            &mut state,
            |s| s.configure_count > 0,
            Duration::from_secs(5),
            "initial xdg configure",
        )?;

        let fd = rustix::fs::memfd_create(
            "pikes-client-shm",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd: {e}"))?;
        let size = FIXTURE_STRIDE * FIXTURE_HEIGHT;
        rustix::fs::ftruncate(&fd, size as u64).map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let buffer = pool.create_buffer(
            0,
            FIXTURE_WIDTH as i32,
            FIXTURE_HEIGHT as i32,
            FIXTURE_STRIDE as i32,
            wl_shm::Format::Xrgb8888,
            &qh,
            (),
        );

        Ok(Self {
            conn,
            event_queue,
            state,
            qh,
            compositor,
            wm_base,
            shm,
            file,
            surface,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
            buffer,
            _pool: pool,
            next_frame: 0,
            seat,
            keyboard,
            pointer,
        })
    }

    pub fn surface_id(&self) -> u32 {
        self.surface.id().protocol_id()
    }

    pub fn seat(&self) -> Option<&wl_seat::WlSeat> {
        self.seat.as_ref()
    }

    pub fn keyboard(&self) -> Option<&wl_keyboard::WlKeyboard> {
        self.keyboard.as_ref()
    }

    pub fn pointer(&self) -> Option<&wl_pointer::WlPointer> {
        self.pointer.as_ref()
    }

    pub fn seat_capabilities(&self) -> Option<u32> {
        self.state.seat_capabilities
    }

    pub fn seat_name(&self) -> Option<&str> {
        self.state.seat_name.as_deref()
    }

    pub fn keymaps(&self) -> &[KeymapRecord] {
        &self.state.keymaps
    }

    pub fn repeat_info(&self) -> Option<(i32, i32)> {
        self.state.repeat_info
    }

    pub fn keyboard_enters(&self) -> &[KeyboardEnterRecord] {
        &self.state.keyboard_enters
    }

    pub fn keyboard_leaves(&self) -> &[KeyboardLeaveRecord] {
        &self.state.keyboard_leaves
    }

    pub fn key_events(&self) -> &[KeyRecord] {
        &self.state.key_events
    }

    pub fn modifier_events(&self) -> &[ModifierRecord] {
        &self.state.modifier_events
    }

    pub fn pointer_enters(&self) -> &[PointerEnterRecord] {
        &self.state.pointer_enters
    }

    pub fn pointer_leaves(&self) -> &[PointerLeaveRecord] {
        &self.state.pointer_leaves
    }

    pub fn pointer_motions(&self) -> &[PointerMotionRecord] {
        &self.state.pointer_motions
    }

    pub fn pointer_buttons(&self) -> &[PointerButtonRecord] {
        &self.state.pointer_buttons
    }

    pub fn pointer_axes(&self) -> &[PointerAxisRecord] {
        &self.state.pointer_axes
    }

    pub fn pointer_frames(&self) -> u32 {
        self.state.pointer_frames
    }

    fn pump_state_until<F: FnMut(&ClientState) -> bool>(
        &mut self,
        timeout: Duration,
        what: &str,
        condition: F,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            condition,
            timeout,
            what,
        )
    }

    pub fn wait_seat_capabilities(&mut self, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "seat capabilities", |s| {
            s.seat_capabilities.is_some()
        })
    }

    pub fn wait_keymap_count(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "keymap count", |s| s.keymaps.len() >= count)
    }

    pub fn wait_repeat_info(&mut self, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "keyboard repeat_info", |s| s.repeat_info.is_some())
    }

    pub fn wait_keyboard_enter_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "keyboard enter count", |s| {
            s.keyboard_enters.len() >= count
        })
    }

    pub fn wait_keyboard_leave_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "keyboard leave count", |s| {
            s.keyboard_leaves.len() >= count
        })
    }

    pub fn wait_key_count(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "key event count", |s| s.key_events.len() >= count)
    }

    pub fn wait_modifier_count(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "modifier event count", |s| {
            s.modifier_events.len() >= count
        })
    }

    pub fn wait_pointer_enter_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "pointer enter count", |s| {
            s.pointer_enters.len() >= count
        })
    }

    pub fn wait_pointer_leave_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "pointer leave count", |s| {
            s.pointer_leaves.len() >= count
        })
    }

    pub fn wait_pointer_motion_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "pointer motion count", |s| {
            s.pointer_motions.len() >= count
        })
    }

    pub fn wait_pointer_button_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "pointer button count", |s| {
            s.pointer_buttons.len() >= count
        })
    }

    pub fn wait_pointer_axis_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "pointer axis count", |s| {
            s.pointer_axes.len() >= count
        })
    }

    pub fn wait_pointer_frame_count(
        &mut self,
        count: u32,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "pointer frame count", |s| {
            s.pointer_frames >= count
        })
    }

    /// Create an additional wl_shm_pool and wl_buffer from `file` with caller
    /// chosen (possibly hostile) geometry/format. The returned proxies must be
    /// kept alive by the caller as long as the buffer is referenced.
    pub fn create_pool_buffer(
        &self,
        file: &File,
        spec: BufferSpec,
    ) -> (wl_shm_pool::WlShmPool, wl_buffer::WlBuffer) {
        let pool = self
            .shm
            .create_pool(file.as_fd(), spec.pool_size, &self.qh, ());
        let buffer = pool.create_buffer(
            spec.offset,
            spec.width,
            spec.height,
            spec.stride,
            spec.format,
            &self.qh,
            (),
        );
        let _ = self.conn.flush();
        (pool, buffer)
    }

    /// Attach `buffer` (which need not be the fixture buffer), request a frame
    /// callback and commit. No pixel writes are performed.
    pub fn begin_frame_with_buffer(
        &mut self,
        buffer: &wl_buffer::WlBuffer,
        width: i32,
        height: i32,
    ) -> Result<u64, String> {
        self.begin_frame_region_with_buffer(buffer, 0, 0, width, height)
    }

    /// Attach `buffer` and commit with a partial surface damage rectangle.
    pub fn begin_frame_region_with_buffer(
        &mut self,
        buffer: &wl_buffer::WlBuffer,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<u64, String> {
        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage(x, y, width, height);
        let seq = self.next_frame;
        self.next_frame += 1;
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(seq)
    }

    /// Destroy the current xdg_toplevel, xdg_surface and wl_surface, keeping
    /// the connection and other objects alive.
    pub fn destroy_surface(&mut self) -> Result<(), String> {
        self._toplevel.destroy();
        self._xdg_surface.destroy();
        self.surface.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    /// Create a fresh xdg toplevel role on a new wl_surface over this same
    /// connection and wait for its initial configure.
    pub fn create_role_surface(&mut self) -> Result<(), String> {
        let before = self.state.configure_count;
        self.surface = self.compositor.create_surface(&self.qh, ());
        self._xdg_surface = self.wm_base.get_xdg_surface(&self.surface, &self.qh, ());
        self._toplevel = self._xdg_surface.get_toplevel(&self.qh, ());
        self._toplevel.set_title("pikes-fixture".to_string());
        self._toplevel.set_app_id("pikes.fixture".to_string());
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.configure_count > before,
            Duration::from_secs(5),
            "recreated surface configure",
        )
    }

    /// Destroy the xdg_surface while its xdg_toplevel role object is still
    /// alive (protocol error defunct_role_object).
    pub fn destroy_xdg_surface_before_role(&mut self) -> Result<(), String> {
        self._xdg_surface.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    /// Create an xdg popup with no parent and commit it without assigning a
    /// parent role, which must be rejected as not constructed.
    pub fn request_unsupported_popup(&mut self) -> Result<(), String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, ());
        let positioner = self.wm_base.create_positioner(&self.qh, ());
        positioner.set_size(24, 20);
        positioner.set_anchor_rect(0, 0, 10, 10);
        let _popup = xdg_surface.get_popup(None, &positioner, &self.qh, ());
        surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    /// Wait until the server reports a protocol error on this connection or
    /// closes it. Returns false on timeout.
    pub fn wait_protocol_error(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.conn.protocol_error().is_some() {
                return true;
            }
            let _ = self.event_queue.dispatch_pending(&mut self.state);
            if self.conn.protocol_error().is_some() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(
                fd,
                PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
            )];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                let _ = guard.read();
            } else {
                drop(guard);
            }
        }
    }

    fn write_pattern(&self, frame: u32) -> Result<(), String> {
        let pixels = fixture_pixels(frame, FIXTURE_WIDTH, FIXTURE_HEIGHT);
        self.file
            .write_all_at(&pixels, 0)
            .map_err(|e| format!("write frame: {e}"))
    }

    /// Overwrite client backing memory without committing (the buffer must
    /// already have been released).
    pub fn overwrite_backing_without_commit(&self, junk_frame: u32) -> Result<(), String> {
        self.write_pattern(junk_frame)
    }

    pub fn begin_frame(&mut self, frame: u32) -> Result<u64, String> {
        self.write_pattern(frame)?;
        self.surface.attach(Some(&self.buffer), 0, 0);
        self.surface
            .damage(0, 0, FIXTURE_WIDTH as i32, FIXTURE_HEIGHT as i32);
        let seq = self.next_frame;
        self.next_frame += 1;
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(seq)
    }

    /// Write only one `(x, y, w, h)` region of the fixture pattern for `frame`
    /// into the client's SHM backing, leaving every other pixel untouched.
    pub fn write_fixture_region(
        &self,
        frame: u32,
        region: (u32, u32, u32, u32),
    ) -> Result<(), String> {
        let (x, y, w, h) = region;
        if w == 0
            || h == 0
            || x.saturating_add(w) > FIXTURE_WIDTH
            || y.saturating_add(h) > FIXTURE_HEIGHT
        {
            return Err(format!(
                "invalid fixture region {x},{y} {w}x{h} in {FIXTURE_WIDTH}x{FIXTURE_HEIGHT}"
            ));
        }
        let pattern = fixture_pixels(frame, FIXTURE_WIDTH, FIXTURE_HEIGHT);
        for oy in y..y + h {
            let start = ((oy * FIXTURE_WIDTH + x) * 4) as usize;
            let end = start + (w * 4) as usize;
            self.file
                .write_all_at(&pattern[start..end], start as u64)
                .map_err(|e| format!("write fixture region: {e}"))?;
        }
        Ok(())
    }

    /// Commit a frame whose backing region `(x, y, w, h)` is overwritten with
    /// `frame`'s pattern and whose surface damage covers only that region.
    /// Other pixels keep their previous committed bytes.
    pub fn begin_frame_region(
        &mut self,
        frame: u32,
        region: (u32, u32, u32, u32),
    ) -> Result<u64, String> {
        self.write_fixture_region(frame, region)?;
        let (x, y, w, h) = region;
        self.surface.attach(Some(&self.buffer), 0, 0);
        self.surface.damage(x as i32, y as i32, w as i32, h as i32);
        let seq = self.next_frame;
        self.next_frame += 1;
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(seq)
    }

    pub fn wait_callback(&mut self, seq: u64, timeout: Duration) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.callbacks_done.contains(&seq),
            timeout,
            &format!("frame callback {seq}"),
        )
    }

    pub fn wait_released(&mut self, count: u64, timeout: Duration) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.released >= count,
            timeout,
            &format!("buffer release count {count}"),
        )
    }

    pub fn commit_frame(&mut self, frame: u32, timeout: Duration) -> Result<(), String> {
        let seq = self.begin_frame(frame)?;
        self.wait_callback(seq, timeout)?;
        // Authority releases the client buffer as soon as it snapshots it.
        self.wait_released(seq + 1, timeout)?;
        Ok(())
    }

    pub fn callback_count(&self, seq: u64) -> usize {
        self.state
            .callbacks_done
            .iter()
            .filter(|&&s| s == seq)
            .count()
    }

    pub fn released_count(&self) -> u64 {
        self.state.released
    }

    pub fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let ms = remaining.as_millis().min(10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms.max(1) * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
        Ok(())
    }

    /// Drain already-available server events without blocking. A long-lived
    /// client that stops reading eventually fills the connection buffers and
    /// would be disconnected by the Wayland backend's bounded outbound queue.
    pub fn drain_events(&mut self) -> Result<(), String> {
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let Some(guard) = self.event_queue.prepare_read() else {
                break;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let zero = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let ready = matches!(poll(&mut pfds, Some(&zero)), Ok(n) if n > 0);
            if !ready {
                drop(guard);
                break;
            }
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock =>
                {
                    break;
                }
                Err(e) => return Err(format!("read: {e:?}")),
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Deterministic WM fixture client (resizeable solid buffers, configures, seat).
// ---------------------------------------------------------------------------

/// Real Wayland SHM client used by the M1.2 WM tests/court. It creates one
/// xdg_toplevel, records every xdg_toplevel configure (size + states), auto-acks
/// xdg_surface configures, and can commit arbitrary-sized deterministic solid
/// buffers over a single large SHM pool. It never reconnects.
pub struct WmFixtureClient {
    conn: Connection,
    event_queue: EventQueue<ClientState>,
    state: ClientState,
    qh: QueueHandle<ClientState>,
    globals: GlobalList,
    compositor: wl_compositor::WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    shm: wl_shm::WlShm,
    file: File,
    pool: wl_shm_pool::WlShmPool,
    surface: wl_surface::WlSurface,
    _xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    activation: xdg_activation_v1::XdgActivationV1,
    buffers: Vec<wl_buffer::WlBuffer>,
    pool_size: usize,
    next_frame: u64,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    shortcuts_managers: Vec<ZwpKeyboardShortcutsInhibitManagerV1>,
    shortcuts_inhibitors: BTreeMap<usize, ZwpKeyboardShortcutsInhibitorV1>,
    shortcuts_inhibitor_ids: BTreeMap<usize, u32>,
    relative_managers: Vec<ZwpRelativePointerManagerV1>,
    relative_pointers: BTreeMap<usize, ZwpRelativePointerV1>,
    relative_pointer_ids: BTreeMap<usize, u32>,
    pointer_constraint_managers: Vec<ZwpPointerConstraintsV1>,
    locked_pointers: BTreeMap<usize, ZwpLockedPointerV1>,
    locked_pointer_ids: BTreeMap<usize, u32>,
    confined_pointers: BTreeMap<usize, ZwpConfinedPointerV1>,
    confined_pointer_ids: BTreeMap<usize, u32>,
    virtual_pointer_managers: Vec<zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1>,
    virtual_pointers: BTreeMap<usize, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1>,
    output: Option<wl_output::WlOutput>,
    raw_socket: std::os::unix::net::UnixStream,
}

impl WmFixtureClient {
    pub fn connect(socket_path: &Path, with_seat: bool) -> Result<Self, String> {
        Self::connect_with_wm_base(socket_path, with_seat, 2)
    }

    /// Connect binding `xdg_wm_base` at version 1 (no tiled edge states).
    pub fn connect_wm_base_v1(socket_path: &Path, with_seat: bool) -> Result<Self, String> {
        Self::connect_with_wm_base(socket_path, with_seat, 1)
    }

    fn connect_with_wm_base(
        socket_path: &Path,
        with_seat: bool,
        wm_base_max: u32,
    ) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let raw_socket = stream.try_clone().map_err(|e| format!("clone: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, mut event_queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let mut state = ClientState::default();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=wm_base_max, ())
            .map_err(|e| format!("bind xdg_wm_base: {e:?}"))?;
        let activation: xdg_activation_v1::XdgActivationV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_activation_v1: {e:?}"))?;
        let (seat, keyboard, pointer) = if with_seat {
            let seat: wl_seat::WlSeat = globals
                .bind(&qh, 5..=5, ())
                .map_err(|e| format!("bind wl_seat: {e:?}"))?;
            let keyboard = seat.get_keyboard(&qh, ());
            let pointer = seat.get_pointer(&qh, ());
            (Some(seat), Some(keyboard), Some(pointer))
        } else {
            (None, None, None)
        };
        let file = make_memfd(
            "pikes-wm-client-shm",
            u64::from(OUTPUT_WIDTH) * u64::from(OUTPUT_HEIGHT) * 4,
        );
        let pool_size = (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as i32;
        let pool = shm.create_pool(file.as_fd(), pool_size, &qh, ());
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-wm-fixture".to_string());
        toplevel.set_app_id("pikes.wm.fixture".to_string());
        surface.commit();
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        pump_until(
            &conn,
            &mut event_queue,
            &mut state,
            |s| s.configure_count > 0,
            Duration::from_secs(5),
            "initial xdg configure",
        )?;
        Ok(Self {
            conn,
            event_queue,
            state,
            qh,
            globals,
            compositor,
            wm_base,
            shm,
            file,
            pool,
            surface,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
            activation,
            buffers: Vec::new(),
            pool_size: (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize,
            next_frame: 0,
            seat,
            keyboard,
            pointer,
            shortcuts_managers: Vec::new(),
            shortcuts_inhibitors: BTreeMap::new(),
            shortcuts_inhibitor_ids: BTreeMap::new(),
            relative_managers: Vec::new(),
            relative_pointers: BTreeMap::new(),
            relative_pointer_ids: BTreeMap::new(),
            pointer_constraint_managers: Vec::new(),
            locked_pointers: BTreeMap::new(),
            locked_pointer_ids: BTreeMap::new(),
            confined_pointers: BTreeMap::new(),
            confined_pointer_ids: BTreeMap::new(),
            virtual_pointer_managers: Vec::new(),
            virtual_pointers: BTreeMap::new(),
            output: None,
            raw_socket,
        })
    }

    pub fn surface_id(&self) -> u32 {
        self.surface.id().protocol_id()
    }

    pub fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    pub fn bind_shortcuts_inhibit_manager(&mut self) -> Result<usize, String> {
        let manager: ZwpKeyboardShortcutsInhibitManagerV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind keyboard shortcuts inhibit manager: {e:?}"))?;
        self.shortcuts_managers.push(manager);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(self.shortcuts_managers.len() - 1)
    }

    pub fn inhibit_shortcuts(&mut self, manager: usize, label: usize) -> Result<(), String> {
        let manager = self
            .shortcuts_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("shortcuts inhibit manager {manager} missing"))?;
        let seat = self
            .seat
            .clone()
            .ok_or_else(|| "client has no seat".to_string())?;
        let inhibitor = manager.inhibit_shortcuts(&self.surface, &seat, &self.qh, ());
        let id = inhibitor.id().protocol_id();
        self.shortcuts_inhibitors.insert(label, inhibitor);
        self.shortcuts_inhibitor_ids.insert(label, id);
        self.state.shortcuts_inhibitor_events.remove(&id);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_shortcuts_inhibitor(&mut self, label: usize) -> Result<(), String> {
        let inhibitor = self
            .shortcuts_inhibitors
            .remove(&label)
            .ok_or_else(|| format!("shortcuts inhibitor {label} missing"))?;
        inhibitor.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_shortcuts_inhibit_manager(&mut self, manager: usize) -> Result<(), String> {
        let manager = self
            .shortcuts_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("shortcuts inhibit manager {manager} missing"))?;
        manager.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn shortcuts_inhibitor_events(&self, label: usize) -> Vec<bool> {
        self.shortcuts_inhibitor_ids
            .get(&label)
            .and_then(|id| self.state.shortcuts_inhibitor_events.get(id))
            .cloned()
            .unwrap_or_default()
    }

    pub fn wait_shortcuts_inhibitor_events(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        let id = *self
            .shortcuts_inhibitor_ids
            .get(&label)
            .ok_or_else(|| format!("shortcuts inhibitor {label} id missing"))?;
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| {
                s.shortcuts_inhibitor_events
                    .get(&id)
                    .is_some_and(|events| events.len() >= count)
            },
            timeout,
            &format!("shortcuts inhibitor {label} event count {count}"),
        )
    }

    pub fn bind_relative_pointer_manager(&mut self) -> Result<usize, String> {
        let manager: ZwpRelativePointerManagerV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind relative pointer manager: {e:?}"))?;
        self.relative_managers.push(manager);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(self.relative_managers.len() - 1)
    }

    pub fn get_relative_pointer(&mut self, manager: usize, label: usize) -> Result<(), String> {
        let manager = self
            .relative_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("relative pointer manager {manager} missing"))?;
        let pointer = self
            .pointer
            .clone()
            .ok_or_else(|| "client has no pointer".to_string())?;
        let relative = manager.get_relative_pointer(&pointer, &self.qh, ());
        let id = relative.id().protocol_id();
        self.relative_pointers.insert(label, relative);
        self.relative_pointer_ids.insert(label, id);
        self.state.relative_motions.remove(&id);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_relative_pointer(&mut self, label: usize) -> Result<(), String> {
        let relative = self
            .relative_pointers
            .remove(&label)
            .ok_or_else(|| format!("relative pointer {label} missing"))?;
        relative.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_relative_pointer_manager(&mut self, manager: usize) -> Result<(), String> {
        let manager = self
            .relative_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("relative pointer manager {manager} missing"))?;
        manager.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn bind_pointer_constraints_manager(&mut self) -> Result<usize, String> {
        let manager: ZwpPointerConstraintsV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind pointer constraints manager: {e:?}"))?;
        self.pointer_constraint_managers.push(manager);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(self.pointer_constraint_managers.len() - 1)
    }

    fn optional_region(&self, rects: Option<&[FixtureRegionRect]>) -> Option<wl_region::WlRegion> {
        rects.map(|rects| self.region(rects))
    }

    pub fn lock_pointer(
        &mut self,
        manager: usize,
        label: usize,
        rects: Option<&[FixtureRegionRect]>,
        persistent: bool,
    ) -> Result<(), String> {
        let manager = self
            .pointer_constraint_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("pointer constraints manager {manager} missing"))?;
        let pointer = self
            .pointer
            .clone()
            .ok_or_else(|| "client has no pointer".to_string())?;
        let region = self.optional_region(rects);
        let lifetime = if persistent {
            zwp_pointer_constraints_v1::Lifetime::Persistent
        } else {
            zwp_pointer_constraints_v1::Lifetime::Oneshot
        };
        let locked = manager.lock_pointer(
            &self.surface,
            &pointer,
            region.as_ref(),
            lifetime,
            &self.qh,
            (),
        );
        if let Some(region) = region {
            region.destroy();
        }
        let id = locked.id().protocol_id();
        self.locked_pointers.insert(label, locked);
        self.locked_pointer_ids.insert(label, id);
        self.state.locked_pointer_events.remove(&id);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn confine_pointer(
        &mut self,
        manager: usize,
        label: usize,
        rects: Option<&[FixtureRegionRect]>,
        persistent: bool,
    ) -> Result<(), String> {
        let manager = self
            .pointer_constraint_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("pointer constraints manager {manager} missing"))?;
        let pointer = self
            .pointer
            .clone()
            .ok_or_else(|| "client has no pointer".to_string())?;
        let region = self.optional_region(rects);
        let lifetime = if persistent {
            zwp_pointer_constraints_v1::Lifetime::Persistent
        } else {
            zwp_pointer_constraints_v1::Lifetime::Oneshot
        };
        let confined = manager.confine_pointer(
            &self.surface,
            &pointer,
            region.as_ref(),
            lifetime,
            &self.qh,
            (),
        );
        if let Some(region) = region {
            region.destroy();
        }
        let id = confined.id().protocol_id();
        self.confined_pointers.insert(label, confined);
        self.confined_pointer_ids.insert(label, id);
        self.state.confined_pointer_events.remove(&id);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_locked_pointer(&mut self, label: usize) -> Result<(), String> {
        let locked = self
            .locked_pointers
            .remove(&label)
            .ok_or_else(|| format!("locked pointer {label} missing"))?;
        locked.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_confined_pointer(&mut self, label: usize) -> Result<(), String> {
        let confined = self
            .confined_pointers
            .remove(&label)
            .ok_or_else(|| format!("confined pointer {label} missing"))?;
        confined.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_pointer_constraints_manager(&mut self, manager: usize) -> Result<(), String> {
        let manager = self
            .pointer_constraint_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("pointer constraints manager {manager} missing"))?;
        manager.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn set_locked_pointer_region(
        &mut self,
        label: usize,
        rects: Option<&[FixtureRegionRect]>,
    ) -> Result<(), String> {
        let locked = self
            .locked_pointers
            .get(&label)
            .cloned()
            .ok_or_else(|| format!("locked pointer {label} missing"))?;
        let region = self.optional_region(rects);
        locked.set_region(region.as_ref());
        if let Some(region) = region {
            region.destroy();
        }
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn set_confined_pointer_region(
        &mut self,
        label: usize,
        rects: Option<&[FixtureRegionRect]>,
    ) -> Result<(), String> {
        let confined = self
            .confined_pointers
            .get(&label)
            .cloned()
            .ok_or_else(|| format!("confined pointer {label} missing"))?;
        let region = self.optional_region(rects);
        confined.set_region(region.as_ref());
        if let Some(region) = region {
            region.destroy();
        }
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn set_cursor_position_hint(
        &mut self,
        label: usize,
        surface_x: f64,
        surface_y: f64,
    ) -> Result<(), String> {
        let locked = self
            .locked_pointers
            .get(&label)
            .cloned()
            .ok_or_else(|| format!("locked pointer {label} missing"))?;
        locked.set_cursor_position_hint(surface_x, surface_y);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn locked_pointer_events(&self, label: usize) -> Vec<bool> {
        self.locked_pointer_ids
            .get(&label)
            .and_then(|id| self.state.locked_pointer_events.get(id))
            .cloned()
            .unwrap_or_default()
    }

    pub fn confined_pointer_events(&self, label: usize) -> Vec<bool> {
        self.confined_pointer_ids
            .get(&label)
            .and_then(|id| self.state.confined_pointer_events.get(id))
            .cloned()
            .unwrap_or_default()
    }

    pub fn wait_locked_pointer_events(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        let id = *self
            .locked_pointer_ids
            .get(&label)
            .ok_or_else(|| format!("locked pointer {label} id missing"))?;
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| {
                s.locked_pointer_events
                    .get(&id)
                    .is_some_and(|events| events.len() >= count)
            },
            timeout,
            &format!("locked pointer {label} event count {count}"),
        )
    }

    pub fn wait_confined_pointer_events(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        let id = *self
            .confined_pointer_ids
            .get(&label)
            .ok_or_else(|| format!("confined pointer {label} id missing"))?;
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| {
                s.confined_pointer_events
                    .get(&id)
                    .is_some_and(|events| events.len() >= count)
            },
            timeout,
            &format!("confined pointer {label} event count {count}"),
        )
    }

    pub fn release_pointer(&mut self) -> Result<(), String> {
        let pointer = self
            .pointer
            .take()
            .ok_or_else(|| "client has no pointer".to_string())?;
        pointer.release();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn relative_motions(&self, label: usize) -> Vec<RelativeMotionRecord> {
        self.relative_pointer_ids
            .get(&label)
            .and_then(|id| self.state.relative_motions.get(id))
            .cloned()
            .unwrap_or_default()
    }

    pub fn wait_relative_motion_count(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        let id = *self
            .relative_pointer_ids
            .get(&label)
            .ok_or_else(|| format!("relative pointer {label} id missing"))?;
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| {
                s.relative_motions
                    .get(&id)
                    .is_some_and(|events| events.len() >= count)
            },
            timeout,
            &format!("relative motion count {count}"),
        )
    }

    pub fn protocol_error_detail(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }

    /// Wait until the server reports a protocol error on this connection or
    /// closes it. Returns false on timeout.
    pub fn wait_protocol_error(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.conn.protocol_error().is_some() {
                return true;
            }
            let _ = self.event_queue.dispatch_pending(&mut self.state);
            if self.conn.protocol_error().is_some() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(
                fd,
                PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
            )];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                let _ = guard.read();
            } else {
                drop(guard);
            }
        }
    }

    pub fn create_activation_token(
        &mut self,
        app_id: Option<&str>,
        timeout: Duration,
    ) -> Result<String, String> {
        let token = self.activation.get_activation_token(&self.qh, ());
        if let Some(app_id) = app_id {
            token.set_app_id(app_id.to_string());
        }
        token.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let before = self.state.activation_tokens.len();
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.activation_tokens.len() > before,
            timeout,
            "activation token done",
        )?;
        let done = self
            .state
            .activation_tokens
            .last()
            .cloned()
            .unwrap_or_default();
        token.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(done)
    }

    pub fn activate(&mut self, token: &str) -> Result<(), String> {
        self.activation.activate(token.to_string(), &self.surface);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn sync(&mut self, timeout: Duration) -> Result<(), String> {
        client_sync(
            &self.conn,
            &self.qh,
            &mut self.event_queue,
            &mut self.state,
            timeout,
        )
    }

    pub fn set_title(&mut self, title: &str) {
        self._toplevel.set_title(title.to_string());
        let _ = self.conn.flush();
    }

    pub fn set_app_id(&mut self, app_id: &str) {
        self._toplevel.set_app_id(app_id.to_string());
        let _ = self.conn.flush();
    }

    fn region(&self, rects: &[FixtureRegionRect]) -> wl_region::WlRegion {
        let region = self.compositor.create_region(&self.qh, ());
        for rect in rects {
            match rect.op {
                FixtureRegionOp::Add => region.add(rect.x, rect.y, rect.width, rect.height),
                FixtureRegionOp::Subtract => {
                    region.subtract(rect.x, rect.y, rect.width, rect.height)
                }
            }
        }
        region
    }

    /// Set a wl_surface input region for the next commit. An empty slice sets
    /// an empty region (fully click-through).
    pub fn set_input_region(&mut self, rects: &[FixtureRegionRect]) -> Result<(), String> {
        let region = self.region(rects);
        self.surface.set_input_region(Some(&region));
        region.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    /// Reset the wl_surface input region to the protocol default whole surface.
    pub fn clear_input_region(&mut self) -> Result<(), String> {
        self.surface.set_input_region(None);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    /// Commit pending surface state without attaching a new buffer.
    pub fn commit_surface_state(&mut self) -> Result<(), String> {
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn toplevel_configures(&self) -> &[ToplevelConfigureRecord] {
        &self.state.toplevel_configures
    }

    pub fn configure_serials(&self) -> &[u32] {
        &self.state.configure_serials
    }

    pub fn configure_count(&self) -> u32 {
        self.state.configure_count
    }

    pub fn close_count(&self) -> u32 {
        self.state.toplevel_closes
    }

    pub fn wait_close(&mut self, timeout: Duration) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.toplevel_closes > 0,
            timeout,
            "xdg_toplevel close",
        )
    }

    pub fn set_fullscreen_request(&mut self) {
        self._toplevel.set_fullscreen(None);
        let _ = self.conn.flush();
    }

    pub fn unset_fullscreen_request(&mut self) {
        self._toplevel.unset_fullscreen();
        let _ = self.conn.flush();
    }

    pub fn set_maximized_request(&mut self) {
        self._toplevel.set_maximized();
        let _ = self.conn.flush();
    }

    pub fn unset_maximized_request(&mut self) {
        self._toplevel.unset_maximized();
        let _ = self.conn.flush();
    }

    pub fn released_count(&self) -> u64 {
        self.state.released
    }

    pub fn callback_count(&self, seq: u64) -> usize {
        self.state
            .callbacks_done
            .iter()
            .filter(|s| **s == seq)
            .count()
    }

    pub fn key_count(&self) -> usize {
        self.state.key_events.len()
    }

    pub fn keyboard_enters(&self) -> &[KeyboardEnterRecord] {
        &self.state.keyboard_enters
    }

    pub fn keyboard_leaves(&self) -> &[KeyboardLeaveRecord] {
        &self.state.keyboard_leaves
    }

    pub fn key_events(&self) -> &[KeyRecord] {
        &self.state.key_events
    }

    pub fn modifier_events(&self) -> &[ModifierRecord] {
        &self.state.modifier_events
    }

    pub fn pointer_enters(&self) -> &[PointerEnterRecord] {
        &self.state.pointer_enters
    }

    pub fn pointer_leaves(&self) -> &[PointerLeaveRecord] {
        &self.state.pointer_leaves
    }

    pub fn pointer_motions(&self) -> &[PointerMotionRecord] {
        &self.state.pointer_motions
    }

    pub fn pointer_buttons(&self) -> &[PointerButtonRecord] {
        &self.state.pointer_buttons
    }

    pub fn pointer_axes(&self) -> &[PointerAxisRecord] {
        &self.state.pointer_axes
    }

    pub fn pointer_frames(&self) -> u32 {
        self.state.pointer_frames
    }

    pub fn wait_pointer_axis_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.pointer_axes.len() >= count,
            timeout,
            &format!("pointer axis count {count}"),
        )
    }

    pub fn wait_pointer_frame_count(
        &mut self,
        count: u32,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.pointer_frames >= count,
            timeout,
            &format!("pointer frame count {count}"),
        )
    }

    pub fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let ms = remaining.as_millis().min(10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms.max(1) * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
        Ok(())
    }

    /// Drain every already-pending event without blocking or sleeping. Used
    /// before recording configure baselines so late mapping configures cannot
    /// be mistaken for responses to a new request.
    pub fn dispatch_all_pending(&mut self) -> Result<(), String> {
        for _ in 0..64 {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let Some(guard) = self.event_queue.prepare_read() else {
                break;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let zero = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let ready = matches!(poll(&mut pfds, Some(&zero)), Ok(n) if n > 0);
            if !ready {
                drop(guard);
                break;
            }
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock =>
                {
                    break;
                }
                Err(e) => return Err(format!("read: {e:?}")),
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        Ok(())
    }

    pub fn wait_toplevel_configure_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.toplevel_configures.len() >= count,
            timeout,
            &format!("xdg_toplevel configure count {count}"),
        )
    }

    /// Wait until the most recent xdg_toplevel configure matches `width` x
    /// `height` and the exact state wire list.
    pub fn wait_toplevel_configure_states(
        &mut self,
        width: i32,
        height: i32,
        states: &[u32],
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| {
                s.toplevel_configures.last().is_some_and(|configure| {
                    configure.width == width
                        && configure.height == height
                        && configure.states == states
                })
            },
            timeout,
            &format!("xdg_toplevel configure {width}x{height} states={states:?}"),
        )
    }

    /// Wait until the most recent xdg_toplevel configure matches `width` x
    /// `height` and the activated state (state wire value 4).
    pub fn wait_toplevel_configure(
        &mut self,
        width: i32,
        height: i32,
        active: bool,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| {
                s.toplevel_configures.last().is_some_and(|configure| {
                    configure.width == width
                        && configure.height == height
                        && configure.states.contains(&4) == active
                })
            },
            timeout,
            &format!("xdg_toplevel configure {width}x{height} active={active}"),
        )
    }

    fn ensure_capacity(&mut self, width: u32, height: u32) -> Result<(), String> {
        let need = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "solid size overflow".to_string())?;
        if width == 0
            || height == 0
            || width > pikes::core::MAX_SURFACE_DIM
            || height > pikes::core::MAX_SURFACE_DIM
            || need > pikes::core::MAX_SNAPSHOT_BYTES
        {
            return Err(format!("invalid solid geometry {width}x{height}"));
        }
        if need > self.pool_size {
            rustix::fs::ftruncate(&self.file, need as u64)
                .map_err(|e| format!("grow solid memfd: {e}"))?;
            self.pool.resize(need as i32);
            self.pool_size = need;
        }
        Ok(())
    }

    fn write_solid(&self, color: [u8; 4], width: u32, height: u32) -> Result<(), String> {
        let need = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "solid size overflow".to_string())?;
        if width == 0 || height == 0 || need > self.pool_size {
            return Err(format!("invalid solid geometry {width}x{height}"));
        }
        let pixels = solid_pixels(color, width, height);
        self.file
            .write_all_at(&pixels, 0)
            .map_err(|e| format!("write solid: {e}"))
    }

    pub fn overwrite_backing(&self, color: [u8; 4], width: u32, height: u32) -> Result<(), String> {
        self.write_solid(color, width, height)
    }

    fn write_region(
        &self,
        color: [u8; 4],
        width: u32,
        height: u32,
        region: (u32, u32, u32, u32),
    ) -> Result<(), String> {
        let (x, y, w, h) = region;
        if w == 0 || h == 0 || x.saturating_add(w) > width || y.saturating_add(h) > height {
            return Err(format!(
                "invalid solid region {x},{y} {w}x{h} in {width}x{height}"
            ));
        }
        let row = vec![color; w as usize];
        let row_bytes: Vec<u8> = row.iter().flat_map(|pixel| pixel.iter().copied()).collect();
        for oy in y..y + h {
            let offset = ((oy as usize) * width as usize + x as usize) * 4;
            self.file
                .write_all_at(&row_bytes, offset as u64)
                .map_err(|e| format!("write region row: {e}"))?;
        }
        Ok(())
    }

    /// Commit a solid frame updating and damaging exactly one buffer region.
    pub fn begin_solid_region(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
        region: (u32, u32, u32, u32),
    ) -> Result<(u64, u64), String> {
        let (x, y, w, h) = region;
        self.ensure_capacity(width, height)?;
        self.write_region(color, width, height, region)?;
        let buffer = self.pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        self.buffers.push(buffer.clone());
        let seq = self.next_frame;
        self.next_frame += 1;
        let released_before = self.state.released;
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage(x as i32, y as i32, w as i32, h as i32);
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok((seq, released_before))
    }

    pub fn commit_solid_region(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
        region: (u32, u32, u32, u32),
        timeout: Duration,
    ) -> Result<u64, String> {
        let (seq, released_before) = self.begin_solid_region(color, width, height, region)?;
        self.wait_callback(seq, timeout)?;
        self.wait_released(released_before + 1, timeout)?;
        Ok(seq)
    }

    /// Commit a fresh solid buffer with no client damage (unknown damage must
    /// fall back to a full snapshot).
    pub fn commit_solid_no_damage(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
        timeout: Duration,
    ) -> Result<u64, String> {
        self.ensure_capacity(width, height)?;
        self.write_solid(color, width, height)?;
        let buffer = self.pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        self.buffers.push(buffer.clone());
        let seq = self.next_frame;
        self.next_frame += 1;
        let released_before = self.state.released;
        self.surface.attach(Some(&buffer), 0, 0);
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.wait_callback(seq, timeout)?;
        self.wait_released(released_before + 1, timeout)?;
        Ok(seq)
    }

    /// Commit a solid frame without waiting for its callback/release.
    /// Returns `(seq, released_before)` so callers can wait for the release or
    /// callback separately (used by the retired-worker WM court).
    pub fn begin_solid(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
    ) -> Result<(u64, u64), String> {
        self.ensure_capacity(width, height)?;
        self.write_solid(color, width, height)?;
        let buffer = self.pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        self.buffers.push(buffer.clone());
        let seq = self.next_frame;
        self.next_frame += 1;
        let released_before = self.state.released;
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage(0, 0, width as i32, height as i32);
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok((seq, released_before))
    }

    pub fn commit_solid(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
        timeout: Duration,
    ) -> Result<u64, String> {
        let (seq, released_before) = self.begin_solid(color, width, height)?;
        self.wait_callback(seq, timeout)?;
        self.wait_released(released_before + 1, timeout)?;
        Ok(seq)
    }

    /// Nonblocking dispatch of already-queued events (no blocking wait).
    pub fn drain_now(&mut self) -> Result<(), String> {
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        if let Some(guard) = self.event_queue.prepare_read() {
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        Ok(())
    }

    pub fn wait_callback(&mut self, seq: u64, timeout: Duration) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.callbacks_done.contains(&seq),
            timeout,
            &format!("frame callback {seq}"),
        )
    }

    pub fn wait_released(&mut self, count: u64, timeout: Duration) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.released >= count,
            timeout,
            &format!("buffer release count {count}"),
        )
    }

    pub fn wait_keyboard_enter_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.keyboard_enters.len() >= count,
            timeout,
            &format!("keyboard enter count {count}"),
        )
    }

    pub fn wait_keyboard_leave_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.keyboard_leaves.len() >= count,
            timeout,
            &format!("keyboard leave count {count}"),
        )
    }

    pub fn wait_key_count(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.key_events.len() >= count,
            timeout,
            &format!("key event count {count}"),
        )
    }

    pub fn wait_modifier_count(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.modifier_events.len() >= count,
            timeout,
            &format!("modifier event count {count}"),
        )
    }

    pub fn wait_pointer_enter_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.pointer_enters.len() >= count,
            timeout,
            &format!("pointer enter count {count}"),
        )
    }

    pub fn wait_pointer_motion_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.pointer_motions.len() >= count,
            timeout,
            &format!("pointer motion count {count}"),
        )
    }

    pub fn wait_pointer_leave_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.pointer_leaves.len() >= count,
            timeout,
            &format!("pointer leave count {count}"),
        )
    }

    pub fn wait_pointer_button_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.pointer_buttons.len() >= count,
            timeout,
            &format!("pointer button count {count}"),
        )
    }

    pub fn bind_output(&mut self) -> Result<(), String> {
        if self.output.is_none() {
            let output: wl_output::WlOutput = self
                .globals
                .bind(&self.qh, 1..=4, ())
                .map_err(|e| format!("bind wl_output: {e:?}"))?;
            self.output = Some(output);
        }
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn seat_id(&self) -> Option<u32> {
        self.seat.as_ref().map(|seat| seat.id().protocol_id())
    }

    pub fn output_id(&self) -> Option<u32> {
        self.output.as_ref().map(|output| output.id().protocol_id())
    }

    pub fn bind_virtual_pointer_manager(&mut self, version: u32) -> Result<usize, String> {
        let manager: zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 = self
            .globals
            .bind(&self.qh, 1..=version, ())
            .map_err(|e| format!("bind virtual pointer manager v{version}: {e:?}"))?;
        self.virtual_pointer_managers.push(manager);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(self.virtual_pointer_managers.len() - 1)
    }

    pub fn destroy_virtual_pointer_manager(&mut self, manager: usize) -> Result<(), String> {
        let manager = self
            .virtual_pointer_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("virtual pointer manager {manager} missing"))?;
        manager.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn manager_id(&self, manager: usize) -> Option<u32> {
        self.virtual_pointer_managers
            .get(manager)
            .map(|manager| manager.id().protocol_id())
    }

    pub fn create_virtual_pointer(
        &mut self,
        manager: usize,
        label: usize,
        with_seat: bool,
    ) -> Result<(), String> {
        let manager = self
            .virtual_pointer_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("virtual pointer manager {manager} missing"))?;
        let seat = if with_seat {
            Some(
                self.seat
                    .clone()
                    .ok_or_else(|| "client has no seat".to_string())?,
            )
        } else {
            None
        };
        let pointer = manager.create_virtual_pointer(seat.as_ref(), &self.qh, ());
        self.virtual_pointers.insert(label, pointer);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn create_virtual_pointer_with_output(
        &mut self,
        manager: usize,
        label: usize,
        with_seat: bool,
        with_output: bool,
    ) -> Result<(), String> {
        let manager = self
            .virtual_pointer_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("virtual pointer manager {manager} missing"))?;
        let seat = if with_seat {
            Some(
                self.seat
                    .clone()
                    .ok_or_else(|| "client has no seat".to_string())?,
            )
        } else {
            None
        };
        let output = if with_output {
            Some(
                self.output
                    .clone()
                    .ok_or_else(|| "client has no output".to_string())?,
            )
        } else {
            None
        };
        let pointer = manager.create_virtual_pointer_with_output(
            seat.as_ref(),
            output.as_ref(),
            &self.qh,
            (),
        );
        self.virtual_pointers.insert(label, pointer);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn virtual_pointer(
        &self,
        label: usize,
    ) -> Result<zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1, String> {
        self.virtual_pointers
            .get(&label)
            .cloned()
            .ok_or_else(|| format!("virtual pointer {label} missing"))
    }

    pub fn virtual_pointer_proxy(
        &self,
        label: usize,
    ) -> Result<zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1, String> {
        self.virtual_pointer(label)
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn virtual_pointer_motion(
        &mut self,
        label: usize,
        time: u32,
        dx: f64,
        dy: f64,
    ) -> Result<(), String> {
        let pointer = self.virtual_pointer(label)?;
        pointer.motion(time, dx, dy);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn virtual_pointer_motion_absolute(
        &mut self,
        label: usize,
        time: u32,
        x: u32,
        y: u32,
        x_extent: u32,
        y_extent: u32,
    ) -> Result<(), String> {
        let pointer = self.virtual_pointer(label)?;
        pointer.motion_absolute(time, x, y, x_extent, y_extent);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn virtual_pointer_button(
        &mut self,
        label: usize,
        time: u32,
        button: u32,
        state: wl_pointer::ButtonState,
    ) -> Result<(), String> {
        let pointer = self.virtual_pointer(label)?;
        pointer.button(time, button, state);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn virtual_pointer_axis(
        &mut self,
        label: usize,
        time: u32,
        axis: wl_pointer::Axis,
        value: f64,
    ) -> Result<(), String> {
        let pointer = self.virtual_pointer(label)?;
        pointer.axis(time, axis, value);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn virtual_pointer_frame(&mut self, label: usize) -> Result<(), String> {
        let pointer = self.virtual_pointer(label)?;
        pointer.frame();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn virtual_pointer_axis_source(
        &mut self,
        label: usize,
        source: wl_pointer::AxisSource,
    ) -> Result<(), String> {
        let pointer = self.virtual_pointer(label)?;
        pointer.axis_source(source);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn virtual_pointer_axis_stop(
        &mut self,
        label: usize,
        time: u32,
        axis: wl_pointer::Axis,
    ) -> Result<(), String> {
        let pointer = self.virtual_pointer(label)?;
        pointer.axis_stop(time, axis);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn virtual_pointer_axis_discrete(
        &mut self,
        label: usize,
        time: u32,
        axis: wl_pointer::Axis,
        value: f64,
        discrete: i32,
    ) -> Result<(), String> {
        let pointer = self.virtual_pointer(label)?;
        pointer.axis_discrete(time, axis, value, discrete);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_virtual_pointer(&mut self, label: usize) -> Result<(), String> {
        let pointer = self
            .virtual_pointers
            .remove(&label)
            .ok_or_else(|| format!("virtual pointer {label} missing"))?;
        pointer.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    /// Send a raw `create_virtual_pointer` naming an arbitrary protocol id so
    /// tests can inject a foreign/unbound seat object the typed client API
    /// cannot express on this connection.
    pub fn send_raw_create_virtual_pointer(
        &mut self,
        manager: usize,
        seat_id: u32,
        new_id: u32,
    ) -> Result<(), String> {
        let manager_id = self
            .manager_id(manager)
            .ok_or_else(|| format!("virtual pointer manager {manager} missing"))?;
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut message = Vec::with_capacity(16);
        message.extend_from_slice(&manager_id.to_ne_bytes());
        message.extend_from_slice(&(16u32 << 16).to_ne_bytes());
        message.extend_from_slice(&seat_id.to_ne_bytes());
        message.extend_from_slice(&new_id.to_ne_bytes());
        (&self.raw_socket)
            .write_all(&message)
            .map_err(|e| format!("write raw create_virtual_pointer: {e}"))
    }

    /// Send a raw `create_virtual_pointer_with_output` naming arbitrary
    /// seat/output protocol ids.
    pub fn send_raw_create_virtual_pointer_with_output(
        &mut self,
        manager: usize,
        seat_id: u32,
        output_id: u32,
        new_id: u32,
    ) -> Result<(), String> {
        let manager_id = self
            .manager_id(manager)
            .ok_or_else(|| format!("virtual pointer manager {manager} missing"))?;
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut message = Vec::with_capacity(20);
        message.extend_from_slice(&manager_id.to_ne_bytes());
        message.extend_from_slice(&((20u32 << 16) | 2u32).to_ne_bytes());
        message.extend_from_slice(&seat_id.to_ne_bytes());
        message.extend_from_slice(&output_id.to_ne_bytes());
        message.extend_from_slice(&new_id.to_ne_bytes());
        (&self.raw_socket)
            .write_all(&message)
            .map_err(|e| format!("write raw create_virtual_pointer_with_output: {e}"))
    }

    pub fn protocol_error_full(&self) -> Option<(u32, String, String)> {
        self.conn
            .protocol_error()
            .map(|error| (error.code, error.object_interface, error.message))
    }

    pub fn destroy_surface(&mut self) -> Result<(), String> {
        self._toplevel.destroy();
        self._xdg_surface.destroy();
        self.surface.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    /// Unmap the toplevel by attaching a null buffer and committing, keeping
    /// all protocol objects alive for a later remap on the same connection.
    /// Returns the frame-callback sequence requested on the unmap commit.
    pub fn unmap(&mut self) -> Result<u64, String> {
        let seq = self.next_frame;
        self.next_frame += 1;
        self.surface.attach(None, 0, 0);
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(seq)
    }

    /// Per normative xdg-shell remap semantics, perform the bufferless initial
    /// commit again and wait for the authority's new configure (auto-acked by
    /// this fixture). Returns the configure count delta observed.
    pub fn remap_initial(&mut self, timeout: Duration) -> Result<(), String> {
        let before = self.state.configure_count;
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.configure_count > before,
            timeout,
            "remap initial configure",
        )?;
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }
}

/// Real Wayland layer-shell SHM client fixture for the M1.3 protocol and
/// stacking tests. It creates one `zwlr_layer_surface_v1` on a wl_surface and
/// never reconnects; configures are recorded raw unless the caller uses the
/// convenience acknowledge helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixtureLayer {
    Background,
    Bottom,
    Top,
    Overlay,
}

impl FixtureLayer {
    fn to_client(self) -> zwlr_layer_shell_v1::Layer {
        match self {
            Self::Background => zwlr_layer_shell_v1::Layer::Background,
            Self::Bottom => zwlr_layer_shell_v1::Layer::Bottom,
            Self::Top => zwlr_layer_shell_v1::Layer::Top,
            Self::Overlay => zwlr_layer_shell_v1::Layer::Overlay,
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            Self::Background => 0,
            Self::Bottom => 1,
            Self::Top => 2,
            Self::Overlay => 3,
        }
    }
}

fn client_anchor_from_bits(bits: u32) -> zwlr_layer_surface_v1::Anchor {
    let mut anchor = zwlr_layer_surface_v1::Anchor::empty();
    if bits & 1 != 0 {
        anchor |= zwlr_layer_surface_v1::Anchor::Top;
    }
    if bits & 2 != 0 {
        anchor |= zwlr_layer_surface_v1::Anchor::Bottom;
    }
    if bits & 4 != 0 {
        anchor |= zwlr_layer_surface_v1::Anchor::Left;
    }
    if bits & 8 != 0 {
        anchor |= zwlr_layer_surface_v1::Anchor::Right;
    }
    anchor
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixtureRegionOp {
    Add,
    Subtract,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixtureRegionRect {
    pub op: FixtureRegionOp,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl FixtureRegionRect {
    pub fn add(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            op: FixtureRegionOp::Add,
            x,
            y,
            width,
            height,
        }
    }

    pub fn subtract(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            op: FixtureRegionOp::Subtract,
            x,
            y,
            width,
            height,
        }
    }
}

pub struct LayerFixtureClient {
    conn: Connection,
    event_queue: EventQueue<ClientState>,
    state: ClientState,
    qh: QueueHandle<ClientState>,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    activation: xdg_activation_v1::XdgActivationV1,
    surface: wl_surface::WlSurface,
    layer_surface: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    file: File,
    pool: wl_shm_pool::WlShmPool,
    pool_size: usize,
    buffers: Vec<wl_buffer::WlBuffer>,
    next_frame: u64,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    extra_surfaces: Vec<wl_surface::WlSurface>,
}

impl LayerFixtureClient {
    pub fn connect(
        socket_path: &Path,
        layer: FixtureLayer,
        namespace: &str,
        with_seat: bool,
    ) -> Result<Self, String> {
        let mut client = Self::connect_deferred(socket_path, with_seat)?;
        client.get_layer(layer, namespace);
        client.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(client)
    }

    /// Connect and create a wl_surface without requesting a layer role yet
    /// (used to create two surfaces then insert them in reverse order).
    pub fn connect_deferred(socket_path: &Path, with_seat: bool) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let state = ClientState::default();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("bind zwlr_layer_shell_v1: {e:?}"))?;
        let activation: xdg_activation_v1::XdgActivationV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_activation_v1: {e:?}"))?;
        let (seat, keyboard, pointer) = if with_seat {
            let seat: wl_seat::WlSeat = globals
                .bind(&qh, 5..=5, ())
                .map_err(|e| format!("bind wl_seat: {e:?}"))?;
            let keyboard = seat.get_keyboard(&qh, ());
            let pointer = seat.get_pointer(&qh, ());
            (Some(seat), Some(keyboard), Some(pointer))
        } else {
            (None, None, None)
        };
        let surface = compositor.create_surface(&qh, ());
        let file = make_memfd(
            "pikes-layer-client-shm",
            u64::from(OUTPUT_WIDTH) * u64::from(OUTPUT_HEIGHT) * 4,
        );
        let pool_size = (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as i32;
        let pool = shm.create_pool(file.as_fd(), pool_size, &qh, ());
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(Self {
            conn,
            event_queue,
            state,
            qh,
            compositor,
            shm,
            layer_shell,
            activation,
            surface,
            layer_surface: None,
            file,
            pool,
            pool_size: (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize,
            buffers: Vec::new(),
            next_frame: 0,
            seat,
            keyboard,
            pointer,
            extra_surfaces: Vec::new(),
        })
    }

    /// Issue a second `get_layer_surface` for the already-roled wl_surface.
    pub fn request_second_layer_surface(&mut self) {
        let _ = self.layer_shell.get_layer_surface(
            &self.surface,
            None,
            zwlr_layer_shell_v1::Layer::Top,
            "dup".to_string(),
            &self.qh,
            (),
        );
        let _ = self.conn.flush();
    }

    /// Attach/commit a buffer and then request a layer surface on that
    /// already-constructing wl_surface (must raise already_constructed).
    pub fn request_layer_on_committed_surface(&mut self) -> Result<(), String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let buffer = self
            .pool
            .create_buffer(0, 8, 8, 32, wl_shm::Format::Xrgb8888, &self.qh, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        let _ = self.layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Top,
            "buffered".to_string(),
            &self.qh,
            (),
        );
        self.extra_surfaces.push(surface);
        self.buffers.push(buffer);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_wl_surface_first(&mut self) -> Result<(), String> {
        self.surface.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn surface_id(&self) -> u32 {
        self.surface.id().protocol_id()
    }

    pub fn create_activation_token(
        &mut self,
        app_id: Option<&str>,
        timeout: Duration,
    ) -> Result<String, String> {
        let token = self.activation.get_activation_token(&self.qh, ());
        if let Some(app_id) = app_id {
            token.set_app_id(app_id.to_string());
        }
        token.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let before = self.state.activation_tokens.len();
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            |s| s.activation_tokens.len() > before,
            timeout,
            "activation token done",
        )?;
        let done = self
            .state
            .activation_tokens
            .last()
            .cloned()
            .unwrap_or_default();
        token.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(done)
    }

    pub fn activate(&mut self, token: &str) -> Result<(), String> {
        self.activation.activate(token.to_string(), &self.surface);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn sync(&mut self, timeout: Duration) -> Result<(), String> {
        client_sync(
            &self.conn,
            &self.qh,
            &mut self.event_queue,
            &mut self.state,
            timeout,
        )
    }

    pub fn layer_shell(&self) -> &zwlr_layer_shell_v1::ZwlrLayerShellV1 {
        &self.layer_shell
    }

    pub fn surface(&self) -> &wl_surface::WlSurface {
        &self.surface
    }

    /// Request the layer role on this client's existing wl_surface.
    pub fn get_layer(&mut self, layer: FixtureLayer, namespace: &str) {
        let layer_surface = self.layer_shell.get_layer_surface(
            &self.surface,
            None,
            layer.to_client(),
            namespace.to_string(),
            &self.qh,
            (),
        );
        self.layer_surface = Some(layer_surface);
    }

    pub fn flush(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn region(&self, rects: &[FixtureRegionRect]) -> wl_region::WlRegion {
        let region = self.compositor.create_region(&self.qh, ());
        for rect in rects {
            match rect.op {
                FixtureRegionOp::Add => region.add(rect.x, rect.y, rect.width, rect.height),
                FixtureRegionOp::Subtract => {
                    region.subtract(rect.x, rect.y, rect.width, rect.height)
                }
            }
        }
        region
    }

    /// Set a wl_surface input region for the next commit. An empty slice sets
    /// an empty region (fully click-through).
    pub fn set_input_region(&mut self, rects: &[FixtureRegionRect]) -> Result<(), String> {
        let region = self.region(rects);
        self.surface.set_input_region(Some(&region));
        region.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    /// Reset the wl_surface input region to the protocol default whole surface.
    pub fn clear_input_region(&mut self) -> Result<(), String> {
        self.surface.set_input_region(None);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn ls(&self) -> &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1 {
        self.layer_surface
            .as_ref()
            .expect("layer surface role not created")
    }

    pub fn layer_surface(&self) -> &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1 {
        self.ls()
    }

    pub fn set_size(&self, width: u32, height: u32) {
        self.ls().set_size(width, height);
    }

    pub fn set_anchor(&self, bits: u32) {
        self.ls().set_anchor(client_anchor_from_bits(bits));
    }

    pub fn set_exclusive_zone(&self, zone: i32) {
        self.ls().set_exclusive_zone(zone);
    }

    pub fn set_margin(&self, top: i32, right: i32, bottom: i32, left: i32) {
        self.ls().set_margin(top, right, bottom, left);
    }

    pub fn set_keyboard_interactivity(&self, value: u32) {
        let value = match value {
            0 => zwlr_layer_surface_v1::KeyboardInteractivity::None,
            1 => zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive,
            _ => zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand,
        };
        self.ls().set_keyboard_interactivity(value);
    }

    pub fn set_layer(&self, layer: FixtureLayer) {
        self.ls().set_layer(layer.to_client());
    }

    pub fn configure_count(&self) -> usize {
        self.state.layer_configures.len()
    }

    pub fn configures(&self) -> &[LayerConfigureRecord] {
        &self.state.layer_configures
    }

    pub fn last_configure(&self) -> Option<LayerConfigureRecord> {
        self.state.layer_configures.last().copied()
    }

    pub fn layer_closed_count(&self) -> u32 {
        self.state.layer_closed
    }

    pub fn key_events(&self) -> &[KeyRecord] {
        &self.state.key_events
    }

    pub fn keyboard_enters(&self) -> &[KeyboardEnterRecord] {
        &self.state.keyboard_enters
    }

    pub fn keyboard_leaves(&self) -> &[KeyboardLeaveRecord] {
        &self.state.keyboard_leaves
    }

    pub fn pointer_enters(&self) -> &[PointerEnterRecord] {
        &self.state.pointer_enters
    }

    pub fn pointer_leaves(&self) -> &[PointerLeaveRecord] {
        &self.state.pointer_leaves
    }

    pub fn pointer_buttons(&self) -> &[PointerButtonRecord] {
        &self.state.pointer_buttons
    }

    pub fn modifier_events(&self) -> &[ModifierRecord] {
        &self.state.modifier_events
    }

    pub fn wait_seat_capabilities(&mut self, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "layer seat capabilities", |s| {
            s.seat_capabilities.is_some()
        })
    }

    pub fn wait_key_count(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "layer key count", |s| s.key_events.len() >= count)
    }

    pub fn wait_keyboard_enter_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "layer keyboard enter count", |s| {
            s.keyboard_enters.len() >= count
        })
    }

    pub fn wait_pointer_enter_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "layer pointer enter count", |s| {
            s.pointer_enters.len() >= count
        })
    }

    fn pump_state_until<F: FnMut(&ClientState) -> bool>(
        &mut self,
        timeout: Duration,
        what: &str,
        condition: F,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            condition,
            timeout,
            what,
        )
    }

    pub fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let ms = remaining.as_millis().min(10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms.max(1) * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
        Ok(())
    }

    /// Bufferless commit used for the initial layer-shell handshake (or a
    /// state-only update). Does not wait for the configure event.
    pub fn commit_bufferless(&mut self) -> Result<(), String> {
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn wait_configure_count(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "layer configure", |s| {
            s.layer_configures.len() >= count
        })
    }

    pub fn ack_configure(&mut self, serial: u32) -> Result<(), String> {
        self.ls().ack_configure(serial);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    /// Complete the initial bufferless commit/configure/ack handshake.
    pub fn handshake(&mut self, timeout: Duration) -> Result<LayerConfigureRecord, String> {
        let before = self.state.layer_configures.len();
        self.commit_bufferless()?;
        self.wait_configure_count(before + 1, timeout)?;
        let configure = self
            .state
            .layer_configures
            .last()
            .copied()
            .ok_or_else(|| "missing layer configure".to_string())?;
        self.ack_configure(configure.serial)?;
        Ok(configure)
    }

    fn ensure_capacity(&mut self, width: u32, height: u32) -> Result<(), String> {
        let need = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "solid size overflow".to_string())?;
        if width == 0
            || height == 0
            || width > pikes::core::MAX_SURFACE_DIM
            || height > pikes::core::MAX_SURFACE_DIM
            || need > pikes::core::MAX_SNAPSHOT_BYTES
        {
            return Err(format!("invalid solid geometry {width}x{height}"));
        }
        if need > self.pool_size {
            rustix::fs::ftruncate(&self.file, need as u64)
                .map_err(|e| format!("grow layer solid memfd: {e}"))?;
            self.pool.resize(need as i32);
            self.pool_size = need;
        }
        Ok(())
    }

    fn write_solid(&self, color: [u8; 4], width: u32, height: u32) -> Result<(), String> {
        let need = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "solid size overflow".to_string())?;
        if width == 0 || height == 0 || need > self.pool_size {
            return Err(format!("invalid solid geometry {width}x{height}"));
        }
        let pixels = solid_pixels(color, width, height);
        self.file
            .write_all_at(&pixels, 0)
            .map_err(|e| format!("write solid: {e}"))
    }

    pub fn overwrite_backing(&self, color: [u8; 4], width: u32, height: u32) -> Result<(), String> {
        self.write_solid(color, width, height)
    }

    /// Commit a solid buffer frame (creating a fresh pool buffer) without
    /// waiting for callback/release. Returns `(seq, released_before)`.
    pub fn begin_solid(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
    ) -> Result<(u64, u64), String> {
        self.ensure_capacity(width, height)?;
        self.write_solid(color, width, height)?;
        let buffer = self.pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        self.buffers.push(buffer.clone());
        let seq = self.next_frame;
        self.next_frame += 1;
        let released_before = self.state.released;
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage(0, 0, width as i32, height as i32);
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok((seq, released_before))
    }

    fn write_region(
        &self,
        color: [u8; 4],
        width: u32,
        height: u32,
        region: (u32, u32, u32, u32),
    ) -> Result<(), String> {
        let (x, y, w, h) = region;
        if w == 0 || h == 0 || x.saturating_add(w) > width || y.saturating_add(h) > height {
            return Err(format!(
                "invalid layer solid region {x},{y} {w}x{h} in {width}x{height}"
            ));
        }
        let row = vec![color; w as usize];
        let row_bytes: Vec<u8> = row.iter().flat_map(|pixel| pixel.iter().copied()).collect();
        for oy in y..y + h {
            let offset = ((oy as usize) * width as usize + x as usize) * 4;
            self.file
                .write_all_at(&row_bytes, offset as u64)
                .map_err(|e| format!("write layer region row: {e}"))?;
        }
        Ok(())
    }

    /// Commit a partial damage region (creating a fresh pool buffer) without
    /// waiting for callback/release. Returns `(seq, released_before)`.
    pub fn begin_solid_region(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
        region: (u32, u32, u32, u32),
    ) -> Result<(u64, u64), String> {
        let (x, y, w, h) = region;
        self.ensure_capacity(width, height)?;
        self.write_region(color, width, height, region)?;
        let buffer = self.pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        self.buffers.push(buffer.clone());
        let seq = self.next_frame;
        self.next_frame += 1;
        let released_before = self.state.released;
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage(x as i32, y as i32, w as i32, h as i32);
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok((seq, released_before))
    }

    pub fn wait_released(&mut self, count: u64, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "layer buffer release", |s| s.released >= count)
    }

    pub fn wait_callback_and_release(
        &mut self,
        seq: u64,
        released_before: u64,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "layer callback", |s| {
            s.callbacks_done.contains(&seq)
        })?;
        self.pump_state_until(timeout, "layer release", |s| s.released > released_before)?;
        Ok(())
    }

    /// Commit a solid buffer frame (creating a fresh pool buffer) and wait for
    /// the authority's callback and buffer release.
    pub fn commit_solid(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
        timeout: Duration,
    ) -> Result<u64, String> {
        let (seq, released_before) = self.begin_solid(color, width, height)?;
        self.wait_callback_and_release(seq, released_before, timeout)?;
        Ok(seq)
    }

    /// State-only commit (no buffer attached, already mapped) that flushes the
    /// request and waits for the authority to deliver any new configure.
    pub fn state_only_commit(&mut self) -> Result<(), String> {
        self.commit_bufferless()
    }

    /// Unmap by attaching a null buffer and committing, keeping protocol
    /// objects alive for remap.
    pub fn unmap(&mut self) -> Result<(), String> {
        self.surface.attach(None, 0, 0);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_layer_surface(&mut self) -> Result<(), String> {
        if let Some(layer_surface) = self.layer_surface.take() {
            layer_surface.destroy();
        }
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_surface(&mut self) -> Result<(), String> {
        if let Some(layer_surface) = self.layer_surface.take() {
            layer_surface.destroy();
        }
        self.surface.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(err) = self.conn.protocol_error() {
                return Some((err.code, err.message));
            }
            let _ = self.event_queue.dispatch_pending(&mut self.state);
            if let Some(err) = self.conn.protocol_error() {
                return Some((err.code, err.message));
            }
            if Instant::now() >= deadline {
                return None;
            }
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(
                fd,
                PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
            )];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                let _ = guard.read();
            } else {
                drop(guard);
            }
        }
    }
}

/// Real Wayland SHM session-lock client fixture. It binds the single output
/// and `ext_session_lock_manager_v1`, requests locks/lock surfaces, records
/// configure/locked/finished events and seat input, and can acknowledge or
/// deliberately mis-ack configure serials. It never reconnects.
pub struct LockFixtureClient {
    conn: Connection,
    event_queue: EventQueue<ClientState>,
    state: ClientState,
    qh: QueueHandle<ClientState>,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    lock_manager: ext_session_lock_manager_v1::ExtSessionLockManagerV1,
    output: wl_output::WlOutput,
    surface: wl_surface::WlSurface,
    lock: Option<ext_session_lock_v1::ExtSessionLockV1>,
    lock_surface: Option<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1>,
    extra_locks: Vec<ext_session_lock_v1::ExtSessionLockV1>,
    file: File,
    pool: wl_shm_pool::WlShmPool,
    buffers: Vec<wl_buffer::WlBuffer>,
    next_frame: u64,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    extra_surfaces: Vec<wl_surface::WlSurface>,
    data_manager: wl_data_device_manager::WlDataDeviceManager,
    data_device: Option<wl_data_device::WlDataDevice>,
    sources: BTreeMap<usize, wl_data_source::WlDataSource>,
    pool_size: std::cell::Cell<usize>,
}

impl LockFixtureClient {
    pub fn connect(socket_path: &Path, with_seat: bool) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let state = ClientState::default();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let output: wl_output::WlOutput = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("bind wl_output: {e:?}"))?;
        let lock_manager: ext_session_lock_manager_v1::ExtSessionLockManagerV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind ext_session_lock_manager_v1: {e:?}"))?;
        let data_manager: wl_data_device_manager::WlDataDeviceManager = globals
            .bind(&qh, 1..=3, ())
            .map_err(|e| format!("bind wl_data_device_manager: {e:?}"))?;
        let (seat, keyboard, pointer, data_device) = if with_seat {
            let seat: wl_seat::WlSeat = globals
                .bind(&qh, 5..=5, ())
                .map_err(|e| format!("bind wl_seat: {e:?}"))?;
            let keyboard = seat.get_keyboard(&qh, ());
            let pointer = seat.get_pointer(&qh, ());
            let data_device = data_manager.get_data_device(&seat, &qh, ());
            (Some(seat), Some(keyboard), Some(pointer), Some(data_device))
        } else {
            (None, None, None, None)
        };
        let surface = compositor.create_surface(&qh, ());
        let size = (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as u64;
        let file = make_memfd("pikes-lock-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(Self {
            conn,
            event_queue,
            state,
            qh,
            compositor,
            shm,
            lock_manager,
            output,
            surface,
            lock: None,
            lock_surface: None,
            extra_locks: Vec::new(),
            file,
            pool,
            buffers: Vec::new(),
            next_frame: 0,
            seat,
            keyboard,
            pointer,
            extra_surfaces: Vec::new(),
            data_manager,
            data_device,
            sources: BTreeMap::new(),
            pool_size: std::cell::Cell::new(size as usize),
        })
    }

    pub fn create_data_source_label(&mut self, label: usize) -> Result<(), String> {
        let source = self.data_manager.create_data_source(&self.qh, ());
        self.sources.insert(label, source);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn source_offer_mime(&mut self, label: usize, mime_type: &str) -> Result<(), String> {
        let source = self
            .sources
            .get(&label)
            .cloned()
            .ok_or_else(|| format!("source {label} missing"))?;
        source.offer(mime_type.to_string());
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn set_selection_source(
        &mut self,
        source_label: Option<usize>,
        serial: u32,
    ) -> Result<(), String> {
        let device = self
            .data_device
            .clone()
            .ok_or_else(|| "data device missing".to_string())?;
        let source = match source_label {
            Some(label) => Some(
                self.sources
                    .get(&label)
                    .cloned()
                    .ok_or_else(|| format!("source {label} missing"))?,
            ),
            None => None,
        };
        device.set_selection(source.as_ref(), serial);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn data_selection_events(&self) -> &[Option<u32>] {
        &self.state.data_selections
    }

    pub fn request_lock(&mut self) -> Result<(), String> {
        let lock = self.lock_manager.lock(&self.qh, ());
        self.lock = Some(lock);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn request_second_lock(&mut self) -> Result<(), String> {
        let lock = self.lock_manager.lock(&self.qh, ());
        self.extra_locks.push(lock);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn get_lock_surface(&mut self) -> Result<(), String> {
        let lock = self
            .lock
            .as_ref()
            .ok_or_else(|| "lock object not requested".to_string())?;
        let lock_surface = lock.get_lock_surface(&self.surface, &self.output, &self.qh, ());
        self.lock_surface = Some(lock_surface);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn get_lock_surface_on_new_surface(&mut self) -> Result<(), String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let lock = self
            .lock
            .as_ref()
            .ok_or_else(|| "lock object not requested".to_string())?;
        let lock_surface = lock.get_lock_surface(&surface, &self.output, &self.qh, ());
        self.extra_surfaces.push(surface);
        self.lock_surface = Some(lock_surface);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn get_lock_surface_on_existing_role(&mut self) -> Result<(), String> {
        // Re-request a lock surface on the wl_surface that already received
        // the lock-surface role via `get_lock_surface`.
        let lock = self
            .lock
            .as_ref()
            .ok_or_else(|| "lock object not requested".to_string())?;
        let _ = lock.get_lock_surface(&self.surface, &self.output, &self.qh, ());
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn get_lock_surface_on_committed_surface(&mut self) -> Result<(), String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let buffer = self
            .pool
            .create_buffer(0, 8, 8, 32, wl_shm::Format::Xrgb8888, &self.qh, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        let lock = self
            .lock
            .as_ref()
            .ok_or_else(|| "lock object not requested".to_string())?;
        let lock_surface = lock.get_lock_surface(&surface, &self.output, &self.qh, ());
        self.extra_surfaces.push(surface);
        self.buffers.push(buffer);
        self.lock_surface = Some(lock_surface);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn commit_null_buffer(&mut self) -> Result<(), String> {
        self.surface.attach(None, 0, 0);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn lock_manager(&self) -> &ext_session_lock_manager_v1::ExtSessionLockManagerV1 {
        &self.lock_manager
    }

    pub fn output(&self) -> &wl_output::WlOutput {
        &self.output
    }

    pub fn compositor(&self) -> &wl_compositor::WlCompositor {
        &self.compositor
    }

    pub fn shm(&self) -> &wl_shm::WlShm {
        &self.shm
    }

    pub fn surface(&self) -> &wl_surface::WlSurface {
        &self.surface
    }

    pub fn surface_id(&self) -> u32 {
        self.surface.id().protocol_id()
    }

    pub fn lock_surface(&self) -> Option<&ext_session_lock_surface_v1::ExtSessionLockSurfaceV1> {
        self.lock_surface.as_ref()
    }

    pub fn lock_locked_count(&self) -> u32 {
        self.state.lock_locked
    }

    pub fn callback_count(&self, seq: u64) -> usize {
        self.state
            .callbacks_done
            .iter()
            .filter(|&&done| done == seq)
            .count()
    }

    pub fn lock_finished_count(&self) -> u32 {
        self.state.lock_finished
    }

    pub fn configures(&self) -> &[LockConfigureRecord] {
        &self.state.lock_configures
    }

    pub fn last_configure(&self) -> Option<LockConfigureRecord> {
        self.state.lock_configures.last().copied()
    }

    pub fn key_events(&self) -> &[KeyRecord] {
        &self.state.key_events
    }

    pub fn keyboard_enters(&self) -> &[KeyboardEnterRecord] {
        &self.state.keyboard_enters
    }

    pub fn keyboard_leaves(&self) -> &[KeyboardLeaveRecord] {
        &self.state.keyboard_leaves
    }

    pub fn pointer_enters(&self) -> &[PointerEnterRecord] {
        &self.state.pointer_enters
    }

    pub fn pointer_leaves(&self) -> &[PointerLeaveRecord] {
        &self.state.pointer_leaves
    }

    pub fn pointer_motions(&self) -> &[PointerMotionRecord] {
        &self.state.pointer_motions
    }

    pub fn pointer_buttons(&self) -> &[PointerButtonRecord] {
        &self.state.pointer_buttons
    }

    pub fn pointer_axes(&self) -> &[PointerAxisRecord] {
        &self.state.pointer_axes
    }

    pub fn modifier_events(&self) -> &[ModifierRecord] {
        &self.state.modifier_events
    }

    fn pump_state_until<F: FnMut(&ClientState) -> bool>(
        &mut self,
        timeout: Duration,
        what: &str,
        condition: F,
    ) -> Result<(), String> {
        pump_until(
            &self.conn,
            &mut self.event_queue,
            &mut self.state,
            condition,
            timeout,
            what,
        )
    }

    pub fn wait_lock_configure(
        &mut self,
        timeout: Duration,
    ) -> Result<LockConfigureRecord, String> {
        self.pump_state_until(timeout, "lock configure", |s| !s.lock_configures.is_empty())?;
        self.state
            .lock_configures
            .last()
            .copied()
            .ok_or_else(|| "missing lock configure".to_string())
    }

    pub fn wait_locked(&mut self, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "session lock locked event", |s| s.lock_locked > 0)
    }

    pub fn wait_finished(&mut self, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "session lock finished event", |s| {
            s.lock_finished > 0
        })
    }

    pub fn wait_key_count(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "lock key events", |s| s.key_events.len() >= count)
    }

    pub fn wait_keyboard_enter_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "lock keyboard enter", |s| {
            s.keyboard_enters.len() >= count
        })
    }

    pub fn wait_pointer_enter_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "lock pointer enter", |s| {
            s.pointer_enters.len() >= count
        })
    }

    pub fn wait_pointer_motion_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "lock pointer motion", |s| {
            s.pointer_motions.len() >= count
        })
    }

    pub fn wait_pointer_button_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "lock pointer button", |s| {
            s.pointer_buttons.len() >= count
        })
    }

    pub fn wait_pointer_axis_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "lock pointer axis", |s| {
            s.pointer_axes.len() >= count
        })
    }

    pub fn wait_pointer_leave_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "lock pointer leave", |s| {
            s.pointer_leaves.len() >= count
        })
    }

    pub fn wait_keyboard_leave_count(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "lock keyboard leave", |s| {
            s.keyboard_leaves.len() >= count
        })
    }

    pub fn wait_modifier_count(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        self.pump_state_until(timeout, "lock modifier events", |s| {
            s.modifier_events.len() >= count
        })
    }

    pub fn ack_configure(&mut self, serial: u32) -> Result<(), String> {
        let lock_surface = self
            .lock_surface
            .as_ref()
            .ok_or_else(|| "lock surface not created".to_string())?;
        lock_surface.ack_configure(serial);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn write_solid(&self, color: [u8; 4], width: u32, height: u32) -> Result<(), String> {
        let need = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "solid size overflow".to_string())?;
        if width == 0
            || height == 0
            || !pikes::core::output_frame_fits(width, height)
            || need > pikes::core::MAX_OUTPUT_FRAME_BYTES
        {
            return Err(format!("invalid solid geometry {width}x{height}"));
        }
        if need > self.pool_size.get() {
            rustix::fs::ftruncate(&self.file, need as u64)
                .map_err(|e| format!("grow lock solid memfd: {e}"))?;
            self.pool.resize(need as i32);
            self.pool_size.set(need);
        }
        let pixels = solid_pixels(color, width, height);
        self.file
            .write_all_at(&pixels, 0)
            .map_err(|e| format!("write solid: {e}"))
    }

    pub fn overwrite_backing(&self, color: [u8; 4], width: u32, height: u32) -> Result<(), String> {
        self.write_solid(color, width, height)
    }

    pub fn begin_surface_solid(
        &mut self,
        surface: &wl_surface::WlSurface,
        color: [u8; 4],
        width: u32,
        height: u32,
    ) -> Result<(u64, u64), String> {
        self.write_solid(color, width, height)?;
        let buffer = self.pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        self.buffers.push(buffer.clone());
        let seq = self.next_frame;
        self.next_frame += 1;
        let released_before = self.state.released;
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, width as i32, height as i32);
        let _callback = surface.frame(&self.qh, seq);
        surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok((seq, released_before))
    }

    pub fn begin_lock_solid(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
    ) -> Result<(u64, u64), String> {
        let surface = self.surface.clone();
        self.begin_surface_solid(&surface, color, width, height)
    }

    pub fn wait_callback_and_release(
        &mut self,
        seq: u64,
        released_before: u64,
        timeout: Duration,
    ) -> Result<(), String> {
        self.pump_state_until(timeout, "lock callback", |s| {
            s.callbacks_done.contains(&seq)
        })?;
        self.pump_state_until(timeout, "lock release", |s| s.released > released_before)?;
        Ok(())
    }

    pub fn commit_lock_solid(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
        timeout: Duration,
    ) -> Result<u64, String> {
        let (seq, released_before) = self.begin_lock_solid(color, width, height)?;
        self.wait_callback_and_release(seq, released_before, timeout)?;
        Ok(seq)
    }

    /// Complete the normative flow: request lock, create lock surface, wait
    /// immediate configure, ack, commit matching solid buffer, wait locked.
    pub fn lock_and_commit(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
        timeout: Duration,
    ) -> Result<LockConfigureRecord, String> {
        self.request_lock()?;
        self.get_lock_surface()?;
        let configure = self.wait_lock_configure(timeout)?;
        self.ack_configure(configure.serial)?;
        self.commit_lock_solid(color, width, height, timeout)?;
        Ok(configure)
    }

    pub fn unlock_and_destroy(&mut self) -> Result<(), String> {
        if let Some(lock) = self.lock.take() {
            lock.unlock_and_destroy();
            self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        }
        Ok(())
    }

    pub fn destroy_lock(&mut self) -> Result<(), String> {
        if let Some(lock) = self.lock.take() {
            lock.destroy();
            self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        }
        Ok(())
    }

    pub fn destroy_lock_surface(&mut self) -> Result<(), String> {
        if let Some(lock_surface) = self.lock_surface.take() {
            lock_surface.destroy();
        }
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn destroy_surface(&mut self) -> Result<(), String> {
        self.surface.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let ms = remaining.as_millis().min(10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms.max(1) * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
        Ok(())
    }

    pub fn protocol_error_detail(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }

    pub fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(err) = self.conn.protocol_error() {
                return Some((err.code, err.message));
            }
            let _ = self.event_queue.dispatch_pending(&mut self.state);
            if let Some(err) = self.conn.protocol_error() {
                return Some((err.code, err.message));
            }
            if Instant::now() >= deadline {
                return None;
            }
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(
                fd,
                PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
            )];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                let _ = guard.read();
            } else {
                drop(guard);
            }
        }
    }
}

/// Multi-buffer solid-color real Wayland SHM client used by WM saturation and
/// hidden-animation courts. Buffers are recycled only after `wl_buffer.release`;
/// each commit requests one frame callback and the client never reconnects.
pub struct SolidPipelinedClient {
    conn: Connection,
    event_queue: EventQueue<ClientState>,
    state: ClientState,
    qh: QueueHandle<ClientState>,
    _compositor: wl_compositor::WlCompositor,
    _shm: wl_shm::WlShm,
    _wm_base: xdg_wm_base::XdgWmBase,
    file: File,
    surface: wl_surface::WlSurface,
    _xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    buffers: Vec<wl_buffer::WlBuffer>,
    _pool: wl_shm_pool::WlShmPool,
    width: u32,
    height: u32,
    frame_bytes: usize,
    next_frame: u64,
    in_use: Vec<Option<u64>>,
    submitted_frames: u64,
    processed_callbacks: usize,
    processed_releases: usize,
    release_total: u64,
}

impl SolidPipelinedClient {
    pub fn connect(
        socket_path: &Path,
        width: u32,
        height: u32,
        buffers: usize,
    ) -> Result<Self, String> {
        if buffers == 0 || width == 0 || height == 0 {
            return Err("invalid solid pipelined geometry/buffers".to_string());
        }
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, mut event_queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let mut state = ClientState::default();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_wm_base: {e:?}"))?;
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-solid-pipelined".to_string());
        toplevel.set_app_id("pikes.solid.pipelined".to_string());
        surface.commit();
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        pump_until(
            &conn,
            &mut event_queue,
            &mut state,
            |s| s.configure_count > 0,
            Duration::from_secs(5),
            "initial solid pipelined configure",
        )?;
        let frame_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "solid frame size overflow".to_string())?;
        let size = frame_bytes
            .checked_mul(buffers)
            .ok_or_else(|| "solid pool size overflow".to_string())?;
        let fd = rustix::fs::memfd_create(
            "pikes-solid-pipelined-shm",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd: {e}"))?;
        rustix::fs::ftruncate(&fd, size as u64).map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let mut wl_buffers = Vec::with_capacity(buffers);
        for i in 0..buffers {
            let buffer = pool.create_buffer(
                (i * frame_bytes) as i32,
                width as i32,
                height as i32,
                (width * 4) as i32,
                wl_shm::Format::Xrgb8888,
                &qh,
                i,
            );
            wl_buffers.push(buffer);
        }
        Ok(Self {
            conn,
            event_queue,
            state,
            qh,
            _compositor: compositor,
            _shm: shm,
            _wm_base: wm_base,
            file,
            surface,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
            buffers: wl_buffers,
            _pool: pool,
            width,
            height,
            frame_bytes,
            next_frame: 0,
            in_use: vec![None; buffers],
            submitted_frames: 0,
            processed_callbacks: 0,
            processed_releases: 0,
            release_total: 0,
        })
    }

    pub fn submitted_frames(&self) -> u64 {
        self.submitted_frames
    }

    pub fn processed_callbacks(&self) -> usize {
        self.processed_callbacks
    }

    pub fn pending_callbacks(&self) -> usize {
        (self.submitted_frames as usize).saturating_sub(self.processed_callbacks)
    }

    pub fn release_total(&self) -> u64 {
        self.release_total
    }

    pub fn has_free_buffer(&self) -> bool {
        self.in_use.iter().any(|slot| slot.is_none())
    }

    pub fn has_in_use_buffers(&self) -> bool {
        self.in_use.iter().any(|slot| slot.is_some())
    }

    pub fn absorb_events(&mut self) -> Result<(), String> {
        while self.processed_releases < self.state.released_buffers.len() {
            let idx = self.state.released_buffers[self.processed_releases];
            self.processed_releases += 1;
            if idx >= self.in_use.len() {
                return Err(format!("release for out-of-range buffer {idx}"));
            }
            if self.in_use[idx].is_none() {
                return Err(format!("release for idle buffer {idx}"));
            }
            self.in_use[idx] = None;
            self.release_total = self.release_total.saturating_add(1);
        }
        while self.processed_callbacks < self.state.callbacks_done.len() {
            self.processed_callbacks += 1;
        }
        Ok(())
    }

    pub fn dispatch_pending_and_absorb(&mut self) -> Result<(), String> {
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        self.absorb_events()
    }

    pub fn read_now(&mut self) -> Result<(), String> {
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        if let Some(guard) = self.event_queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(format!("read: {e:?}")),
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        self.absorb_events()
    }

    pub fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            self.absorb_events()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let ms = remaining.as_millis().min(5) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms.max(1) * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
        Ok(())
    }

    pub fn submit_solid(&mut self, color: [u8; 4]) -> Result<(u64, usize), String> {
        self.absorb_events()?;
        let idx = self
            .in_use
            .iter()
            .position(|slot| slot.is_none())
            .ok_or_else(|| "no released solid buffer available".to_string())?;
        let pixels = solid_pixels(color, self.width, self.height);
        self.file
            .write_all_at(&pixels, (idx * self.frame_bytes) as u64)
            .map_err(|e| format!("write solid slot: {e}"))?;
        self.surface.attach(Some(&self.buffers[idx]), 0, 0);
        self.surface
            .damage(0, 0, self.width as i32, self.height as i32);
        let seq = self.next_frame;
        self.next_frame += 1;
        let _callback = self.surface.frame(&self.qh, seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.in_use[idx] = Some(seq);
        self.submitted_frames = self.submitted_frames.saturating_add(1);
        Ok((seq, idx))
    }
}

// ---------------------------------------------------------------------------
// Multi-buffer pipelined Wayland client fixture (never reconnects).
// ---------------------------------------------------------------------------

/// A real Wayland SHM client with `buffers` shared-memory buffers backed by one
/// memfd/pool. A buffer is only overwritten after its `wl_buffer.release`
/// event; each commit requests one frame callback. The client never reconnects.
pub struct PipelinedClient {
    conn: Connection,
    event_queue: EventQueue<ClientState>,
    state: ClientState,
    qh: QueueHandle<ClientState>,
    _shm: wl_shm::WlShm,
    _wm_base: xdg_wm_base::XdgWmBase,
    file: File,
    surface: wl_surface::WlSurface,
    _xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    buffers: Vec<wl_buffer::WlBuffer>,
    _pool: wl_shm_pool::WlShmPool,
    frame_bytes: usize,
    next_frame: u64,
    in_use: Vec<Option<u64>>,
    committed_at: BTreeMap<u64, Instant>,
    latencies_ns: Vec<u64>,
    callback_counts: BTreeMap<u64, u64>,
    release_counts_by_buffer: Vec<u64>,
    release_total: u64,
    submitted_frames: u64,
    processed_callbacks: usize,
    processed_releases: usize,
}

impl PipelinedClient {
    pub fn connect(socket_path: &Path, buffers: usize) -> Result<Self, String> {
        if buffers == 0 {
            return Err("pipelined client requires at least one buffer".to_string());
        }
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, mut event_queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let mut state = ClientState::default();

        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_wm_base: {e:?}"))?;

        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-pipelined".to_string());
        toplevel.set_app_id("pikes.pipelined".to_string());
        surface.commit();
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;

        pump_until(
            &conn,
            &mut event_queue,
            &mut state,
            |s| s.configure_count > 0,
            Duration::from_secs(5),
            "initial pipelined configure",
        )?;

        let frame_bytes = (FIXTURE_WIDTH * FIXTURE_HEIGHT * 4) as usize;
        let size = frame_bytes
            .checked_mul(buffers)
            .ok_or_else(|| "pipelined pool size overflow".to_string())?;
        let fd = rustix::fs::memfd_create(
            "pikes-pipelined-shm",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd: {e}"))?;
        rustix::fs::ftruncate(&fd, size as u64).map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let mut wl_buffers = Vec::with_capacity(buffers);
        for i in 0..buffers {
            let buffer = pool.create_buffer(
                (i * frame_bytes) as i32,
                FIXTURE_WIDTH as i32,
                FIXTURE_HEIGHT as i32,
                FIXTURE_STRIDE as i32,
                wl_shm::Format::Xrgb8888,
                &qh,
                i,
            );
            wl_buffers.push(buffer);
        }

        Ok(Self {
            conn,
            event_queue,
            state,
            qh,
            _shm: shm,
            _wm_base: wm_base,
            file,
            surface,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
            buffers: wl_buffers,
            _pool: pool,
            frame_bytes,
            next_frame: 0,
            in_use: vec![None; buffers],
            committed_at: BTreeMap::new(),
            latencies_ns: Vec::new(),
            callback_counts: BTreeMap::new(),
            release_counts_by_buffer: vec![0; buffers],
            release_total: 0,
            submitted_frames: 0,
            processed_callbacks: 0,
            processed_releases: 0,
        })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn buffer_count(&self) -> usize {
        self.buffers.len()
    }

    pub fn has_free_buffer(&self) -> bool {
        self.in_use.iter().any(|s| s.is_none())
    }

    pub fn has_in_use_buffers(&self) -> bool {
        self.in_use.iter().any(|s| s.is_some())
    }

    pub fn pending_callbacks(&self) -> usize {
        self.committed_at.len()
    }

    pub fn submitted_frames(&self) -> u64 {
        self.submitted_frames
    }

    pub fn release_total(&self) -> u64 {
        self.release_total
    }

    pub fn callback_count(&self, seq: u64) -> u64 {
        self.callback_counts.get(&seq).copied().unwrap_or(0)
    }

    pub fn all_callbacks_once(&self) -> bool {
        self.callback_counts.len() as u64 == self.submitted_frames
            && self.callback_counts.values().all(|&c| c == 1)
    }

    pub fn callback_counts_all_one(&self) -> bool {
        self.callback_counts.values().all(|&c| c == 1)
    }

    pub fn releases_complete(&self) -> bool {
        self.release_total == self.submitted_frames && !self.has_in_use_buffers()
    }

    pub fn latencies_ns(&self) -> &[u64] {
        &self.latencies_ns
    }

    pub fn absorb_events(&mut self) -> Result<(), String> {
        while self.processed_releases < self.state.released_buffers.len() {
            let idx = self.state.released_buffers[self.processed_releases];
            self.processed_releases += 1;
            if idx >= self.in_use.len() {
                return Err(format!("release for out-of-range buffer {idx}"));
            }
            if self.in_use[idx].is_none() {
                return Err(format!("release for idle buffer {idx}"));
            }
            self.in_use[idx] = None;
            self.release_counts_by_buffer[idx] =
                self.release_counts_by_buffer[idx].saturating_add(1);
            self.release_total = self.release_total.saturating_add(1);
        }
        while self.processed_callbacks < self.state.callbacks_done.len() {
            let seq = self.state.callbacks_done[self.processed_callbacks];
            self.processed_callbacks += 1;
            let count = self.callback_counts.entry(seq).or_insert(0);
            *count = (*count).saturating_add(1);
            if *count == 1 {
                if let Some(t) = self.committed_at.remove(&seq) {
                    self.latencies_ns.push(t.elapsed().as_nanos() as u64);
                } else {
                    return Err(format!("callback for unknown seq {seq}"));
                }
            }
        }
        Ok(())
    }

    pub fn dispatch_pending_and_absorb(&mut self) -> Result<(), String> {
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        self.absorb_events()
    }

    /// Read available events (nonblocking) and dispatch them.
    pub fn read_now(&mut self) -> Result<(), String> {
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        if let Some(guard) = self.event_queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(format!("read: {e:?}")),
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        self.absorb_events()
    }

    /// Write `frame` into a released buffer and commit it, requesting a frame
    /// callback. The buffer remains reserved until its release event arrives.
    pub fn submit(&mut self, frame: u32) -> Result<(u64, usize), String> {
        self.absorb_events()?;
        let idx = self
            .in_use
            .iter()
            .position(|s| s.is_none())
            .ok_or_else(|| "no released buffer available".to_string())?;
        self.write_pattern(idx, frame)?;
        self.surface.attach(Some(&self.buffers[idx]), 0, 0);
        self.surface
            .damage(0, 0, FIXTURE_WIDTH as i32, FIXTURE_HEIGHT as i32);
        let seq = self.next_frame;
        self.next_frame += 1;
        let _callback = self.surface.frame(&self.qh, seq);
        let commit_at = Instant::now();
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.committed_at.insert(seq, commit_at);
        self.in_use[idx] = Some(seq);
        self.submitted_frames = self.submitted_frames.saturating_add(1);
        Ok((seq, idx))
    }

    fn write_pattern(&self, idx: usize, frame: u32) -> Result<(), String> {
        let pixels = fixture_pixels(frame, FIXTURE_WIDTH, FIXTURE_HEIGHT);
        self.file
            .write_all_at(&pixels, (idx * self.frame_bytes) as u64)
            .map_err(|e| format!("write frame: {e}"))
    }
}

// ---------------------------------------------------------------------------
// Multi-window WM benchmark client: real SHM xdg_toplevel with configurable
// source geometry, multiple buffers and per-color solid frames. A buffer is
// only overwritten after its wl_buffer.release event; each commit requests one
// frame callback and records commit-to-callback latency. Never reconnects.
// ---------------------------------------------------------------------------

pub struct WmPipelinedClient {
    conn: Connection,
    event_queue: EventQueue<ClientState>,
    state: ClientState,
    qh: QueueHandle<ClientState>,
    _shm: wl_shm::WlShm,
    _wm_base: xdg_wm_base::XdgWmBase,
    file: File,
    surface: wl_surface::WlSurface,
    _xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    buffers: Vec<wl_buffer::WlBuffer>,
    _pool: wl_shm_pool::WlShmPool,
    width: u32,
    height: u32,
    frame_bytes: usize,
    next_frame: u64,
    in_use: Vec<Option<u64>>,
    committed_at: BTreeMap<u64, Instant>,
    latencies_ns: Vec<u64>,
    callback_counts: BTreeMap<u64, u64>,
    release_total: u64,
    submitted_frames: u64,
    processed_callbacks: usize,
    processed_releases: usize,
}

impl WmPipelinedClient {
    pub fn connect(
        socket_path: &Path,
        width: u32,
        height: u32,
        buffers: usize,
    ) -> Result<Self, String> {
        if buffers == 0 || width == 0 || height == 0 {
            return Err("invalid wm pipelined geometry/buffers".to_string());
        }
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, mut event_queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let mut state = ClientState::default();

        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_wm_base: {e:?}"))?;

        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-wm-pipelined".to_string());
        toplevel.set_app_id("pikes.wm.pipelined".to_string());
        surface.commit();
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;

        pump_until(
            &conn,
            &mut event_queue,
            &mut state,
            |s| s.configure_count > 0,
            Duration::from_secs(5),
            "initial wm pipelined configure",
        )?;

        let frame_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "wm pipelined frame size overflow".to_string())?;
        let size = frame_bytes
            .checked_mul(buffers)
            .ok_or_else(|| "wm pipelined pool size overflow".to_string())?;
        let fd = rustix::fs::memfd_create(
            "pikes-wm-pipelined-shm",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd: {e}"))?;
        rustix::fs::ftruncate(&fd, size as u64).map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let mut wl_buffers = Vec::with_capacity(buffers);
        for i in 0..buffers {
            let buffer = pool.create_buffer(
                (i * frame_bytes) as i32,
                width as i32,
                height as i32,
                (width * 4) as i32,
                wl_shm::Format::Xrgb8888,
                &qh,
                i,
            );
            wl_buffers.push(buffer);
        }

        Ok(Self {
            conn,
            event_queue,
            state,
            qh,
            _shm: shm,
            _wm_base: wm_base,
            file,
            surface,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
            buffers: wl_buffers,
            _pool: pool,
            width,
            height,
            frame_bytes,
            next_frame: 0,
            in_use: vec![None; buffers],
            committed_at: BTreeMap::new(),
            latencies_ns: Vec::new(),
            callback_counts: BTreeMap::new(),
            release_total: 0,
            submitted_frames: 0,
            processed_callbacks: 0,
            processed_releases: 0,
        })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn surface_id(&self) -> u32 {
        self.surface.id().protocol_id()
    }

    pub fn configured_size(&self) -> Option<(i32, i32)> {
        self.state
            .toplevel_configures
            .last()
            .map(|configure| (configure.width, configure.height))
    }

    pub fn configure_count(&self) -> usize {
        self.state.toplevel_configures.len()
    }

    pub fn has_free_buffer(&self) -> bool {
        self.in_use.iter().any(|slot| slot.is_none())
    }

    pub fn has_in_use_buffers(&self) -> bool {
        self.in_use.iter().any(|slot| slot.is_some())
    }

    pub fn pending_callbacks(&self) -> usize {
        self.committed_at.len()
    }

    pub fn submitted_frames(&self) -> u64 {
        self.submitted_frames
    }

    pub fn release_total(&self) -> u64 {
        self.release_total
    }

    pub fn latencies_ns(&self) -> &[u64] {
        &self.latencies_ns
    }

    pub fn all_callbacks_once(&self) -> bool {
        self.callback_counts.len() as u64 == self.submitted_frames
            && self.callback_counts.values().all(|&count| count == 1)
    }

    pub fn callback_counts_all_one(&self) -> bool {
        self.callback_counts.values().all(|&count| count == 1)
    }

    pub fn releases_complete(&self) -> bool {
        self.release_total == self.submitted_frames && !self.has_in_use_buffers()
    }

    pub fn absorb_events(&mut self) -> Result<(), String> {
        while self.processed_releases < self.state.released_buffers.len() {
            let idx = self.state.released_buffers[self.processed_releases];
            self.processed_releases += 1;
            if idx >= self.in_use.len() {
                return Err(format!("release for out-of-range buffer {idx}"));
            }
            if self.in_use[idx].is_none() {
                return Err(format!("release for idle buffer {idx}"));
            }
            self.in_use[idx] = None;
            self.release_total = self.release_total.saturating_add(1);
        }
        while self.processed_callbacks < self.state.callbacks_done.len() {
            let seq = self.state.callbacks_done[self.processed_callbacks];
            self.processed_callbacks += 1;
            let count = self.callback_counts.entry(seq).or_insert(0);
            *count = (*count).saturating_add(1);
            if *count == 1 {
                if let Some(t) = self.committed_at.remove(&seq) {
                    self.latencies_ns.push(t.elapsed().as_nanos() as u64);
                } else {
                    return Err(format!("callback for unknown seq {seq}"));
                }
            }
        }
        Ok(())
    }

    pub fn dispatch_pending_and_absorb(&mut self) -> Result<(), String> {
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        self.absorb_events()
    }

    /// Read available events (nonblocking) and dispatch them.
    pub fn read_now(&mut self) -> Result<(), String> {
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        if let Some(guard) = self.event_queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(format!("read: {e:?}")),
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        self.absorb_events()
    }

    /// Overwrite all released SHM buffers without committing (tests that the
    /// compositor retained its own committed snapshot contents).
    pub fn overwrite_backing_without_commit(&self, color: [u8; 4]) -> Result<(), String> {
        let pixels = solid_pixels(color, self.width, self.height);
        for i in 0..self.buffers.len() {
            self.file
                .write_all_at(&pixels, (i * self.frame_bytes) as u64)
                .map_err(|e| format!("overwrite backing slot {i}: {e}"))?;
        }
        Ok(())
    }

    /// Write one solid-color frame into a released buffer and commit it,
    /// requesting a frame callback. The buffer remains reserved until its
    /// release event arrives.
    pub fn submit_color(&mut self, color: [u8; 4]) -> Result<(u64, usize), String> {
        self.absorb_events()?;
        let idx = self
            .in_use
            .iter()
            .position(|slot| slot.is_none())
            .ok_or_else(|| "no released wm buffer available".to_string())?;
        let pixels = solid_pixels(color, self.width, self.height);
        self.file
            .write_all_at(&pixels, (idx * self.frame_bytes) as u64)
            .map_err(|e| format!("write solid slot: {e}"))?;
        self.surface.attach(Some(&self.buffers[idx]), 0, 0);
        self.surface
            .damage(0, 0, self.width as i32, self.height as i32);
        let seq = self.next_frame;
        self.next_frame += 1;
        let _callback = self.surface.frame(&self.qh, seq);
        let commit_at = Instant::now();
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.committed_at.insert(seq, commit_at);
        self.in_use[idx] = Some(seq);
        self.submitted_frames = self.submitted_frames.saturating_add(1);
        Ok((seq, idx))
    }
}

fn client_sync(
    conn: &Connection,
    qh: &QueueHandle<ClientState>,
    event_queue: &mut EventQueue<ClientState>,
    state: &mut ClientState,
    timeout: Duration,
) -> Result<(), String> {
    let seq = u64::MAX - state.activation_syncs;
    state.activation_syncs = state.activation_syncs.saturating_add(1);
    let _callback = conn.display().sync(qh, seq);
    conn.flush().map_err(|e| format!("flush: {e:?}"))?;
    pump_until(
        conn,
        event_queue,
        state,
        |s| s.callbacks_done.contains(&seq),
        timeout,
        "wl_display sync",
    )
}

fn pump_until<F: FnMut(&ClientState) -> bool>(
    _conn: &Connection,
    event_queue: &mut EventQueue<ClientState>,
    state: &mut ClientState,
    mut pred: F,
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        event_queue
            .dispatch_pending(state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        if pred(state) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for {what}; configured={} released={} callbacks={:?}",
                state.configured, state.released, state.callbacks_done
            ));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        let ms = remaining.as_millis().min(10) as i64;
        let ts = Timespec {
            tv_sec: 0,
            tv_nsec: ms.max(1) * 1_000_000,
        };
        let Some(guard) = event_queue.prepare_read() else {
            continue;
        };
        let fd = guard.connection_fd();
        let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
        let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
        if ready {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(format!("read: {e:?}")),
            }
        } else {
            drop(guard);
        }
    }
}

/// Kill the worker at its currently armed fault point and wait for the marker.
pub fn wait_kill_worker_at_fault(session: &SessionProc, timeout: Duration) -> PathBuf {
    let marker = session.wait_fault_marker(timeout);
    session.kill_worker(Signal::KILL);
    marker
}

pub fn signal_exists(session: &SessionProc) -> bool {
    session.worker_pid() > 0
}
