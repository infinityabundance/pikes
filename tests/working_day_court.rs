//! Bounded scripted Omarchy working-day acceptance court (ignored; run via
//! `./lab/run working-day-court`).
//!
//! Exercises a normal working-day slice inside the pinned offline lab image
//! against the production Pikes software-headless authority, and records an
//! honest artifact with PASS / SKIP(reason) / BLOCKED(reason) lines and
//! independent oracles (real application logs, PTY byte proof, authority
//! layout/focus truth, exact output pixels, real pinned Quickshell shell and
//! external compatibility adapters).
//!
//! Scope: software-headless 320x240, synthetic trusted input source, pinned
//! sparse Omarchy v4.6.3 fixture at /usr/share/omarchy, Quickshell 0.3.2,
//! foot 1.29.0, GTK3, Qt6, wayland/wl-clipboard and Lua 5.5.1. This is NOT
//! physical GPU/DRM/seat/login or full stock Omarchy certification; absent
//! capabilities are reported as bounded SKIP/BLOCKED lines.

#![allow(dead_code)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, File};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::capture::{
    array_field, assert_capture_error, bool_field, capture_raw, capture_request_json, parse_ppm_p6,
    str_field, u64_field,
};
use common::{
    dim_color, expected_empty_output, parse_layer_layout, parse_usable_area, parse_wm_layout,
    wait_until, FixtureClient, LayerLayoutEntry, LockFixtureClient, SessionProc, WmLayoutEntry,
};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InspectTarget, JsonValue,
};
use pikes::core::theme::{parse_omarchy_colors, rgb_to_xrgb_bytes, xrgb_bytes_to_hex};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::output::OutputHeader;
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(10);
const APP_T: Duration = Duration::from_secs(20);
const LOG_T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(20);

const OMARCHY_PATH: &str = "/usr/share/omarchy";
const PINNED_CONFIG: &str = "/usr/share/omarchy/config/hypr";
const PINNED_TERM_LIST: &str =
    "/usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list";
const THEME_PATH: &str = "/usr/share/omarchy/themes/tokyo-night/colors.toml";
const REAL_SHELL_PATH: &str = "/usr/share/omarchy/shell";
const REAL_SHELL_QML: &str = "/usr/share/omarchy/shell/shell.qml";

const GTK_APP_ID: &str = "pikes-gtk-fixture";
const GTK_MULTILINE_APP_ID: &str = "pikes-gtk-multiline";
const QT_APP_ID: &str = "pikes-qt-fixture";
const GTK_APP_SRC: &str = include_str!("fixtures/gtk_app.c");
const GTK_MULTILINE_SRC: &str = include_str!("fixtures/gtk_multiline.c");
const QT_APP_SRC: &str = include_str!("fixtures/qt_app.cpp");
const TERMINAL_KEYS_SRC: &str = include_str!("fixtures/terminal_keys.c");

const BTN_LEFT: u32 = 272;
const BTN_RIGHT: u32 = 273;
const MOD_SHIFT: u32 = 1;
const MOD_CTRL: u32 = 4;
const MOD_ALT: u32 = 8;
const MOD_NUMLOCK: u32 = 16;
const MOD_SUPER: u32 = 64;
const MOD_SUPER_SHIFT: u32 = MOD_SUPER | MOD_SHIFT;
const MOD_SUPER_CTRL: u32 = MOD_SUPER | MOD_CTRL;
const MOD_SUPER_ALT: u32 = MOD_SUPER | MOD_ALT;
const MOD_SUPER_ALT_SHIFT: u32 = MOD_SUPER | MOD_ALT | MOD_SHIFT;
const MOD_ALTGR: u32 = 128;

const KEY_ESC: u32 = 1;
const KEY_ESCAPE: u32 = 1;
const KEY_1: u32 = 2;
const KEY_2: u32 = 3;
const KEY_FR_2: u32 = 3;
const KEY_FR_0: u32 = 11;
const KEY_MINUS: u32 = 12;
const KEY_EQUAL: u32 = 13;
const KEY_DE_SS: u32 = 12;
const KEY_BACKSPACE: u32 = 14;
const KEY_TAB: u32 = 15;
const KEY_Q: u32 = 16;
const KEY_W: u32 = 17;
const KEY_E: u32 = 18;
const KEY_R: u32 = 19;
const KEY_T: u32 = 20;
const KEY_Y: u32 = 21;
const KEY_I: u32 = 23;
const KEY_O: u32 = 24;
const KEY_P: u32 = 25;
const KEY_DE_U_UMLAUT: u32 = 26;
const KEY_RETURN: u32 = 28;
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTMETA: u32 = 125;
const KEY_A: u32 = 30;
const KEY_S: u32 = 31;
const KEY_D: u32 = 32;
const KEY_F: u32 = 33;
const KEY_G: u32 = 34;
const KEY_H: u32 = 35;
const KEY_J: u32 = 36;
const KEY_K: u32 = 37;
const KEY_L: u32 = 38;
const KEY_DE_O_UMLAUT: u32 = 39;
const KEY_DE_A_UMLAUT: u32 = 40;
const KEY_CODE49: u32 = 41;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_Z: u32 = 44;
const KEY_X: u32 = 45;
const KEY_C: u32 = 46;
const KEY_V: u32 = 47;
const KEY_B: u32 = 48;
const KEY_KPMULTIPLY: u32 = 55;
const KEY_SPACE: u32 = 57;
const KEY_F1: u32 = 59;
const KEY_F5: u32 = 63;
const KEY_NUMLOCK: u32 = 69;
const KEY_KP7: u32 = 71;
const KEY_KP8: u32 = 72;
const KEY_KP9: u32 = 73;
const KEY_KPSUBTRACT: u32 = 74;
const KEY_KP4: u32 = 75;
const KEY_KP5: u32 = 76;
const KEY_KP6: u32 = 77;
const KEY_KPADD: u32 = 78;
const KEY_KP1: u32 = 79;
const KEY_KP2: u32 = 80;
const KEY_KP3: u32 = 81;
const KEY_KP0: u32 = 82;
const KEY_KPDECIMAL: u32 = 83;
const KEY_F12: u32 = 88;
const KEY_KPDIVIDE: u32 = 98;
const KEY_RIGHTALT: u32 = 100;
const KEY_HOME: u32 = 102;
const KEY_UP: u32 = 103;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
const KEY_END: u32 = 107;
const KEY_DOWN: u32 = 108;
const KEY_DELETE: u32 = 111;

const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

const HYPR_SIGNATURE: &str = "pikes-working-day";
const HYPR_STATUS_JSON: &str = "{\"configProvider\":\"lua\",\"backend\":\"error\"}";

const REAL_SHELL_BAR_ROWS: usize = 26;
const REAL_SHELL_BAR_NAME_LEN: usize = 11; // "omarchy-bar"
const REAL_SHELL_BOTTOM_NAME_LEN: usize = 16;
const REAL_SHELL_BACKGROUND_NAME_LEN: usize = 18;
const REAL_SHELL_PANEL_NAME_LEN: usize = 21;
const REAL_SHELL_MENU_NAME_LEN: usize = 12; // "omarchy-menu"
const REAL_SHELL_DOCK_NAME_LEN: usize = 12; // "omarchy-dock"
const REAL_SHELL_ANCHOR_TOP_SIDES: u32 = 1 | 4 | 8;
const REAL_SHELL_ANCHOR_ALL: u32 = 1 | 2 | 4 | 8;
const REAL_SHELL_ANCHOR_PANEL: u32 = 1 | 2 | 8;
const REAL_SHELL_BAR_HEIGHT: u32 = 26;
const REAL_SHELL_BAR_ZONE: i32 = 26;
const REAL_SHELL_BOTTOM_HEIGHT: u32 = 39;
// The pinned Omarchy Lua config sets general.gaps_out = 10; the shell halves
// it to a 5 px notification-panel edge margin (394 + 5 = 399, x = 320 - 399).
const REAL_SHELL_PANEL_REQ_W: u32 = 399;
const REAL_SHELL_PANEL_X: i32 = -79;
const REAL_SHELL_USABLE_AREA: (i32, i32, u32, u32) = (0, 26, 320, 214);
const REAL_SHELL_GLOBAL_SHORTCUT_COUNT: usize = 46;
const REAL_SHELL_MIN_BAR_PIXELS: usize = 64;
const REAL_SHELL_MIN_NON_BG_PIXELS: usize = 64;
const REAL_SHELL_MENU_MIN_EXTRA_PIXELS: usize = 1024;

static NEXT_QS_IPC: AtomicU64 = AtomicU64::new(0);

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn bounded(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= 1200 {
        return trimmed.to_string();
    }
    let start = trimmed.len() - 1200;
    let start = (start..trimmed.len())
        .find(|&i| trimmed.is_char_boundary(i))
        .unwrap_or(trimmed.len());
    format!("…{}", &trimmed[start..])
}

fn sh_quote(path: &Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn escaped_log(text: &str) -> String {
    let mut out = Vec::new();
    for &byte in text.as_bytes() {
        match byte {
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\\' => out.extend_from_slice(b"\\\\"),
            0x00..=0x1f | 0x7f => out.extend_from_slice(format!("\\x{byte:02x}").as_bytes()),
            other => out.push(other),
        }
    }
    String::from_utf8(out).expect("utf8 escaped log")
}

fn write_text_artifact(summary: &str) {
    for line in summary.lines() {
        println!("working-day-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join("working-day-court-summary.txt");
        fs::write(&path, summary).expect("write working day court artifact");
        println!("working-day-court artifact: {}", path.display());
    }
}

fn foot_version() -> String {
    let output = Command::new("foot")
        .arg("--version")
        .output()
        .expect("run foot --version");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.lines()
        .find_map(|line| line.split_once("foot version:"))
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap_or("unknown")
        .to_string()
}

fn pkg_version(package: &str) -> String {
    let output = Command::new("pkg-config")
        .arg("--modversion")
        .arg(package)
        .output()
        .unwrap_or_else(|e| panic!("run pkg-config --modversion {package}: {e}"));
    assert!(
        output.status.success(),
        "pkg-config --modversion {package} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("+")
}

fn pkg_args(package: &str, mode: &str) -> Vec<String> {
    let mut args = vec![mode.to_string()];
    args.extend(package.split_whitespace().map(str::to_string));
    let output = Command::new("pkg-config")
        .args(&args)
        .output()
        .unwrap_or_else(|e| panic!("run pkg-config {mode} {package}: {e}"));
    assert!(
        output.status.success(),
        "pkg-config {mode} {package} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

fn compiler(name: &str) -> String {
    let sbin = format!("/usr/sbin/{name}");
    if Path::new(&sbin).exists() {
        sbin
    } else {
        name.to_string()
    }
}

fn compile_fixture(
    dir: &Path,
    source_name: &str,
    source: &str,
    binary_name: &str,
    compiler_name: &str,
    package: Option<&str>,
    extra_flags: &[&str],
) -> PathBuf {
    fs::create_dir_all(dir).expect("create fixture build dir");
    let source_path = dir.join(source_name);
    fs::write(&source_path, source).expect("write fixture source");
    let binary_path = dir.join(binary_name);
    let mut args = vec![
        "-O2".to_string(),
        "-Wall".to_string(),
        "-Wextra".to_string(),
    ];
    args.extend(extra_flags.iter().map(|flag| flag.to_string()));
    args.push("-o".to_string());
    args.push(binary_path.to_string_lossy().into_owned());
    args.push(source_path.to_string_lossy().into_owned());
    if let Some(package) = package {
        args.extend(pkg_args(package, "--cflags"));
        args.extend(pkg_args(package, "--libs"));
    }
    let output = Command::new(compiler(compiler_name))
        .args(&args)
        .env("TMPDIR", dir)
        .output()
        .unwrap_or_else(|e| panic!("spawn {compiler_name}: {e}"));
    assert!(
        output.status.success(),
        "{compiler_name} fixture compile failed for {package:?}:\nargs={args:?}\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mode = fs::metadata(&binary_path)
        .expect("fixture binary metadata")
        .permissions()
        .mode();
    assert!(
        mode & 0o111 != 0,
        "fixture binary not executable: mode={mode:o}"
    );
    binary_path
}

fn compile_keymap(layout: &str) -> Vec<u8> {
    let output = Command::new("xkbcli")
        .args(["compile-keymap", "--no-pretty", "--layout", layout])
        .output()
        .expect("run xkbcli compile-keymap");
    assert!(
        output.status.success(),
        "xkbcli compile-keymap {layout} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut text = output.stdout;
    while text.last() == Some(&0) {
        text.pop();
    }
    assert!(
        text.len() > 1000,
        "compiled {layout} keymap unexpectedly small: {} bytes",
        text.len()
    );
    text
}

fn expected_descriptor(text: &[u8]) -> Vec<u8> {
    let mut bytes = text.to_vec();
    bytes.push(0);
    bytes
}

fn lua_version_string() -> String {
    let output = Command::new("lua")
        .arg("-v")
        .output()
        .expect("run lua -v (pinned lab image must include Lua 5.5.1)");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.lines()
        .find(|line| line.contains("Lua"))
        .unwrap_or("Lua version: unknown")
        .trim()
        .to_string()
}

fn quickshell_version_string() -> String {
    let output = Command::new("quickshell")
        .arg("--version")
        .output()
        .expect("run quickshell --version (pinned lab image must include quickshell)");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.lines()
        .find(|line| line.contains("Quickshell"))
        .unwrap_or("Quickshell version: unknown")
        .trim()
        .to_string()
}

// ---------------------------------------------------------------------------
// Trusted input-source broker (test process is the authority-trusted source).
// ---------------------------------------------------------------------------

struct InputBroker {
    stream: UnixStream,
}

impl InputBroker {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.input_socket_path()).expect("connect input.sock");
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        Self { stream }
    }

    fn send(&mut self, line: &str) {
        self.stream
            .write_all(line.as_bytes())
            .and_then(|_| self.stream.write_all(b"\n"))
            .and_then(|_| self.stream.flush())
            .unwrap_or_else(|e| panic!("send input source line {line:?}: {e}"));
    }

    fn hello(&mut self, name: &str) {
        self.send(&format!("hello caps=keyboard,pointer name={name}"));
    }

    fn modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        self.send(&format!("modifiers {depressed} {latched} {locked} {group}"));
    }

    fn key(&mut self, code: u32, pressed: bool) {
        self.send(&format!(
            "key {code} {}",
            if pressed { "pressed" } else { "released" }
        ));
    }

    fn tap(&mut self, code: u32) {
        self.key(code, true);
        self.key(code, false);
    }

    fn with_modifiers(&mut self, modkey: u32, mask: u32, taps: &[u32]) {
        self.key(modkey, true);
        self.modifiers(mask, 0, 0, 0);
        for code in taps {
            self.tap(*code);
        }
        self.key(modkey, false);
        self.modifiers(0, 0, 0, 0);
    }

    fn pointer_move(&mut self, x: i32, y: i32) {
        self.send(&format!("pointer-move {x} {y}"));
    }

    fn pointer_click(&mut self, x: i32, y: i32) {
        self.pointer_move(x, y);
        self.send(&format!("pointer-button {BTN_LEFT} pressed"));
        self.send(&format!("pointer-button {BTN_LEFT} released"));
    }

    fn pointer_button(&mut self, button: u32, pressed: bool) {
        self.send(&format!(
            "pointer-button {button} {}",
            if pressed { "pressed" } else { "released" }
        ));
    }

    fn keymap(&mut self, text: &[u8]) {
        let hex = hex_bytes(text).replace(' ', "");
        for (index, chunk) in hex.as_bytes().chunks(1800).enumerate() {
            let chunk = std::str::from_utf8(chunk).expect("hex ascii");
            self.send(&format!("keymap {} {} {chunk}", text.len(), index * 900));
        }
    }
}

fn status_u64(status: &BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| {
            panic!(
                "missing numeric status {key}: {}",
                bounded(&format!("{status:?}"))
            )
        })
}

fn wait_source_connected(sess: &SessionProc) {
    sess.wait_status(
        |s| s.get("input_source_connected").is_some_and(|v| v == "1"),
        T,
        "input source connected",
    );
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    )
}

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn find_window(sess: &SessionProc, app_id: &str) -> Option<JsonValue> {
    let workspace = inspect_workspace(sess);
    array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .cloned()
}

fn wait_window(sess: &SessionProc, app_id: &str, timeout: Duration) -> JsonValue {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(entry) = find_window(sess, app_id) {
            return entry;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for window {app_id}: {:?}",
                inspect_workspace(sess)
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn window_by_app<'a>(workspace: &'a JsonValue, app_id: &str) -> &'a JsonValue {
    array_field(workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"))
}

fn window_by_key<'a>(workspace: &'a JsonValue, key: &str) -> &'a JsonValue {
    array_field(workspace, "windows")
        .iter()
        .find(|window| window.field("key").and_then(JsonValue::as_str) == Some(key))
        .unwrap_or_else(|| panic!("window {key} missing from inspect workspace"))
}

fn session_and_layout(sess: &SessionProc) -> (String, u64) {
    let workspace = inspect_workspace(sess);
    (
        str_field(&workspace, "authority_session_id").to_string(),
        u64_field(&workspace, "layout_generation"),
    )
}

fn apply_action(
    sess: &SessionProc,
    action: ControlAction,
    layout_generation: u64,
    session_id: &str,
) -> JsonValue {
    let response = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: layout_generation,
        expected_session_id: session_id.to_string(),
    });
    assert!(
        bool_field(&response, "ok"),
        "apply action failed: {response:?}"
    );
    response
}

fn focus_window_key(sess: &SessionProc, key: &str) -> String {
    let workspace = inspect_workspace(sess);
    let entry = window_by_key(&workspace, key);
    let window_id = u64_field(entry, "window_id");
    let entry_workspace = u64_field(entry, "workspace");
    let current_workspace = u64_field(&workspace, "workspace");
    let focus = workspace
        .field("focus")
        .and_then(JsonValue::as_str)
        .unwrap_or("-");
    let visible = bool_field(entry, "visible");
    if focus != key || entry_workspace != current_workspace || !visible {
        let session = str_field(&workspace, "authority_session_id").to_string();
        let layout = u64_field(&workspace, "layout_generation");
        apply_action(
            sess,
            ControlAction::FocusWindow { window_id },
            layout,
            &session,
        );
        wait_quiet(sess, "focus window key");
    }
    key.to_string()
}

fn focus_app(sess: &SessionProc, app_id: &str) -> String {
    let workspace = inspect_workspace(sess);
    let entry = array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .cloned()
        .unwrap_or_else(|| panic!("window {app_id} missing while focusing"));
    let window_id = u64_field(&entry, "window_id");
    let key = str_field(&entry, "key").to_string();
    let entry_workspace = u64_field(&entry, "workspace");
    let current_workspace = u64_field(&workspace, "workspace");
    let focus = workspace
        .field("focus")
        .and_then(JsonValue::as_str)
        .unwrap_or("-");
    let visible = bool_field(&entry, "visible");
    if focus != key || entry_workspace != current_workspace || !visible {
        let session = str_field(&workspace, "authority_session_id").to_string();
        let layout = u64_field(&workspace, "layout_generation");
        apply_action(
            sess,
            ControlAction::FocusWindow { window_id },
            layout,
            &session,
        );
        wait_quiet(sess, "focus app window");
    }
    key
}

fn move_window_to_workspace(sess: &SessionProc, app_id: &str, target: u64) {
    let entry = find_window(sess, app_id).unwrap_or_else(|| panic!("missing window {app_id}"));
    let window_id = u64_field(&entry, "window_id");
    let (session, layout) = session_and_layout(sess);
    apply_action(
        sess,
        ControlAction::MoveWindow {
            window_id,
            target_workspace: target,
            follow: false,
        },
        layout,
        &session,
    );
    wait_quiet(sess, "move window to workspace");
}

fn visible_window_origin(sess: &SessionProc, key: &str) -> (i32, i32) {
    let status = sess.status();
    let layout = parse_wm_layout(&status).expect("parse wm_layout");
    let entry = layout
        .iter()
        .find(|entry| entry.key() == key && entry.visible)
        .unwrap_or_else(|| panic!("visible window {key} missing from wm_layout"));
    (entry.x, entry.y)
}

fn click_entry(broker: &mut InputBroker, sess: &SessionProc, app_id: &str) -> String {
    let key = focus_app(sess, app_id);
    wait_quiet(sess, "focus app before click");
    let (x, y) = visible_window_origin(sess, &key);
    broker.pointer_click(x + 120, y + 36);
    sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|v| v == &key),
        T,
        "pointer focus app entry",
    );
    key
}

/// Assert D188 derived focus/remembered/visible truth across inspect, status
/// and omarchy-state (independent authority reporting oracle).
fn assert_focus_invariants(sess: &SessionProc, what: &str) -> JsonValue {
    let workspace = inspect_workspace(sess);
    let windows = array_field(&workspace, "windows");
    let focused: Vec<&JsonValue> = windows
        .iter()
        .filter(|window| bool_field(window, "focused"))
        .collect();
    assert!(
        focused.len() <= 1,
        "{what}: more than one focused window reported"
    );
    let top_focus = workspace.field("focus").and_then(JsonValue::as_str);
    match top_focus {
        Some(key) => {
            assert_eq!(
                focused.len(),
                1,
                "{what}: top-level focus {key} without focused window"
            );
            assert_eq!(str_field(focused[0], "key"), key, "{what}: focus key");
            assert!(
                bool_field(focused[0], "visible"),
                "{what}: focused window must be visible"
            );
            assert_eq!(
                u64_field(focused[0], "workspace"),
                u64_field(&workspace, "workspace"),
                "{what}: focused window must be on the displayed workspace"
            );
        }
        None => assert!(
            focused.is_empty(),
            "{what}: focused window without top-level focus"
        ),
    }
    for window in windows {
        if bool_field(window, "focused") {
            assert!(
                bool_field(window, "visible"),
                "{what}: hidden window reported focused"
            );
        }
    }
    for ws in array_field(&workspace, "workspaces") {
        let id = u64_field(ws, "id");
        let remembered: Vec<&JsonValue> = windows
            .iter()
            .filter(|w| u64_field(w, "workspace") == id && bool_field(w, "remembered_focus"))
            .collect();
        assert!(
            remembered.len() <= 1,
            "{what}: multiple remembered_focus windows on workspace {id}"
        );
        let label = ws.field("remembered_focus").and_then(JsonValue::as_str);
        assert_eq!(
            label,
            remembered.first().map(|w| str_field(w, "key")),
            "{what}: workspace {id} remembered_focus mismatch"
        );
    }
    let status = sess.status();
    let layout = parse_wm_layout(&status).expect("parse wm_layout");
    let layout_focused: Vec<_> = layout.iter().filter(|entry| entry.focused).collect();
    assert!(
        layout_focused.len() <= 1,
        "{what}: wm_layout reports multiple focused windows"
    );
    let layout_focus_key = layout_focused
        .first()
        .map(|entry| format!("{}:{}", entry.connection, entry.surface));
    assert_eq!(
        layout_focus_key.as_deref(),
        top_focus,
        "{what}: wm_layout focus disagrees with inspect workspace"
    );
    assert_eq!(
        layout.len(),
        windows.len(),
        "{what}: wm_layout/window count mismatch"
    );
    for entry in &layout {
        let key = format!("{}:{}", entry.connection, entry.surface);
        let window = window_by_key(&workspace, &key);
        assert_eq!(
            entry.visible,
            bool_field(window, "visible"),
            "{what}: wm_layout visible mismatch for {key}"
        );
        assert_eq!(
            entry.focused,
            bool_field(window, "focused"),
            "{what}: wm_layout focused mismatch for {key}"
        );
    }
    let omarchy = sess.ctl("omarchy-state");
    let mut om_focus = None;
    let mut om_focused = Vec::new();
    let mut om_windows = Vec::new();
    for line in omarchy.lines() {
        if let Some(rest) = line.strip_prefix("focus_key=") {
            om_focus = if rest == "-" {
                None
            } else {
                Some(rest.to_string())
            };
        }
        if let Some(rest) = line.strip_prefix("window=") {
            let fields: Vec<&str> = rest.split(',').collect();
            assert_eq!(fields.len(), 10, "omarchy window fields: {rest:?}");
            let key = fields[0].to_string();
            let focused_bit = fields[6] == "1";
            let visible_bit = fields[7] == "1";
            if focused_bit {
                om_focused.push(key.clone());
            }
            om_windows.push((key, focused_bit, visible_bit));
        }
    }
    assert!(
        om_focused.len() <= 1,
        "{what}: omarchy-state reports multiple focused windows"
    );
    assert_eq!(
        om_focus.as_deref(),
        top_focus,
        "{what}: omarchy-state focus_key disagrees"
    );
    assert_eq!(
        om_focused.len(),
        focused.len(),
        "{what}: omarchy focus count"
    );
    assert_eq!(
        om_windows.len(),
        windows.len(),
        "{what}: omarchy window count"
    );
    for (key, focused_bit, visible_bit) in om_windows {
        let window = window_by_key(&workspace, &key);
        assert_eq!(focused_bit, bool_field(window, "focused"), "{what}: {key}");
        assert_eq!(visible_bit, bool_field(window, "visible"), "{what}: {key}");
    }
    workspace
}

// ---------------------------------------------------------------------------
// Real GTK3 / Qt6 / foot fixtures.
// ---------------------------------------------------------------------------

enum AppKind {
    Gtk,
    Qt,
}

struct AppProc {
    child: Child,
    pid: u32,
    log_path: PathBuf,
    out_path: PathBuf,
    err_path: PathBuf,
    reaped: bool,
}

impl AppProc {
    fn alive(&mut self) -> bool {
        if self.reaped {
            return false;
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    fn assert_alive(&mut self, context: &str) {
        assert!(
            self.alive(),
            "process {} exited during {context}; log={:?} err={:?} out={:?}",
            self.pid,
            bounded(&self.log_text()),
            bounded(&self.err_text()),
            bounded(&self.out_text())
        );
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn out_text(&self) -> String {
        fs::read_to_string(&self.out_path).unwrap_or_default()
    }

    fn err_text(&self) -> String {
        fs::read_to_string(&self.err_path).unwrap_or_default()
    }

    fn terminate(&mut self) {
        terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
    }
}

impl Drop for AppProc {
    fn drop(&mut self) {
        if !self.reaped {
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn terminate_child_tree(child: &mut Child, pid: u32, reaped: &mut bool) {
    if *reaped {
        return;
    }
    let descendants = all_descendants(pid);
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
    }
    let _ = child.wait();
    *reaped = true;
    for dpid in &descendants {
        if proc_alive(*dpid) {
            if let Some(pid) = Pid::from_raw(*dpid as i32) {
                let _ = kill_process(pid, Signal::KILL);
            }
        }
    }
    for dpid in &descendants {
        let _ = wait_proc_gone(*dpid, STEP_BOUND);
    }
    let _ = wait_proc_gone(pid, STEP_BOUND);
}

fn spawn_app(sess: &SessionProc, binary: &Path, name: &str, kind: AppKind) -> AppProc {
    spawn_app_with_args(sess, binary, name, kind, &[])
}

fn spawn_app_with_args(
    sess: &SessionProc,
    binary: &Path,
    name: &str,
    kind: AppKind,
    extra_args: &[&str],
) -> AppProc {
    let runtime = &sess.runtime_dir;
    let home = runtime.join(format!("{name}-home"));
    let config = home.join("config");
    let cache = home.join("cache");
    let data = home.join("data");
    fs::create_dir_all(&config).expect("create app config dir");
    fs::create_dir_all(&cache).expect("create app cache dir");
    fs::create_dir_all(&data).expect("create app data dir");
    let log_path = runtime.join(format!("{name}.log"));
    let out_path = runtime.join(format!("{name}.out"));
    let err_path = runtime.join(format!("{name}.err"));
    let out_file = File::create(&out_path).expect("create app stdout");
    let err_file = File::create(&err_path).expect("create app stderr");
    let wayland_display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let mut cmd = Command::new(binary);
    cmd.arg("--log").arg(&log_path);
    for arg in extra_args {
        cmd.arg(arg);
    }
    cmd.env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", runtime)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_CACHE_HOME", &cache)
        .env("XDG_DATA_HOME", &data)
        .env("WAYLAND_DISPLAY", &wayland_display)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp")
        .env("XDG_SESSION_TYPE", "wayland")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    match kind {
        AppKind::Gtk => {
            cmd.env("GDK_BACKEND", "wayland")
                .env("GDK_GL", "disable")
                .env("GDK_SCALE", "1")
                .env("NO_AT_BRIDGE", "1");
        }
        AppKind::Qt => {
            cmd.env("QT_QPA_PLATFORM", "wayland")
                .env("QT_WAYLAND_DISABLE_WINDOWDECORATION", "1")
                .env("QT_QUICK_BACKEND", "software")
                .env("QT_OPENGL", "software")
                .env("QT_SCALE_FACTOR", "1")
                .env("QT_LOGGING_RULES", "*.debug=false");
        }
    }
    let child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn fixture {}: {e}", binary.display()));
    let pid = child.id();
    AppProc {
        child,
        pid,
        log_path,
        out_path,
        err_path,
        reaped: false,
    }
}

struct TermProc {
    child: Child,
    pid: u32,
    proof: PathBuf,
    log_path: PathBuf,
    reaped: bool,
}

impl TermProc {
    fn alive(&mut self) -> bool {
        if self.reaped {
            return false;
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    fn assert_alive(&mut self, context: &str) {
        assert!(
            self.alive(),
            "terminal process {} exited during {context}; log={:?}",
            self.pid,
            bounded(&fs::read_to_string(&self.log_path).unwrap_or_default())
        );
    }

    fn terminate(&mut self) {
        terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
    }
}

impl Drop for TermProc {
    fn drop(&mut self) {
        if !self.reaped {
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn spawn_terminal_keys(sess: &SessionProc, binary: &Path, name: &str) -> TermProc {
    spawn_terminal_keys_app(sess, binary, name, None)
}

fn spawn_terminal_keys_app(
    sess: &SessionProc,
    binary: &Path,
    name: &str,
    app_id: Option<&str>,
) -> TermProc {
    let runtime = &sess.runtime_dir;
    let term_dir = runtime.join(name);
    let home = term_dir.join("home");
    let config = home.join("config");
    let cache = home.join("cache");
    fs::create_dir_all(&config).expect("create terminal config dir");
    fs::create_dir_all(&cache).expect("create terminal cache dir");
    let proof = term_dir.join("proof.txt");
    let log_path = term_dir.join("foot.log");
    let out_path = term_dir.join("foot.out");
    let wayland_display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let out_file = File::create(&out_path).expect("create terminal stdout");
    let log_file = File::create(&log_path).expect("create terminal stderr");
    let mut cmd = Command::new("foot");
    if let Some(app_id) = app_id {
        cmd.arg("-a").arg(app_id);
    }
    cmd.arg("-o")
        .arg("font=DejaVu Sans Mono:size=8")
        .arg("-o")
        .arg("pad=0x0")
        .arg("-o")
        .arg("csd.preferred=none")
        .arg("-w")
        .arg("320x240")
        .arg("-D")
        .arg(runtime)
        .arg(binary)
        .arg("--log")
        .arg(&proof);
    cmd.env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", runtime)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_CACHE_HOME", &cache)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("WAYLAND_DISPLAY", &wayland_display)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(log_file));
    let child = cmd.spawn().expect("spawn unmodified foot terminal");
    let pid = child.id();
    TermProc {
        child,
        pid,
        proof,
        log_path,
        reaped: false,
    }
}

fn log_count(app: &AppProc, line: &str) -> usize {
    app.log_text()
        .lines()
        .filter(|entry| *entry == line)
        .count()
}

fn log_prefix_count(app: &AppProc, prefix: &str) -> usize {
    app.log_text()
        .lines()
        .filter(|entry| entry.starts_with(prefix))
        .count()
}

fn last_prefix_line(app: &AppProc, prefix: &str) -> Option<String> {
    app.log_text()
        .lines()
        .rev()
        .find(|entry| entry.starts_with(prefix))
        .map(str::to_string)
}

fn wait_last_prefix(
    app: &mut AppProc,
    prefix: &str,
    expected: &str,
    timeout: Duration,
    what: &str,
) {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(last) = last_prefix_line(app, prefix) {
            if last == expected {
                return;
            }
        }
        if !app.alive() {
            panic!(
                "app {} exited waiting for {what} ({expected:?}); log={:?} err={:?}",
                app.pid,
                bounded(&app.log_text()),
                bounded(&app.err_text())
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {what} ({expected:?}); last={:?} log={:?}",
                last_prefix_line(app, prefix),
                bounded(&app.log_text())
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_log_line(app: &mut AppProc, line: &str, timeout: Duration) -> usize {
    let deadline = Instant::now() + timeout;
    loop {
        let count = log_count(app, line);
        if count > 0 {
            return count;
        }
        if !app.alive() {
            panic!(
                "app {} exited waiting for log line {line:?}; log={:?} err={:?}",
                app.pid,
                bounded(&app.log_text()),
                bounded(&app.err_text())
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for log line {line:?}; log={:?}",
                bounded(&app.log_text())
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn terminal_rx_bytes(proof: &Path) -> Vec<u8> {
    let text = fs::read_to_string(proof).unwrap_or_default();
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("RX") else {
            continue;
        };
        for token in rest.split_whitespace() {
            if token.len() == 2 {
                if let Ok(byte) = u8::from_str_radix(token, 16) {
                    out.push(byte);
                }
            }
        }
    }
    out
}

fn wait_terminal_ready(term: &mut TermProc, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(&term.proof).unwrap_or_default();
        if text.lines().any(|line| line == "READY") {
            return;
        }
        term.assert_alive("terminal fixture ready");
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for terminal fixture READY; proof={:?}",
                bounded(&text)
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_terminal_bytes(term: &mut TermProc, expected: &[u8], what: &str) {
    let deadline = Instant::now() + LOG_T;
    loop {
        let bytes = terminal_rx_bytes(&term.proof);
        if bytes.len() >= expected.len() {
            assert_eq!(
                bytes,
                expected,
                "{what}: observed terminal bytes [{}] != expected [{}] proof={:?}",
                hex_bytes(&bytes),
                hex_bytes(expected),
                bounded(&fs::read_to_string(&term.proof).unwrap_or_default())
            );
            return;
        }
        term.assert_alive(what);
        if Instant::now() >= deadline {
            panic!(
                "{what}: timeout waiting for terminal bytes [{}], got [{}] proof={:?}",
                hex_bytes(expected),
                hex_bytes(&bytes),
                bounded(&fs::read_to_string(&term.proof).unwrap_or_default())
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_terminal_suffix(term: &mut TermProc, start: usize, expected: &[u8], what: &str) {
    let deadline = Instant::now() + LOG_T;
    loop {
        let bytes = terminal_rx_bytes(&term.proof);
        if bytes.len() >= start + expected.len() {
            assert_eq!(
                &bytes[start..start + expected.len()],
                expected,
                "{what}: observed terminal suffix [{}] != expected [{}] proof={:?}",
                hex_bytes(&bytes[start..]),
                hex_bytes(expected),
                bounded(&fs::read_to_string(&term.proof).unwrap_or_default())
            );
            return;
        }
        term.assert_alive(what);
        if Instant::now() >= deadline {
            panic!(
                "{what}: timeout waiting for terminal suffix [{}], got [{}] proof={:?}",
                hex_bytes(expected),
                hex_bytes(&bytes[start..]),
                bounded(&fs::read_to_string(&term.proof).unwrap_or_default())
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn install_keymap(
    broker: &mut InputBroker,
    sess: &SessionProc,
    text: &[u8],
    generation: u64,
    installs: u64,
    what: &str,
) -> BTreeMap<String, String> {
    broker.keymap(text);
    sess.wait_status(
        |s| {
            status_u64(s, "keymap_generation") == generation
                && status_u64(s, "keymap_installs") == installs
                && s.get("keymap_rejected").map(String::as_str) == Some("0")
        },
        T,
        what,
    )
}

fn wait_oracle_keymap(oracle: &mut FixtureClient, expected_count: usize, text: &[u8], what: &str) {
    oracle
        .wait_keymap_count(expected_count, T)
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(
        oracle.keymaps()[expected_count - 1].bytes,
        expected_descriptor(text),
        "{what}: oracle keymap bytes mismatch"
    );
}

fn clear_entry_with(
    broker: &mut InputBroker,
    app: &mut AppProc,
    prefix: &str,
    select_key: u32,
    what: &str,
) {
    broker.with_modifiers(KEY_LEFTCTRL, MOD_CTRL, &[select_key]);
    broker.tap(KEY_BACKSPACE);
    wait_last_prefix(app, prefix, prefix, LOG_T, what);
}

fn clear_entry(broker: &mut InputBroker, app: &mut AppProc, prefix: &str, what: &str) {
    clear_entry_with(broker, app, prefix, KEY_A, what);
}

fn run_pikes_input(sess: &SessionProc, args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args(args)
        .args([
            "--runtime-dir",
            sess.runtime_dir.to_str().expect("runtime dir"),
        ])
        .output()
        .expect("run pikes input CLI");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn cli_text_json(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    text: &str,
) -> (bool, String, String, JsonValue) {
    let window = window_id.to_string();
    let (ok, stdout, stderr) = run_pikes_input(
        sess,
        &[
            "input",
            "--window",
            &window,
            "--session",
            session,
            "--json",
            "text",
            text,
        ],
    );
    let value = validate_response_envelope(stdout.trim()).unwrap_or_else(|e| {
        panic!("non-canonical text response {stdout:?} stderr={stderr:?}: {e}")
    });
    (ok, stdout, stderr, value)
}

fn inject_text_ok(sess: &SessionProc, window_id: u64, session: &str, text: &str) -> JsonValue {
    let (ok, stdout, stderr, value) = cli_text_json(sess, window_id, session, text);
    assert!(ok, "CLI text failed: stdout={stdout} stderr={stderr}");
    assert!(bool_field(&value, "ok"), "text failed: {value:?}");
    assert_eq!(str_field(&value, "input_action"), "text");
    assert_eq!(str_field(&value, "status"), "dispatched");
    assert_eq!(str_field(&value, "delivery"), "dispatched");
    assert_eq!(str_field(&value, "acceptance"), "unconfirmed");
    assert_eq!(u64_field(&value, "text_chars"), text.chars().count() as u64);
    value
}

fn cli_text_locked(sess: &SessionProc, window_id: u64, session: &str, text: &str) {
    let (ok, stdout, stderr, value) = cli_text_json(sess, window_id, session, text);
    assert!(!ok, "locked text must fail: stdout={stdout}");
    assert!(stderr.is_empty(), "locked text stderr={stderr}");
    assert_eq!(str_field(&value, "error"), "locked");
}

fn wait_focus(sess: &SessionProc, expected_key: &str, what: &str) {
    sess.wait_status(
        |s| {
            s.get("keyboard_focus")
                .is_some_and(|value| value == expected_key)
        },
        T,
        what,
    );
}

fn wait_stable_pixels(
    sess: &SessionProc,
    min_epoch: u64,
    timeout: Duration,
    mut accept: impl FnMut(&[u8]) -> bool,
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + timeout;
    let mut last: Option<(OutputHeader, Vec<u8>)> = None;
    let mut stable_since = Instant::now();
    loop {
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        if quiet {
            if let Some((hdr, pixels)) = sess.read_output() {
                if hdr.epoch >= min_epoch && hdr.seq > 0 && accept(&pixels) {
                    if let Some((last_hdr, last_pixels)) = last.as_ref() {
                        if last_pixels == &pixels
                            && last_hdr.pid == hdr.pid
                            && last_hdr.epoch == hdr.epoch
                        {
                            if stable_since.elapsed() >= Duration::from_millis(80) {
                                return (*last_hdr, last_pixels.clone());
                            }
                        } else {
                            last = Some((hdr, pixels));
                            stable_since = Instant::now();
                        }
                    } else {
                        last = Some((hdr, pixels));
                        stable_since = Instant::now();
                    }
                } else {
                    last = None;
                }
            }
        } else {
            last = None;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for stable output {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

// ---------------------------------------------------------------------------
// External Lua adapter fixture + reload control.
// ---------------------------------------------------------------------------

fn write_executable(path: &Path, text: &str) {
    fs::write(path, text).expect("write executable fixture");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod fixture");
}

fn copy_tree(src: &Path, dst: &Path) -> usize {
    fs::create_dir_all(dst).expect("create fixture config dir");
    let mut count = 0usize;
    for entry in fs::read_dir(src).expect("read pinned config dir") {
        let entry = entry.expect("pinned config entry");
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            count += copy_tree(&path, &target);
        } else {
            fs::copy(&path, &target).expect("copy pinned config file");
            assert_eq!(
                fs::read(&path).expect("read pinned source"),
                fs::read(&target).expect("read copied config"),
                "copied config must be byte-identical to pinned source: {path:?}"
            );
            count += 1;
        }
    }
    count
}

struct LuaFixture {
    home: PathBuf,
    config: PathBuf,
    proof: PathBuf,
    shell: PathBuf,
    bin_dir: PathBuf,
    omarchy_path: PathBuf,
    stub_log: PathBuf,
}

fn setup_lua_fixture(sess: &SessionProc) -> LuaFixture {
    let base = sess.runtime_dir.join("working-lua-fixture");
    let home = base.join("home");
    let bin_dir = home.join("bin");
    for dir in [
        home.join(".config"),
        home.join(".local/state"),
        home.join(".local/share"),
        home.join(".cache"),
        bin_dir.clone(),
    ] {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .expect("create fixture dir");
    }
    let config_dir = home.join(".config/hypr");
    let copied = copy_tree(Path::new(PINNED_CONFIG), &config_dir);
    assert!(copied > 0, "pinned Omarchy config copy empty");
    fs::copy(PINNED_TERM_LIST, home.join(".config/xdg-terminals.list"))
        .expect("copy pinned terminal preference list");
    assert_eq!(
        fs::read(PINNED_TERM_LIST).expect("read pinned terminal list"),
        fs::read(home.join(".config/xdg-terminals.list")).expect("read copied terminal list")
    );
    write_executable(
        &bin_dir.join("uwsm-app"),
        "#!/bin/sh\n\
         while [ $# -gt 0 ]; do\n\
           case \"$1\" in\n\
             -p) shift 2 ;;\n\
             --) shift; break ;;\n\
             -*) shift ;;\n\
             *) break ;;\n\
           esac\n\
         done\n\
         exec \"$@\"\n",
    );
    let proof = base.join("proof.txt");
    let shell = home.join("fixture-shell");
    write_executable(
        &shell,
        &format!(
            "#!/bin/sh\n\
             printf 'READY\\n' >> {proof}\n\
             while IFS= read -r line; do\n\
               printf 'LINE:%s\\n' \"$line\" >> {proof}\n\
               printf 'MARKER:%s\\n' \"$line\"\n\
             done\n",
            proof = sh_quote(&proof)
        ),
    );
    let stubs = common::setup_omarchy_stubs(&base);
    common::configure_session_env(sess, &home, &bin_dir, &stubs.root, &shell);
    LuaFixture {
        home,
        config: config_dir.join("hyprland.lua"),
        proof,
        shell,
        bin_dir,
        omarchy_path: stubs.root,
        stub_log: stubs.record,
    }
}

fn wait_startup_stubs(fx: &LuaFixture) {
    wait_until(
        || {
            fs::read_to_string(&fx.stub_log)
                .map(|text| {
                    text.contains("CMD:omarchy-hook post-boot")
                        && text
                            .contains("CMD:systemctl --user start omarchy-browser-prewarm.service")
                        && text.contains("CMD:omarchy-launch-shell")
                })
                .unwrap_or(false)
        },
        T,
        "pinned autostart stub commands",
    )
    .expect("pinned autostart stub commands");
    let log = fs::read_to_string(&fx.stub_log).unwrap_or_default();
    for needle in [
        "CMD:dbus-update-activation-environment --systemd --all",
        "CMD:omarchy-launch-shell",
        "CMD:omarchy-provision-first-run",
        "CMD:omarchy-provision-next-boot",
        "CMD:sleep 2",
        "CMD:systemctl --user start omarchy-browser-prewarm.service",
        "CMD:omarchy-powerprofiles-init",
        "CMD:omarchy-hyprland-software-rendering",
        "CMD:omarchy-hyprland-monitor-watch",
        "CMD:omarchy-drive-automount",
        "CMD:omarchy-hook post-boot",
    ] {
        assert!(log.contains(needle), "missing startup stub {needle}: {log}");
    }
    assert_eq!(
        log.matches("CMD:omarchy-launch-shell").count(),
        1,
        "autostart must launch the shell stub once"
    );
}

struct LuaAdapterProc {
    child: Child,
    pid: u32,
    stdin: Option<ChildStdin>,
    log_path: PathBuf,
    err_path: PathBuf,
    reaped: bool,
}

impl LuaAdapterProc {
    fn spawn(
        sess: &SessionProc,
        fx: &LuaFixture,
        log: &Path,
        lua_timeout_ms: u64,
        config_mode: &str,
    ) -> Self {
        let out = log.with_extension("stdout");
        let err = log.with_extension("stderr");
        let out_file = File::create(&out).expect("create Lua adapter stdout");
        let err_file = File::create(&err).expect("create Lua adapter stderr");
        let display = sess
            .socket_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("wayland-0")
            .to_string();
        let path = format!(
            "{}:{}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            fx.bin_dir.display(),
            fx.omarchy_path.display()
        );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes-compat-lua"));
        cmd.arg("--runtime-dir")
            .arg(&sess.runtime_dir)
            .arg("--config")
            .arg(&fx.config)
            .arg("--home")
            .arg(&fx.home)
            .arg("--omarchy-path")
            .arg(&fx.omarchy_path)
            .arg("--log")
            .arg(log)
            .arg("--lua-timeout-ms")
            .arg(lua_timeout_ms.to_string())
            .arg("--config-mode")
            .arg(config_mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file));
        cmd.env_clear()
            .env("PATH", path)
            .env("HOME", &fx.home)
            .env("XDG_CONFIG_HOME", fx.home.join(".config"))
            .env("XDG_STATE_HOME", fx.home.join(".local/state"))
            .env("XDG_CACHE_HOME", fx.home.join(".cache"))
            .env("XDG_DATA_HOME", fx.home.join(".local/share"))
            .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
            .env("WAYLAND_DISPLAY", display)
            .env("XDG_CURRENT_DESKTOP", "Hyprland")
            .env("OMARCHY_PATH", &fx.omarchy_path)
            .env("SHELL", &fx.shell)
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp");
        let mut child = cmd.spawn().expect("spawn pikes-compat-lua");
        let pid = child.id();
        let stdin = child.stdin.take();
        Self {
            child,
            pid,
            stdin,
            log_path: log.to_path_buf(),
            err_path: err,
            reaped: false,
        }
    }

    fn send_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("adapter stdin open");
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .expect("write adapter control");
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn stderr_text(&self) -> String {
        fs::read_to_string(&self.err_path).unwrap_or_default()
    }

    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn terminate(&mut self) {
        terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
    }
}

impl Drop for LuaAdapterProc {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn lua_log_count(log: &Path, needle: &str) -> usize {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(needle))
        .count()
}

fn wait_log_contains(log: &Path, needle: &str, what: &str) {
    let result = wait_until(
        || {
            fs::read_to_string(log)
                .map(|text| text.lines().any(|line| line.contains(needle)))
                .unwrap_or(false)
        },
        STEP_BOUND,
        what,
    );
    if let Err(e) = result {
        panic!(
            "{e}; log={:?}",
            bounded(&fs::read_to_string(log).unwrap_or_default())
        );
    }
}

fn wait_lua_configured(
    sess: &SessionProc,
    adapter: &mut LuaAdapterProc,
    expected: (u64, usize, usize, usize, usize),
    what: &str,
) -> BTreeMap<String, String> {
    let (generation, records, native, aliases, globals) = expected;
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        if !adapter.alive() {
            panic!(
                "pikes-compat-lua exited before configured ({what}); log={:?} stderr={:?}",
                bounded(&adapter.log_text()),
                bounded(&adapter.stderr_text())
            );
        }
        let status = sess.status();
        let ok = status.get("adapter_connected").map(String::as_str) == Some("1")
            && status.get("adapter_installs_ok").map(String::as_str) == Some("1")
            && status.get("adapter_installs_rejected").map(String::as_str) == Some("0")
            && status.get("bindings_installed").map(String::as_str) == Some("1")
            && status.get("bindings_mode").map(String::as_str) == Some("configured")
            && status.get("bindings_defaults_active").map(String::as_str) == Some("0")
            && status
                .get("bindings_generation")
                .and_then(|v| v.parse::<u64>().ok())
                == Some(generation)
            && status
                .get("bindings_records")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(records)
            && status
                .get("bindings_native")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(native)
            && status
                .get("bindings_aliases")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(aliases)
            && status
                .get("bindings_globals")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(globals)
            && status.get("bindings_rejected").map(String::as_str) == Some("0");
        if ok {
            return status;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for configured Lua adapter ({what}); status={:?}; log={:?}",
                bounded(&format!("{status:?}")),
                bounded(&adapter.log_text())
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn proof_count(proof: &Path, expected: &str) -> usize {
    fs::read_to_string(proof)
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == expected)
        .count()
}

fn wait_proof_count(proof: &Path, expected: &str, count: usize, what: &str) {
    let result = wait_until(|| proof_count(proof, expected) >= count, STEP_BOUND, what);
    if let Err(e) = result {
        panic!(
            "{e}; proof={:?}",
            bounded(&fs::read_to_string(proof).unwrap_or_default())
        );
    }
}

// ---------------------------------------------------------------------------
// Synthetic hotkeys (authority lab hooks) for pinned WM/global shortcuts.
// ---------------------------------------------------------------------------

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = ctl_ok(sess, &format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(
        response.contains("applied") || response.contains("no-focus"),
        "modifiers {depressed} unexpected: {response}"
    );
    thread::sleep(Duration::from_millis(5));
}

fn synth_key(sess: &SessionProc, keycode: u32) -> String {
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("applied") || press.contains("consumed") || press.contains("no-focus"),
        "key press {keycode} unexpected: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("applied") || release.contains("consumed") || release.contains("no-focus"),
        "key release {keycode} unexpected: {release}"
    );
    thread::sleep(Duration::from_millis(5));
    press
}

fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) {
    synth_modifiers(sess, depressed);
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("consumed"),
        "bound key {keycode} mods {depressed} not consumed: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("consumed"),
        "bound key release {keycode} mods {depressed} not consumed: {release}"
    );
    synth_modifiers(sess, 0);
}

fn layout_geom(layout: &[WmLayoutEntry], key: &str) -> Option<(i32, i32, u32, u32)> {
    layout
        .iter()
        .find(|entry| entry.key() == key && entry.visible)
        .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h))
}

fn state_window_tags(state: &str, key: &str) -> Vec<String> {
    for line in state.lines() {
        if let Some(rest) = line.strip_prefix("window_tags=") {
            let mut parts = rest.split(',');
            if parts.next() == Some(key) {
                return parts.map(str::to_string).collect();
            }
        }
    }
    Vec::new()
}

fn state_window_pin(state: &str, key: &str) -> Option<bool> {
    state.lines().find_map(|line| {
        let rest = line.strip_prefix("window_pin=")?;
        let (entry, flag) = rest.split_once(',')?;
        (entry == key).then_some(flag == "1")
    })
}

fn state_window_opacity(state: &str, key: &str) -> Option<(u16, u16, bool)> {
    let prefix = format!("window_opacity={key},");
    state.lines().find_map(|line| {
        let rest = line.strip_prefix(&prefix)?;
        let mut parts = rest.split(',');
        let active = parts.next()?.parse::<u16>().ok()?;
        let inactive = parts.next()?.parse::<u16>().ok()?;
        let opaque = match parts.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        parts.next().is_none().then_some((active, inactive, opaque))
    })
}

fn state_window_meta(state: &str, key: &str) -> Vec<String> {
    let prefix = format!("window_meta={key},");
    for line in state.lines() {
        if let Some(rest) = line.strip_prefix(&prefix) {
            return rest.split(',').map(str::to_string).collect();
        }
    }
    Vec::new()
}

fn visible_keys(layout: &[WmLayoutEntry]) -> Vec<String> {
    layout
        .iter()
        .filter(|entry| entry.visible)
        .map(WmLayoutEntry::key)
        .collect()
}

fn all_keys_for_workspace(layout: &[WmLayoutEntry], workspace: usize) -> Vec<String> {
    layout
        .iter()
        .filter(|entry| entry.workspace == workspace)
        .map(WmLayoutEntry::key)
        .collect()
}

// ---------------------------------------------------------------------------
// Process helpers.
// ---------------------------------------------------------------------------

fn proc_alive(pid: u32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let state = stat
        .rfind(") ")
        .and_then(|idx| stat[idx + 2..].chars().next());
    matches!(state, Some(c) if c != 'Z')
}

fn proc_children(pid: u32) -> Vec<u32> {
    let path = format!("/proc/{pid}/task/{pid}/children");
    fs::read_to_string(path)
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| s.parse::<u32>().ok())
        .collect()
}

fn all_descendants(root: u32) -> Vec<u32> {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    let mut frontier = vec![root];
    for _ in 0..16 {
        let mut next = Vec::new();
        for pid in frontier {
            for child in proc_children(pid) {
                if seen.insert(child) {
                    found.push(child);
                    next.push(child);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    found
}

fn find_descendant(root: u32, parts: &[&str]) -> Option<u32> {
    let mut frontier = vec![root];
    for _ in 0..12 {
        let mut next = Vec::new();
        for pid in frontier {
            for child in proc_children(pid) {
                let Ok(raw) = fs::read(format!("/proc/{child}/cmdline")) else {
                    continue;
                };
                let text = String::from_utf8_lossy(&raw);
                if parts.iter().all(|part| text.contains(part)) {
                    return Some(child);
                }
                next.push(child);
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    None
}

fn wait_proc_gone(pid: u32, timeout: Duration) -> Result<(), String> {
    if pid == 0 {
        return Ok(());
    }
    wait_until(
        || !Path::new(&format!("/proc/{pid}")).exists(),
        timeout,
        &format!("process {pid} gone"),
    )
}

fn binary_in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Real shell / Hyprland IPC adapter helpers.
// ---------------------------------------------------------------------------

struct RealShellCtx {
    runtime: PathBuf,
    dir: PathBuf,
    bin_dir: PathBuf,
    home: PathBuf,
    config_home: PathBuf,
    cache_home: PathBuf,
    data_home: PathBuf,
    state_home: PathBuf,
    wayland_display: String,
}

impl RealShellCtx {
    fn new(sess: &SessionProc) -> Self {
        let runtime = sess.runtime_dir.clone();
        let dir = runtime.join("real-shell");
        let bin_dir = dir.join("bin");
        let home = dir.join("home");
        let config_home = home.join(".config");
        let cache_home = home.join(".cache");
        let data_home = home.join(".local/share");
        let state_home = home.join(".local/state");
        for path in [
            &dir,
            &bin_dir,
            &home,
            &config_home,
            &cache_home,
            &data_home,
            &state_home,
        ] {
            fs::create_dir_all(path).expect("create real shell isolated runtime directory");
        }
        let hyprctl_link = bin_dir.join("hyprctl");
        let _ = fs::remove_file(&hyprctl_link);
        let shim_bin = Path::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"));
        assert!(
            shim_bin.is_file(),
            "pikes-compat-hypr binary missing for real-shell hyprctl shim: {}",
            shim_bin.display()
        );
        std::os::unix::fs::symlink(shim_bin, &hyprctl_link)
            .expect("create real-shell private hyprctl symlink");
        let wayland_display = sess
            .socket_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("wayland-0")
            .to_string();
        Self {
            runtime,
            dir,
            bin_dir,
            home,
            config_home,
            cache_home,
            data_home,
            state_home,
            wayland_display,
        }
    }

    fn configure(&self, cmd: &mut Command) {
        cmd.env_clear()
            .env(
                "PATH",
                format!(
                    "{}:{OMARCHY_PATH}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                    self.bin_dir.display()
                ),
            )
            .env("HOME", &self.home)
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_CACHE_HOME", &self.cache_home)
            .env("XDG_DATA_HOME", &self.data_home)
            .env("XDG_STATE_HOME", &self.state_home)
            .env("XDG_DATA_DIRS", "/usr/local/share:/usr/share")
            .env("WAYLAND_DISPLAY", &self.wayland_display)
            .env("OMARCHY_PATH", OMARCHY_PATH)
            .env("QT_QPA_PLATFORM", "wayland")
            .env("QT_QUICK_BACKEND", "software")
            .env("QT_LOGGING_RULES", "*.debug=false")
            .env("NO_AT_BRIDGE", "1")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp");
    }
}

struct QsReply {
    success: bool,
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run_ctx_tool(
    ctx: &RealShellCtx,
    bin: &Path,
    args: &[&str],
    stdin: Option<&[u8]>,
    signature: Option<&str>,
) -> QsReply {
    let seq = NEXT_QS_IPC.fetch_add(1, Ordering::Relaxed);
    let out_path = ctx
        .dir
        .join(format!("tool-{}-{seq}.out", std::process::id()));
    let err_path = ctx
        .dir
        .join(format!("tool-{}-{seq}.err", std::process::id()));
    let out_file = File::create(&out_path).expect("create tool stdout");
    let err_file = File::create(&err_path).expect("create tool stderr");
    let mut cmd = Command::new(bin);
    cmd.args(args);
    ctx.configure(&mut cmd);
    if let Some(signature) = signature {
        cmd.env("HYPRLAND_INSTANCE_SIGNATURE", signature);
    }
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::from(out_file))
    .stderr(Stdio::from(err_file));
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {}: {e}", bin.display()));
    if let Some(data) = stdin {
        let mut pipe = child.stdin.take().expect("tool stdin pipe");
        pipe.write_all(data).expect("write tool stdin");
    }
    let deadline = Instant::now() + T;
    loop {
        match child.try_wait().expect("wait tool child") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("tool {} {:?} timed out after {T:?}", bin.display(), args);
            }
            None => thread::sleep(Duration::from_millis(5)),
        }
    }
    let status = child.wait().expect("reap tool child");
    let stdout = fs::read_to_string(&out_path).unwrap_or_default();
    let stderr = fs::read_to_string(&err_path).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    QsReply {
        success: status.success(),
        code: status.code(),
        stdout,
        stderr,
    }
}

fn run_script_tool(
    ctx: &RealShellCtx,
    home: &Path,
    bin: &Path,
    args: &[&str],
    signature: &str,
) -> QsReply {
    let seq = NEXT_QS_IPC.fetch_add(1, Ordering::Relaxed);
    let out_path = ctx
        .dir
        .join(format!("script-{}-{seq}.out", std::process::id()));
    let err_path = ctx
        .dir
        .join(format!("script-{}-{seq}.err", std::process::id()));
    let out_file = File::create(&out_path).expect("create script stdout");
    let err_file = File::create(&err_path).expect("create script stderr");
    let mut cmd = Command::new(bin);
    cmd.args(args);
    ctx.configure(&mut cmd);
    cmd.env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_STATE_HOME", home.join(".local/state"))
        .env("HYPRLAND_INSTANCE_SIGNATURE", signature);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {}: {e}", bin.display()));
    let deadline = Instant::now() + T;
    loop {
        match child.try_wait().expect("wait script child") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("script {} {:?} timed out after {T:?}", bin.display(), args);
            }
            None => thread::sleep(Duration::from_millis(5)),
        }
    }
    let status = child.wait().expect("reap script child");
    let stdout = fs::read_to_string(&out_path).unwrap_or_default();
    let stderr = fs::read_to_string(&err_path).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    QsReply {
        success: status.success(),
        code: status.code(),
        stdout,
        stderr,
    }
}

fn eval_focus_template(workspace: &str) -> String {
    format!(
        "\n  local focus = hl.dsp.focus({{ workspace = \"{workspace}\" }})\n  if hl.get_config('cursor.no_warps') then\n    return hl.dispatch(focus)\n  end\n\n  hl.config({{ cursor = {{ no_warps = true }} }})\n  local ok, result = pcall(hl.dispatch, focus)\n  hl.config({{ cursor = {{ no_warps = false }} }})\n  if not ok then\n    error(result)\n  end\n  return result\n"
    )
}

fn write_minimize_shell_fixture(home: &Path) {
    let cfg = home.join(".config/omarchy/shell.json");
    fs::create_dir_all(cfg.parent().expect("shell.json parent"))
        .expect("create minimize shell config dir");
    fs::write(
        &cfg,
        "{\n  \"version\": 1,\n  \"plugins\": [],\n  \"dock\": {\n    \"position\": \"bottom\",\n    \"visibility\": \"always\",\n    \"background\": \"none\",\n    \"pinned\": []\n  }\n}\n",
    )
    .expect("write minimize shell fixture");
}

fn run_qs_ipc(ctx: &RealShellCtx, call_args: &[&str]) -> QsReply {
    let seq = NEXT_QS_IPC.fetch_add(1, Ordering::Relaxed);
    let out_path = ctx
        .dir
        .join(format!("ipc-{}-{seq}.out", std::process::id()));
    let err_path = ctx
        .dir
        .join(format!("ipc-{}-{seq}.err", std::process::id()));
    let out_file = File::create(&out_path).expect("create qs ipc stdout");
    let err_file = File::create(&err_path).expect("create qs ipc stderr");
    let mut cmd = Command::new("qs");
    cmd.arg("ipc")
        .arg("-n")
        .arg("-p")
        .arg(REAL_SHELL_PATH)
        .arg("call")
        .arg("--")
        .args(call_args);
    ctx.configure(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    let mut child = cmd.spawn().expect("spawn qs ipc client");
    let deadline = Instant::now() + T;
    loop {
        match child.try_wait().expect("wait qs ipc client") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let stdout = fs::read_to_string(&out_path).unwrap_or_default();
                let stderr = fs::read_to_string(&err_path).unwrap_or_default();
                let _ = fs::remove_file(&out_path);
                let _ = fs::remove_file(&err_path);
                panic!(
                    "qs ipc {call_args:?} timed out after {T:?}; stdout={stdout:?} stderr={stderr:?}"
                );
            }
            None => thread::sleep(Duration::from_millis(5)),
        }
    }
    let status = child.wait().expect("reap qs ipc client");
    let stdout = fs::read_to_string(&out_path).unwrap_or_default();
    let stderr = fs::read_to_string(&err_path).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    QsReply {
        success: status.success(),
        code: status.code(),
        stdout,
        stderr,
    }
}

fn qs_ipc_ok(ctx: &RealShellCtx, call_args: &[&str], what: &str) -> QsReply {
    let reply = run_qs_ipc(ctx, call_args);
    assert!(
        reply.success,
        "qs ipc {call_args:?} ({what}) failed; stdout={:?} stderr={:?}",
        reply.stdout, reply.stderr
    );
    reply
}

static NEXT_CLIP_TOOL: AtomicU64 = AtomicU64::new(0);

fn run_clip_tool(
    sess: &SessionProc,
    bin: &Path,
    args: &[&str],
    stdin: Option<&[u8]>,
) -> (bool, String, String) {
    let seq = NEXT_CLIP_TOOL.fetch_add(1, Ordering::Relaxed);
    let dir = sess.runtime_dir.join("working-clip-tools");
    fs::create_dir_all(dir.join("home")).expect("create working clipboard tool dir");
    let out_path = dir.join(format!("tool-{}-{seq}.out", std::process::id()));
    let err_path = dir.join(format!("tool-{}-{seq}.err", std::process::id()));
    let out_file = File::create(&out_path).expect("create clipboard tool stdout");
    let err_file = File::create(&err_path).expect("create clipboard tool stderr");
    let display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let mut cmd = Command::new(bin);
    cmd.args(args);
    cmd.env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", dir.join("home"))
        .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
        .env("WAYLAND_DISPLAY", &display)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp");
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::from(out_file))
    .stderr(Stdio::from(err_file));
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn clipboard tool {}: {e}", bin.display()));
    if let Some(data) = stdin {
        if let Some(mut pipe) = child.stdin.take() {
            pipe.write_all(data).expect("write clipboard tool stdin");
        }
    }
    let deadline = Instant::now() + T;
    loop {
        match child.try_wait().expect("wait clipboard tool") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("clipboard tool {} {args:?} timed out", bin.display());
            }
            None => thread::sleep(Duration::from_millis(5)),
        }
    }
    let status = child.wait().expect("reap clipboard tool");
    let stdout = fs::read_to_string(&out_path).unwrap_or_default();
    let stderr = fs::read_to_string(&err_path).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    (status.success(), stdout, stderr)
}

fn wl_copy_ok(sess: &SessionProc, bin: &Path, text: &str) {
    let (ok, stdout, stderr) = run_clip_tool(sess, bin, &[], Some(text.as_bytes()));
    assert!(
        ok,
        "real wl-copy failed: stdout={stdout:?} stderr={stderr:?}"
    );
}

fn wait_wl_paste(sess: &SessionProc, bin: &Path, expected: &str, what: &str) {
    let deadline = Instant::now() + LOG_T;
    loop {
        let (ok, stdout, stderr) = run_clip_tool(sess, bin, &["--no-newline"], None);
        if ok && stdout == expected {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {what}: expected={expected:?} ok={ok} stdout={stdout:?} stderr={stderr:?}"
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn pinned_clipboard_tool_paths() -> (PathBuf, PathBuf, Vec<PathBuf>) {
    let mut wl_copy: Option<PathBuf> = None;
    let mut wl_paste: Option<PathBuf> = None;
    let mut allowlist: Vec<PathBuf> = Vec::new();
    for candidate in [
        "/usr/bin/wl-copy",
        "/usr/sbin/wl-copy",
        "/usr/bin/wl-paste",
        "/usr/sbin/wl-paste",
    ] {
        let path = Path::new(candidate);
        if !path.is_file() {
            continue;
        }
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if !allowlist.contains(&canonical) {
            allowlist.push(canonical.clone());
        }
        if candidate.ends_with("wl-copy") && wl_copy.is_none() {
            wl_copy = Some(canonical.clone());
        }
        if candidate.ends_with("wl-paste") && wl_paste.is_none() {
            wl_paste = Some(canonical);
        }
    }
    (
        wl_copy.expect("pinned wl-copy missing from lab image"),
        wl_paste.expect("pinned wl-paste missing from lab image"),
        allowlist,
    )
}

struct HyprAdapterProc {
    child: Child,
    pid: u32,
    socket_dir: PathBuf,
    request_socket: PathBuf,
    event_socket: PathBuf,
    log_path: PathBuf,
    err_path: PathBuf,
    reaped: bool,
}

impl HyprAdapterProc {
    fn spawn(sess: &SessionProc, signature: &str) -> Self {
        let runtime = &sess.runtime_dir;
        let log_path = runtime.join("compat-hypr.log");
        let err_path = runtime.join("compat-hypr.err");
        let err_file = File::create(&err_path).expect("create compat-hypr stderr");
        let child = Command::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"))
            .env("XDG_RUNTIME_DIR", runtime)
            .arg("--runtime-dir")
            .arg(runtime)
            .arg("--signature")
            .arg(signature)
            .arg("--interval-ms")
            .arg("20")
            .arg("--log")
            .arg(&log_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(err_file))
            .spawn()
            .expect("spawn pikes-compat-hypr");
        let pid = child.id();
        let socket_dir = runtime.join("hypr").join(signature);
        let request_socket = socket_dir.join(".socket.sock");
        let event_socket = socket_dir.join(".socket2.sock");
        let deadline = Instant::now() + T;
        loop {
            if request_socket.exists()
                && event_socket.exists()
                && UnixStream::connect(&event_socket).is_ok()
                && try_raw_request(&request_socket, b"j/status").as_deref() == Ok(HYPR_STATUS_JSON)
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for compat-hypr sockets under {}",
                socket_dir.display()
            );
            thread::sleep(Duration::from_millis(5));
        }
        Self {
            child,
            pid,
            socket_dir,
            request_socket,
            event_socket,
            log_path,
            err_path,
            reaped: false,
        }
    }

    fn request(&self, request: &str) -> String {
        raw_request(&self.request_socket, request.as_bytes())
    }

    fn dispatch(&self, expression: &str) -> String {
        self.request(&format!("dispatch {expression}"))
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn terminate(&mut self) {
        terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
    }
}

impl Drop for HyprAdapterProc {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn try_raw_request(path: &Path, bytes: &[u8]) -> Result<String, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream.write_all(bytes).map_err(|e| e.to_string())?;
    let _ = stream.flush();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

fn raw_request(path: &Path, bytes: &[u8]) -> String {
    try_raw_request(path, bytes)
        .unwrap_or_else(|e| panic!("request to {} failed: {e}", path.display()))
}

fn wait_adapter_event_client_count(log_path: &Path, min_count: usize) {
    let deadline = Instant::now() + T;
    loop {
        let log = fs::read_to_string(log_path).unwrap_or_default();
        let max_count = log
            .lines()
            .filter_map(|line| line.strip_prefix("event event_client count="))
            .filter_map(|value| value.trim().parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        if max_count >= min_count {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for compat-hypr event client count >= {min_count}; log={log:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

struct HyprEvents {
    stream: UnixStream,
    buf: String,
    lines: Vec<String>,
    seen: Vec<String>,
}

impl HyprEvents {
    fn connect(path: &Path) -> Self {
        let stream = UnixStream::connect(path)
            .unwrap_or_else(|e| panic!("connect hypr event socket {}: {e}", path.display()));
        stream
            .set_nonblocking(true)
            .expect("nonblocking hypr event socket");
        Self {
            stream,
            buf: String::new(),
            lines: Vec::new(),
            seen: Vec::new(),
        }
    }

    fn pump(&mut self) {
        let mut chunk = [0u8; 4096];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    self.buf.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    while let Some(pos) = self.buf.find('\n') {
                        let line = self.buf[..pos].to_string();
                        self.buf.drain(..=pos);
                        self.seen.push(line.clone());
                        self.lines.push(line);
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }

    fn wait_line<F: FnMut(&str) -> bool>(&mut self, mut pred: F, what: &str) -> String {
        let deadline = Instant::now() + T;
        loop {
            self.pump();
            if let Some(pos) = self.lines.iter().position(|line| pred(line)) {
                return self.lines.remove(pos);
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for hypr event {what}; pending={:?} seen={:?}",
                self.lines,
                self.seen
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_exact(&mut self, expected: &str) {
        let expected_owned = expected.to_string();
        let got = self.wait_line(|line| line == expected_owned, expected);
        assert_eq!(got, expected);
    }
}

fn hypr_active_size_width(adapter: &HyprAdapterProc) -> u32 {
    let response = adapter.request("j/activewindow");
    let value = pikes::core::control::parse_json(response.trim_end(), 64 * 1024)
        .expect("parse activewindow JSON");
    array_field(&value, "size")
        .first()
        .and_then(JsonValue::as_u64)
        .unwrap_or(0) as u32
}

fn wait_hypr_request_contains(
    adapter: &HyprAdapterProc,
    request: &str,
    needle: &str,
    what: &str,
) -> String {
    let deadline = Instant::now() + T;
    let needle_owned = needle.to_string();
    loop {
        let response = adapter.request(request);
        if response.contains(&needle_owned) {
            return response;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for compat-hypr {what}; response={response}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn spawn_real_omarchy_shell_with_signature(
    sess: &SessionProc,
    hypr_signature: Option<&str>,
) -> (AppProc, RealShellCtx) {
    assert!(
        Path::new(REAL_SHELL_QML).exists(),
        "pinned unmodified Omarchy shell QML missing: {REAL_SHELL_QML}"
    );
    let ctx = RealShellCtx::new(sess);
    let out_path = ctx.dir.join("qs.out");
    let log_path = ctx.dir.join("qs.err");
    let out_file = File::create(&out_path).expect("create real shell stdout");
    let log_file = File::create(&log_path).expect("create real shell stderr");
    let mut cmd = Command::new("quickshell");
    cmd.arg("-n").arg("-p").arg(REAL_SHELL_PATH);
    ctx.configure(&mut cmd);
    if let Some(signature) = hypr_signature {
        cmd.env("HYPRLAND_INSTANCE_SIGNATURE", signature);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(log_file));
    let child = cmd.spawn().expect("spawn unmodified Omarchy shell");
    let pid = child.id();
    (
        AppProc {
            child,
            pid,
            log_path,
            out_path,
            err_path: ctx.dir.join("qs.err"),
            reaped: false,
        },
        ctx,
    )
}

fn assert_base_layer_common(entry: &LayerLayoutEntry, what: &str) {
    assert_eq!(entry.connection, 1, "{what}: shell connection id");
    assert!(entry.mapped, "{what}: mapped");
    assert!(entry.initial_configured, "{what}: initial configure");
    assert!(entry.configured, "{what}: configured");
    assert_eq!(entry.acked_serial, Some(entry.serial), "{what}: ack serial");
}

fn find_unique_layer<'a>(
    layout: &'a [LayerLayoutEntry],
    layer: u32,
    namespace_len: usize,
    what: &str,
) -> &'a LayerLayoutEntry {
    let mut matches = layout
        .iter()
        .filter(|entry| entry.layer == layer && entry.namespace_len == namespace_len);
    let first = matches.next().unwrap_or_else(|| {
        panic!("{what}: missing layer={layer} namespace_len={namespace_len}; layout={layout:?}")
    });
    assert!(
        matches.next().is_none(),
        "{what}: duplicate layer={layer} namespace_len={namespace_len}; layout={layout:?}"
    );
    first
}

#[derive(Clone, Debug)]
struct RealShellIpcBaseInfo {
    bar: LayerLayoutEntry,
    bottom: LayerLayoutEntry,
    background: LayerLayoutEntry,
    panel: LayerLayoutEntry,
    dock: LayerLayoutEntry,
}

fn assert_base_layers_with_ipc(layout: &[LayerLayoutEntry], what: &str) -> RealShellIpcBaseInfo {
    assert_eq!(
        layout.len(),
        5,
        "{what}: expected 4 base layers plus the dock layer: {layout:?}"
    );
    for entry in layout {
        assert_base_layer_common(entry, what);
    }
    let orders: BTreeSet<u64> = layout.iter().map(|entry| entry.order).collect();
    assert_eq!(
        orders.len(),
        layout.len(),
        "{what}: duplicate layer insertion orders in {layout:?}"
    );

    let bar = find_unique_layer(layout, 2, REAL_SHELL_BAR_NAME_LEN, what).clone();
    assert_eq!(bar.order, 0, "{what}: bar order");
    assert_eq!(
        bar.anchors, REAL_SHELL_ANCHOR_TOP_SIDES,
        "{what}: bar anchors"
    );
    assert_eq!((bar.req_w, bar.req_h), (0, REAL_SHELL_BAR_HEIGHT));
    assert_eq!(bar.exclusive_zone, REAL_SHELL_BAR_ZONE);
    assert_eq!(
        (
            bar.margin_top,
            bar.margin_right,
            bar.margin_bottom,
            bar.margin_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(bar.keyboard, 0);
    assert_eq!((bar.x, bar.y), (0, 0));
    assert_eq!(
        (bar.width, bar.height),
        (OUTPUT_WIDTH, REAL_SHELL_BAR_HEIGHT)
    );

    let bottom = find_unique_layer(layout, 1, REAL_SHELL_BOTTOM_NAME_LEN, what).clone();
    assert_eq!(bottom.order, 1, "{what}: bottom order");
    assert_eq!(
        bottom.anchors, REAL_SHELL_ANCHOR_TOP_SIDES,
        "{what}: bottom anchors"
    );
    assert_eq!((bottom.req_w, bottom.req_h), (0, REAL_SHELL_BOTTOM_HEIGHT));
    assert_eq!(bottom.exclusive_zone, -1);
    assert_eq!(
        (
            bottom.margin_top,
            bottom.margin_right,
            bottom.margin_bottom,
            bottom.margin_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(bottom.keyboard, 0);
    assert_eq!((bottom.x, bottom.y), (0, 0));
    assert_eq!(
        (bottom.width, bottom.height),
        (OUTPUT_WIDTH, REAL_SHELL_BOTTOM_HEIGHT)
    );

    let background = find_unique_layer(layout, 0, REAL_SHELL_BACKGROUND_NAME_LEN, what).clone();
    assert_eq!(background.order, 2, "{what}: background order");
    assert_eq!(background.anchors, REAL_SHELL_ANCHOR_ALL);
    assert_eq!((background.req_w, background.req_h), (0, 0));
    assert_eq!(background.exclusive_zone, -1);
    assert_eq!(
        (
            background.margin_top,
            background.margin_right,
            background.margin_bottom,
            background.margin_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(background.keyboard, 0);
    assert_eq!((background.x, background.y), (0, 0));
    assert_eq!(
        (background.width, background.height),
        (OUTPUT_WIDTH, OUTPUT_HEIGHT)
    );

    let panel = find_unique_layer(layout, 3, REAL_SHELL_PANEL_NAME_LEN, what).clone();
    assert!(
        panel.order > background.order,
        "{what}: panel order {} must follow initial base layers",
        panel.order
    );
    assert_eq!(panel.anchors, REAL_SHELL_ANCHOR_PANEL);
    assert_eq!((panel.req_w, panel.req_h), (REAL_SHELL_PANEL_REQ_W, 0));
    assert_eq!(panel.exclusive_zone, -1);
    assert_eq!(
        (
            panel.margin_top,
            panel.margin_right,
            panel.margin_bottom,
            panel.margin_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(panel.keyboard, 0);
    assert_eq!((panel.x, panel.y), (REAL_SHELL_PANEL_X, 0));
    assert_eq!(
        (panel.width, panel.height),
        (REAL_SHELL_PANEL_REQ_W, OUTPUT_HEIGHT)
    );

    let dock = find_unique_layer(layout, 2, REAL_SHELL_DOCK_NAME_LEN, what).clone();
    assert!(
        dock.order > background.order,
        "{what}: dock order {} must follow initial base layers",
        dock.order
    );
    assert_ne!(
        panel.order, dock.order,
        "{what}: panel and dock must occupy distinct top-layer insertion slots"
    );
    assert_eq!(dock.anchors, 2 | 4 | 8, "{what}: dock anchors");
    assert_eq!(
        (dock.req_w, dock.req_h),
        (0, 207),
        "{what}: dock request size"
    );
    assert_eq!(dock.exclusive_zone, 0, "{what}: dock exclusive zone");
    assert_eq!(
        (
            dock.margin_top,
            dock.margin_right,
            dock.margin_bottom,
            dock.margin_left
        ),
        (0, 0, 0, 0),
        "{what}: dock margins"
    );
    assert_eq!(dock.keyboard, 0, "{what}: dock keyboard interactivity");
    assert_eq!((dock.x, dock.y), (0, 33), "{what}: dock position");
    assert_eq!(
        (dock.width, dock.height),
        (OUTPUT_WIDTH, 207),
        "{what}: dock geometry"
    );

    RealShellIpcBaseInfo {
        bar,
        bottom,
        background,
        panel,
        dock,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RealSceneLayer {
    stack_index: u64,
    surface: String,
    kind: String,
    x: i64,
    y: i64,
    tile_w: u64,
    tile_h: u64,
    src_w: u64,
    src_h: u64,
}

fn real_scene_layers(sess: &SessionProc) -> Vec<RealSceneLayer> {
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    array_field(&scene, "layers")
        .iter()
        .map(|layer| RealSceneLayer {
            stack_index: layer
                .field("stack_index")
                .and_then(JsonValue::as_u64)
                .expect("scene stack_index"),
            surface: layer
                .field("surface")
                .and_then(JsonValue::as_str)
                .expect("scene surface")
                .to_string(),
            kind: layer
                .field("kind")
                .and_then(JsonValue::as_str)
                .expect("scene kind")
                .to_string(),
            x: layer
                .field("x")
                .and_then(JsonValue::as_i64)
                .expect("scene x"),
            y: layer
                .field("y")
                .and_then(JsonValue::as_i64)
                .expect("scene y"),
            tile_w: layer
                .field("tile_width")
                .and_then(JsonValue::as_u64)
                .expect("scene tile_width"),
            tile_h: layer
                .field("tile_height")
                .and_then(JsonValue::as_u64)
                .expect("scene tile_height"),
            src_w: layer
                .field("src_width")
                .and_then(JsonValue::as_u64)
                .expect("scene src_width"),
            src_h: layer
                .field("src_height")
                .and_then(JsonValue::as_u64)
                .expect("scene src_height"),
        })
        .collect()
}

fn scene_summary(layers: &[RealSceneLayer]) -> String {
    layers
        .iter()
        .map(|layer| {
            format!(
                "stack={}:surface={}:kind={}:rect={},{}:{}x{}:src={}x{}",
                layer.stack_index,
                layer.surface,
                layer.kind,
                layer.x,
                layer.y,
                layer.tile_w,
                layer.tile_h,
                layer.src_w,
                layer.src_h
            )
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn wait_real_scene_layers<F: FnMut(&[RealSceneLayer]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    timeout: Duration,
    what: &str,
) -> Vec<RealSceneLayer> {
    let deadline = Instant::now() + timeout;
    loop {
        let layers = real_scene_layers(sess);
        if pred(&layers) {
            return layers;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for real-shell scene {what}; scene={}",
                scene_summary(&layers)
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn scene_kind_for_layer(layer: u32) -> &'static str {
    match layer {
        0 => "background",
        1 => "bottom",
        2 => "top",
        _ => "overlay",
    }
}

fn expected_ipc_base_scene(base: &RealShellIpcBaseInfo) -> Vec<RealSceneLayer> {
    let mut entries: Vec<(u32, u64, RealSceneLayer)> = vec![
        (
            base.background.layer,
            base.background.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.background.key(),
                kind: scene_kind_for_layer(base.background.layer).to_string(),
                x: 0,
                y: 0,
                tile_w: u64::from(OUTPUT_WIDTH),
                tile_h: u64::from(OUTPUT_HEIGHT),
                src_w: u64::from(OUTPUT_WIDTH),
                src_h: u64::from(OUTPUT_HEIGHT),
            },
        ),
        (
            base.bottom.layer,
            base.bottom.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.bottom.key(),
                kind: scene_kind_for_layer(base.bottom.layer).to_string(),
                x: 0,
                y: 0,
                tile_w: u64::from(OUTPUT_WIDTH),
                tile_h: u64::from(REAL_SHELL_BOTTOM_HEIGHT),
                src_w: u64::from(OUTPUT_WIDTH),
                src_h: u64::from(REAL_SHELL_BOTTOM_HEIGHT),
            },
        ),
        (
            base.bar.layer,
            base.bar.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.bar.key(),
                kind: scene_kind_for_layer(base.bar.layer).to_string(),
                x: 0,
                y: 0,
                tile_w: u64::from(OUTPUT_WIDTH),
                tile_h: u64::from(REAL_SHELL_BAR_HEIGHT),
                src_w: u64::from(OUTPUT_WIDTH),
                src_h: u64::from(REAL_SHELL_BAR_HEIGHT),
            },
        ),
        (
            base.panel.layer,
            base.panel.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.panel.key(),
                kind: scene_kind_for_layer(base.panel.layer).to_string(),
                x: i64::from(REAL_SHELL_PANEL_X),
                y: 0,
                tile_w: u64::from(REAL_SHELL_PANEL_REQ_W),
                tile_h: u64::from(OUTPUT_HEIGHT),
                src_w: u64::from(REAL_SHELL_PANEL_REQ_W),
                src_h: u64::from(OUTPUT_HEIGHT),
            },
        ),
        (
            base.dock.layer,
            base.dock.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.dock.key(),
                kind: scene_kind_for_layer(base.dock.layer).to_string(),
                x: 0,
                y: 33,
                tile_w: u64::from(OUTPUT_WIDTH),
                tile_h: 207,
                src_w: u64::from(OUTPUT_WIDTH),
                src_h: 207,
            },
        ),
    ];
    entries.sort_by_key(|(layer, order, _)| (*layer, *order));
    entries
        .into_iter()
        .enumerate()
        .map(|(index, (_, _, mut layer))| {
            layer.stack_index = index as u64;
            layer
        })
        .collect()
}

fn shell_connection_active(status: &BTreeMap<String, String>) -> bool {
    status
        .get("active_connection_ids")
        .is_some_and(|ids| ids.split(',').any(|id| id.trim() == "1"))
        && status
            .get("active_connections")
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|count| count >= 1)
}

fn wait_real_shell_base_hypr(
    sess: &SessionProc,
    shell: &mut AppProc,
    expected_layers: usize,
    timeout: Duration,
) -> (BTreeMap<String, String>, Vec<LayerLayoutEntry>) {
    let deadline = Instant::now() + timeout;
    let expected_text = expected_layers.to_string();
    loop {
        shell.assert_alive("unmodified Omarchy shell startup with Hyprland IPC");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = shell_connection_active(&status)
            && status
                .get("accepted_connections")
                .is_some_and(|value| value.parse::<u64>().is_ok_and(|count| count >= 1));
        let layers_ok = status.get("layer_count") == Some(&expected_text)
            && status.get("layer_mapped") == Some(&expected_text)
            && status.get("layer_configured") == Some(&expected_text);
        let shortcuts_ok = status
            .get("global_shortcuts")
            .and_then(|value| value.parse::<usize>().ok())
            == Some(REAL_SHELL_GLOBAL_SHORTCUT_COUNT);
        if quiet
            && connections_ok
            && layers_ok
            && shortcuts_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                let panel_settled = layout.len() == expected_layers
                    && layout.iter().any(|entry| {
                        entry.layer == 3
                            && entry.namespace_len == REAL_SHELL_PANEL_NAME_LEN
                            && entry.req_w == REAL_SHELL_PANEL_REQ_W
                    });
                if panel_settled
                    && layout.iter().all(|entry| {
                        entry.connection == 1
                            && entry.mapped
                            && entry.initial_configured
                            && entry.configured
                            && entry.acked_serial == Some(entry.serial)
                    })
                {
                    return (status, layout);
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for unmodified Omarchy shell base layers with IPC; expected={expected_layers}; layout={:?} layer_count={:?} layer_mapped={:?} layer_configured={:?} global_shortcuts={:?} active_connections={:?} active_connection_ids={:?} usable_area={:?} bindings_mode={:?} bindings_records={:?}; log={:?}",
                parse_layer_layout(&status).ok(),
                status.get("layer_count"),
                status.get("layer_mapped"),
                status.get("layer_configured"),
                status.get("global_shortcuts"),
                status.get("active_connections"),
                status.get("active_connection_ids"),
                status.get("usable_area"),
                status.get("bindings_mode"),
                status.get("bindings_records"),
                bounded(&shell.log_text())
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_shell_startup_reload_baseline(sess: &SessionProc) -> BTreeMap<String, String> {
    // The unmodified shell's bar/dock sync-glass startup scripts invoke the
    // pinned omarchy-restart-hyprctl. Those scripts can overlap, so the bounded
    // single-flight authority transaction accepts one and rejects the other as
    // busy; wait for a stable baseline of the initial install plus one or more
    // accepted reloads.
    let deadline = Instant::now() + T;
    let mut last_key: Option<(String, String)> = None;
    let mut stable_since: Option<Instant> = None;
    loop {
        let status = sess.status();
        let connected = status.get("adapter_connected").map(String::as_str) == Some("1");
        let idle = status.get("adapter_reload_pending").map(String::as_str) == Some("0");
        let rejected = status.get("adapter_installs_rejected").map(String::as_str) == Some("0");
        let installs = status
            .get("adapter_installs_ok")
            .and_then(|v| v.parse::<u64>().ok());
        let reloads = status
            .get("adapter_reloads_ok")
            .and_then(|v| v.parse::<u64>().ok());
        let generation = status
            .get("bindings_generation")
            .and_then(|v| v.parse::<u64>().ok());
        let consistent = connected
            && idle
            && rejected
            && installs.is_some_and(|n| n >= 2)
            && reloads.is_some_and(|r| r >= 1)
            && installs
                .zip(reloads)
                .is_some_and(|(installed, reloaded)| installed == reloaded + 1)
            && generation == installs;
        let key = (
            status
                .get("adapter_installs_ok")
                .cloned()
                .unwrap_or_default(),
            status
                .get("bindings_generation")
                .cloned()
                .unwrap_or_default(),
        );
        if consistent {
            if last_key.as_ref() == Some(&key) {
                if stable_since.is_some_and(|since| since.elapsed() >= Duration::from_millis(300)) {
                    return status;
                }
            } else {
                last_key = Some(key);
                stable_since = Some(Instant::now());
            }
        } else {
            last_key = None;
            stable_since = None;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for shell startup reload baseline; status={status:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn menu_overlay_fields_ok(entry: &LayerLayoutEntry) -> bool {
    entry.connection == 1
        && entry.layer == 3
        && entry.anchors == REAL_SHELL_ANCHOR_ALL
        && entry.req_w == 0
        && entry.req_h == 0
        && entry.exclusive_zone == -1
        && entry.margin_top == 0
        && entry.margin_right == 0
        && entry.margin_bottom == 0
        && entry.margin_left == 0
        && entry.keyboard == 1
        && entry.x == 0
        && entry.y == 0
        && entry.width == OUTPUT_WIDTH
        && entry.height == OUTPUT_HEIGHT
        && entry.mapped
        && entry.initial_configured
        && entry.configured
        && entry.acked_serial == Some(entry.serial)
        && entry.namespace_len == REAL_SHELL_MENU_NAME_LEN
}

fn wait_menu_open_hypr(
    sess: &SessionProc,
    shell: &mut AppProc,
    base_layout: &[LayerLayoutEntry],
    timeout: Duration,
) -> (
    BTreeMap<String, String>,
    Vec<LayerLayoutEntry>,
    LayerLayoutEntry,
) {
    let deadline = Instant::now() + timeout;
    let expected_layers = base_layout.len() + 1;
    let expected_text = expected_layers.to_string();
    let max_base_order = base_layout
        .iter()
        .map(|entry| entry.order)
        .max()
        .unwrap_or(0);
    loop {
        shell.assert_alive("unmodified Omarchy menu open with Hyprland IPC");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = shell_connection_active(&status);
        let layers_ok = status.get("layer_count") == Some(&expected_text)
            && status.get("layer_mapped") == Some(&expected_text)
            && status.get("layer_configured") == Some(&expected_text);
        if quiet
            && connections_ok
            && layers_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                if layout.len() == expected_layers {
                    let base_present = base_layout
                        .iter()
                        .all(|base_entry| layout.contains(base_entry));
                    let extras: Vec<&LayerLayoutEntry> = layout
                        .iter()
                        .filter(|entry| !base_layout.contains(entry))
                        .collect();
                    if base_present && extras.len() == 1 {
                        let overlay = (*extras[0]).clone();
                        if menu_overlay_fields_ok(&overlay) && overlay.order > max_base_order {
                            return (status, layout.clone(), overlay);
                        }
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for unmodified Omarchy menu overlay with IPC; status={:?}; log={:?}",
                bounded(&format!("{status:?}")),
                bounded(&shell.log_text())
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_menu_hidden_hypr_try(
    sess: &SessionProc,
    shell: &mut AppProc,
    base_layout: &[LayerLayoutEntry],
    timeout: Duration,
) -> Option<BTreeMap<String, String>> {
    let deadline = Instant::now() + timeout;
    let expected_text = base_layout.len().to_string();
    loop {
        shell.assert_alive("unmodified Omarchy menu hide with Hyprland IPC");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = shell_connection_active(&status);
        let layers_ok = status.get("layer_count") == Some(&expected_text)
            && status.get("layer_mapped") == Some(&expected_text)
            && status.get("layer_configured") == Some(&expected_text);
        if quiet
            && connections_ok
            && layers_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                if layout.as_slice() == base_layout {
                    return Some(status);
                }
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_menu_hidden_hypr(
    sess: &SessionProc,
    shell: &mut AppProc,
    base_layout: &[LayerLayoutEntry],
    timeout: Duration,
) -> BTreeMap<String, String> {
    wait_menu_hidden_hypr_try(sess, shell, base_layout, timeout).unwrap_or_else(|| {
        panic!(
            "timeout waiting for unmodified Omarchy menu to hide with IPC; log={:?}",
            bounded(&shell.log_text())
        )
    })
}

#[derive(Clone, Debug)]
struct PixelStats {
    hash: u64,
    bar_band_hash: u64,
    dominant: [u8; 4],
    non_bg_total: usize,
    bar_non_bg: usize,
    distinct: usize,
}

fn real_shell_pixel_stats(pixels: &[u8]) -> PixelStats {
    let expected_len = OUTPUT_WIDTH as usize * OUTPUT_HEIGHT as usize * 4;
    assert_eq!(pixels.len(), expected_len, "real-shell output frame length");
    let mut counts: BTreeMap<[u8; 4], usize> = BTreeMap::new();
    let chunks = pixels.as_chunks::<4>().0;
    for color in chunks {
        *counts.entry(*color).or_insert(0) += 1;
    }
    let dominant = counts
        .iter()
        .max_by_key(|(_, count)| **count)
        .map(|(color, _)| *color)
        .expect("non-empty output framebuffer");
    let non_bg_total = chunks.iter().filter(|color| **color != dominant).count();
    let bar_len = OUTPUT_WIDTH as usize * REAL_SHELL_BAR_ROWS * 4;
    let bar_pixels = &pixels[..bar_len];
    let bar = bar_pixels.as_chunks::<4>().0;
    let bar_non_bg = bar.iter().filter(|color| **color != dominant).count();
    PixelStats {
        hash: fnv1a64(pixels),
        bar_band_hash: fnv1a64(bar_pixels),
        dominant,
        non_bg_total,
        bar_non_bg,
        distinct: counts.len(),
    }
}

fn render_with_bar_ok(pixels: &[u8], empty: &[u8]) -> bool {
    let expected_len = OUTPUT_WIDTH as usize * OUTPUT_HEIGHT as usize * 4;
    if pixels.len() != expected_len || pixels == empty {
        return false;
    }
    let stats = real_shell_pixel_stats(pixels);
    stats.non_bg_total >= REAL_SHELL_MIN_NON_BG_PIXELS
        && stats.distinct >= 2
        && stats.bar_non_bg >= REAL_SHELL_MIN_BAR_PIXELS
}

fn menu_overlay_render_ok(pixels: &[u8], empty: &[u8], base_non_bg: usize) -> bool {
    let expected_len = OUTPUT_WIDTH as usize * OUTPUT_HEIGHT as usize * 4;
    if pixels.len() != expected_len || pixels == empty {
        return false;
    }
    let stats = real_shell_pixel_stats(pixels);
    stats.non_bg_total >= REAL_SHELL_MIN_NON_BG_PIXELS
        && stats.distinct >= 2
        && stats.non_bg_total >= base_non_bg.saturating_add(REAL_SHELL_MENU_MIN_EXTRA_PIXELS)
}

fn diff_pixels_between(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len(), "pixel buffer length");
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(before, after)| before != after)
        .count()
}

fn diff_bar_pixels_between(a: &[u8], b: &[u8]) -> usize {
    let bar_len = OUTPUT_WIDTH as usize * REAL_SHELL_BAR_ROWS * 4;
    assert!(a.len() >= bar_len && b.len() >= bar_len, "bar band length");
    a[..bar_len]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b[..bar_len].as_chunks::<4>().0.iter())
        .filter(|(before, after)| before != after)
        .count()
}

fn align_away_from_minute_rollover() {
    let sec = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        % 60;
    if sec >= 50 {
        thread::sleep(Duration::from_secs(61 - sec));
    }
}

struct ShellLogSummary {
    hyprland_unset: usize,
    hyprland_ipc_errors: usize,
    hyprland_toplevel_mapping: usize,
    hyprland_focus_grab: usize,
    global_shortcut_protocol: usize,
    idle_notify: usize,
    hyprctl: usize,
}

fn log_line_count(log: &str, needles: &[&str]) -> usize {
    log.lines()
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            needles.iter().any(|needle| lower.contains(needle))
        })
        .count()
}

fn real_shell_log_summary(shell: &AppProc, what: &str) -> ShellLogSummary {
    let mut log = fs::read_to_string(&shell.log_path).unwrap_or_default();
    if !log.ends_with('\n') {
        log.push('\n');
    }
    log.push_str(&fs::read_to_string(&shell.out_path).unwrap_or_default());
    let lower = log.to_ascii_lowercase();
    for fatal in [
        "protocol error",
        "lost connection",
        "fatal",
        "segfault",
        "segmentation fault",
        "core dumped",
        "aborted",
    ] {
        assert!(
            !lower.contains(fatal),
            "real shell log contains fatal message {fatal:?} during {what}: {}",
            bounded(&log)
        );
    }
    ShellLogSummary {
        hyprland_unset: log_line_count(&log, &["hyprland_instance_signature is unset"]),
        hyprland_ipc_errors: log_line_count(&log, &["quickshell.hyprland.ipc"]),
        hyprland_toplevel_mapping: log_line_count(
            &log,
            &["compositor does not support hyprland-toplevel-mapping-v1"],
        ),
        hyprland_focus_grab: log_line_count(
            &log,
            &["compositor does not support the hyprland_focus_grab_v1"],
        ),
        global_shortcut_protocol: log_line_count(
            &log,
            &[
                "hyprland_global_shortcuts_v1",
                "globalshortcut",
                "global shortcut",
            ],
        ),
        idle_notify: log_line_count(
            &log,
            &[
                "ext-idle-notify-v1 is not supported",
                "cannot create idle monitor",
            ],
        ),
        hyprctl: log_line_count(&log, &["hyprctl not found", "hyprctl: not found"]),
    }
}

struct ThemeExpect {
    bg: [u8; 4],
    fg: [u8; 4],
    accent: [u8; 4],
    bg_hex: String,
    fg_hex: String,
    accent_hex: String,
}

fn load_theme(path: &Path) -> ThemeExpect {
    let text = fs::read_to_string(path).expect("pinned Omarchy colors.toml readable");
    let colors = parse_omarchy_colors(&text).expect("parse pinned Omarchy colors.toml");
    assert_eq!(colors.background, [0x1a, 0x1b, 0x26]);
    assert_eq!(colors.foreground, [0xa9, 0xb1, 0xd6]);
    assert_eq!(colors.accent, [0x7a, 0xa2, 0xf7]);
    let bg = rgb_to_xrgb_bytes(colors.background);
    let fg = rgb_to_xrgb_bytes(colors.foreground);
    let accent = rgb_to_xrgb_bytes(colors.accent);
    ThemeExpect {
        bg,
        fg,
        accent,
        bg_hex: xrgb_bytes_to_hex(bg),
        fg_hex: xrgb_bytes_to_hex(fg),
        accent_hex: xrgb_bytes_to_hex(accent),
    }
}

// ---------------------------------------------------------------------------
// Scenario: main working day (real apps + WM + lock + recovery).
// ---------------------------------------------------------------------------

fn run_main_working_day(lines: &mut Vec<String>) {
    let gtk_version = pkg_version("gtk+-3.0");
    let qt_version = pkg_version("Qt6Widgets");
    let foot_version = foot_version();

    let pikes_bin = std::fs::canonicalize(std::path::PathBuf::from(env!("CARGO_BIN_EXE_pikes")))
        .expect("canonical pikes binary");
    let controllers = vec![format!("{},input", pikes_bin.display())];
    let capture_controller =
        std::fs::canonicalize(std::env::current_exe().expect("working-day test executable"))
            .expect("canonical capture controller");
    let (wl_copy, wl_paste, clipboard_allowlist) = pinned_clipboard_tool_paths();
    let mut sess = SessionProc::launch_with_input_source_wm_controllers_capture_and_data_control(
        1000,
        3000,
        &controllers,
        &[capture_controller],
        &clipboard_allowlist,
    );
    sess.wait_epoch_running(1, T);

    // Install the real pinned Omarchy Lua config first (style + native bindings).
    let lua_fx = setup_lua_fixture(&sess);
    let lua_log = sess.runtime_dir.join("working-lua.log");
    let mut lua = LuaAdapterProc::spawn(&sess, &lua_fx, &lua_log, 3000, "trusted");
    wait_lua_configured(
        &sess,
        &mut lua,
        (1, 242, 96, 95, 51),
        "pinned Omarchy Lua config for working day",
    );
    wait_log_contains(
        &lua_log,
        "event install_ok reload=0 gen=1 records=242 native=96 aliases=95 skipped=8 duplicate_shadows=0 globals=51",
        "pinned Omarchy install summary",
    );
    wait_startup_stubs(&lua_fx);

    let fixture_dir = sess.runtime_dir.join("working-day-fixtures");
    let gtk_bin = compile_fixture(
        &fixture_dir,
        "gtk_app.c",
        GTK_APP_SRC,
        "pikes-gtk-fixture",
        "gcc",
        Some("gtk+-3.0"),
        &[],
    );
    let gtk_multi_bin = compile_fixture(
        &fixture_dir,
        "gtk_multiline.c",
        GTK_MULTILINE_SRC,
        "pikes-gtk-multiline",
        "gcc",
        Some("gtk+-3.0"),
        &[],
    );
    let qt_bin = compile_fixture(
        &fixture_dir,
        "qt_app.cpp",
        QT_APP_SRC,
        "pikes-qt-fixture",
        "g++",
        Some("Qt6Widgets"),
        &["-fPIC", "-pie"],
    );
    let terminal_bin = compile_fixture(
        &fixture_dir,
        "terminal_keys.c",
        TERMINAL_KEYS_SRC,
        "terminal_keys",
        "gcc",
        None,
        &[],
    );

    let mut broker = InputBroker::connect(&sess);
    broker.hello("working-day-broker");
    wait_source_connected(&sess);

    let mut oracle =
        FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("keymap oracle client");
    oracle
        .wait_seat_capabilities(T)
        .expect("oracle seat capabilities");
    oracle
        .wait_keymap_count(1, T)
        .expect("oracle default keymap");
    let default_bytes = oracle.keymaps()[0].bytes.clone();
    assert_eq!(default_bytes.last(), Some(&0u8));
    let default_text = default_bytes[..default_bytes.len() - 1].to_vec();
    assert!(default_text.len() > 1000);

    let us_text = compile_keymap("us");
    let de_text = compile_keymap("de");
    let fr_text = compile_keymap("fr");

    // --- A1: real GTK3/Qt6 editing + foot terminal keys/keypad + layouts ---
    let t_apps = Instant::now();
    let mut gtk = spawn_app(&sess, &gtk_bin, "gtk", AppKind::Gtk);
    wait_log_line(&mut gtk, "ready", APP_T);
    let gtk_entry = wait_window(&sess, GTK_APP_ID, APP_T);
    let gtk_key = str_field(&gtk_entry, "key").to_string();
    let gtk_id = u64_field(&gtk_entry, "window_id");
    let mut qt = spawn_app(&sess, &qt_bin, "qt", AppKind::Qt);
    wait_log_line(&mut qt, "qt-ready", APP_T);
    let qt_entry = wait_window(&sess, QT_APP_ID, APP_T);
    let qt_id = u64_field(&qt_entry, "window_id");
    let mut term = spawn_terminal_keys(&sess, &terminal_bin, "work-term");
    wait_terminal_ready(&mut term, APP_T);
    let term_entry = wait_window(&sess, "foot", APP_T);
    let term_key = str_field(&term_entry, "key").to_string();
    let term_id = u64_field(&term_entry, "window_id");
    let mut gtk_multi = spawn_app(&sess, &gtk_multi_bin, "gtk-multi", AppKind::Gtk);
    wait_log_line(&mut gtk_multi, "ready", APP_T);
    let multi_entry = wait_window(&sess, GTK_MULTILINE_APP_ID, APP_T);
    let multi_id = u64_field(&multi_entry, "window_id");
    move_window_to_workspace(&sess, QT_APP_ID, 2);
    move_window_to_workspace(&sess, "foot", 3);
    move_window_to_workspace(&sess, GTK_MULTILINE_APP_ID, 4);
    wait_quiet(&sess, "apps mapped");

    // GTK text editing
    click_entry(&mut broker, &sess, GTK_APP_ID);
    for code in [KEY_H, KEY_E, KEY_L, KEY_L, KEY_O] {
        broker.tap(code);
    }
    wait_last_prefix(&mut gtk, "entry=", "entry=hello", LOG_T, "GTK typing hello");
    broker.tap(KEY_HOME);
    broker.tap(KEY_RIGHT);
    broker.tap(KEY_RIGHT);
    broker.tap(KEY_DELETE);
    wait_last_prefix(&mut gtk, "entry=", "entry=helo", LOG_T, "GTK Delete");
    broker.tap(KEY_END);
    broker.tap(KEY_BACKSPACE);
    wait_last_prefix(&mut gtk, "entry=", "entry=hel", LOG_T, "GTK Backspace");
    broker.tap(KEY_HOME);
    broker.with_modifiers(KEY_LEFTSHIFT, MOD_SHIFT, &[KEY_RIGHT, KEY_RIGHT]);
    broker.tap(KEY_X);
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=xl",
        LOG_T,
        "GTK Shift+Right selection",
    );
    broker.with_modifiers(KEY_LEFTCTRL, MOD_CTRL, &[KEY_A]);
    broker.tap(KEY_A);
    broker.tap(KEY_B);
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=ab",
        LOG_T,
        "GTK Ctrl+A selection replace",
    );
    gtk.assert_alive("GTK text editing");
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear entry");

    // Qt text editing
    click_entry(&mut broker, &sess, QT_APP_ID);
    for code in [KEY_H, KEY_E, KEY_L, KEY_L, KEY_O] {
        broker.tap(code);
    }
    wait_last_prefix(
        &mut qt,
        "qt-entry=",
        "qt-entry=hello",
        LOG_T,
        "Qt typing hello",
    );
    broker.tap(KEY_HOME);
    broker.tap(KEY_DELETE);
    wait_last_prefix(&mut qt, "qt-entry=", "qt-entry=ello", LOG_T, "Qt Delete");
    broker.tap(KEY_END);
    broker.tap(KEY_BACKSPACE);
    wait_last_prefix(&mut qt, "qt-entry=", "qt-entry=ell", LOG_T, "Qt Backspace");
    broker.tap(KEY_END);
    broker.with_modifiers(KEY_LEFTSHIFT, MOD_SHIFT, &[KEY_LEFT, KEY_LEFT]);
    broker.tap(KEY_L);
    wait_last_prefix(
        &mut qt,
        "qt-entry=",
        "qt-entry=el",
        LOG_T,
        "Qt Shift+Left selection",
    );
    broker.with_modifiers(KEY_LEFTCTRL, MOD_CTRL, &[KEY_A]);
    broker.tap(KEY_Q);
    broker.tap(KEY_T);
    wait_last_prefix(
        &mut qt,
        "qt-entry=",
        "qt-entry=qt",
        LOG_T,
        "Qt Ctrl+A selection replace",
    );
    qt.assert_alive("Qt text editing");
    clear_entry_with(&mut broker, &mut qt, "qt-entry=", KEY_A, "Qt clear entry");

    // foot terminal keys/control bytes
    focus_app(&sess, "foot");
    wait_quiet(&sess, "focus foot terminal");
    wait_focus(&sess, &term_key, "foot keyboard focus");
    assert!(terminal_rx_bytes(&term.proof).is_empty());
    for code in [
        KEY_F1, KEY_F5, KEY_F12, KEY_UP, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_ESC,
    ] {
        broker.tap(code);
    }
    broker.with_modifiers(KEY_LEFTCTRL, MOD_CTRL, &[KEY_C]);
    broker.with_modifiers(KEY_LEFTCTRL, MOD_CTRL, &[KEY_D]);
    let expected_term: Vec<u8> = [
        b"\x1bOP".as_slice(),
        b"\x1b[15~",
        b"\x1b[24~",
        b"\x1b[A",
        b"\x1b[B",
        b"\x1b[D",
        b"\x1b[C",
        b"\x1b",
        b"\x03",
        b"\x04",
    ]
    .concat();
    wait_terminal_bytes(&mut term, &expected_term, "foot function/control bytes");
    term.assert_alive("foot terminal keys");
    lines.push(format!(
        "scenario=terminal_keys result=PASS claim=pikes_only app=foot-{foot_version} bytes_hex=[{}] oracle=pty_exact_bytes ms={}",
        hex_bytes(&expected_term),
        t_apps.elapsed().as_millis()
    ));
    lines.push(format!(
        "scenario=text_editing_gtk result=PASS claim=pikes_only app=gtk3-{gtk_version} sequence=hello,helo,hel,xl,ab oracle=gtk_log_exact ms={}",
        t_apps.elapsed().as_millis()
    ));
    lines.push(format!(
        "scenario=text_editing_qt result=PASS claim=pikes_only app=qt6-{qt_version} sequence=hello,ello,ell,el,qt oracle=qt_log_exact ms={}",
        t_apps.elapsed().as_millis()
    ));

    // Numeric keypad (US layout + Num Lock)
    let st = install_keymap(
        &mut broker,
        &sess,
        &us_text,
        2,
        1,
        "install compiled us keymap for keypad",
    );
    assert_eq!(st["keymap_generation"], "2");
    wait_oracle_keymap(&mut oracle, 2, &us_text, "oracle us keymap");
    focus_app(&sess, "foot");
    wait_quiet(&sess, "focus foot keypad");
    // Stock `input:numlock_by_default=true`: the keymap install already set
    // the keymap-derived locked NumLock modifier; digits need no broker event.
    let before_keypad = terminal_rx_bytes(&term.proof).len();
    for code in [
        KEY_KP7,
        KEY_KP8,
        KEY_KP9,
        KEY_KP4,
        KEY_KP5,
        KEY_KP6,
        KEY_KP1,
        KEY_KP2,
        KEY_KP3,
        KEY_KP0,
        KEY_KPADD,
        KEY_KPSUBTRACT,
        KEY_KPMULTIPLY,
        KEY_KPDIVIDE,
        KEY_KPDECIMAL,
    ] {
        broker.tap(code);
    }
    let expected_keypad_on = b"7894561230+-*/.".to_vec();
    wait_terminal_suffix(
        &mut term,
        before_keypad,
        &expected_keypad_on,
        "keypad NumLock-on bytes",
    );
    // Toggle Num Lock off through the key + broker modifier state.
    broker.key(KEY_NUMLOCK, true);
    broker.key(KEY_NUMLOCK, false);
    broker.modifiers(0, 0, 0, 0);
    let before_nav = terminal_rx_bytes(&term.proof).len();
    for code in [
        KEY_KP7, KEY_KP8, KEY_KP4, KEY_KP6, KEY_KP1, KEY_KP2, KEY_KP0,
    ] {
        broker.tap(code);
    }
    let expected_keypad_nav = [
        b"\x1b[H".as_slice(),
        b"\x1b[A",
        b"\x1b[D",
        b"\x1b[C",
        b"\x1b[F",
        b"\x1b[B",
        b"\x1b[2~",
    ]
    .concat();
    wait_terminal_suffix(
        &mut term,
        before_nav,
        &expected_keypad_nav,
        "keypad NumLock-off navigation bytes",
    );
    // Toggle Num Lock back on and prove digits again.
    broker.key(KEY_NUMLOCK, true);
    broker.key(KEY_NUMLOCK, false);
    broker.modifiers(0, 0, MOD_NUMLOCK, 0);
    let before_reon = terminal_rx_bytes(&term.proof).len();
    for code in [KEY_KP7, KEY_KP8, KEY_KP9, KEY_KP4] {
        broker.tap(code);
    }
    let expected_keypad_reon = b"7894".to_vec();
    wait_terminal_suffix(
        &mut term,
        before_reon,
        &expected_keypad_reon,
        "keypad NumLock re-enabled bytes",
    );
    broker.modifiers(0, 0, 0, 0);
    lines.push(format!(
        "scenario=numeric_keypad result=PASS claim=pikes_only app=foot-{foot_version} default_numlock=on numlock_on_hex=[{}] numlock_off_nav_hex=[{}] numlock_reon_hex=[{}] oracle=pty_exact_bytes ms={}",
        hex_bytes(&expected_keypad_on),
        hex_bytes(&expected_keypad_nav),
        hex_bytes(&expected_keypad_reon),
        t_apps.elapsed().as_millis()
    ));

    // International layouts: de/fr install, exact Unicode, restore US.
    let t_layout = Instant::now();
    focus_app(&sess, GTK_APP_ID);
    wait_quiet(&sess, "focus GTK layout");
    wait_focus(&sess, &gtk_key, "GTK focus before de");
    let st = install_keymap(
        &mut broker,
        &sess,
        &de_text,
        3,
        2,
        "install compiled de keymap",
    );
    assert_eq!(st["keyboard_focus"], gtk_key, "de switch lost focus");
    wait_oracle_keymap(&mut oracle, 3, &de_text, "oracle de keymap");
    assert!(sess.ctl("omarchy-state").contains("keymap_layout=de\n"));
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear on de");
    for code in [KEY_DE_U_UMLAUT, KEY_B, KEY_E, KEY_R] {
        broker.tap(code);
    }
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=über",
        LOG_T,
        "German umlaut typing",
    );
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear before umlauts");
    for code in [KEY_DE_A_UMLAUT, KEY_DE_O_UMLAUT, KEY_DE_U_UMLAUT, KEY_DE_SS] {
        broker.tap(code);
    }
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=äöüß",
        LOG_T,
        "German UTF-8 typing",
    );
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear before AltGr");
    broker.with_modifiers(KEY_RIGHTALT, MOD_ALTGR, &[KEY_Q]);
    broker.with_modifiers(KEY_RIGHTALT, MOD_ALTGR, &[KEY_E]);
    wait_last_prefix(&mut gtk, "entry=", "entry=@€", LOG_T, "AltGr @ and €");
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear after de");

    let st = install_keymap(
        &mut broker,
        &sess,
        &fr_text,
        4,
        3,
        "install compiled fr keymap",
    );
    assert_eq!(st["keyboard_focus"], gtk_key, "fr switch lost focus");
    wait_oracle_keymap(&mut oracle, 4, &fr_text, "oracle fr keymap");
    assert!(sess.ctl("omarchy-state").contains("keymap_layout=fr\n"));
    clear_entry_with(&mut broker, &mut gtk, "entry=", KEY_Q, "GTK clear on fr");
    broker.tap(KEY_FR_2);
    broker.tap(KEY_FR_0);
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=éà",
        LOG_T,
        "French accented typing",
    );
    clear_entry_with(&mut broker, &mut gtk, "entry=", KEY_Q, "GTK clear after fr");

    let st = install_keymap(
        &mut broker,
        &sess,
        &default_text,
        5,
        4,
        "restore default US keymap",
    );
    assert_eq!(st["keyboard_focus"], gtk_key, "restore lost focus");
    wait_oracle_keymap(&mut oracle, 5, &default_text, "oracle restored keymap");
    assert!(sess.ctl("omarchy-state").contains("keymap_layout=us\n"));
    assert_eq!(
        oracle.keymaps()[4].bytes,
        default_bytes,
        "restored default descriptor bytes"
    );
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear on restored US");
    broker.tap(KEY_Y);
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=y",
        LOG_T,
        "US typing after restore",
    );
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear after restore");
    gtk.assert_alive("layout international");
    lines.push(format!(
        "scenario=layout_international result=PASS claim=pikes_only de=typed_umlauts_ss_AltGr_at_euro fr=typed_eacute_agrave us_restored=typed_y keymap_generation=1->5 oracle_bytes_match=true focus_retained=true ms={}",
        t_layout.elapsed().as_millis()
    ));

    // Agent text input via real `pikes control input text` under US/de/fr.
    let t_text = Instant::now();
    let (text_session, _) = session_and_layout(&sess);
    let text_payloads = ["yz r@example.com {a}/b-c", "ß ü @ €", "a\"b\\c{}/[]<>@€😀"];
    let mut text_generation = status_u64(&sess.status(), "keymap_generation");
    let mut text_installs = status_u64(&sess.status(), "keymap_installs");
    let mut oracle_count = 5usize;
    for (layout, keymap_text, select_key, probe_key, probe_char) in [
        ("us", &us_text, KEY_A, KEY_A, "a"),
        ("de", &de_text, KEY_A, KEY_DE_U_UMLAUT, "ü"),
        ("fr", &fr_text, KEY_Q, KEY_FR_2, "é"),
    ] {
        text_generation += 1;
        text_installs += 1;
        oracle_count += 1;
        let st = install_keymap(
            &mut broker,
            &sess,
            keymap_text,
            text_generation,
            text_installs,
            &format!("install {layout} keymap for text injection"),
        );
        let text_keymap_generation = st["keymap_generation"].clone();
        wait_oracle_keymap(
            &mut oracle,
            oracle_count,
            keymap_text,
            &format!("oracle {layout} keymap for text"),
        );
        let oracle_keymap_count = oracle.keymaps().len();

        click_entry(&mut broker, &sess, GTK_APP_ID);
        wait_quiet(&sess, "focus GTK text injection");
        clear_entry_with(
            &mut broker,
            &mut gtk,
            "entry=",
            select_key,
            &format!("GTK clear before {layout} text"),
        );
        for payload in text_payloads {
            inject_text_ok(&sess, gtk_id, &text_session, payload);
            let expected = format!("entry={}", escaped_log(payload));
            wait_last_prefix(
                &mut gtk,
                "entry=",
                &expected,
                LOG_T,
                &format!("GTK {layout} text"),
            );
            clear_entry_with(
                &mut broker,
                &mut gtk,
                "entry=",
                select_key,
                &format!("GTK clear after {layout} text"),
            );
        }
        broker.tap(probe_key);
        wait_last_prefix(
            &mut gtk,
            "entry=",
            &format!("entry={probe_char}"),
            LOG_T,
            &format!("GTK {layout} physical layout probe"),
        );
        clear_entry_with(
            &mut broker,
            &mut gtk,
            "entry=",
            select_key,
            &format!("GTK clear {layout} probe"),
        );

        click_entry(&mut broker, &sess, QT_APP_ID);
        wait_quiet(&sess, "focus Qt text injection");
        clear_entry_with(
            &mut broker,
            &mut qt,
            "qt-entry=",
            select_key,
            &format!("Qt clear before {layout} text"),
        );
        let qt_payload = "ß ü @ €";
        inject_text_ok(&sess, qt_id, &text_session, qt_payload);
        wait_last_prefix(
            &mut qt,
            "qt-entry=",
            &format!("qt-entry={}", escaped_log(qt_payload)),
            LOG_T,
            &format!("Qt {layout} text"),
        );
        clear_entry_with(
            &mut broker,
            &mut qt,
            "qt-entry=",
            select_key,
            &format!("Qt clear after {layout} text"),
        );
        broker.tap(probe_key);
        wait_last_prefix(
            &mut qt,
            "qt-entry=",
            &format!("qt-entry={probe_char}"),
            LOG_T,
            &format!("Qt {layout} physical layout probe"),
        );
        clear_entry_with(
            &mut broker,
            &mut qt,
            "qt-entry=",
            select_key,
            &format!("Qt clear {layout} probe"),
        );

        focus_app(&sess, "foot");
        wait_quiet(&sess, "focus foot text injection");
        wait_focus(&sess, &term_key, "foot text focus");
        let before = terminal_rx_bytes(&term.proof).len();
        let foot_payload = "ß ü @ €";
        inject_text_ok(&sess, term_id, &text_session, foot_payload);
        wait_terminal_suffix(
            &mut term,
            before,
            foot_payload.as_bytes(),
            &format!("foot {layout} text injection"),
        );
        assert_eq!(sess.status()["keys_down"], "0");
        assert_eq!(sess.status()["modifiers_active"], "0");
        assert_eq!(sess.status()["keymap_generation"], text_keymap_generation);
        assert_eq!(
            oracle.keymaps().len(),
            oracle_keymap_count,
            "temporary text keymap must be scoped to focused client"
        );
        gtk.assert_alive("layout-independent GTK text");
        qt.assert_alive("layout-independent Qt text");
        term.assert_alive("layout-independent foot text");

        click_entry(&mut broker, &sess, GTK_MULTILINE_APP_ID);
        wait_quiet(&sess, "focus GTK multiline text injection");
        let multiline_payload = "line1 ß ü @ €\nline2\t{a}/b-c\nend 😀";
        inject_text_ok(&sess, multi_id, &text_session, multiline_payload);
        wait_last_prefix(
            &mut gtk_multi,
            "ml=",
            &format!("ml={}", escaped_log(multiline_payload)),
            LOG_T,
            &format!("GTK multiline {layout} text"),
        );
        clear_entry_with(
            &mut broker,
            &mut gtk_multi,
            "ml=",
            select_key,
            &format!("GTK multiline clear after {layout}"),
        );
        let wide_payload: String = (0..130u32)
            .map(|index| char::from_u32(0x0400 + index).expect("multi-phase symbol"))
            .collect();
        inject_text_ok(&sess, multi_id, &text_session, &wide_payload);
        wait_last_prefix(
            &mut gtk_multi,
            "ml=",
            &format!("ml={}", escaped_log(&wide_payload)),
            LOG_T,
            &format!("GTK multi-phase {layout} text"),
        );
        clear_entry_with(
            &mut broker,
            &mut gtk_multi,
            "ml=",
            select_key,
            &format!("GTK multi-phase clear {layout}"),
        );
        assert_eq!(sess.status()["keys_down"], "0");
        assert_eq!(sess.status()["modifiers_active"], "0");
        gtk_multi.assert_alive("layout-independent GTK multiline text");
    }
    gtk_multi.terminate();
    // Restore default US keymap for physical input after injection.
    text_generation += 1;
    text_installs += 1;
    oracle_count += 1;
    install_keymap(
        &mut broker,
        &sess,
        &default_text,
        text_generation,
        text_installs,
        "restore default keymap after agent text",
    );
    wait_oracle_keymap(
        &mut oracle,
        oracle_count,
        &default_text,
        "oracle default keymap after agent text",
    );
    lines.push(format!(
        "scenario=agent_text_input result=PASS claim=pikes_only layouts=us,de,fr payloads=3 multiline=true multi_phase=130 apps=gtk3-{gtk_version},gtk3-multiline-{gtk_version},qt6-{qt_version},foot-{foot_version} keymap_restored=true physical_layout_probe=true oracle_scope=true ms={}",
        t_text.elapsed().as_millis()
    ));

    // --- A1b: pinned Omarchy universal clipboard callbacks + key_state ---
    let t_clip = Instant::now();
    click_entry(&mut broker, &sess, GTK_APP_ID);
    wait_quiet(&sess, "working-day GTK focus for universal clipboard");
    wait_focus(&sess, &gtk_key, "working-day GTK focus for shortcut");
    clear_entry(
        &mut broker,
        &mut gtk,
        "entry=",
        "GTK clear before working-day universal clipboard",
    );
    for code in [KEY_H, KEY_E, KEY_L, KEY_L, KEY_O] {
        broker.tap(code);
    }
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=hello",
        LOG_T,
        "GTK hello before working-day universal copy",
    );
    broker.with_modifiers(KEY_LEFTMETA, MOD_SUPER, &[KEY_A]);
    wait_log_contains(
        &lua_log,
        "mods=4 keycode=30 state=up",
        "working-day SUPER+A synthetic Ctrl+A",
    );
    sess.wait_status(
        |s| {
            s.get("adapter_key_pending") == Some(&"0".to_string())
                && s.get("adapter_key_queued")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= 2)
        },
        T,
        "working-day SUPER+A released",
    );
    broker.with_modifiers(KEY_LEFTMETA, MOD_SUPER, &[KEY_C]);
    wait_log_contains(
        &lua_log,
        "mods=4 keycode=46 state=up",
        "working-day SUPER+C synthetic Ctrl+C",
    );
    sess.wait_status(
        |s| {
            s.get("adapter_key_pending") == Some(&"0".to_string())
                && s.get("adapter_key_queued")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= 4)
        },
        T,
        "working-day SUPER+C released",
    );
    wait_wl_paste(
        &sess,
        &wl_paste,
        "hello",
        "working-day wl-paste observes GTK copy",
    );
    wl_copy_ok(&sess, &wl_copy, "day-paste");
    clear_entry(
        &mut broker,
        &mut gtk,
        "entry=",
        "GTK clear before working-day universal paste",
    );
    broker.with_modifiers(KEY_LEFTMETA, MOD_SUPER, &[KEY_V]);
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=day-paste",
        LOG_T,
        "GTK receives wl-copy sentinel via working-day SUPER+V",
    );
    wait_log_contains(
        &lua_log,
        "mods=4 keycode=47 state=up",
        "working-day SUPER+V synthetic Ctrl+V released",
    );
    sess.wait_status(
        |s| {
            s.get("adapter_key_pending") == Some(&"0".to_string())
                && s.get("adapter_key_queued")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= 6)
        },
        T,
        "working-day SUPER+V released",
    );
    broker.tap(KEY_X);
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=day-pastex",
        LOG_T,
        "working-day physical typing after universal paste",
    );
    wl_copy_ok(&sess, &wl_copy, "day-terminal");
    focus_app(&sess, "foot");
    wait_quiet(&sess, "working-day foot focus for universal paste");
    wait_focus(&sess, &term_key, "working-day foot focus for clipboard");
    let foot_clip_start = terminal_rx_bytes(&term.proof).len();
    broker.with_modifiers(KEY_LEFTMETA, MOD_SUPER, &[KEY_V]);
    wait_log_contains(
        &lua_log,
        "mods=5 keycode=47 state=up",
        "working-day terminal synthetic Ctrl+Shift+V",
    );
    sess.wait_status(
        |s| {
            s.get("adapter_key_pending") == Some(&"0".to_string())
                && s.get("adapter_key_queued")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= 8)
        },
        T,
        "working-day terminal SUPER+V released",
    );
    wait_terminal_suffix(
        &mut term,
        foot_clip_start,
        b"day-terminal",
        "working-day foot receives universal paste bytes",
    );
    broker.tap(KEY_Q);
    wait_terminal_suffix(
        &mut term,
        foot_clip_start,
        b"day-terminalq",
        "working-day physical typing after terminal universal paste",
    );
    let clipboard_status = sess.wait_status(
        |s| {
            s.get("adapter_key_pending") == Some(&"0".to_string())
                && s.get("adapter_key_queued")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= 8)
        },
        T,
        "working-day universal clipboard state released",
    );
    assert_eq!(clipboard_status["keys_down"], "0");
    assert_eq!(clipboard_status["modifiers_active"], "0");
    assert_eq!(clipboard_status["bindings_records"], "242");
    assert_eq!(clipboard_status["bindings_aliases"], "95");
    let lua_clip_log = fs::read_to_string(&lua_log).unwrap_or_default();
    for needle in [
        "mods=4 keycode=30 state=down",
        "mods=4 keycode=30 state=up",
        "mods=4 keycode=46 state=down",
        "mods=4 keycode=46 state=up",
        "mods=4 keycode=47 state=down",
        "mods=4 keycode=47 state=up",
        "mods=5 keycode=47 state=down",
        "mods=5 keycode=47 state=up",
    ] {
        assert!(
            lua_clip_log.lines().any(|line| line.contains(needle)),
            "working-day Lua log missing {needle:?}: {}",
            bounded(&lua_clip_log)
        );
    }
    assert!(lua_clip_log.contains("event callback_dispatch"));
    assert!(lua_clip_log.contains("status=ok"));
    gtk.assert_alive("working-day universal clipboard gtk");
    term.assert_alive("working-day universal clipboard foot");
    lines.push(format!(
        "scenario=universal_clipboard result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 gtk=gtk3-{gtk_version} gtk_copy_wl_paste=hello gtk_paste_entry=day-paste terminal=foot-{foot_version} terminal_paste_bytes=day-terminal key_state_ops=8 no_stuck_modifiers=true physical_typing_after=true ms={}",
        t_clip.elapsed().as_millis()
    ));

    // Terminate editing apps; keep Session A for WM/lock/recovery.
    term.terminate();
    qt.terminate();
    gtk.terminate();
    wait_until(
        || {
            let ws = inspect_workspace(&sess);
            array_field(&ws, "windows").is_empty()
        },
        T,
        "editing apps retired",
    )
    .expect("editing apps retired");
    wait_quiet(&sess, "post-editing quiet");
    ctl_ok(&sess, "omarchy-workspace 1");
    sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "workspace 1 before WM working day",
    );

    // --- A2: window-management working day with two real foot terminals ---
    let t_wm = Instant::now();
    let mut foot_a = spawn_terminal_keys(&sess, &terminal_bin, "wm-foot-a");
    wait_terminal_ready(&mut foot_a, APP_T);
    wait_until(
        || {
            let ws = inspect_workspace(&sess);
            array_field(&ws, "windows")
                .iter()
                .filter(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("foot"))
                .count()
                == 1
        },
        APP_T,
        "first wm foot mapped",
    )
    .expect("first wm foot mapped");
    let first_key = {
        let ws = inspect_workspace(&sess);
        array_field(&ws, "windows")
            .iter()
            .find(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("foot"))
            .map(|w| str_field(w, "key").to_string())
            .expect("first foot key")
    };
    let mut foot_b = spawn_terminal_keys(&sess, &terminal_bin, "wm-foot-b");
    wait_terminal_ready(&mut foot_b, APP_T);
    wait_until(
        || {
            let ws = inspect_workspace(&sess);
            array_field(&ws, "windows")
                .iter()
                .filter(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("foot"))
                .count()
                == 2
        },
        APP_T,
        "two wm foot windows",
    )
    .expect("two wm foot windows mapped");
    let geometry = |s: &BTreeMap<String, String>| {
        parse_wm_layout(s).ok().is_some_and(|l| {
            l.iter().filter(|e| e.visible).count() == 2
                && l.iter().any(|e| {
                    e.x == 12 && e.y == 12 && e.tile_w == 141 && e.tile_h == 216 && !e.focused
                })
                && l.iter().any(|e| {
                    e.x == 167 && e.y == 12 && e.tile_w == 141 && e.tile_h == 216 && e.focused
                })
        })
    };
    sess.wait_status(geometry, T, "two foot tiled layout");
    let layout = parse_wm_layout(&sess.status()).unwrap();
    let keys = visible_keys(&layout);
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0], first_key, "first spawned foot must be first tiled");
    let second_key = keys[1].clone();
    assert_eq!(layout.iter().find(|e| e.focused).unwrap().key(), second_key);
    assert_focus_invariants(&sess, "two tiled foot windows");

    // --- Stock pointer focus: hover (follow_mouse=1), click, floating, drag,
    // lock refusal and worker-SIGKILL preservation with real typed bytes. ---
    let t_pointer = Instant::now();
    let a_focus_st = sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key) && s.get("keyboard_focus") == Some(&second_key),
        T,
        "tiled focus baseline",
    );
    assert_eq!(a_focus_st["wm_focus"], second_key);
    let a_len = terminal_rx_bytes(&foot_a.proof).len();
    let b_len = terminal_rx_bytes(&foot_b.proof).len();
    // Hover into the left tiled window moves authoritative WM focus.
    broker.pointer_move(40, 120);
    let hover_a = sess.wait_status(
        |s| s.get("wm_focus") == Some(&first_key) && s.get("keyboard_focus") == Some(&first_key),
        T,
        "hover focus first tiled foot",
    );
    assert_eq!(hover_a["keyboard_focus"], first_key);
    let inspected = assert_focus_invariants(&sess, "hover focus first tiled foot");
    assert!(bool_field(window_by_key(&inspected, &first_key), "focused"));
    assert!(bool_field(
        window_by_key(&inspected, &first_key),
        "remembered_focus"
    ));
    broker.tap(KEY_A);
    wait_terminal_suffix(&mut foot_a, a_len, b"a", "hover focus typed byte a");
    assert_eq!(
        terminal_rx_bytes(&foot_b.proof).len(),
        b_len,
        "hover focus leaked bytes to other foot"
    );
    // Hover into the right tiled window switches focus and key routing.
    let a_len = terminal_rx_bytes(&foot_a.proof).len();
    let b_len = terminal_rx_bytes(&foot_b.proof).len();
    broker.pointer_move(220, 120);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key) && s.get("keyboard_focus") == Some(&second_key),
        T,
        "hover focus second tiled foot",
    );
    broker.tap(KEY_B);
    wait_terminal_suffix(&mut foot_b, b_len, b"b", "hover focus typed byte b");
    assert_eq!(terminal_rx_bytes(&foot_a.proof).len(), a_len);
    // Click focus without pointer motion: keyboard focus changes away while
    // the pointer stays over the right window, then a press focuses it again.
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&first_key) && s.get("keyboard_focus") == Some(&first_key),
        T,
        "keyboard focus left while pointer stays right",
    );
    broker.send(&format!("pointer-button {BTN_LEFT} pressed"));
    broker.send(&format!("pointer-button {BTN_LEFT} released"));
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key) && s.get("keyboard_focus") == Some(&second_key),
        T,
        "click focus right tiled foot without motion",
    );
    let b_len = terminal_rx_bytes(&foot_b.proof).len();
    let a_len = terminal_rx_bytes(&foot_a.proof).len();
    broker.tap(KEY_C);
    wait_terminal_suffix(&mut foot_b, b_len, b"c", "click focus typed byte c");
    assert_eq!(terminal_rx_bytes(&foot_a.proof).len(), a_len);
    assert_focus_invariants(&sess, "click focus right tiled foot");
    // Held button/drag suppresses follow-mouse focus changes.
    broker.send(&format!("pointer-button {BTN_LEFT} pressed"));
    broker.pointer_move(40, 120);
    let dragged = sess.wait_status(
        |s| {
            s.get("pointer_buttons").is_some_and(|v| v == "1")
                && s.get("wm_focus") == Some(&second_key)
                && s.get("keyboard_focus") == Some(&second_key)
        },
        T,
        "drag keeps pointer focus",
    );
    assert_eq!(dragged["pointer_buttons"], "1");
    broker.send(&format!("pointer-button {BTN_LEFT} released"));
    // D245/D257: tiled pointer drag splits/reorders through the dwindle tree
    // (two-window split matches the old equal split) and tiled pointer resize
    // adjusts the deepest split ratio; no temporary float.
    let tiled_layout = |sess: &SessionProc| -> Vec<(String, i32, i32, u32, u32)> {
        parse_wm_layout(&sess.status())
            .expect("parse tiled layout")
            .into_iter()
            .filter(|e| e.visible)
            .map(|e| (e.key(), e.x, e.y, e.tile_w, e.tile_h))
            .collect()
    };
    let tiled_before = tiled_layout(&sess);
    // Drag that releases on the source tile has no drop target and is unchanged.
    broker.pointer_move(40, 120);
    broker.key(KEY_LEFTMETA, true);
    broker.modifiers(MOD_SUPER, 0, 0, 0);
    broker.pointer_button(BTN_LEFT, true);
    broker.pointer_move(70, 130);
    broker.pointer_button(BTN_LEFT, false);
    broker.key(KEY_LEFTMETA, false);
    broker.modifiers(0, 0, 0, 0);
    wait_quiet(&sess, "tiled drag without drop target quiet");
    assert_eq!(tiled_layout(&sess), tiled_before);
    // Drag the left tile onto the right tile and release: atomic split
    // insertion (equal two-window split).
    broker.pointer_move(40, 120);
    broker.key(KEY_LEFTMETA, true);
    broker.modifiers(MOD_SUPER, 0, 0, 0);
    broker.pointer_button(BTN_LEFT, true);
    broker.pointer_move(220, 120);
    broker.pointer_button(BTN_LEFT, false);
    broker.key(KEY_LEFTMETA, false);
    broker.modifiers(0, 0, 0, 0);
    let swapped = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                let visible: Vec<_> = l.iter().filter(|e| e.visible).collect();
                visible.len() == 2
                    && visible.iter().any(|e| {
                        e.key() == first_key
                            && e.x == 167
                            && e.y == 12
                            && e.tile_w == 141
                            && e.tile_h == 216
                    })
                    && visible.iter().any(|e| {
                        e.key() == second_key
                            && e.x == 12
                            && e.y == 12
                            && e.tile_w == 141
                            && e.tile_h == 216
                    })
            })
        },
        T,
        "tiled drag splits foot tiles",
    );
    assert_eq!(swapped["pointer_buttons"], "0");
    // Drag it back to restore the baseline layout.
    broker.pointer_move(220, 120);
    broker.key(KEY_LEFTMETA, true);
    broker.modifiers(MOD_SUPER, 0, 0, 0);
    broker.pointer_button(BTN_LEFT, true);
    broker.pointer_move(40, 120);
    broker.pointer_button(BTN_LEFT, false);
    broker.key(KEY_LEFTMETA, false);
    broker.modifiers(0, 0, 0, 0);
    wait_until(
        || tiled_layout(&sess) == tiled_before,
        T,
        "tiled drag split restored",
    )
    .expect("tiled split restore");
    // Tiled pointer resize adjusts the deepest horizontal split by +20 then -20.
    broker.pointer_move(220, 120);
    broker.key(KEY_LEFTMETA, true);
    broker.modifiers(MOD_SUPER, 0, 0, 0);
    broker.pointer_button(BTN_RIGHT, true);
    broker.pointer_move(240, 140);
    broker.pointer_button(BTN_RIGHT, false);
    broker.key(KEY_LEFTMETA, false);
    broker.modifiers(0, 0, 0, 0);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                let visible: Vec<_> = l.iter().filter(|e| e.visible).collect();
                visible.len() == 2
                    && visible.iter().any(|e| {
                        e.key() == first_key
                            && e.x == 12
                            && e.y == 12
                            && e.tile_w == 161
                            && e.tile_h == 216
                    })
                    && visible.iter().any(|e| {
                        e.key() == second_key
                            && e.x == 187
                            && e.y == 12
                            && e.tile_w == 121
                            && e.tile_h == 216
                    })
            })
        },
        T,
        "tiled pointer resize adjusts split ratio",
    );
    broker.pointer_move(240, 140);
    broker.key(KEY_LEFTMETA, true);
    broker.modifiers(MOD_SUPER, 0, 0, 0);
    broker.pointer_button(BTN_RIGHT, true);
    broker.pointer_move(220, 120);
    broker.pointer_button(BTN_RIGHT, false);
    broker.key(KEY_LEFTMETA, false);
    broker.modifiers(0, 0, 0, 0);
    wait_until(
        || tiled_layout(&sess) == tiled_before,
        T,
        "tiled pointer resize restored",
    )
    .expect("tiled resize restore");
    wait_quiet(&sess, "tiled pointer reorder and resize quiet");
    assert_eq!(tiled_layout(&sess), tiled_before);
    assert_eq!(sess.status()["pointer_buttons"], "0");
    // Floating window focus: float the right foot, then click/hover both the
    // visible tiled strip and the floating window above it.
    let second_id = u64_field(
        window_by_key(&inspect_workspace(&sess), &second_key),
        "window_id",
    );
    ctl_ok(&sess, &format!("omarchy-toggle-float {second_id}"));
    wait_until(
        || {
            let ws = inspect_workspace(&sess);
            bool_field(window_by_key(&ws, &second_key), "floating")
        },
        T,
        "right foot floating",
    )
    .expect("right foot floating");
    broker.pointer_move(25, 120);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&first_key) && s.get("keyboard_focus") == Some(&first_key),
        T,
        "hover tiled strip beside floating window",
    );
    broker.pointer_move(160, 120);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key) && s.get("keyboard_focus") == Some(&second_key),
        T,
        "hover floating window",
    );
    broker.send(&format!("pointer-button {BTN_LEFT} pressed"));
    broker.send(&format!("pointer-button {BTN_LEFT} released"));
    let b_len = terminal_rx_bytes(&foot_b.proof).len();
    broker.tap(KEY_D);
    wait_terminal_suffix(&mut foot_b, b_len, b"d", "floating click typed byte d");
    assert_focus_invariants(&sess, "floating click focus");

    // --- D227: pinned SUPER+mouse:272/273 interactive drag/resize, border
    // grab area (resize_on_border=true, extend=8, border=2), inside-window right
    // press, modifier mismatch, lock cancellation and worker SIGKILL mid-drag.
    let inner_for = |sess: &SessionProc, key: &str| -> (i32, i32, u32, u32) {
        let status = sess.status();
        let entry = parse_wm_layout(&status)
            .expect("parse layout")
            .into_iter()
            .find(|e| e.key() == key && e.visible)
            .unwrap_or_else(|| panic!("visible {key} missing from layout"));
        (entry.x, entry.y, entry.tile_w, entry.tile_h)
    };
    let wait_inner = |sess: &SessionProc, key: &str, expected: (i32, i32, u32, u32), what: &str| {
        let key = key.to_string();
        sess.wait_status(
            move |s| {
                parse_wm_layout(s).is_ok_and(|l| {
                    l.iter()
                        .any(|e| e.key() == key && (e.x, e.y, e.tile_w, e.tile_h) == expected)
                })
            },
            T,
            what,
        );
    };
    let border = status_u64(&sess.status(), "wm_border_size") as i32;
    assert_eq!(border, 2, "pinned border size");
    let (fx, fy, fw, fh) = inner_for(&sess, &second_key);
    let pre_drag_pixels = sess.read_output().expect("pre-drag output").1;
    let drag_start = (fx + fw as i32 / 2, fy + fh as i32 / 2);
    broker.pointer_move(drag_start.0, drag_start.1);
    broker.key(KEY_LEFTMETA, true);
    broker.modifiers(MOD_SUPER, 0, 0, 0);
    broker.pointer_button(BTN_LEFT, true);
    broker.pointer_move(drag_start.0 + 16, drag_start.1 - 16);
    wait_inner(
        &sess,
        &second_key,
        (fx + 16, fy - 16, fw, fh),
        "SUPER+left drag moves floating foot",
    );
    assert_eq!(sess.status()["pointer_buttons"], "1");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixels != pre_drag_pixels)
        },
        T,
        "dragged floating foot changes output pixels",
    )
    .expect("dragged floating foot pixel oracle");
    broker.pointer_button(BTN_LEFT, false);
    broker.key(KEY_LEFTMETA, false);
    broker.modifiers(0, 0, 0, 0);
    wait_inner(
        &sess,
        &second_key,
        (fx + 16, fy - 16, fw, fh),
        "drag release commits exact floating rect",
    );
    sess.wait_status(
        |s| s.get("pointer_buttons").is_some_and(|v| v == "0"),
        T,
        "drag release clears held pointer button",
    );
    let (fx2, fy2) = (fx + 16, fy - 16);
    let (ow, oh) = (fw + border as u32 * 2, fh + border as u32 * 2);
    let (ox, oy) = (fx2 - border, fy2 - border);
    let border_x = ox + ow as i32 + 3;
    let border_y = oy + oh as i32 / 2 + 10;
    broker.pointer_move(border_x, border_y);
    broker.pointer_button(BTN_RIGHT, true);
    broker.pointer_move(border_x + 10, border_y + 10);
    wait_inner(
        &sess,
        &second_key,
        (fx2, fy2, fw + 10, fh + 10),
        "right border press inside extended grab area resizes floating foot",
    );
    assert_eq!(sess.status()["pointer_buttons"], "1");
    broker.pointer_button(BTN_RIGHT, false);
    wait_inner(
        &sess,
        &second_key,
        (fx2, fy2, fw + 10, fh + 10),
        "border resize release commits exact rect",
    );
    sess.wait_status(
        |s| s.get("pointer_buttons").is_some_and(|v| v == "0"),
        T,
        "border resize release clears held pointer button",
    );
    let (rx, ry, rw, rh) = (fx2, fy2, fw + 10, fh + 10);
    let inside_x = rx + rw as i32 / 2;
    let inside_y = ry + rh as i32 / 2;
    broker.pointer_move(inside_x, inside_y);
    broker.pointer_button(BTN_RIGHT, true);
    broker.pointer_move(inside_x + 15, inside_y + 15);
    broker.pointer_button(BTN_RIGHT, false);
    wait_inner(
        &sess,
        &second_key,
        (rx, ry, rw, rh),
        "inside-window right press does not resize under border-only policy",
    );
    // Plain left click (modifier mismatch for the stock SUPER chords) still
    // focuses and never moves geometry.
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&first_key),
        T,
        "focus moved away before plain left click",
    );
    broker.pointer_move(inside_x, inside_y);
    broker.pointer_button(BTN_LEFT, true);
    broker.pointer_move(inside_x + 12, inside_y + 12);
    broker.pointer_button(BTN_LEFT, false);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key) && s.get("keyboard_focus") == Some(&second_key),
        T,
        "plain left click focuses floating foot",
    );
    wait_inner(
        &sess,
        &second_key,
        (rx, ry, rw, rh),
        "plain left click with modifier mismatch never drags",
    );
    // Lock during an active drag cancels motion at the last committed rect and
    // leaves no stuck held button after release.
    let lock_drag_start = (rx + 40, ry + 40);
    broker.pointer_move(lock_drag_start.0, lock_drag_start.1);
    broker.key(KEY_LEFTMETA, true);
    broker.modifiers(MOD_SUPER, 0, 0, 0);
    broker.pointer_button(BTN_LEFT, true);
    broker.pointer_move(lock_drag_start.0 - 5, lock_drag_start.1 + 5);
    wait_inner(
        &sess,
        &second_key,
        (rx - 5, ry + 5, rw, rh),
        "drag before lock commits rect",
    );
    let mut mid_drag_lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("mid-drag lock fixture");
    mid_drag_lock
        .lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("mid-drag lock commit");
    mid_drag_lock.wait_locked(T).expect("mid-drag lock event");
    let locked_mid = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        "mid-drag lock active",
    );
    assert_ne!(locked_mid["keyboard_focus"], second_key);
    broker.pointer_move(lock_drag_start.0 + 10, lock_drag_start.1 + 10);
    broker.pointer_button(BTN_LEFT, false);
    broker.key(KEY_LEFTMETA, false);
    broker.modifiers(0, 0, 0, 0);
    wait_quiet(&sess, "mid-drag lock quiet");
    let locked_after_mid = sess.status();
    assert_eq!(locked_after_mid["lock_phase"], "locked");
    assert_eq!(locked_after_mid["pointer_buttons"], "0");
    wait_inner(
        &sess,
        &second_key,
        (rx - 5, ry + 5, rw, rh),
        "lock cancels drag at last committed rect",
    );
    mid_drag_lock.unlock_and_destroy().expect("mid-drag unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("wm_focus") == Some(&second_key)
                && s.get("keyboard_focus") == Some(&second_key)
        },
        T,
        "mid-drag unlock restores floating focus",
    );
    // Worker SIGKILL during an active drag preserves the committed rect,
    // resumes the drag after recovery and leaves subsequent pointer input sane.
    let (lx, ly) = (rx - 5, ry + 5);
    let kill_drag_start = (lx + 40, ly + 40);
    broker.pointer_move(kill_drag_start.0, kill_drag_start.1);
    broker.key(KEY_LEFTMETA, true);
    broker.modifiers(MOD_SUPER, 0, 0, 0);
    broker.pointer_button(BTN_LEFT, true);
    broker.pointer_move(kill_drag_start.0 + 8, kill_drag_start.1 - 8);
    wait_inner(
        &sess,
        &second_key,
        (lx + 8, ly - 8, rw, rh),
        "drag before worker kill commits rect",
    );
    let pre_kill_drag = wait_quiet(&sess, "pre drag worker kill quiet");
    let drag_epoch = status_u64(&pre_kill_drag, "epoch");
    let drag_pid = pre_kill_drag["worker_pid"].clone();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(drag_epoch + 1, T);
    let drag_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("pointer_buttons").is_some_and(|v| v == "1")
        },
        T,
        "worker recovered during drag",
    );
    assert_ne!(drag_recovered["worker_pid"], drag_pid);
    wait_inner(
        &sess,
        &second_key,
        (lx + 8, ly - 8, rw, rh),
        "worker kill preserves drag geometry",
    );
    broker.pointer_move(kill_drag_start.0 + 20, kill_drag_start.1 - 20);
    wait_inner(
        &sess,
        &second_key,
        (lx + 20, ly - 20, rw, rh),
        "drag continues after worker recovery",
    );
    broker.pointer_button(BTN_LEFT, false);
    broker.key(KEY_LEFTMETA, false);
    broker.modifiers(0, 0, 0, 0);
    wait_inner(
        &sess,
        &second_key,
        (lx + 20, ly - 20, rw, rh),
        "drag release after worker recovery commits rect",
    );
    broker.pointer_click(lx + 60, ly + 20);
    sess.wait_status(
        |s| {
            s.get("pointer_focus") == Some(&second_key)
                && s.get("pointer_buttons").is_some_and(|v| v == "0")
        },
        T,
        "subsequent pointer works after recovery drag",
    );
    wait_inner(
        &sess,
        &second_key,
        (lx + 20, ly - 20, rw, rh),
        "post-recovery pointer never moves geometry",
    );
    assert_focus_invariants(&sess, "post-recovery floating drag");
    ctl_ok(&sess, &format!("omarchy-toggle-float {second_id}"));
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                    && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
                    && s.get("wm_focus") == Some(&second_key)
            })
        },
        T,
        "floating off restores tiled focus",
    );
    // Locked pointer motion/click cannot move focus or deliver app bytes.
    let a_len = terminal_rx_bytes(&foot_a.proof).len();
    let b_len = terminal_rx_bytes(&foot_b.proof).len();
    let mut pointer_lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("pointer lock fixture");
    pointer_lock
        .lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("pointer lock commit");
    pointer_lock.wait_locked(T).expect("pointer lock event");
    let locked = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
                && s.get("wm_focus") == Some(&second_key)
        },
        T,
        "pointer focus locked",
    );
    assert_ne!(locked["keyboard_focus"], second_key);
    broker.pointer_move(40, 120);
    broker.send(&format!("pointer-button {BTN_LEFT} pressed"));
    broker.send(&format!("pointer-button {BTN_LEFT} released"));
    wait_quiet(&sess, "locked pointer quiet");
    let locked_after = sess.status();
    assert_eq!(locked_after["wm_focus"], second_key);
    assert_eq!(locked_after["keyboard_focus"], locked["keyboard_focus"]);
    assert_eq!(terminal_rx_bytes(&foot_a.proof).len(), a_len);
    assert_eq!(terminal_rx_bytes(&foot_b.proof).len(), b_len);
    pointer_lock.unlock_and_destroy().expect("pointer unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("wm_focus") == Some(&second_key)
                && s.get("keyboard_focus") == Some(&second_key)
        },
        T,
        "pointer focus unlocked restored",
    );
    // Worker SIGKILL preserves hover-established focus and key routing.
    broker.pointer_move(40, 120);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&first_key) && s.get("keyboard_focus") == Some(&first_key),
        T,
        "focus first before worker kill",
    );
    let pre_kill = wait_quiet(&sess, "pointer focus pre kill quiet");
    let kill_epoch = status_u64(&pre_kill, "epoch");
    let kill_pid = pre_kill["worker_pid"].clone();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(kill_epoch + 1, T);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("wm_focus") == Some(&first_key)
                && s.get("keyboard_focus") == Some(&first_key)
        },
        T,
        "pointer focus preserved across worker kill",
    );
    assert_ne!(recovered["worker_pid"], kill_pid);
    let a_len = terminal_rx_bytes(&foot_a.proof).len();
    broker.tap(KEY_F);
    wait_terminal_suffix(&mut foot_a, a_len, b"f", "post-worker-kill typed byte f");
    assert_focus_invariants(&sess, "post-worker-kill pointer focus");
    assert_eq!(terminal_rx_bytes(&foot_a.proof)[a_len..].len(), 1);
    // Restore the baseline right-window focus for the following layout tests.
    broker.pointer_move(220, 120);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key) && s.get("keyboard_focus") == Some(&second_key),
        T,
        "restore right tiled focus",
    );
    lines.push(format!(
        "scenario=pointer_focus result=PASS claim=pikes_only real=foot-{foot_version} tiled_hover=true tiled_click_no_motion=true floating_hover_click=true drag_suppressed=true tiled_drag_reorder=true tiled_split_resize=true tiled_pointer_no_float=true super_left_drag=true drag_pixels_changed=true drag_release_exact_rect=true drag_threshold=0_default right_border_resize=true border_grab_area=2+8 inside_right_no_resize=true plain_left_modifier_mismatch_focus=true lock_refused=true lock_cancels_drag=true worker_kill_preserved=true worker_kill_mid_drag=true worker_pid_changed=true typed_bytes=abcdf ms={}",
        t_pointer.elapsed().as_millis()
    ));

    let background = pikes::backend::software::BACKGROUND;
    let pixel_is_bg = |pixels: &[u8], x: usize, y: usize| {
        let i = (y * 320 + x) * 4;
        pixels[i..i + 4] == background[..]
    };
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 60, 120) && pixel_is_bg(&pixels, 160, 120)
            })
        },
        APP_T,
        "initial foot paint under pinned geometry",
    )
    .expect("initial foot paint oracle");

    // Tile/split/focus/swap/move/fullscreen/maximize/keyboard-resize.
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&first_key),
        T,
        "SUPER+LEFT focus previous",
    );
    assert_focus_invariants(&sess, "focus previous");
    shortcut(&sess, MOD_SUPER, KEY_RIGHT);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key),
        T,
        "SUPER+RIGHT focus next",
    );
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_LEFT);
    sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|l| visible_keys(&l) == vec![second_key.clone(), first_key.clone()])
        },
        T,
        "SUPER+SHIFT+LEFT swap previous",
    );
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_RIGHT);
    sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|l| visible_keys(&l) == vec![first_key.clone(), second_key.clone()])
        },
        T,
        "SUPER+SHIFT+RIGHT swap next",
    );
    shortcut(&sess, MOD_SUPER, KEY_J);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                    && l.iter().any(|e| {
                        e.key() == first_key
                            && e.x == 12
                            && e.y == 12
                            && e.tile_w == 296
                            && e.tile_h == 101
                    })
                    && l.iter().any(|e| {
                        e.key() == second_key
                            && e.x == 12
                            && e.y == 127
                            && e.tile_w == 296
                            && e.tile_h == 101
                    })
            })
        },
        T,
        "SUPER+J toggle split",
    );
    shortcut(&sess, MOD_SUPER, KEY_J);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                    && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
            })
        },
        T,
        "SUPER+J toggle split back",
    );
    shortcut(&sess, MOD_SUPER, KEY_F);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().filter(|e| e.visible).count() == 2
                    && l.iter().any(|e| {
                        e.key() == second_key
                            && e.x == 0
                            && e.y == 0
                            && e.tile_w == 320
                            && e.tile_h == 240
                    })
            })
        },
        T,
        "SUPER+F fullscreen",
    );
    shortcut(&sess, MOD_SUPER, KEY_F);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                    && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
            })
        },
        T,
        "SUPER+F toggle back",
    );
    shortcut(&sess, MOD_SUPER_ALT, KEY_F);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().filter(|e| e.visible).count() == 2
                    && l.iter().any(|e| {
                        e.key() == second_key
                            && e.x == 10
                            && e.y == 10
                            && e.tile_w == 300
                            && e.tile_h == 220
                    })
                    && l.iter()
                        .any(|e| e.key() == first_key && e.tile_w == 141 && e.tile_h == 216)
            })
        },
        T,
        "SUPER+ALT+F maximized",
    );
    shortcut(&sess, MOD_SUPER_ALT, KEY_F);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                    && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
            })
        },
        T,
        "SUPER+ALT+F toggle back",
    );
    // D185 keyboard resize with exact geometry and pixel boundary oracle.
    shortcut(&sess, MOD_SUPER, KEY_MINUS);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().filter(|e| e.visible).count() == 2
                    && l.iter().any(|e| {
                        e.key() == first_key
                            && e.x == 12
                            && e.y == 12
                            && e.tile_w == 41
                            && e.tile_h == 216
                            && !e.focused
                    })
                    && l.iter().any(|e| {
                        e.key() == second_key
                            && e.x == 67
                            && e.y == 12
                            && e.tile_w == 241
                            && e.tile_h == 216
                            && e.focused
                    })
            })
        },
        T,
        "SUPER+minus keyboard resize",
    );
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                pixel_is_bg(&pixels, 60, 120) && !pixel_is_bg(&pixels, 160, 120)
            })
        },
        APP_T,
        "resized foot boundary pixel oracle",
    )
    .expect("resized foot pixel boundary oracle");
    let resize_status = sess.status();
    assert_eq!(resize_status["bindings_generation"], "1");
    assert_eq!(resize_status["bindings_records"], "242");
    assert_eq!(resize_status["bindings_native"], "96");
    shortcut(&sess, MOD_SUPER, KEY_EQUAL);
    let after_resize = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                    && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
            })
        },
        T,
        "SUPER+equal keyboard resize restore",
    );
    assert_eq!(
        after_resize.get("wm_focus"),
        Some(&second_key),
        "keyboard resize restore must keep focused window; status={:?}",
        after_resize.get("wm_focus")
    );
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 60, 120) && pixel_is_bg(&pixels, 160, 120)
            })
        },
        APP_T,
        "restored foot boundary pixel oracle",
    )
    .expect("restored foot pixel boundary oracle");

    // Workspace navigation + D188 empty-workspace focus memory.
    shortcut(&sess, MOD_SUPER, KEY_2);
    sess.wait_status(
        |s| {
            s.get("workspace") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"0".to_string())
        },
        T,
        "SUPER+2 empty workspace",
    );
    assert_focus_invariants(&sess, "empty workspace 2");
    let ws2 = inspect_workspace(&sess);
    assert!(
        ws2.field("focus").and_then(JsonValue::as_str).is_none(),
        "empty workspace must report zero focused window"
    );
    assert!(bool_field(
        window_by_key(&ws2, &second_key),
        "remembered_focus"
    ));
    shortcut(&sess, MOD_SUPER, KEY_1);
    let restored_ws = sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "SUPER+1 restore workspace",
    );
    assert_eq!(
        restored_ws.get("wm_visible"),
        Some(&"2".to_string()),
        "SUPER+1 restore must show both windows; workspace={:?} wm_windows={:?} wm_visible={:?} wm_focus={:?} wm_layout={:?} inspect={:?}",
        restored_ws.get("workspace"),
        restored_ws.get("wm_windows"),
        restored_ws.get("wm_visible"),
        restored_ws.get("wm_focus"),
        restored_ws.get("wm_layout"),
        inspect_workspace(&sess)
    );
    assert_eq!(
        restored_ws.get("wm_focus"),
        Some(&second_key),
        "SUPER+1 must restore remembered focus; wm_focus={:?} wm_visible={:?} layout={:?} inspect={:?}",
        restored_ws.get("wm_focus"),
        restored_ws.get("wm_visible"),
        restored_ws.get("wm_layout"),
        inspect_workspace(&sess)
    );
    assert_focus_invariants(&sess, "workspace 1 restored");
    shortcut(&sess, MOD_SUPER, KEY_TAB);
    sess.wait_status(
        |s| {
            s.get("workspace") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"0".to_string())
        },
        T,
        "SUPER+TAB relative workspace",
    );
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_TAB);
    sess.wait_status(
        |s| {
            s.get("workspace") == Some(&"1".to_string())
                && s.get("wm_visible") == Some(&"2".to_string())
        },
        T,
        "SUPER+SHIFT+TAB relative back",
    );
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_2);
    sess.wait_status(
        |s| {
            s.get("workspace") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"1".to_string())
                && s.get("wm_windows") == Some(&"2".to_string())
                && s.get("wm_focus") == Some(&second_key)
        },
        T,
        "SUPER+SHIFT+2 follow move",
    );
    let moved_ws = inspect_workspace(&sess);
    assert_eq!(
        array_field(&moved_ws, "windows")
            .iter()
            .filter(|w| bool_field(w, "visible"))
            .count(),
        1
    );
    assert_focus_invariants(&sess, "moved window on ws2");
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_1);
    sess.wait_status(
        |s| {
            s.get("workspace") == Some(&"1".to_string())
                && s.get("wm_visible") == Some(&"2".to_string())
                && s.get("wm_focus") == Some(&second_key)
                && parse_wm_layout(s).is_ok_and(|l| {
                    visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                        && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
                })
        },
        T,
        "SUPER+SHIFT+1 move back",
    );
    assert_focus_invariants(&sess, "window moved back to ws1");
    lines.push(format!(
        "scenario=window_management_day result=PASS claim=pikes_only clients=2 real=foot-{foot_version} tile_split_focus_swap=true maximize_fullscreen=true workspace_nav_and_move=true keyboard_resize=12+41,67+241->12+141,167+141 pixel_oracle=background_gap_swap focus_remembered_visible=true bindings_generation=1 records=242 native=96 ms={}",
        t_wm.elapsed().as_millis()
    ));

    // --- D198: stock grouped windows via real pinned config bindings ---
    let t_group = Instant::now();
    let wait_grouped = |active: &str, inactive: &str| {
        let active = active.to_string();
        let inactive = inactive.to_string();
        sess.wait_status(
            move |s| {
                parse_wm_layout(s).is_ok_and(|l| {
                    l.len() == 2
                        && l.iter().filter(|e| e.visible).count() == 1
                        && l.iter().any(|e| {
                            e.key() == active
                                && e.visible
                                && e.x == 12
                                && e.y == 12
                                && e.tile_w == 296
                                && e.tile_h == 216
                                && e.focused
                        })
                        && l.iter().any(|e| {
                            e.key() == inactive
                                && !e.visible
                                && !e.focused
                                && e.tile_w == 0
                                && e.tile_h == 0
                        })
                })
            },
            T,
            "working-day grouped foot layout",
        )
    };
    let group_commands = status_u64(&sess.status(), "wm_commands");
    shortcut(&sess, MOD_SUPER, KEY_G);
    sess.wait_status(
        |s| status_u64(s, "wm_commands") > group_commands,
        T,
        "working-day SUPER+G group create",
    );
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&first_key),
        T,
        "working-day focus left before group move",
    );
    shortcut(&sess, MOD_SUPER_ALT, KEY_RIGHT);
    wait_grouped(&first_key, &second_key);
    assert_focus_invariants(&sess, "grouped active first foot");
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 60, 120) && !pixel_is_bg(&pixels, 160, 120)
            })
        },
        APP_T,
        "working-day grouped foot fills center gap",
    )
    .expect("working-day grouped pixel oracle");
    let ga_start = terminal_rx_bytes(&foot_a.proof).len();
    let gb_start = terminal_rx_bytes(&foot_b.proof).len();
    broker.tap(KEY_A);
    wait_terminal_suffix(
        &mut foot_a,
        ga_start,
        b"a",
        "working-day grouped foot_a input",
    );
    assert_eq!(terminal_rx_bytes(&foot_b.proof).len(), gb_start);
    shortcut(&sess, MOD_SUPER_ALT, KEY_TAB);
    wait_grouped(&second_key, &first_key);
    broker.tap(KEY_B);
    wait_terminal_suffix(
        &mut foot_b,
        gb_start,
        b"b",
        "working-day group next foot_b input",
    );
    assert_eq!(terminal_rx_bytes(&foot_a.proof).len(), ga_start + 1);
    shortcut(&sess, MOD_SUPER_ALT, KEY_2);
    wait_grouped(&first_key, &second_key);
    broker.tap(KEY_C);
    wait_terminal_suffix(
        &mut foot_a,
        ga_start + 1,
        b"c",
        "working-day group active 2 foot_a input",
    );
    shortcut(&sess, MOD_SUPER_ALT, KEY_1);
    wait_grouped(&second_key, &first_key);
    let group_epoch = sess.epoch();
    let group_worker = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(group_epoch + 1, APP_T);
    assert_ne!(sess.worker_pid(), group_worker);
    wait_grouped(&second_key, &first_key);
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| !pixel_is_bg(&pixels, 160, 120))
        },
        APP_T,
        "working-day recovered grouped pixels",
    )
    .expect("working-day recovered grouped pixel oracle");
    broker.tap(KEY_D);
    wait_terminal_suffix(
        &mut foot_b,
        gb_start + 1,
        b"d",
        "working-day recovered active foot_b input",
    );
    assert_eq!(terminal_rx_bytes(&foot_a.proof).len(), ga_start + 2);
    shortcut(&sess, MOD_SUPER_ALT_SHIFT, KEY_TAB);
    wait_grouped(&first_key, &second_key);
    broker.tap(KEY_E);
    wait_terminal_suffix(
        &mut foot_a,
        ga_start + 2,
        b"e",
        "working-day group prev after recovery input",
    );
    shortcut(&sess, MOD_SUPER_ALT, KEY_1);
    wait_grouped(&second_key, &first_key);
    shortcut(&sess, MOD_SUPER_ALT, KEY_G);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                    && l.iter()
                        .all(|e| e.tile_w == 141 && e.tile_h == 216 && (e.x == 12 || e.x == 167))
                    && l.iter().any(|e| e.key() == second_key && e.focused)
            })
        },
        T,
        "working-day group move out restores split layout",
    );
    assert_focus_invariants(&sess, "group moved out");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixel_is_bg(&pixels, 160, 120))
        },
        APP_T,
        "working-day group move out restores gap",
    )
    .expect("working-day post-group gap pixel oracle");
    broker.tap(KEY_H);
    wait_terminal_suffix(
        &mut foot_b,
        gb_start + 2,
        b"h",
        "working-day moved-out foot_b focused input",
    );
    assert_eq!(terminal_rx_bytes(&foot_a.proof).len(), ga_start + 3);
    lines.push(format!(
        "scenario=window_grouping result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 bindings=SUPER+G,SUPER+ALT+G,SUPER+ALT+ARROWS/1/2/TAB,SUPER+ALT+SHIFT+TAB real=foot-{foot_version} geometry_grouped=12,12,296x216 geometry_split=12+141,167+141 active_member_oracle=foot_a/foot_b pixel_oracle=background_gap_swap worker_kill_preserved=true worker_pid_changed=true frame_exact=true bindings_generation=1 records=242 native=96 ms={}",
        t_group.elapsed().as_millis()
    ));
    lines.push(
        "scenario=window_grouping_visual result=SKIP reason=group titlebar/groupbar decoration, animations and plugin hooks are not rendered; bounded authority membership, active member, focus, layout and pixels are verified claim=pikes_only".to_string(),
    );

    // --- A3: special workspace scratchpad + qconsole (D190) ---
    let t_special = Instant::now();
    shortcut(&sess, MOD_SUPER_ALT, KEY_S);
    sess.wait_status(
        |s| {
            s.get("wm_special_active") == Some(&"-".to_string())
                && s.get("wm_special_count") == Some(&"1".to_string())
                && s.get("workspace") == Some(&"1".to_string())
                && s.get("wm_visible") == Some(&"1".to_string())
                && s.get("wm_focus") == Some(&first_key)
        },
        T,
        "SUPER+ALT+S moves foot to hidden scratchpad",
    );
    let hidden_layout = parse_wm_layout(&sess.status()).unwrap();
    assert!(hidden_layout.iter().any(|e| {
        e.key() == second_key
            && e.workspace == 11
            && !e.visible
            && e.tile_w == OUTPUT_WIDTH - 24
            && e.tile_h == OUTPUT_HEIGHT - 24
    }));
    assert_focus_invariants(&sess, "hidden scratchpad move");
    shortcut(&sess, MOD_SUPER, KEY_S);
    sess.wait_status(
        |s| {
            s.get("wm_special_active") == Some(&"scratchpad".to_string())
                && s.get("wm_special_count") == Some(&"1".to_string())
                && s.get("wm_visible") == Some(&"2".to_string())
                && s.get("wm_focus") == Some(&second_key)
        },
        T,
        "SUPER+S shows scratchpad foot",
    );
    let shown_layout = parse_wm_layout(&sess.status()).unwrap();
    assert!(shown_layout.iter().any(|e| {
        e.key() == second_key
            && e.workspace == 11
            && e.visible
            && e.focused
            && e.x == 12
            && e.y == 12
            && e.tile_w == OUTPUT_WIDTH - 24
            && e.tile_h == OUTPUT_HEIGHT - 24
    }));
    assert!(shown_layout.iter().any(|e| {
        e.key() == first_key
            && e.workspace == 1
            && e.visible
            && !e.focused
            && e.x == 12
            && e.y == 12
            && e.tile_w == OUTPUT_WIDTH - 24
            && e.tile_h == OUTPUT_HEIGHT - 24
    }));
    assert_focus_invariants(&sess, "scratchpad shown");
    shortcut(&sess, MOD_SUPER, KEY_S);
    sess.wait_status(
        |s| {
            s.get("wm_special_active") == Some(&"-".to_string())
                && s.get("wm_focus") == Some(&first_key)
        },
        T,
        "SUPER+S hides scratchpad",
    );
    shortcut(&sess, MOD_SUPER, KEY_S);
    sess.wait_status(
        |s| {
            s.get("wm_special_active") == Some(&"scratchpad".to_string())
                && s.get("wm_focus") == Some(&second_key)
        },
        T,
        "SUPER+S re-shows scratchpad for return",
    );
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_1);
    sess.wait_status(
        |s| {
            s.get("workspace") == Some(&"1".to_string())
                && s.get("wm_special_active") == Some(&"-".to_string())
                && s.get("wm_focus") == Some(&second_key)
                && parse_wm_layout(s).is_ok_and(|l| {
                    visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                        && all_keys_for_workspace(&l, 11).is_empty()
                        && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
                })
        },
        T,
        "SUPER+SHIFT+1 returns scratchpad foot",
    );
    assert_focus_invariants(&sess, "scratchpad foot returned");
    let deadline = Instant::now() + APP_T;
    loop {
        let last_pixel = sess
            .read_output()
            .map(|(_, pixels)| pixels[0..4].try_into().expect("pixel"));
        if last_pixel == Some(background) {
            break;
        }
        if Instant::now() >= deadline {
            let status = sess.status();
            panic!(
                "timeout waiting normal undimmed scene after scratchpad return; pixel={last_pixel:?} background={background:?} workspace={:?} special={:?} wm_visible={:?} scene_pending={:?} in_flight={:?} restoring={:?}",
                status.get("workspace"),
                status.get("wm_special_active"),
                status.get("wm_visible"),
                status.get("scene_pending"),
                status.get("in_flight"),
                status.get("restoring")
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
    lines.push(format!(
        "scenario=special_workspace_scratchpad result=PASS claim=pikes_only pinned_super_s=true super_alt_s_move_follow_false=true geometry=12,12,296x216 hide_restore_focus=true focus_remembered_visible=true ms={}",
        t_special.elapsed().as_millis()
    ));

    let t_qconsole = Instant::now();
    wait_quiet(&sess, "qconsole baseline quiet");
    let (_, two_pixels) = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |_| true,
        "two foot baseline for qconsole",
    );
    let idx_old_special = (218 * OUTPUT_WIDTH as usize + 298) * 4;
    let special_px: [u8; 4] = two_pixels[idx_old_special..idx_old_special + 4]
        .try_into()
        .expect("special foot pixel");
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_CODE49);
    sess.wait_status(
        |s| {
            s.get("wm_special_active") == Some(&"-".to_string())
                && s.get("wm_special_count") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"1".to_string())
                && s.get("wm_focus") == Some(&first_key)
                && parse_wm_layout(s).is_ok_and(|l| {
                    visible_keys(&l) == vec![first_key.clone()]
                        && all_keys_for_workspace(&l, 12) == vec![second_key.clone()]
                        && l.iter().any(|e| {
                            e.key() == first_key
                                && e.x == 12
                                && e.y == 12
                                && e.tile_w == OUTPUT_WIDTH - 24
                                && e.tile_h == OUTPUT_HEIGHT - 24
                        })
                })
        },
        T,
        "SUPER+SHIFT+code49 moves foot to hidden qconsole",
    );
    assert_focus_invariants(&sess, "hidden qconsole move");
    wait_quiet(&sess, "qconsole hidden-underlay quiet");
    let (_, under_pixels) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "underlying foot baseline");
    let idx_under = (180 * OUTPUT_WIDTH as usize + 20) * 4;
    let under_px: [u8; 4] = under_pixels[idx_under..idx_under + 4]
        .try_into()
        .expect("underlying foot pixel");
    let expected_dim = dim_color(under_px, 153);
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    sess.wait_status(
        |s| {
            s.get("wm_special_active") == Some(&"qconsole".to_string())
                && s.get("wm_special_count") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"2".to_string())
                && s.get("wm_focus") == Some(&second_key)
                && parse_wm_layout(s).is_ok_and(|l| {
                    visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                        && l.iter().any(|e| {
                            e.key() == second_key
                                && e.workspace == 12
                                && e.visible
                                && e.focused
                                && e.x == 40
                                && e.y == 0
                                && e.tile_w == 240
                                && e.tile_h == 120
                        })
                        && l.iter().any(|e| {
                            e.key() == first_key
                                && e.workspace == 1
                                && e.visible
                                && !e.focused
                                && e.x == 12
                                && e.y == 12
                                && e.tile_w == OUTPUT_WIDTH - 24
                                && e.tile_h == OUTPUT_HEIGHT - 24
                        })
                })
        },
        T,
        "qconsole real foot panel geometry over dimmed normal foot",
    );
    assert_focus_invariants(&sess, "qconsole shown");
    wait_quiet(&sess, "qconsole shown quiet");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixels[idx_under..idx_under + 4] == expected_dim[..])
        },
        STEP_BOUND,
        "real foot underlying pixels dimmed by pinned 0.6 factor",
    )
    .expect("qconsole dimmed underlying pixel oracle");
    let (_, qconsole_pixels) = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |_| true,
        "qconsole real foot composed",
    );
    assert_eq!(
        qconsole_pixels[idx_under..idx_under + 4],
        expected_dim[..],
        "underlying foot pixels must be dimmed by exact 0.6 factor"
    );
    let idx_panel = (110 * OUTPUT_WIDTH as usize + 270) * 4;
    assert_eq!(
        qconsole_pixels[idx_panel..idx_panel + 4],
        special_px[..],
        "qconsole panel pixels must be drawn undimmed above the dimmed workspace"
    );
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    sess.wait_status(
        |s| {
            s.get("wm_special_active") == Some(&"-".to_string())
                && s.get("wm_focus") == Some(&first_key)
        },
        T,
        "qconsole hide restores underlying",
    );
    sess.wait_output_raw(
        1,
        &under_pixels,
        STEP_BOUND,
        "qconsole hide restores underlay",
    );
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    sess.wait_status(
        |s| {
            s.get("wm_special_active") == Some(&"qconsole".to_string())
                && s.get("wm_focus") == Some(&second_key)
        },
        T,
        "qconsole re-shown for return",
    );
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_1);
    sess.wait_status(
        |s| {
            s.get("wm_special_active") == Some(&"-".to_string())
                && s.get("wm_focus") == Some(&second_key)
                && parse_wm_layout(s).is_ok_and(|l| {
                    visible_keys(&l) == vec![first_key.clone(), second_key.clone()]
                        && all_keys_for_workspace(&l, 12).is_empty()
                        && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
                })
        },
        T,
        "qconsole foot returned to normal workspace",
    );
    assert_focus_invariants(&sess, "qconsole foot returned");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixels[0..4] == background[..])
        },
        APP_T,
        "normal undimmed scene after qconsole return",
    )
    .expect("normal undimmed scene after qconsole return");
    wait_quiet(&sess, "qconsole return settled");
    lines.push(format!(
        "scenario=special_workspace_qconsole_d190 result=PASS claim=pikes_only geometry=40,0,240x120 underlay=12,12,296x216 dim=153 dimmed_underlay_exact=true panel_undimmed=true hide_restore_byte_exact=true focus_remembered_visible=true ms={}",
        t_qconsole.elapsed().as_millis()
    ));

    // --- A4: worker SIGKILL recovery during active real app ---
    let t_recovery = Instant::now();
    focus_window_key(&sess, &second_key);
    wait_quiet(&sess, "focus before recovery");
    wait_focus(&sess, &second_key, "second foot keyboard focus");
    let before_recovery_bytes = terminal_rx_bytes(&foot_b.proof).len();
    broker.tap(KEY_A);
    broker.tap(KEY_B);
    wait_terminal_suffix(
        &mut foot_b,
        before_recovery_bytes,
        b"ab",
        "pre-kill foot bytes",
    );
    wait_quiet(&sess, "pre-kill quiet");
    let pre_status = sess.status();
    let pre_epoch = status_u64(&pre_status, "epoch");
    let pre_worker = pre_status["worker_pid"].clone();
    let pre_accepted = pre_status["accepted_connections"].clone();
    let pre_active_ids = pre_status["active_connection_ids"].clone();
    let pre_keymap_generation = pre_status["keymap_generation"].clone();
    let pre_layout = parse_wm_layout(&pre_status).unwrap();
    let (_, pre_pixels) = wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "pre-kill frame");
    let detect_started = Instant::now();
    sess.kill_worker(Signal::KILL);
    let recover_started = Instant::now();
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("scene_pending").is_some_and(|v| v == "0")
                && s.get("keyboard_focus") == Some(&second_key)
        },
        STEP_BOUND,
        "worker recovery during active foot",
    );
    let recovery_wall_ms = recover_started.elapsed().as_millis();
    let detect_ms = detect_started.elapsed().as_millis();
    let recovered_epoch = status_u64(&recovered, "epoch");
    assert_ne!(
        recovered["worker_pid"], pre_worker,
        "worker pid must change"
    );
    assert_eq!(recovered["accepted_connections"], pre_accepted);
    assert_eq!(recovered["active_connection_ids"], pre_active_ids);
    assert_eq!(recovered["keymap_generation"], pre_keymap_generation);
    assert_eq!(recovered["workspace"], "1");
    assert_eq!(recovered["wm_windows"], "2");
    assert_eq!(recovered["wm_focus"], second_key);
    assert_eq!(parse_wm_layout(&recovered).unwrap(), pre_layout);
    assert_eq!(
        oracle.keymaps().last().expect("oracle keymap").bytes,
        default_bytes
    );
    let (recovered_hdr, recovered_pixels) = sess.wait_output_raw(
        recovered_epoch,
        &pre_pixels,
        STEP_BOUND,
        "recovered exact active frame",
    );
    assert!(recovered_hdr.epoch >= recovered_epoch);
    assert_eq!(recovered_pixels, pre_pixels, "frame exactness after kill");
    assert_eq!(
        terminal_rx_bytes(&foot_b.proof).len(),
        before_recovery_bytes + 2,
        "no duplicate terminal bytes across recovery"
    );
    broker.tap(KEY_C);
    broker.tap(KEY_D);
    wait_terminal_suffix(
        &mut foot_b,
        before_recovery_bytes + 2,
        b"cd",
        "post-recovery foot bytes",
    );
    foot_a.assert_alive("worker recovery foot a");
    foot_b.assert_alive("worker recovery foot b");
    assert_focus_invariants(&sess, "post worker recovery");
    let detect_us = recovered
        .get("last_detect_us")
        .cloned()
        .unwrap_or_else(|| "0".to_string());
    let recover_us = recovered
        .get("last_recover_us")
        .cloned()
        .unwrap_or_else(|| "0".to_string());
    lines.push(format!(
        "scenario=worker_recovery result=PASS claim=pikes_only app=foot-{foot_version} epoch={pre_epoch}->{recovered_epoch} worker_pid_changed=true connections_retained=true keymap_generation_retained={pre_keymap_generation} window_state_preserved=true frame_exact=true post_recovery_bytes_hex=63 64 detect_ms={detect_ms} recover_wall_ms={recovery_wall_ms} last_detect_us={detect_us} last_recover_us={recover_us} ms={}",
        t_recovery.elapsed().as_millis()
    ));

    // --- A5: lock input isolation + text refusal + unlock resume ---
    let t_lock = Instant::now();
    let lock_before_bytes = terminal_rx_bytes(&foot_b.proof).len();
    let keymap_gen_before_lock = sess.status()["keymap_generation"].clone();
    let lock_ws = inspect_workspace(&sess);
    let lock_session = str_field(&lock_ws, "authority_session_id").to_string();
    let second_window_id = u64_field(window_by_key(&lock_ws, &second_key), "window_id");
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture connect");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    cli_text_locked(
        &sess,
        second_window_id,
        &lock_session,
        "pikes locked refusal",
    );
    thread::sleep(Duration::from_millis(40));
    assert_eq!(
        terminal_rx_bytes(&foot_b.proof).len(),
        lock_before_bytes,
        "app bytes changed during engaging text refusal"
    );
    assert_eq!(sess.status()["keymap_generation"], keymap_gen_before_lock);
    lock.get_lock_surface().expect("create lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial)
        .expect("ack lock configure");
    lock.commit_lock_solid(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("commit lock surface");
    lock.wait_locked(T).expect("locked event");
    cli_text_locked(&sess, second_window_id, &lock_session, "ß ü @ €");
    thread::sleep(Duration::from_millis(40));
    assert_eq!(
        terminal_rx_bytes(&foot_b.proof).len(),
        lock_before_bytes,
        "app bytes changed during locked text refusal"
    );
    assert_eq!(sess.status()["keymap_generation"], keymap_gen_before_lock);
    let locked = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        "locked evidence and lock keyboard focus",
    );
    let lock_keys_label = locked["lock_surface_keys"].clone();
    assert_ne!(locked["keyboard_focus"], second_key);
    for code in [KEY_Z, KEY_Z, KEY_DELETE, KEY_RETURN] {
        broker.tap(code);
    }
    lock.wait_key_count(8, T).expect("lock client key proof");
    assert_eq!(
        lock.key_events()
            .iter()
            .map(|event| (event.key, event.state))
            .collect::<Vec<_>>(),
        vec![
            (KEY_Z, 1),
            (KEY_Z, 0),
            (KEY_Z, 1),
            (KEY_Z, 0),
            (KEY_DELETE, 1),
            (KEY_DELETE, 0),
            (KEY_RETURN, 1),
            (KEY_RETURN, 0),
        ]
    );
    thread::sleep(Duration::from_millis(40));
    assert_eq!(
        terminal_rx_bytes(&foot_b.proof).len(),
        lock_before_bytes,
        "ordinary app received keys during lock"
    );
    assert_eq!(sess.status()["keyboard_focus"], lock_keys_label);
    foot_a.assert_alive("locked input isolation a");
    foot_b.assert_alive("locked input isolation b");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked phase",
    );
    wait_focus(&sess, &second_key, "foot focus restored after unlock");
    wait_quiet(&sess, "post-unlock quiet");
    broker.tap(KEY_E);
    broker.tap(KEY_F);
    wait_terminal_suffix(
        &mut foot_b,
        lock_before_bytes,
        b"ef",
        "typing resumes after unlock",
    );
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");
    assert_focus_invariants(&sess, "post unlock");
    lines.push(format!(
        "scenario=lock_input_isolation result=PASS claim=pikes_only lock_client_received=8 locked_text_refused=true app_bytes_unchanged=true post_unlock_bytes_hex=65 66 keyboard_focus=lock_surface_then_restored focus_restored=true ms={}",
        t_lock.elapsed().as_millis()
    ));

    foot_b.terminate();
    foot_a.terminate();
    wait_until(
        || {
            inspect_workspace(&sess)
                .field("windows")
                .and_then(JsonValue::as_array)
                .is_some_and(|w| w.is_empty())
        },
        T,
        "rule scenario clean workspace",
    )
    .expect("rule scenario clean workspace");
    wait_quiet(&sess, "pre-rule scenario quiet");

    // --- D7: authority pre-map window-rule placement policy (D196) ---
    let t_rules = Instant::now();
    let rules_append = "\n\
hl.window_rule({ match = { class = \"pikes-gtk-fixture\" }, float = true, center = true, size = { 200, 120 }, border_size = 0, tag = \"+rule-float\" })\n\
hl.window_rule({ match = { class = \"foot-two\" }, float = true, move = { 20, 30 }, size = { 180, 100 }, border_size = 0, tag = \"+rule-move\" })\n\
hl.window_rule({ match = { class = \"rule-tile\" }, float = true, tag = \"+rule-tile-tag\" })\n\
hl.window_rule({ match = { class = \"rule-tile\" }, tile = true })\n\
hl.window_rule({ match = { class = \"rule-full\" }, fullscreen = true, tag = \"+rule-full-tag\" })\n\
hl.window_rule({ match = { class = \"rule-max\" }, maximize = true, tag = \"+rule-max-tag\" })\n\
hl.window_rule({ match = { class = \"rule-unsupported\" }, size = { \"(monitor_h*0.5)\", \"(monitor_w*0.5)\" }, move = { \"(monitor_w-window_w-40)\", \"40\" }, pin = true, idle_inhibit = \"always\", no_anim = true, tag = \"+rule-unsupported-tag\" })\n\
hl.window_rule({ match = { class = \"d234-nofollow\" }, float = true, move = { 4, 4 }, size = { 100, 80 }, border_size = 0, no_follow_mouse = true, tag = \"+d234-nofollow\" })\n\
hl.window_rule({ match = { class = \"d234-nodim\" }, float = true, move = { 4, 120 }, size = { 100, 80 }, border_size = 0, no_dim = true, tag = \"+d234-nodim\" })\n\
hl.window_rule({ match = { class = \"d234-idle\" }, float = true, move = { 216, 4 }, size = { 100, 80 }, border_size = 0, idle_inhibit = \"always\", tag = \"+d234-idle\" })\n\
hl.window_rule({ match = { class = \"d234-aspect\" }, float = true, move = { 110, 110 }, size = { 200, 120 }, border_size = 0, keep_aspect_ratio = true, tag = \"+d234-aspect\" })\n\
hl.window_rule({ match = { class = \"d234-noshare\" }, float = true, move = { 110, 4 }, size = { 100, 80 }, border_size = 0, no_screen_share = true, tag = \"+d234-noshare\" })\n\
hl.window_rule({ match = { tag = \"d234-relax\" }, no_follow_mouse = false })\n\
hl.window_rule({ match = { tag = \"d234-undim\" }, no_dim = false })\n\
hl.window_rule({ match = { tag = \"d234-unidle\" }, idle_inhibit = \"none\" })\n\
hl.window_rule({ match = { tag = \"d234-noaspect\" }, keep_aspect_ratio = false })\n\
hl.window_rule({ match = { tag = \"d234-share\" }, no_screen_share = false })\n";
    let pinned_rules_config = fs::read_to_string(&lua_fx.config).expect("read pinned config copy");
    fs::write(
        &lua_fx.config,
        format!("{pinned_rules_config}{rules_append}"),
    )
    .expect("write rule config");
    lua.send_line("reload");
    wait_log_contains(
        &lua_log,
        "event install_ok reload=1 gen=2 records=242 native=96 aliases=95 skipped=8 duplicate_shadows=0 globals=51",
        "rule config install",
    );
    sess.wait_status(
        |s| {
            s.get("bindings_generation") == Some(&"2".to_string())
                && s.get("adapter_rules") == Some(&"91".to_string())
        },
        T,
        "rule policy adapter ready",
    );
    let unsupported_line = lua
        .log_text()
        .lines()
        .rev()
        .find(|line| line.starts_with("event rule_unsupported"))
        .unwrap_or("event rule_unsupported total=0")
        .to_string();
    assert!(
        unsupported_line.contains("total=23")
            && !unsupported_line.contains(",pin:")
            && !unsupported_line.contains("size_expression")
            && !unsupported_line.contains("move_expression")
            && !unsupported_line.contains("idle_inhibit")
            && !unsupported_line.contains("keep_aspect_ratio")
            && !unsupported_line.contains("no_dim")
            && !unsupported_line.contains("no_follow_mouse")
            && !unsupported_line.contains("no_screen_share"),
        "unsupported rule property report: {unsupported_line}"
    );
    assert!(
        !unsupported_line.contains("opacity"),
        "opacity is supported and must not be counted unsupported: {unsupported_line}"
    );
    let unsupported_total = unsupported_line
        .split_whitespace()
        .find_map(|token| token.strip_prefix("total="))
        .unwrap_or("0")
        .to_string();

    let background = pikes::backend::software::BACKGROUND;
    let pixel_is_bg = |pixels: &[u8], x: usize, y: usize| {
        let i = (y * OUTPUT_WIDTH as usize + x) * 4;
        pixels[i..i + 4] == background[..]
    };
    let mut rule_gtk = spawn_app(&sess, &gtk_bin, "rule-gtk", AppKind::Gtk);
    wait_log_line(&mut rule_gtk, "ready", APP_T);
    let gtk_rule_entry = wait_window(&sess, GTK_APP_ID, APP_T);
    let gtk_rule_key = str_field(&gtk_rule_entry, "key").to_string();
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.key() == gtk_rule_key
                        && e.visible
                        && e.x == 60
                        && e.y == 60
                        && e.tile_w == 200
                        && e.tile_h == 120
                        && e.configured_w == 200
                        && e.configured_h == 120
                })
            })
        },
        T,
        "GTK float/center/size/border0 geometry",
    );
    let state = sess.ctl("omarchy-state");
    assert!(
        state_window_tags(&state, &gtk_rule_key).contains(&"rule-float*".to_string()),
        "GTK rule tag missing: {state}"
    );
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 100, 100) && pixel_is_bg(&pixels, 59, 100)
            })
        },
        APP_T,
        "GTK floating pixel oracle",
    )
    .expect("GTK floating pixel oracle");

    let mut foot_move =
        spawn_terminal_keys_app(&sess, &terminal_bin, "rule-foot-move", Some("foot-two"));
    wait_terminal_ready(&mut foot_move, APP_T);
    wait_until(
        || {
            inspect_workspace(&sess)
                .field("windows")
                .and_then(JsonValue::as_array)
                .is_some_and(|ws| {
                    ws.iter()
                        .any(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("foot-two"))
                })
        },
        APP_T,
        "foot-two mapped",
    )
    .expect("foot-two mapped");
    let foot_move_entry = wait_window(&sess, "foot-two", APP_T);
    let foot_move_key = str_field(&foot_move_entry, "key").to_string();
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.key() == foot_move_key
                        && e.visible
                        && e.x == 20
                        && e.y == 30
                        && e.tile_w == 180
                        && e.tile_h == 100
                        && e.configured_w == 180
                        && e.configured_h == 100
                })
            })
        },
        T,
        "foot move/size/border0 geometry",
    );
    assert!(
        state_window_tags(&sess.ctl("omarchy-state"), &foot_move_key)
            .contains(&"rule-move*".to_string())
    );
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 30, 40) && pixel_is_bg(&pixels, 19, 40)
            })
        },
        APP_T,
        "foot move pixel oracle",
    )
    .expect("foot move pixel oracle");

    let mut foot_tile =
        spawn_terminal_keys_app(&sess, &terminal_bin, "rule-foot-tile", Some("rule-tile"));
    wait_terminal_ready(&mut foot_tile, APP_T);
    wait_until(
        || {
            inspect_workspace(&sess)
                .field("windows")
                .and_then(JsonValue::as_array)
                .is_some_and(|ws| {
                    ws.iter()
                        .any(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("rule-tile"))
                })
        },
        APP_T,
        "rule-tile mapped",
    )
    .expect("rule-tile mapped");
    let tile_entry = wait_window(&sess, "rule-tile", APP_T);
    let tile_key = str_field(&tile_entry, "key").to_string();
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.key() == tile_key
                        && e.visible
                        && e.x == 12
                        && e.y == 12
                        && e.tile_w == 296
                        && e.tile_h == 216
                })
            })
        },
        T,
        "tile=true forces tiled geometry",
    );
    let state = sess.ctl("omarchy-state");
    let tile_meta = state_window_meta(&state, &tile_key);
    assert_eq!(
        tile_meta.get(1).map(String::as_str),
        Some("0"),
        "tile=true not floating"
    );
    assert!(state_window_tags(&state, &tile_key).contains(&"rule-tile-tag*".to_string()));

    let mut foot_max =
        spawn_terminal_keys_app(&sess, &terminal_bin, "rule-foot-max", Some("rule-max"));
    wait_terminal_ready(&mut foot_max, APP_T);
    wait_until(
        || {
            inspect_workspace(&sess)
                .field("windows")
                .and_then(JsonValue::as_array)
                .is_some_and(|ws| {
                    ws.iter()
                        .any(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("rule-max"))
                })
        },
        APP_T,
        "rule-max mapped",
    )
    .expect("rule-max mapped");
    let max_entry = wait_window(&sess, "rule-max", APP_T);
    let max_key = str_field(&max_entry, "key").to_string();
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.key() == max_key
                        && e.visible
                        && e.focused
                        && e.x == 10
                        && e.y == 10
                        && e.tile_w == OUTPUT_WIDTH - 20
                        && e.tile_h == OUTPUT_HEIGHT - 20
                })
            })
        },
        T,
        "maximize rule initial map",
    );
    let state = sess.ctl("omarchy-state");
    assert_eq!(
        state_window_meta(&state, &max_key)
            .get(2)
            .map(String::as_str),
        Some("1")
    );
    assert!(state_window_tags(&state, &max_key).contains(&"rule-max-tag*".to_string()));

    let mut foot_full =
        spawn_terminal_keys_app(&sess, &terminal_bin, "rule-foot-full", Some("rule-full"));
    wait_terminal_ready(&mut foot_full, APP_T);
    wait_until(
        || {
            inspect_workspace(&sess)
                .field("windows")
                .and_then(JsonValue::as_array)
                .is_some_and(|ws| {
                    ws.iter()
                        .any(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("rule-full"))
                })
        },
        APP_T,
        "rule-full mapped",
    )
    .expect("rule-full mapped");
    let full_entry = wait_window(&sess, "rule-full", APP_T);
    let full_key = str_field(&full_entry, "key").to_string();
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.key() == full_key
                        && e.visible
                        && e.focused
                        && e.x == 0
                        && e.y == 0
                        && e.tile_w == OUTPUT_WIDTH
                        && e.tile_h == OUTPUT_HEIGHT
                })
            })
        },
        T,
        "fullscreen rule initial map",
    );
    let state = sess.ctl("omarchy-state");
    assert_eq!(
        state_window_meta(&state, &full_key)
            .get(2)
            .map(String::as_str),
        Some("2")
    );
    assert!(state_window_tags(&state, &full_key).contains(&"rule-full-tag*".to_string()));
    assert_eq!(
        state_window_meta(&state, &max_key)
            .get(2)
            .map(String::as_str),
        Some("0"),
        "new fullscreen rule demotes earlier maximized window to tiled"
    );
    assert_focus_invariants(&sess, "after rule policy windows");

    wait_quiet(&sess, "rule scene quiet");
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout.iter().any(|entry| {
                    entry.key() == full_key
                        && entry.visible
                        && entry.src_w == entry.configured_w
                        && entry.src_h == entry.configured_h
                })
            })
        },
        T,
        "fullscreen rule client commits configured buffer",
    )
    .expect("fullscreen rule client commits configured buffer");
    let pre_rule_layout = parse_wm_layout(&sess.status()).unwrap();
    let (_, pre_rule_pixels) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "pre-kill rule scene");
    let pre_rule_epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let rule_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_rule_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "worker recovery with rule windows",
    );
    assert_eq!(parse_wm_layout(&rule_recovered).unwrap(), pre_rule_layout);
    let state = sess.ctl("omarchy-state");
    assert!(state_window_tags(&state, &gtk_rule_key).contains(&"rule-float*".to_string()));
    assert!(state_window_tags(&state, &foot_move_key).contains(&"rule-move*".to_string()));
    assert_eq!(
        state_window_meta(&state, &full_key)
            .get(2)
            .map(String::as_str),
        Some("2")
    );
    assert!(state_window_tags(&state, &max_key).contains(&"rule-max-tag*".to_string()));
    let new_epoch = sess.epoch();
    let (_, recovered_rule_pixels) = wait_stable_pixels(
        &sess,
        new_epoch,
        STEP_BOUND,
        |_| true,
        "recovered rule scene",
    );
    assert_eq!(recovered_rule_pixels, pre_rule_pixels);
    rule_gtk.terminate();
    foot_move.terminate();
    foot_tile.terminate();
    foot_full.terminate();
    foot_max.terminate();
    lines.push(format!(
        "scenario=window_rule_policy result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 rules=91 real=gtk3-{gtk_version},foot-{foot_version} float_center_size_border0=60,60,200x120 move_size_border0=20,30,180x100 tile_forces_tiled=12,12,296x216 fullscreen_initial=0,0,320x240 maximize_initial=10,10,300x220 tags_authority=true border0_pixel_oracle=true worker_kill_preserved=true worker_pid_changed=true frame_exact=true rule_unsupported_total={} ms={}",
        unsupported_total,
        t_rules.elapsed().as_millis()
    ));
    lines.push(
        "scenario=window_rule_unsupported result=SKIP reason=monitor-relative size/move expressions, pin, no_follow_mouse, no_dim, idle_inhibit, keep_aspect_ratio and no_screen_share are evaluated and proven; rounding/no_shadow/no_anim/no_blur/no_glow/no_wobble/no_focus/decorate/focus_on_activate/stay_focused/suppress_event/scroll_touchpad/xwayland/content/float/fullscreen/pin matches, unsupported match keys and workspace/titlebar/hyprbars fields remain omitted and counted by the adapter (never approximated); opacity rules are evaluated and proven in window_transparency_toggle claim=pikes_only".to_string(),
    );

    // --- D234: bounded window-rule enforcement subset (real pinned config + foot) ---
    let t_d234 = Instant::now();
    wait_until(
        || {
            inspect_workspace(&sess)
                .field("windows")
                .and_then(JsonValue::as_array)
                .is_some_and(|w| w.is_empty())
        },
        T,
        "D234 clean workspace",
    )
    .expect("D234 clean workspace");
    wait_quiet(&sess, "D234 pre-scenario quiet");
    let mut d_nf = spawn_terminal_keys_app(&sess, &terminal_bin, "d234-nf", Some("d234-nofollow"));
    wait_terminal_ready(&mut d_nf, APP_T);
    let nf_key = str_field(&wait_window(&sess, "d234-nofollow", APP_T), "key").to_string();
    let mut d_nd = spawn_terminal_keys_app(&sess, &terminal_bin, "d234-nd", Some("d234-nodim"));
    wait_terminal_ready(&mut d_nd, APP_T);
    let nd_key = str_field(&wait_window(&sess, "d234-nodim", APP_T), "key").to_string();
    let mut d_idle = spawn_terminal_keys_app(&sess, &terminal_bin, "d234-idle", Some("d234-idle"));
    wait_terminal_ready(&mut d_idle, APP_T);
    let idle_key = str_field(&wait_window(&sess, "d234-idle", APP_T), "key").to_string();
    let mut d_aspect =
        spawn_terminal_keys_app(&sess, &terminal_bin, "d234-aspect", Some("d234-aspect"));
    wait_terminal_ready(&mut d_aspect, APP_T);
    let aspect_key = str_field(&wait_window(&sess, "d234-aspect", APP_T), "key").to_string();
    let mut d_ns = spawn_terminal_keys_app(&sess, &terminal_bin, "d234-ns", Some("d234-noshare"));
    wait_terminal_ready(&mut d_ns, APP_T);
    let ns_key = str_field(&wait_window(&sess, "d234-noshare", APP_T), "key").to_string();

    let wait_d234_geom = |key: &str, expected: (i32, i32, u32, u32), what: &str| {
        let key = key.to_string();
        sess.wait_status(
            move |s| parse_wm_layout(s).is_ok_and(|l| layout_geom(&l, &key) == Some(expected)),
            T,
            what,
        );
    };
    wait_d234_geom(
        &nf_key,
        (4, 4, 100, 80),
        "D234 no_follow_mouse rule geometry",
    );
    wait_d234_geom(&nd_key, (4, 120, 100, 80), "D234 no_dim rule geometry");
    wait_d234_geom(
        &idle_key,
        (216, 4, 100, 80),
        "D234 idle_inhibit rule geometry",
    );
    wait_d234_geom(
        &aspect_key,
        (110, 110, 200, 120),
        "D234 keep_aspect_ratio initial geometry",
    );
    wait_d234_geom(
        &ns_key,
        (110, 4, 100, 80),
        "D234 no_screen_share rule geometry",
    );
    let d234_state = sess.ctl("omarchy-state");
    for (key, tag) in [
        (&nf_key, "d234-nofollow*"),
        (&nd_key, "d234-nodim*"),
        (&idle_key, "d234-idle*"),
        (&aspect_key, "d234-aspect*"),
        (&ns_key, "d234-noshare*"),
    ] {
        assert!(
            state_window_tags(&d234_state, key).contains(&tag.to_string()),
            "D234 rule tag {tag} missing for {key}"
        );
    }
    let d234_id = |key: &str| -> u64 {
        let ws = inspect_workspace(&sess);
        u64_field(window_by_key(&ws, key), "window_id")
    };
    let nf_id = d234_id(&nf_key);
    let nd_id = d234_id(&nd_key);
    let idle_id = d234_id(&idle_key);
    let aspect_id = d234_id(&aspect_key);
    let ns_id = d234_id(&ns_key);
    let wait_rule_eval = |before: u64, what: &str| {
        sess.wait_status(
            move |s| status_u64(s, "adapter_policy_eval_ok") > before,
            T,
            what,
        )
    };

    // no_follow_mouse: hover does not focus, click and explicit focus do;
    // dynamic tag re-eval disables then restores it.
    focus_window_key(&sess, &ns_key);
    wait_focus(&sess, &ns_key, "D234 focus ns before nofollow hover");
    broker.pointer_move(50, 50);
    sess.wait_status(
        |s| s.get("pointer_focus") == Some(&nf_key),
        T,
        "D234 pointer focus over no_follow_mouse window",
    );
    wait_quiet(&sess, "D234 nofollow hover quiet");
    assert_eq!(
        sess.status()["wm_focus"],
        ns_key,
        "hover must not focus no_follow_mouse window"
    );
    assert_eq!(sess.status()["keyboard_focus"], ns_key);
    broker.pointer_click(50, 50);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&nf_key) && s.get("keyboard_focus") == Some(&nf_key),
        T,
        "D234 explicit click focuses no_follow_mouse window",
    );
    let relax_before = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(&sess, &format!("omarchy-tag-window {nf_id} +d234-relax"));
    wait_rule_eval(relax_before, "D234 relax tag eval");
    assert!(
        state_window_tags(&sess.ctl("omarchy-state"), &nf_key).contains(&"d234-relax".to_string())
    );
    focus_window_key(&sess, &ns_key);
    broker.pointer_move(2, 2);
    wait_quiet(&sess, "D234 pointer park before relaxed hover");
    broker.pointer_move(50, 50);
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&nf_key) && s.get("pointer_focus") == Some(&nf_key),
        T,
        "D234 tag-disabled no_follow_mouse follows hover",
    );
    let relax_clear = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(&sess, &format!("omarchy-tag-window {nf_id} -d234-relax"));
    wait_rule_eval(relax_clear, "D234 relax removal eval");
    assert!(
        !state_window_tags(&sess.ctl("omarchy-state"), &nf_key).contains(&"d234-relax".to_string())
    );
    focus_window_key(&sess, &ns_key);
    broker.pointer_move(2, 2);
    wait_quiet(&sess, "D234 pointer park before restored hover");
    broker.pointer_move(50, 50);
    sess.wait_status(
        |s| s.get("pointer_focus") == Some(&nf_key),
        T,
        "D234 pointer focus after nofollow restore",
    );
    wait_quiet(&sess, "D234 restored nofollow hover quiet");
    assert_eq!(
        sess.status()["wm_focus"],
        ns_key,
        "removed tag restores no_follow_mouse"
    );

    // keep_aspect_ratio: absolute resize, tag disable/re-enable, interactive
    // right-border pointer resize with deterministic content-box rounding.
    ctl_ok(&sess, &format!("omarchy-float-resize {aspect_id} 180 100"));
    wait_d234_geom(
        &aspect_key,
        (110, 110, 180, 108),
        "D234 aspect absolute resize",
    );
    let noaspect_before = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(
        &sess,
        &format!("omarchy-tag-window {aspect_id} +d234-noaspect"),
    );
    wait_rule_eval(noaspect_before, "D234 noaspect tag eval");
    ctl_ok(&sess, &format!("omarchy-float-resize {aspect_id} 180 100"));
    wait_d234_geom(
        &aspect_key,
        (110, 110, 180, 100),
        "D234 disabled aspect exact resize",
    );
    let aspect_on_before = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(
        &sess,
        &format!("omarchy-tag-window {aspect_id} -d234-noaspect"),
    );
    wait_rule_eval(aspect_on_before, "D234 aspect restore eval");
    broker.pointer_move(293, 161);
    broker.pointer_button(BTN_RIGHT, true);
    broker.pointer_move(303, 171);
    wait_d234_geom(
        &aspect_key,
        (110, 110, 190, 114),
        "D234 aspect pointer resize exact geometry",
    );
    broker.pointer_button(BTN_RIGHT, false);
    sess.wait_status(
        |s| s.get("pointer_buttons").is_some_and(|v| v == "0"),
        T,
        "D234 pointer resize release",
    );
    wait_quiet(&sess, "D234 aspect resize quiet");

    // no_screen_share: native capture denied explicitly, tag override allows,
    // tag removal denies again; ordinary aspect window capture still works.
    let ns_denied = capture_raw(&sess.runtime_dir, &capture_request_json(ns_id, None, None));
    assert_capture_error(&ns_denied, "capture_unavailable");
    let aspect_capture = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(aspect_id, None, None),
    );
    assert!(bool_field(&aspect_capture.value, "ok"));
    let aspect_image = aspect_capture.image.as_ref().expect("aspect capture image");
    let (aw, ah, _) = parse_ppm_p6(aspect_image).expect("aspect capture PPM");
    assert!(aw > 0 && ah > 0, "captured aspect window has pixels");
    assert_eq!(u64_field(&aspect_capture.value, "width"), u64::from(aw));
    assert_eq!(u64_field(&aspect_capture.value, "height"), u64::from(ah));
    let share_before = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(&sess, &format!("omarchy-tag-window {ns_id} +d234-share"));
    wait_rule_eval(share_before, "D234 share tag eval");
    wait_until(
        || {
            let reply = capture_raw(&sess.runtime_dir, &capture_request_json(ns_id, None, None));
            bool_field(&reply.value, "ok")
        },
        T,
        "D234 no_screen_share tag override allows capture",
    )
    .expect("D234 no_screen_share tag override allows capture");
    let share_remove = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(&sess, &format!("omarchy-tag-window {ns_id} -d234-share"));
    wait_rule_eval(share_remove, "D234 share removal eval");
    let ns_denied = capture_raw(&sess.runtime_dir, &capture_request_json(ns_id, None, None));
    assert_capture_error(&ns_denied, "capture_unavailable");

    // no_dim + idle_inhibit with a visible special workspace: exact 153 dim
    // on normal windows, undimmed no_dim and special windows.
    broker.pointer_move(2, 239);
    wait_quiet(&sess, "D234 pre-special pixels quiet");
    let d234_pixel_at = |pixels: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * OUTPUT_WIDTH as usize + x) * 4;
        pixels[i..i + 4].try_into().expect("D234 pixel")
    };
    let (_, d234_before_special) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "D234 pre-special pixels");
    let nf_px = d234_pixel_at(&d234_before_special, 50, 50);
    let nd_px = d234_pixel_at(&d234_before_special, 50, 160);
    let idle_px = d234_pixel_at(&d234_before_special, 270, 50);
    let aspect_px = d234_pixel_at(&d234_before_special, 200, 180);
    ctl_ok(
        &sess,
        &format!("omarchy-move-window {idle_id} special:d234spec follow"),
    );
    sess.wait_status(
        |s| {
            s.get("wm_special_active").map(String::as_str) == Some("d234spec")
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("1")
                && s.get("idle_inhibited").map(String::as_str) == Some("1")
        },
        T,
        "D234 special active with idle inhibitor",
    );
    wait_quiet(&sess, "D234 special quiet");
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                d234_pixel_at(&pixels, 50, 160) == nd_px
                    && d234_pixel_at(&pixels, 50, 50) == dim_color(nf_px, 153)
                    && d234_pixel_at(&pixels, 200, 180) == dim_color(aspect_px, 153)
                    && d234_pixel_at(&pixels, 270, 50) == idle_px
            })
        },
        APP_T,
        "D234 no_dim special pixel oracle",
    )
    .expect("D234 no_dim special pixel oracle");
    let undim_before = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(&sess, &format!("omarchy-tag-window {nd_id} +d234-undim"));
    wait_rule_eval(undim_before, "D234 undim tag eval");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| d234_pixel_at(&pixels, 50, 160) == dim_color(nd_px, 153))
        },
        APP_T,
        "D234 no_dim tag disable dims window",
    )
    .expect("D234 no_dim tag disable dims window");
    let undim_remove = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(&sess, &format!("omarchy-tag-window {nd_id} -d234-undim"));
    wait_rule_eval(undim_remove, "D234 undim removal eval");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| d234_pixel_at(&pixels, 50, 160) == nd_px)
        },
        APP_T,
        "D234 no_dim tag removal restores undimmed",
    )
    .expect("D234 no_dim tag removal restores undimmed");
    let unidle_before = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(&sess, &format!("omarchy-tag-window {idle_id} +d234-unidle"));
    wait_rule_eval(unidle_before, "D234 unidle tag eval");
    sess.wait_status(
        |s| {
            s.get("idle_window_inhibitors").map(String::as_str) == Some("0")
                && s.get("idle_inhibited").map(String::as_str) == Some("0")
        },
        T,
        "D234 idle_inhibit none releases inhibitor",
    );
    let unidle_remove = status_u64(&sess.status(), "adapter_policy_eval_ok");
    ctl_ok(&sess, &format!("omarchy-tag-window {idle_id} -d234-unidle"));
    wait_rule_eval(unidle_remove, "D234 unidle removal eval");
    sess.wait_status(
        |s| {
            s.get("idle_window_inhibitors").map(String::as_str) == Some("1")
                && s.get("idle_inhibited").map(String::as_str) == Some("1")
        },
        T,
        "D234 idle_inhibit restored after tag removal",
    );

    // Worker SIGKILL and lock/unlock preserve rule truth, special pixels,
    // aspect geometry and capture denial.
    let d234_pre_kill = wait_quiet(&sess, "D234 pre worker kill quiet");
    let d234_epoch = status_u64(&d234_pre_kill, "epoch");
    let d234_pid = d234_pre_kill["worker_pid"].clone();
    let d234_pre_kill_focus = d234_pre_kill["wm_focus"].clone();
    let (_, d234_pre_kill_pixels) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "D234 pre-kill pixels");
    sess.kill_worker(Signal::KILL);
    let d234_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > d234_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("1")
                && s.get("idle_inhibited").map(String::as_str) == Some("1")
                && s.get("wm_special_active").map(String::as_str) == Some("d234spec")
        },
        STEP_BOUND,
        "D234 worker recovery preserves rules",
    );
    assert_ne!(d234_recovered["worker_pid"], d234_pid);
    let d234_new_epoch = status_u64(&d234_recovered, "epoch");
    let (_, d234_post_kill_pixels) = wait_stable_pixels(
        &sess,
        d234_new_epoch,
        STEP_BOUND,
        |_| true,
        "D234 post-kill pixels",
    );
    assert_eq!(
        d234_post_kill_pixels, d234_pre_kill_pixels,
        "D234 no_dim frame exact after worker kill"
    );
    wait_d234_geom(
        &aspect_key,
        (110, 110, 190, 114),
        "D234 aspect geometry preserved after worker kill",
    );
    let state_after_kill = sess.ctl("omarchy-state");
    for (key, tag) in [
        (&nf_key, "d234-nofollow*"),
        (&nd_key, "d234-nodim*"),
        (&idle_key, "d234-idle*"),
        (&aspect_key, "d234-aspect*"),
        (&ns_key, "d234-noshare*"),
    ] {
        assert!(state_window_tags(&state_after_kill, key).contains(&tag.to_string()));
    }
    let ns_denied_kill = capture_raw(&sess.runtime_dir, &capture_request_json(ns_id, None, None));
    assert_capture_error(&ns_denied_kill, "capture_unavailable");
    let d234_flags_after_kill = sess.status();
    assert_eq!(
        d234_flags_after_kill["wm_no_follow_mouse"], "1",
        "no_follow flag state after worker kill"
    );
    assert_eq!(
        d234_flags_after_kill["wm_no_dim"], "1",
        "no_dim flag state after worker kill"
    );
    assert_eq!(
        d234_flags_after_kill["wm_idle_inhibit"], "1",
        "idle flag state after worker kill"
    );
    assert_eq!(
        d234_flags_after_kill["wm_keep_aspect_ratio"], "1",
        "aspect flag state after worker kill"
    );
    assert_eq!(
        d234_flags_after_kill["wm_no_screen_share"], "1",
        "no_screen_share flag state after worker kill"
    );
    assert_eq!(
        d234_recovered["wm_focus"], d234_pre_kill_focus,
        "focus preserved after worker kill"
    );

    let mut d234_lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("D234 lock fixture");
    d234_lock
        .lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("D234 lock commit");
    d234_lock.wait_locked(T).expect("D234 locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("0")
                && s.get("idle_inhibited").map(String::as_str) == Some("0")
        },
        T,
        "D234 lock releases idle inhibitor honor",
    );
    let lock_capture = capture_raw(&sess.runtime_dir, &capture_request_json(ns_id, None, None));
    assert_capture_error(&lock_capture, "locked");
    d234_lock.unlock_and_destroy().expect("D234 unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("1")
                && s.get("idle_inhibited").map(String::as_str) == Some("1")
                && s.get("wm_special_active").map(String::as_str) == Some("d234spec")
        },
        T,
        "D234 unlock restores idle inhibitor and special",
    );
    wait_quiet(&sess, "D234 unlock quiet");
    let ns_denied_unlock = capture_raw(&sess.runtime_dir, &capture_request_json(ns_id, None, None));
    assert_capture_error(&ns_denied_unlock, "capture_unavailable");
    let (_, d234_post_unlock_pixels) = wait_stable_pixels(
        &sess,
        d234_new_epoch,
        STEP_BOUND,
        |_| true,
        "D234 post-unlock pixels",
    );
    assert_eq!(
        d234_post_unlock_pixels, d234_pre_kill_pixels,
        "D234 no_dim frame exact after lock"
    );

    ctl_ok(&sess, "omarchy-toggle-special d234spec");
    sess.wait_status(
        |s| {
            s.get("wm_special_active").map(String::as_str) == Some("-")
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("0")
        },
        T,
        "D234 hidden special releases idle inhibitor",
    );
    ctl_ok(&sess, &format!("omarchy-move-window {idle_id} 1 follow"));
    sess.wait_status(
        |s| {
            s.get("idle_window_inhibitors").map(String::as_str) == Some("1")
                && s.get("idle_inhibited").map(String::as_str) == Some("1")
        },
        T,
        "D234 returning idle window restores inhibitor",
    );
    wait_quiet(&sess, "D234 post-return quiet");
    wait_d234_geom(
        &nf_key,
        (4, 4, 100, 80),
        "D234 nf geometry after idle return",
    );
    wait_d234_geom(
        &idle_key,
        (216, 4, 100, 80),
        "D234 idle geometry after return",
    );
    wait_d234_geom(
        &ns_key,
        (110, 4, 100, 80),
        "D234 ns geometry after idle return",
    );
    focus_window_key(&sess, &ns_key);
    wait_focus(&sess, &ns_key, "D234 focus ns after returning idle window");
    broker.pointer_move(2, 2);
    wait_quiet(&sess, "D234 park before post-kill nofollow");
    let pre_hover = sess.status();
    assert_eq!(
        pre_hover["wm_no_follow_mouse_keys"], nf_key,
        "D234 no_follow flag key before hover"
    );
    assert_eq!(pre_hover["wm_focus"], ns_key, "D234 focus before hover");
    broker.pointer_move(50, 50);
    sess.wait_status(
        |s| s.get("pointer_focus") == Some(&nf_key),
        T,
        "D234 nofollow pointer focus after worker kill",
    );
    wait_quiet(&sess, "D234 post-kill nofollow quiet");
    let post_hover_status = sess.status();
    let post_hover_ws = inspect_workspace(&sess);
    let actual_focus_key = post_hover_status["wm_focus"].clone();
    let actual_focus_app = array_field(&post_hover_ws, "windows")
        .iter()
        .find(|w| w.field("key").and_then(JsonValue::as_str) == Some(actual_focus_key.as_str()))
        .and_then(|w| w.field("app_id").and_then(JsonValue::as_str));
    assert_eq!(
        post_hover_status["wm_focus"], ns_key,
        "no_follow_mouse preserved after worker kill; nf_key={nf_key} nf_app={:?} actual={actual_focus_key} actual_app={actual_focus_app:?} flag_keys={} pointer_focus={} keys={:?}",
        window_by_key(&post_hover_ws, &nf_key).field("app_id").and_then(JsonValue::as_str),
        post_hover_status["wm_no_follow_mouse_keys"],
        post_hover_status["pointer_focus"],
        post_hover_ws
    );
    d_nf.terminate();
    d_nd.terminate();
    d_idle.terminate();
    d_aspect.terminate();
    d_ns.terminate();
    wait_until(
        || {
            inspect_workspace(&sess)
                .field("windows")
                .and_then(JsonValue::as_array)
                .is_some_and(|w| w.is_empty())
        },
        T,
        "D234 cleanup workspace",
    )
    .expect("D234 cleanup workspace");
    lines.push(format!(
        "scenario=window_rule_enforcement result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 request=pinned-config real=foot-{foot_version} no_follow_mouse=hover_refused click_focus tag_toggle worker_kill no_dim=special_dim_153 undimmed no_dim_tag_toggle lock worker_kill idle_inhibit=status_window_inhibitors tag_toggle lock worker_kill keep_aspect_ratio=absolute_180x108 tag_disable_exact pointer_190x114 capture_ok worker_kill no_screen_share=capture_unavailable tag_allow_capture remove_deny lock_denied worker_kill ms={}",
        t_d234.elapsed().as_millis()
    ));

    // --- D8: persistent Lua event callbacks, live queries and closed dispatch (D200) ---
    let t_events = Instant::now();
    let switch_home = sess.ctl("omarchy-workspace 1");
    assert!(
        switch_home.starts_with("ok"),
        "switch workspace 1: {switch_home}"
    );
    wait_until(
        || {
            let status = sess.status();
            status.get("workspace").map(String::as_str) == Some("1")
                && status.get("wm_windows").map(String::as_str) == Some("0")
                && status.get("wm_special_active").map(String::as_str) == Some("-")
        },
        T,
        "clean workspace for Lua event callbacks",
    )
    .expect("clean workspace for Lua event callbacks");
    let pinned_open_before = lua_log_count(
        &lua_log,
        "event callback_done id=12 status=ok event=window.open",
    );
    let event_config = r#"hl.config({ general = { gaps_in = 5, gaps_out = 10, border_size = 0 } })
hl.on("config.reloaded", function() end)
hl.on("window.active", function(window) end)
hl.on("window.update_rules", function(window) end)
hl.on("workspace.created", function(ws) end)
hl.on("window.open", function(window)
  if not window then return end
  local class = window.class or ""
  local active = hl.get_active_window()
  local mon = hl.get_active_monitor()
  assert(mon and mon.name == "HEADLESS-1" and #hl.get_monitors() == 1)
  assert(hl.get_workspace(window.workspace.id) ~= nil)
  if class == "pikes-gtk-fixture" then
    assert(active and active.address == window.address)
    assert(#hl.get_windows({ class = class }) >= 1)
    hl.dispatch(hl.dsp.window.tag({ tag = "+d200-gtk", window = window }))
    hl.dispatch(hl.dsp.window.float({ action = "on", window = window }))
    hl.dispatch(hl.dsp.window.resize({ x = 200, y = 120, window = window }))
    hl.dispatch(hl.dsp.window.move({ x = 40, y = 50, window = window }))
  elseif class == "pikes-qt-fixture" then
    hl.dispatch(hl.dsp.window.tag({ tag = "+d200-qt", window = window }))
    hl.dispatch(hl.dsp.window.float({ action = "on", window = window }))
    hl.dispatch(hl.dsp.window.resize({ x = 200, y = 120, window = window }))
    hl.dispatch(hl.dsp.window.center({ window = window }))
  elseif class == "d200-foot" then
    hl.dispatch(hl.dsp.window.tag({ tag = "+d200-foot", window = window }))
    hl.dispatch(hl.dsp.window.float({ action = "on", window = window }))
    hl.dispatch(hl.dsp.window.resize({ x = 180, y = 100, window = window }))
    hl.dispatch(hl.dsp.window.move({ workspace = "2", follow = true, window = window }))
  end
end)
hl.on("window.move_to_workspace", function(window, workspace)
  if workspace and workspace.id == 2 and window and window.class == "d200-foot"
      and window.workspace and window.workspace.id == 2 then
    hl.timer(function()
      local current = hl.get_window("address:" .. window.address)
      if current then
        hl.dispatch(hl.dsp.window.tag({ tag = "-d200-foot", window = current }))
        hl.dispatch(hl.dsp.window.tag({ tag = "+moved2", window = current }))
        hl.dispatch(hl.dsp.window.center({ window = current }))
      end
    end, { timeout = 1, type = "oneshot" })
  end
end)
hl.on("workspace.special_active", function(ws, mon)
  if ws and ws.name == "special:qconsole" and mon and mon.name == "HEADLESS-1" then
    local active = hl.get_active_window()
    if active then
      hl.dispatch(hl.dsp.window.tag({ tag = "+special", window = active }))
    end
  end
end)
hl.on("window.fullscreen", function(window)
  if window and window.fullscreen > 0 then
    hl.dispatch(hl.dsp.window.tag({ tag = "+fullscreen", window = window }))
  elseif window then
    hl.dispatch(hl.dsp.window.tag({ tag = "+unfull", window = window }))
  end
end)
hl.on("window.destroy", function(window) end)
"#;
    fs::write(&lua_fx.config, event_config).expect("write D200 event config");
    lua.send_line("reload");
    wait_log_contains(
        &lua_log,
        "event install_ok reload=1 gen=3 records=0 native=0 aliases=0 skipped=0 duplicate_shadows=0 globals=0",
        "D200 event config install",
    );
    wait_log_contains(
        &lua_log,
        "status=ok event=config.reloaded",
        "D200 config.reloaded callback",
    );
    thread::sleep(Duration::from_millis(260));

    let mut ev_gtk = spawn_app(&sess, &gtk_bin, "d200-gtk", AppKind::Gtk);
    wait_log_line(&mut ev_gtk, "ready", APP_T);
    let gtk_ev_entry = wait_window(&sess, GTK_APP_ID, APP_T);
    let gtk_ev_key = str_field(&gtk_ev_entry, "key").to_string();
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            parse_wm_layout(&sess.status())
                .is_ok_and(|layout| layout_geom(&layout, &gtk_ev_key) == Some((40, 50, 200, 120)))
                && state_window_tags(&state, &gtk_ev_key).contains(&"d200-gtk".to_string())
                && state_window_meta(&state, &gtk_ev_key)
                    .get(1)
                    .is_some_and(|v| v == "1")
        },
        APP_T,
        "real GTK3 callback tag/float/resize/move geometry",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; state={}; log={}",
            sess.ctl("omarchy-state"),
            bounded(&lua.log_text())
        )
    });
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 100, 100) && pixel_is_bg(&pixels, 39, 100)
            })
        },
        APP_T,
        "real GTK3 callback pixel oracle",
    )
    .expect("real GTK3 callback pixel oracle");

    let mut ev_qt = spawn_app(&sess, &qt_bin, "d200-qt", AppKind::Qt);
    wait_log_line(&mut ev_qt, "qt-ready", APP_T);
    let qt_ev_entry = wait_window(&sess, QT_APP_ID, APP_T);
    let qt_ev_key = str_field(&qt_ev_entry, "key").to_string();
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            parse_wm_layout(&sess.status())
                .is_ok_and(|layout| layout_geom(&layout, &qt_ev_key) == Some((60, 60, 200, 120)))
                && state_window_tags(&state, &qt_ev_key).contains(&"d200-qt".to_string())
                && state_window_meta(&state, &qt_ev_key)
                    .get(1)
                    .is_some_and(|v| v == "1")
        },
        APP_T,
        "real Qt6 callback tag/float/resize/center geometry",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; state={}; log={}",
            sess.ctl("omarchy-state"),
            bounded(&lua.log_text())
        )
    });
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 250, 100) && pixel_is_bg(&pixels, 261, 100)
            })
        },
        APP_T,
        "real Qt6 callback pixel oracle",
    )
    .expect("real Qt6 callback pixel oracle");

    let mut ev_foot = spawn_terminal_keys_app(&sess, &terminal_bin, "d200-foot", Some("d200-foot"));
    wait_terminal_ready(&mut ev_foot, APP_T);
    let foot_ev_entry = wait_window(&sess, "d200-foot", APP_T);
    let foot_ev_key = str_field(&foot_ev_entry, "key").to_string();
    let foot_ev_id = u64_field(&foot_ev_entry, "window_id");
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            let status = sess.status();
            let tags = state_window_tags(&state, &foot_ev_key);
            status.get("workspace").map(String::as_str) == Some("2")
                && parse_wm_layout(&status).is_ok_and(|layout| {
                    layout_geom(&layout, &foot_ev_key) == Some((70, 70, 180, 100))
                })
                && tags.contains(&"moved2".to_string())
                && !tags.contains(&"d200-foot".to_string())
        },
        APP_T,
        "real foot move_to_workspace timer tag swap and center",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; state={}; log={}",
            sess.ctl("omarchy-state"),
            bounded(&lua.log_text())
        )
    });
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 100, 100) && pixel_is_bg(&pixels, 69, 100)
            })
        },
        APP_T,
        "real foot callback pixel oracle",
    )
    .expect("real foot callback pixel oracle");

    let full_on = sess.ctl(&format!("omarchy-toggle-fullscreen {foot_ev_id}"));
    assert!(full_on.starts_with("ok"), "D200 fullscreen on: {full_on}");
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            state_window_tags(&state, &foot_ev_key).contains(&"fullscreen".to_string())
                && state_window_meta(&state, &foot_ev_key)
                    .get(2)
                    .is_some_and(|v| v == "2")
        },
        APP_T,
        "real foot fullscreen callback",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", bounded(&lua.log_text())));
    let full_off = sess.ctl(&format!("omarchy-toggle-fullscreen {foot_ev_id}"));
    assert!(
        full_off.starts_with("ok"),
        "D200 fullscreen off: {full_off}"
    );
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            let tags = state_window_tags(&state, &foot_ev_key);
            tags.contains(&"unfull".to_string())
                && state_window_meta(&state, &foot_ev_key)
                    .get(2)
                    .is_some_and(|v| v == "0")
        },
        APP_T,
        "real foot unfullscreen callback",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", bounded(&lua.log_text())));

    let to_special = sess.ctl(&format!(
        "omarchy-move-window {foot_ev_id} special:qconsole follow"
    ));
    assert!(
        to_special.starts_with("ok"),
        "D200 move special: {to_special}"
    );
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            let status = sess.status();
            status.get("wm_special_active").map(String::as_str) == Some("qconsole")
                && state_window_tags(&state, &foot_ev_key).contains(&"special".to_string())
        },
        APP_T,
        "real foot special_active callback",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", bounded(&lua.log_text())));

    let pre_event_kill = wait_quiet(&sess, "pre D200 worker kill quiet");
    let event_epoch = pre_event_kill["epoch"].parse::<u64>().expect("epoch");
    let open_before_kill = lua_log_count(&lua_log, "event callback_done id=");
    let destroy_before_kill = lua_log_count(&lua_log, "event=window.destroy");
    sess.kill_worker(Signal::KILL);
    let event_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > event_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "worker recovery during Lua event callbacks",
    );
    assert_ne!(event_recovered["worker_pid"], pre_event_kill["worker_pid"]);
    thread::sleep(Duration::from_millis(220));
    assert_eq!(
        lua_log_count(&lua_log, "event=window.destroy"),
        destroy_before_kill,
        "worker recovery must not emit spurious destroy events"
    );
    let event_state = sess.ctl("omarchy-state");
    let event_tags = state_window_tags(&event_state, &foot_ev_key);
    for tag in ["moved2", "special", "fullscreen", "unfull"] {
        assert!(
            event_tags.contains(&tag.to_string()),
            "D200 state tag {tag} missing after worker recovery: {event_state}"
        );
    }
    assert_eq!(
        lua_log_count(
            &lua_log,
            "event callback_done id=12 status=ok event=window.open",
        ),
        pinned_open_before,
        "reload must cancel old pinned window.open callbacks"
    );
    assert_eq!(lua_log_count(&lua_log, "event callback_error"), 0);
    assert_eq!(lua_log_count(&lua_log, "event callback_timeout"), 0);
    let _ = open_before_kill;
    ev_foot.terminate();
    ev_gtk.terminate();
    ev_qt.terminate();
    wait_until(
        || {
            let status = sess.status();
            status.get("wm_windows").map(String::as_str) == Some("0")
        },
        T,
        "D200 clients retired",
    )
    .expect("D200 clients retired");
    lines.push(format!(
        "scenario=lua_event_callbacks result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 events=config.reloaded,window.open,window.active,window.update_rules,workspace.created,window.move_to_workspace,workspace.special_active,window.fullscreen,window.destroy real=gtk3-{gtk_version},qt6-{qt_version},foot-{foot_version} queries=active_window,get_active_monitor,get_monitors,get_workspace,get_windows_filter dispatch=tag,float,resize_abs,move_xy,center,workspace_move_follow geometry_gtk=40,50,200x120 geometry_qt=60,60,200x120 geometry_foot_timer_center=70,70,180x100 tags=d200-gtk,d200-qt,moved2,special,fullscreen,unfull pixel_oracle=gtk3,qt6,foot worker_kill_preserved=true worker_pid_changed=true reload_cancelled_old=true ms={}",
        t_events.elapsed().as_millis()
    ));

    // --- D8b: per-window opacity rules and stock transparency toggle (D201) ---
    let t_transparency = Instant::now();
    ctl_ok(&sess, "omarchy-workspace 1");
    wait_until(
        || {
            let status = sess.status();
            status.get("workspace").map(String::as_str) == Some("1")
                && status.get("wm_windows").map(String::as_str) == Some("0")
                && status.get("wm_special_active").map(String::as_str) == Some("-")
        },
        T,
        "clean workspace for D201 transparency",
    )
    .expect("clean workspace for D201 transparency");
    wait_quiet(&sess, "pre D201 quiet");

    let pinned_hyprland = Path::new(PINNED_CONFIG).join("hyprland.lua");
    fs::copy(&pinned_hyprland, &lua_fx.config).expect("restore pinned hyprland.lua");
    assert_eq!(
        fs::read(&pinned_hyprland).expect("read pinned hyprland.lua"),
        fs::read(&lua_fx.config).expect("read restored hyprland.lua"),
        "D201 config must be byte-identical to pinned source"
    );
    lua.send_line("reload");
    wait_log_contains(
        &lua_log,
        "event install_ok reload=1 gen=4 records=242 native=96 aliases=95 skipped=8 duplicate_shadows=0 globals=51",
        "D201 pinned config install",
    );
    sess.wait_status(
        |s| {
            s.get("bindings_generation").map(String::as_str) == Some("4")
                && s.get("adapter_rules").map(String::as_str) == Some("74")
        },
        T,
        "D201 pinned adapter ready",
    );
    let d201_rule_line = lua
        .log_text()
        .lines()
        .rev()
        .find(|line| line.starts_with("event rule_unsupported"))
        .unwrap_or("event rule_unsupported total=0")
        .to_string();
    assert!(
        !d201_rule_line.contains("opacity"),
        "D201 opacity rules must be supported: {d201_rule_line}"
    );
    let d201_rule_total = d201_rule_line
        .split_whitespace()
        .find_map(|token| token.strip_prefix("total="))
        .unwrap_or("0")
        .to_string();

    let trans_script =
        Path::new(OMARCHY_PATH).join("bin/omarchy-hyprland-window-transparency-toggle");
    assert!(
        trans_script.is_file(),
        "pinned Omarchy transparency toggle script missing: {}",
        trans_script.display()
    );
    let d201_ctx = RealShellCtx::new(&sess);
    // Session identity is authority-owned for the session lifetime; adapters
    // replaced within this session reuse the registered signature.
    let d201_sig = "d201-transparency";
    let mut d201_hypr = HyprAdapterProc::spawn(&sess, d201_sig);
    assert_eq!(d201_hypr.request("j/status"), HYPR_STATUS_JSON);
    let d201_hyprctl = d201_ctx.bin_dir.join("hyprctl");
    let run_trans = || run_script_tool(&d201_ctx, &d201_ctx.home, &trans_script, &[], d201_sig);
    let assert_trans = |reply: &QsReply, expected_stdout: &str, what: &str| {
        assert!(
            reply.success && reply.stderr.is_empty() && reply.stdout == expected_stdout,
            "D201 {what} script: stdout={:?} stderr={:?}",
            bounded(&reply.stdout),
            bounded(&reply.stderr)
        );
    };
    let getprop = |addr: &str, prop: &str| {
        let window_ref = format!("address:{addr}");
        run_ctx_tool(
            &d201_ctx,
            &d201_hyprctl,
            &["getprop", window_ref.as_str(), prop],
            None,
            Some(d201_sig),
        )
    };
    let wait_getprop = |addr: &str, prop: &str, expected: &str, what: &str| {
        wait_until(
            || {
                let reply = getprop(addr, prop);
                reply.success && reply.stderr.is_empty() && reply.stdout == expected
            },
            T,
            what,
        )
        .unwrap_or_else(|e| {
            let reply = getprop(addr, prop);
            panic!(
                "{e}; stdout={:?} stderr={:?}",
                bounded(&reply.stdout),
                bounded(&reply.stderr)
            )
        });
    };
    let wait_adapter_active = |addr: &str, what: &str| {
        wait_until(
            || {
                d201_hypr
                    .request("j/activewindow")
                    .contains(&format!("\"address\":\"{addr}\""))
            },
            T,
            what,
        )
        .unwrap_or_else(|e| {
            panic!(
                "{e}; active={}",
                bounded(&d201_hypr.request("j/activewindow"))
            )
        });
    };
    let pixel_at = |pixels: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * OUTPUT_WIDTH as usize + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    let blend = |src: [u8; 4], dst: [u8; 4], milli: u16| -> [u8; 4] {
        let m = u32::from(milli);
        let inv = 1000 - m;
        let channel =
            |s: u8, d: u8| -> u8 { ((u32::from(s) * m + u32::from(d) * inv + 500) / 1000) as u8 };
        [
            channel(src[0], dst[0]),
            channel(src[1], dst[1]),
            channel(src[2], dst[2]),
            0xFF,
        ]
    };
    let wait_opacity = |key: &str, active: u16, inactive: u16, opaque: bool, what: &str| {
        wait_until(
            || {
                state_window_opacity(&sess.ctl("omarchy-state"), key)
                    == Some((active, inactive, opaque))
            },
            T,
            what,
        )
        .unwrap_or_else(|e| panic!("{e}; state={}", bounded(&sess.ctl("omarchy-state"))));
    };
    let geometry = |key: &str| -> (i32, i32, u32, u32) {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("D201 parse layout");
        layout_geom(&layout, key)
            .unwrap_or_else(|| panic!("D201 visible layout entry missing for {key}: {layout:?}"))
    };
    let stable =
        |what: &str| -> Vec<u8> { wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, what).1 };
    let state_subset = |state: &str| -> String {
        state
            .lines()
            .filter(|line| {
                line.starts_with("window=")
                    || line.starts_with("window_meta=")
                    || line.starts_with("window_tags=")
                    || line.starts_with("window_pin=")
                    || line.starts_with("window_opacity=")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let opacity_state_subset = |state: &str| -> String {
        state
            .lines()
            .filter(|line| {
                line.starts_with("window_meta=")
                    || line.starts_with("window_tags=")
                    || line.starts_with("window_pin=")
                    || line.starts_with("window_opacity=")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let bg = pikes::backend::software::BACKGROUND;
    let dim = pikes::core::wm::SPECIAL_DIM_ALPHA;
    // High-contrast terminal background so 0.985/0.96/1.0 alpha oracles are
    // distinguishable from the unchanged source pixel.
    let d201_foot_cfg = sess.runtime_dir.join("d201-foot/home/config/foot");
    fs::create_dir_all(&d201_foot_cfg).expect("create D201 foot config dir");
    fs::write(
        d201_foot_cfg.join("foot.ini"),
        "[colors-dark]\nbackground=ffffff\nforeground=000000\n",
    )
    .expect("write D201 foot colors");
    let mut trans_foot = spawn_terminal_keys(&sess, &terminal_bin, "d201-foot");
    wait_terminal_ready(&mut trans_foot, APP_T);
    let trans_entry = wait_window(&sess, "foot", APP_T);
    let trans_key = str_field(&trans_entry, "key").to_string();
    let trans_id = u64_field(&trans_entry, "window_id");
    let trans_addr = format!("0x{trans_id:x}");
    wait_focus(&sess, &trans_key, "D201 terminal focused");
    wait_quiet(&sess, "D201 terminal mapped");
    wait_opacity(&trans_key, 985, 960, false, "D201 terminal rule opacity");
    let trans_state = sess.ctl("omarchy-state");
    let trans_tags = state_window_tags(&trans_state, &trans_key);
    assert!(
        trans_tags.contains(&"terminal*".to_string())
            && trans_tags.contains(&"transparent-window*".to_string()),
        "D201 terminal rule tags missing: {trans_state}"
    );
    wait_hypr_request_contains(
        &d201_hypr,
        "j/clients",
        &format!("\"address\":\"{trans_addr}\""),
        "D201 terminal in adapter snapshot",
    );
    wait_getprop(
        &trans_addr,
        "opacity",
        "0.985\n",
        "D201 terminal initial active getprop",
    );
    wait_getprop(
        &trans_addr,
        "opacity_inactive",
        "0.96\n",
        "D201 terminal initial inactive getprop",
    );
    wait_adapter_active(&trans_addr, "D201 adapter terminal active");
    let initial_frame = stable("D201 terminal initial 985 frame");
    let g_term_single = geometry(&trans_key);
    let c_term_single = (
        g_term_single.0 as usize + g_term_single.2 as usize * 3 / 4,
        g_term_single.1 as usize + g_term_single.3 as usize * 3 / 4,
    );
    let initial_pixel = pixel_at(&initial_frame, c_term_single.0, c_term_single.1);

    // Real pinned script on transparent terminal: rule opacity 1/1 -> opaque 1/1.
    let reply = run_trans();
    assert_trans(&reply, "ok\n", "opaque toggle");
    wait_opacity(&trans_key, 1000, 1000, true, "D201 terminal opaque");
    wait_getprop(
        &trans_addr,
        "opacity",
        "1\n",
        "D201 terminal opaque getprop",
    );
    wait_getprop(
        &trans_addr,
        "opacity_inactive",
        "1\n",
        "D201 terminal opaque inactive getprop",
    );
    wait_quiet(&sess, "D201 terminal opaque quiet");
    let opaque_frame = stable("D201 terminal opaque frame");
    let s_term = pixel_at(&opaque_frame, c_term_single.0, c_term_single.1);
    assert_ne!(s_term, bg, "D201 terminal source pixel must differ from bg");
    let expected_985 = blend(s_term, bg, 985);
    assert_ne!(expected_985, s_term);
    assert_eq!(
        initial_pixel, expected_985,
        "D201 initial active 0.985 opacity pixel oracle"
    );
    let reply = run_trans();
    assert_trans(&reply, "ok\nok\n", "transparent toggle");
    wait_opacity(
        &trans_key,
        985,
        960,
        false,
        "D201 terminal transparent again",
    );
    let trans_state = sess.ctl("omarchy-state");
    let trans_tags = state_window_tags(&trans_state, &trans_key);
    assert!(
        trans_tags.contains(&"transparent".to_string())
            && trans_tags.contains(&"terminal*".to_string())
            && trans_tags.contains(&"transparent-window*".to_string()),
        "D201 terminal tags after toggle: {trans_state}"
    );
    wait_getprop(
        &trans_addr,
        "opacity",
        "0.985\n",
        "D201 terminal restored active getprop",
    );
    wait_getprop(
        &trans_addr,
        "opacity_inactive",
        "0.96\n",
        "D201 terminal restored inactive getprop",
    );
    wait_adapter_active(&trans_addr, "D201 adapter terminal active before restore");
    wait_quiet(&sess, "D201 terminal transparent quiet");
    let restored_trans = stable("D201 terminal restored 985 frame");
    assert_eq!(
        pixel_at(&restored_trans, c_term_single.0, c_term_single.1),
        expected_985,
        "D201 script restore active opacity pixel"
    );

    // Real GTK window: default 1/1, tag-driven rule re-evaluation makes it
    // transparent, then the stock script toggles opaque and back.
    let mut trans_gtk = spawn_app(&sess, &gtk_bin, "d201-gtk", AppKind::Gtk);
    wait_log_line(&mut trans_gtk, "ready", APP_T);
    let gtk_entry = wait_window(&sess, GTK_APP_ID, APP_T);
    let gtk_key = str_field(&gtk_entry, "key").to_string();
    let gtk_id = u64_field(&gtk_entry, "window_id");
    let gtk_addr = format!("0x{gtk_id:x}");
    focus_app(&sess, GTK_APP_ID);
    wait_focus(&sess, &gtk_key, "D201 GTK focused");
    wait_quiet(&sess, "D201 split quiet");
    wait_opacity(&gtk_key, 1000, 1000, false, "D201 GTK default opacity");
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout_geom(&layout, &trans_key).is_some()
                    && layout_geom(&layout, &gtk_key).is_some()
                    && visible_keys(&layout).len() == 2
            })
        },
        T,
        "D201 two-window split layout",
    )
    .expect("D201 two-window split layout");
    wait_hypr_request_contains(
        &d201_hypr,
        "j/clients",
        &format!("\"address\":\"{gtk_addr}\""),
        "D201 GTK in adapter snapshot",
    );
    let g_term = geometry(&trans_key);
    let g_gtk = geometry(&gtk_key);
    let c_term = (
        g_term.0 as usize + g_term.2 as usize * 3 / 4,
        g_term.1 as usize + g_term.3 as usize * 3 / 4,
    );
    let split_frame = stable("D201 split frame GTK active");
    // Static GTK window background below all widgets (local y > 180), so the
    // opacity oracle is independent of GTK focus-ring or widget redraws.
    let c_gtk = (
        g_gtk.0 as usize + 8,
        g_gtk.1 as usize + g_gtk.3 as usize - 8,
    );
    let s_gtk = pixel_at(&split_frame, c_gtk.0, c_gtk.1);
    assert_ne!(s_gtk, bg, "D201 GTK source pixel must differ from bg");
    assert_ne!(blend(s_gtk, bg, 985), s_gtk);
    assert_ne!(blend(s_gtk, bg, 960), s_gtk);
    assert_ne!(blend(s_gtk, bg, 985), blend(s_gtk, bg, 960));
    assert_eq!(
        pixel_at(&split_frame, c_term.0, c_term.1),
        blend(s_term, bg, 960),
        "D201 terminal inactive 0.96 opacity pixel"
    );
    focus_app(&sess, "foot");
    wait_focus(&sess, &trans_key, "D201 terminal refocused");
    wait_quiet(&sess, "D201 terminal focus quiet");
    let terminal_active_frame = stable("D201 terminal active split frame");
    assert_eq!(
        pixel_at(&terminal_active_frame, c_term.0, c_term.1),
        blend(s_term, bg, 985),
        "D201 terminal active 0.985 opacity pixel"
    );
    assert_eq!(
        pixel_at(&terminal_active_frame, c_gtk.0, c_gtk.1),
        s_gtk,
        "D201 GTK default opaque inactive pixel equals source"
    );
    focus_app(&sess, GTK_APP_ID);
    wait_focus(&sess, &gtk_key, "D201 GTK refocused");
    wait_quiet(&sess, "D201 GTK focus quiet");
    wait_getprop(&gtk_addr, "opacity", "1\n", "D201 GTK initial getprop");
    wait_getprop(
        &gtk_addr,
        "opacity_inactive",
        "1\n",
        "D201 GTK initial inactive getprop",
    );
    wait_adapter_active(&gtk_addr, "D201 adapter GTK active");
    let reply = run_trans();
    assert_trans(&reply, "ok\nok\n", "GTK tag re-eval");
    wait_opacity(&gtk_key, 985, 960, false, "D201 GTK transparent via tag");
    let gtk_state = sess.ctl("omarchy-state");
    let gtk_tags = state_window_tags(&gtk_state, &gtk_key);
    assert!(
        gtk_tags.contains(&"transparent".to_string())
            && gtk_tags.contains(&"transparent-window*".to_string()),
        "D201 GTK tag rule tags: {gtk_state}"
    );
    wait_getprop(
        &gtk_addr,
        "opacity",
        "0.985\n",
        "D201 GTK transparent active getprop",
    );
    wait_getprop(
        &gtk_addr,
        "opacity_inactive",
        "0.96\n",
        "D201 GTK transparent inactive getprop",
    );
    wait_quiet(&sess, "D201 GTK tag eval quiet");
    let gtk_transparent_frame = stable("D201 GTK active 985 frame");
    assert_eq!(
        pixel_at(&gtk_transparent_frame, c_gtk.0, c_gtk.1),
        blend(s_gtk, bg, 985),
        "D201 GTK active 0.985 opacity pixel after tag rule"
    );
    assert_eq!(
        pixel_at(&gtk_transparent_frame, c_term.0, c_term.1),
        blend(s_term, bg, 960),
        "D201 terminal inactive pixel with GTK active"
    );
    let reply = run_trans();
    assert_trans(&reply, "ok\n", "GTK opaque toggle");
    wait_opacity(&gtk_key, 1000, 1000, true, "D201 GTK opaque toggle");
    wait_getprop(&gtk_addr, "opacity", "1\n", "D201 GTK opaque getprop");
    wait_getprop(
        &gtk_addr,
        "opacity_inactive",
        "1\n",
        "D201 GTK opaque inactive getprop",
    );
    wait_quiet(&sess, "D201 GTK opaque quiet");
    let gtk_opaque_frame = stable("D201 GTK opaque frame");
    assert_eq!(
        pixel_at(&gtk_opaque_frame, c_gtk.0, c_gtk.1),
        s_gtk,
        "D201 GTK opaque pixel equals source"
    );
    let reply = run_trans();
    assert_trans(&reply, "ok\nok\n", "GTK transparent toggle back");
    wait_opacity(
        &gtk_key,
        985,
        960,
        false,
        "D201 GTK transparent toggle back",
    );
    wait_getprop(
        &gtk_addr,
        "opacity",
        "0.985\n",
        "D201 GTK restored active getprop",
    );
    wait_getprop(
        &gtk_addr,
        "opacity_inactive",
        "0.96\n",
        "D201 GTK restored inactive getprop",
    );
    wait_quiet(&sess, "D201 GTK restored quiet");
    let split_transparent_frame = stable("D201 split transparent frame");
    assert_eq!(
        pixel_at(&split_transparent_frame, c_gtk.0, c_gtk.1),
        blend(s_gtk, bg, 985),
        "D201 GTK restored active opacity pixel"
    );
    assert_eq!(
        pixel_at(&split_transparent_frame, c_term.0, c_term.1),
        blend(s_term, bg, 960),
        "D201 terminal inactive restored pixel"
    );

    // Pin interaction: floating pinned terminal keeps rule opacity active on
    // its workspace and inactive (0.96) while visible over an empty workspace.
    // Move GTK to workspace 2 first so the pinned window is over a uniform bg.
    ctl_ok(&sess, &format!("omarchy-move-window {gtk_id} 2 nofollow"));
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout
                    .iter()
                    .any(|entry| entry.key() == gtk_key && entry.workspace == 2)
            })
        },
        T,
        "D201 GTK moved to workspace 2 for pin test",
    )
    .expect("D201 GTK moved to workspace 2 for pin test");
    focus_app(&sess, "foot");
    wait_focus(&sess, &trans_key, "D201 terminal focus before pin");
    wait_quiet(&sess, "D201 pre-pin quiet");
    let g_term_alone = geometry(&trans_key);
    ctl_ok(&sess, &format!("omarchy-toggle-float {trans_id}"));
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout_geom(&layout, &trans_key).is_some_and(|geom| geom != g_term)
            })
        },
        T,
        "D201 terminal floating geometry",
    )
    .expect("D201 terminal floating geometry");
    ctl_ok(&sess, &format!("omarchy-pin-window {trans_id} on"));
    wait_until(
        || state_window_pin(&sess.ctl("omarchy-state"), &trans_key) == Some(true),
        T,
        "D201 terminal pinned",
    )
    .expect("D201 terminal pinned");
    wait_quiet(&sess, "D201 pinned quiet");
    let g_pin = geometry(&trans_key);
    let c_pin = (
        g_pin.0 as usize + g_pin.2 as usize * 3 / 4,
        g_pin.1 as usize + g_pin.3 as usize * 3 / 4,
    );
    ctl_ok(&sess, &format!("omarchy-set-window-opaque {trans_id} true"));
    wait_opacity(&trans_key, 1000, 1000, true, "D201 pinned opaque source");
    wait_quiet(&sess, "D201 pinned opaque quiet");
    let pin_opaque_frame = stable("D201 pinned opaque frame");
    let s_pin = pixel_at(&pin_opaque_frame, c_pin.0, c_pin.1);
    assert_ne!(s_pin, bg);
    ctl_ok(
        &sess,
        &format!("omarchy-set-window-opaque {trans_id} false"),
    );
    wait_opacity(&trans_key, 985, 960, false, "D201 pinned transparent");
    wait_quiet(&sess, "D201 pinned transparent quiet");
    let pin_frame = stable("D201 pinned active frame");
    assert_eq!(
        pixel_at(&pin_frame, c_pin.0, c_pin.1),
        blend(s_pin, bg, 985),
        "D201 pinned active opacity pixel"
    );
    ctl_ok(&sess, "omarchy-workspace 3");
    wait_until(
        || sess.status().get("workspace").map(String::as_str) == Some("3"),
        T,
        "D201 workspace 3",
    )
    .expect("D201 workspace 3");
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout.iter().any(|entry| {
                    entry.key() == trans_key
                        && entry.workspace == 1
                        && entry.visible
                        && (entry.x, entry.y, entry.tile_w, entry.tile_h) == g_pin
                })
            })
        },
        T,
        "D201 pinned terminal visible over workspace 3",
    )
    .expect("D201 pinned terminal visible over workspace 3");
    wait_quiet(&sess, "D201 workspace 3 quiet");
    let ws3_frame = stable("D201 pinned inactive frame");
    assert_eq!(
        pixel_at(&ws3_frame, c_pin.0, c_pin.1),
        blend(s_pin, bg, 960),
        "D201 pinned inactive opacity pixel over workspace 3"
    );
    assert_eq!(
        state_window_opacity(&sess.ctl("omarchy-state"), &trans_key),
        Some((985, 960, false))
    );
    ctl_ok(&sess, "omarchy-workspace 1");
    wait_until(
        || sess.status().get("workspace").map(String::as_str) == Some("1"),
        T,
        "D201 workspace 1 restored",
    )
    .expect("D201 workspace 1 restored");
    wait_quiet(&sess, "D201 workspace 1 quiet");
    wait_focus(&sess, &trans_key, "D201 pinned terminal focus restored");
    let ws1_frame = stable("D201 pinned active restored frame");
    assert_eq!(
        pixel_at(&ws1_frame, c_pin.0, c_pin.1),
        blend(s_pin, bg, 985),
        "D201 pinned active opacity pixel restored"
    );
    ctl_ok(&sess, &format!("omarchy-pin-window {trans_id} off"));
    wait_until(
        || state_window_pin(&sess.ctl("omarchy-state"), &trans_key) == Some(false),
        T,
        "D201 terminal unpinned",
    )
    .expect("D201 terminal unpinned");
    ctl_ok(&sess, &format!("omarchy-toggle-float {trans_id}"));
    wait_until(
        || {
            parse_wm_layout(&sess.status())
                .is_ok_and(|layout| layout_geom(&layout, &trans_key) == Some(g_term_alone))
        },
        T,
        "D201 terminal tiled alone after float off",
    )
    .expect("D201 terminal tiled alone after float off");
    ctl_ok(&sess, &format!("omarchy-move-window {gtk_id} 1 follow"));
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout_geom(&layout, &trans_key) == Some(g_term)
                    && layout_geom(&layout, &gtk_key) == Some(g_gtk)
            })
        },
        T,
        "D201 split layout restored after pin/floating",
    )
    .expect("D201 split layout restored after pin/floating");
    wait_quiet(&sess, "D201 post-pin quiet");

    // Special workspace: underlying terminal is dimmed (0.6) and inactive
    // (0.96) with exact multiplicative composition; overlay restores exact.
    focus_app(&sess, GTK_APP_ID);
    wait_focus(&sess, &gtk_key, "D201 GTK focus before special");
    wait_quiet(&sess, "D201 pre-special quiet");
    ctl_ok(
        &sess,
        &format!("omarchy-move-window {gtk_id} special:qconsole follow"),
    );
    wait_until(
        || sess.status().get("wm_special_active").map(String::as_str) == Some("qconsole"),
        T,
        "D201 special qconsole active",
    )
    .expect("D201 special qconsole active");
    wait_quiet(&sess, "D201 special quiet");
    let special_frame = stable("D201 special dim+opacity frame");
    assert_eq!(
        pixel_at(&special_frame, c_term.0, c_term.1),
        blend(dim_color(s_term, dim), dim_color(bg, dim), 960),
        "D201 special dim and inactive opacity compose exactly"
    );
    assert_eq!(
        state_window_opacity(&sess.ctl("omarchy-state"), &trans_key),
        Some((985, 960, false))
    );
    ctl_ok(&sess, &format!("omarchy-move-window {gtk_id} 1 follow"));
    wait_until(
        || {
            let status = sess.status();
            status.get("wm_special_active").map(String::as_str) == Some("-")
                && status.get("workspace").map(String::as_str) == Some("1")
        },
        T,
        "D201 special hidden after return",
    )
    .expect("D201 special hidden after return");
    wait_quiet(&sess, "D201 post-special quiet");
    wait_focus(&sess, &gtk_key, "D201 GTK focus after special return");
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout_geom(&layout, &trans_key) == Some(g_term)
                    && layout_geom(&layout, &gtk_key) == Some(g_gtk)
            })
        },
        T,
        "D201 split geometry restored after special",
    )
    .expect("D201 split geometry restored after special");
    let post_special_frame = stable("D201 post special frame");
    assert_eq!(
        post_special_frame, split_transparent_frame,
        "D201 special roundtrip restores exact opacity frame"
    );

    // Group interaction: grouped active member fills the area with its active
    // opacity; group next switches active member opacity; move out restores.
    let group_commands = status_u64(&sess.status(), "wm_commands");
    shortcut(&sess, MOD_SUPER, KEY_G);
    sess.wait_status(
        |s| status_u64(s, "wm_commands") > group_commands,
        T,
        "D201 SUPER+G group create",
    );
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    sess.wait_status(
        |s| s.get("wm_focus").map(String::as_str) == Some(trans_key.as_str()),
        T,
        "D201 focus left before group move",
    );
    shortcut(&sess, MOD_SUPER_ALT, KEY_RIGHT);
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout.len() == 2
                    && layout.iter().filter(|entry| entry.visible).count() == 1
                    && layout.iter().any(|entry| {
                        entry.key() == trans_key
                            && entry.visible
                            && entry.focused
                            && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (12, 12, 296, 216)
                    })
                    && layout
                        .iter()
                        .any(|entry| entry.key() == gtk_key && !entry.visible && entry.tile_w == 0)
            })
        },
        T,
        "D201 grouped active terminal layout",
    )
    .expect("D201 grouped active terminal layout");
    wait_quiet(&sess, "D201 grouped term quiet");
    let grouped_term_frame = stable("D201 grouped active terminal frame");
    let g_group = geometry(&trans_key);
    let c_group = (
        g_group.0 as usize + g_group.2 as usize * 3 / 4,
        g_group.1 as usize + g_group.3 as usize * 3 / 4,
    );
    assert_eq!(
        pixel_at(&grouped_term_frame, c_group.0, c_group.1),
        blend(s_term, bg, 985),
        "D201 grouped active terminal opacity pixel"
    );
    shortcut(&sess, MOD_SUPER_ALT, KEY_TAB);
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout.len() == 2
                    && layout.iter().filter(|entry| entry.visible).count() == 1
                    && layout.iter().any(|entry| {
                        entry.key() == gtk_key
                            && entry.visible
                            && entry.focused
                            && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (12, 12, 296, 216)
                    })
                    && layout.iter().any(|entry| {
                        entry.key() == trans_key && !entry.visible && entry.tile_w == 0
                    })
            })
        },
        T,
        "D201 grouped active GTK layout",
    )
    .expect("D201 grouped active GTK layout");
    wait_quiet(&sess, "D201 grouped gtk quiet");
    ctl_ok(&sess, &format!("omarchy-set-window-opaque {gtk_id} true"));
    wait_opacity(&gtk_key, 1000, 1000, true, "D201 grouped GTK opaque source");
    wait_quiet(&sess, "D201 grouped GTK opaque quiet");
    let grouped_gtk_opaque = stable("D201 grouped GTK opaque frame");
    let s_gtk_group = pixel_at(&grouped_gtk_opaque, c_group.0, c_group.1);
    assert_ne!(s_gtk_group, bg);
    ctl_ok(&sess, &format!("omarchy-set-window-opaque {gtk_id} false"));
    wait_opacity(&gtk_key, 985, 960, false, "D201 grouped GTK transparent");
    wait_quiet(&sess, "D201 grouped GTK transparent quiet");
    let grouped_gtk_frame = stable("D201 grouped GTK active frame");
    assert_eq!(
        pixel_at(&grouped_gtk_frame, c_group.0, c_group.1),
        blend(s_gtk_group, bg, 985),
        "D201 grouped active GTK opacity pixel"
    );
    shortcut(&sess, MOD_SUPER_ALT, KEY_G);
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout_geom(&layout, &trans_key) == Some(g_term)
                    && layout_geom(&layout, &gtk_key) == Some(g_gtk)
                    && layout
                        .iter()
                        .any(|entry| entry.key() == gtk_key && entry.focused)
            })
        },
        T,
        "D201 group move out split layout",
    )
    .expect("D201 group move out split layout");
    wait_quiet(&sess, "D201 post group quiet");
    let post_group_frame = stable("D201 post group frame");
    assert_eq!(
        post_group_frame, split_transparent_frame,
        "D201 group roundtrip restores exact opacity frame"
    );

    // Worker SIGKILL recovery preserves opacity/tags/frame and script works.
    let pre_kill_state = state_subset(&sess.ctl("omarchy-state"));
    let pre_kill_layout = parse_wm_layout(&sess.status()).expect("D201 pre-kill layout");
    let pre_kill_epoch = sess.epoch();
    let pre_kill_worker = sess.worker_pid();
    let pre_kill_frame = stable("D201 pre-kill opacity frame");
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").map(String::as_str) == Some("running")
                && s.get("restoring").map(String::as_str) == Some("0")
                && s.get("in_flight").map(String::as_str) == Some("0")
                && s.get("pending_callbacks").map(String::as_str) == Some("0")
                && s.get("epoch")
                    .and_then(|value| value.parse::<u64>().ok())
                    .is_some_and(|epoch| epoch > pre_kill_epoch)
        },
        STEP_BOUND,
        "D201 worker recovery with opacity windows",
    );
    let recovered_worker: u32 = recovered["worker_pid"]
        .parse()
        .expect("D201 recovered worker pid");
    assert_ne!(recovered_worker, pre_kill_worker);
    assert_eq!(
        parse_wm_layout(&recovered).expect("D201 recovered layout"),
        pre_kill_layout
    );
    wait_until(
        || state_subset(&sess.ctl("omarchy-state")) == pre_kill_state,
        T,
        "D201 opacity/tags/focus state preserved across worker kill",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; pre={pre_kill_state}\npost={}",
            state_subset(&sess.ctl("omarchy-state"))
        )
    });
    wait_getprop(
        &trans_addr,
        "opacity",
        "0.985\n",
        "D201 terminal opacity after recovery",
    );
    wait_getprop(
        &gtk_addr,
        "opacity",
        "0.985\n",
        "D201 GTK opacity after recovery",
    );
    wait_focus(&sess, &gtk_key, "D201 GTK focus after recovery");
    wait_adapter_active(&gtk_addr, "D201 adapter GTK active after recovery");
    wait_quiet(&sess, "D201 post recovery quiet");
    let recovered_frame = stable("D201 recovered opacity frame");
    assert_eq!(recovered_frame, pre_kill_frame);
    let reply = run_trans();
    assert_trans(&reply, "ok\n", "post recovery opaque");
    wait_opacity(&gtk_key, 1000, 1000, true, "D201 post recovery opaque");
    wait_getprop(
        &gtk_addr,
        "opacity",
        "1\n",
        "D201 GTK opaque after recovery getprop",
    );
    wait_quiet(&sess, "D201 post recovery opaque quiet");
    let post_recovery_opaque = stable("D201 post recovery opaque frame");
    assert_eq!(
        pixel_at(&post_recovery_opaque, c_gtk.0, c_gtk.1),
        s_gtk,
        "D201 post-recovery script opaque pixel"
    );
    let reply = run_trans();
    assert_trans(&reply, "ok\nok\n", "post recovery transparent");
    wait_opacity(&gtk_key, 985, 960, false, "D201 post recovery transparent");
    wait_quiet(&sess, "D201 post recovery transparent quiet");
    let post_recovery_frame = stable("D201 post recovery transparent frame");
    assert_eq!(
        pixel_at(&post_recovery_frame, c_gtk.0, c_gtk.1),
        blend(s_gtk, bg, 985),
        "D201 post-recovery script transparent pixel"
    );

    // Lock: exact opaque lock frame independent of window opacity; unlock
    // restores the exact pre-lock opacity frame and state.
    focus_app(&sess, GTK_APP_ID);
    wait_focus(&sess, &gtk_key, "D201 GTK focus before lock");
    wait_quiet(&sess, "D201 pre-lock quiet");
    let lock_state = state_subset(&sess.ctl("omarchy-state"));
    let lock_opacity_state = opacity_state_subset(&sess.ctl("omarchy-state"));
    let lock_layout = parse_wm_layout(&sess.status()).expect("D201 pre-lock layout");
    let lock_pre_frame = stable("D201 pre-lock frame");
    let mut d201_lock = LockFixtureClient::connect(&sess.lock_socket_path, true)
        .expect("D201 lock fixture connect");
    d201_lock
        .lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("D201 lock and commit");
    d201_lock.wait_locked(T).expect("D201 locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").map(String::as_str) == Some("locked")
                && s.get("locked").map(String::as_str) == Some("1")
        },
        T,
        "D201 locked status",
    );
    let lock_expected: Vec<u8> = (0..OUTPUT_WIDTH as usize * OUTPUT_HEIGHT as usize)
        .flat_map(|_| [LOCK_COL[0], LOCK_COL[1], LOCK_COL[2], 0xFF])
        .collect();
    let (_, lock_frame) = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels == lock_expected.as_slice(),
        "D201 exact lock frame",
    );
    assert_eq!(lock_frame, lock_expected);
    wait_until(
        || d201_hypr.request("j/activewindow") == "{}",
        T,
        "D201 adapter observes locked empty focus",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; active={}",
            bounded(&d201_hypr.request("j/activewindow"))
        )
    });
    let locked_script = run_trans();
    assert!(
        locked_script.success && locked_script.stdout.is_empty() && locked_script.stderr.is_empty(),
        "D201 locked transparency script must be a clean no-op: stdout={:?} stderr={:?}",
        bounded(&locked_script.stdout),
        bounded(&locked_script.stderr)
    );
    let locked_dispatch = run_ctx_tool(
        &d201_ctx,
        &d201_hyprctl,
        &[
            "dispatch",
            &format!(
                "hl.dsp.window.set_prop({{ window = \"address:{gtk_addr}\", prop = \"opaque\", value = \"toggle\" }})"
            ),
        ],
        None,
        Some(d201_sig),
    );
    assert!(!locked_dispatch.success && locked_dispatch.stdout.is_empty());
    assert!(
        locked_dispatch.stderr.contains("err locked")
            && locked_dispatch.stderr.len() <= 300
            && locked_dispatch.stderr.starts_with("pikes-compat-hypr: "),
        "D201 locked dispatch stderr: {:?}",
        bounded(&locked_dispatch.stderr)
    );
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        opacity_state_subset(&sess.ctl("omarchy-state")),
        lock_opacity_state
    );
    d201_lock.unlock_and_destroy().expect("D201 unlock");
    sess.wait_status(
        |s| s.get("lock_phase").map(String::as_str) == Some("unlocked"),
        T,
        "D201 unlocked status",
    );
    wait_focus(&sess, &gtk_key, "D201 GTK focus after unlock");
    wait_quiet(&sess, "D201 post-unlock quiet");
    wait_until(
        || parse_wm_layout(&sess.status()).is_ok_and(|layout| layout == lock_layout),
        T,
        "D201 post-unlock layout restored",
    )
    .expect("D201 post-unlock layout restored");
    wait_until(
        || state_subset(&sess.ctl("omarchy-state")) == lock_state,
        T,
        "D201 post-unlock state restored",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; pre={lock_state}\npost={}",
            state_subset(&sess.ctl("omarchy-state"))
        )
    });
    let post_unlock_frame = stable("D201 post-unlock opacity frame");
    assert_eq!(
        post_unlock_frame, lock_pre_frame,
        "D201 unlock restores exact opacity frame"
    );

    // Pinned toggles/window-opaque.lua: an opaque rule for transparent-window
    // tagged windows forces effective 1/1 even after the transparency tag.
    let pinned_text = fs::read_to_string(&pinned_hyprland).expect("read pinned hyprland.lua");
    fs::write(
        &lua_fx.config,
        format!("{pinned_text}\nrequire(\"default.hypr.toggles.window-opaque\")\n"),
    )
    .expect("write pinned config with window-opaque rule");
    lua.send_line("reload");
    wait_log_contains(
        &lua_log,
        "event install_ok reload=1 gen=5 records=242 native=96 aliases=95 skipped=8 duplicate_shadows=0 globals=51",
        "D201 window-opaque config install",
    );
    sess.wait_status(
        |s| {
            s.get("bindings_generation").map(String::as_str) == Some("5")
                && s.get("adapter_rules").map(String::as_str) == Some("75")
        },
        T,
        "D201 window-opaque adapter ready",
    );
    let opaque_rule_line = lua
        .log_text()
        .lines()
        .rev()
        .find(|line| line.starts_with("event rule_unsupported"))
        .unwrap_or("event rule_unsupported total=0")
        .to_string();
    assert!(
        !opaque_rule_line.contains("opacity"),
        "D201 window-opaque opacity rules must be supported: {opaque_rule_line}"
    );
    let opaque_rule_total = opaque_rule_line
        .split_whitespace()
        .find_map(|token| token.strip_prefix("total="))
        .unwrap_or("0")
        .to_string();
    let tag_reply = ctl_ok(
        &sess,
        &format!("omarchy-tag-window {trans_id} +d201-opaque-rule"),
    );
    assert_eq!(
        tag_reply.trim_end(),
        format!("ok wm-tag-window {trans_id} +d201-opaque-rule")
    );
    wait_opacity(
        &trans_key,
        1000,
        1000,
        false,
        "D201 window-opaque rule re-eval",
    );
    let opaque_rule_state = sess.ctl("omarchy-state");
    let opaque_rule_tags = state_window_tags(&opaque_rule_state, &trans_key);
    for tag in [
        "transparent",
        "d201-opaque-rule",
        "terminal*",
        "transparent-window*",
    ] {
        assert!(
            opaque_rule_tags.contains(&tag.to_string()),
            "D201 window-opaque tag {tag} missing: {opaque_rule_state}"
        );
    }
    wait_getprop(
        &trans_addr,
        "opacity",
        "1\n",
        "D201 window-opaque rule active getprop",
    );
    wait_getprop(
        &trans_addr,
        "opacity_inactive",
        "1\n",
        "D201 window-opaque rule inactive getprop",
    );
    focus_app(&sess, GTK_APP_ID);
    wait_focus(&sess, &gtk_key, "D201 GTK focus window-opaque");
    wait_quiet(&sess, "D201 window-opaque quiet");
    let opaque_rule_frame = stable("D201 window-opaque frame");
    assert_eq!(
        pixel_at(&opaque_rule_frame, c_term.0, c_term.1),
        s_term,
        "D201 window-opaque terminal inactive pixel equals source"
    );
    assert_eq!(
        pixel_at(&opaque_rule_frame, c_gtk.0, c_gtk.1),
        blend(s_gtk, bg, 985),
        "D201 window-opaque GTK active opacity pixel"
    );
    focus_app(&sess, "foot");
    wait_focus(&sess, &trans_key, "D201 terminal focus window-opaque");
    wait_adapter_active(&trans_addr, "D201 adapter terminal active window-opaque");
    wait_getprop(
        &trans_addr,
        "opacity",
        "1\n",
        "D201 window-opaque terminal active getprop",
    );
    wait_quiet(&sess, "D201 window-opaque terminal quiet");
    let reply = run_trans();
    assert_trans(&reply, "ok\nok\n", "window-opaque script no-op");
    wait_opacity(
        &trans_key,
        1000,
        1000,
        false,
        "D201 window-opaque script no-op state",
    );
    wait_quiet(&sess, "D201 window-opaque script quiet");
    let opaque_after_script = stable("D201 window-opaque after script frame");
    assert_eq!(
        pixel_at(&opaque_after_script, c_term.0, c_term.1),
        s_term,
        "D201 window-opaque stays 1/1 after script"
    );

    trans_foot.terminate();
    trans_gtk.terminate();
    wait_until(
        || sess.status().get("wm_windows").map(String::as_str) == Some("0"),
        T,
        "D201 clients retired",
    )
    .expect("D201 clients retired");
    assert!(lua.alive(), "D201 Lua adapter exited");
    assert!(d201_hypr.alive(), "D201 hypr adapter exited");
    d201_hypr.terminate();
    lines.push(format!(
        "scenario=window_transparency_toggle result=PASS claim=pikes_only script=omarchy-hyprland-window-transparency-toggle shim=private_path_hyprctl adapter=pikes-compat-lua+lua-5.5.1 rules=74 window_opaque_rule_rules=75 rule_unsupported_total={d201_rule_total} window_opaque_rule_unsupported_total={opaque_rule_total} getprop_initial=0.985,0.96 getprop_opaque=1,1 getprop_restored=0.985,0.96 active_opacity=985 inactive_opacity=960 opaque_pixel_equal_source=true rule_reeval_tag=true gtk_initial=1000,1000 gtk_tag_reeval=985,960 gtk_toggle_cycle=true pin_inactive_cycle=true special_dim_opacity_exact=true group_active_member_exact=true group_roundtrip_exact=true window_opaque_rule=1,1 window_opaque_pixel_undimmed=true window_opaque_script_noop=true worker_kill_preserved=true worker_pid_changed=true frame_exact=true lock_frame_exact=true lock_script_noop=true lock_dispatch_refused=true unlock_frame_exact=true ms={}",
        t_transparency.elapsed().as_millis()
    ));
    lines.push(
        "scenario=window_blur result=SKIP reason=window/layer blur, backdrop-filter and frosted glass are not rendered by the bounded software compositor; only bounded opacity alpha composition is claimed claim=pikes_only".to_string(),
    );
    lines.push(
        "scenario=window_glassy_toggle result=SKIP reason=pinned toggles/window-glassy.lua combines global opacity 0.75 0.75 with blur/glassy effects; blur is unsupported and not rendered, so only the closed opacity rule capability (including 0.75 formatting) is unit-tested claim=pikes_only".to_string(),
    );

    // --- D9: bounded rule size/move expressions and pin (D209) ---
    let t_rule_expr = Instant::now();
    ctl_ok(&sess, "omarchy-workspace 1");
    wait_until(
        || {
            let status = sess.status();
            status.get("workspace").map(String::as_str) == Some("1")
                && status.get("wm_windows").map(String::as_str) == Some("0")
                && status.get("wm_special_active").map(String::as_str) == Some("-")
        },
        T,
        "clean workspace for D209 rule expressions",
    )
    .expect("clean workspace for D209 rule expressions");
    wait_quiet(&sess, "pre D209 rule expressions quiet");
    let pinned_hyprland = Path::new(PINNED_CONFIG).join("hyprland.lua");
    fs::copy(&pinned_hyprland, &lua_fx.config).expect("restore pinned hyprland.lua for D209");
    assert_eq!(
        fs::read(&pinned_hyprland).expect("read pinned hyprland.lua"),
        fs::read(&lua_fx.config).expect("read D209 restored hyprland.lua"),
        "D209 config must be byte-identical to unmodified pinned source"
    );
    lua.send_line("reload");
    wait_log_contains(
        &lua_log,
        "event install_ok reload=1 gen=6 records=242 native=96 aliases=95 skipped=8 duplicate_shadows=0 globals=51",
        "D209 pinned config install",
    );
    sess.wait_status(
        |s| {
            s.get("bindings_generation").map(String::as_str) == Some("6")
                && s.get("adapter_rules").map(String::as_str) == Some("74")
        },
        T,
        "D209 pinned adapter ready",
    );
    let d209_rule_line = lua
        .log_text()
        .lines()
        .rev()
        .find(|line| line.starts_with("event rule_unsupported"))
        .unwrap_or("event rule_unsupported total=0")
        .to_string();
    assert!(
        !d209_rule_line.contains(",pin:")
            && !d209_rule_line.contains("size_expression")
            && !d209_rule_line.contains("move_expression"),
        "D209 pin and size/move expressions must be supported: {d209_rule_line}"
    );
    assert!(
        !d209_rule_line.contains("opacity"),
        "D209 opacity must remain supported: {d209_rule_line}"
    );
    let d209_rule_total = d209_rule_line
        .split_whitespace()
        .find_map(|token| token.strip_prefix("total="))
        .unwrap_or("0")
        .to_string();
    let d209_reasons = d209_rule_line
        .split("reasons=")
        .nth(1)
        .unwrap_or("-")
        .to_string();
    assert_eq!(
        d209_rule_total, "22",
        "D209 real pinned unsupported rule count: {d209_rule_line}"
    );
    let usable = parse_usable_area(&sess.status()).expect("D209 usable area");
    assert_eq!(
        usable,
        (0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT),
        "D209 expects the unbounded 320x240 lab output without reserved layer area"
    );
    let expected_geom = (242i32, 157i32, 38u32, 43u32);
    let border = sess
        .status()
        .get("wm_border_size")
        .and_then(|value| value.parse::<u32>().ok())
        .expect("D209 pinned config border size");
    assert_eq!(border, 2, "D209 pinned config border size");
    let expected_outer = (
        expected_geom.0 - border as i32,
        expected_geom.1 - border as i32,
        expected_geom.2 + 2 * border,
        expected_geom.3 + 2 * border,
    );
    let d209_sig = d201_sig;
    let mut d209_hypr = HyprAdapterProc::spawn(&sess, d209_sig);
    assert_eq!(d209_hypr.request("j/status"), HYPR_STATUS_JSON);
    let d209_ctx = RealShellCtx::new(&sess);
    let d209_hyprctl = d209_ctx.bin_dir.join("hyprctl");

    let mut d209_foot = spawn_terminal_keys_app(
        &sess,
        &terminal_bin,
        "d209-focus-foot",
        Some("d209-focus-foot"),
    );
    wait_terminal_ready(&mut d209_foot, APP_T);
    wait_until(
        || find_window(&sess, "d209-focus-foot").is_some(),
        APP_T,
        "D209 focused foot mapped",
    )
    .expect("D209 focused foot mapped");
    let d209_foot_entry = wait_window(&sess, "d209-focus-foot", APP_T);
    let d209_foot_key = str_field(&d209_foot_entry, "key").to_string();
    focus_app(&sess, "d209-focus-foot");
    wait_focus(&sess, &d209_foot_key, "D209 focus foot focused");
    wait_quiet(&sess, "D209 focus foot quiet");

    let mut d209_webcam = spawn_app_with_args(
        &sess,
        &gtk_bin,
        "d209-webcam",
        AppKind::Gtk,
        &[
            "--app-id",
            "WebcamOverlay-small",
            "--title",
            "WebcamOverlay",
        ],
    );
    wait_log_line(&mut d209_webcam, "ready", APP_T);
    let webcam_entry = wait_window(&sess, "WebcamOverlay-small", APP_T);
    assert_eq!(str_field(&webcam_entry, "title"), "WebcamOverlay");
    let webcam_key = str_field(&webcam_entry, "key").to_string();
    let webcam_id = u64_field(&webcam_entry, "window_id");
    let webcam_addr = format!("0x{webcam_id:x}");
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout.iter().any(|entry| {
                    entry.key() == webcam_key
                        && entry.visible
                        && (entry.x, entry.y, entry.tile_w, entry.tile_h) == expected_geom
                        && (
                            entry.x - border as i32,
                            entry.y - border as i32,
                            entry.tile_w + 2 * border,
                            entry.tile_h + 2 * border,
                        ) == expected_outer
                        && entry.configured_w == expected_geom.2
                        && entry.configured_h == expected_geom.3
                })
            })
        },
        T,
        "D209 webcam expression size/move geometry",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; key={webcam_key} expected_outer={expected_outer:?} expected_inner={expected_geom:?} border={border} layout={:?} state={}",
            parse_wm_layout(&sess.status()),
            sess.ctl("omarchy-state")
        )
    });
    wait_focus(
        &sess,
        &d209_foot_key,
        "D209 no_initial_focus kept first window focus",
    );
    wait_until(
        || state_window_pin(&sess.ctl("omarchy-state"), &webcam_key) == Some(true),
        T,
        "D209 webcam rule pin true",
    )
    .expect("D209 webcam rule pin true");
    let d209_state = sess.ctl("omarchy-state");
    let webcam_meta = state_window_meta(&d209_state, &webcam_key);
    assert_eq!(
        webcam_meta.get(1).map(String::as_str),
        Some("1"),
        "D209 webcam rule float true: {d209_state}"
    );
    let clients_reply = run_ctx_tool(
        &d209_ctx,
        &d209_hyprctl,
        &["clients", "-j"],
        None,
        Some(d209_sig),
    );
    assert!(
        clients_reply.success && clients_reply.stderr.is_empty(),
        "D209 hyprctl clients -j failed: stdout={:?} stderr={:?}",
        bounded(&clients_reply.stdout),
        bounded(&clients_reply.stderr)
    );
    let clients_value =
        pikes::core::control::parse_json(clients_reply.stdout.trim_end(), 64 * 1024)
            .expect("parse D209 hyprctl clients JSON");
    let clients = clients_value.as_array().expect("D209 clients array");
    let webcam_client = clients
        .iter()
        .find(|entry| str_field(entry, "address") == webcam_addr)
        .unwrap_or_else(|| panic!("D209 webcam client {webcam_addr} missing"));
    assert_eq!(
        webcam_client.field("pinned").and_then(JsonValue::as_bool),
        Some(true),
        "D209 hyprctl clients -j pinned truth"
    );
    assert_eq!(
        webcam_client.field("floating").and_then(JsonValue::as_bool),
        Some(true),
        "D209 hyprctl clients -j floating truth"
    );
    let foot_client = clients
        .iter()
        .find(|entry| str_field(entry, "class") == "d209-focus-foot")
        .expect("D209 foot client present");
    assert_eq!(
        foot_client.field("pinned").and_then(JsonValue::as_bool),
        Some(false),
        "D209 unpinned foot remains false"
    );

    let webcam_pixel = (
        expected_outer.0 as usize + 19,
        expected_outer.1 as usize + 21,
    );
    let foot_pixel = (100usize, 100usize);
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, webcam_pixel.0, webcam_pixel.1)
                    && !pixel_is_bg(&pixels, foot_pixel.0, foot_pixel.1)
            })
        },
        APP_T,
        "D209 webcam and foot pixel oracle",
    )
    .expect("D209 webcam and foot pixel oracle");
    let (_, d209_ws1_pixels) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "D209 workspace 1 frame");
    let d209_webcam_pixel = pixel_at(&d209_ws1_pixels, webcam_pixel.0, webcam_pixel.1);
    assert!(!pixel_is_bg(
        &d209_ws1_pixels,
        webcam_pixel.0,
        webcam_pixel.1
    ));
    ctl_ok(&sess, "omarchy-workspace 2");
    wait_until(
        || sess.status().get("workspace").map(String::as_str) == Some("2"),
        T,
        "D209 workspace 2",
    )
    .expect("D209 workspace 2");
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout.iter().any(|entry| {
                    entry.key() == webcam_key
                        && entry.workspace == 1
                        && entry.visible
                        && (entry.x, entry.y, entry.tile_w, entry.tile_h) == expected_geom
                        && (
                            entry.x - border as i32,
                            entry.y - border as i32,
                            entry.tile_w + 2 * border,
                            entry.tile_h + 2 * border,
                        ) == expected_outer
                }) && layout.iter().any(|entry| {
                    entry.key() == d209_foot_key && entry.workspace == 1 && !entry.visible
                })
            }) && sess.read_output().is_some_and(|(_, pixels)| {
                pixel_at(&pixels, webcam_pixel.0, webcam_pixel.1) == d209_webcam_pixel
                    && pixel_is_bg(&pixels, foot_pixel.0, foot_pixel.1)
            })
        },
        T,
        "D209 pinned webcam visible with exact pixels on workspace 2",
    )
    .unwrap_or_else(|e| {
        let status = sess.status();
        let layout = parse_wm_layout(&status).ok();
        panic!(
            "{e}; workspace={:?} layout={layout:?} state={}",
            status.get("workspace"),
            sess.ctl("omarchy-state")
        )
    });
    assert_eq!(
        state_window_pin(&sess.ctl("omarchy-state"), &webcam_key),
        Some(true),
        "D209 pin survives workspace switch"
    );
    ctl_ok(&sess, "omarchy-workspace 1");
    wait_until(
        || sess.status().get("workspace").map(String::as_str) == Some("1"),
        T,
        "D209 workspace 1 restored",
    )
    .expect("D209 workspace 1 restored");
    wait_focus(&sess, &d209_foot_key, "D209 focus restored");
    wait_quiet(&sess, "D209 workspace 1 restored quiet");
    let (_, d209_pre_kill_pixels) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "D209 pre-kill stable frame");
    assert_eq!(
        pixel_at(&d209_pre_kill_pixels, webcam_pixel.0, webcam_pixel.1),
        d209_webcam_pixel
    );
    assert!(!pixel_is_bg(
        &d209_pre_kill_pixels,
        foot_pixel.0,
        foot_pixel.1
    ));
    let d209_pre_layout = parse_wm_layout(&sess.status()).expect("D209 pre-kill layout");
    let d209_pre_epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let d209_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > d209_pre_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "D209 worker recovery with expression rule window",
    );
    assert_eq!(
        parse_wm_layout(&d209_recovered).expect("D209 recovered layout"),
        d209_pre_layout
    );
    let d209_state = sess.ctl("omarchy-state");
    assert_eq!(
        state_window_pin(&d209_state, &webcam_key),
        Some(true),
        "D209 pin preserved across worker kill"
    );
    assert_eq!(
        state_window_meta(&d209_state, &webcam_key)
            .get(1)
            .map(String::as_str),
        Some("1"),
        "D209 floating preserved across worker kill"
    );
    let d209_new_epoch = sess.epoch();
    let (_, d209_recovered_pixels) = wait_stable_pixels(
        &sess,
        d209_new_epoch,
        STEP_BOUND,
        |_| true,
        "D209 recovered frame",
    );
    assert_eq!(d209_recovered_pixels, d209_pre_kill_pixels);
    wait_focus(
        &sess,
        &d209_foot_key,
        "D209 focus preserved across worker kill",
    );
    d209_webcam.assert_alive("D209 webcam after worker recovery");
    d209_foot.assert_alive("D209 foot after worker recovery");
    assert!(lua.alive(), "D209 Lua adapter exited");
    assert!(d209_hypr.alive(), "D209 hypr adapter exited");
    d209_webcam.terminate();
    d209_foot.terminate();
    wait_until(
        || sess.status().get("wm_windows").map(String::as_str) == Some("0"),
        T,
        "D209 clients retired",
    )
    .expect("D209 clients retired");
    d209_hypr.terminate();
    lines.push(format!(
        "scenario=window_rule_expressions result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 hypr=pikes-compat-hypr real=gtk3-{gtk_version},foot-{foot_version} usable_area={},{},{}x{} webcam_small=242,157,38x43 inner={},{},{}x{} border={} pinned=true floating=true no_initial_focus=true workspace2_visible=true worker_kill_preserved=true worker_pid_changed=true frame_exact=true rule_unsupported_total={d209_rule_total} rule_unsupported_reasons={} ms={}",
        usable.0, usable.1, usable.2, usable.3,
        expected_geom.0, expected_geom.1, expected_geom.2, expected_geom.3, border,
        d209_reasons,
        t_rule_expr.elapsed().as_millis()
    ));
    // --- D10: persistent Lua runtime floating workspace layout mode (D210) ---
    let t_workspace_modes = Instant::now();
    ctl_ok(&sess, "omarchy-workspace 1");
    wait_until(
        || {
            let status = sess.status();
            status.get("workspace").map(String::as_str) == Some("1")
                && status.get("wm_windows").map(String::as_str) == Some("0")
                && status.get("wm_special_active").map(String::as_str) == Some("-")
        },
        T,
        "clean workspace for D210 workspace modes",
    )
    .expect("clean workspace for D210 workspace modes");
    wait_quiet(&sess, "pre D210 workspace modes quiet");
    assert_eq!(
        fs::read(&pinned_hyprland).expect("read pinned hyprland.lua for D210"),
        fs::read(&lua_fx.config).expect("read D210 active hyprland.lua"),
        "D210 config must remain byte-identical to unmodified pinned source"
    );
    let d210_state_home = lua_fx.home.join(".local/state");
    let d210_layout_dir = d210_state_home.join("omarchy/workspace-layouts");
    let _ = fs::remove_dir_all(&d210_layout_dir);
    let d210_sig = d201_sig;
    let mut d210_hypr = HyprAdapterProc::spawn(&sess, d210_sig);
    assert_eq!(d210_hypr.request("j/status"), HYPR_STATUS_JSON);
    let d210_ctx = RealShellCtx::new(&sess);
    let d210_hyprctl = d210_ctx.bin_dir.join("hyprctl");
    let d210_toggle = Path::new(OMARCHY_PATH).join("bin/omarchy-hyprland-workspace-layout-toggle");
    let d210_current =
        Path::new(OMARCHY_PATH).join("bin/omarchy-hyprland-workspace-layout-current");
    let d210_default =
        Path::new(OMARCHY_PATH).join("bin/omarchy-hyprland-workspace-layout-default");
    for script in [&d210_toggle, &d210_current, &d210_default] {
        assert!(
            script.is_file(),
            "pinned Omarchy workspace layout script missing: {}",
            script.display()
        );
    }
    let run_script = |script: &Path, args: &[&str]| {
        run_script_tool(&d210_ctx, &lua_fx.home, script, args, d210_sig)
    };
    let eval_workspace = |expression: &str| {
        run_ctx_tool(
            &d210_ctx,
            &d210_hyprctl,
            &["eval", expression],
            None,
            Some(d210_sig),
        )
    };
    let pixel_at = |pixels: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * OUTPUT_WIDTH as usize + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    let bg = pikes::backend::software::BACKGROUND;
    let pixel_is_bg = |pixels: &[u8], x: usize, y: usize| pixel_at(pixels, x, y) == bg;
    let geom_of = |key: &str| -> Option<(i32, i32, u32, u32)> {
        parse_wm_layout(&sess.status())
            .ok()
            .and_then(|layout| layout_geom(&layout, key))
    };
    let geom_any_of = |key: &str| -> Option<(i32, i32, u32, u32)> {
        parse_wm_layout(&sess.status()).ok().and_then(|layout| {
            layout
                .iter()
                .find(|entry| entry.key() == key)
                .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h))
        })
    };
    let configured_of = |key: &str| -> Option<(u32, u32)> {
        parse_wm_layout(&sess.status()).ok().and_then(|layout| {
            layout
                .iter()
                .find(|entry| entry.key() == key)
                .map(|entry| (entry.configured_w, entry.configured_h))
        })
    };
    let check_window_state = |key: &str, floating: bool, tags: &[&str], present: bool| -> bool {
        let state = sess.ctl("omarchy-state");
        let meta = state_window_meta(&state, key);
        let current_tags = state_window_tags(&state, key);
        let floating_ok = meta.get(1).map(String::as_str) == Some(if floating { "1" } else { "0" });
        let tags_ok = if present {
            tags.iter()
                .all(|tag| current_tags.contains(&tag.to_string()))
        } else {
            tags.iter()
                .all(|tag| !current_tags.contains(&tag.to_string()))
        };
        floating_ok && tags_ok
    };
    let clients_match = |address: &str, floating: bool, tags: &[&str], present: bool| -> bool {
        let reply = run_ctx_tool(
            &d210_ctx,
            &d210_hyprctl,
            &["clients", "-j"],
            None,
            Some(d210_sig),
        );
        if !(reply.success && reply.stderr.is_empty()) {
            return false;
        }
        let Ok(value) = pikes::core::control::parse_json(reply.stdout.trim_end(), 64 * 1024) else {
            return false;
        };
        let Some(entries) = value.as_array() else {
            return false;
        };
        let Some(entry) = entries
            .iter()
            .find(|entry| str_field(entry, "address") == address)
        else {
            return false;
        };
        let floating_ok = entry.field("floating").and_then(JsonValue::as_bool) == Some(floating);
        let tags_ok = entry
            .field("tags")
            .and_then(JsonValue::as_array)
            .is_some_and(|list| {
                let found: Vec<&str> = list.iter().filter_map(JsonValue::as_str).collect();
                if present {
                    tags.iter().all(|tag| found.contains(tag))
                } else {
                    tags.iter().all(|tag| !found.contains(tag))
                }
            });
        floating_ok && tags_ok
    };

    let mut d210_foot =
        spawn_terminal_keys_app(&sess, &terminal_bin, "d210-foot-one", Some("d210-foot-one"));
    wait_terminal_ready(&mut d210_foot, APP_T);
    let d210_foot_entry = wait_window(&sess, "d210-foot-one", APP_T);
    let d210_foot_key = str_field(&d210_foot_entry, "key").to_string();
    let d210_foot_id = u64_field(&d210_foot_entry, "window_id");
    let d210_foot_addr = format!("0x{d210_foot_id:x}");
    wait_focus(&sess, &d210_foot_key, "D210 foot focused");
    wait_quiet(&sess, "D210 initial foot quiet");
    assert_eq!(
        geom_of(&d210_foot_key),
        Some((12, 12, 296, 216)),
        "D210 initial tiled foot geometry"
    );
    let cur = run_script(&d210_current, &[]);
    assert!(
        cur.success && cur.stdout == "dwindle\n" && cur.stderr.is_empty(),
        "D210 initial current query: stdout={:?} stderr={:?}",
        bounded(&cur.stdout),
        bounded(&cur.stderr)
    );
    let def = run_script(&d210_default, &[]);
    assert!(
        def.success && def.stdout == "dwindle\n" && def.stderr.is_empty(),
        "D210 initial default query: stdout={:?} stderr={:?}",
        bounded(&def.stdout),
        bounded(&def.stderr)
    );
    // The existing exact focus eval template is not shadowed by workspace mode.
    ctl_ok(&sess, "omarchy-workspace 2");
    wait_until(
        || sess.status().get("workspace").map(String::as_str) == Some("2"),
        T,
        "D210 workspace 2 before focus eval",
    )
    .expect("D210 workspace 2 before focus eval");
    let focus_eval = run_ctx_tool(
        &d210_ctx,
        &d210_hyprctl,
        &["eval", eval_focus_template("1").as_str()],
        None,
        Some(d210_sig),
    );
    assert!(
        focus_eval.success && focus_eval.stdout == "ok\n" && focus_eval.stderr.is_empty(),
        "D210 focus eval template: stdout={:?} stderr={:?}",
        bounded(&focus_eval.stdout),
        bounded(&focus_eval.stderr)
    );
    wait_until(
        || sess.status().get("workspace").map(String::as_str) == Some("1"),
        T,
        "D210 focus eval returns workspace 1",
    )
    .expect("D210 focus eval returns workspace 1");
    wait_focus(&sess, &d210_foot_key, "D210 focus restored after eval");
    wait_quiet(&sess, "D210 focus eval quiet");

    // Toggle floating: the real stock script evaluates o.workspace_mode in the
    // persistent Lua runtime, writes the saved layout, and reloads hyprctl.
    let gen_before = sess.status()["bindings_generation"].clone();
    let reload_ok_before = lua_log_count(&lua_log, "event reload_ok token=");
    let reply = run_script(&d210_toggle, &["floating"]);
    assert!(
        reply.success,
        "D210 toggle floating failed: stdout={:?} stderr={:?}",
        bounded(&reply.stdout),
        bounded(&reply.stderr)
    );
    let d210_mode_file = d210_layout_dir.join("1.lua");
    assert!(
        d210_mode_file.is_file(),
        "D210 floating toggle must save 1.lua"
    );
    assert_eq!(
        fs::read_to_string(&d210_mode_file).expect("read D210 saved mode file"),
        "o.workspace_mode({ workspace = \"1\", mode = \"floating\" })\n",
        "D210 saved mode file must match the stock APPLY line"
    );
    wait_log_contains(
        &lua_log,
        "event install_ok reload=1 gen=7 records=242 native=96 aliases=95 skipped=8 duplicate_shadows=0 globals=51",
        "D210 floating reload install",
    );
    wait_until(
        || lua_log_count(&lua_log, "event reload_ok token=") > reload_ok_before,
        STEP_BOUND,
        "D210 reload_ok event",
    )
    .expect("D210 reload_ok event");
    let after_floating = sess.wait_status(
        |s| {
            s.get("bindings_generation")
                .is_some_and(|v| v != gen_before.as_str() && v == "7")
                && s.get("adapter_installs_rejected").map(String::as_str) == Some("0")
                && s.get("wm_windows").map(String::as_str) == Some("1")
        },
        T,
        "D210 floating reload generation",
    );
    let gen_after = after_floating["bindings_generation"].clone();
    let d210_mode_tags = ["omarchy-mode-floated", "omarchy-floating-workspace"];
    wait_until(
        || {
            geom_of(&d210_foot_key) == Some((58, 38, 204, 163))
                && check_window_state(&d210_foot_key, true, &d210_mode_tags, true)
        },
        APP_T,
        "D210 existing foot floated with pinned comfortable geometry and tags",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; geom={:?} state={} log={}",
            geom_of(&d210_foot_key),
            sess.ctl("omarchy-state"),
            bounded(&lua.log_text())
        )
    });
    wait_until(
        || clients_match(&d210_foot_addr, true, &d210_mode_tags, true),
        T,
        "D210 hyprctl clients -j floating/tags for first foot",
    )
    .expect("D210 hyprctl clients -j floating/tags for first foot");
    let cur = run_script(&d210_current, &[]);
    assert!(
        cur.success && cur.stdout == "floating\n" && cur.stderr.is_empty(),
        "D210 current query after floating: stdout={:?} stderr={:?}",
        bounded(&cur.stdout),
        bounded(&cur.stderr)
    );
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 160, 120)
                    && pixel_is_bg(&pixels, 12, 12)
                    && pixel_is_bg(&pixels, 160, 35)
            })
        },
        APP_T,
        "D210 floating pixel oracle",
    )
    .expect("D210 floating pixel oracle");

    // Open a second real window after the reload: the load-time named open
    // rule floats it on its first frame at the rounded rule content geometry
    // (205x163 with border 2 drawn outside) and the runtime callback claims it,
    // adds omarchy-mode-floated and steps the cascade rule to 36.
    let d210_opened_tag = "omarchy-mode-opened*";
    let d210_rule_tags = [
        "omarchy-mode-floated",
        "omarchy-floating-workspace",
        d210_opened_tag,
    ];
    let open_ok_before = lua_log_count(&lua_log, "status=ok event=window.open");
    let mut d210_foot_two =
        spawn_terminal_keys_app(&sess, &terminal_bin, "d210-foot-two", Some("d210-foot-two"));
    wait_terminal_ready(&mut d210_foot_two, APP_T);
    let d210_two_entry = wait_window(&sess, "d210-foot-two", APP_T);
    let d210_two_key = str_field(&d210_two_entry, "key").to_string();
    let d210_two_id = u64_field(&d210_two_entry, "window_id");
    let d210_two_addr = format!("0x{d210_two_id:x}");
    wait_until(
        || lua_log_count(&lua_log, "status=ok event=window.open") > open_ok_before,
        APP_T,
        "D210 window.open callback execution",
    )
    .expect("D210 window.open callback execution");
    wait_until(
        || {
            geom_of(&d210_two_key) == Some((58, 38, 205, 163))
                && configured_of(&d210_two_key) == Some((205, 163))
                && check_window_state(&d210_two_key, true, &d210_rule_tags, true)
        },
        APP_T,
        "D210 second foot first-frame rule geometry and callback claim tags",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; geom={:?} configured={:?} state={} log={}",
            geom_of(&d210_two_key),
            configured_of(&d210_two_key),
            sess.ctl("omarchy-state"),
            bounded(&lua.log_text())
        )
    });
    wait_until(
        || clients_match(&d210_two_addr, true, &d210_rule_tags, true),
        T,
        "D210 hyprctl clients -j floating/tags for second foot",
    )
    .expect("D210 hyprctl clients -j floating/tags for second foot");
    wait_log_contains(
        &lua_log,
        "event window_rule runtime=1 result=ok op=replaced name=omarchy-floating-open-1 rules=78",
        "D210 runtime cascade rule replacement",
    );
    wait_focus(&sess, &d210_two_key, "D210 second foot focused");
    wait_quiet(&sess, "D210 two floating feet quiet");

    // A second newly opened window observes the runtime-updated cascade-1 rule
    // (move 94,74 -> content 94,74,205x163) before its own callback advances it.
    let open_ok_before_three = lua_log_count(&lua_log, "status=ok event=window.open");
    let mut d210_foot_three = spawn_terminal_keys_app(
        &sess,
        &terminal_bin,
        "d210-foot-three",
        Some("d210-foot-three"),
    );
    wait_terminal_ready(&mut d210_foot_three, APP_T);
    let d210_three_entry = wait_window(&sess, "d210-foot-three", APP_T);
    let d210_three_key = str_field(&d210_three_entry, "key").to_string();
    wait_until(
        || lua_log_count(&lua_log, "status=ok event=window.open") > open_ok_before_three,
        APP_T,
        "D210 third window.open callback execution",
    )
    .expect("D210 third window.open callback execution");
    wait_until(
        || {
            geom_of(&d210_three_key) == Some((94, 74, 205, 163))
                && configured_of(&d210_three_key) == Some((205, 163))
                && check_window_state(&d210_three_key, true, &d210_rule_tags, true)
        },
        APP_T,
        "D210 cascade-1 rule geometry and tags for third foot",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; geom={:?} configured={:?} state={} log={}",
            geom_of(&d210_three_key),
            configured_of(&d210_three_key),
            sess.ctl("omarchy-state"),
            bounded(&lua.log_text())
        )
    });
    assert_ne!(
        geom_of(&d210_two_key),
        geom_of(&d210_three_key),
        "D210 cascade-1 window must not stack on the cascade-0 window"
    );
    d210_foot_three.terminate();
    wait_until(
        || sess.status().get("wm_windows").map(String::as_str) == Some("2"),
        APP_T,
        "D210 cascade witness retired",
    )
    .expect("D210 cascade witness retired");
    wait_focus(&sess, &d210_two_key, "D210 focus returns to second foot");
    wait_quiet(&sess, "D210 cascade witness quiet");
    let d210_expected_geom = |key: &str| -> (i32, i32, u32, u32) {
        if key == d210_foot_key {
            (58, 38, 204, 163)
        } else {
            (58, 38, 205, 163)
        }
    };

    // Worker SIGKILL while floating: state, tags and frame are preserved.
    let d210_pre = wait_quiet(&sess, "D210 pre-kill quiet");
    let d210_pre_epoch: u64 = d210_pre["epoch"].parse().expect("D210 pre epoch");
    let (_, d210_pre_pixels) = wait_stable_pixels(
        &sess,
        d210_pre_epoch,
        STEP_BOUND,
        |_| true,
        "D210 pre-kill floating frame",
    );
    let d210_pre_layout = parse_wm_layout(&sess.status()).expect("D210 pre-kill layout");
    sess.kill_worker(Signal::KILL);
    let d210_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > d210_pre_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "D210 worker recovery during floating",
    );
    assert_ne!(
        d210_recovered["worker_pid"], d210_pre["worker_pid"],
        "D210 worker pid must change"
    );
    let d210_recovered_layout = parse_wm_layout(&d210_recovered).expect("D210 recovered layout");
    assert_eq!(d210_recovered_layout.len(), d210_pre_layout.len());
    for key in [&d210_foot_key, &d210_two_key] {
        let pre = d210_pre_layout
            .iter()
            .find(|entry| entry.key() == *key)
            .expect("D210 pre-kill layout entry");
        let recovered = d210_recovered_layout
            .iter()
            .find(|entry| entry.key() == *key)
            .expect("D210 recovered layout entry");
        assert_eq!(
            (
                recovered.workspace,
                recovered.x,
                recovered.y,
                recovered.tile_w,
                recovered.tile_h
            ),
            (pre.workspace, pre.x, pre.y, pre.tile_w, pre.tile_h),
            "D210 WM layout geometry preserved for {key}"
        );
        assert_eq!(
            (
                recovered.visible,
                recovered.focused,
                recovered.configured_w,
                recovered.configured_h
            ),
            (pre.visible, pre.focused, pre.configured_w, pre.configured_h),
            "D210 WM layout visibility/focus preserved for {key}"
        );
    }
    for key in [&d210_foot_key, &d210_two_key] {
        let tags: &[&str] = if key.as_str() == d210_foot_key.as_str() {
            &d210_mode_tags
        } else {
            &d210_rule_tags
        };
        assert!(
            check_window_state(key, true, tags, true),
            "D210 floating/tags preserved for {key} across worker kill: {}",
            sess.ctl("omarchy-state")
        );
        assert_eq!(
            geom_of(key),
            Some(d210_expected_geom(key)),
            "D210 geometry preserved for {key} across worker kill"
        );
    }
    let d210_post_epoch = sess.epoch();
    let (_, d210_post_pixels) = wait_stable_pixels(
        &sess,
        d210_post_epoch,
        STEP_BOUND,
        |_| true,
        "D210 recovered floating frame",
    );
    assert_eq!(
        d210_post_pixels, d210_pre_pixels,
        "D210 recovered frame must be byte-exact"
    );
    wait_focus(
        &sess,
        &d210_two_key,
        "D210 focus preserved across worker kill",
    );
    d210_foot.assert_alive("D210 first foot after worker recovery");
    d210_foot_two.assert_alive("D210 second foot after worker recovery");
    assert!(lua.alive(), "D210 Lua adapter exited");
    assert!(d210_hypr.alive(), "D210 hypr adapter exited");

    // Locked refusal: the stock toggle and direct eval fail closed with no
    // mode-file or state mutation, then resume after unlock.
    let mut d210_lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("D210 lock fixture");
    d210_lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("D210 lock and commit");
    d210_lock.wait_locked(T).expect("D210 locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").map(String::as_str) == Some("locked")
                && s.get("locked").map(String::as_str) == Some("1")
        },
        T,
        "D210 session locked",
    );
    let locked_mode_file = fs::read(&d210_mode_file).expect("D210 mode file before lock eval");
    let locked_reloads = lua_log_count(&lua_log, "event install_ok reload=1");
    let locked_reply =
        eval_workspace("o.workspace_mode({ workspace = \"1\", mode = \"dwindle\" })");
    assert!(
        !locked_reply.success && locked_reply.stdout.is_empty(),
        "D210 locked eval must fail closed: stdout={:?} stderr={:?}",
        bounded(&locked_reply.stdout),
        bounded(&locked_reply.stderr)
    );
    assert!(
        locked_reply.stderr.starts_with("pikes-compat-hypr: ")
            && locked_reply.stderr.len() <= 300
            && locked_reply.stderr.contains("err locked"),
        "D210 locked eval bounded stderr={:?}",
        locked_reply.stderr
    );
    let locked_toggle = run_script(&d210_toggle, &["dwindle"]);
    assert!(
        locked_toggle.stderr.len() <= 300,
        "D210 locked toggle stderr bounded: {:?}",
        bounded(&locked_toggle.stderr)
    );
    assert_eq!(
        fs::read(&d210_mode_file).expect("D210 mode file after locked toggle"),
        locked_mode_file,
        "D210 locked toggle must not change the saved mode file"
    );
    assert_eq!(
        lua_log_count(&lua_log, "event install_ok reload=1"),
        locked_reloads,
        "D210 locked toggle must not reload"
    );
    for key in [&d210_foot_key, &d210_two_key] {
        let tags: &[&str] = if key.as_str() == d210_foot_key.as_str() {
            &d210_mode_tags
        } else {
            &d210_rule_tags
        };
        assert!(
            check_window_state(key, true, tags, true),
            "D210 locked state unchanged for {key}"
        );
        assert_eq!(
            geom_any_of(key),
            Some(d210_expected_geom(key)),
            "D210 locked geometry unchanged for {key}"
        );
    }
    d210_lock.unlock_and_destroy().expect("D210 unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").map(String::as_str) == Some("unlocked")
                && s.get("locked").map(String::as_str) == Some("0")
        },
        T,
        "D210 unlocked",
    );
    wait_focus(&sess, &d210_two_key, "D210 focus restored after unlock");
    wait_quiet(&sess, "D210 post-unlock quiet");

    // Toggle back to dwindle: claimed windows tile under pinned gaps/border,
    // mode tags are removed and the saved mode file disappears.
    let reply = run_script(&d210_toggle, &["dwindle"]);
    assert!(
        reply.success,
        "D210 toggle dwindle failed: stdout={:?} stderr={:?}",
        bounded(&reply.stdout),
        bounded(&reply.stderr)
    );
    assert!(
        !d210_mode_file.exists(),
        "D210 dwindle toggle must remove the saved mode file"
    );
    let cur = run_script(&d210_current, &[]);
    assert!(
        cur.success && cur.stdout == "dwindle\n" && cur.stderr.is_empty(),
        "D210 current query after dwindle: stdout={:?} stderr={:?}",
        bounded(&cur.stdout),
        bounded(&cur.stderr)
    );
    wait_until(
        || {
            let Some(layout) = parse_wm_layout(&sess.status()).ok() else {
                return false;
            };
            let mut geoms: Vec<(i32, i32, u32, u32)> = layout
                .iter()
                .filter(|entry| entry.key() == d210_foot_key || entry.key() == d210_two_key)
                .filter(|entry| entry.visible)
                .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h))
                .collect();
            geoms.sort_unstable();
            geoms == vec![(12, 12, 141, 216), (167, 12, 141, 216)]
                && check_window_state(&d210_foot_key, false, &d210_mode_tags, false)
                && check_window_state(&d210_two_key, false, &d210_mode_tags, false)
        },
        APP_T,
        "D210 dwindle tiled split and mode tags cleared",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; layout={:?} state={} log={}",
            parse_wm_layout(&sess.status()),
            sess.ctl("omarchy-state"),
            bounded(&lua.log_text())
        )
    });
    wait_until(
        || {
            clients_match(&d210_foot_addr, false, &d210_mode_tags, false)
                && clients_match(&d210_two_addr, false, &d210_mode_tags, false)
        },
        T,
        "D210 hyprctl clients -j dwindle floating/tags cleared",
    )
    .expect("D210 hyprctl clients -j dwindle floating/tags cleared");
    wait_focus(&sess, &d210_two_key, "D210 focus retained on dwindle");
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 70, 120)
                    && !pixel_is_bg(&pixels, 240, 120)
                    && pixel_is_bg(&pixels, 160, 120)
            })
        },
        APP_T,
        "D210 dwindle split pixel oracle",
    )
    .expect("D210 dwindle split pixel oracle");
    wait_log_contains(
        &lua_log,
        "event workspace_rule layout=dwindle workspace=1",
        "D210 runtime dwindle workspace rule accepted",
    );
    wait_log_contains(
        &lua_log,
        "event window_rule runtime=1 result=ok op=disabled name=omarchy-floating-open-1 rules=77",
        "D210 dwindle disabled the open rule",
    );

    // After dwindle removed the open rule, a newly opened window tiles normally
    // instead of taking the old open-rule geometry/tag.
    let mut d210_foot_disabled = spawn_terminal_keys_app(
        &sess,
        &terminal_bin,
        "d210-foot-disabled",
        Some("d210-foot-disabled"),
    );
    wait_terminal_ready(&mut d210_foot_disabled, APP_T);
    let d210_disabled_entry = wait_window(&sess, "d210-foot-disabled", APP_T);
    let d210_disabled_key = str_field(&d210_disabled_entry, "key").to_string();
    wait_until(
        || {
            geom_of(&d210_disabled_key)
                .is_some_and(|geom| geom != (58, 38, 205, 163) && geom != (94, 74, 205, 163))
                && check_window_state(
                    &d210_disabled_key,
                    false,
                    &["omarchy-mode-opened*", "omarchy-mode-floated"],
                    false,
                )
        },
        APP_T,
        "D210 post-dwindle window tiles without the disabled open rule",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; geom={:?} state={} log={}",
            geom_of(&d210_disabled_key),
            sess.ctl("omarchy-state"),
            bounded(&lua.log_text())
        )
    });
    wait_quiet(&sess, "D210 post-dwindle tiled window quiet");

    // Malformed eval refusals remain bounded and leave the saved mode and
    // window state untouched. Scrolling selection is exercised below (D232).
    let dwindle_layout_before = parse_wm_layout(&sess.status()).expect("D210 dwindle layout");
    for bad in [
        "o.workspace_mode({ workspace = \"0\", mode = \"floating\" })",
        "o.workspace_mode({ workspace = \"11\", mode = \"floating\" })",
        "o.workspace_mode({ workspace = \"01\", mode = \"floating\" })",
        "o.workspace_mode({ workspace = \"1\", mode = \"tile\" })",
        "o.workspace_mode({ workspace = \"1\", mode = \"floating\" }); os.execute('true')",
        "hl.config({})",
    ] {
        let reply = eval_workspace(bad);
        assert!(
            !reply.success && reply.stdout.is_empty(),
            "D210 malformed eval {bad:?} must fail closed: stdout={:?} stderr={:?}",
            bounded(&reply.stdout),
            bounded(&reply.stderr)
        );
        assert!(
            reply.stderr.starts_with("pikes-compat-hypr: ") && reply.stderr.len() <= 300,
            "D210 malformed eval {bad:?} bounded stderr={:?}",
            reply.stderr
        );
    }
    assert!(!d210_mode_file.exists());
    assert_eq!(
        parse_wm_layout(&sess.status()).expect("D210 layout after refusals"),
        dwindle_layout_before,
        "D210 refused eval must not change state"
    );
    let cur = run_script(&d210_current, &[]);
    assert!(
        cur.success && cur.stdout == "dwindle\n",
        "D210 current still dwindle: stdout={:?} stderr={:?}",
        bounded(&cur.stdout),
        bounded(&cur.stderr)
    );
    assert_eq!(
        lua_log_count(&lua_log, "event callback_timeout"),
        0,
        "D210 no callback timeouts"
    );
    assert_eq!(
        lua_log_count(&lua_log, "event callback_error"),
        0,
        "D210 no callback errors"
    );
    d210_foot.terminate();
    d210_foot_two.terminate();
    d210_foot_disabled.terminate();
    wait_until(
        || sess.status().get("wm_windows").map(String::as_str) == Some("0"),
        T,
        "D210 clients retired",
    )
    .expect("D210 clients retired");
    lines.push(format!(
        "scenario=workspace_modes_runtime result=PASS claim=pikes_only scripts=omarchy-hyprland-workspace-layout-toggle,omarchy-hyprland-workspace-layout-current,omarchy-hyprland-workspace-layout-default shim=private_path_hyprctl adapter=pikes-compat-lua+lua-5.5.1 real=foot-{foot_version} lua_events=window.open,window.move_to_workspace,window.fullscreen saved_mode=1.lua reload_gen={gen_before}->{gen_after} existing_foot=floating,tags=omarchy-mode-floated+omarchy-floating-workspace,geometry=58,38,204x163 outer=56,36,208x167 first_open_rule=floating,tags=omarchy-mode-opened+omarchy-mode-floated+omarchy-floating-workspace,geometry=58,38,205x163 outer=56,36,209x167 configured=205x163 cascade1_open_rule=geometry=94,74,205x163 outer=92,72,209x167 distinct=true runtime_rule_replace=true runtime_rule_disable=true cascade_reset_after_reload=true post_dwindle_open_tiled=true dwindle_split=12,12,141x216+167,12,141x216 tags_cleared=true mode_file_removed=true malformed_bounded=true locked_eval_refused=err_locked locked_toggle_no_file=true lock_state_preserved=true unlock_resume=true worker_kill_preserved=true worker_pid_changed=true frame_exact=true focus_eval_template=true rule_dwindle_accepted=true ms={}",
        t_workspace_modes.elapsed().as_millis()
    ));

    // --- D232: bounded truthful stock scrolling workspace layout ---
    let t_scrolling = Instant::now();
    let d232_hypr_json = |args: &[&str]| -> Option<JsonValue> {
        let reply = run_ctx_tool(&d210_ctx, &d210_hyprctl, args, None, Some(d210_sig));
        if !(reply.success && reply.stderr.is_empty()) {
            return None;
        }
        pikes::core::control::parse_json(reply.stdout.trim_end(), 64 * 1024).ok()
    };
    let d232_tiled_layout = |workspace: &str| -> Option<String> {
        if workspace == "active" {
            let value = d232_hypr_json(&["activeworkspace", "-j"])?;
            let layout = str_field(&value, "tiledLayout");
            return (!layout.is_empty()).then(|| layout.to_string());
        }
        let value = d232_hypr_json(&["workspaces", "-j"])?;
        let entries = value.as_array()?;
        entries
            .iter()
            .find(|entry| {
                entry
                    .field("id")
                    .and_then(JsonValue::as_i64)
                    .and_then(|id| (id > 0).then(|| id.to_string()))
                    .as_deref()
                    == Some(workspace)
            })
            .map(|entry| str_field(entry, "tiledLayout"))
            .filter(|layout| !layout.is_empty())
            .map(str::to_string)
    };
    let d232_state_ws = |workspace: u32| -> Option<String> {
        sess.ctl("omarchy-state").lines().find_map(|line| {
            let entry = line.strip_prefix("workspace_entry=")?;
            entry
                .starts_with(&format!("{workspace},"))
                .then(|| entry.to_string())
        })
    };
    let d232_default_option = || -> Option<String> {
        let value = d232_hypr_json(&["-j", "getoption", "general:layout"])?;
        let layout = str_field(&value, "str");
        (!layout.is_empty()).then(|| layout.to_string())
    };
    let d232_mode_scrolling = "o.workspace_mode({ workspace = \"1\", mode = \"scrolling\" })\n";
    let d232_mode_floating = "o.workspace_mode({ workspace = \"1\", mode = \"floating\" })\n";

    // Select scrolling through the real stock toggle on the clean workspace.
    let reply = run_script(&d210_toggle, &["scrolling"]);
    assert!(
        reply.success,
        "D232 toggle scrolling failed: stdout={:?} stderr={:?}",
        bounded(&reply.stdout),
        bounded(&reply.stderr)
    );
    assert_eq!(
        fs::read_to_string(&d210_mode_file).expect("D232 reading saved scrolling mode"),
        d232_mode_scrolling,
        "D232 stock toggle must save the scrolling mode file"
    );
    let cur = run_script(&d210_current, &[]);
    assert!(
        cur.success && cur.stdout == "scrolling\n" && cur.stderr.is_empty(),
        "D232 current query scrolling: stdout={:?} stderr={:?}",
        bounded(&cur.stdout),
        bounded(&cur.stderr)
    );
    wait_until(
        || d232_tiled_layout("active").as_deref() == Some("scrolling"),
        T,
        "D232 hyprctl activeworkspace tiledLayout scrolling",
    )
    .expect("D232 hyprctl activeworkspace tiledLayout scrolling");
    wait_until(
        || d232_tiled_layout("1").as_deref() == Some("scrolling"),
        T,
        "D232 hyprctl workspaces tiledLayout scrolling",
    )
    .expect("D232 hyprctl workspaces tiledLayout scrolling");
    wait_log_contains(
        &lua_log,
        "event workspace_rule layout=scrolling workspace=1",
        "D232 runtime scrolling workspace rule accepted",
    );
    let status = sess.status();
    assert_eq!(
        status.get("wm_layout_policy").map(String::as_str),
        Some("scrolling")
    );
    assert_eq!(
        status.get("wm_default_layout").map(String::as_str),
        Some("dwindle")
    );
    assert_eq!(
        status.get("wm_scrolling_column_width").map(String::as_str),
        Some("4900")
    );
    assert_eq!(
        d232_state_ws(1).as_deref(),
        Some("1,1,0,scrolling"),
        "D232 truthful workspace mode state"
    );

    // One real foot: single column spans full usable width with horizontal
    // gaps (17,12,286,216). Real GTK makes two 0.49 columns centered
    // (20,12,133,216)+(167,12,133,216); real Qt makes three columns fitted to
    // the new focused column (-124,12,133,216)+(23,12,133,216)+(170,12,133,216).
    let mut d232_foot =
        spawn_terminal_keys_app(&sess, &terminal_bin, "d232-foot-one", Some("d232-foot"));
    wait_terminal_ready(&mut d232_foot, APP_T);
    let d232_foot_entry = wait_window(&sess, "d232-foot", APP_T);
    let d232_foot_key = str_field(&d232_foot_entry, "key").to_string();
    wait_focus(&sess, &d232_foot_key, "D232 foot focused");
    wait_quiet(&sess, "D232 single foot quiet");
    wait_until(
        || geom_any_of(&d232_foot_key) == Some((17, 12, 286, 216)),
        APP_T,
        "D232 single-window scrolling geometry",
    )
    .expect("D232 single-window scrolling geometry");

    let mut d232_gtk = spawn_app(&sess, &gtk_bin, "d232-gtk", AppKind::Gtk);
    wait_log_line(&mut d232_gtk, "ready", APP_T);
    let d232_gtk_entry = wait_window(&sess, GTK_APP_ID, APP_T);
    let d232_gtk_key = str_field(&d232_gtk_entry, "key").to_string();
    wait_focus(&sess, &d232_gtk_key, "D232 GTK focused");
    wait_quiet(&sess, "D232 two-window scrolling quiet");
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((20, 12, 133, 216))
                && geom_any_of(&d232_gtk_key) == Some((167, 12, 133, 216))
        },
        APP_T,
        "D232 two-window 0.49 scrolling column geometry",
    )
    .expect("D232 two-window 0.49 scrolling column geometry");

    let mut d232_qt = spawn_app(&sess, &qt_bin, "d232-qt", AppKind::Qt);
    wait_log_line(&mut d232_qt, "qt-ready", APP_T);
    let d232_qt_entry = wait_window(&sess, QT_APP_ID, APP_T);
    let d232_qt_key = str_field(&d232_qt_entry, "key").to_string();
    wait_focus(&sess, &d232_qt_key, "D232 Qt focused");
    wait_quiet(&sess, "D232 three-window scrolling quiet");
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((-124, 12, 133, 216))
                && geom_any_of(&d232_gtk_key) == Some((23, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((170, 12, 133, 216))
        },
        APP_T,
        "D232 three-window fitted scrolling geometry",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; foot={:?} gtk={:?} qt={:?}",
            geom_any_of(&d232_foot_key),
            geom_any_of(&d232_gtk_key),
            geom_any_of(&d232_qt_key)
        )
    });

    // Directional focus left/right with wrap and deterministic column fitting.
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    wait_focus(&sess, &d232_gtk_key, "D232 focus left to GTK");
    wait_until(
        || geom_any_of(&d232_gtk_key) == Some((23, 12, 133, 216)),
        T,
        "D232 focus left keeps fitted geometry",
    )
    .expect("D232 focus left keeps fitted geometry");
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    wait_focus(&sess, &d232_foot_key, "D232 focus left to foot");
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((17, 12, 133, 216))
                && geom_any_of(&d232_gtk_key) == Some((164, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((311, 12, 133, 216))
        },
        T,
        "D232 focus left fits first column",
    )
    .expect("D232 focus left fits first column");
    shortcut(&sess, MOD_SUPER, KEY_RIGHT);
    wait_focus(&sess, &d232_gtk_key, "D232 focus right to GTK");
    shortcut(&sess, MOD_SUPER, KEY_RIGHT);
    wait_focus(&sess, &d232_qt_key, "D232 focus right to Qt");
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((-124, 12, 133, 216))
                && geom_any_of(&d232_gtk_key) == Some((23, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((170, 12, 133, 216))
        },
        T,
        "D232 focus right fits last column",
    )
    .expect("D232 focus right fits last column");
    shortcut(&sess, MOD_SUPER, KEY_RIGHT);
    wait_focus(&sess, &d232_foot_key, "D232 focus right wraps to foot");
    wait_until(
        || geom_any_of(&d232_foot_key) == Some((17, 12, 133, 216)),
        T,
        "D232 focus wrap fits first column",
    )
    .expect("D232 focus wrap fits first column");

    // Swap right/left (SUPER+SHIFT+arrows) swaps column slots deterministically.
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_RIGHT);
    wait_until(
        || {
            geom_any_of(&d232_gtk_key) == Some((17, 12, 133, 216))
                && geom_any_of(&d232_foot_key) == Some((164, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((311, 12, 133, 216))
                && sess.status().get("wm_focus").map(String::as_str) == Some(d232_foot_key.as_str())
        },
        T,
        "D232 swap right moves foot into the next column",
    )
    .expect("D232 swap right moves foot into the next column");
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_LEFT);
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((17, 12, 133, 216))
                && geom_any_of(&d232_gtk_key) == Some((164, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((311, 12, 133, 216))
        },
        T,
        "D232 swap left restores column slots",
    )
    .expect("D232 swap left restores column slots");

    // Stock keyboard resize: SUPER+code:20 (KEY_MINUS, -100px) expands the
    // focused column; SUPER+code:21 (KEY_EQUAL, +100px) restores it.
    shortcut(&sess, MOD_SUPER, KEY_MINUS);
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((17, 12, 233, 216))
                && geom_any_of(&d232_gtk_key) == Some((264, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((411, 12, 133, 216))
        },
        T,
        "D232 keyboard expand column width",
    )
    .expect("D232 keyboard expand column width");
    shortcut(&sess, MOD_SUPER, KEY_EQUAL);
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((17, 12, 133, 216))
                && geom_any_of(&d232_gtk_key) == Some((164, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((311, 12, 133, 216))
        },
        T,
        "D232 keyboard shrink restores column width",
    )
    .expect("D232 keyboard shrink restores column width");

    // Fullscreen, maximized, floating and tiled restore interactions.
    shortcut(&sess, MOD_SUPER, KEY_F);
    wait_until(
        || geom_any_of(&d232_foot_key) == Some((0, 0, 320, 240)),
        T,
        "D232 focused scrolling window fullscreen",
    )
    .expect("D232 focused scrolling window fullscreen");
    shortcut(&sess, MOD_SUPER, KEY_F);
    wait_until(
        || geom_any_of(&d232_foot_key) == Some((17, 12, 133, 216)),
        T,
        "D232 fullscreen restore scrolling geometry",
    )
    .expect("D232 fullscreen restore scrolling geometry");
    shortcut(&sess, MOD_SUPER_ALT, KEY_F);
    wait_until(
        || geom_any_of(&d232_foot_key) == Some((10, 10, 300, 220)),
        T,
        "D232 maximized fills work area",
    )
    .expect("D232 maximized fills work area");
    shortcut(&sess, MOD_SUPER_ALT, KEY_F);
    wait_until(
        || geom_any_of(&d232_foot_key) == Some((17, 12, 133, 216)),
        T,
        "D232 maximized restore scrolling geometry",
    )
    .expect("D232 maximized restore scrolling geometry");
    shortcut(&sess, MOD_SUPER, KEY_T);
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((53, 40, 213, 160))
                && geom_any_of(&d232_gtk_key) == Some((20, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((167, 12, 133, 216))
        },
        T,
        "D232 floating excludes foot and recenters remaining columns",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; foot={:?} gtk={:?} qt={:?}",
            geom_any_of(&d232_foot_key),
            geom_any_of(&d232_gtk_key),
            geom_any_of(&d232_qt_key)
        )
    });
    shortcut(&sess, MOD_SUPER, KEY_T);
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((170, 12, 133, 216))
                && geom_any_of(&d232_gtk_key) == Some((-124, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((23, 12, 133, 216))
        },
        T,
        "D232 tiled restore appends fitted deterministic scrolling column",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; foot={:?} gtk={:?} qt={:?} focus={:?}",
            geom_any_of(&d232_foot_key),
            geom_any_of(&d232_gtk_key),
            geom_any_of(&d232_qt_key),
            sess.status().get("wm_focus")
        )
    });
    wait_focus(&sess, &d232_foot_key, "D232 focus foot after tiled restore");

    // Group interaction: move focused foot into the group on its left neighbor
    // (Qt), cycle active group member, move back out to a new column.
    shortcut(&sess, MOD_SUPER_ALT, KEY_LEFT);
    wait_until(
        || {
            geom_any_of(&d232_gtk_key) == Some((20, 12, 133, 216))
                && geom_any_of(&d232_foot_key) == Some((167, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((0, 0, 0, 0))
                && sess.status().get("wm_focus").map(String::as_str) == Some(d232_foot_key.as_str())
        },
        T,
        "D232 move into group replaces scrolling slot and hides member",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; foot={:?} gtk={:?} qt={:?} focus={:?}",
            geom_any_of(&d232_foot_key),
            geom_any_of(&d232_gtk_key),
            geom_any_of(&d232_qt_key),
            sess.status().get("wm_focus")
        )
    });
    shortcut(&sess, MOD_SUPER_ALT, KEY_TAB);
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((0, 0, 0, 0))
                && geom_any_of(&d232_qt_key) == Some((167, 12, 133, 216))
                && sess.status().get("wm_focus").map(String::as_str) == Some(d232_qt_key.as_str())
        },
        T,
        "D232 group next swaps active scrolling target",
    )
    .expect("D232 group next swaps active scrolling target");
    shortcut(&sess, MOD_SUPER_ALT, KEY_TAB);
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((167, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((0, 0, 0, 0))
        },
        T,
        "D232 group previous restores active scrolling target",
    )
    .expect("D232 group previous restores active scrolling target");
    shortcut(&sess, MOD_SUPER_ALT, KEY_G);
    wait_until(
        || {
            geom_any_of(&d232_foot_key) == Some((170, 12, 133, 216))
                && geom_any_of(&d232_gtk_key) == Some((-124, 12, 133, 216))
                && geom_any_of(&d232_qt_key) == Some((23, 12, 133, 216))
                && sess.status().get("wm_focus").map(String::as_str) == Some(d232_foot_key.as_str())
        },
        T,
        "D232 move out of group inserts new fitted scrolling column",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; foot={:?} gtk={:?} qt={:?} focus={:?}",
            geom_any_of(&d232_foot_key),
            geom_any_of(&d232_gtk_key),
            geom_any_of(&d232_qt_key),
            sess.status().get("wm_focus")
        )
    });
    wait_quiet(&sess, "D232 scrolling state quiet before recovery");

    // Worker SIGKILL preserves the scrolling layout, mode and focus.
    let d232_pre = wait_quiet(&sess, "D232 pre-kill quiet");
    let d232_pre_epoch: u64 = d232_pre["epoch"].parse().expect("D232 pre epoch");
    let d232_pre_layout = parse_wm_layout(&sess.status()).expect("D232 pre-kill layout");
    let (_, d232_pre_pixels) = wait_stable_pixels(
        &sess,
        d232_pre_epoch,
        STEP_BOUND,
        |_| true,
        "D232 pre-kill scrolling frame",
    );
    sess.kill_worker(Signal::KILL);
    let d232_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > d232_pre_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "D232 worker recovery during scrolling",
    );
    assert_ne!(
        d232_recovered["worker_pid"], d232_pre["worker_pid"],
        "D232 worker pid must change"
    );
    assert_eq!(
        parse_wm_layout(&d232_recovered).expect("D232 recovered layout"),
        d232_pre_layout,
        "D232 scrolling layout must be preserved across worker SIGKILL"
    );
    assert_eq!(
        d232_tiled_layout("active").as_deref(),
        Some("scrolling"),
        "D232 hypr tiledLayout preserved across worker recovery"
    );
    let d232_post_epoch = sess.epoch();
    let (_, d232_post_pixels) = wait_stable_pixels(
        &sess,
        d232_post_epoch,
        STEP_BOUND,
        |_| true,
        "D232 recovered scrolling frame",
    );
    assert_eq!(
        d232_post_pixels, d232_pre_pixels,
        "D232 recovered scrolling frame must be byte-exact"
    );
    wait_focus(
        &sess,
        &d232_foot_key,
        "D232 focus preserved across worker kill",
    );
    d232_foot.assert_alive("D232 foot after worker recovery");
    assert!(lua.alive(), "D232 Lua adapter exited");
    assert!(d210_hypr.alive(), "D232 hypr adapter exited");

    // Lock/unlock preserves the scrolling layout mode and geometry.
    let d232_lock_layout = parse_wm_layout(&sess.status()).expect("D232 pre-lock layout");
    let mut d232_lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("D232 lock fixture");
    d232_lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("D232 lock and commit");
    d232_lock.wait_locked(T).expect("D232 locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").map(String::as_str) == Some("locked")
                && s.get("locked").map(String::as_str) == Some("1")
        },
        T,
        "D232 session locked",
    );
    assert_eq!(
        d232_state_ws(1).as_deref(),
        Some("1,1,3,scrolling"),
        "D232 state preserves scrolling while locked"
    );
    d232_lock.unlock_and_destroy().expect("D232 unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").map(String::as_str) == Some("unlocked")
                && s.get("locked").map(String::as_str) == Some("0")
        },
        T,
        "D232 unlocked",
    );
    wait_focus(&sess, &d232_foot_key, "D232 focus restored after unlock");
    wait_quiet(&sess, "D232 post-unlock quiet");
    assert_eq!(
        parse_wm_layout(&sess.status()).expect("D232 post-unlock layout"),
        d232_lock_layout,
        "D232 lock/unlock restores scrolling layout"
    );
    assert_eq!(
        d232_tiled_layout("active").as_deref(),
        Some("scrolling"),
        "D232 hypr tiledLayout after unlock"
    );

    // Config reload retains the saved per-workspace scrolling mode via the
    // load-time workspace rule in the real Lua adapter.
    let d232_reloads = lua_log_count(&lua_log, "event install_ok reload=1");
    let d232_before_reload = parse_wm_layout(&sess.status()).expect("D232 pre-reload layout");
    lua.send_line("reload");
    wait_until(
        || lua_log_count(&lua_log, "event install_ok reload=1") > d232_reloads,
        T,
        "D232 reload with saved scrolling mode",
    )
    .expect("D232 reload with saved scrolling mode");
    wait_until(
        || {
            d232_tiled_layout("active").as_deref() == Some("scrolling")
                && d232_state_ws(1).as_deref() == Some("1,1,3,scrolling")
        },
        T,
        "D232 scrolling mode retained across reload",
    )
    .expect("D232 scrolling mode retained across reload");
    assert_eq!(
        parse_wm_layout(&sess.status()).expect("D232 post-reload layout"),
        d232_before_reload,
        "D232 reload retains scrolling geometry"
    );
    wait_log_contains(
        &lua_log,
        "event workspace_rule layout=scrolling workspace=1",
        "D232 reload replays saved workspace rule",
    );

    // Default layout change through the real stock script: busy workspace 1
    // keeps its scrolling mode file while workspace 2 follows the new default.
    let reply = run_script(&d210_default, &["scrolling"]);
    assert!(
        reply.success,
        "D232 default scrolling failed: stdout={:?} stderr={:?}",
        bounded(&reply.stdout),
        bounded(&reply.stderr)
    );
    wait_until(
        || {
            d232_default_option().as_deref() == Some("scrolling")
                && d232_tiled_layout("1").as_deref() == Some("scrolling")
                && d232_state_ws(2).as_deref() == Some("2,0,0,scrolling")
                && d232_state_ws(1).as_deref() == Some("1,1,3,scrolling")
        },
        T,
        "D232 default scrolling propagates to unoverridden workspace",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; option={:?} ws2={:?} ws1={:?}",
            d232_default_option(),
            d232_state_ws(2),
            d232_state_ws(1)
        )
    });
    let cur_ws2 = run_script(&d210_current, &["2"]);
    assert!(
        cur_ws2.success && cur_ws2.stdout == "scrolling\n" && cur_ws2.stderr.is_empty(),
        "D232 workspace 2 current query follows default scrolling: stdout={:?} stderr={:?}",
        bounded(&cur_ws2.stdout),
        bounded(&cur_ws2.stderr)
    );
    let def = run_script(&d210_default, &[]);
    assert!(
        def.success && def.stdout == "scrolling\n" && def.stderr.is_empty(),
        "D232 default query scrolling: stdout={:?} stderr={:?}",
        bounded(&def.stdout),
        bounded(&def.stderr)
    );
    assert_eq!(
        fs::read_to_string(d210_layout_dir.join("default.lua")).expect("D232 default file"),
        "o.workspace_mode({ default = \"scrolling\" })\n"
    );
    let layout = parse_wm_layout(&sess.status()).expect("D232 layout before special");
    assert_eq!(
        layout.len(),
        3,
        "D232 three tiled windows remain before special test"
    );

    // Special workspace follows the scrolling default and keeps deterministic
    // single-column geometry with the pinned gaps/border.
    shortcut(&sess, MOD_SUPER, KEY_S);
    wait_until(
        || {
            sess.status().get("wm_special_active").map(String::as_str) == Some("scratchpad")
                && sess.status().get("wm_layout_policy").map(String::as_str) == Some("scrolling")
        },
        T,
        "D232 scratchpad special with scrolling default",
    )
    .expect("D232 scratchpad special with scrolling default");
    let mut d232_special = spawn_terminal_keys_app(
        &sess,
        &terminal_bin,
        "d232-special-foot",
        Some("d232-special-foot"),
    );
    wait_terminal_ready(&mut d232_special, APP_T);
    let d232_special_entry = wait_window(&sess, "d232-special-foot", APP_T);
    let d232_special_key = str_field(&d232_special_entry, "key").to_string();
    wait_focus(&sess, &d232_special_key, "D232 special foot focused");
    wait_until(
        || geom_any_of(&d232_special_key) == Some((17, 12, 286, 216)),
        APP_T,
        "D232 special workspace scrolling geometry",
    )
    .expect("D232 special workspace scrolling geometry");
    d232_special.terminate();
    wait_until(
        || {
            sess.status().get("wm_windows").map(String::as_str) == Some("3")
                && sess.status().get("wm_special_active").map(String::as_str) == Some("-")
        },
        APP_T,
        "D232 special foot retired",
    )
    .expect("D232 special foot retired");

    // Restore default dwindle: workspace 1 keeps its explicit scrolling file;
    // workspace 2 returns to the default dwindle layout.
    let reply = run_script(&d210_default, &["dwindle"]);
    assert!(
        reply.success,
        "D232 default dwindle restore failed: stdout={:?} stderr={:?}",
        bounded(&reply.stdout),
        bounded(&reply.stderr)
    );
    wait_until(
        || {
            d232_default_option().as_deref() == Some("dwindle")
                && d232_tiled_layout("1").as_deref() == Some("scrolling")
                && d232_state_ws(2).as_deref() == Some("2,0,0,dwindle")
                && d232_state_ws(1).as_deref() == Some("1,1,3,scrolling")
        },
        T,
        "D232 default dwindle restore keeps explicit workspace mode",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; option={:?} ws2={:?} ws1={:?}",
            d232_default_option(),
            d232_state_ws(2),
            d232_state_ws(1)
        )
    });
    assert_eq!(
        fs::read_to_string(&d210_mode_file).expect("D232 scrolling mode file retained"),
        d232_mode_scrolling
    );

    // Switch back to dwindle through the stock toggle: mode file disappears
    // and the deterministic dwindle tree is restored for the three windows.
    let reply = run_script(&d210_toggle, &["dwindle"]);
    assert!(
        reply.success,
        "D232 toggle dwindle failed: stdout={:?} stderr={:?}",
        bounded(&reply.stdout),
        bounded(&reply.stderr)
    );
    assert!(
        !d210_mode_file.exists(),
        "D232 dwindle toggle removes saved mode file when it matches default"
    );
    let cur = run_script(&d210_current, &[]);
    assert!(
        cur.success && cur.stdout == "dwindle\n",
        "D232 current dwindle: stdout={:?} stderr={:?}",
        bounded(&cur.stdout),
        bounded(&cur.stderr)
    );
    wait_until(
        || {
            d232_tiled_layout("active").as_deref() == Some("dwindle")
                && d232_state_ws(1).as_deref() == Some("1,1,3,dwindle")
                && geom_any_of(&d232_gtk_key) == Some((12, 12, 141, 216))
                && geom_any_of(&d232_qt_key) == Some((167, 12, 141, 101))
                && geom_any_of(&d232_foot_key) == Some((167, 127, 141, 101))
        },
        T,
        "D232 switch back to dwindle rebuilds deterministic tree",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; foot={:?} gtk={:?} qt={:?} state={}",
            geom_any_of(&d232_foot_key),
            geom_any_of(&d232_gtk_key),
            geom_any_of(&d232_qt_key),
            sess.ctl("omarchy-state")
        )
    });

    // Floating toggle keeps the underlying tiled layout truthful (dwindle) and
    // reports the stock floating mode from the saved file.
    let reply = run_script(&d210_toggle, &["floating"]);
    assert!(
        reply.success,
        "D232 toggle floating failed: stdout={:?} stderr={:?}",
        bounded(&reply.stdout),
        bounded(&reply.stderr)
    );
    assert_eq!(
        fs::read_to_string(&d210_mode_file).expect("D232 floating mode file"),
        d232_mode_floating
    );
    wait_until(
        || {
            d232_tiled_layout("active").as_deref() == Some("dwindle")
                && check_window_state(
                    &d232_foot_key,
                    true,
                    &["omarchy-mode-floated", "omarchy-floating-workspace"],
                    true,
                )
                && check_window_state(
                    &d232_gtk_key,
                    true,
                    &["omarchy-mode-floated", "omarchy-floating-workspace"],
                    true,
                )
                && check_window_state(
                    &d232_qt_key,
                    true,
                    &["omarchy-mode-floated", "omarchy-floating-workspace"],
                    true,
                )
        },
        APP_T,
        "D232 floating mode claims all real windows with truthful dwindle tiledLayout",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; tiled={:?} state={}",
            d232_tiled_layout("active"),
            sess.ctl("omarchy-state")
        )
    });
    let cur = run_script(&d210_current, &[]);
    assert!(
        cur.success && cur.stdout == "floating\n",
        "D232 current floating: stdout={:?} stderr={:?}",
        bounded(&cur.stdout),
        bounded(&cur.stderr)
    );

    // Floating -> scrolling through the stock toggle retiles the claimed
    // windows into deterministic scrolling columns.
    let reply = run_script(&d210_toggle, &["scrolling"]);
    assert!(
        reply.success,
        "D232 floating to scrolling failed: stdout={:?} stderr={:?}",
        bounded(&reply.stdout),
        bounded(&reply.stderr)
    );
    assert_eq!(
        fs::read_to_string(&d210_mode_file).expect("D232 scrolling mode file rewritten"),
        d232_mode_scrolling
    );
    wait_until(
        || {
            d232_tiled_layout("active").as_deref() == Some("scrolling")
                && sess.status().get("wm_layout_policy").map(String::as_str) == Some("scrolling")
                && [&d232_foot_key, &d232_gtk_key, &d232_qt_key]
                    .iter()
                    .all(|key| {
                        check_window_state(
                            key,
                            false,
                            &["omarchy-mode-floated", "omarchy-floating-workspace"],
                            false,
                        )
                    })
                && [&d232_foot_key, &d232_gtk_key, &d232_qt_key]
                    .iter()
                    .all(|key| geom_any_of(key).is_some_and(|g| g.2 == 133 && g.3 == 216))
        },
        APP_T,
        "D232 floating to scrolling retiles all windows",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; tiled={:?} foot={:?} gtk={:?} qt={:?} state={}",
            d232_tiled_layout("active"),
            geom_any_of(&d232_foot_key),
            geom_any_of(&d232_gtk_key),
            geom_any_of(&d232_qt_key),
            sess.ctl("omarchy-state")
        )
    });

    d232_foot.terminate();
    d232_gtk.terminate();
    d232_qt.terminate();
    wait_until(
        || sess.status().get("wm_windows").map(String::as_str) == Some("0"),
        APP_T,
        "D232 clients retired",
    )
    .expect("D232 clients retired");
    d210_hypr.terminate();
    let _ = fs::remove_dir_all(&d210_layout_dir);
    lines.push(format!(
        "scenario=workspace_modes_scrolling result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 hypr=pikes-compat-hypr real=gtk3-{gtk_version},qt6-{qt_version},foot-{foot_version} stock_toggle=scrolling->dwindle->floating->scrolling column_width=0.49 geometry_1=17,12,286x216 geometry_2=20,12,133x216+167,12,133x216 geometry_3=-124,12,133x216+23,12,133x216+170,12,133x216 focus_wrap=true swap=true resize_expand=17,12,233x216 resize_restore=true fullscreen=0,0,320x240 maximized=10,10,300x220 floating=53,40,213x160 tiled_restore=true group_slot=true group_cycle=true group_out=true worker_kill_layout_preserved=true frame_exact=true lock_restore=true reload_retention=true default_scrolling_ws2=true special_scrolling=17,12,286x216 default_dwindle_restore=true switch_dwindle=12,12,141x216+167,12,141x101+167,127,141x101 floating_tags=true tiled_layout_truthful=true ms={}",
        t_scrolling.elapsed().as_millis()
    ));

    // --- D11: bounded deferred window-rule placement with real dimensions (D213) ---
    let t_deferred = Instant::now();
    ctl_ok(&sess, "omarchy-workspace 1");
    wait_until(
        || {
            let status = sess.status();
            status.get("workspace").map(String::as_str) == Some("1")
                && status.get("wm_windows").map(String::as_str) == Some("0")
                && status.get("wm_special_active").map(String::as_str) == Some("-")
        },
        T,
        "clean workspace for D213 deferred rule",
    )
    .expect("clean workspace for D213 deferred rule");
    wait_quiet(&sess, "pre D213 deferred rule quiet");
    let deferred_config = "hl.config({ general = { gaps_in = 0, gaps_out = 0, border_size = 0 } })\n\
hl.window_rule({ match = { class = \"deferred-foot\" }, float = true, border_size = 0, move = { \"(monitor_w-window_w-40)\", \"(monitor_h*0.04)\" } })\n";
    let deferred_installs = lua_log_count(&lua_log, "event install_ok reload=1");
    fs::write(&lua_fx.config, deferred_config).expect("write D213 deferred config");
    lua.send_line("reload");
    wait_until(
        || lua_log_count(&lua_log, "event install_ok reload=1") > deferred_installs,
        T,
        "D213 deferred rule install",
    )
    .expect("D213 deferred rule install");
    sess.wait_status(
        |s| {
            s.get("adapter_rules").map(String::as_str) == Some("1")
                && s.get("adapter_installs_rejected").map(String::as_str) == Some("0")
        },
        T,
        "D213 deferred rule ready",
    );
    let mut d213_foot = spawn_terminal_keys_app(
        &sess,
        &terminal_bin,
        "d213-deferred-foot",
        Some("deferred-foot"),
    );
    wait_terminal_ready(&mut d213_foot, APP_T);
    let d213_entry = wait_window(&sess, "deferred-foot", APP_T);
    let d213_key = str_field(&d213_entry, "key").to_string();
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout.iter().any(|entry| {
                    entry.key() == d213_key
                        && entry.visible
                        && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (67, 10, 213, 160)
                        && entry.configured_w == 213
                        && entry.configured_h == 160
                })
            })
        },
        APP_T,
        "D213 deferred expression placement applied with real dimensions",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; layout={:?} log={}",
            parse_wm_layout(&sess.status()),
            bounded(&lua.log_text())
        )
    });
    wait_log_contains(
        &lua_log,
        "event policy token=",
        "D213 policy evaluation log",
    );
    let d213_log = lua.log_text();
    assert!(
        d213_log.contains("deferred=1 window=-") && d213_log.contains("deferred=0 window=213x160"),
        "D213 deferred policy log missing: {}",
        bounded(&d213_log)
    );
    assert!(
        !parse_wm_layout(&sess.status())
            .unwrap()
            .iter()
            .any(|e| e.key() == d213_key && e.x == 107),
        "D213 zero-window coordinate must never be applied"
    );
    let d213_pre = wait_quiet(&sess, "D213 pre-kill quiet");
    let d213_pre_layout = parse_wm_layout(&sess.status()).expect("D213 pre-kill layout");
    let d213_pre_epoch: u64 = d213_pre["epoch"].parse().expect("D213 pre epoch");
    let d213_pre_pid = d213_pre["worker_pid"].clone();
    sess.kill_worker(Signal::KILL);
    let d213_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > d213_pre_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "D213 worker recovery with deferred placement",
    );
    let d213_geom = |layout: &[WmLayoutEntry]| {
        layout
            .iter()
            .map(|e| {
                (
                    e.workspace,
                    e.x,
                    e.y,
                    e.tile_w,
                    e.tile_h,
                    e.configured_w,
                    e.configured_h,
                    e.visible,
                    e.focused,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        d213_geom(&parse_wm_layout(&d213_recovered).expect("D213 recovered layout")),
        d213_geom(&d213_pre_layout)
    );
    assert_eq!(d213_pre_layout.len(), 1);
    assert_ne!(
        d213_recovered["worker_pid"], d213_pre_pid,
        "D213 worker pid must change"
    );
    assert!(lua.alive(), "D213 Lua adapter exited");
    d213_foot.terminate();
    wait_until(
        || sess.status().get("wm_windows").map(String::as_str) == Some("0"),
        T,
        "D213 client retired",
    )
    .expect("D213 client retired");
    lines.push(format!(
        "scenario=window_rule_deferred result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 real=foot-{foot_version} rule=deferred-foot pre_map_window_unknown=true deferred_request=213x160 resolved_move=67,10 geometry=67,10,213x160 configured=213x160 wrong_zero_coord_absent=true worker_kill_preserved=true worker_pid_changed=true ms={}",
        t_deferred.elapsed().as_millis()
    ));

    // --- D12: truthful workspace-mode acknowledgements and stock-script refusal (D213) ---
    let t_ack = Instant::now();
    let ack_installs = lua_log_count(&lua_log, "event install_ok reload=1");
    let ack_invalid = "o = {}\nfunction o.workspace_mode(spec)\n  hl.dispatch(hl.dsp.window.tag({ tag = \"+bad\", window = \"address:0xdeadbeef\" }))\nend\n";
    fs::write(&lua_fx.config, ack_invalid).expect("write D213 truthful ack config");
    lua.send_line("reload");
    wait_until(
        || lua_log_count(&lua_log, "event install_ok reload=1") > ack_installs,
        T,
        "D213 truthful ack config install",
    )
    .expect("D213 truthful ack config install");
    sess.wait_status(
        |s| s.get("adapter_installs_rejected").map(String::as_str) == Some("0"),
        T,
        "D213 truthful ack install accepted",
    );
    let ack_sig = d201_sig;
    let mut d213_ack_hypr = HyprAdapterProc::spawn(&sess, ack_sig);
    assert_eq!(d213_ack_hypr.request("j/status"), HYPR_STATUS_JSON);
    let _ = fs::remove_dir_all(&d210_layout_dir);
    let ack_eval = run_ctx_tool(
        &d210_ctx,
        &d210_hyprctl,
        &[
            "eval",
            "o.workspace_mode({ workspace = \"1\", mode = \"floating\" })",
        ],
        None,
        Some(ack_sig),
    );
    assert!(
        !ack_eval.success
            && ack_eval.stdout.is_empty()
            && ack_eval.stderr.starts_with("pikes-compat-hypr: ")
            && ack_eval.stderr.len() <= 300
            && ack_eval.stderr.contains("err rejected"),
        "D213 rejected eval bounded failure: stdout={:?} stderr={:?}",
        bounded(&ack_eval.stdout),
        bounded(&ack_eval.stderr)
    );
    let ack_toggle = run_script_tool(
        &d210_ctx,
        &lua_fx.home,
        &d210_toggle,
        &["floating"],
        ack_sig,
    );
    assert!(
        !d210_layout_dir.join("1.lua").exists(),
        "D213 reject must not save a workspace mode file: stdout={:?} stderr={:?}",
        bounded(&ack_toggle.stdout),
        bounded(&ack_toggle.stderr)
    );
    assert!(lua.alive(), "D213 Lua adapter exited after truthful ack");
    d213_ack_hypr.terminate();
    lines.push(format!(
        "scenario=workspace_mode_ack_truthful result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 shim=private_path_hyprctl invalid_action=err_rejected eval_rejected_bounded=true stock_toggle_no_file=true ms={}",
        t_ack.elapsed().as_millis()
    ));

    lua.terminate();
    sess.quit();
}

// ---------------------------------------------------------------------------
// Scenario: real unmodified Quickshell shell working-day slice.
// ---------------------------------------------------------------------------

fn run_shell_working_day(lines: &mut Vec<String>, lines_static: &mut Vec<String>) {
    let t_shell_start = Instant::now();
    let quickshell_version = quickshell_version_string();
    let theme_path = Path::new(THEME_PATH);
    let theme = load_theme(theme_path);
    let empty = expected_empty_output();
    let (wl_copy, wl_paste, allowlist) = pinned_clipboard_tool_paths();

    let mut sess =
        SessionProc::launch_wm_with_theme_and_data_control_allowlist(theme_path, &allowlist);
    sess.wait_epoch_running(1, T);

    let mut hypr_adapter = HyprAdapterProc::spawn(&sess, HYPR_SIGNATURE);
    assert_eq!(hypr_adapter.request("j/status"), HYPR_STATUS_JSON);
    let mut events = HyprEvents::connect(&hypr_adapter.event_socket);
    wait_adapter_event_client_count(&hypr_adapter.log_path, 1);

    let lua_fx = setup_lua_fixture(&sess);
    let lua_log = sess.runtime_dir.join("working-lua.log");
    let mut lua = LuaAdapterProc::spawn(&sess, &lua_fx, &lua_log, 3000, "trusted");
    wait_lua_configured(
        &sess,
        &mut lua,
        (1, 242, 96, 95, 51),
        "pinned Omarchy Lua config for shell working day",
    );
    wait_log_contains(&lua_log, "event ready", "Lua adapter ready");
    wait_startup_stubs(&lua_fx);
    assert_eq!(
        lua.log_text()
            .lines()
            .filter(|line| line.contains("event install_ok reload=0 gen=1 records=242 native=96 aliases=95 skipped=8 duplicate_shadows=0 globals=51"))
            .count(),
        1
    );

    let (mut shell, ctx) = spawn_real_omarchy_shell_with_signature(&sess, Some(HYPR_SIGNATURE));
    let (_initial_shell_status, base_layout) =
        wait_real_shell_base_hypr(&sess, &mut shell, 5, STEP_BOUND);
    // The unmodified shell's bar/dock sync-glass startup scripts invoke the
    // pinned omarchy-restart-hyprctl, which completes one or more real bounded
    // reloads through the authority/Lua adapter transaction.
    let shell_status = wait_shell_startup_reload_baseline(&sess);
    let base_gen: u64 = shell_status["bindings_generation"]
        .parse()
        .expect("baseline generation");
    let base_installs: u64 = shell_status["adapter_installs_ok"]
        .parse()
        .expect("baseline installs");
    let base_reloads: u64 = shell_status["adapter_reloads_ok"]
        .parse()
        .expect("baseline reloads");
    let gen_d6_valid = base_gen + 1;
    let gen_d6_restore = base_gen + 2;
    let gen_d6b_valid = base_gen + 3;
    let gen_d6b_restore = base_gen + 4;
    shell.assert_alive("initial unmodified Omarchy shell for working day");
    let shell_pid = shell.pid;
    assert_eq!(shell_status["global_shortcuts"], "46");
    assert_eq!(shell_status["bindings_mode"], "configured");
    assert_eq!(shell_status["bindings_records"], "242");
    assert_eq!(shell_status["bindings_native"], "96");
    assert_eq!(shell_status["bindings_aliases"], "95");
    assert_eq!(shell_status["bindings_globals"], "51");
    assert_eq!(shell_status["bindings_rejected"], "0");
    assert!(
        base_installs >= 2,
        "expected pinned omarchy-restart-hyprctl startup reload(s)"
    );
    assert_eq!(base_reloads, base_installs - 1);
    assert_eq!(base_gen, base_installs);
    assert_eq!(shell_status["adapter_installs_rejected"], "0");
    assert_eq!(shell_status["theme_background"], theme.bg_hex);
    assert_eq!(shell_status["theme_foreground"], theme.fg_hex);
    assert_eq!(shell_status["theme_accent"], theme.accent_hex);
    assert_eq!(
        parse_usable_area(&shell_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    let base_info = assert_base_layers_with_ipc(&base_layout, "working-day shell base");
    let expected_base_scene = expected_ipc_base_scene(&base_info);
    let base_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_base_scene.as_slice(),
        STEP_BOUND,
        "base layer stack for working day shell",
    );
    assert_eq!(base_scene, expected_base_scene);
    let base_layer_count = base_layout.len();
    assert_eq!(base_layer_count, 5);

    let ping = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping baseline");
    assert_eq!(ping.stdout.trim(), "ok");
    let plugins_reply = qs_ipc_ok(
        &ctx,
        &["shell", "listPlugins"],
        "shell listPlugins baseline",
    );
    let plugins_value = pikes::core::control::parse_json(&plugins_reply.stdout, 64 * 1024)
        .expect("parse real shell listPlugins JSON");
    let plugin_entries = plugins_value.as_array().expect("listPlugins array");
    assert!(plugin_entries.len() > 20, "expected >20 shell plugins");
    for (id, require_active) in [
        ("omarchy.bar", true),
        ("omarchy.dock", false),
        ("omarchy.workspaces", false),
        ("omarchy.clipboard", false),
    ] {
        let plugin = plugin_entries
            .iter()
            .find(|plugin| plugin.field("id").and_then(JsonValue::as_str) == Some(id))
            .unwrap_or_else(|| panic!("plugin {id} missing from real shell listPlugins"));
        assert_eq!(
            plugin.field("enabled").and_then(JsonValue::as_bool),
            Some(true),
            "{id} must be enabled"
        );
        if require_active {
            assert_eq!(
                plugin.field("active").and_then(JsonValue::as_bool),
                Some(true),
                "{id} must be active"
            );
        }
    }
    let clipboard_plugin = plugin_entries
        .iter()
        .find(|plugin| plugin.field("id").and_then(JsonValue::as_str) == Some("omarchy.clipboard"))
        .expect("omarchy.clipboard plugin present");
    assert!(clipboard_plugin
        .field("kinds")
        .and_then(JsonValue::as_array)
        .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("overlay"))));

    lines.push(format!(
        "scenario=shell_baseline result=PASS claim=pikes_only shell=unmodified-omarchy-shell path={REAL_SHELL_PATH} quickshell={quickshell_version} layers=5 bar_dock_panel_geometry_exact=true usable_area=0,26,320,214 theme={} plugins={} ping=ok global_shortcuts=46 bindings=242/96/95/51 ms={}",
        theme.bg_hex,
        plugin_entries.len(),
        t_shell_start.elapsed().as_millis()
    ));

    let refresh_baseline =
        |shell: &mut AppProc, sess: &SessionProc, what: &str| -> (Vec<u8>, PixelStats) {
            align_away_from_minute_rollover();
            let (_, pixels) = wait_stable_pixels(
                sess,
                1,
                STEP_BOUND,
                |pixels| render_with_bar_ok(pixels, &empty),
                what,
            );
            let stats = real_shell_pixel_stats(&pixels);
            assert!(
                stats.non_bg_total >= REAL_SHELL_MIN_NON_BG_PIXELS && stats.distinct >= 2,
                "{what}: non-trivial shell render"
            );
            assert!(
                stats.bar_non_bg >= REAL_SHELL_MIN_BAR_PIXELS,
                "{what}: bar band non-trivial"
            );
            shell.assert_alive(what);
            (pixels, stats)
        };

    // --- D1: workspace events + bar reaction ---
    let t_workspace = Instant::now();
    let (baseline_pixels, baseline_stats) =
        refresh_baseline(&mut shell, &sess, "shell baseline render");
    shortcut(&sess, MOD_SUPER, KEY_2);
    sess.wait_status(
        |s| {
            s.get("workspace") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"0".to_string())
        },
        T,
        "SUPER+2 workspace 2",
    );
    events.wait_exact("createworkspacev2>>2,2");
    events.wait_exact("focusedmon>>HEADLESS-1,2");
    events.wait_exact("workspacev2>>2,2");
    let ws2_pixels = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != baseline_stats.bar_band_hash
                && render_with_bar_ok(pixels, &empty)
        },
        "shell bar reaction to workspace 2",
    )
    .1;
    let ws2_stats = real_shell_pixel_stats(&ws2_pixels);
    assert_ne!(ws2_stats.bar_band_hash, baseline_stats.bar_band_hash);
    assert_ne!(ws2_stats.hash, baseline_stats.hash);
    shortcut(&sess, MOD_SUPER, KEY_1);
    sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "SUPER+1 workspace 1",
    );
    events.wait_exact("focusedmon>>HEADLESS-1,1");
    events.wait_exact("workspacev2>>1,1");
    events.wait_exact("destroyworkspacev2>>2,2");
    let (_, return_pixels) = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "shell output returns baseline after workspace 1",
    );
    assert_eq!(return_pixels, baseline_pixels);
    shell.assert_alive("workspace events");
    lines.push(format!(
        "scenario=shell_workspace_events result=PASS claim=pikes_only events=createworkspacev2,focusedmon,workspacev2,destroyworkspacev2 bar_reacted=true return_baseline_byte_exact=true ms={}",
        t_workspace.elapsed().as_millis()
    ));

    // --- D2: special workspace events + D190 dimmed shell layers ---
    let t_special = Instant::now();
    let (baseline_pixels, baseline_stats) =
        refresh_baseline(&mut shell, &sess, "shell baseline before special");
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    sess.wait_status(
        |s| {
            s.get("wm_special_active")
                .is_some_and(|value| value == "qconsole")
                && s.get("wm_special_count").is_some_and(|v| v == "1")
                && s.get("workspace").is_some_and(|v| v == "1")
                && s.get("wm_visible").is_some_and(|v| v == "0")
        },
        T,
        "SUPER+code49 shows shell qconsole special",
    );
    events.wait_exact("activespecial>>special:qconsole,HEADLESS-1");
    events.wait_exact("activespecialv2>>special:qconsole,special:qconsole,HEADLESS-1");
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/monitors",
        "\"specialWorkspace\":{\"address\":\"special:qconsole\",\"type\":\"special\",\"name\":\"special:qconsole\"}",
        "monitor active qconsole",
    );
    let qconsole_pixels = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != baseline_stats.bar_band_hash
                && render_with_bar_ok(pixels, &empty)
        },
        "shell bar reaction to qconsole",
    )
    .1;
    let qconsole_stats = real_shell_pixel_stats(&qconsole_pixels);
    assert_ne!(qconsole_stats.hash, baseline_stats.hash);
    let qconsole_diff_pixels = diff_pixels_between(&baseline_pixels, &qconsole_pixels);
    let qconsole_bar_diff = diff_bar_pixels_between(&baseline_pixels, &qconsole_pixels);
    assert!(
        qconsole_bar_diff >= REAL_SHELL_MIN_BAR_PIXELS,
        "shell bar must repaint for qconsole: bar_diff={qconsole_bar_diff}"
    );
    assert!(
        qconsole_diff_pixels > qconsole_bar_diff,
        "qconsole must dim underlying shell layers outside bar: full_diff={qconsole_diff_pixels} bar_diff={qconsole_bar_diff}"
    );
    let ping_special = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping with qconsole");
    assert_eq!(ping_special.stdout.trim(), "ok");
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    sess.wait_status(
        |s| {
            s.get("wm_special_active").is_some_and(|value| value == "-")
                && s.get("workspace").is_some_and(|v| v == "1")
        },
        T,
        "SUPER+code49 hides shell qconsole special",
    );
    events.wait_exact("activespecial>>,HEADLESS-1");
    events.wait_exact("activespecialv2>>,,HEADLESS-1");
    let (_, closed_pixels) = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "shell output returns baseline after qconsole hide",
    );
    assert_eq!(closed_pixels, baseline_pixels);
    shell.assert_alive("special workspace events");
    lines.push(format!(
        "scenario=shell_special_workspace_events result=PASS claim=pikes_only events=activespecial,activespecialv2 qconsole_bar_diff={qconsole_bar_diff} outside_bar_diff={} dimmed_underlay=true hide_restore_byte_exact=true ms={}",
        qconsole_diff_pixels - qconsole_bar_diff,
        t_special.elapsed().as_millis()
    ));

    // --- D3: global shortcut opens/closes real menu overlay ---
    let t_menu = Instant::now();
    let (baseline_pixels, baseline_stats) =
        refresh_baseline(&mut shell, &sess, "shell baseline before menu");
    shortcut(&sess, MOD_SUPER, KEY_SPACE);
    let (open_status, open_layout, open_overlay) =
        wait_menu_open_hypr(&sess, &mut shell, &base_layout, STEP_BOUND);
    assert_eq!(open_layout.len(), base_layer_count + 1);
    assert_eq!(open_overlay.layer, 3);
    assert_eq!(open_overlay.namespace_len, REAL_SHELL_MENU_NAME_LEN);
    assert_eq!(open_overlay.keyboard, 1);
    assert_eq!(
        (open_overlay.x, open_overlay.y),
        (0, 0),
        "menu overlay position"
    );
    assert_eq!(
        (open_overlay.width, open_overlay.height),
        (OUTPUT_WIDTH, OUTPUT_HEIGHT)
    );
    assert_eq!(open_status["global_shortcuts"], "46");
    assert_eq!(open_status["bindings_records"], "242");
    let open_pixels = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |pixels| menu_overlay_render_ok(pixels, &empty, baseline_stats.non_bg_total),
        "menu overlay render",
    )
    .1;
    let open_stats = real_shell_pixel_stats(&open_pixels);
    assert!(
        open_stats.non_bg_total >= baseline_stats.non_bg_total + REAL_SHELL_MENU_MIN_EXTRA_PIXELS
    );
    assert_ne!(open_stats.hash, baseline_stats.hash);
    shell.assert_alive("menu open");
    let _ = synth_key(&sess, KEY_ESCAPE);
    let (close_method, hidden_status) =
        if let Some(status) = wait_menu_hidden_hypr_try(&sess, &mut shell, &base_layout, T) {
            ("synthetic_escape".to_string(), status)
        } else {
            let _ = qs_ipc_ok(
                &ctx,
                &["shell", "hide", "omarchy.menu"],
                "menu hide fallback",
            );
            (
                "qs_ipc_hide_fallback".to_string(),
                wait_menu_hidden_hypr(&sess, &mut shell, &base_layout, STEP_BOUND),
            )
        };
    assert_eq!(
        parse_layer_layout(&hidden_status).expect("hidden layout"),
        base_layout
    );
    let (_, closed_pixels) = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "menu hide returns baseline",
    );
    assert_eq!(closed_pixels, baseline_pixels);
    shell.assert_alive("menu closed");
    lines.push(format!(
        "scenario=shell_global_shortcut_menu result=PASS claim=pikes_only shortcut=SUPER+SPACE close_method={close_method} overlay_layer=3 overlay_geometry=0,0,320x240 overlay_extra_pixels={} return_baseline_byte_exact=true ms={}",
        open_stats.non_bg_total - baseline_stats.non_bg_total,
        t_menu.elapsed().as_millis()
    ));

    // --- D4: stock clipboard history text transfer ---
    let t_clipboard = Instant::now();
    let history_path = ctx.home.join(".local/state/omarchy/clipboard-history.json");
    wait_until(
        || {
            fs::read_to_string(&history_path)
                .map(|text| text.contains("[]"))
                .unwrap_or(false)
        },
        STEP_BOUND,
        "stock clipboard plugin initializes history file",
    )
    .unwrap_or_else(|e| panic!("{e}; shell_log={:?}", bounded(&shell.log_text())));
    wait_until(
        || find_descendant(shell.pid, &["wl-paste", "--watch", "capture.sh"]).is_some(),
        STEP_BOUND,
        "stock clipboard plugin wl-paste watcher running",
    )
    .unwrap_or_else(|e| panic!("{e}; shell_log={:?}", bounded(&shell.log_text())));
    let clip_text = "pikes-working-day-clipboard-2026";
    let copy = run_ctx_tool(
        &ctx,
        &wl_copy,
        &["--type", "text/plain"],
        Some(clip_text.as_bytes()),
        None,
    );
    assert!(
        copy.success,
        "real wl-copy failed: stdout={:?} stderr={:?}",
        copy.stdout, copy.stderr
    );
    wait_until(
        || {
            fs::read_to_string(&history_path)
                .map(|text| text.contains(clip_text))
                .unwrap_or(false)
        },
        STEP_BOUND,
        "stock clipboard plugin captures copied text",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; history={:?}; shell_log={:?}",
            bounded(&fs::read_to_string(&history_path).unwrap_or_default()),
            bounded(&shell.log_text())
        )
    });
    let history_text = fs::read_to_string(&history_path).expect("read clipboard history");
    let history_value =
        pikes::core::control::parse_json(&history_text, 64 * 1024).expect("parse history JSON");
    let history_entries = history_value.as_array().expect("history array");
    let recorded_index = history_entries
        .iter()
        .position(|entry| {
            entry.field("type").and_then(JsonValue::as_str) == Some("text")
                && entry.field("text").and_then(JsonValue::as_str) == Some(clip_text)
        })
        .unwrap_or_else(|| panic!("copied text missing from clipboard history"));
    let paste_script = Path::new("/usr/share/omarchy/bin/omarchy-clipboard-paste-text");
    let index_text = recorded_index.to_string();
    let paste_reply = run_ctx_tool(
        &ctx,
        paste_script,
        &["--copy-only", "--history-index", &index_text],
        None,
        None,
    );
    assert!(
        paste_reply.success,
        "stock clipboard paste helper failed: stdout={:?} stderr={:?}",
        paste_reply.stdout, paste_reply.stderr
    );
    let pasted = run_ctx_tool(&ctx, &wl_paste, &["--no-newline"], None, None);
    assert!(
        pasted.success,
        "real wl-paste after stock helper failed: stdout={:?} stderr={:?}",
        pasted.stdout, pasted.stderr
    );
    assert_eq!(pasted.stdout, clip_text, "stock clipboard paste roundtrip");
    shell.assert_alive("clipboard history");
    lines.push(format!(
        "scenario=shell_clipboard_history result=PASS claim=pikes_only plugin=omarchy.clipboard watcher=wl-paste_capture.sh history_entries={} recorded_index={} chars={} stock_paste_helper=ok wl_paste_roundtrip_match=true ms={}",
        history_entries.len(),
        recorded_index,
        clip_text.len(),
        t_clipboard.elapsed().as_millis()
    ));

    // --- D5: hyprctl read queries used by stock scripts through real shim ---
    let t_queries = Instant::now();
    let fixture_dir = sess.runtime_dir.join("working-day-fixtures");
    let terminal_bin = compile_fixture(
        &fixture_dir,
        "terminal_keys.c",
        TERMINAL_KEYS_SRC,
        "terminal_keys",
        "gcc",
        None,
        &[],
    );
    let mut foot = spawn_terminal_keys(&sess, &terminal_bin, "shell-foot");
    wait_terminal_ready(&mut foot, APP_T);
    let foot_window = wait_window(&sess, "foot", APP_T);
    let foot_key = str_field(&foot_window, "key").to_string();
    let foot_id = u64_field(&foot_window, "window_id");
    wait_quiet(&sess, "shell foot mapped");
    sess.wait_status(
        |s| {
            s.get("wm_focus").is_some_and(|value| value == &foot_key)
                || s.get("keyboard_focus")
                    .is_some_and(|value| value == &foot_key)
        },
        APP_T,
        "shell foot focused",
    );
    let layout_after_foot = parse_wm_layout(&sess.status()).unwrap();
    let foot_layout = layout_after_foot
        .iter()
        .find(|entry| entry.key() == foot_key)
        .expect("foot layout entry");
    let addr = format!("0x{foot_id:x}");
    ctl_ok(&sess, "synthetic-pointer-move 42 84");
    let pointer_deadline = Instant::now() + T;
    while hypr_adapter.request("cursorpos") != "42, 84" {
        assert!(
            Instant::now() < pointer_deadline,
            "timeout waiting for adapter cursorpos 42, 84; got {}",
            hypr_adapter.request("cursorpos")
        );
        thread::sleep(Duration::from_millis(5));
    }
    let hyprctl = ctx.bin_dir.join("hyprctl");
    let aw = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["-j", "activewindow"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        aw.success && aw.stderr.is_empty(),
        "hyprctl activewindow failed: stdout={:?} stderr={:?}",
        aw.stdout,
        aw.stderr
    );
    assert_eq!(
        aw.stdout.trim_end(),
        hypr_adapter.request("j/activewindow"),
        "hyprctl activewindow must match adapter query"
    );
    let aw_value = pikes::core::control::parse_json(aw.stdout.trim_end(), 64 * 1024)
        .expect("parse activewindow JSON");
    assert_eq!(str_field(&aw_value, "address"), addr);
    assert_eq!(str_field(&aw_value, "class"), "foot");
    assert_eq!(u64_field(&aw_value, "pid"), u64::from(foot.pid));
    assert_eq!(u64_field(&aw_value, "focusHistoryID"), 0);
    assert_eq!(
        aw_value
            .field("workspace")
            .and_then(|w| w.field("id"))
            .and_then(JsonValue::as_u64),
        Some(1)
    );
    let aw_size = array_field(&aw_value, "size");
    assert_eq!(aw_size.len(), 2, "activewindow size array");
    assert_eq!(
        aw_size[0].as_u64().unwrap_or(0) as u32,
        foot_layout.tile_w,
        "activewindow width matches authority layout geometry"
    );
    let aw_tags: Vec<String> = array_field(&aw_value, "tags")
        .iter()
        .filter_map(|tag| tag.as_str().map(str::to_string))
        .collect();
    assert!(
        aw_tags.iter().any(|tag| tag == "terminal*"),
        "activewindow must carry authority terminal tag: {:?}",
        aw_tags
    );
    assert_eq!(
        aw_value.field("pinned").and_then(JsonValue::as_bool),
        Some(false),
        "pinned is truthful false (pin unsupported)"
    );
    let clients_json = hypr_adapter.request("j/clients");
    let clients_value = pikes::core::control::parse_json(clients_json.trim_end(), 64 * 1024)
        .expect("parse clients JSON");
    let client_entry = clients_value
        .as_array()
        .unwrap_or_else(|| panic!("clients JSON must be an array: {clients_json}"))
        .iter()
        .find(|entry| str_field(entry, "address") == addr)
        .unwrap_or_else(|| panic!("clients missing {addr}: {clients_json}"));
    let client_tags: Vec<String> = array_field(client_entry, "tags")
        .iter()
        .filter_map(|tag| tag.as_str().map(str::to_string))
        .collect();
    assert!(
        client_tags.iter().any(|tag| tag == "terminal*"),
        "clients JSON must carry authority terminal tag: {:?}",
        client_tags
    );
    assert_eq!(
        client_entry.field("pinned").and_then(JsonValue::as_bool),
        Some(false)
    );
    assert_eq!(
        client_entry.field("pid").and_then(JsonValue::as_u64),
        Some(u64::from(foot.pid)),
        "clients pid must match the real foot process"
    );
    let aws = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["activeworkspace", "-j"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        aws.success && aws.stderr.is_empty(),
        "hyprctl activeworkspace failed: stdout={:?} stderr={:?}",
        aws.stdout,
        aws.stderr
    );
    assert_eq!(
        aws.stdout.trim_end(),
        hypr_adapter.request("j/activeworkspace")
    );
    let aws_value = pikes::core::control::parse_json(aws.stdout.trim_end(), 64 * 1024)
        .expect("parse activeworkspace JSON");
    assert_eq!(u64_field(&aws_value, "id"), 1);
    assert_eq!(str_field(&aws_value, "name"), "1");
    assert_eq!(str_field(&aws_value, "tiledLayout"), "dwindle");
    let cursor_plain = run_ctx_tool(&ctx, &hyprctl, &["cursorpos"], None, Some(HYPR_SIGNATURE));
    assert!(
        cursor_plain.success && cursor_plain.stderr.is_empty(),
        "hyprctl cursorpos failed: stdout={:?} stderr={:?}",
        cursor_plain.stdout,
        cursor_plain.stderr
    );
    assert_eq!(cursor_plain.stdout, "42, 84\n");
    let trimmed = cursor_plain.stdout.trim();
    let (x_part, y_part) = trimmed
        .split_once(", ")
        .expect("plain cursorpos pinned parser split");
    assert_eq!(x_part.parse::<i32>().expect("x parse"), 42);
    assert_eq!(y_part.parse::<i32>().expect("y parse"), 84);
    let cursor_json = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["-j", "cursorpos"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        cursor_json.success && cursor_json.stderr.is_empty(),
        "hyprctl -j cursorpos failed: stdout={:?} stderr={:?}",
        cursor_json.stdout,
        cursor_json.stderr
    );
    assert_eq!(
        cursor_json.stdout.trim_end(),
        hypr_adapter.request("j/cursorpos")
    );
    assert_eq!(cursor_json.stdout.trim_end(), "{\"x\":42,\"y\":84}");
    let layers_reply = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["-j", "layers"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        layers_reply.success && layers_reply.stderr.is_empty(),
        "hyprctl layers failed: stdout={:?} stderr={:?}",
        layers_reply.stdout,
        layers_reply.stderr
    );
    assert_eq!(
        layers_reply.stdout.trim_end(),
        hypr_adapter.request("j/layers")
    );
    let layers_json = pikes::core::control::parse_json(layers_reply.stdout.trim_end(), 64 * 1024)
        .expect("parse hyprctl layers JSON");
    let levels = layers_json
        .field("HEADLESS-1")
        .and_then(|monitor| monitor.field("levels"))
        .and_then(JsonValue::as_object)
        .expect("layers monitor levels object");
    let mut layer_entries = Vec::new();
    for (level, value) in levels {
        assert!(matches!(level.as_str(), "0" | "1" | "2" | "3"));
        for entry in value.as_array().expect("layers level array") {
            assert_eq!(
                entry.field("pid").and_then(JsonValue::as_u64),
                Some(u64::from(shell_pid)),
                "layer pid must match the real Quickshell process"
            );
            assert_eq!(entry.field("monitor").and_then(JsonValue::as_u64), Some(0));
            assert_eq!(
                entry.field("monitorName").and_then(JsonValue::as_str),
                Some("HEADLESS-1")
            );
            assert_eq!(
                entry.field("mapped").and_then(JsonValue::as_bool),
                Some(true)
            );
            assert_eq!(
                entry.field("onscreen").and_then(JsonValue::as_bool),
                Some(true)
            );
            assert!(entry.field("x").and_then(JsonValue::as_i64).is_some());
            assert!(entry.field("y").and_then(JsonValue::as_i64).is_some());
            assert!(entry.field("w").and_then(JsonValue::as_u64).is_some());
            assert!(entry.field("h").and_then(JsonValue::as_u64).is_some());
            layer_entries.push(
                entry
                    .field("namespace")
                    .and_then(JsonValue::as_str)
                    .unwrap_or(""),
            );
        }
    }
    assert_eq!(layer_entries.len(), base_layout.len());
    assert!(layer_entries.contains(&"omarchy-bar"));
    assert!(layer_entries.contains(&"omarchy-dock"));
    let jq_layers = run_ctx_tool(
        &ctx,
        Path::new("/usr/sbin/jq"),
        &[
            "-e",
            "[.. | objects | select(.namespace? == \"org.omarchy.screensaver\")] | length == 0",
        ],
        Some(layers_reply.stdout.as_bytes()),
        None,
    );
    assert!(
        jq_layers.success && jq_layers.stderr.is_empty(),
        "pinned jq layers query failed: stdout={:?} stderr={:?}",
        jq_layers.stdout,
        jq_layers.stderr
    );
    let instances_reply = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["-j", "instances"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        instances_reply.success && instances_reply.stderr.is_empty(),
        "hyprctl instances failed: stdout={:?} stderr={:?}",
        instances_reply.stdout,
        instances_reply.stderr
    );
    assert_eq!(
        instances_reply.stdout.trim_end(),
        hypr_adapter.request("j/instances")
    );
    let instances_json =
        pikes::core::control::parse_json(instances_reply.stdout.trim_end(), 64 * 1024)
            .expect("parse hyprctl instances JSON");
    let instance_entries = instances_json.as_array().expect("instances array");
    assert_eq!(instance_entries.len(), 1);
    assert_eq!(
        instance_entries[0]
            .field("instance")
            .and_then(JsonValue::as_str),
        Some(HYPR_SIGNATURE)
    );
    assert_eq!(
        instance_entries[0].field("pid").and_then(JsonValue::as_u64),
        Some(u64::from(sess.pid))
    );
    assert_eq!(
        instance_entries[0]
            .field("wl_socket")
            .and_then(JsonValue::as_str),
        Some(ctx.wayland_display.as_str())
    );
    assert!(instance_entries[0]
        .field("time")
        .and_then(JsonValue::as_u64)
        .is_some_and(|t| t > 0));
    let instances_no_env = run_ctx_tool(&ctx, &hyprctl, &["-j", "instances"], None, None);
    assert!(
        instances_no_env.success && instances_no_env.stderr.is_empty(),
        "env-less hyprctl instances failed: stdout={:?} stderr={:?}",
        instances_no_env.stdout,
        instances_no_env.stderr
    );
    assert_eq!(
        instances_no_env.stdout.trim_end(),
        instances_reply.stdout.trim_end()
    );
    let instances_zero_envless = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["--instance", "0", "-j", "instances"],
        None,
        None,
    );
    assert!(
        instances_zero_envless.success && instances_zero_envless.stderr.is_empty(),
        "--instance 0 failed: stdout={:?} stderr={:?}",
        instances_zero_envless.stdout,
        instances_zero_envless.stderr
    );
    assert_eq!(
        instances_zero_envless.stdout.trim_end(),
        instances_reply.stdout.trim_end()
    );
    let instance_wrong = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["--instance", "wrong-instance", "-j", "instances"],
        None,
        None,
    );
    assert!(!instance_wrong.success && instance_wrong.stdout.is_empty());
    assert!(instance_wrong.stderr.contains("instance_mismatch"));
    assert!(instance_wrong.stderr.len() <= 300);
    let plugin_reply = run_ctx_tool(&ctx, &hyprctl, &["plugin", "list", "-j"], None, None);
    assert!(
        plugin_reply.success && plugin_reply.stderr.is_empty() && plugin_reply.stdout == "[]\n",
        "hyprctl plugin list: stdout={:?} stderr={:?}",
        plugin_reply.stdout,
        plugin_reply.stderr
    );
    let jq_plugin = run_ctx_tool(
        &ctx,
        Path::new("/usr/sbin/jq"),
        &["-e", "any(.[]?; .name == \"hyprbars\")"],
        Some(plugin_reply.stdout.as_bytes()),
        None,
    );
    assert!(!jq_plugin.success && jq_plugin.stderr.is_empty());
    assert_eq!(jq_plugin.stdout.trim(), "false");
    for (name, expected) in [
        (
            "misc:disable_autoreload",
            "{\"option\":\"misc:disable_autoreload\",\"int\":0,\"bool\":true}",
        ),
        (
            "debug:suppress_errors",
            "{\"option\":\"debug:suppress_errors\",\"int\":0,\"bool\":false}",
        ),
        (
            "decoration:blur:enabled",
            "{\"option\":\"decoration:blur:enabled\",\"int\":0,\"bool\":false}",
        ),
        (
            "decoration:shadow:enabled",
            "{\"option\":\"decoration:shadow:enabled\",\"int\":0,\"bool\":false}",
        ),
    ] {
        let option_reply = run_ctx_tool(
            &ctx,
            &hyprctl,
            &["-j", "getoption", name],
            None,
            Some(HYPR_SIGNATURE),
        );
        assert!(
            option_reply.success && option_reply.stderr.is_empty(),
            "hyprctl getoption {name}: stdout={:?} stderr={:?}",
            option_reply.stdout,
            option_reply.stderr
        );
        assert_eq!(option_reply.stdout.trim_end(), expected);
    }
    let gaps_out = sess.status()["wm_gaps_out"].clone();
    let gaps_reply = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["-j", "getoption", "general:gaps_out"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        gaps_reply.success && gaps_reply.stderr.is_empty(),
        "getoption gaps_out: {:?} {:?}",
        gaps_reply.stdout,
        gaps_reply.stderr
    );
    assert_eq!(
        gaps_reply.stdout.trim_end(),
        format!("{{\"option\":\"general:gaps_out\",\"int\":{gaps_out},\"css\":\"{gaps_out} {gaps_out} {gaps_out} {gaps_out}\"}}")
    );
    let instance_option = run_ctx_tool(
        &ctx,
        &hyprctl,
        &[
            "--instance",
            HYPR_SIGNATURE,
            "-j",
            "getoption",
            "misc.disable_autoreload",
        ],
        None,
        None,
    );
    assert!(
        instance_option.success && instance_option.stderr.is_empty(),
        "--instance getoption failed: stdout={:?} stderr={:?}",
        instance_option.stdout,
        instance_option.stderr
    );
    assert_eq!(
        instance_option.stdout.trim_end(),
        "{\"option\":\"misc:disable_autoreload\",\"int\":0,\"bool\":true}"
    );
    shell.assert_alive("hyprctl read queries");
    assert!(
        hypr_adapter.alive(),
        "hypr adapter alive after read queries"
    );
    lines.push(format!(
        "scenario=hyprctl_read_queries result=PASS claim=pikes_only shim=private_path_hyprctl queries=activewindow,activeworkspace,cursorpos,cursorpos_-j,layers,instances,plugin_list,getoption_extended activewindow_address_match=true workspace=1 tiledLayout=dwindle cursorpos_plain=(42,84) cursorpos_json_match=true layers_entries={} layers_bar_dock=true layers_jq_consumer=true instances_pid_socket_time=true instances_envless=true instance_zero=true instance_wrong_bounded=true plugin_empty=true plugin_jq_consumer=false options_bool_truthful=true instance_option_match=true adapter_match=true stock_script_actions=not_claimed ms={}",
        layer_entries.len(),
        t_queries.elapsed().as_millis()
    ));
    lines.push(
        "scenario=reload_guard_script_side_effects result=SKIP reason=pinned omarchy-hyprland-reload-guard writes state under /run and invokes eval config mutation outside the closed shim subset; its exact misc.disable_autoreload/debug.suppress_errors/instances query forms are proven through the real shim and bounded reload/configerrors transaction is proven by scenario hyprctl_reload claim=pikes_only".to_string(),
    );
    lines.push(
        "scenario=restart_theme_script_side_effects result=SKIP reason=pinned omarchy-restart-hyprctl/omarchy-restart-shell/omarchy-theme-set-herdr-machines mutate or restart a live session and their scripted side effects are not run; their instances/--instance query field usage is proven through the real shim claim=pikes_only".to_string(),
    );

    // --- D5b: pinned Omarchy window scripts end-to-end (D194) ---
    let t_scripts = Instant::now();
    let scripts_dir = Path::new(OMARCHY_PATH).join("bin");
    let focus_script = scripts_dir.join("omarchy-hyprland-focus-app");
    let tile_script = scripts_dir.join("omarchy-hyprland-window-tile");
    let fullscreen_script = scripts_dir.join("omarchy-hyprland-window-tiled-fullscreen-toggle");
    let width_script = scripts_dir.join("omarchy-hyprland-window-width");
    for script in [
        &focus_script,
        &tile_script,
        &fullscreen_script,
        &width_script,
    ] {
        assert!(
            script.is_file(),
            "pinned Omarchy script missing: {}",
            script.display()
        );
    }
    let script_io = |reply: &QsReply| {
        format!(
            "{},{},{}",
            reply.success,
            hex_bytes(reply.stdout.as_bytes()),
            hex_bytes(reply.stderr.as_bytes())
        )
    };
    let mut foot_two =
        spawn_terminal_keys_app(&sess, &terminal_bin, "shell-foot-two", Some("foot-two"));
    wait_terminal_ready(&mut foot_two, APP_T);
    wait_until(
        || find_window(&sess, "foot-two").is_some(),
        APP_T,
        "second script foot window mapped",
    )
    .expect("second script foot window mapped");
    let second = wait_window(&sess, "foot-two", APP_T);
    let second_key = str_field(&second, "key").to_string();
    let second_id = u64_field(&second, "window_id");
    let second_addr = format!("0x{second_id:x}");
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key),
        APP_T,
        "second script foot focused after map",
    );
    wait_quiet(&sess, "two foot windows before pinned scripts");
    let baseline = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|layout| {
                layout.iter().filter(|entry| entry.visible).count() == 2
                    && layout_geom(&layout, &foot_key).is_some()
                    && layout_geom(&layout, &second_key).is_some()
            })
        },
        T,
        "two tiled foot windows before scripts",
    );
    let baseline_layout = parse_wm_layout(&baseline).expect("baseline wm layout");
    let foot_geom = layout_geom(&baseline_layout, &foot_key).expect("foot geometry");
    let second_geom = layout_geom(&baseline_layout, &second_key).expect("second geometry");
    assert!(
        foot_geom.2 < 320 && second_geom.2 < 320,
        "baseline must be two tiled columns"
    );
    let tiled_two = |s: &BTreeMap<String, String>| {
        parse_wm_layout(s).is_ok_and(|layout| {
            layout.iter().filter(|entry| entry.visible).count() == 2
                && layout_geom(&layout, &foot_key) == Some(foot_geom)
                && layout_geom(&layout, &second_key) == Some(second_geom)
        })
    };

    // 1. focus-app: real script changes focus from foot to foot-two.
    ctl_ok(&sess, &format!("omarchy-focus-window {foot_id}"));
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        &format!("\"address\":\"0x{foot_id:x}\""),
        "adapter foot focused before focus-app script",
    );
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/clients",
        &format!("\"address\":\"{second_addr}\""),
        "adapter observed foot-two before focus-app script",
    );
    let focus_reply = run_ctx_tool(
        &ctx,
        &focus_script,
        &["foot-two"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        focus_reply.success,
        "pinned focus-app script failed: stdout={:?} stderr={:?}",
        bounded(&focus_reply.stdout),
        bounded(&focus_reply.stderr)
    );
    let focus_status = sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key),
        T,
        "pinned focus-app focuses foot-two",
    );
    assert_eq!(focus_status["wm_focus"], second_key);
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        &format!("\"address\":\"{second_addr}\""),
        "adapter foot-two focused after focus-app script",
    );
    let clients_reply = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["clients", "-j"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        clients_reply.success && clients_reply.stderr.is_empty(),
        "pinned hyprctl clients -j failed: stdout={:?} stderr={:?}",
        bounded(&clients_reply.stdout),
        bounded(&clients_reply.stderr)
    );
    let clients_value =
        pikes::core::control::parse_json(clients_reply.stdout.trim_end(), 64 * 1024)
            .expect("parse hyprctl clients JSON");
    let focus_entry = clients_value
        .as_array()
        .expect("clients array")
        .iter()
        .find(|entry| str_field(entry, "class") == "foot-two")
        .expect("foot-two client entry");
    assert_eq!(str_field(focus_entry, "address"), second_addr);
    assert_eq!(u64_field(focus_entry, "pid"), u64::from(foot_two.pid));
    assert_eq!(u64_field(focus_entry, "focusHistoryID"), 0);

    // 2. window-tile: omitted-window and explicit-address forms both tile.
    ctl_ok(&sess, &format!("omarchy-toggle-float {second_id}"));
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"floating\":true",
        "foot-two floating before tile script",
    );
    let tile_reply = run_ctx_tool(&ctx, &tile_script, &[], None, Some(HYPR_SIGNATURE));
    assert!(
        tile_reply.success,
        "pinned window-tile (omitted window) failed: stdout={:?} stderr={:?}",
        bounded(&tile_reply.stdout),
        bounded(&tile_reply.stderr)
    );
    sess.wait_status(tiled_two, T, "window-tile omitted restores tiled geometry");
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"floating\":false",
        "foot-two tiled after tile script",
    );
    ctl_ok(&sess, &format!("omarchy-toggle-float {second_id}"));
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"floating\":true",
        "foot-two floating before explicit tile script",
    );
    let tile_explicit_reply = run_ctx_tool(
        &ctx,
        &tile_script,
        &[&second_addr],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        tile_explicit_reply.success,
        "pinned window-tile (explicit address) failed: stdout={:?} stderr={:?}",
        bounded(&tile_explicit_reply.stdout),
        bounded(&tile_explicit_reply.stderr)
    );
    sess.wait_status(tiled_two, T, "window-tile explicit restores tiled geometry");
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"floating\":false",
        "foot-two tiled after explicit tile script",
    );

    // 3. window-tiled-fullscreen-toggle + worker SIGKILL recovery.
    let gap_index = (120 * 320 + 160) * 4;
    let pixel_at = |sess: &SessionProc, index: usize| -> Option<[u8; 4]> {
        sess.read_output().map(|(_, pixels)| {
            [
                pixels[index],
                pixels[index + 1],
                pixels[index + 2],
                pixels[index + 3],
            ]
        })
    };
    let tiled_pixel = pixel_at(&sess, gap_index).expect("tiled output pixel");
    let fullscreen_reply = run_ctx_tool(&ctx, &fullscreen_script, &[], None, Some(HYPR_SIGNATURE));
    assert!(
        fullscreen_reply.success,
        "pinned fullscreen toggle script failed: stdout={:?} stderr={:?}",
        bounded(&fullscreen_reply.stdout),
        bounded(&fullscreen_reply.stderr)
    );
    // The pinned script dispatches internal=0/client=2: the internal layout
    // mode stays tiled and only the client xdg fullscreen state changes.
    sess.wait_status(tiled_two, T, "script sets client fullscreen only");
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"fullscreen\":0,\"fullscreenClient\":2",
        "client fullscreen mode 2 after script",
    );
    let client_fs_state = sess.ctl("omarchy-state");
    assert!(client_fs_state.lines().any(|line| {
        line.starts_with(&format!("window_meta={second_key},")) && line.ends_with(",0,2")
    }));
    // Explicit internal + client fullscreen exercises layout/geometry/recovery.
    let full_internal_reply = run_ctx_tool(
        &ctx,
        &hyprctl,
        &[
            "dispatch",
            "hl.dsp.window.fullscreen_state({ internal = 2, client = 2 })",
        ],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        full_internal_reply.success
            && full_internal_reply.stderr.is_empty()
            && full_internal_reply.stdout.trim() == "ok",
        "hyprctl internal fullscreen dispatch failed: stdout={:?} stderr={:?}",
        bounded(&full_internal_reply.stdout),
        bounded(&full_internal_reply.stderr)
    );
    let fullscreen_status = sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|layout| layout_geom(&layout, &second_key) == Some((0, 0, 320, 240)))
        },
        T,
        "fullscreen toggle script covers output",
    );
    let full_geom = layout_geom(
        &parse_wm_layout(&fullscreen_status).expect("fullscreen layout"),
        &second_key,
    )
    .expect("fullscreen geometry");
    assert_eq!(full_geom, (0, 0, 320, 240));
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"fullscreen\":2,\"fullscreenClient\":2",
        "fullscreen mode 2 after script",
    );
    let fs_state = sess.ctl("omarchy-state");
    assert!(fs_state.lines().any(|line| {
        line.starts_with(&format!("window_meta={second_key},")) && line.ends_with(",2,2")
    }));
    wait_until(
        || pixel_at(&sess, gap_index).is_some_and(|pixel| pixel != tiled_pixel),
        T,
        "fullscreen output pixel changes",
    )
    .expect("fullscreen output pixel changes");
    let pre_kill = wait_quiet(&sess, "pre worker kill fullscreen");
    let pre_worker = sess.worker_pid();
    let pre_epoch = sess.epoch();
    let pre_kill_layout = parse_wm_layout(&pre_kill).expect("pre kill layout");
    assert_eq!(layout_geom(&pre_kill_layout, &second_key), Some(full_geom));
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
        },
        STEP_BOUND,
        "worker SIGKILL recovery with fullscreen window",
    );
    let rec_worker: u32 = recovered["worker_pid"]
        .parse()
        .expect("recovery worker pid");
    assert_ne!(rec_worker, pre_worker);
    assert_eq!(recovered["wm_layout"], pre_kill["wm_layout"]);
    assert_eq!(
        layout_geom(
            &parse_wm_layout(&recovered).expect("recovery layout"),
            &second_key
        ),
        Some(full_geom)
    );
    let fs_state_after = sess.ctl("omarchy-state");
    assert!(fs_state_after.lines().any(|line| {
        line.starts_with(&format!("window_meta={second_key},")) && line.ends_with(",2,2")
    }));
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"fullscreen\":2,\"fullscreenClient\":2",
        "fullscreen mode 2 after worker recovery",
    );
    shell.assert_alive("worker recovery with fullscreen window");
    let fullscreen_off_reply =
        run_ctx_tool(&ctx, &fullscreen_script, &[], None, Some(HYPR_SIGNATURE));
    assert!(
        fullscreen_off_reply.success,
        "pinned fullscreen toggle off script failed: stdout={:?} stderr={:?}",
        bounded(&fullscreen_off_reply.stdout),
        bounded(&fullscreen_off_reply.stderr)
    );
    sess.wait_status(
        tiled_two,
        T,
        "fullscreen toggle off restores tiled geometry",
    );
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"fullscreen\":0,\"fullscreenClient\":0",
        "fullscreen mode 0 after toggle off",
    );
    wait_until(
        || pixel_at(&sess, gap_index) == Some(tiled_pixel),
        T,
        "tiled output pixel restored",
    )
    .expect("tiled output pixel restored");

    // 4. fullscreen_state internal/client 1 maximizes to the work area via the shim.
    let max_reply = run_ctx_tool(
        &ctx,
        &hyprctl,
        &[
            "dispatch",
            "hl.dsp.window.fullscreen_state({ internal = 1, client = 1 })",
        ],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        max_reply.success && max_reply.stderr.is_empty(),
        "hyprctl maximized dispatch failed: stdout={:?} stderr={:?}",
        bounded(&max_reply.stdout),
        bounded(&max_reply.stderr)
    );
    assert_eq!(max_reply.stdout.trim(), "ok");
    let max_status = sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|layout| layout_geom(&layout, &second_key) == Some((10, 36, 300, 194)))
        },
        T,
        "maximized geometry fills work area",
    );
    let max_geom = layout_geom(
        &parse_wm_layout(&max_status).expect("maximized layout"),
        &second_key,
    )
    .expect("maximized geometry");
    assert_eq!(max_geom, (10, 36, 300, 194));
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"fullscreen\":1,\"fullscreenClient\":1",
        "maximized mode 1 after script",
    );
    assert!(sess.ctl("omarchy-state").lines().any(|line| {
        line.starts_with(&format!("window_meta={second_key},")) && line.ends_with(",1,1")
    }));
    let max_off_reply = run_ctx_tool(
        &ctx,
        &hyprctl,
        &[
            "dispatch",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 0 })",
        ],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        max_off_reply.success && max_off_reply.stderr.is_empty(),
        "hyprctl fullscreen none dispatch failed: stdout={:?} stderr={:?}",
        bounded(&max_off_reply.stdout),
        bounded(&max_off_reply.stderr)
    );
    assert_eq!(max_off_reply.stdout.trim(), "ok");
    sess.wait_status(tiled_two, T, "fullscreen none restores tiled geometry");
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"fullscreen\":0,\"fullscreenClient\":0",
        "fullscreen mode 0 after none dispatch",
    );

    // 5. window-width: real save writes state but notification is blocked;
    // real restore drives hyprctl resize and restores exact geometry.
    wait_until(
        || hypr_active_size_width(&hypr_adapter) == second_geom.2,
        T,
        "adapter active width baseline before width script",
    )
    .expect("adapter active width baseline");
    let width_before = second_geom.2;
    let width_state_file = ctx
        .home
        .join(".local/state/omarchy/windows/workspace-1-foot-two.width");
    let _ = fs::remove_file(&width_state_file);
    let width_save_reply = run_ctx_tool(&ctx, &width_script, &["save"], None, Some(HYPR_SIGNATURE));
    assert!(
        binary_in_path("notify-send").is_none(),
        "pinned lab image unexpectedly provides notify-send"
    );
    assert!(
        !width_save_reply.success,
        "window-width save must fail only at unavailable notification: stdout={:?} stderr={:?}",
        bounded(&width_save_reply.stdout),
        bounded(&width_save_reply.stderr)
    );
    let saved_width = fs::read_to_string(&width_state_file)
        .expect("window-width save writes width state before notification");
    assert_eq!(saved_width.trim(), width_before.to_string());
    let resize_reply = ctl_ok(&sess, &format!("omarchy-resize-window {second_id} -40 0"));
    assert_eq!(
        resize_reply.trim_end(),
        format!("ok wm-resize-window {second_id} -40 0")
    );
    wait_until(
        || hypr_active_size_width(&hypr_adapter) != width_before,
        T,
        "adapter active width changes before restore",
    )
    .expect("adapter active width changes before restore");
    let width_restore_reply = run_ctx_tool(
        &ctx,
        &width_script,
        &["restore"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        width_restore_reply.success,
        "pinned window-width restore failed: stdout={:?} stderr={:?}",
        bounded(&width_restore_reply.stdout),
        bounded(&width_restore_reply.stderr)
    );
    wait_until(
        || hypr_active_size_width(&hypr_adapter) == width_before,
        T,
        "window-width restore adapter width",
    )
    .expect("window-width restore adapter width");
    sess.wait_status(tiled_two, T, "window-width restore exact tiled geometry");
    lines_static.push(
        "scenario=window_width_notification result=BLOCKED reason=no session/user D-Bus and notify-send absent from pinned lab image; stock omarchy-hyprland-window-width save calls unguarded omarchy-notification-send (line 88) which fails with 'Failed to connect to user scope bus via local transport: No such file or directory' after writing the width state file; window-tile hint notification also unavailable; geometry dispatch restore separately proven in pinned_window_scripts claim=pikes_only"
            .to_string(),
    );
    assert!(
        lua.alive(),
        "Lua adapter exited during pinned window scripts"
    );
    assert!(
        hypr_adapter.alive(),
        "Hyprland adapter exited during pinned window scripts"
    );
    shell.assert_alive("pinned window scripts");
    lines.push(format!(
        "scenario=pinned_window_scripts result=PASS claim=pikes_only scripts=focus-app,window-tile,window-tiled-fullscreen-toggle,window-width shim=private_path_hyprctl focus_target=foot-two focusHistoryID=0 tile_no_window=true tile_explicit_address=true fullscreen_geometry={},{},{}x{} worker_kill_preserved=true worker_pid_changed=true maximized_geometry={},{},{}x{} width_saved={} width_restored={} width_save_ok=false width_restore_ok=true notification=BLOCKED focus_io={} tile_no_window_io={} tile_explicit_io={} fullscreen_on_io={} fullscreen_off_io={} maximized_dispatch_io={} none_dispatch_io={} width_save_io={} width_restore_io={} ms={}",
        full_geom.0,
        full_geom.1,
        full_geom.2,
        full_geom.3,
        max_geom.0,
        max_geom.1,
        max_geom.2,
        max_geom.3,
        width_before,
        width_before,
        script_io(&focus_reply),
        script_io(&tile_reply),
        script_io(&tile_explicit_reply),
        script_io(&fullscreen_reply),
        script_io(&fullscreen_off_reply),
        script_io(&max_reply),
        script_io(&max_off_reply),
        script_io(&width_save_reply),
        script_io(&width_restore_reply),
        t_scripts.elapsed().as_millis()
    ));
    foot_two.terminate();
    wait_until(
        || find_window(&sess, "foot-two").is_none(),
        T,
        "second script foot retired",
    )
    .expect("second script foot retired");
    wait_quiet(&sess, "after pinned window scripts");

    // --- D5c: real stock omarchy-clipboard-paste-text --universal (D195) ---
    let t_paste_script = Instant::now();
    let gtk_version = pkg_version("gtk+-3.0");
    let foot_version = foot_version();
    let paste_script = Path::new("/usr/share/omarchy/bin/omarchy-clipboard-paste-text");
    assert!(
        paste_script.is_file(),
        "pinned Omarchy clipboard paste script missing: {}",
        paste_script.display()
    );
    let gtk_bin = compile_fixture(
        &fixture_dir,
        "gtk_app.c",
        GTK_APP_SRC,
        "pikes-gtk-fixture",
        "gcc",
        Some("gtk+-3.0"),
        &[],
    );
    let mut stock_gtk = spawn_app(&sess, &gtk_bin, "stock-gtk", AppKind::Gtk);
    wait_log_line(&mut stock_gtk, "ready", APP_T);
    let gtk_window = wait_window(&sess, GTK_APP_ID, APP_T);
    let gtk_key = str_field(&gtk_window, "key").to_string();
    focus_app(&sess, GTK_APP_ID);
    wait_quiet(&sess, "stock GTK focus before script paste");
    wait_focus(&sess, &gtk_key, "stock GTK keyboard focus");
    let (gx, gy) = visible_window_origin(&sess, &gtk_key);
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-move {} {}", gx + 120, gy + 36),
    );
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    wait_quiet(&sess, "stock GTK entry click");
    wait_focus(&sess, &gtk_key, "stock GTK entry focused");
    let gtk_script_text = "script-gtk-text";
    let gtk_callbacks_before = lua_log_count(&lua_log, "event callback_dispatch");
    let gtk_ctrl_v_before = lua_log_count(&lua_log, "mods=4 keycode=47 state=up");
    let gtk_reply = run_ctx_tool(
        &ctx,
        paste_script,
        &["--universal", gtk_script_text],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        gtk_reply.success && gtk_reply.stdout.is_empty() && gtk_reply.stderr.is_empty(),
        "stock paste script GTK failed: stdout={:?} stderr={:?}",
        bounded(&gtk_reply.stdout),
        bounded(&gtk_reply.stderr)
    );
    wait_last_prefix(
        &mut stock_gtk,
        "entry=",
        &format!("entry={gtk_script_text}"),
        LOG_T,
        "stock paste script exact GTK entry text",
    );
    wait_log_contains(
        &lua_log,
        "mods=4 keycode=47 state=up",
        "stock paste script GTK Ctrl+V up",
    );
    wait_until(
        || lua_log_count(&lua_log, "event callback_dispatch") > gtk_callbacks_before,
        LOG_T,
        "stock paste script callback dispatch",
    )
    .expect("stock paste script callback dispatch");
    wait_until(
        || lua_log_count(&lua_log, "mods=4 keycode=47 state=up") > gtk_ctrl_v_before,
        LOG_T,
        "stock paste script key_state up",
    )
    .expect("stock paste script key_state up");
    let gtk_status = sess.wait_status(
        |s| {
            s.get("adapter_key_pending") == Some(&"0".to_string())
                && s.get("keys_down") == Some(&"0".to_string())
                && s.get("modifiers_active") == Some(&"0".to_string())
                && s.get("adapter_action_installed") == Some(&"1".to_string())
        },
        T,
        "stock paste script GTK state released",
    );
    assert_eq!(gtk_status["bindings_records"], "242");
    assert_eq!(gtk_status["bindings_aliases"], "95");

    // Locked refusal: the stock script still exits 0 (hyprctl error is
    // swallowed by `|| true`) but no action runs, no app log changes and no
    // key reaches the lock client.
    let gtk_log_before_lock = stock_gtk.log_text();
    let callbacks_before_lock = lua_log_count(&lua_log, "event callback_dispatch");
    let queued_before_lock = sess.status()["adapter_dispatch_queued"].clone();
    let mut lock_script =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture script");
    lock_script
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit script");
    lock_script.wait_locked(T).expect("locked script event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "locked for stock paste script",
    );
    let locked_reply = run_ctx_tool(
        &ctx,
        paste_script,
        &["--universal", "locked-script-text"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        locked_reply.success,
        "stock paste script must exit 0 when locked hyprctl is swallowed: stdout={:?} stderr={:?}",
        bounded(&locked_reply.stdout),
        bounded(&locked_reply.stderr)
    );
    thread::sleep(Duration::from_millis(80));
    assert_eq!(
        stock_gtk.log_text(),
        gtk_log_before_lock,
        "locked stock paste script changed GTK log"
    );
    assert_eq!(
        lua_log_count(&lua_log, "event callback_dispatch"),
        callbacks_before_lock,
        "locked stock paste script ran callback"
    );
    assert_eq!(
        sess.status()["adapter_dispatch_queued"],
        queued_before_lock,
        "locked stock paste script queued dispatch"
    );
    lock_script
        .pump(Duration::from_millis(40))
        .expect("pump lock script");
    assert!(
        lock_script.key_events().is_empty(),
        "locked stock paste script leaked keys: {:?}",
        lock_script.key_events()
    );
    lock_script.unlock_and_destroy().expect("unlock script");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after stock paste script",
    );
    wait_focus(&sess, &gtk_key, "stock GTK focus after unlock");
    wait_quiet(&sess, "post locked stock paste script");

    // Worker SIGKILL recovery preserves the installed action mapping and
    // adapter connection; the real script continues to work afterwards.
    let pre_paste_kill = wait_quiet(&sess, "pre worker kill stock paste");
    let pre_paste_epoch: u64 = pre_paste_kill["epoch"].parse().expect("epoch");
    let pre_paste_worker: u32 = pre_paste_kill["worker_pid"].parse().expect("worker pid");
    let pre_paste_connections = pre_paste_kill["active_connection_ids"].clone();
    let pre_paste_accepted = pre_paste_kill["accepted_connections"].clone();
    sess.kill_worker(Signal::KILL);
    let paste_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_paste_epoch)
        },
        STEP_BOUND,
        "worker recovered with stock paste action",
    );
    assert_ne!(
        paste_recovered["worker_pid"]
            .parse::<u32>()
            .expect("recovered worker pid"),
        pre_paste_worker
    );
    assert_eq!(paste_recovered["adapter_connected"], "1");
    assert_eq!(paste_recovered["adapter_action_installed"], "1");
    assert_eq!(paste_recovered["bindings_generation"], base_gen.to_string());
    assert_eq!(paste_recovered["bindings_records"], "242");
    assert_eq!(
        paste_recovered["active_connection_ids"],
        pre_paste_connections
    );
    assert_eq!(paste_recovered["accepted_connections"], pre_paste_accepted);

    // Real foot terminal receives the exact bytes via terminal tag
    // Ctrl+Shift+V triggered by the same stock script.
    focus_app(&sess, "foot");
    wait_quiet(&sess, "stock foot focus before script paste");
    wait_focus(&sess, &foot_key, "stock foot keyboard focus");
    let foot_script_text = "script-foot-text";
    let foot_paste_start = terminal_rx_bytes(&foot.proof).len();
    let foot_ctrl_shift_v_before = lua_log_count(&lua_log, "mods=5 keycode=47 state=up");
    let foot_reply = run_ctx_tool(
        &ctx,
        paste_script,
        &["--universal", foot_script_text],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        foot_reply.success && foot_reply.stdout.is_empty() && foot_reply.stderr.is_empty(),
        "stock paste script foot failed: stdout={:?} stderr={:?}",
        bounded(&foot_reply.stdout),
        bounded(&foot_reply.stderr)
    );
    wait_terminal_suffix(
        &mut foot,
        foot_paste_start,
        foot_script_text.as_bytes(),
        "stock paste script exact foot bytes",
    );
    wait_until(
        || lua_log_count(&lua_log, "mods=5 keycode=47 state=up") > foot_ctrl_shift_v_before,
        LOG_T,
        "stock paste script terminal key_state up",
    )
    .expect("stock paste script terminal key_state up");

    // The real pinned Hyprland IPC socket request `dispatch o.universal_paste`
    // also runs the installed action alias.
    let ipc_clip_text = "ipc-foot-text";
    let ipc_copy = run_ctx_tool(&ctx, &wl_copy, &[], Some(ipc_clip_text.as_bytes()), None);
    assert!(
        ipc_copy.success,
        "wl-copy before IPC dispatch failed: stdout={:?} stderr={:?}",
        ipc_copy.stdout, ipc_copy.stderr
    );
    let ipc_paste_start = terminal_rx_bytes(&foot.proof).len();
    let ipc_key_up_before = lua_log_count(&lua_log, "mods=5 keycode=47 state=up");
    assert_eq!(
        hypr_adapter.request("dispatch o.universal_paste"),
        "ok",
        "real Hyprland IPC dispatch o.universal_paste"
    );
    wait_terminal_suffix(
        &mut foot,
        ipc_paste_start,
        ipc_clip_text.as_bytes(),
        "IPC dispatch o.universal_paste exact foot bytes",
    );
    wait_until(
        || lua_log_count(&lua_log, "mods=5 keycode=47 state=up") > ipc_key_up_before,
        LOG_T,
        "IPC dispatch terminal key_state up",
    )
    .expect("IPC dispatch terminal key_state up");
    let paste_status = sess.wait_status(
        |s| {
            s.get("adapter_key_pending") == Some(&"0".to_string())
                && s.get("keys_down") == Some(&"0".to_string())
                && s.get("modifiers_active") == Some(&"0".to_string())
                && s.get("adapter_action_installed") == Some(&"1".to_string())
        },
        T,
        "stock paste final state released",
    );
    assert_eq!(paste_status["bindings_records"], "242");
    assert_eq!(paste_status["bindings_aliases"], "95");
    synth_key(&sess, KEY_Z);
    wait_terminal_suffix(
        &mut foot,
        ipc_paste_start,
        format!("{ipc_clip_text}z").as_bytes(),
        "post-paste physical key reaches foot",
    );
    stock_gtk.terminate();
    wait_until(
        || find_window(&sess, GTK_APP_ID).is_none(),
        T,
        "stock GTK retired after paste script",
    )
    .expect("stock GTK retired after paste script");
    wait_quiet(&sess, "after stock paste script");
    let paste_key_state_ops = lua_log_count(&lua_log, "event key_state ");
    lines.push(format!(
        "scenario=universal_paste_script result=PASS claim=pikes_only script=omarchy-clipboard-paste-text flags=--universal hyprctl=private_path shim_dispatch=o.universal_paste gtk=gtk3-{gtk_version} gtk_paste={gtk_script_text} foot=foot-{foot_version} foot_paste={foot_script_text} ipc_dispatch=ok ipc_paste={ipc_clip_text} lock_refused=true worker_kill_preserved=true key_state_ops={paste_key_state_ops} no_stuck_modifiers=true post_paste_key=ok ms={}",
        t_paste_script.elapsed().as_millis()
    ));

    // --- D5d: stock minimize-to-dock and dock restore (D197) ---
    let t_minimize = Instant::now();
    let minimize_script = scripts_dir.join("omarchy-hyprland-window-minimize");
    let dock_script = scripts_dir.join("omarchy-dock");
    for script in [&minimize_script, &dock_script] {
        assert!(
            script.is_file(),
            "pinned Omarchy minimize/dock script missing: {}",
            script.display()
        );
    }
    let minimize_home = ctx.dir.join("minimize-home");
    write_minimize_shell_fixture(&minimize_home);
    for sub in [".cache", ".local/share", ".local/state"] {
        fs::create_dir_all(minimize_home.join(sub)).expect("create minimize home subdir");
    }
    let visibility = run_script_tool(
        &ctx,
        &minimize_home,
        &dock_script,
        &["visibility"],
        HYPR_SIGNATURE,
    );
    assert!(
        visibility.success && visibility.stderr.is_empty(),
        "pinned omarchy-dock visibility failed: stdout={:?} stderr={:?}",
        bounded(&visibility.stdout),
        bounded(&visibility.stderr)
    );
    assert_eq!(visibility.stdout.trim(), "always");
    focus_app(&sess, "foot");
    wait_quiet(&sess, "foot focus before minimize");
    wait_focus(&sess, &foot_key, "foot keyboard focus before minimize");
    let pre_min = wait_quiet(&sess, "pre minimize stable status");
    let min_special_count = (pre_min
        .get("wm_special_count")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0)
        + 1)
    .to_string();
    let pre_min_layout = parse_wm_layout(&pre_min).expect("pre minimize layout");
    let foot_geom = layout_geom(&pre_min_layout, &foot_key).expect("foot pre-minimize geometry");
    let (_, baseline_pixels) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "minimize baseline pixels");
    let interior_eq = |pixels: &[u8], base: &[u8]| -> bool {
        let x0 = foot_geom.0 as usize;
        let x1 = x0 + foot_geom.2 as usize;
        let y0 = foot_geom.1 as usize + 16;
        let y1 = foot_geom.1 as usize + foot_geom.3 as usize;
        for y in y0..y1 {
            let start = (y * OUTPUT_WIDTH as usize + x0) * 4;
            let end = (y * OUTPUT_WIDTH as usize + x1) * 4;
            if pixels.get(start..end) != base.get(start..end) {
                return false;
            }
        }
        true
    };
    let center = |pixels: &[u8]| -> [u8; 4] {
        let x = foot_geom.0 as usize + foot_geom.2 as usize / 2;
        let y = foot_geom.1 as usize + foot_geom.3 as usize / 2;
        let i = (y * OUTPUT_WIDTH as usize + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    let foot_addr = format!("0x{foot_id:x}");
    let hypr_clients = || -> Vec<JsonValue> {
        let reply = run_ctx_tool(
            &ctx,
            &hyprctl,
            &["clients", "-j"],
            None,
            Some(HYPR_SIGNATURE),
        );
        assert!(
            reply.success && reply.stderr.is_empty(),
            "hyprctl clients -j failed: stdout={:?} stderr={:?}",
            bounded(&reply.stdout),
            bounded(&reply.stderr)
        );
        pikes::core::control::parse_json(reply.stdout.trim_end(), 64 * 1024)
            .expect("parse hyprctl clients JSON")
            .as_array()
            .expect("hyprctl clients array")
            .to_vec()
    };
    let client_entry = |clients: &[JsonValue], address: &str| -> JsonValue {
        clients
            .iter()
            .find(|entry| str_field(entry, "address") == address)
            .cloned()
            .unwrap_or_else(|| panic!("clients missing {address}"))
    };
    let client_tags = |entry: &JsonValue| -> Vec<String> {
        array_field(entry, "tags")
            .iter()
            .filter_map(|tag| tag.as_str().map(str::to_string))
            .collect()
    };
    let minimize_tags = |state: &str| -> Vec<String> {
        state_window_tags(state, &foot_key)
            .into_iter()
            .filter(|tag| tag.starts_with("omarchy-minimized-from-"))
            .collect()
    };

    // Real pinned script: tags window, moves to special:minimized without
    // following, and returns focus to the original workspace via eval.
    let minimize_reply =
        run_script_tool(&ctx, &minimize_home, &minimize_script, &[], HYPR_SIGNATURE);
    assert!(
        minimize_reply.success,
        "pinned minimize script failed: stdout={:?} stderr={:?}",
        bounded(&minimize_reply.stdout),
        bounded(&minimize_reply.stderr)
    );
    assert!(
        minimize_reply.stderr.is_empty(),
        "pinned minimize script stderr: {:?}",
        bounded(&minimize_reply.stderr)
    );
    wait_quiet(&sess, "after real minimize script");
    let min_status = sess.wait_status(
        |s| {
            s.get("workspace").is_some_and(|v| v == "1")
                && s.get("wm_special_active").is_some_and(|v| v == "-")
                && s.get("wm_special_count") == Some(&min_special_count)
        },
        T,
        "minimized window hidden on special:minimized",
    );
    let min_state = sess.ctl("omarchy-state");
    assert_eq!(
        minimize_tags(&min_state),
        vec!["omarchy-minimized-from-1".to_string()],
        "minimize authority tag"
    );
    assert!(
        !min_state
            .lines()
            .any(|line| line == format!("focus_key={foot_key}")),
        "minimized hidden window must not retain focus"
    );
    let min_layout = parse_wm_layout(&min_status).expect("minimized wm_layout");
    assert!(
        layout_geom(&min_layout, &foot_key).is_none(),
        "minimized window must be hidden from visible layout"
    );
    assert_ne!(min_status.get("wm_focus"), Some(&foot_key));
    let min_clients = hypr_clients();
    let min_entry = client_entry(&min_clients, &foot_addr);
    assert_eq!(u64_field(&min_entry, "pid"), u64::from(foot.pid));
    let min_ws = min_entry.field("workspace").expect("client workspace");
    assert_eq!(str_field(min_ws, "name"), "special:minimized");
    assert!(client_tags(&min_entry).contains(&"omarchy-minimized-from-1".to_string()));
    assert_eq!(
        min_entry.field("pinned").and_then(JsonValue::as_bool),
        Some(false)
    );
    assert_eq!(
        min_entry.field("mapped").and_then(JsonValue::as_bool),
        Some(true)
    );
    let (_, hidden_pixels) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "minimized hidden pixels");
    assert_ne!(
        center(&hidden_pixels),
        center(&baseline_pixels),
        "minimized window changes its output pixel"
    );

    // Worker SIGKILL recovery preserves tags, special membership and frame.
    let pre_min_kill = wait_quiet(&sess, "pre worker kill minimized");
    let pre_min_worker = sess.worker_pid();
    let pre_min_epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let min_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_min_epoch)
        },
        STEP_BOUND,
        "worker SIGKILL recovery while minimized",
    );
    let rec_min_worker: u32 = min_recovered["worker_pid"]
        .parse()
        .expect("recovered minimized worker pid");
    assert_ne!(rec_min_worker, pre_min_worker);
    assert_eq!(min_recovered["wm_layout"], pre_min_kill["wm_layout"]);
    assert_eq!(min_recovered["workspace"], "1");
    assert_eq!(min_recovered["wm_special_active"], "-");
    assert_eq!(min_recovered["wm_special_count"], min_special_count);
    let rec_min_state = sess.ctl("omarchy-state");
    assert_eq!(
        minimize_tags(&rec_min_state),
        vec!["omarchy-minimized-from-1".to_string()]
    );
    let rec_min_epoch: u64 = min_recovered["epoch"].parse().expect("recovered epoch");
    let (_, recovered_hidden_pixels) = wait_stable_pixels(
        &sess,
        rec_min_epoch,
        STEP_BOUND,
        |pixels| pixels == hidden_pixels.as_slice(),
        "worker recovery preserves minimized frame",
    );
    assert_eq!(recovered_hidden_pixels, hidden_pixels);
    let rec_clients = hypr_clients();
    let rec_entry = client_entry(&rec_clients, &foot_addr);
    assert_eq!(
        str_field(rec_entry.field("workspace").expect("workspace"), "name"),
        "special:minimized"
    );
    shell.assert_alive("minimize worker recovery");

    // Real pinned dock restore: visibility off calls restore_minimized with the
    // real hyprctl dispatch; shell.json private fixture background=none avoids
    // the external hyprctl restart/glass side effect.
    let restore_reply = run_script_tool(
        &ctx,
        &minimize_home,
        &dock_script,
        &["visibility", "off"],
        HYPR_SIGNATURE,
    );
    assert!(
        restore_reply.success,
        "pinned omarchy-dock visibility off failed: stdout={:?} stderr={:?}",
        bounded(&restore_reply.stdout),
        bounded(&restore_reply.stderr)
    );
    assert!(
        restore_reply.stdout.contains("Dock visibility set to off"),
        "dock visibility output: {:?}",
        bounded(&restore_reply.stdout)
    );
    wait_quiet(&sess, "after real dock restore");
    let restored_status = sess.wait_status(
        |s| {
            s.get("workspace").is_some_and(|v| v == "1")
                && parse_wm_layout(s)
                    .is_ok_and(|layout| layout_geom(&layout, &foot_key) == Some(foot_geom))
        },
        T,
        "dock restore returns exact geometry",
    );
    assert_eq!(restored_status["wm_focus"], pre_min["wm_focus"]);
    wait_focus(&sess, &foot_key, "foot focus after dock restore");
    let restored_state = sess.ctl("omarchy-state");
    assert_eq!(
        minimize_tags(&restored_state),
        vec!["omarchy-minimized-from-1".to_string()],
        "stock restore retains authority tag"
    );
    let restored_clients = hypr_clients();
    let restored_entry = client_entry(&restored_clients, &foot_addr);
    assert_eq!(
        str_field(
            restored_entry.field("workspace").expect("workspace"),
            "name"
        ),
        "1"
    );
    let (_, restored_pixels) = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |pixels| center(pixels) == center(&baseline_pixels),
        "dock restore baseline pixel",
    );
    assert_eq!(center(&restored_pixels), center(&baseline_pixels));
    assert!(
        interior_eq(&restored_pixels, &baseline_pixels),
        "restored window interior pixels must match pre-minimize baseline"
    );

    // Multiple windows: minimize the focused second window, keep the first
    // visible/focused, then restore both tiled columns exactly.
    write_minimize_shell_fixture(&minimize_home);
    let mut min_foot_two =
        spawn_terminal_keys_app(&sess, &terminal_bin, "min-foot-two", Some("min-foot-two"));
    wait_terminal_ready(&mut min_foot_two, APP_T);
    wait_until(
        || find_window(&sess, "min-foot-two").is_some(),
        APP_T,
        "second minimize foot mapped",
    )
    .expect("second minimize foot mapped");
    let second = wait_window(&sess, "min-foot-two", APP_T);
    let second_key = str_field(&second, "key").to_string();
    let second_id = u64_field(&second, "window_id");
    let second_addr = format!("0x{second_id:x}");
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&second_key),
        APP_T,
        "second minimize foot focused",
    );
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        &format!("\"address\":\"{second_addr}\""),
        "adapter sees second minimize foot focused",
    );
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/clients",
        &format!("\"address\":\"{second_addr}\""),
        "adapter sees second minimize foot client",
    );
    wait_quiet(&sess, "two windows before multi minimize");
    let two_status = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|layout| {
                layout.iter().filter(|entry| entry.visible).count() == 2
                    && layout_geom(&layout, &foot_key).is_some()
                    && layout_geom(&layout, &second_key).is_some()
            })
        },
        T,
        "two tiled windows before multi minimize",
    );
    let two_layout = parse_wm_layout(&two_status).expect("two-window layout");
    let foot_two_geom = layout_geom(&two_layout, &foot_key).expect("foot geom in two");
    let second_geom = layout_geom(&two_layout, &second_key).expect("second geom in two");
    let multi_min = run_script_tool(&ctx, &minimize_home, &minimize_script, &[], HYPR_SIGNATURE);
    assert!(
        multi_min.success && multi_min.stderr.is_empty(),
        "multi-window minimize script failed: stdout={:?} stderr={:?}",
        bounded(&multi_min.stdout),
        bounded(&multi_min.stderr)
    );
    wait_quiet(&sess, "after multi-window minimize");
    let multi_min_status = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|layout| {
                layout.iter().filter(|entry| entry.visible).count() == 1
                    && layout_geom(&layout, &second_key).is_none()
                    && layout_geom(&layout, &foot_key).is_some()
            })
        },
        T,
        "second window hidden while first remains visible",
    );
    assert_eq!(multi_min_status["wm_focus"], foot_key);
    let multi_min_state = sess.ctl("omarchy-state");
    assert_eq!(
        minimize_tags(&multi_min_state),
        vec!["omarchy-minimized-from-1".to_string()]
    );
    assert!(state_window_tags(&multi_min_state, &second_key)
        .contains(&"omarchy-minimized-from-1".to_string()));
    let multi_clients = hypr_clients();
    let second_entry = client_entry(&multi_clients, &second_addr);
    assert_eq!(
        str_field(
            second_entry.field("workspace").expect("second workspace"),
            "name"
        ),
        "special:minimized"
    );
    let multi_restore = run_script_tool(
        &ctx,
        &minimize_home,
        &dock_script,
        &["visibility", "off"],
        HYPR_SIGNATURE,
    );
    assert!(
        multi_restore.success,
        "multi-window dock restore failed: stdout={:?} stderr={:?}",
        bounded(&multi_restore.stdout),
        bounded(&multi_restore.stderr)
    );
    wait_quiet(&sess, "after multi-window restore");
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|layout| {
                layout.iter().filter(|entry| entry.visible).count() == 2
                    && layout_geom(&layout, &foot_key) == Some(foot_two_geom)
                    && layout_geom(&layout, &second_key) == Some(second_geom)
            })
        },
        T,
        "multi-window restore exact tiled geometry",
    );
    let multi_restored_clients = hypr_clients();
    let second_restored = client_entry(&multi_restored_clients, &second_addr);
    assert_eq!(
        str_field(
            second_restored.field("workspace").expect("workspace"),
            "name"
        ),
        "1"
    );
    min_foot_two.terminate();
    wait_until(
        || find_window(&sess, "min-foot-two").is_none(),
        T,
        "second minimize foot retired",
    )
    .expect("second minimize foot retired");
    wait_quiet(&sess, "after multi-window cleanup");
    write_minimize_shell_fixture(&minimize_home);

    // Second minimize updates/removes the old workspace tag: move the single
    // foot window to workspace 2, run the real script with explicit address,
    // then restore through the real dock path and verify return to workspace 2.
    let handle_old = format!("omarchy-tag-window {foot_id} -omarchy-minimized-from-1");
    ctl_ok(&sess, &handle_old);
    wait_until(
        || minimize_tags(&sess.ctl("omarchy-state")).is_empty(),
        T,
        "old minimize tag cleared before second minimize",
    )
    .expect("old minimize tag cleared");
    let move_two = run_ctx_tool(
        &ctx,
        &hyprctl,
        &[
            "dispatch",
            &format!(
                "hl.dsp.window.move({{ workspace = \"2\", follow = false, window = \"address:{foot_addr}\" }})"
            ),
        ],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        move_two.success && move_two.stderr.is_empty(),
        "move foot to workspace 2 failed: stdout={:?} stderr={:?}",
        bounded(&move_two.stdout),
        bounded(&move_two.stderr)
    );
    wait_quiet(&sess, "foot on workspace 2 before second minimize");
    let second_min = run_script_tool(
        &ctx,
        &minimize_home,
        &minimize_script,
        &[&foot_addr],
        HYPR_SIGNATURE,
    );
    assert!(
        second_min.success && second_min.stderr.is_empty(),
        "second minimize script failed: stdout={:?} stderr={:?}",
        bounded(&second_min.stdout),
        bounded(&second_min.stderr)
    );
    wait_quiet(&sess, "after second minimize");
    let second_min_status = sess.wait_status(
        |s| {
            s.get("workspace").is_some_and(|v| v == "2")
                && s.get("wm_special_active").is_some_and(|v| v == "-")
                && parse_wm_layout(s).is_ok_and(|layout| layout_geom(&layout, &foot_key).is_none())
        },
        T,
        "second minimize on workspace 2",
    );
    assert_eq!(second_min_status["workspace"], "2");
    let second_min_state = sess.ctl("omarchy-state");
    assert_eq!(
        minimize_tags(&second_min_state),
        vec!["omarchy-minimized-from-2".to_string()],
        "second minimize replaces old workspace tag"
    );
    let second_min_restore = run_script_tool(
        &ctx,
        &minimize_home,
        &dock_script,
        &["visibility", "off"],
        HYPR_SIGNATURE,
    );
    assert!(
        second_min_restore.success,
        "second dock restore failed: stdout={:?} stderr={:?}",
        bounded(&second_min_restore.stdout),
        bounded(&second_min_restore.stderr)
    );
    wait_quiet(&sess, "after second minimize restore");
    sess.wait_status(
        |s| {
            s.get("workspace").is_some_and(|v| v == "2")
                && parse_wm_layout(s)
                    .is_ok_and(|layout| layout_geom(&layout, &foot_key) == Some(foot_geom))
        },
        T,
        "second restore returns to workspace 2 with exact geometry",
    );
    let second_restored_clients = hypr_clients();
    let second_restored_entry = client_entry(&second_restored_clients, &foot_addr);
    assert_eq!(
        str_field(
            second_restored_entry.field("workspace").expect("workspace"),
            "name"
        ),
        "2"
    );
    assert_eq!(
        minimize_tags(&sess.ctl("omarchy-state")),
        vec!["omarchy-minimized-from-2".to_string()]
    );
    for dispatch in [
        "hl.dsp.focus({ workspace = \"1\" })".to_string(),
        format!(
            "hl.dsp.window.move({{ workspace = \"1\", follow = false, window = \"address:{foot_addr}\" }})"
        ),
    ] {
        let reply = run_ctx_tool(
            &ctx,
            &hyprctl,
            &["dispatch", dispatch.as_str()],
            None,
            Some(HYPR_SIGNATURE),
        );
        assert!(
            reply.success && reply.stderr.is_empty(),
            "cleanup dispatch {dispatch} failed: {:?}",
            bounded(&reply.stderr)
        );
    }
    wait_quiet(
        &sess,
        "foot restored to workspace 1 after second minimize test",
    );
    wait_focus(&sess, &foot_key, "foot focus after second minimize test");
    ctl_ok(
        &sess,
        &format!("omarchy-tag-window {foot_id} -omarchy-minimized-from-2"),
    );
    write_minimize_shell_fixture(&minimize_home);

    // Unsupported/malformed tag/move/eval are rejected with bounded errors and
    // no authority mutation.
    wait_quiet(&sess, "before malformed minimize dispatch");
    let malformed_baseline = sess.ctl("omarchy-state");
    let malformed_layout = sess.status()["wm_layout"].clone();
    for dispatch in [
        format!("hl.dsp.window.tag({{ tag = \"+bad name\", window = \"address:{foot_addr}\" }})"),
        format!("hl.dsp.window.tag({{ tag = \"omarchy-minimized-from-1\", window = \"address:{foot_addr}\" }})"),
        format!("hl.dsp.window.move({{ workspace = \"0\", follow = false, window = \"address:{foot_addr}\" }})"),
        format!("hl.dsp.window.move({{ workspace = \"special:minimized\", follow = \"false\", window = \"address:{foot_addr}\" }})"),
    ] {
        let reply = run_ctx_tool(&ctx, &hyprctl, &["dispatch", &dispatch], None, Some(HYPR_SIGNATURE));
        assert!(!reply.success, "malformed dispatch {dispatch} succeeded");
        assert!(reply.stdout.is_empty());
        assert!(
            reply.stderr.starts_with("pikes-compat-hypr: ")
                && reply.stderr.len() <= 300
                && reply.stderr.ends_with('\n'),
            "malformed dispatch stderr not bounded: {:?}",
            bounded(&reply.stderr)
        );
    }
    for eval_bad in [
        "hl.config({})".to_string(),
        "\n  local focus = hl.dsp.focus({ workspace = \"1\" })\n  return hl.dispatch(focus)\n"
            .to_string(),
        "hl.dsp.focus({ workspace = \"1\" }) os.execute('true')".to_string(),
    ] {
        let reply = run_ctx_tool(
            &ctx,
            &hyprctl,
            &["eval", &eval_bad],
            None,
            Some(HYPR_SIGNATURE),
        );
        assert!(!reply.success, "malformed eval {eval_bad:?} succeeded");
        assert!(reply.stdout.is_empty());
        assert!(
            reply.stderr.starts_with("pikes-compat-hypr: ") && reply.stderr.len() <= 300,
            "malformed eval stderr not bounded: {:?}",
            bounded(&reply.stderr)
        );
    }
    assert_eq!(sess.ctl("omarchy-state"), malformed_baseline);
    assert_eq!(sess.status()["wm_layout"], malformed_layout);

    // Lock refusal for real minimize script, tag/move dispatch and eval.
    let lock_baseline = sess.ctl("omarchy-state");
    let lock_layout = sess.status()["wm_layout"].clone();
    let lock_tags = state_window_tags(&lock_baseline, &foot_key);
    let lock_special_count = sess.status()["wm_special_count"].clone();
    let mut min_lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture minimize");
    min_lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit minimize");
    min_lock.wait_locked(T).expect("locked minimize event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "locked for minimize script",
    );
    let locked_min = run_script_tool(
        &ctx,
        &minimize_home,
        &minimize_script,
        &[&foot_addr],
        HYPR_SIGNATURE,
    );
    assert!(
        !locked_min.success,
        "locked minimize script must fail closed: stdout={:?} stderr={:?}",
        bounded(&locked_min.stdout),
        bounded(&locked_min.stderr)
    );
    for args in [
        vec![
            "dispatch".to_string(),
            format!("hl.dsp.window.tag({{ tag = \"+omarchy-minimized-from-9\", window = \"address:{foot_addr}\" }})"),
        ],
        vec![
            "dispatch".to_string(),
            format!("hl.dsp.window.move({{ workspace = \"special:minimized\", follow = false, window = \"address:{foot_addr}\" }})"),
        ],
        vec!["eval".to_string(), eval_focus_template("1")],
    ] {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let reply = run_ctx_tool(&ctx, &hyprctl, &refs, None, Some(HYPR_SIGNATURE));
        assert!(!reply.success, "locked {refs:?} must fail closed");
        assert!(reply.stdout.is_empty());
        assert!(
            reply.stderr.contains("err locked")
                && reply.stderr.len() <= 300
                && reply.stderr.starts_with("pikes-compat-hypr: "),
            "locked stderr: {:?}",
            bounded(&reply.stderr)
        );
    }
    thread::sleep(Duration::from_millis(80));
    let locked_state = sess.ctl("omarchy-state");
    assert_eq!(state_window_tags(&locked_state, &foot_key), lock_tags);
    assert!(minimize_tags(&locked_state).is_empty());
    let locked_status = sess.status();
    assert_eq!(locked_status["workspace"], "1");
    assert_eq!(locked_status["wm_special_active"], "-");
    assert_eq!(locked_status["wm_special_count"], lock_special_count);
    assert!(locked_state
        .lines()
        .any(|line| line.starts_with(&format!("window={foot_key},1,"))));
    min_lock.unlock_and_destroy().expect("unlock minimize");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after minimize lock test",
    );
    wait_focus(&sess, &foot_key, "foot focus after minimize lock test");
    wait_quiet(&sess, "after minimize lock test");
    assert_eq!(sess.status()["wm_layout"], lock_layout);
    assert_eq!(
        state_window_tags(&sess.ctl("omarchy-state"), &foot_key),
        lock_tags
    );
    shell.assert_alive("minimize/dock restore");
    lines.push(format!(
        "scenario=minimize_dock_restore result=PASS claim=pikes_only scripts=omarchy-hyprland-window-minimize,omarchy-dock shim=private_path_hyprctl tag=omarchy-minimized-from-1 special=special:minimized geometry={},{},{}x{} hidden_pixel_changed=true restored_pixels_exact=true eval_template_focus=true worker_kill_preserved=true worker_pid_changed=true multi_window_restore_exact=true old_tag_replaced=omarchy-minimized-from-2 locked_refused=true malformed_bounded=true ms={}",
        foot_geom.0,
        foot_geom.1,
        foot_geom.2,
        foot_geom.3,
        t_minimize.elapsed().as_millis()
    ));
    lines.push(
        "scenario=dock_glass_sync result=SKIP reason=private shell.json fixture uses dock.background=none so stock omarchy-dock sync_glass does not invoke omarchy-restart-hyprctl or the shell glass/restart path; only minimize/restore dispatch and visibility commit are claimed claim=pikes_only"
            .to_string(),
    );

    // --- D5e: stock pop-out window workflow (D199) ---
    let t_pop = Instant::now();
    let pop_script = scripts_dir.join("omarchy-hyprland-window-pop");
    assert!(
        pop_script.is_file(),
        "pinned Omarchy window-pop script missing: {}",
        pop_script.display()
    );
    focus_app(&sess, "foot");
    wait_quiet(&sess, "foot focus before window-pop");
    wait_focus(&sess, &foot_key, "foot keyboard focus before window-pop");
    let pop_pre_status = wait_quiet(&sess, "pre window-pop baseline");
    let pop_pre_layout = parse_wm_layout(&pop_pre_status).expect("pre-pop layout");
    let pop_pre_geom = layout_geom(&pop_pre_layout, &foot_key).expect("pre-pop foot geometry");
    let pop_base_tags = state_window_tags(&sess.ctl("omarchy-state"), &foot_key);
    let (_, pop_base_pixels) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "window-pop baseline pixels");
    let pop_pixel_at = |pixels: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * OUTPUT_WIDTH as usize + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    let pop_pin_state = |pinned: bool, pop_tagged: bool| -> bool {
        let state = sess.ctl("omarchy-state");
        let meta = state_window_meta(&state, &foot_key);
        let current_tags = state_window_tags(&state, &foot_key);
        let mut expected_tags = pop_base_tags.clone();
        if pop_tagged {
            expected_tags.push("pop".to_string());
        }
        state_window_pin(&state, &foot_key) == Some(pinned)
            && meta.get(1).map(String::as_str) == Some(if pinned { "1" } else { "0" })
            && meta.get(2).map(String::as_str) == Some("0")
            && current_tags == expected_tags
    };

    // Real pinned script default path: float, clamped absolute size, center,
    // pin, z-order top and +pop tag through one hyprctl --batch call.
    let pop_reply = run_script_tool(&ctx, &minimize_home, &pop_script, &[], HYPR_SIGNATURE);
    assert!(
        pop_reply.success,
        "pinned window-pop default script failed: stdout={:?} stderr={:?}",
        bounded(&pop_reply.stdout),
        bounded(&pop_reply.stderr)
    );
    assert!(
        pop_reply.stderr.is_empty(),
        "pinned window-pop default stderr: {:?}",
        bounded(&pop_reply.stderr)
    );
    let pop_status = sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|layout| layout_geom(&layout, &foot_key) == Some((0, 26, 320, 214)))
        },
        T,
        "window-pop default clamped centered geometry",
    );
    assert_eq!(
        layout_geom(
            &parse_wm_layout(&pop_status).expect("pop layout"),
            &foot_key
        ),
        Some((0, 26, 320, 214))
    );
    wait_until(
        || pop_pin_state(true, true),
        T,
        "window-pop pinned floating pop tag state",
    )
    .expect("window-pop pinned floating pop tag state");
    let pop_active = wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"pinned\":true",
        "activewindow pinned true after pop",
    );
    assert!(pop_active.contains("\"floating\":true"));
    assert!(pop_active.contains("\"pop\""));
    assert!(pop_active.contains("\"at\":[0,26]"));
    assert!(pop_active.contains("\"size\":[320,214]"));
    let (_, pop_pixels) = wait_stable_pixels(
        &sess,
        1,
        STEP_BOUND,
        |_| true,
        "window-pop expanded frame pixels",
    );
    // Sample a stable interior pixel well away from the terminal cursor cell
    // (cursor blink/focus state is not a window-visibility oracle).
    let pop_interior_pixel = pop_pixel_at(&pop_pixels, 100, 100);

    // Pinned window remains visible over another workspace and its pixels stay.
    let pop_ws2 = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["dispatch", "hl.dsp.focus({ workspace = \"2\" })"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        pop_ws2.success && pop_ws2.stderr.is_empty(),
        "workspace 2 dispatch failed: stdout={:?} stderr={:?}",
        bounded(&pop_ws2.stdout),
        bounded(&pop_ws2.stderr)
    );
    sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "workspace 2 with pinned window",
    );
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout.iter().any(|entry| {
                    entry.key() == foot_key
                        && entry.workspace == 1
                        && entry.visible
                        && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (0, 26, 320, 214)
                })
            }) && sess
                .read_output()
                .is_some_and(|(_, pixels)| pop_pixel_at(&pixels, 100, 100) == pop_interior_pixel)
        },
        T,
        "pinned window visible with exact pixels on workspace 2",
    )
    .unwrap_or_else(|e| {
        let status = sess.status();
        let layout = parse_wm_layout(&status).ok();
        let pixel = sess.read_output().map(|(_, pixels)| pop_pixel_at(&pixels, 100, 100));
        panic!(
            "{e}; foot_key={foot_key} workspace={:?} layout={layout:?} pixel={pixel:?} pop_interior_pixel={pop_interior_pixel:?}",
            status.get("workspace")
        )
    });
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/clients",
        "\"pinned\":true",
        "clients pinned true across workspace",
    );
    let pop_ws1 = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["dispatch", "hl.dsp.focus({ workspace = \"1\" })"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        pop_ws1.success && pop_ws1.stderr.is_empty(),
        "workspace 1 dispatch failed: stdout={:?} stderr={:?}",
        bounded(&pop_ws1.stdout),
        bounded(&pop_ws1.stderr)
    );
    sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "workspace 1 restored after pinned visibility",
    );
    wait_focus(
        &sess,
        &foot_key,
        "foot focus restored after pinned visibility",
    );

    // Worker SIGKILL recovery preserves pin, geometry, tag, visibility and frame.
    let pre_pop_kill = wait_quiet(&sess, "pre worker kill pinned window");
    let pre_pop_kill_layout = parse_wm_layout(&pre_pop_kill).expect("pre-kill pinned layout");
    let pre_pop_epoch = sess.epoch();
    let pre_pop_worker = sess.worker_pid();
    let (_, pre_pop_kill_pixels) = wait_stable_pixels(
        &sess,
        pre_pop_epoch,
        STEP_BOUND,
        |_| true,
        "pre-kill pinned frame",
    );
    sess.kill_worker(Signal::KILL);
    let pop_recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_pop_epoch)
        },
        STEP_BOUND,
        "worker recovery with pinned window",
    );
    let pop_recovered_worker: u32 = pop_recovered["worker_pid"]
        .parse()
        .expect("recovered pinned worker pid");
    assert_ne!(pop_recovered_worker, pre_pop_worker);
    assert_eq!(
        parse_wm_layout(&pop_recovered).expect("recovered pinned layout"),
        pre_pop_kill_layout
    );
    wait_until(
        || pop_pin_state(true, true),
        T,
        "window-pop state preserved across worker kill",
    )
    .expect("window-pop state preserved across worker kill");
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"pinned\":true",
        "activewindow pinned after worker recovery",
    );
    let (_, recovered_pop_pixels) = wait_stable_pixels(
        &sess,
        sess.epoch(),
        STEP_BOUND,
        |pixels| pixels == pre_pop_kill_pixels,
        "recovered pinned frame exact",
    );
    assert_eq!(recovered_pop_pixels, pre_pop_kill_pixels);

    // Real script pinned path: unpin, tile, remove tag and restore exact state.
    let unpop_reply = run_script_tool(&ctx, &minimize_home, &pop_script, &[], HYPR_SIGNATURE);
    assert!(
        unpop_reply.success,
        "pinned window-pop unpop script failed: stdout={:?} stderr={:?}",
        bounded(&unpop_reply.stdout),
        bounded(&unpop_reply.stderr)
    );
    assert!(unpop_reply.stderr.is_empty());
    sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|layout| layout_geom(&layout, &foot_key) == Some(pop_pre_geom))
        },
        T,
        "window-pop unpop restores tiled geometry",
    );
    wait_until(
        || pop_pin_state(false, false),
        T,
        "window-pop unpinned state restored",
    )
    .expect("window-pop unpinned state restored");
    let unpop_active = wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"pinned\":false",
        "activewindow pinned false after unpop",
    );
    assert!(!unpop_active.contains("\"pinned\":true"));
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixels == pop_base_pixels)
        },
        T,
        "window-pop unpop restores baseline pixels exactly",
    )
    .expect("window-pop unpop restores baseline pixels exactly");

    // Real script with explicit width/height/x/y: absolute clamped size and move
    // in canonical content coordinates, with the pinned 2px border drawn outside.
    let explicit_reply = run_script_tool(
        &ctx,
        &minimize_home,
        &pop_script,
        &["200", "120", "40", "60"],
        HYPR_SIGNATURE,
    );
    assert!(
        explicit_reply.success,
        "explicit window-pop script failed: stdout={:?} stderr={:?}",
        bounded(&explicit_reply.stdout),
        bounded(&explicit_reply.stderr)
    );
    assert!(explicit_reply.stderr.is_empty());
    let explicit_geom = (40, 60, 200, 120);
    let explicit_status = sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|layout| layout_geom(&layout, &foot_key) == Some(explicit_geom))
        },
        T,
        "window-pop explicit geometry",
    );
    assert_eq!(
        layout_geom(
            &parse_wm_layout(&explicit_status).expect("explicit pop layout"),
            &foot_key
        ),
        Some(explicit_geom)
    );
    wait_until(
        || pop_pin_state(true, true),
        T,
        "explicit window-pop pinned state",
    )
    .expect("explicit window-pop pinned state");
    let explicit_active = wait_hypr_request_contains(
        &hypr_adapter,
        "j/activewindow",
        "\"pinned\":true",
        "activewindow pinned true after explicit pop",
    );
    assert!(explicit_active.contains("\"at\":[40,60]"));
    assert!(explicit_active.contains("\"size\":[200,120]"));
    assert!(explicit_active.contains("\"pop\""));

    // Lock rejects pin/geometry/zorder/batch with no mutation and exact restore.
    let pop_window_state = |state: &str| -> String {
        state
            .lines()
            .filter_map(|line| {
                if line.starts_with("window=") && line.contains(&foot_key) {
                    let fields: Vec<&str> = line.split(',').collect();
                    return Some(fields.into_iter().take(6).collect::<Vec<_>>().join(","));
                }
                ((line.starts_with("window_meta=") && line.contains(&foot_key))
                    || (line.starts_with("window_tags=") && line.contains(&foot_key))
                    || (line.starts_with("window_pin=") && line.contains(&foot_key)))
                .then_some(line.to_string())
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let lock_window_state = pop_window_state(&sess.ctl("omarchy-state"));
    let lock_layout_geom = layout_geom(
        &parse_wm_layout(&sess.status()).expect("pre-pop-lock layout"),
        &foot_key,
    );
    assert_eq!(lock_layout_geom, Some(explicit_geom));
    let (_, lock_pixels) =
        wait_stable_pixels(&sess, 1, STEP_BOUND, |_| true, "pre-pop-lock pixels");
    let mut pop_lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture window-pop");
    pop_lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit window-pop");
    pop_lock.wait_locked(T).expect("locked window-pop event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "locked for window-pop script",
    );
    thread::sleep(Duration::from_millis(80));
    let locked_pop = run_script_tool(&ctx, &minimize_home, &pop_script, &[], HYPR_SIGNATURE);
    // Under lock `activewindow -j` reports no focused window, so the stock
    // script exits cleanly without dispatching; direct locked batch below
    // proves the authority rejects every command.
    assert!(
        locked_pop.stdout.is_empty() && locked_pop.stderr.is_empty(),
        "locked window-pop script output: stdout={:?} stderr={:?}",
        bounded(&locked_pop.stdout),
        bounded(&locked_pop.stderr)
    );
    let locked_batch = format!(
        "dispatch hl.dsp.window.pin({{ window = \"address:{foot_addr}\" }}) ; \
         dispatch hl.dsp.window.resize({{ window = \"address:{foot_addr}\", x = 100, y = 80 }}) ; \
         dispatch hl.dsp.window.move({{ window = \"address:{foot_addr}\", x = 10, y = 10 }}) ; \
         dispatch hl.dsp.window.alter_zorder({{ window = \"address:{foot_addr}\", mode = \"bottom\" }})"
    );
    let locked_batch_reply = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["--batch", &locked_batch],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        locked_batch_reply.success && locked_batch_reply.stderr.is_empty(),
        "locked batch shim invocation: stdout={:?} stderr={:?}",
        bounded(&locked_batch_reply.stdout),
        bounded(&locked_batch_reply.stderr)
    );
    let locked_lines: Vec<&str> = locked_batch_reply.stdout.lines().collect();
    assert_eq!(locked_lines.len(), 4, "locked batch line count");
    assert!(locked_lines.iter().all(|line| *line == "err locked"));
    thread::sleep(Duration::from_millis(80));
    assert_eq!(
        pop_window_state(&sess.ctl("omarchy-state")),
        lock_window_state
    );
    assert_eq!(
        parse_wm_layout(&sess.status())
            .expect("locked pop layout")
            .iter()
            .find(|entry| entry.key() == foot_key)
            .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h)),
        Some(explicit_geom)
    );
    pop_lock.unlock_and_destroy().expect("unlock window-pop");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after window-pop lock test",
    );
    wait_focus(&sess, &foot_key, "foot focus after window-pop unlock");
    wait_quiet(&sess, "after window-pop lock test");
    assert_eq!(
        pop_window_state(&sess.ctl("omarchy-state")),
        lock_window_state
    );
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixels == lock_pixels)
        },
        T,
        "window-pop lock restores exact frame",
    )
    .expect("window-pop lock restores exact frame");

    // Malformed/oversized/too-many batch chunks reject safely, no mutation.
    let mut many = Vec::new();
    for _ in 0..=16 {
        many.push(format!(
            "dispatch hl.dsp.window.pin({{ window = \"address:{foot_addr}\" }})"
        ));
    }
    let many = many.join(" ; ");
    let oversized = format!("dispatch {}", "a".repeat(3000));
    for spec in [
        many.as_str(),
        "getoption decoration:rounding",
        "dispatch hl.dsp.window.pin({ window = \"address:deadbeef\" }) ;",
        oversized.as_str(),
    ] {
        let reply = run_ctx_tool(
            &ctx,
            &hyprctl,
            &["--batch", spec],
            None,
            Some(HYPR_SIGNATURE),
        );
        assert!(!reply.success, "malformed batch {spec:?} succeeded");
        assert!(reply.stdout.is_empty(), "malformed batch wrote stdout");
        assert!(
            reply.stderr.starts_with("pikes-compat-hypr: ")
                && reply.stderr.len() <= 300
                && reply.stderr.ends_with('\n'),
            "malformed batch stderr not bounded: {:?}",
            bounded(&reply.stderr)
        );
    }
    assert_eq!(
        pop_window_state(&sess.ctl("omarchy-state")),
        lock_window_state
    );
    assert_eq!(
        layout_geom(
            &parse_wm_layout(&sess.status()).expect("post-malformed pop layout"),
            &foot_key
        ),
        Some(explicit_geom)
    );

    // Final pinned-path unpop returns the window to the original tiled scene.
    let final_unpop = run_script_tool(&ctx, &minimize_home, &pop_script, &[], HYPR_SIGNATURE);
    assert!(
        final_unpop.success,
        "final window-pop unpop failed: stdout={:?} stderr={:?}",
        bounded(&final_unpop.stdout),
        bounded(&final_unpop.stderr)
    );
    assert!(final_unpop.stderr.is_empty());
    sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|layout| layout_geom(&layout, &foot_key) == Some(pop_pre_geom))
        },
        T,
        "final unpop restores exact tiled geometry",
    );
    wait_until(
        || pop_pin_state(false, false),
        T,
        "final unpop clears pin and pop tag",
    )
    .expect("final unpop clears pin and pop tag");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixels == pop_base_pixels)
        },
        T,
        "final unpop restores baseline pixels exactly",
    )
    .expect("final unpop restores baseline pixels exactly");
    assert!(lua.alive(), "Lua adapter exited during window-pop");
    assert!(
        hypr_adapter.alive(),
        "Hyprland adapter exited during window-pop"
    );
    shell.assert_alive("window-pop");
    lines.push(format!(
        "scenario=window_pop result=PASS claim=pikes_only script=omarchy-hyprland-window-pop shim=private_path_hyprctl batch=6/6 default_clamped_centered=0,26,320x214 explicit=40,60,200x120 pin_truth=true tags=pop visible_across_workspace=true zorder=top worker_kill_preserved=true worker_pid_changed=true frame_exact=true unpop_restored=true lock_refused=true malformed_bounded=true ms={}",
        t_pop.elapsed().as_millis()
    ));
    lines.push(
        "scenario=window_pop_legacy_fallback result=SKIP reason=stock script legacy pin/togglefloating/resizeactive/moveactive/centerwindow/alterzorder/tagwindow fallbacks are now accepted by the closed shim/adapter in their pinned closed forms but only run after primary hyprctl --batch failure; this court proves the primary hl.dsp batch path and closed malformed/locked failures while the fallback path itself remains unexercised claim=pikes_only"
            .to_string(),
    );

    // --- D6: Lua adapter real reload + last-known-good ---
    let t_reload = Instant::now();
    let config_backup = fs::read(&lua_fx.config).expect("read pinned config copy");
    let proof = lua_fx.proof.clone();
    let valid_reload = format!(
        "hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"echo WORKING_DAY_RELOAD_CMD >> {}\"))\n\
         hl.bind(\"SUPER + LEFT\", hl.dsp.focus({{ direction = \"l\" }}))\n\
         hl.bind(\"SUPER + RIGHT\", hl.dsp.focus({{ direction = \"r\" }}))\n",
        sh_quote(&proof)
    );
    fs::write(&lua_fx.config, &valid_reload).expect("write valid reload config");
    lua.send_line("reload");
    wait_log_contains(
        &lua_log,
        &format!(
            "event install_ok reload=1 gen={gen_d6_valid} records=3 native=2 aliases=1 skipped=0 duplicate_shadows=0 globals=0"
        ),
        "valid Lua reload install",
    );
    let after_valid = sess.wait_status(
        |s| {
            s.get("bindings_generation") == Some(&gen_d6_valid.to_string())
                && s.get("bindings_records") == Some(&"3".to_string())
                && s.get("bindings_native") == Some(&"2".to_string())
                && s.get("bindings_aliases") == Some(&"1".to_string())
                && s.get("bindings_globals") == Some(&"0".to_string())
        },
        T,
        "valid reload installed atomically",
    );
    let queued_before = after_valid["adapter_dispatch_queued"].clone();
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &proof,
        "WORKING_DAY_RELOAD_CMD",
        1,
        "reloaded alias command executed",
    );
    let after_cmd = sess.wait_status(
        |s| s.get("adapter_dispatch_queued") != Some(&queued_before),
        T,
        "reloaded alias dispatched",
    );
    assert_eq!(after_cmd["bindings_generation"], gen_d6_valid.to_string());
    assert_eq!(after_cmd["bindings_records"], "3");
    assert_eq!(after_cmd["wm_windows"], "1");

    let before_bad = sess.status();
    fs::write(&lua_fx.config, "hl.bind(\n").expect("write malformed config");
    lua.send_line("reload");
    wait_log_contains(
        &lua_log,
        "event reload_error reason=lua error:",
        "malformed Lua reload explicit error",
    );
    let after_bad = sess.wait_status(
        |s| {
            s.get("bindings_generation") == Some(&gen_d6_valid.to_string())
                && s.get("bindings_records") == Some(&"3".to_string())
        },
        T,
        "malformed config keeps last-known-good",
    );
    assert_eq!(
        after_bad["bindings_generation"],
        before_bad["bindings_generation"]
    );
    assert_eq!(after_bad["bindings_native"], "2");
    assert_eq!(after_bad["bindings_aliases"], "1");
    assert_eq!(
        after_bad["adapter_installs_ok"],
        before_bad["adapter_installs_ok"]
    );
    assert_eq!(
        after_bad["adapter_installs_rejected"],
        before_bad["adapter_installs_rejected"]
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &proof,
        "WORKING_DAY_RELOAD_CMD",
        2,
        "last-known-good alias survives malformed Lua",
    );

    fs::write(&lua_fx.config, &config_backup).expect("restore pinned config copy");
    assert_eq!(
        fs::read(&lua_fx.config).expect("read restored config"),
        fs::read(format!("{PINNED_CONFIG}/hyprland.lua")).expect("read pinned config")
    );
    lua.send_line("reload");
    wait_log_contains(
        &lua_log,
        &format!(
            "event install_ok reload=1 gen={gen_d6_restore} records=242 native=96 aliases=95 skipped=8 duplicate_shadows=0 globals=51"
        ),
        "restored pinned config install",
    );
    let restored = sess.wait_status(
        |s| {
            s.get("bindings_generation") == Some(&gen_d6_restore.to_string())
                && s.get("bindings_records") == Some(&"242".to_string())
                && s.get("bindings_native") == Some(&"96".to_string())
                && s.get("bindings_aliases") == Some(&"95".to_string())
                && s.get("bindings_globals") == Some(&"51".to_string())
        },
        T,
        "pinned config restored after reload",
    );
    assert_eq!(restored["global_shortcuts"], "46");
    let ping_after = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping after reload");
    assert_eq!(ping_after.stdout.trim(), "ok");
    shell.assert_alive("lua adapter reload");
    lines.push(format!(
        "scenario=lua_adapter_reload result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 valid_reload_gen={gen_d6_valid} records=3 native=2 aliases=1 alias_executed=true malformed_lua_error=true last_known_good_retained=true restore_gen={gen_d6_restore} records=242 native=96 aliases=95 globals=51 shell_alive=true ms={}",
        t_reload.elapsed().as_millis()
    ));

    // --- D6b: bounded real hyprctl reload/configerrors transaction (D203) ---
    let t_hypr_reload = Instant::now();
    let config_clean = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["configerrors"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        config_clean.success && config_clean.stdout.is_empty() && config_clean.stderr.is_empty(),
        "hyprctl configerrors clean: stdout={:?} stderr={:?}",
        bounded(&config_clean.stdout),
        bounded(&config_clean.stderr)
    );
    let wrong_instance = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["--instance", "other-instance", "reload"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        !wrong_instance.success
            && wrong_instance.stdout.is_empty()
            && wrong_instance.stderr.contains("instance_mismatch")
            && wrong_instance.stderr.len() <= 300,
        "hyprctl reload wrong instance: stdout={:?} stderr={:?}",
        bounded(&wrong_instance.stdout),
        bounded(&wrong_instance.stderr)
    );
    let malformed_invocation = run_ctx_tool(&ctx, &hyprctl, &["reload", "extra"], None, None);
    assert!(
        !malformed_invocation.success
            && malformed_invocation.stdout.is_empty()
            && !malformed_invocation.stderr.is_empty()
            && malformed_invocation.stderr.len() <= 300,
        "hyprctl reload extra arg: stdout={:?} stderr={:?}",
        bounded(&malformed_invocation.stdout),
        bounded(&malformed_invocation.stderr)
    );
    fs::write(&lua_fx.config, &valid_reload).expect("write valid hyprctl reload config");
    let hypr_reload = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["--instance", "0", "reload"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        hypr_reload.success && hypr_reload.stdout == "ok\n" && hypr_reload.stderr.is_empty(),
        "hyprctl reload valid: stdout={:?} stderr={:?}",
        bounded(&hypr_reload.stdout),
        bounded(&hypr_reload.stderr)
    );
    wait_log_contains(
        &lua_log,
        &format!(
            "event install_ok reload=1 gen={gen_d6b_valid} records=3 native=2 aliases=1 skipped=0 duplicate_shadows=0 globals=0"
        ),
        "hyprctl valid reload install",
    );
    sess.wait_status(
        |s| {
            s.get("bindings_generation") == Some(&gen_d6b_valid.to_string())
                && s.get("bindings_records") == Some(&"3".to_string())
                && s.get("adapter_reloads_ok") == Some(&(base_reloads + 1).to_string())
                && s.get("adapter_config_error") == Some(&"-".to_string())
        },
        T,
        "hyprctl valid reload atomically installed",
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &proof,
        "WORKING_DAY_RELOAD_CMD",
        3,
        "hyprctl reloaded alias executed",
    );
    let config_clean = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["configerrors"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        config_clean.success && config_clean.stdout.is_empty() && config_clean.stderr.is_empty(),
        "hyprctl configerrors after valid reload: stdout={:?} stderr={:?}",
        bounded(&config_clean.stdout),
        bounded(&config_clean.stderr)
    );
    fs::write(&lua_fx.config, "hl.bind(\n").expect("write malformed hyprctl config");
    let hypr_malformed = run_ctx_tool(&ctx, &hyprctl, &["reload"], None, Some(HYPR_SIGNATURE));
    assert!(
        !hypr_malformed.success
            && hypr_malformed.stdout.is_empty()
            && hypr_malformed
                .stderr
                .starts_with("pikes-compat-hypr: reload rejected: ")
            && hypr_malformed.stderr.contains("lua_error")
            && hypr_malformed.stderr.len() <= 300
            && hypr_malformed.stderr.ends_with('\n'),
        "hyprctl malformed reload: stdout={:?} stderr={:?}",
        bounded(&hypr_malformed.stdout),
        bounded(&hypr_malformed.stderr)
    );
    let config_error = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["configerrors"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        config_error.success
            && config_error.stderr.is_empty()
            && config_error.stdout == "config error: lua_error\n",
        "hyprctl malformed configerrors: stdout={:?} stderr={:?}",
        bounded(&config_error.stdout),
        bounded(&config_error.stderr)
    );
    sess.wait_status(
        |s| {
            s.get("bindings_generation") == Some(&gen_d6b_valid.to_string())
                && s.get("bindings_records") == Some(&"3".to_string())
                && s.get("adapter_config_error") == Some(&"lua_error".to_string())
        },
        T,
        "hyprctl malformed keeps last-known-good",
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &proof,
        "WORKING_DAY_RELOAD_CMD",
        4,
        "last-known-good alias after hyprctl malformed reload",
    );
    fs::write(&lua_fx.config, &config_backup).expect("restore pinned hyprctl config copy");
    let hypr_restore = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["--instance", HYPR_SIGNATURE, "reload"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        hypr_restore.success && hypr_restore.stdout == "ok\n" && hypr_restore.stderr.is_empty(),
        "hyprctl restore reload: stdout={:?} stderr={:?}",
        bounded(&hypr_restore.stdout),
        bounded(&hypr_restore.stderr)
    );
    wait_log_contains(
        &lua_log,
        &format!(
            "event install_ok reload=1 gen={gen_d6b_restore} records=242 native=96 aliases=95 skipped=8 duplicate_shadows=0 globals=51"
        ),
        "hyprctl restored pinned install",
    );
    sess.wait_status(
        |s| {
            s.get("bindings_generation") == Some(&gen_d6b_restore.to_string())
                && s.get("bindings_records") == Some(&"242".to_string())
                && s.get("adapter_reloads_ok") == Some(&(base_reloads + 2).to_string())
                && s.get("adapter_config_error") == Some(&"-".to_string())
        },
        T,
        "hyprctl restored pinned status",
    );
    let config_clean = run_ctx_tool(
        &ctx,
        &hyprctl,
        &["configerrors"],
        None,
        Some(HYPR_SIGNATURE),
    );
    assert!(
        config_clean.success && config_clean.stdout.is_empty() && config_clean.stderr.is_empty(),
        "hyprctl configerrors after restore: stdout={:?} stderr={:?}",
        bounded(&config_clean.stdout),
        bounded(&config_clean.stderr)
    );
    assert!(lua.alive(), "Lua adapter alive after hyprctl reloads");
    assert!(
        hypr_adapter.alive(),
        "hypr adapter alive after hyprctl reloads"
    );
    shell.assert_alive("hyprctl reload transaction");
    lines.push(format!(
        "scenario=hyprctl_reload result=PASS claim=pikes_only shim=private_path_hyprctl adapter=pikes-compat-lua+lua-5.5.1 valid_reload_gen={gen_d6b_valid} records=3 native=2 aliases=1 alias_executed=true malformed_lua_error=true last_known_good_retained=true configerrors_clean=true malformed_configerrors=lua_error restore_gen={gen_d6b_restore} records=242 native=96 aliases=95 globals=51 instance_zero=true instance_match=true instance_wrong_bounded=true shell_alive=true ms={}",
        t_hypr_reload.elapsed().as_millis()
    ));

    // Final shell hygiene.
    let log_summary = real_shell_log_summary(&shell, "working-day shell slice");
    let mut full_log = fs::read_to_string(&shell.log_path).unwrap_or_default();
    if !full_log.ends_with('\n') {
        full_log.push('\n');
    }
    full_log.push_str(&fs::read_to_string(&shell.out_path).unwrap_or_default());
    assert_eq!(
        log_summary.hyprland_unset, 0,
        "HYPRLAND_INSTANCE_SIGNATURE set"
    );
    assert_eq!(
        log_summary.hyprland_ipc_errors,
        0,
        "Quickshell.Hyprland IPC requests must not error; log={}",
        bounded(&full_log)
    );
    assert_eq!(
        log_summary.hyprland_toplevel_mapping, 0,
        "toplevel mapping protocol warning"
    );
    assert_eq!(
        log_summary.hyprland_focus_grab, 0,
        "focus grab protocol warning"
    );
    assert_eq!(
        log_summary.global_shortcut_protocol, 0,
        "global shortcut protocol warning"
    );
    assert_eq!(log_summary.idle_notify, 0, "idle notify protocol warning");
    assert_eq!(log_summary.hyprctl, 0, "hyprctl shim warning");
    assert!(
        !lua.log_text().contains("install_rejected")
            && !lua.log_text().contains("config_error")
            && !lua.log_text().contains("socket_error"),
        "Lua adapter log must report clean installs: {:?}",
        bounded(&lua.log_text())
    );

    foot.terminate();
    lua.terminate();
    shell.terminate();
    hypr_adapter.terminate();
    let last_worker = sess.worker_pid();
    sess.quit();
    let _ = wait_proc_gone(sess.pid, STEP_BOUND);
    let _ = wait_proc_gone(last_worker, STEP_BOUND);
    let _ = shell_pid;

    // --- Honest bounded differential/absent-capability lines ---
    let probe = Command::new("sh")
        .arg("-c")
        .arg(
            "for c in chromium chromium-browser google-chrome chrome nautilus dolphin thunar nemo notify-send xdg-desktop-portal grim slurp omasnap hyprpicker Hyprland; do \
             if command -v \"$c\" >/dev/null 2>&1; then printf '%s=present\\n' \"$c\"; else printf '%s=absent\\n' \"$c\"; fi; done; \
             printf 'dbus_session=%s\\n' \"${DBUS_SESSION_BUS_ADDRESS-unset}\"; \
             printf 'drm_dev=%s\\n' \"$( [ -d /dev/dri ] && echo present || echo absent )\"; \
             printf 'seatd_sock=%s\\n' \"$( [ -S /run/seatd.sock ] && echo present || echo absent )\"; \
             printf 'system_bus=%s\\n' \"$( [ -S /run/dbus/system_bus_socket ] && echo present || echo absent )\"",
        )
        .output()
        .expect("probe absent capabilities");
    let probe_text = String::from_utf8_lossy(&probe.stdout).into_owned();
    let mut probe_map: BTreeMap<String, String> = BTreeMap::new();
    for line in probe_text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            probe_map.insert(k.to_string(), v.to_string());
        }
    }
    let probe_val = |key: &str| {
        probe_map
            .get(key)
            .cloned()
            .unwrap_or_else(|| "unknown".to_string())
    };
    let any_present = |keys: &[&str]| {
        keys.iter()
            .find(|key| probe_val(key) == "present")
            .map(|key| key.to_string())
    };
    if let Some(name) = any_present(&["chromium", "chromium-browser", "google-chrome", "chrome"]) {
        lines_static.push(format!(
            "scenario=browser_workflow result=SKIP reason=browser binary present ({name}) but optional browser court not invoked by working-day court claim=pikes_only"
        ));
    } else {
        lines_static.push(
            "scenario=browser_workflow result=BLOCKED reason=Chromium/Chrome absent from primary lab image (no browser layer build authorized) observed=chromium/chromium-browser/google-chrome/chrome:absent claim=pikes_only"
                .to_string(),
        );
    }
    if let Some(name) = any_present(&["nautilus", "dolphin", "thunar", "nemo"]) {
        lines_static.push(format!(
            "scenario=file_manager result=SKIP reason=file manager binary present ({name}) but not exercised by working-day court claim=pikes_only"
        ));
    } else {
        lines_static.push(
            "scenario=file_manager result=SKIP reason=no file manager binary in pinned sparse lab image (nautilus/dolphin/thunar/nemo absent) claim=pikes_only".to_string(),
        );
    }
    let dbus = probe_val("dbus_session");
    let system_bus = probe_val("system_bus");
    if dbus != "unset" || system_bus == "present" {
        lines_static.push(format!(
            "scenario=notifications_and_portal result=SKIP reason=session/system bus observed (dbus_session={dbus} system_bus={system_bus}) but stock notification/portal services not exercised claim=pikes_only"
        ));
    } else {
        lines_static.push(format!(
            "scenario=notifications_and_portal result=BLOCKED reason=no session D-Bus and no system bus in bounded lab container (dbus_session={dbus} system_bus={system_bus}, notify-send={}, xdg-desktop-portal={}); stock notification/portal services unavailable claim=pikes_only",
            probe_val("notify-send"),
            probe_val("xdg-desktop-portal")
        ));
    }
    let theme_files = fs::read_dir("/usr/share/omarchy/themes/tokyo-night")
        .map(|rd| rd.flatten().count())
        .unwrap_or(0);
    lines_static.push(format!(
        "scenario=theme_live_apply result=SKIP reason=pinned sparse Omarchy fixture ships {theme_files} theme file(s) (no wallpaper/font assets) and live theme apply/applyTheme is not implemented (D186 Q15 open) claim=pikes_only"
    ));
    let screenshot_tools = ["grim", "slurp", "omasnap", "hyprpicker"];
    let screenshot_absent = screenshot_tools
        .iter()
        .all(|tool| probe_val(tool) == "absent");
    if screenshot_absent {
        lines_static.push(
            "scenario=screenshot_and_capture_tools result=BLOCKED reason=grim/slurp/omasnap/hyprpicker absent from pinned primary lab image; stock screenshot/region/annotation scripts unavailable (native Pikes capture courts are separate) claim=pikes_only"
                .to_string(),
        );
    } else {
        lines_static.push(
            "scenario=screenshot_and_capture_tools result=SKIP reason=some screenshot tool present but stock capture workflow not exercised claim=pikes_only"
                .to_string(),
        );
    }
    lines_static.push(format!(
        "scenario=idle_inhibitors_and_logind result=BLOCKED reason=standard zwp_idle_inhibit_manager_v1 v1 idle inhibition and ext-idle-notify-v1 v2 are Implemented in the authority, but no system bus/logind/PAM session in bounded headless container (system_bus={system_bus} seatd_sock={} drm_dev={}); logind/PAM inhibitor/sleep/lock authentication semantics unavailable claim=pikes_only",
        probe_val("seatd_sock"),
        probe_val("drm_dev")
    ));
    lines_static.push(format!(
        "scenario=physical_gpu_drm_seat_login result=SKIP reason=bounded container has no physical GPU/DRM/seat/logind/PAM/login (drm_dev={} seatd_sock={} dbus_session={dbus}); software-headless 320x240 only; guest DRM/seat courts are separate claim=pikes_only",
        probe_val("drm_dev"),
        probe_val("seatd_sock")
    ));
    if probe_val("Hyprland") == "present" {
        lines_static.push(
            "scenario=differential_vs_hyprland result=SKIP reason=Hyprland binary observed in image but no live pinned reference session started by this court claim=differential_reference"
                .to_string(),
        );
    } else {
        lines_static.push(
            "scenario=differential_vs_hyprland result=BLOCKED reason=pinned Hyprland 0.57.2 reference container/guest not present in primary lab image and no image build authorized; only bounded pikes-compat-hypr query/event/dim subset is exercised; no Hyprland parity claimed claim=differential_reference"
                .to_string(),
        );
    }
}

fn run_lock_reporting_scenario(lines: &mut Vec<String>) {
    let started = Instant::now();
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let signature = "pikes-lock-reporting";
    let mut adapter = HyprAdapterProc::spawn(&sess, signature);
    let ctx = RealShellCtx::new(&sess);
    let script = Path::new("/usr/share/omarchy/bin/omarchy-hyprland-session-locked");
    assert!(script.is_file(), "pinned session-locked script missing");
    let run = |what: &str| -> QsReply {
        let reply = run_ctx_tool(&ctx, script, &[], None, Some(signature));
        assert!(
            reply.stdout.is_empty() && reply.stderr.is_empty(),
            "pinned session-locked {what} output: stdout={:?} stderr={:?}",
            reply.stdout,
            reply.stderr
        );
        reply
    };
    // Unlocked: jq sees readable [] (no WORKSPACE) -> exit 1.
    let unlocked = run("unlocked");
    assert_eq!(unlocked.code, Some(1), "unlocked script exit code");
    let monitors_unlocked = adapter.request("j/monitors");
    assert!(monitors_unlocked.contains("\"locked\":false,\"lockPhase\":\"unlocked\""));
    assert!(monitors_unlocked.contains("\"solitaryBlockedBy\":[]"));
    // Active lock: LOCK in solitaryBlockedBy -> exit 0.
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock reporting fixture");
    lock.lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("lock reporting commit");
    lock.wait_locked(T).expect("lock reporting locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "lock reporting locked status",
    );
    let locked_reply = run("locked");
    assert_eq!(locked_reply.code, Some(0), "locked script exit code");
    let monitors_locked = adapter.request("j/monitors");
    assert!(
        monitors_locked.contains("\"locked\":true,\"lockPhase\":\"locked\"")
            && monitors_locked.contains("\"solitaryBlockedBy\":[\"LOCK\"]"),
        "locked monitors JSON: {monitors_locked}"
    );
    // Unlock: live adapter query returns to readable [] -> exit 1.
    lock.unlock_and_destroy().expect("lock reporting unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "lock reporting unlocked status",
    );
    let after_unlock = run("unlocked-after-unlock");
    assert_eq!(after_unlock.code, Some(1), "post-unlock script exit code");
    let monitors_after = adapter.request("j/monitors");
    assert!(
        monitors_after.contains("\"locked\":false,\"lockPhase\":\"unlocked\"")
            && monitors_after.contains("\"solitaryBlockedBy\":[]"),
        "post-unlock monitors JSON: {monitors_after}"
    );
    // Lost locker (real lock-client process SIGKILL): authority stays locked
    // in phase lost and LOCK remains reported -> exit 0, including after
    // presentation-worker replacement.
    let status_path = sess.runtime_dir.join("lock-report-client-status.txt");
    let mut child = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("lock-client")
        .arg("--socket")
        .arg(&sess.lock_socket_path)
        .arg("--color")
        .arg("#112233")
        .arg("--status")
        .arg(&status_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn lock-client process");
    let lock_pid = child.id();
    let deadline = Instant::now() + T;
    loop {
        let status_text = fs::read_to_string(&status_path).unwrap_or_default();
        if status_text.lines().any(|line| line == "locked") {
            break;
        }
        if let Ok(Some(status)) = child.try_wait() {
            panic!("lock-client exited before locked: {status:?}");
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting lock-client locked"
        );
        thread::sleep(Duration::from_millis(5));
    }
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "process lock reporting locked",
    );
    assert_eq!(run("process-locked").code, Some(0));
    child.kill().expect("SIGKILL lock-client process");
    let exit = child.wait().expect("reap lock-client process");
    assert!(!exit.success(), "lock-client must be killed");
    wait_proc_gone(lock_pid, STEP_BOUND).expect("lock-client process gone");
    let lost = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "process lock lost phase",
    );
    let lost_reply = run("lost-locker");
    assert_eq!(lost_reply.code, Some(0), "lost-locker script exit code");
    let monitors_lost = adapter.request("j/monitors");
    assert!(
        monitors_lost.contains("\"locked\":true,\"lockPhase\":\"lost\"")
            && monitors_lost.contains("\"solitaryBlockedBy\":[\"LOCK\"]"),
        "lost-locker monitors JSON: {monitors_lost}"
    );
    let lost_epoch = status_u64(&lost, "epoch");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(lost_epoch + 1, T);
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "lost lock preserved across worker kill",
    );
    assert_eq!(
        run("lost-after-worker-recovery").code,
        Some(0),
        "lost-locker script exit code after worker recovery"
    );
    assert!(adapter.alive(), "lock reporting adapter exited");
    adapter.terminate();
    sess.quit();
    let _ = wait_proc_gone(sess.pid, STEP_BOUND);
    lines.push(format!(
        "scenario=lock_reporting result=PASS claim=pikes_only script=omarchy-hyprland-session-locked shim=private_path_hyprctl adapter=pikes-compat-hypr unlocked_exit=1 locked_exit=0 unlock_exit=1 lost_exit=0 worker_recovery_lost_exit=0 solitary_unlocked=[] solitary_locked=[LOCK] solitary_lost=[LOCK] live_after_unlock=true ms={}",
        started.elapsed().as_millis()
    ));
}

const WORKING_DAY_MANIFEST: &str =
    include_str!("../lab/compat-requirements/working-day-manifest.tsv");
const WORKING_DAY_MANIFEST_HEADER: [&str; 8] = [
    "scenario",
    "min_verdict",
    "category",
    "requirement",
    "classification",
    "implementation",
    "environment",
    "reason",
];
const WORKING_DAY_MANIFEST_REQUIREMENTS: [&str; 5] = [
    "required",
    "deferred_capability",
    "external_environment",
    "not_executed_side_effect",
    "reference_unavailable",
];
const WORKING_DAY_CLASSIFICATIONS: [&str; 7] = [
    "Verified parity",
    "Implemented",
    "Partial",
    "Missing",
    "Environment blocked",
    "Unverified",
    "Not applicable",
];
const WORKING_DAY_IMPLEMENTATIONS: [&str; 4] =
    ["Implemented", "Partial", "Missing", "Not applicable"];
const WORKING_DAY_ENVIRONMENTS: [&str; 3] = ["Environment blocked", "Unverified", "Not applicable"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum WorkingDayVerdict {
    Fail,
    Blocked,
    Skip,
    Pass,
}

impl WorkingDayVerdict {
    fn parse(label: &str) -> Option<Self> {
        match label {
            "FAIL" => Some(Self::Fail),
            "BLOCKED" => Some(Self::Blocked),
            "SKIP" => Some(Self::Skip),
            "PASS" => Some(Self::Pass),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Fail => "FAIL",
            Self::Blocked => "BLOCKED",
            Self::Skip => "SKIP",
            Self::Pass => "PASS",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkingDayManifestEntry {
    scenario: String,
    min_verdict: WorkingDayVerdict,
    category: String,
    requirement: String,
    classification: String,
    implementation: String,
    environment: String,
    reason: String,
}

fn parse_working_day_manifest(text: &str) -> Result<Vec<WorkingDayManifestEntry>, Vec<String>> {
    let mut violations = Vec::new();
    let mut entries: Vec<WorkingDayManifestEntry> = Vec::new();
    let mut seen_header = false;
    for (index, raw) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if !seen_header {
            if fields.len() != WORKING_DAY_MANIFEST_HEADER.len()
                || fields
                    .iter()
                    .zip(WORKING_DAY_MANIFEST_HEADER.iter())
                    .any(|(got, want)| *got != *want)
            {
                violations.push(format!(
                    "line {line_no}: expected manifest header {WORKING_DAY_MANIFEST_HEADER:?}, got {fields:?}"
                ));
            }
            seen_header = true;
            continue;
        }
        if fields.len() != 8 {
            violations.push(format!(
                "line {line_no}: expected 8 tab-separated fields, got {}: {line:?}",
                fields.len()
            ));
            continue;
        }
        let scenario = fields[0].trim();
        let min_verdict_label = fields[1].trim();
        let category = fields[2].trim();
        let requirement = fields[3].trim();
        let classification = fields[4].trim();
        let implementation = fields[5].trim();
        let environment = fields[6].trim();
        let reason = fields[7].trim();
        if scenario.is_empty()
            || !scenario
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            violations.push(format!(
                "line {line_no}: invalid scenario name {scenario:?}"
            ));
        }
        let Some(min_verdict) = WorkingDayVerdict::parse(min_verdict_label) else {
            violations.push(format!(
                "line {line_no}: invalid min_verdict {min_verdict_label:?}"
            ));
            continue;
        };
        if min_verdict == WorkingDayVerdict::Fail {
            violations.push(format!(
                "line {line_no}: min_verdict FAIL is not a valid acceptance baseline"
            ));
        }
        if category.is_empty() {
            violations.push(format!("line {line_no}: empty category"));
        }
        if !WORKING_DAY_MANIFEST_REQUIREMENTS.contains(&requirement) {
            violations.push(format!(
                "line {line_no}: unknown requirement {requirement:?}"
            ));
        }
        if !WORKING_DAY_CLASSIFICATIONS.contains(&classification) {
            violations.push(format!(
                "line {line_no}: unknown or missing classification {classification:?}"
            ));
        }
        if !WORKING_DAY_IMPLEMENTATIONS.contains(&implementation) {
            violations.push(format!(
                "line {line_no}: unknown or missing implementation status {implementation:?}"
            ));
        }
        if !WORKING_DAY_ENVIRONMENTS.contains(&environment) {
            violations.push(format!(
                "line {line_no}: unknown or missing environment status {environment:?}"
            ));
        }
        match classification {
            "Implemented"
                if implementation != "Implemented" || environment == "Environment blocked" =>
            {
                violations.push(format!(
                    "line {line_no}: classification Implemented for {scenario} conflicts with implementation={implementation:?} environment={environment:?}"
                ));
            }
            "Verified parity"
                if implementation != "Implemented" || environment != "Not applicable" =>
            {
                violations.push(format!(
                    "line {line_no}: classification Verified parity for {scenario} requires Implemented implementation and no environment blocker"
                ));
            }
            "Partial" if implementation != "Partial" => {
                violations.push(format!(
                    "line {line_no}: classification Partial for {scenario} requires implementation Partial"
                ));
            }
            "Missing" if implementation != "Missing" => {
                violations.push(format!(
                    "line {line_no}: classification Missing for {scenario} requires implementation Missing"
                ));
            }
            "Environment blocked" if environment != "Environment blocked" => {
                violations.push(format!(
                    "line {line_no}: classification Environment blocked for {scenario} requires environment Environment blocked"
                ));
            }
            "Not applicable"
                if implementation != "Not applicable" && environment != "Environment blocked" =>
            {
                violations.push(format!(
                    "line {line_no}: classification Not applicable for {scenario} requires implementation Not applicable or an environment blocker"
                ));
            }
            _ => {}
        }
        let requires_reason = min_verdict != WorkingDayVerdict::Pass
            || !matches!(classification, "Implemented" | "Verified parity");
        if requires_reason && (reason.is_empty() || reason == "-") {
            violations.push(format!(
                "line {line_no}: {min_verdict_label} scenario {scenario} requires a non-empty honest reason"
            ));
        }
        if let Some(previous) = entries.last() {
            if scenario <= previous.scenario.as_str() {
                violations.push(format!(
                    "line {line_no}: scenario {scenario} must be unique and sorted after {}",
                    previous.scenario
                ));
            }
        }
        entries.push(WorkingDayManifestEntry {
            scenario: scenario.to_string(),
            min_verdict,
            category: category.to_string(),
            requirement: requirement.to_string(),
            classification: classification.to_string(),
            implementation: implementation.to_string(),
            environment: environment.to_string(),
            reason: reason.to_string(),
        });
    }
    if !seen_header {
        violations.push("manifest is missing its header line".to_string());
    }
    if entries.is_empty() && violations.is_empty() {
        violations.push("manifest contains no scenarios".to_string());
    }
    if violations.is_empty() {
        Ok(entries)
    } else {
        Err(violations)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkingDayScenarioLine {
    scenario: String,
    verdict: WorkingDayVerdict,
    reason: Option<String>,
}

fn parse_emitted_working_day_line(line: &str) -> Result<WorkingDayScenarioLine, String> {
    let first = line
        .split_whitespace()
        .next()
        .and_then(|token| token.strip_prefix("scenario="))
        .filter(|name| !name.is_empty())
        .ok_or_else(|| format!("malformed scenario line missing scenario=: {line:?}"))?;
    let verdict_label = line
        .split_whitespace()
        .find_map(|token| token.strip_prefix("result="))
        .ok_or_else(|| format!("scenario {first} missing result= token"))?;
    let verdict = WorkingDayVerdict::parse(verdict_label)
        .ok_or_else(|| format!("scenario {first} has unknown result {verdict_label:?}"))?;
    let reason = line.find("reason=").and_then(|start| {
        let rest = &line[start + "reason=".len()..];
        let end = rest.find(" claim=").unwrap_or(rest.len());
        let text = rest[..end].trim();
        (!text.is_empty()).then(|| text.to_string())
    });
    Ok(WorkingDayScenarioLine {
        scenario: first.to_string(),
        verdict,
        reason,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct WorkingDayReport {
    total: usize,
    pass: usize,
    skip: usize,
    blocked: usize,
    fail: usize,
}

fn validate_working_day_output(
    manifest: &[WorkingDayManifestEntry],
    lines: &[String],
) -> Result<WorkingDayReport, Vec<String>> {
    let mut violations = Vec::new();
    let expected: BTreeMap<&str, &WorkingDayManifestEntry> = manifest
        .iter()
        .map(|entry| (entry.scenario.as_str(), entry))
        .collect();
    let mut seen: BTreeMap<String, WorkingDayScenarioLine> = BTreeMap::new();
    let mut report = WorkingDayReport::default();
    for (index, line) in lines.iter().enumerate() {
        if !line.starts_with("scenario=") {
            violations.push(format!(
                "line {}: unexpected non-scenario output line: {line:?}",
                index + 1
            ));
            continue;
        }
        report.total += 1;
        match parse_emitted_working_day_line(line) {
            Ok(parsed) => {
                match parsed.verdict {
                    WorkingDayVerdict::Pass => report.pass += 1,
                    WorkingDayVerdict::Skip => report.skip += 1,
                    WorkingDayVerdict::Blocked => report.blocked += 1,
                    WorkingDayVerdict::Fail => report.fail += 1,
                }
                if seen.contains_key(&parsed.scenario) {
                    violations.push(format!(
                        "duplicate scenario line for {} at line {}",
                        parsed.scenario,
                        index + 1
                    ));
                    continue;
                }
                if !expected.contains_key(parsed.scenario.as_str()) {
                    violations.push(format!(
                        "unknown scenario {} at line {}",
                        parsed.scenario,
                        index + 1
                    ));
                    continue;
                }
                seen.insert(parsed.scenario.clone(), parsed);
            }
            Err(message) => violations.push(format!("line {}: {message}", index + 1)),
        }
    }
    for entry in manifest {
        let Some(parsed) = seen.get(&entry.scenario) else {
            violations.push(format!(
                "missing manifest scenario {} (minimum {})",
                entry.scenario,
                entry.min_verdict.label()
            ));
            continue;
        };
        if parsed.verdict < entry.min_verdict {
            violations.push(format!(
                "scenario {} verdict {} is below required minimum {}",
                entry.scenario,
                parsed.verdict.label(),
                entry.min_verdict.label()
            ));
        }
        if parsed.verdict == WorkingDayVerdict::Pass && entry.min_verdict != WorkingDayVerdict::Pass
        {
            violations.push(format!(
                "scenario {} verdict PASS requires manifest minimum PASS (promote minimum and evidence in the same commit)",
                entry.scenario
            ));
        }
        if parsed.verdict == WorkingDayVerdict::Pass
            && !matches!(
                entry.classification.as_str(),
                "Implemented" | "Verified parity"
            )
        {
            violations.push(format!(
                "scenario {} verdict PASS requires Implemented or Verified parity classification (update classification in the same commit)",
                entry.scenario
            ));
        }
        if parsed.verdict != WorkingDayVerdict::Pass && parsed.reason.is_none() {
            violations.push(format!(
                "scenario {} verdict {} requires a non-empty honest reason",
                entry.scenario,
                parsed.verdict.label()
            ));
        }
    }
    if violations.is_empty() {
        Ok(report)
    } else {
        Err(violations)
    }
}

fn manifest_classification_counts(manifest: &[WorkingDayManifestEntry]) -> [usize; 7] {
    let mut counts = [0usize; 7];
    for entry in manifest {
        if let Some(index) = WORKING_DAY_CLASSIFICATIONS
            .iter()
            .position(|label| *label == entry.classification.as_str())
        {
            counts[index] += 1;
        }
    }
    counts
}

fn parse_working_day_summary_counts(summary: &str) -> Result<WorkingDayReport, String> {
    let line = summary
        .lines()
        .find(|line| line.starts_with("scenarios_total="))
        .ok_or_else(|| "summary missing scenarios_total line".to_string())?;
    let field = |name: &str| -> Result<usize, String> {
        let prefix = format!("{name}=");
        line.split_whitespace()
            .find_map(|token| token.strip_prefix(&prefix))
            .ok_or_else(|| format!("summary missing {name}"))?
            .parse::<usize>()
            .map_err(|_| format!("summary has non-numeric {name}"))
    };
    Ok(WorkingDayReport {
        total: field("scenarios_total")?,
        pass: field("scenarios_pass")?,
        skip: field("scenarios_skip")?,
        blocked: field("scenarios_blocked")?,
        fail: field("scenarios_fail")?,
    })
}

#[test]
fn working_day_manifest_parsing_and_validation_are_monotonic() {
    let parsed = parse_working_day_manifest(WORKING_DAY_MANIFEST)
        .expect("committed working-day manifest parses");
    let reparsed = parse_working_day_manifest(WORKING_DAY_MANIFEST)
        .expect("committed working-day manifest reparses");
    assert_eq!(parsed, reparsed, "manifest parsing is deterministic");
    assert!(
        parsed
            .iter()
            .any(|entry| entry.min_verdict == WorkingDayVerdict::Pass),
        "manifest must contain required PASS scenarios"
    );
    // The long-term target is an entirely green manifest; non-PASS entries are
    // allowed only while honestly classified with a reason. No synthetic or
    // real requirement demands a non-PASS entry.
    let counts = manifest_classification_counts(&parsed);
    assert_eq!(counts.iter().sum::<usize>(), parsed.len());
    let pass_entries = parsed
        .iter()
        .filter(|entry| entry.min_verdict == WorkingDayVerdict::Pass)
        .count();
    assert_eq!(
        counts[1], pass_entries,
        "every PASS scenario must be classified Implemented (not Verified parity without a differential reference)"
    );
    assert_eq!(
        counts[0], 0,
        "Verified parity requires the blocked pinned differential reference"
    );
    assert!(
        parsed
            .iter()
            .any(|entry| entry.scenario == "theme_live_apply"
                && entry.classification == "Missing"
                && entry.implementation == "Missing"
                && entry.environment == "Environment blocked"),
        "theme_live_apply must record both missing implementation and environment blocker"
    );
    let entry = |name: &str| {
        parsed
            .iter()
            .find(|entry| entry.scenario == name)
            .unwrap_or_else(|| panic!("manifest missing {name}"))
    };
    // Protocol-level honesty (D224): native Pikes functionality is never
    // credited as upstream protocol/consumer compatibility, and an
    // implementation gap is not concealed behind an environment blocker.
    let idle = entry("idle_inhibitors_and_logind");
    assert_eq!(idle.classification, "Partial");
    assert_eq!(idle.implementation, "Partial");
    assert_eq!(idle.environment, "Environment blocked");
    for needle in [
        "ext-idle-notify-v1",
        "Implemented",
        "zwp_idle_inhibit_manager_v1",
        "surface-bound idle inhibition",
        "Missing",
        "logind/PAM",
    ] {
        assert!(
            idle.reason.contains(needle),
            "idle reason must state {needle:?}: {}",
            idle.reason
        );
    }
    let screenshot = entry("screenshot_and_capture_tools");
    assert_eq!(screenshot.classification, "Missing");
    assert_eq!(screenshot.implementation, "Missing");
    assert_eq!(screenshot.environment, "Environment blocked");
    for needle in [
        "screen-capture protocol compatibility",
        "wlr-screencopy",
        "ext-image-copy-capture",
        "native Pikes capture",
        "not upstream protocol compatibility",
    ] {
        assert!(
            screenshot.reason.contains(needle),
            "screenshot reason must state {needle:?}: {}",
            screenshot.reason
        );
    }
    let physical = entry("physical_gpu_drm_seat_login");
    assert_eq!(physical.classification, "Missing");
    assert_eq!(physical.implementation, "Missing");
    assert_eq!(physical.environment, "Environment blocked");
    for needle in [
        "logind/PAM",
        "Missing",
        "not merely a hardware verification gap",
    ] {
        assert!(
            physical.reason.contains(needle),
            "physical reason must state {needle:?}: {}",
            physical.reason
        );
    }
    // Disabled-by-default but stock-selectable capabilities remain required
    // deferred capabilities, never excluded/not-applicable.
    for scenario in ["window_blur", "window_glassy_toggle", "dock_glass_sync"] {
        let deferred = entry(scenario);
        assert_eq!(
            deferred.requirement, "deferred_capability",
            "{scenario} remains a required deferred capability"
        );
        assert_ne!(
            deferred.classification, "Not applicable",
            "stock-selectable {scenario} must not be excluded"
        );
    }
    let scrolling = entry("workspace_modes_scrolling");
    assert_eq!(scrolling.requirement, "required");
    assert_eq!(scrolling.classification, "Implemented");
    assert_eq!(scrolling.implementation, "Implemented");

    let fixture_manifest = "scenario\tmin_verdict\tcategory\trequirement\tclassification\timplementation\tenvironment\treason\n\
blocked_one\tBLOCKED\texternal\texternal_environment\tEnvironment blocked\tPartial\tEnvironment blocked\tabsent tool\n\
optional_one\tSKIP\tcore\tdeferred_capability\tMissing\tMissing\tNot applicable\tnot implemented here\n\
required_one\tPASS\tcore\trequired\tImplemented\tImplemented\tNot applicable\t-\n";
    let entries = parse_working_day_manifest(fixture_manifest).expect("fixture manifest parses");
    let baseline = vec![
        "scenario=required_one result=PASS claim=pikes_only".to_string(),
        "scenario=optional_one result=SKIP reason=not implemented here claim=pikes_only"
            .to_string(),
        "scenario=blocked_one result=BLOCKED reason=absent tool claim=pikes_only".to_string(),
    ];
    let report = validate_working_day_output(&entries, &baseline).expect("baseline validates");
    assert_eq!(report.pass, 1);
    assert_eq!(report.skip, 1);
    assert_eq!(report.blocked, 1);
    assert_eq!(report.fail, 0);

    // Promotion rule: a SKIP/BLOCKED scenario that becomes PASS in this commit
    // must promote its manifest minimum (and classification). A PASS verdict
    // under a SKIP minimum is rejected.
    let improved_unpromoted = vec![
        "scenario=required_one result=PASS".to_string(),
        "scenario=optional_one result=PASS".to_string(),
        "scenario=blocked_one result=SKIP reason=now partially available".to_string(),
    ];
    let promotion_violations = validate_working_day_output(&entries, &improved_unpromoted)
        .expect_err("PASS under a non-PASS minimum must be rejected until promoted");
    let promotion_text = promotion_violations.join("\n");
    assert!(promotion_text.contains("optional_one verdict PASS requires manifest minimum PASS"));
    assert!(promotion_text.contains(
        "optional_one verdict PASS requires Implemented or Verified parity classification"
    ));

    let promoted_manifest = "scenario\tmin_verdict\tcategory\trequirement\tclassification\timplementation\tenvironment\treason\n\
blocked_one\tBLOCKED\texternal\texternal_environment\tEnvironment blocked\tPartial\tEnvironment blocked\tabsent tool\n\
optional_one\tPASS\tcore\trequired\tImplemented\tImplemented\tNot applicable\t-\n\
required_one\tPASS\tcore\trequired\tImplemented\tImplemented\tNot applicable\t-\n";
    let promoted = parse_working_day_manifest(promoted_manifest).expect("promoted manifest parses");
    let promoted_report = validate_working_day_output(&promoted, &improved_unpromoted)
        .expect("promoted minimum and classification validate");
    assert_eq!(promoted_report.pass, 2);
    assert_eq!(promoted_report.skip, 1);

    // A scenario cannot pass today and regress tomorrow while its minimum
    // stays PASS/BLOCKED or drops below the required rollback floor.
    let regressed = vec![
        "scenario=required_one result=SKIP reason=regressed claim=pikes_only".to_string(),
        "scenario=optional_one result=SKIP reason=regressed claim=pikes_only".to_string(),
        "scenario=blocked_one result=BLOCKED reason=absent tool claim=pikes_only".to_string(),
    ];
    let violations = validate_working_day_output(&promoted, &regressed)
        .expect_err("regressions must be reported");
    let text = violations.join("\n");
    assert!(text.contains("required_one verdict SKIP is below required minimum PASS"));
    assert!(text.contains("optional_one verdict SKIP is below required minimum PASS"));

    // Missing, duplicate, unknown and reason-less non-PASS lines are violations.
    let broken = vec![
        "scenario=required_one result=PASS".to_string(),
        "scenario=required_one result=PASS".to_string(),
        "scenario=unknown_one result=PASS".to_string(),
        "scenario=blocked_one result=BLOCKED".to_string(),
    ];
    let broken_violations =
        validate_working_day_output(&entries, &broken).expect_err("broken output is rejected");
    let broken_text = broken_violations.join("\n");
    assert!(broken_text.contains("duplicate scenario line for required_one"));
    assert!(broken_text.contains("unknown scenario unknown_one"));
    assert!(broken_text.contains("missing manifest scenario optional_one"));
    assert!(broken_text
        .contains("scenario blocked_one verdict BLOCKED requires a non-empty honest reason"));

    let bad_manifest = "scenario\tmin_verdict\tcategory\trequirement\tclassification\timplementation\tenvironment\treason\n\
required_one\tPASS\tcore\trequired\tImplemented\tImplemented\tNot applicable\t-\n\
required_one\tPASS\tcore\trequired\tImplemented\tImplemented\tNot applicable\t-\n";
    let manifest_violations =
        parse_working_day_manifest(bad_manifest).expect_err("duplicates must be rejected");
    assert!(manifest_violations
        .iter()
        .any(|violation| violation.contains("unique and sorted")));

    let no_reason_manifest = "scenario\tmin_verdict\tcategory\trequirement\tclassification\timplementation\tenvironment\treason\n\
optional_one\tSKIP\tcore\tdeferred_capability\tMissing\tMissing\tNot applicable\t-\n";
    let reason_violations =
        parse_working_day_manifest(no_reason_manifest).expect_err("empty reason must fail");
    assert!(reason_violations
        .iter()
        .any(|violation| violation.contains("requires a non-empty honest reason")));

    let unknown_class_manifest = "scenario\tmin_verdict\tcategory\trequirement\tclassification\timplementation\tenvironment\treason\n\
optional_one\tSKIP\tcore\tdeferred_capability\tMystery\tMissing\tNot applicable\tnot implemented\n";
    let unknown_violations = parse_working_day_manifest(unknown_class_manifest)
        .expect_err("unknown classification must fail the gate");
    assert!(unknown_violations
        .iter()
        .any(|violation| violation.contains("unknown or missing classification")));

    let missing_field_manifest = "scenario\tmin_verdict\tcategory\trequirement\tclassification\timplementation\tenvironment\treason\n\
optional_one\tSKIP\tcore\tdeferred_capability\tMissing\tMissing\tnot implemented\n";
    assert!(parse_working_day_manifest(missing_field_manifest).is_err());

    let inconsistent_manifest = "scenario\tmin_verdict\tcategory\trequirement\tclassification\timplementation\tenvironment\treason\n\
optional_one\tSKIP\tcore\tdeferred_capability\tPartial\tImplemented\tNot applicable\tnot implemented\n";
    let inconsistent_violations = parse_working_day_manifest(inconsistent_manifest)
        .expect_err("inconsistent classification must fail");
    assert!(inconsistent_violations
        .iter()
        .any(|violation| violation.contains("classification Partial")));

    let summary = "scenarios_total=3 scenarios_pass=1 scenarios_skip=1 scenarios_blocked=1 scenarios_fail=0 elapsed_ms=1";
    assert_eq!(parse_working_day_summary_counts(summary).unwrap(), report);
}

const IPC_REQUEST_COVERAGE: &str =
    include_str!("../lab/compat-requirements/ipc-request-coverage.tsv");
const IPC_REQUEST_COVERAGE_HEADER: [&str; 7] = [
    "scope", "request", "match", "format", "status", "evidence", "note",
];
// Builtin socket1 requests registered by pinned Hyprland 0.57.2
// (`src/ipc/s1/Commands.cpp` `registerBuiltinCommands`, commit 11cbc6c).
const PINNED_SOCKET1_REQUESTS: [&str; 38] = [
    "activewindow",
    "activeworkspace",
    "animations",
    "binds",
    "clients",
    "configerrors",
    "cursorpos",
    "decorations",
    "deprecated-config",
    "descriptions",
    "devices",
    "dismissnotify",
    "dispatch",
    "eval",
    "getoption",
    "getprop",
    "globalshortcuts",
    "kill",
    "layers",
    "locked",
    "monitors",
    "notify",
    "output",
    "plugin",
    "reload",
    "reloadshaders",
    "repl",
    "rollinglog",
    "setcursor",
    "seterror",
    "splash",
    "status",
    "submap",
    "switchxkblayout",
    "systeminfo",
    "version",
    "workspaces",
    "workspacerules",
];

#[test]
fn ipc_request_coverage_baseline_is_internally_consistent() {
    let mut metadata: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_header = false;
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (index, raw) in IPC_REQUEST_COVERAGE.lines().enumerate() {
        let line_no = index + 1;
        if let Some(rest) = raw.strip_prefix("#   ") {
            if let Some((key, value)) = rest.split_once('=') {
                metadata.insert(key.trim().to_string(), value.trim().to_string());
            }
            continue;
        }
        if raw.trim().is_empty() || raw.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = raw.split('\t').collect();
        assert_eq!(
            fields.len(),
            IPC_REQUEST_COVERAGE_HEADER.len(),
            "line {line_no}: expected 7 tab-separated fields: {raw:?}"
        );
        if !seen_header {
            assert_eq!(
                fields, IPC_REQUEST_COVERAGE_HEADER,
                "line {line_no}: unexpected coverage header"
            );
            seen_header = true;
            continue;
        }
        rows.push(fields.into_iter().map(str::to_string).collect());
    }
    assert!(seen_header, "coverage file missing header");
    let number = |key: &str| -> usize {
        metadata
            .get(key)
            .unwrap_or_else(|| panic!("coverage metadata missing {key}"))
            .parse::<usize>()
            .unwrap_or_else(|_| panic!("coverage metadata {key} is not numeric"))
    };
    let baseline_answered = number("baseline_reviewer_audit_answered");
    let baseline_total = number("baseline_reviewer_audit_total");
    let baseline_remaining = number("baseline_reviewer_audit_remaining");
    assert_eq!(baseline_total, 65);
    assert_eq!(baseline_answered, 36);
    assert_eq!(baseline_remaining, 29);
    assert_eq!(baseline_answered + baseline_remaining, baseline_total);
    assert_eq!(
        metadata
            .get("baseline_reviewer_audit_percent")
            .map(String::as_str),
        Some("55.4")
    );
    let rounded_tenths = (baseline_answered * 1000 + baseline_total / 2) / baseline_total;
    assert_eq!(rounded_tenths, 554, "36/65 rounds to 55.4%");
    assert!(metadata
        .get("baseline_source")
        .is_some_and(|source| source.contains("reviewer audit at D221")));

    let mut names: Vec<String> = Vec::new();
    let mut exact = 0usize;
    let mut prefix = 0usize;
    let mut answered = 0usize;
    let mut partial = 0usize;
    let mut not_answered = 0usize;
    for row in &rows {
        assert_eq!(row[0], "socket1", "unsupported coverage scope in {row:?}");
        assert!(
            !row[1].is_empty() && !row[5].is_empty() && !row[6].is_empty(),
            "coverage row requires request/evidence/note: {row:?}"
        );
        match row[2].as_str() {
            "exact" => exact += 1,
            "prefix" => prefix += 1,
            other => panic!("unknown match kind {other:?} in {row:?}"),
        }
        match row[4].as_str() {
            "answered" => answered += 1,
            "partial" => partial += 1,
            "not_answered" => not_answered += 1,
            other => panic!("unknown coverage status {other:?} in {row:?}"),
        }
        names.push(row[1].clone());
    }
    assert_eq!(
        names, PINNED_SOCKET1_REQUESTS,
        "verified pinned Hyprland 0.57.2 socket1 request set must remain sorted and complete"
    );
    assert_eq!(rows.len(), number("pinned_source_total"));
    assert_eq!(rows.len(), 38);
    assert_eq!(exact, 22, "pinned source has 22 exact commands");
    assert_eq!(prefix, 16, "pinned source has 16 prefix commands");
    assert_eq!(answered, number("pinned_source_answered"));
    assert_eq!(partial, number("pinned_source_partial"));
    assert_eq!(not_answered, number("pinned_source_not_answered"));
    assert_eq!(answered + partial + not_answered, rows.len());
    assert_eq!(answered, 12);
    assert_eq!(partial, 4);
    assert_eq!(not_answered, 22);
    assert_eq!(
        metadata.get("pinned_source_commit").map(String::as_str),
        Some("11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947")
    );
}

const IPC_CONSUMER_REQUESTS: &str =
    include_str!("../lab/compat-requirements/ipc-consumer-requests.tsv");
const IPC_CONSUMER_HEADER: [&str; 13] = [
    "id",
    "syntax",
    "provenance",
    "classification",
    "implementation",
    "environment",
    "cli_parse",
    "response_format",
    "compositor_behavior",
    "lua_semantics",
    "companion_integration",
    "evidence",
    "note",
];

#[test]
fn ipc_consumer_inventory_is_honest_and_provenance_cited() {
    let mut metadata: BTreeMap<String, String> = BTreeMap::new();
    let mut saw_header = false;
    let mut ids: Vec<String> = Vec::new();
    let mut classifications: BTreeMap<String, usize> = BTreeMap::new();
    let fixture = Path::new("/usr/share/omarchy");
    for (index, raw) in IPC_CONSUMER_REQUESTS.lines().enumerate() {
        let line_no = index + 1;
        if let Some(rest) = raw.strip_prefix("#   ") {
            if let Some((key, value)) = rest.split_once('=') {
                metadata.insert(key.trim().to_string(), value.trim().to_string());
            }
            continue;
        }
        if raw.trim().is_empty() || raw.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = raw.split('\t').collect();
        assert_eq!(
            fields.len(),
            IPC_CONSUMER_HEADER.len(),
            "line {line_no}: expected {} tab-separated fields: {raw:?}",
            IPC_CONSUMER_HEADER.len()
        );
        if !saw_header {
            assert_eq!(fields, IPC_CONSUMER_HEADER, "unexpected consumer header");
            saw_header = true;
            continue;
        }
        let (id, syntax, provenance, classification, implementation, environment) = (
            fields[0], fields[1], fields[2], fields[3], fields[4], fields[5],
        );
        assert!(
            id.starts_with('Q')
                && (id.len() == 3 || id.len() == 4)
                && id[1..].bytes().all(|b| b.is_ascii_digit()),
            "line {line_no}: invalid inventory id {id:?}"
        );
        assert!(
            !syntax.is_empty() && syntax.len() <= 160,
            "line {line_no}: {id} requires bounded syntax"
        );
        assert!(
            !provenance.is_empty() && !fields[11].is_empty() && !fields[12].is_empty(),
            "line {line_no}: {id} requires provenance/evidence/note"
        );
        match classification {
            "Verified parity" => assert_eq!(implementation, "Implemented"),
            "Implemented" => assert_eq!(implementation, "Implemented"),
            "Partial" => assert_eq!(implementation, "Partial"),
            "Missing" => assert_eq!(implementation, "Missing"),
            "Unverified" => assert!(matches!(
                implementation,
                "Partial" | "Missing" | "Not applicable"
            )),
            "Environment blocked" => assert_eq!(environment, "Environment blocked"),
            "Not applicable" => assert_eq!(implementation, "Not applicable"),
            other => panic!("line {line_no}: {id} unknown classification {other:?}"),
        }
        assert!(
            matches!(environment, "Not applicable" | "Environment blocked"),
            "line {line_no}: {id} unknown environment {environment:?}"
        );
        for dimension in &fields[6..11] {
            assert!(
                matches!(*dimension, "yes" | "partial" | "no" | "blocked" | "n/a"),
                "line {line_no}: {id} unknown dimension {dimension:?}"
            );
        }
        for token in provenance.split(';') {
            let token = token.trim();
            assert!(
                !token.is_empty(),
                "line {line_no}: {id} empty provenance token"
            );
            if let Some(spec) = token.strip_prefix("/usr/share/omarchy/") {
                let (file, line) = spec.rsplit_once(':').unwrap_or_else(|| {
                    panic!("line {line_no}: {id} citation missing :line: {token}")
                });
                let line: usize = line.parse().unwrap_or_else(|_| {
                    panic!("line {line_no}: {id} non-numeric citation line: {token}")
                });
                assert!(line >= 1, "line {line_no}: {id} citation line 0: {token}");
                if fixture.is_dir() {
                    let text = fs::read_to_string(fixture.join(file)).unwrap_or_else(|_| {
                        panic!("line {line_no}: {id} missing cited file: {token}")
                    });
                    assert!(
                        line <= text.lines().count(),
                        "line {line_no}: {id} citation outside file: {token}"
                    );
                }
            } else {
                assert!(
                    token.starts_with("runtime:"),
                    "line {line_no}: {id} unrecognised provenance token: {token}"
                );
            }
        }
        ids.push(id.to_string());
        *classifications
            .entry(classification.to_string())
            .or_insert(0) += 1;
    }
    assert!(saw_header, "consumer inventory missing header");
    assert!(
        ids.len() >= 65,
        "consumer inventory must retain all 65 candidate rows"
    );
    for (index, id) in ids.iter().enumerate() {
        assert_eq!(
            *id,
            format!("Q{:02}", index + 1),
            "consumer ids must be contiguous, unique and numerically ordered"
        );
    }
    assert_eq!(
        metadata
            .get("reviewer_baseline_reconstructed")
            .map(String::as_str),
        Some("no"),
        "consumer inventory must not claim to reconstruct the unpublished reviewer set"
    );
    assert_eq!(
        metadata
            .get("consumer_inventory_is_upstream_inventory")
            .map(String::as_str),
        Some("no")
    );
    assert_eq!(
        metadata.get("pinned_omarchy_commit").map(String::as_str),
        Some("470ba00c2fc246eaa5903863d9a81c48225687e1")
    );
    assert_eq!(
        classifications.get("Verified parity").copied().unwrap_or(0),
        0,
        "no consumer row may claim differential parity without the pinned oracle"
    );
}

#[ignore = "run via ./lab/run working-day-court (bounded scripted Omarchy working-day acceptance court)"]
#[test]
fn omarchy_working_day_court_summary() {
    let started = Instant::now();
    let mut lines: Vec<String> = Vec::new();
    let mut static_lines: Vec<String> = Vec::new();
    let gtk_version = pkg_version("gtk+-3.0");
    let qt_version = pkg_version("Qt6Widgets");
    let foot_version = foot_version();
    let lua_version = lua_version_string();
    run_main_working_day(&mut lines);
    run_lock_reporting_scenario(&mut lines);
    run_shell_working_day(&mut lines, &mut static_lines);
    lines.extend(static_lines);

    let manifest = match parse_working_day_manifest(WORKING_DAY_MANIFEST) {
        Ok(manifest) => manifest,
        Err(violations) => panic!(
            "working-day manifest violations:\n{}",
            violations.join("\n")
        ),
    };
    let report = match validate_working_day_output(&manifest, &lines) {
        Ok(report) => report,
        Err(violations) => panic!(
            "working-day manifest violations:\n{}",
            violations.join("\n")
        ),
    };
    let classification_counts = manifest_classification_counts(&manifest);
    assert_eq!(
        classification_counts.iter().sum::<usize>(),
        manifest.len(),
        "every manifest entry must carry a known seven-way classification"
    );
    assert_eq!(report.fail, 0, "no failed scenario lines expected");
    let elapsed_ms = started.elapsed().as_millis();
    let run_id = std::env::var("PIKES_RUN_ID").unwrap_or_else(|_| "unknown".to_string());

    let mut summary = String::new();
    summary.push_str(&format!(
        "working-day-court-summary version=1 run_id={run_id}\n\
         backend=software-headless output=320x240 scope=software-headless-only lab_memory_ceiling=16g\n\
         manifest=lab/compat-requirements/working-day-manifest.tsv version=2 scenarios={}\n\
         claim_labels=pikes_only|differential_reference\n\
         versions=pikes-gtk3:{gtk_version} qt6:{qt_version} foot:{foot_version} lua:{lua_version} quickshell:{}\n\
         classification_counts=verified_parity={} implemented={} partial={} missing={} environment_blocked={} unverified={} not_applicable={}\n\
         scenarios_total={} scenarios_pass={} scenarios_skip={} scenarios_blocked={} scenarios_fail={} elapsed_ms={elapsed_ms}\n",
        manifest.len(),
        quickshell_version_string(),
        classification_counts[0],
        classification_counts[1],
        classification_counts[2],
        classification_counts[3],
        classification_counts[4],
        classification_counts[5],
        classification_counts[6],
        report.total,
        report.pass,
        report.skip,
        report.blocked,
        report.fail
    ));
    for line in &lines {
        summary.push_str(line);
        summary.push('\n');
    }
    write_text_artifact(&summary);
    let summary_counts = parse_working_day_summary_counts(&summary)
        .expect("working-day summary header must carry scenario counts");
    assert_eq!(
        summary_counts, report,
        "working-day summary counts must match emitted scenario lines"
    );
    assert_eq!(
        manifest.len(),
        report.total,
        "working-day scenario set must match manifest exactly"
    );
    assert!(
        started.elapsed() < Duration::from_secs(900),
        "working-day court exceeded bounded duration: {:?}",
        started.elapsed()
    );
}
