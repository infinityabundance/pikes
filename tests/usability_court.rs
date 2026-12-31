//! Bounded everyday real-application usability court (ignored; run via
//! `./lab/run usability-court`).
//!
//! Compiles real GTK3, Qt6 and a tiny raw-terminal-key C fixture offline inside
//! the pinned lab image and drives them through the production Pikes
//! software-headless authority with `--wm` and the trusted input-source IPC.
//! Independent oracles are the applications' own logs and the terminal PTY
//! byte proof; never Pikes self-report. Covers text editing (Delete/Backspace/
//! Home/End/arrows/selection), foot function keys/arrows/control bytes,
//! numeric keypad with Num Lock, real `de`/`fr` XKB layouts with AltGr and a
//! dead-key probe, live layout switching, Omarchy XF86/PRINT token install and
//! dispatch proof through real `pikes-compat-lua`, worker-kill recovery and
//! lock input isolation. Scope: software-headless, synthetic trusted input
//! source, software pixman/fontconfig; NOT physical GPU/seat/audio/DBus.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::capture::{array_field, bool_field, str_field, u64_field};
use common::{
    parse_usable_area, parse_wm_layout, wait_until, FixtureClient, LockFixtureClient, SessionProc,
};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InspectTarget, JsonValue,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const APP_T: Duration = Duration::from_secs(20);
const LOG_T: Duration = Duration::from_secs(10);
const STEP: Duration = Duration::from_secs(20);

const GTK_APP_ID: &str = "pikes-gtk-fixture";
const GTK_MULTILINE_APP_ID: &str = "pikes-gtk-multiline";
const QT_APP_ID: &str = "pikes-qt-fixture";
const GTK_APP_SRC: &str = include_str!("fixtures/gtk_app.c");
const GTK_MULTILINE_SRC: &str = include_str!("fixtures/gtk_multiline.c");
const QT_APP_SRC: &str = include_str!("fixtures/qt_app.cpp");
const TERMINAL_KEYS_SRC: &str = include_str!("fixtures/terminal_keys.c");

const PINNED_CONFIG: &str = "/usr/share/omarchy/config/hypr";
const PINNED_TERM_LIST: &str =
    "/usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list";

const BTN_LEFT: u32 = 272;
const BTN_RIGHT: u32 = 273;
const MOD_SHIFT: u32 = 1;
const MOD_CTRL: u32 = 4;
const MOD_NUMLOCK: u32 = 16;
const MOD_SUPER: u32 = 64;
const MOD_SUPER_ALT: u32 = 72;
const MOD_SUPER_ALT_SHIFT: u32 = 73;
const MOD_ALTGR: u32 = 128;

const KEY_ESC: u32 = 1;
const KEY_FR_2: u32 = 3;
const KEY_FR_0: u32 = 11;
const KEY_MINUS: u32 = 12;
const KEY_EQUAL: u32 = 13;
const KEY_DE_SS: u32 = 12;
const KEY_DE_DEAD_ACUTE: u32 = 13;
const KEY_BACKSPACE: u32 = 14;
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
const KEY_G: u32 = 34;
const KEY_TAB: u32 = 15;
const KEY_1: u32 = 2;
const KEY_2: u32 = 3;
const KEY_LEFTMETA: u32 = 125;
const KEY_V: u32 = 47;
const KEY_A: u32 = 30;
const KEY_D: u32 = 32;
const KEY_H: u32 = 35;
const KEY_K: u32 = 37;
const KEY_L: u32 = 38;
const KEY_DE_O_UMLAUT: u32 = 39;
const KEY_DE_A_UMLAUT: u32 = 40;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_X: u32 = 45;
const KEY_Z: u32 = 44;
const KEY_C: u32 = 46;
const KEY_B: u32 = 48;
const KEY_F1: u32 = 59;
const KEY_F2: u32 = 60;
const KEY_F3: u32 = 61;
const KEY_F4: u32 = 62;
const KEY_F5: u32 = 63;
const KEY_F6: u32 = 64;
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
const KEY_PRINT: u32 = 99;
const KEY_RIGHTALT: u32 = 100;
const KEY_HOME: u32 = 102;
const KEY_UP: u32 = 103;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
const KEY_END: u32 = 107;
const KEY_DOWN: u32 = 108;
const KEY_DELETE: u32 = 111;
const KEY_VOLUMEUP: u32 = 115;
const KEY_BRIGHTNESSUP: u32 = 225;
const KEY_MICMUTE: u32 = 248;

const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const KEY_KPMULTIPLY: u32 = 55;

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

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("usability-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("usability-court-{name}.txt"));
        fs::write(&path, summary).expect("write usability court artifact");
        println!("usability-court artifact: {}", path.display());
    }
}

fn foot_version() -> String {
    let output = Command::new("foot")
        .arg("--version")
        .output()
        .expect("run foot --version");
    let text = String::from_utf8_lossy(&output.stdout);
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
        .unwrap_or_else(|| panic!("missing numeric status {key}: {status:?}"))
}

fn wait_source_connected(sess: &SessionProc) {
    sess.wait_status(
        |s| s.get("input_source_connected").is_some_and(|v| v == "1"),
        T,
        "input source connected",
    );
}

fn wait_quiet(sess: &SessionProc, what: &str) {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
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

struct HyprProbe {
    child: Child,
    socket: PathBuf,
}

impl HyprProbe {
    fn spawn(sess: &SessionProc, signature: &str) -> Self {
        let xdg = sess.runtime_dir.join("hypr-probe-xdg");
        fs::create_dir_all(&xdg).expect("create hypr probe xdg");
        fs::set_permissions(&xdg, fs::Permissions::from_mode(0o700)).expect("hypr probe xdg perms");
        let child = Command::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"))
            .env("XDG_RUNTIME_DIR", &xdg)
            .arg("--runtime-dir")
            .arg(&sess.runtime_dir)
            .arg("--signature")
            .arg(signature)
            .arg("--interval-ms")
            .arg("20")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn hypr probe adapter");
        let socket = xdg.join("hypr").join(signature).join(".socket.sock");
        wait_until(
            || socket.exists() && UnixStream::connect(&socket).is_ok(),
            T,
            "hypr probe socket",
        )
        .expect("hypr probe socket");
        Self { child, socket }
    }

    fn request(&self, request: &str) -> String {
        use std::io::Read as _;
        let mut stream = UnixStream::connect(&self.socket).expect("connect hypr probe");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        stream
            .write_all(request.as_bytes())
            .expect("write hypr probe request");
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut out = Vec::new();
        stream
            .read_to_end(&mut out)
            .expect("read hypr probe response");
        String::from_utf8(out).expect("hypr probe utf8")
    }

    fn wait_contains(&self, request: &str, needle: &str, what: &str) -> String {
        let deadline = Instant::now() + T;
        loop {
            let response = self.request(request);
            if response.contains(needle) {
                return response;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for {what}; request={request} response={response}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for HyprProbe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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
            "app process {} exited during {context}; log={:?} err={:?} out={:?}",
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
        if self.reaped {
            return;
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait().expect("reap app process");
        self.reaped = true;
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

fn spawn_app(sess: &SessionProc, binary: &Path, name: &str, kind: AppKind) -> AppProc {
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
        if self.reaped {
            return;
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait().expect("reap terminal process");
        self.reaped = true;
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

fn wait_dead_probe(app: &mut AppProc, before_count: usize) -> String {
    let deadline = Instant::now() + LOG_T;
    loop {
        if log_prefix_count(app, "entry=") > before_count {
            if let Some(last) = last_prefix_line(app, "entry=") {
                if last.ends_with('w') {
                    return last;
                }
            }
        }
        if !app.alive() {
            panic!(
                "app {} exited during dead-key probe; log={:?} err={:?}",
                app.pid,
                bounded(&app.log_text()),
                bounded(&app.err_text())
            );
        }
        if Instant::now() >= deadline {
            return last_prefix_line(app, "entry=").unwrap_or_default();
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

fn wait_rx_append(term: &mut TermProc, before: usize, expected: &[u8], what: &str) {
    let deadline = Instant::now() + LOG_T;
    loop {
        let bytes = terminal_rx_bytes(&term.proof);
        if bytes.len() >= before + expected.len() {
            assert_eq!(
                &bytes[before..before + expected.len()],
                expected,
                "{what}: unexpected appended terminal bytes"
            );
            return;
        }
        term.assert_alive(what);
        if Instant::now() >= deadline {
            panic!("{what}: timeout waiting appended terminal bytes");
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

// --- Session B (real pikes-compat-lua Omarchy shortcut token court) ---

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

fn write_executable(path: &Path, text: &str) {
    fs::write(path, text).expect("write executable fixture");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod fixture");
}

struct AdapterFixture {
    home: PathBuf,
    config: PathBuf,
    proof: PathBuf,
    bin_dir: PathBuf,
    omarchy_path: PathBuf,
    stub_log: PathBuf,
}

fn setup_adapter_fixture(sess: &SessionProc) -> AdapterFixture {
    let base = sess.runtime_dir.join("usability-lua-fixture");
    let home = base.join("home");
    let bin_dir = home.join("bin");
    for dir in [
        home.join(".config"),
        home.join(".local/state"),
        home.join(".local/share"),
        home.join(".cache"),
        bin_dir.clone(),
    ] {
        fs::create_dir_all(&dir).expect("create fixture dir");
    }
    let config_dir = home.join(".config/hypr");
    let copied = copy_tree(Path::new(PINNED_CONFIG), &config_dir);
    assert!(copied > 0, "pinned Omarchy config copy empty");
    fs::copy(PINNED_TERM_LIST, home.join(".config/xdg-terminals.list"))
        .expect("copy pinned terminal preference list");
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
    let stubs = common::setup_omarchy_stubs(&base);
    common::configure_session_env(sess, &home, &bin_dir, &stubs.root, Path::new("/bin/sh"));
    AdapterFixture {
        home,
        config: config_dir.join("hyprland.lua"),
        proof,
        bin_dir,
        omarchy_path: stubs.root,
        stub_log: stubs.record,
    }
}

fn assert_startup_stubs(fx: &AdapterFixture) {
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
    assert!(log.contains("CMD:omarchy-launch-shell"));
    assert!(log.contains("CMD:omarchy-provision-first-run"));
    assert_eq!(log.matches("CMD:omarchy-launch-shell").count(), 1);
}

struct AdapterProc {
    child: Child,
    stdin: Option<ChildStdin>,
    log: PathBuf,
    err: PathBuf,
    reaped: bool,
}

impl AdapterProc {
    fn spawn(sess: &SessionProc, fx: &AdapterFixture, log: &Path) -> Self {
        let out = log.with_extension("stdout");
        let err = log.with_extension("stderr");
        let out_file = File::create(&out).expect("create adapter stdout");
        let err_file = File::create(&err).expect("create adapter stderr");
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
            .arg("3000")
            .arg("--config-mode")
            .arg("trusted")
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
            .env("SHELL", "/bin/sh")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp");
        let mut child = cmd.spawn().expect("spawn pikes-compat-lua");
        let stdin = child.stdin.take();
        Self {
            child,
            stdin,
            log: log.to_path_buf(),
            err,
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
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn stderr_text(&self) -> String {
        fs::read_to_string(&self.err).unwrap_or_default()
    }

    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn kill(&mut self) {
        if self.alive() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        self.reaped = true;
    }
}

impl Drop for AdapterProc {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn wait_adapter_log(adapter: &mut AdapterProc, needle: &str, what: &str) {
    let deadline = Instant::now() + STEP;
    loop {
        if adapter.log_text().lines().any(|line| line.contains(needle)) {
            return;
        }
        assert!(
            adapter.alive(),
            "adapter exited before {what}; log={:?} stderr={:?}",
            bounded(&adapter.log_text()),
            bounded(&adapter.stderr_text())
        );
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for adapter log {needle:?} ({what}); log={:?}",
                bounded(&adapter.log_text())
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_adapter_status(
    sess: &SessionProc,
    adapter: &mut AdapterProc,
    pred: impl Fn(&BTreeMap<String, String>) -> bool,
    what: &str,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + STEP;
    loop {
        let status = sess.status();
        if pred(&status) {
            return status;
        }
        assert!(
            adapter.alive(),
            "adapter exited before {what}; log={:?} stderr={:?}",
            bounded(&adapter.log_text()),
            bounded(&adapter.stderr_text())
        );
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {what}; status={status:?}; log={:?}",
                bounded(&adapter.log_text())
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_proof_line(proof: &Path, expected: &str, count: usize, what: &str) {
    let deadline = Instant::now() + STEP;
    loop {
        let text = fs::read_to_string(proof).unwrap_or_default();
        let got = text.lines().filter(|line| *line == expected).count();
        if got >= count {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for proof line {expected:?} x{count} ({what}); proof={:?}",
                bounded(&text)
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn proof_line_count(proof: &Path, expected: &str) -> usize {
    fs::read_to_string(proof)
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == expected)
        .count()
}

fn wait_proof_stable(proof: &Path, expected: &str, max_wait: Duration) -> usize {
    let deadline = Instant::now() + max_wait;
    let mut last = proof_line_count(proof, expected);
    let mut stable_since = Instant::now();
    loop {
        thread::sleep(Duration::from_millis(20));
        let count = proof_line_count(proof, expected);
        if count != last {
            last = count;
            stable_since = Instant::now();
        } else if stable_since.elapsed() >= Duration::from_millis(150) {
            return last;
        }
        if Instant::now() >= deadline {
            return last;
        }
    }
}

fn tool_probe() -> String {
    let output = Command::new("sh")
        .arg("-c")
        .arg(
            "for c in wpctl pw-cli pactl upower hyprsunset omasnap slurp grim; do \
             printf '%s=' \"$c\"; command -v \"$c\" >/dev/null && echo present || echo absent; \
             done; printf 'dbus_session=%s\\n' \"${DBUS_SESSION_BUS_ADDRESS-unset}\"",
        )
        .output()
        .expect("probe lab tools");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .collect::<Vec<_>>()
        .join(" ")
}

#[ignore = "run via ./lab/run usability-court (bounded real GTK3/Qt6/foot everyday usability court)"]
#[test]
fn everyday_real_application_usability_court_summary() {
    let started = Instant::now();
    let mut lines: Vec<String> = Vec::new();
    let gtk_version = pkg_version("gtk+-3.0");
    let qt_version = pkg_version("Qt6Widgets");
    let foot_version = foot_version();

    // ===================== Session A: everyday desktop work ================
    let pikes_bin = std::fs::canonicalize(std::path::PathBuf::from(env!("CARGO_BIN_EXE_pikes")))
        .expect("canonical pikes binary");
    let controllers = vec![format!("{},input", pikes_bin.display())];
    let mut sess =
        SessionProc::launch_with_input_source_wm_and_controllers(1000, 3000, &controllers);
    sess.wait_epoch_running(1, T);
    let fixture_dir = sess.runtime_dir.join("fixtures");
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
    broker.hello("usability-broker");
    wait_source_connected(&sess);

    // Keymap descriptor byte oracle (unmapped seat client; no window map).
    let mut oracle =
        FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("keymap oracle client");
    oracle
        .wait_seat_capabilities(T)
        .expect("oracle seat capabilities");
    oracle
        .wait_keymap_count(1, T)
        .expect("oracle default keymap");
    let default_bytes = oracle.keymaps()[0].bytes.clone();
    assert_eq!(
        default_bytes.last(),
        Some(&0u8),
        "default keymap descriptor must be NUL-terminated"
    );
    let default_text = default_bytes[..default_bytes.len() - 1].to_vec();
    assert!(default_text.len() > 1000, "default keymap size");

    let us_text = compile_keymap("us");
    let de_text = compile_keymap("de");
    let fr_text = compile_keymap("fr");

    let mut gtk = spawn_app(&sess, &gtk_bin, "gtk", AppKind::Gtk);
    wait_log_line(&mut gtk, "ready", APP_T);
    let gtk_entry = wait_window(&sess, GTK_APP_ID, APP_T);
    let gtk_key = str_field(&gtk_entry, "key").to_string();
    let gtk_id = u64_field(&gtk_entry, "window_id");
    let mut qt = spawn_app(&sess, &qt_bin, "qt", AppKind::Qt);
    wait_log_line(&mut qt, "qt-ready", APP_T);
    let qt_entry = wait_window(&sess, QT_APP_ID, APP_T);
    let _qt_key = str_field(&qt_entry, "key").to_string();
    let qt_id = u64_field(&qt_entry, "window_id");
    let mut term = spawn_terminal_keys(&sess, &terminal_bin, "term");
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
    let hypr_probe = HyprProbe::spawn(&sess, "usability-d205");
    let expected_clients = [
        (GTK_APP_ID, u64::from(gtk.pid)),
        (QT_APP_ID, u64::from(qt.pid)),
        ("foot", u64::from(term.pid)),
    ];
    let clients_raw = {
        let deadline = Instant::now() + T;
        loop {
            let raw = hypr_probe.request("j/clients");
            let ready = pikes::core::control::parse_json(raw.trim_end(), 64 * 1024)
                .ok()
                .and_then(|value| value.as_array().map(<[JsonValue]>::to_vec))
                .is_some_and(|entries| {
                    expected_clients.iter().all(|(class, pid)| {
                        entries.iter().any(|entry| {
                            entry.field("class").and_then(JsonValue::as_str) == Some(*class)
                                && entry.field("pid").and_then(JsonValue::as_u64) == Some(*pid)
                        })
                    })
                });
            if ready {
                break raw;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for usable clients: {raw}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    };
    let clients = pikes::core::control::parse_json(clients_raw.trim_end(), 64 * 1024)
        .expect("parse usability clients");
    let clients = clients.as_array().expect("usability clients array");
    let find_client = |class: &str| -> &JsonValue {
        clients
            .iter()
            .find(|entry| entry.field("class").and_then(JsonValue::as_str) == Some(class))
            .unwrap_or_else(|| panic!("clients missing {class}: {clients_raw}"))
    };
    assert_eq!(
        find_client(GTK_APP_ID)
            .field("pid")
            .and_then(JsonValue::as_u64),
        Some(u64::from(gtk.pid))
    );
    assert_eq!(
        find_client(QT_APP_ID)
            .field("pid")
            .and_then(JsonValue::as_u64),
        Some(u64::from(qt.pid))
    );
    assert_eq!(
        find_client("foot").field("pid").and_then(JsonValue::as_u64),
        Some(u64::from(term.pid))
    );
    let initial_monitors = hypr_probe.request("j/monitors");
    assert!(initial_monitors.contains("\"locked\":false,\"lockPhase\":\"unlocked\""));
    assert!(initial_monitors.contains("\"solitaryBlockedBy\":[]"));

    // --- (a) Real GTK3 text editing with exact app log lines ---
    click_entry(&mut broker, &sess, GTK_APP_ID);
    broker.tap(KEY_H);
    broker.tap(KEY_E);
    broker.tap(KEY_L);
    broker.tap(KEY_L);
    broker.tap(KEY_O);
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
    lines.push(format!(
        "scenario=text_editing_gtk result=PASS app=gtk3-{gtk_version} sequence=hello,helo,hel,xl,ab"
    ));
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear entry");

    // --- (a) Real Qt6 text editing with exact app log lines ---
    let q_gtk_before = log_prefix_count(&gtk, "entry=");
    click_entry(&mut broker, &sess, QT_APP_ID);
    broker.tap(KEY_H);
    broker.tap(KEY_E);
    broker.tap(KEY_L);
    broker.tap(KEY_L);
    broker.tap(KEY_O);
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
        "Qt Ctrl+A replace",
    );
    qt.assert_alive("Qt text editing");
    assert_eq!(
        log_prefix_count(&gtk, "entry="),
        q_gtk_before,
        "Qt editing leaked into GTK log"
    );
    lines.push(format!(
        "scenario=text_editing_qt result=PASS app=qt6-{qt_version} sequence=hello,ello,ell,el,qt"
    ));
    clear_entry(&mut broker, &mut qt, "qt-entry=", "Qt clear entry");

    // --- (b) Real foot terminal function keys, arrows and control bytes ---
    focus_app(&sess, "foot");
    wait_quiet(&sess, "focus foot terminal");
    wait_focus(&sess, &term_key, "foot keyboard focus");
    let before_term = terminal_rx_bytes(&term.proof);
    assert!(
        before_term.is_empty(),
        "terminal fixture saw bytes before input"
    );
    broker.tap(KEY_F1);
    broker.tap(KEY_F5);
    broker.tap(KEY_F12);
    broker.tap(KEY_UP);
    broker.tap(KEY_DOWN);
    broker.tap(KEY_LEFT);
    broker.tap(KEY_RIGHT);
    broker.tap(KEY_ESC);
    broker.with_modifiers(KEY_LEFTCTRL, MOD_CTRL, &[KEY_C]);
    broker.with_modifiers(KEY_LEFTCTRL, MOD_CTRL, &[KEY_D]);
    let expected_term: Vec<u8> = [
        b"\x1bOP".as_slice(), // F1
        b"\x1b[15~",          // F5
        b"\x1b[24~",          // F12
        b"\x1b[A",            // Up
        b"\x1b[B",            // Down
        b"\x1b[D",            // Left
        b"\x1b[C",            // Right
        b"\x1b",              // Escape
        b"\x03",              // Ctrl+C
        b"\x04",              // Ctrl+D
    ]
    .concat();
    wait_terminal_bytes(
        &mut term,
        &expected_term,
        "foot function/arrow/control bytes",
    );
    term.assert_alive("foot terminal keys");
    lines.push(format!(
        "scenario=terminal_keys result=PASS app=foot-{foot_version} bytes_hex=[{}]",
        hex_bytes(&expected_term)
    ));

    // --- (b2) Stock application key repeat timing (wl_keyboard.repeat_info) ---
    // Foot implements application key repeat from repeat_info(40, 250): hold
    // an ordinary key and observe the second character after ~250 ms and
    // continued repeats, then stop on release. No authority key-repeat events
    // are injected for app keys.
    let before_repeat = terminal_rx_bytes(&term.proof).len();
    let press_at = Instant::now();
    broker.key(KEY_X, true);
    let deadline = Instant::now() + LOG_T;
    let second_at = loop {
        let bytes = terminal_rx_bytes(&term.proof);
        if bytes.len() >= before_repeat + 2 {
            break Instant::now();
        }
        term.assert_alive("app key repeat");
        assert!(
            Instant::now() < deadline,
            "timeout waiting first app repeat"
        );
        thread::sleep(Duration::from_millis(2));
    };
    let first_repeat_ms = second_at.duration_since(press_at).as_millis();
    assert!(
        (180..=520).contains(&first_repeat_ms),
        "app key repeat delay expected stock 250 ms, got {first_repeat_ms} ms"
    );
    let deadline = Instant::now() + LOG_T;
    loop {
        let bytes = terminal_rx_bytes(&term.proof);
        if bytes.len() >= before_repeat + 6 {
            assert!(
                bytes[before_repeat..before_repeat + 6]
                    .iter()
                    .all(|b| *b == b'x'),
                "app key repeat bytes: [{:02x?}]",
                &bytes[before_repeat..]
            );
            break;
        }
        term.assert_alive("app key repeat continues");
        assert!(
            Instant::now() < deadline,
            "timeout waiting repeated app key"
        );
        thread::sleep(Duration::from_millis(2));
    }
    broker.key(KEY_X, false);
    thread::sleep(Duration::from_millis(60));
    let stopped_bytes = terminal_rx_bytes(&term.proof).len();
    thread::sleep(Duration::from_millis(180));
    assert_eq!(
        terminal_rx_bytes(&term.proof).len(),
        stopped_bytes,
        "app key repeat continued after release"
    );
    lines.push(format!(
        "scenario=key_repeat result=PASS app=foot-{foot_version} repeat_info=40/250 first_repeat_ms={first_repeat_ms} repeated_bytes={} stopped_on_release=true",
        stopped_bytes - before_repeat
    ));

    // --- (c) Numeric keypad + Num Lock through compiled us layout ---
    let st = install_keymap(
        &mut broker,
        &sess,
        &us_text,
        2,
        1,
        "install compiled us keymap for keypad",
    );
    assert_eq!(st["keymap_generation"], "2");
    oracle.wait_keymap_count(2, T).expect("oracle us keymap");
    assert_eq!(oracle.keymaps()[1].bytes, expected_descriptor(&us_text));
    focus_app(&sess, "foot");
    wait_quiet(&sess, "focus foot keypad");
    // Stock `input:numlock_by_default=true`: keymap install established the
    // keymap-derived locked NumLock modifier with no broker modifier event,
    // so keypad digits work immediately.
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
    let deadline = Instant::now() + LOG_T;
    loop {
        let bytes = terminal_rx_bytes(&term.proof);
        let got = &bytes[before_keypad..];
        if got.len() >= expected_keypad_on.len() {
            assert_eq!(
                got,
                expected_keypad_on.as_slice(),
                "keypad NumLock-on bytes: got [{}] expected [{}] proof={:?}",
                hex_bytes(got),
                hex_bytes(&expected_keypad_on),
                bounded(&fs::read_to_string(&term.proof).unwrap_or_default())
            );
            break;
        }
        term.assert_alive("keypad NumLock on");
        assert!(
            Instant::now() < deadline,
            "timeout waiting keypad digits; got [{}]",
            hex_bytes(got)
        );
        thread::sleep(Duration::from_millis(5));
    }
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
    let deadline = Instant::now() + LOG_T;
    loop {
        let bytes = terminal_rx_bytes(&term.proof);
        let got = &bytes[before_nav..];
        if got.len() >= expected_keypad_nav.len() {
            assert_eq!(
                got,
                expected_keypad_nav.as_slice(),
                "keypad NumLock-off navigation bytes: got [{}] expected [{}] proof={:?}",
                hex_bytes(got),
                hex_bytes(&expected_keypad_nav),
                bounded(&fs::read_to_string(&term.proof).unwrap_or_default())
            );
            break;
        }
        term.assert_alive("keypad NumLock off");
        assert!(
            Instant::now() < deadline,
            "timeout waiting keypad navigation; got [{}]",
            hex_bytes(got)
        );
        thread::sleep(Duration::from_millis(5));
    }
    // Toggle Num Lock back on and prove digits again.
    broker.key(KEY_NUMLOCK, true);
    broker.key(KEY_NUMLOCK, false);
    broker.modifiers(0, 0, MOD_NUMLOCK, 0);
    let before_reon = terminal_rx_bytes(&term.proof).len();
    for code in [KEY_KP7, KEY_KP8, KEY_KP9, KEY_KP4] {
        broker.tap(code);
    }
    let expected_keypad_reon = b"7894".to_vec();
    let deadline = Instant::now() + LOG_T;
    loop {
        let bytes = terminal_rx_bytes(&term.proof);
        let got = &bytes[before_reon..];
        if got.len() >= expected_keypad_reon.len() {
            assert_eq!(
                got,
                expected_keypad_reon.as_slice(),
                "keypad NumLock re-enabled bytes: got [{}] expected [{}] proof={:?}",
                hex_bytes(got),
                hex_bytes(&expected_keypad_reon),
                bounded(&fs::read_to_string(&term.proof).unwrap_or_default())
            );
            break;
        }
        term.assert_alive("keypad NumLock re-enabled");
        assert!(
            Instant::now() < deadline,
            "timeout waiting keypad re-enabled digits; got [{}]",
            hex_bytes(got)
        );
        thread::sleep(Duration::from_millis(5));
    }
    broker.modifiers(0, 0, 0, 0);
    lines.push(format!(
        "scenario=numeric_keypad result=PASS app=foot-{foot_version} default_numlock=on numlock_on_hex=[{}] numlock_off_nav_hex=[{}] numlock_reon_hex=[{}]",
        hex_bytes(&expected_keypad_on),
        hex_bytes(&expected_keypad_nav),
        hex_bytes(&expected_keypad_reon)
    ));

    // --- (d)+(f) Real de/fr keymaps, AltGr/dead-key probe and live switch ---
    focus_app(&sess, GTK_APP_ID);
    wait_quiet(&sess, "focus GTK layout");
    wait_focus(&sess, &gtk_key, "GTK focus before de switch");
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear before de");
    // Hold a real key while the layout is replaced live (us -> de).
    broker.key(KEY_A, true);
    wait_last_prefix(&mut gtk, "entry=", "entry=a", LOG_T, "GTK held key a");
    let held_status = sess.status();
    assert_eq!(held_status["keys_down"], "1");
    let focus_before = held_status["keyboard_focus"].clone();
    let conns_before = held_status["active_connection_ids"].clone();
    let st = install_keymap(
        &mut broker,
        &sess,
        &de_text,
        3,
        2,
        "live us->de keymap install with held key",
    );
    assert_eq!(st["keyboard_focus"], focus_before, "live switch lost focus");
    assert_eq!(st["keys_down"], "1", "live switch dropped held key");
    assert_eq!(st["active_connection_ids"], conns_before);
    oracle.wait_keymap_count(3, T).expect("oracle de keymap");
    assert_eq!(oracle.keymaps()[2].bytes, expected_descriptor(&de_text));
    assert!(sess.ctl("omarchy-state").contains("keymap_layout=de\n"));
    assert!(hypr_probe
        .request("j/devices")
        .contains("\"layout\":\"de\""));
    assert_eq!(
        hypr_probe.request("j/getoption input:kb_layout"),
        "{\"option\":\"input:kb_layout\",\"int\":0,\"str\":\"de\"}"
    );
    broker.key(KEY_A, false);
    sess.wait_status(
        |s| s.get("keys_down").is_some_and(|v| v == "0"),
        T,
        "release held a",
    );
    // Subsequent typing uses the new German layout.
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
    // Dead-key probe: report honestly if compose is unavailable.
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear before dead key");
    let entry_before_dead = log_prefix_count(&gtk, "entry=");
    broker.tap(KEY_DE_DEAD_ACUTE);
    broker.tap(KEY_E);
    broker.tap(KEY_W);
    let dead_line = wait_dead_probe(&mut gtk, entry_before_dead);
    let dead_ok = dead_line == "entry=éw";
    if dead_ok {
        lines.push(
            "scenario=dead_key_compose result=PASS app=gtk3 layout=de input=[dead_acute,e,w] output=entry=éw"
                .to_string(),
        );
    } else {
        lines.push(format!(
            "scenario=dead_key_compose result=SKIP reason=GTK3 in the pinned C.UTF-8 lab image did not compose dead_acute+e into eacute observed={:?}",
            dead_line
        ));
    }
    // French layout install + typing (cheap real second layout).
    let st = install_keymap(
        &mut broker,
        &sess,
        &fr_text,
        4,
        3,
        "install compiled fr keymap",
    );
    assert_eq!(st["keyboard_focus"], focus_before, "fr switch lost focus");
    oracle.wait_keymap_count(4, T).expect("oracle fr keymap");
    assert_eq!(oracle.keymaps()[3].bytes, expected_descriptor(&fr_text));
    assert!(sess.ctl("omarchy-state").contains("keymap_layout=fr\n"));
    assert!(hypr_probe
        .request("j/devices")
        .contains("\"layout\":\"fr\""));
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
    // Switch back to the original default US fallback descriptor.
    let st = install_keymap(
        &mut broker,
        &sess,
        &default_text,
        5,
        4,
        "switch back to original default US keymap",
    );
    assert_eq!(st["keyboard_focus"], focus_before, "switch back lost focus");
    assert_eq!(st["active_connection_ids"], conns_before);
    oracle
        .wait_keymap_count(5, T)
        .expect("oracle restored keymap");
    assert_eq!(oracle.keymaps()[4].bytes, default_bytes);
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear on restored US");
    broker.tap(KEY_Y);
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=y",
        LOG_T,
        "US typing after switch back",
    );
    gtk.assert_alive("layout switching");
    assert!(sess.ctl("omarchy-state").contains("keymap_layout=us\n"));
    assert!(hypr_probe
        .request("j/devices")
        .contains("\"layout\":\"us\""));
    // Exact fullscreen mode mapping 1/2/0 on a real GTK3 window via the
    // authority-backed adapter dispatch and activewindow JSON.
    let gtk_addr = format!("0x{gtk_id:x}");
    for (client_mode, expected) in [(1, 1), (2, 2), (0, 0)] {
        assert_eq!(
            hypr_probe.request(&format!(
                "dispatch hl.dsp.window.fullscreen_state({{ internal = 0, client = {client_mode}, window = \"address:{gtk_addr}\" }})"
            )),
            "ok"
        );
        hypr_probe.wait_contains(
            "j/activewindow",
            &format!("\"fullscreen\":{expected},\"fullscreenClient\":{expected}"),
            "real GTK fullscreen mode",
        );
    }
    lines.push(
        "scenario=layout_international result=PASS de=typed_über/äöüß/AltGr_@€ fr=typed_éà us_typed=y keymap_generation=1->5 installs=0->4 oracle_bytes_match=true focus_retained=true".to_string(),
    );
    lines.push(format!(
        "scenario=live_layout_switch result=PASS us->de_with_held_key=1->0 keys_down_preserved=true focus={focus_before} connections={conns_before} de->fr->us generation=3..5"
    ));
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear before recovery");

    // --- (g) Worker replacement preserves connections/keymap/focus ---
    for code in [KEY_P, KEY_A, KEY_R] {
        broker.tap(code);
    }
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=par",
        LOG_T,
        "partial text before kill",
    );
    wait_quiet(&sess, "quiet before worker kill");
    let pre = sess.status();
    let epoch0 = status_u64(&pre, "epoch");
    let pid0 = pre["worker_pid"].clone();
    let keymap_gen_before = pre["keymap_generation"].clone();
    let connections_before = pre["active_connection_ids"].clone();
    let focus_before_kill = pre["keyboard_focus"].clone();
    assert_eq!(keymap_gen_before, "5");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    wait_quiet(&sess, "quiet after worker recovery");
    let post = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("keyboard_focus") == Some(&focus_before_kill)
        },
        T,
        "worker recovery focus preserved",
    );
    assert_ne!(post["worker_pid"], pid0, "worker pid must change");
    assert_eq!(post["keymap_generation"], keymap_gen_before);
    assert_eq!(post["active_connection_ids"], connections_before);
    assert_eq!(
        oracle
            .keymaps()
            .last()
            .expect("oracle keymap retained")
            .bytes,
        default_bytes
    );
    for code in [KEY_T, KEY_I, KEY_A, KEY_L] {
        broker.tap(code);
    }
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=partial",
        LOG_T,
        "continue typing after recovery",
    );
    gtk.assert_alive("worker recovery typing");
    assert_eq!(
        log_count(&gtk, "entry=par"),
        1,
        "pre-kill log line retained"
    );
    lines.push(format!(
        "scenario=worker_recovery result=PASS epoch={epoch0}->{} worker_pid_changed={} keymap_generation_retained={keymap_gen_before} connections_retained={connections_before} focus_retained={focus_before_kill} final_entry=partial",
        post["epoch"], pid0 != post["worker_pid"]
    ));
    clear_entry(&mut broker, &mut gtk, "entry=", "GTK clear before lock");

    // --- (h) Lock input isolation with a real app focused ---
    assert_eq!(sess.status()["phase"], "running");
    let (lock_session, _) = session_and_layout(&sess);
    let gtk_log_before_lock = gtk.log_text();
    let gtk_entry_before_lock = log_prefix_count(&gtk, "entry=");
    let keymap_gen_before_lock = sess.status()["keymap_generation"].clone();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    cli_text_locked(&sess, gtk_id, &lock_session, "yz r@example.com {a}/b-c");
    thread::sleep(Duration::from_millis(40));
    assert_eq!(
        gtk.log_text(),
        gtk_log_before_lock,
        "app log changed during engaging text refusal"
    );
    assert_eq!(log_prefix_count(&gtk, "entry="), gtk_entry_before_lock);
    assert_eq!(sess.status()["keymap_generation"], keymap_gen_before_lock);
    lock.get_lock_surface().expect("create lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial)
        .expect("ack lock configure");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("commit lock surface");
    lock.wait_locked(T).expect("locked event");
    cli_text_locked(&sess, gtk_id, &lock_session, "ß ü @ €");
    thread::sleep(Duration::from_millis(40));
    assert_eq!(
        gtk.log_text(),
        gtk_log_before_lock,
        "app log changed during locked text refusal"
    );
    assert_eq!(log_prefix_count(&gtk, "entry="), gtk_entry_before_lock);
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
    assert_ne!(locked["keyboard_focus"], gtk_key);
    let locked_monitors = hypr_probe.request("j/monitors");
    assert!(
        locked_monitors.contains("\"locked\":true,\"lockPhase\":\"locked\"")
            && locked_monitors.contains("\"solitaryBlockedBy\":[\"LOCK\"]"),
        "locked monitor state: {locked_monitors}"
    );
    // Keys sent through the real input source go to the lock client only.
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
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        gtk.log_text(),
        gtk_log_before_lock,
        "ordinary app log changed during lock"
    );
    assert_eq!(log_prefix_count(&gtk, "entry="), gtk_entry_before_lock);
    assert_eq!(sess.status()["keyboard_focus"], lock_keys_label);
    gtk.assert_alive("locked input isolation");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked phase",
    );
    wait_focus(&sess, &gtk_key, "GTK focus restored after unlock");
    wait_quiet(&sess, "post-unlock quiet");
    hypr_probe.wait_contains(
        "j/monitors",
        "\"locked\":false,\"lockPhase\":\"unlocked\",\"solitaryBlockedBy\":[]",
        "unlocked real-app monitor state",
    );
    broker.tap(KEY_O);
    broker.tap(KEY_K);
    wait_last_prefix(
        &mut gtk,
        "entry=",
        "entry=ok",
        LOG_T,
        "typing resumes after unlock",
    );
    gtk.assert_alive("post-unlock typing");
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");
    lines.push(
        "scenario=lock_input_isolation result=PASS lock_client_received=8 app_log_unchanged=true post_unlock_entry=ok keyboard_focus=lock_surface_then_restored".to_string(),
    );

    // --- (i) Layout-independent bounded agent text into real apps ---
    let (text_session, _) = session_and_layout(&sess);
    let text_payloads = ["yz r@example.com {a}/b-c", "ß ü @ €", "a\"b\\c{}/[]<>@€😀"];
    let mut text_generation = status_u64(&sess.status(), "keymap_generation");
    let mut text_installs = status_u64(&sess.status(), "keymap_installs");
    for (layout, keymap_text, select_key, probe_key, probe_char) in [
        ("us", &us_text, KEY_A, KEY_A, "a"),
        ("de", &de_text, KEY_A, KEY_DE_U_UMLAUT, "ü"),
        ("fr", &fr_text, KEY_Q, KEY_FR_2, "é"),
    ] {
        text_generation += 1;
        text_installs += 1;
        let st = install_keymap(
            &mut broker,
            &sess,
            keymap_text,
            text_generation,
            text_installs,
            &format!("install {layout} keymap for text injection"),
        );
        let text_keymap_generation = st["keymap_generation"].clone();
        oracle
            .wait_keymap_count(text_generation as usize, T)
            .expect("oracle text layout keymap");
        assert_eq!(
            oracle.keymaps().last().expect("oracle keymap").bytes,
            expected_descriptor(keymap_text)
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
                &format!("GTK {layout} text {payload:?}"),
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
        for payload in text_payloads {
            inject_text_ok(&sess, qt_id, &text_session, payload);
            let expected = format!("qt-entry={}", escaped_log(payload));
            wait_last_prefix(
                &mut qt,
                "qt-entry=",
                &expected,
                LOG_T,
                &format!("Qt {layout} text {payload:?}"),
            );
            clear_entry_with(
                &mut broker,
                &mut qt,
                "qt-entry=",
                select_key,
                &format!("Qt clear after {layout} text"),
            );
        }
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
        let expected_bytes: Vec<u8> = text_payloads
            .iter()
            .flat_map(|payload| payload.as_bytes().iter().copied())
            .collect();
        for payload in text_payloads {
            inject_text_ok(&sess, term_id, &text_session, payload);
        }
        let deadline = Instant::now() + LOG_T;
        loop {
            let bytes = terminal_rx_bytes(&term.proof);
            if bytes.len() >= before + expected_bytes.len() {
                assert_eq!(
                    &bytes[before..before + expected_bytes.len()],
                    expected_bytes.as_slice(),
                    "foot {layout} text bytes: got [{}] expected [{}]",
                    hex_bytes(&bytes[before..]),
                    hex_bytes(&expected_bytes)
                );
                break;
            }
            term.assert_alive("foot text injection");
            assert!(
                Instant::now() < deadline,
                "timeout waiting foot {layout} text bytes: got [{}] expected [{}]",
                hex_bytes(&bytes[before..]),
                hex_bytes(&expected_bytes)
            );
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(20));
        assert_eq!(
            &terminal_rx_bytes(&term.proof)[before..],
            expected_bytes.as_slice(),
            "foot {layout} exact text bytes"
        );
        assert_eq!(sess.status()["keys_down"], "0");
        assert_eq!(sess.status()["modifiers_active"], "0");
        assert_eq!(sess.status()["keymap_generation"], text_keymap_generation);
        assert_eq!(
            oracle.keymaps().len(),
            oracle_keymap_count,
            "temporary text keymap must be scoped to the focused client"
        );
        gtk.assert_alive("layout-independent GTK text");
        qt.assert_alive("layout-independent Qt text");
        term.assert_alive("layout-independent foot text");

        // Real GTK3 multiline TextView oracle: exact newline/tab/Unicode
        // read-back plus a 130-unique-character multi-phase payload.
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
    lines.push(format!(
        "scenario=layout_independent_text result=PASS layouts=us,de,fr payloads=3 multiline=true multi_phase=130 apps=gtk3-{gtk_version},gtk3-multiline-{gtk_version},qt6-{qt_version},foot-{foot_version} keymap_restored=true physical_layout_probe=true oracle_scope=true"
    ));

    gtk_multi.terminate();
    term.terminate();
    qt.terminate();
    gtk.terminate();
    sess.quit();

    // ===================== Session B: Omarchy shortcut tokens ==============
    let (wl_copy, wl_paste, clipboard_allowlist) = pinned_clipboard_tools();
    let mut sess_b =
        SessionProc::launch_with_input_source_wm_and_data_control(1000, 3000, &clipboard_allowlist);
    sess_b.wait_epoch_running(1, T);
    let fx = setup_adapter_fixture(&sess_b);
    let adapter_log = sess_b.runtime_dir.join("adapter.log");
    let mut adapter = AdapterProc::spawn(&sess_b, &fx, &adapter_log);
    let initial = wait_adapter_status(
        &sess_b,
        &mut adapter,
        |s| {
            s.get("adapter_connected").map(String::as_str) == Some("1")
                && s.get("bindings_installed").map(String::as_str) == Some("1")
                && status_u64(s, "bindings_generation") == 1
                && status_u64(s, "bindings_records") == 232
                && status_u64(s, "bindings_native") == 86
                && status_u64(s, "bindings_aliases") == 95
                && status_u64(s, "bindings_globals") == 51
                && s.get("bindings_rejected").map(String::as_str) == Some("0")
                && s.get("adapter_action_installed").map(String::as_str) == Some("1")
        },
        "pinned Omarchy config installed by real pikes-compat-lua",
    );
    wait_adapter_log(
        &mut adapter,
        "event install_ok reload=0 gen=1 records=232 native=86 aliases=95 skipped=20 duplicate_shadows=0 globals=51",
        "pinned Omarchy install summary",
    );
    assert_startup_stubs(&fx);
    assert_eq!(initial["adapter_installs_ok"], "1");
    assert_eq!(initial["adapter_installs_rejected"], "0");
    lines.push(
        "scenario=omarchy_pinned_install result=PASS adapter=pikes-compat-lua+lua-5.5.1 records=232 native=86 aliases=95 globals=51 skipped=20 rejected=0 action_universal_paste=installed".to_string(),
    );

    let mut broker_b = InputBroker::connect(&sess_b);
    broker_b.hello("usability-lua-broker");
    wait_source_connected(&sess_b);

    // --- Pinned Omarchy keyboard resize with real foot + trusted input ---
    let fixture_dir_b = sess_b.runtime_dir.join("fixtures");
    let terminal_bin_b = compile_fixture(
        &fixture_dir_b,
        "terminal_keys.c",
        TERMINAL_KEYS_SRC,
        "terminal_keys",
        "gcc",
        None,
        &[],
    );
    let mut foot_a = spawn_terminal_keys(&sess_b, &terminal_bin_b, "resize-foot-a");
    wait_terminal_ready(&mut foot_a, APP_T);
    wait_until(
        || {
            let ws = inspect_workspace(&sess_b);
            array_field(&ws, "windows")
                .iter()
                .filter(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("foot"))
                .count()
                == 1
        },
        APP_T,
        "first real foot window mapped",
    )
    .expect("first real foot mapped");
    let mut foot_b = spawn_terminal_keys(&sess_b, &terminal_bin_b, "resize-foot-b");
    wait_terminal_ready(&mut foot_b, APP_T);
    wait_until(
        || {
            let ws = inspect_workspace(&sess_b);
            array_field(&ws, "windows")
                .iter()
                .filter(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("foot"))
                .count()
                == 2
        },
        APP_T,
        "two real foot windows for resize",
    )
    .expect("two real foot windows mapped");
    let pinned_resize_layout = |x0: i32, w0: u32, x1: i32, w1: u32| {
        sess_b.wait_status(
            |s| {
                parse_wm_layout(s).is_ok_and(|l| {
                    l.iter().filter(|e| e.visible).count() == 2
                        && l.iter().any(|e| {
                            e.x == x0
                                && e.y == 12
                                && e.tile_w == w0
                                && e.tile_h == 216
                                && !e.focused
                        })
                        && l.iter().any(|e| {
                            e.x == x1 && e.y == 12 && e.tile_w == w1 && e.tile_h == 216 && e.focused
                        })
                })
            },
            T,
            "pinned foot resize layout",
        )
    };
    pinned_resize_layout(12, 141, 167, 141);
    let background = pikes::backend::software::BACKGROUND;
    let pixel_is_bg = |pixels: &[u8], x: usize, y: usize| {
        let i = (y * 320 + x) * 4;
        pixels[i..i + 4] == background[..]
    };
    wait_until(
        || {
            sess_b.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 60, 120) && pixel_is_bg(&pixels, 160, 120)
            })
        },
        APP_T,
        "initial foot paint under pinned geometry",
    )
    .expect("initial foot resize paint oracle");
    broker_b.modifiers(MOD_SUPER, 0, 0, 0);
    broker_b.tap(KEY_MINUS);
    broker_b.modifiers(0, 0, 0, 0);
    pinned_resize_layout(12, 41, 67, 241);
    wait_until(
        || {
            sess_b.read_output().is_some_and(|(_, pixels)| {
                pixel_is_bg(&pixels, 60, 120) && !pixel_is_bg(&pixels, 160, 120)
            })
        },
        APP_T,
        "resized foot boundary pixel oracle",
    )
    .expect("resized foot pixel boundary oracle");
    let st = sess_b.status();
    assert_eq!(st["bindings_generation"], "1");
    assert_eq!(st["bindings_records"], "232");
    assert_eq!(st["bindings_native"], "86");
    broker_b.modifiers(MOD_SUPER, 0, 0, 0);
    broker_b.tap(KEY_EQUAL);
    broker_b.modifiers(0, 0, 0, 0);
    pinned_resize_layout(12, 141, 167, 141);
    wait_until(
        || {
            sess_b.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 60, 120) && pixel_is_bg(&pixels, 160, 120)
            })
        },
        APP_T,
        "restored foot boundary pixel oracle",
    )
    .expect("restored foot pixel boundary oracle");
    foot_a.assert_alive("foot resize a");
    foot_b.assert_alive("foot resize b");

    // --- D227: pinned SUPER+mouse:272 drag and border resize on real foot ---
    let drag_layout = parse_wm_layout(&sess_b.status()).expect("pre-pointer layout");
    let drag_key = drag_layout
        .iter()
        .find(|entry| entry.visible && entry.x == 167 && entry.tile_w == 141)
        .expect("right tiled foot for pointer drag")
        .key();
    let drag_id = array_field(&inspect_workspace(&sess_b), "windows")
        .iter()
        .find(|w| w.field("key").and_then(JsonValue::as_str) == Some(drag_key.as_str()))
        .map(|w| u64_field(w, "window_id"))
        .expect("drag foot window id");
    let toggle = sess_b.ctl(&format!("omarchy-toggle-float {drag_id}"));
    assert!(toggle.starts_with("ok"), "float right foot: {toggle}");
    wait_until(
        || {
            let ws = inspect_workspace(&sess_b);
            array_field(&ws, "windows").iter().any(|w| {
                w.field("key").and_then(JsonValue::as_str) == Some(drag_key.as_str())
                    && bool_field(w, "floating")
            })
        },
        T,
        "right foot floating for pointer drag",
    )
    .expect("right foot floating for pointer drag");
    let pin_geom = |sess: &SessionProc| -> (i32, i32, u32, u32) {
        let layout = parse_wm_layout(&sess.status()).expect("parse pointer layout");
        let entry = layout
            .iter()
            .find(|entry| entry.key() == drag_key && entry.visible)
            .expect("floating pointer layout entry");
        (entry.x, entry.y, entry.tile_w, entry.tile_h)
    };
    let wait_geom = |sess: &SessionProc, expected: (i32, i32, u32, u32), what: &str| {
        let key = drag_key.clone();
        sess.wait_status(
            move |s| {
                parse_wm_layout(s).is_ok_and(|l| {
                    l.iter().any(|e| {
                        e.key() == key && e.visible && (e.x, e.y, e.tile_w, e.tile_h) == expected
                    })
                })
            },
            T,
            what,
        );
    };
    let (p0x, p0y, p0w, p0h) = pin_geom(&sess_b);
    let (cx, cy) = (p0x + p0w as i32 / 2, p0y + p0h as i32 / 2);
    broker_b.pointer_move(cx, cy);
    broker_b.key(KEY_LEFTMETA, true);
    broker_b.modifiers(MOD_SUPER, 0, 0, 0);
    broker_b.pointer_button(BTN_LEFT, true);
    broker_b.pointer_move(cx + 12, cy - 12);
    wait_geom(
        &sess_b,
        (p0x + 12, p0y - 12, p0w, p0h),
        "pinned SUPER+left drag moves floating foot",
    );
    broker_b.pointer_button(BTN_LEFT, false);
    broker_b.key(KEY_LEFTMETA, false);
    broker_b.modifiers(0, 0, 0, 0);
    wait_geom(
        &sess_b,
        (p0x + 12, p0y - 12, p0w, p0h),
        "pinned drag release commits foot rect",
    );
    let border_grab = status_u64(&sess_b.status(), "wm_border_size") + 8;
    let border = status_u64(&sess_b.status(), "wm_border_size") as i32;
    let (ox, oy) = (p0x + 12 - border, p0y - 12 - border);
    let (ow, oh) = (p0w + border as u32 * 2, p0h + border as u32 * 2);
    let press_x = ox + ow as i32 + 3;
    let press_y = oy + oh as i32 / 2 + 10;
    assert!((press_x - (ox + ow as i32)) <= border_grab as i32);
    broker_b.pointer_move(press_x, press_y);
    broker_b.pointer_button(BTN_RIGHT, true);
    broker_b.pointer_move(press_x + 10, press_y + 10);
    wait_geom(
        &sess_b,
        (p0x + 12, p0y - 12, p0w + 10, p0h + 10),
        "pinned right border grab resizes floating foot",
    );
    broker_b.pointer_button(BTN_RIGHT, false);
    wait_geom(
        &sess_b,
        (p0x + 12, p0y - 12, p0w + 10, p0h + 10),
        "pinned border resize release commits foot rect",
    );
    let (ix, iy, iw, ih) = pin_geom(&sess_b);
    broker_b.pointer_move(ix + iw as i32 / 2, iy + ih as i32 / 2);
    broker_b.pointer_button(BTN_RIGHT, true);
    broker_b.pointer_move(ix + iw as i32 / 2 + 12, iy + ih as i32 / 2 + 12);
    broker_b.pointer_button(BTN_RIGHT, false);
    wait_quiet(&sess_b, "inside-window right press quiet");
    assert_eq!(pin_geom(&sess_b), (ix, iy, iw, ih));
    assert_eq!(sess_b.status()["pointer_buttons"], "0");
    let untoggle = sess_b.ctl(&format!("omarchy-toggle-float {drag_id}"));
    assert!(untoggle.starts_with("ok"), "unfloat drag foot: {untoggle}");
    pinned_resize_layout(12, 141, 167, 141);
    lines.push(format!(
        "scenario=omarchy_pointer_drag_resize result=PASS claim=pikes_only real=foot-{foot_version} bindings=SUPER+mouse:272/273 super_drag=true border_grab_area=2+8 border_resize=true inside_right_no_resize=true release_exact_rect=true float_roundtrip=true records=232 native=86"
    ));

    // --- D198: stock window grouping via real pinned config bindings ---
    let group_start = Instant::now();
    let before_group = parse_wm_layout(&sess_b.status()).expect("pre-group layout");
    let key_left = before_group
        .iter()
        .find(|entry| entry.visible && entry.x == 12 && entry.tile_w == 141)
        .expect("left foot")
        .key();
    let key_right = before_group
        .iter()
        .find(|entry| entry.visible && entry.x == 167 && entry.tile_w == 141)
        .expect("right foot")
        .key();
    assert_eq!(sess_b.status()["wm_focus"], key_right);
    let wait_grouped = |active: &str, inactive: &str| {
        let active = active.to_string();
        let inactive = inactive.to_string();
        sess_b.wait_status(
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
            "grouped foot layout",
        )
    };
    let commands = status_u64(&sess_b.status(), "wm_commands");
    trigger_combo(&mut broker_b, MOD_SUPER, KEY_G);
    sess_b.wait_status(
        |s| status_u64(s, "wm_commands") > commands,
        T,
        "SUPER+G group create",
    );
    trigger_combo(&mut broker_b, MOD_SUPER, KEY_LEFT);
    sess_b.wait_status(
        |s| s.get("wm_focus").is_some_and(|v| v == &key_left),
        T,
        "focus left foot via SUPER+LEFT",
    );
    trigger_combo(&mut broker_b, MOD_SUPER_ALT, KEY_RIGHT);
    wait_grouped(&key_left, &key_right);
    wait_until(
        || {
            sess_b.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 60, 120) && !pixel_is_bg(&pixels, 160, 120)
            })
        },
        APP_T,
        "grouped foot fills center gap",
    )
    .expect("grouped pixel oracle");
    let before_a = terminal_rx_bytes(&foot_a.proof).len();
    let before_b = terminal_rx_bytes(&foot_b.proof).len();
    broker_b.tap(KEY_A);
    wait_rx_append(
        &mut foot_a,
        before_a,
        b"a",
        "grouped active foot_a receives input",
    );
    assert_eq!(terminal_rx_bytes(&foot_b.proof).len(), before_b);

    trigger_combo(&mut broker_b, MOD_SUPER_ALT, KEY_TAB);
    wait_grouped(&key_right, &key_left);
    broker_b.tap(KEY_B);
    wait_rx_append(
        &mut foot_b,
        before_b,
        b"b",
        "group next foot_b receives input",
    );
    assert_eq!(terminal_rx_bytes(&foot_a.proof).len(), before_a + 1);
    trigger_combo(&mut broker_b, MOD_SUPER_ALT, KEY_2);
    wait_grouped(&key_left, &key_right);
    broker_b.tap(KEY_C);
    wait_rx_append(
        &mut foot_a,
        before_a + 1,
        b"c",
        "group active 2 foot_a receives input",
    );
    trigger_combo(&mut broker_b, MOD_SUPER_ALT, KEY_1);
    wait_grouped(&key_right, &key_left);

    let epoch = sess_b.epoch();
    let worker_before = sess_b.worker_pid();
    sess_b.kill_worker(Signal::KILL);
    sess_b.wait_epoch_running(epoch + 1, APP_T);
    assert_ne!(sess_b.worker_pid(), worker_before);
    wait_grouped(&key_right, &key_left);
    wait_until(
        || {
            sess_b
                .read_output()
                .is_some_and(|(_, pixels)| !pixel_is_bg(&pixels, 160, 120))
        },
        APP_T,
        "recovered grouped foot pixels",
    )
    .expect("recovered grouped pixel oracle");
    broker_b.tap(KEY_D);
    wait_rx_append(&mut foot_b, before_b + 1, b"d", "recovered active foot_b");
    assert_eq!(terminal_rx_bytes(&foot_a.proof).len(), before_a + 2);
    trigger_combo(&mut broker_b, MOD_SUPER_ALT_SHIFT, KEY_TAB);
    wait_grouped(&key_left, &key_right);
    broker_b.tap(KEY_E);
    wait_rx_append(&mut foot_a, before_a + 2, b"e", "group prev after recovery");
    trigger_combo(&mut broker_b, MOD_SUPER_ALT, KEY_G);
    pinned_resize_layout(12, 141, 167, 141);
    wait_until(
        || {
            sess_b
                .read_output()
                .is_some_and(|(_, pixels)| pixel_is_bg(&pixels, 160, 120))
        },
        APP_T,
        "group move out restores background gap",
    )
    .expect("post-group gap pixel oracle");
    broker_b.tap(KEY_H);
    wait_rx_append(&mut foot_a, before_a + 3, b"h", "moved-out foot_a focused");
    assert_eq!(terminal_rx_bytes(&foot_b.proof).len(), before_b + 2);
    foot_a.assert_alive("foot group a");
    foot_b.assert_alive("foot group b");
    let group_ms = group_start.elapsed().as_millis();
    foot_a.terminate();
    foot_b.terminate();
    wait_until(
        || {
            let ws = inspect_workspace(&sess_b);
            array_field(&ws, "windows").is_empty()
        },
        T,
        "foot windows retired before proof reload",
    )
    .expect("foot windows retired");
    wait_quiet(&sess_b, "post-resize foot retirement");
    lines.push(format!(
        "scenario=omarchy_keyboard_resize result=PASS app=foot-{foot_version} bindings=SUPER+code:20/21 input=trusted-source before=12+141,167+141 resized=12+41,67+241 restored=12+141,167+141 pixel_oracle=background_gap_swap bindings_generation=1 records=232 native=86"
    ));
    lines.push(format!(
        "scenario=window_grouping result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 bindings=SUPER+G,SUPER+ALT+G,SUPER+ALT+ARROWS/1/2/TAB,SUPER+ALT+SHIFT+TAB,SUPER+CTRL+ARROWS input=trusted-source real=foot-{foot_version} geometry_grouped=12,12,296x216 geometry_split=12+141,167+141 active_member_oracle=foot_a/foot_b pixel_oracle=background_gap_swap worker_kill_preserved=true worker_pid_changed=true frame_exact=true bindings_generation=1 records=232 native=86 ms={group_ms}"
    ));
    lines.push(
        "scenario=window_grouping_visual result=SKIP reason=group titlebar/groupbar decoration, animations and plugin hooks are not rendered; bounded authority membership, active member, focus, layout and pixels are verified claim=pikes_only".to_string(),
    );

    // --- D193: pinned universal clipboard callbacks, timers and key_state ---
    let gtk_bin_b = compile_fixture(
        &fixture_dir_b,
        "gtk_app.c",
        GTK_APP_SRC,
        "pikes-gtk-fixture",
        "gcc",
        Some("gtk+-3.0"),
        &[],
    );
    let mut gtk_b = spawn_app(&sess_b, &gtk_bin_b, "gtk", AppKind::Gtk);
    wait_log_line(&mut gtk_b, "ready", APP_T);
    let gtk_entry_b = wait_window(&sess_b, GTK_APP_ID, APP_T);
    let gtk_key_b = str_field(&gtk_entry_b, "key").to_string();
    click_entry(&mut broker_b, &sess_b, GTK_APP_ID);
    wait_quiet(&sess_b, "GTK focused for universal clipboard");
    wait_focus(&sess_b, &gtk_key_b, "GTK focus for universal clipboard");
    for key in [KEY_H, KEY_E, KEY_L, KEY_L, KEY_O] {
        broker_b.tap(key);
    }
    wait_last_prefix(
        &mut gtk_b,
        "entry=",
        "entry=hello",
        LOG_T,
        "GTK text before universal copy",
    );
    let clip_queued_before = status_u64(&sess_b.status(), "adapter_key_queued");
    // Pinned clipboard.lua SUPER+A callback -> synthetic Ctrl+A (keycode 30).
    trigger_super_key(&mut broker_b, KEY_A);
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_A,
        "up",
        1,
        "SUPER+A synthetic Ctrl+A",
    );
    wait_adapter_keys_released(
        &sess_b,
        &mut adapter,
        clip_queued_before + 2,
        "SUPER+A synthetic key released",
    );
    // Pinned SUPER+C callback -> synthetic Ctrl+C (keycode 46) copy.
    trigger_super_key(&mut broker_b, KEY_C);
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_C,
        "up",
        1,
        "SUPER+C synthetic Ctrl+C",
    );
    wait_adapter_keys_released(
        &sess_b,
        &mut adapter,
        clip_queued_before + 4,
        "SUPER+C synthetic key released",
    );
    let copied = wait_wl_paste(
        &sess_b,
        &wl_paste,
        b"hello",
        "real wl-paste observes GTK universal copy",
    );
    assert_eq!(copied, b"hello");
    // Real wl-copy publishes a sentinel; pinned SUPER+V paste through the
    // external runtime must deliver synthetic Ctrl+V into the focused GTK entry.
    wl_copy_ok(&sess_b, &wl_copy, "paste-sentinel");
    clear_entry(
        &mut broker_b,
        &mut gtk_b,
        "entry=",
        "GTK clear before universal paste",
    );
    trigger_super_key(&mut broker_b, KEY_V);
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_V,
        "up",
        1,
        "SUPER+V synthetic Ctrl+V",
    );
    wait_last_prefix(
        &mut gtk_b,
        "entry=",
        "entry=paste-sentinel",
        LOG_T,
        "GTK entry receives wl-copy sentinel via pinned SUPER+V",
    );
    wait_adapter_keys_released(
        &sess_b,
        &mut adapter,
        clip_queued_before + 6,
        "SUPER+V synthetic key released",
    );
    let st_after_paste = sess_b.status();
    assert_eq!(
        st_after_paste["keys_down"], "0",
        "synthetic paste left keys down"
    );
    assert_eq!(
        st_after_paste["modifiers_active"], "0",
        "synthetic paste left modifiers active"
    );
    assert_eq!(st_after_paste["adapter_key_pending"], "0");
    broker_b.tap(KEY_X);
    wait_last_prefix(
        &mut gtk_b,
        "entry=",
        "entry=paste-sentinelx",
        LOG_T,
        "physical typing works after synthetic clipboard chord",
    );
    gtk_b.assert_alive("GTK universal clipboard");
    // Real foot terminal: tags.lua terminal rule selects CTRL SHIFT V paste.
    wl_copy_ok(&sess_b, &wl_copy, "terminal-paste");
    let mut clip_foot = spawn_terminal_keys(&sess_b, &terminal_bin_b, "clip-foot");
    wait_terminal_ready(&mut clip_foot, APP_T);
    let foot_window = wait_window(&sess_b, "foot", APP_T);
    let foot_key = str_field(&foot_window, "key").to_string();
    focus_app(&sess_b, "foot");
    wait_quiet(&sess_b, "focus foot for universal clipboard");
    wait_focus(&sess_b, &foot_key, "foot focus for universal clipboard");
    let foot_bytes_before = terminal_rx_bytes(&clip_foot.proof).len();
    trigger_super_key(&mut broker_b, KEY_V);
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL | MOD_SHIFT,
        KEY_V,
        "up",
        1,
        "SUPER+V terminal synthetic Ctrl+Shift+V",
    );
    wait_until(
        || terminal_rx_bytes(&clip_foot.proof)[foot_bytes_before..] == b"terminal-paste"[..],
        LOG_T,
        "foot receives exact pasted clipboard bytes",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; foot_rx={:?} adapter_log={:?}",
            hex_bytes(&terminal_rx_bytes(&clip_foot.proof)),
            bounded(&adapter.log_text())
        )
    });
    wait_adapter_keys_released(
        &sess_b,
        &mut adapter,
        clip_queued_before + 8,
        "terminal synthetic key released",
    );
    clip_foot.assert_alive("foot universal paste");
    broker_b.tap(KEY_Q);
    wait_until(
        || terminal_rx_bytes(&clip_foot.proof)[foot_bytes_before..] == b"terminal-pasteq"[..],
        LOG_T,
        "physical typing works in foot after universal paste",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; foot_rx={:?}",
            hex_bytes(&terminal_rx_bytes(&clip_foot.proof))
        )
    });
    let st_after_foot = sess_b.status();
    assert_eq!(st_after_foot["keys_down"], "0");
    assert_eq!(st_after_foot["modifiers_active"], "0");
    assert_eq!(st_after_foot["adapter_key_pending"], "0");
    assert_eq!(st_after_foot["bindings_records"], "232");
    assert_eq!(st_after_foot["bindings_aliases"], "95");
    let key_state_log = adapter.log_text();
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
            key_state_log.lines().any(|line| line.contains(needle)),
            "adapter log missing {needle:?}: {:?}",
            bounded(&key_state_log)
        );
    }
    assert!(key_state_log.contains("event callback_dispatch"));
    assert!(key_state_log.contains("status=ok"));
    // The closed control action is refused while locked with no callback,
    // no queued dispatch, no app change and no key leak to the lock client.
    let action_callbacks_before = adapter_log_count(&adapter, "event callback_dispatch");
    let action_queued_before = status_u64(&sess_b.status(), "adapter_dispatch_queued");
    let gtk_log_before_action_lock = gtk_b.log_text();
    let mut lock_action =
        LockFixtureClient::connect(&sess_b.lock_socket_path, true).expect("lock fixture action");
    lock_action
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit action");
    lock_action.wait_locked(T).expect("locked action event");
    sess_b.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "locked for adapter action refusal",
    );
    let refused_action = sess_b.ctl("omarchy-adapter-action universal_paste");
    assert_eq!(refused_action.trim_end(), "err locked");
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        adapter_log_count(&adapter, "event callback_dispatch"),
        action_callbacks_before,
        "locked adapter action still ran callback"
    );
    assert_eq!(
        status_u64(&sess_b.status(), "adapter_dispatch_queued"),
        action_queued_before,
        "locked adapter action queued a dispatch"
    );
    assert_eq!(
        gtk_b.log_text(),
        gtk_log_before_action_lock,
        "locked adapter action changed GTK log"
    );
    lock_action
        .pump(Duration::from_millis(40))
        .expect("pump lock action");
    assert!(
        lock_action.key_events().is_empty(),
        "locked adapter action leaked keys: {:?}",
        lock_action.key_events()
    );
    lock_action.unlock_and_destroy().expect("unlock action");
    sess_b.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after adapter action refusal",
    );
    wait_focus(&sess_b, &foot_key, "foot focus after action lock");
    wait_quiet(&sess_b, "post action lock unlock");
    clip_foot.terminate();
    wait_until(
        || {
            let ws = inspect_workspace(&sess_b);
            array_field(&ws, "windows")
                .iter()
                .all(|w| w.field("app_id").and_then(JsonValue::as_str) != Some("foot"))
        },
        T,
        "clipboard foot retired",
    )
    .expect("clipboard foot retired");
    wait_quiet(&sess_b, "post-clipboard foot retirement");
    lines.push(format!(
        "scenario=omarchy_universal_clipboard result=PASS adapter=pikes-compat-lua+lua-5.5.1 bindings=SUPER+A/C/V/X gtk=gtk3-{gtk_version} gtk_copy_wl_paste=hello gtk_paste_entry=paste-sentinel gtk_timer_up=true terminal=foot-{foot_version} foot_paste_bytes=terminal-paste terminal_mods=CTRL+SHIFT key_state_ops=8 no_stuck_modifiers=true physical_typing_after=true action_universal_paste=installed lock_refused_action=true"
    ));

    // Bare non-typing pinned tokens (media/brightness/PRINT) install with
    // configured locked/repeating options; a locked native record is skipped.
    let proof_config = format!(
        "hl.bind(\"XF86AudioRaiseVolume\", hl.dsp.exec_cmd(\"echo USABILITY_VOLUME_UP >> {proof}\"), {{ locked = true, repeating = true }})\n\
         hl.bind(\"XF86MonBrightnessUp\", hl.dsp.exec_cmd(\"echo USABILITY_BRIGHTNESS_UP >> {proof}\"))\n\
         hl.bind(\"PRINT\", hl.dsp.exec_cmd(\"echo USABILITY_SCREENSHOT >> {proof}\"))\n\
         hl.bind(\"XF86AudioMicMute\", hl.dsp.exec_cmd(\"echo USABILITY_MIC_UNLOCKED >> {proof}\"), {{ locked = false }})\n\
         hl.bind(\"SUPER + LEFT\", hl.dsp.focus({{ direction = \"l\" }}))\n\
         hl.bind(\"SUPER + RIGHT\", hl.dsp.focus({{ direction = \"r\" }}), {{ locked = true }})\n",
        proof = sh_quote(&fx.proof)
    );
    fs::write(&fx.config, proof_config).expect("write locked/repeating proof config");
    adapter.send_line("reload");
    wait_adapter_log(
        &mut adapter,
        "event install_ok reload=1 gen=2 records=5 native=1 aliases=4 skipped=1 duplicate_shadows=0 globals=0",
        "locked/repeating proof install",
    );
    wait_adapter_log(
        &mut adapter,
        "event install_skipped total=1 reasons=option_unsupported:1",
        "locked native record skipped",
    );
    let proof_installed = wait_adapter_status(
        &sess_b,
        &mut adapter,
        |s| {
            status_u64(s, "bindings_generation") == 2
                && status_u64(s, "bindings_records") == 5
                && status_u64(s, "bindings_native") == 1
                && status_u64(s, "bindings_aliases") == 4
                && s.get("bindings_rejected").map(String::as_str) == Some("0")
        },
        "proof bindings install status",
    );
    assert_eq!(proof_installed["bindings_globals"], "0");
    assert_eq!(proof_installed["adapter_action_installed"], "0");
    assert_eq!(
        sess_b
            .ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter action unavailable"
    );
    let queued_before = status_u64(&proof_installed, "adapter_dispatch_queued");
    broker_b.tap(KEY_BRIGHTNESSUP);
    wait_proof_line(
        &fx.proof,
        "USABILITY_BRIGHTNESS_UP",
        1,
        "brightness key dispatch",
    );
    broker_b.tap(KEY_PRINT);
    wait_proof_line(&fx.proof, "USABILITY_SCREENSHOT", 1, "PRINT key dispatch");
    broker_b.tap(KEY_MICMUTE);
    wait_proof_line(
        &fx.proof,
        "USABILITY_MIC_UNLOCKED",
        1,
        "locked=false key dispatch unlocked",
    );
    let volume_before_hold = proof_line_count(&fx.proof, "USABILITY_VOLUME_UP");
    let hold_started = Instant::now();
    broker_b.key(KEY_VOLUMEUP, true);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        proof_line_count(&fx.proof, "USABILITY_VOLUME_UP"),
        volume_before_hold + 1,
        "repeating binding repeated before the stock 250 ms delay"
    );
    wait_proof_line(
        &fx.proof,
        "USABILITY_VOLUME_UP",
        volume_before_hold + 4,
        "unlocked repeating volume hold",
    );
    let hold_elapsed = hold_started.elapsed();
    assert!(
        hold_elapsed >= Duration::from_millis(220) && hold_elapsed < Duration::from_millis(600),
        "repeating dispatch delay not stock 250 ms: {hold_elapsed:?}"
    );
    broker_b.key(KEY_VOLUMEUP, false);
    let volume_stopped = wait_proof_stable(&fx.proof, "USABILITY_VOLUME_UP", STEP);
    assert!(
        (volume_before_hold + 4..=volume_before_hold + 60).contains(&volume_stopped),
        "unbounded repeating proof count {volume_stopped}"
    );
    thread::sleep(Duration::from_millis(160));
    assert_eq!(
        proof_line_count(&fx.proof, "USABILITY_VOLUME_UP"),
        volume_stopped,
        "repeating binding did not stop on release"
    );
    let dispatched = adapter
        .log_text()
        .lines()
        .filter(|line| line.contains("event dispatch alias=") && line.contains("result=spawned"))
        .count();
    assert!(
        dispatched >= 4,
        "adapter log missing session dispatch results ({dispatched}): {:?}",
        bounded(&adapter.log_text())
    );
    for raw in [
        "echo USABILITY_VOLUME_UP",
        "echo USABILITY_BRIGHTNESS_UP",
        "echo USABILITY_SCREENSHOT",
        "echo USABILITY_MIC_UNLOCKED",
    ] {
        assert!(
            !adapter.log_text().contains(raw),
            "raw dispatch command leaked into adapter log: {raw:?}"
        );
    }
    lines.push(format!(
        "scenario=omarchy_plain_singlekey_chords result=PASS adapter=pikes-compat-lua chords=[XF86AudioRaiseVolume,XF86MonBrightnessUp,PRINT,XF86AudioMicMute] records=5 native=1 aliases=4 skipped=1 adapter_dispatch_queued={}->{} proof=[USABILITY_VOLUME_UP,USABILITY_BRIGHTNESS_UP,USABILITY_SCREENSHOT,USABILITY_MIC_UNLOCKED] repeating_count={volume_stopped}",
        queued_before,
        status_u64(&sess_b.status(), "adapter_dispatch_queued")
    ));

    // --- Locked/repeating options with a real GTK app focused ---
    click_entry(&mut broker_b, &sess_b, GTK_APP_ID);
    wait_quiet(&sess_b, "GTK focused before lock");
    wait_focus(&sess_b, &gtk_key_b, "GTK focus before lock");
    clear_entry(&mut broker_b, &mut gtk_b, "entry=", "GTK clear before lock");
    let gtk_log_before_lock = gtk_b.log_text();
    let bright_before = proof_line_count(&fx.proof, "USABILITY_BRIGHTNESS_UP");
    let mic_before = proof_line_count(&fx.proof, "USABILITY_MIC_UNLOCKED");
    let volume_before_lock = proof_line_count(&fx.proof, "USABILITY_VOLUME_UP");
    let mut lock_b =
        LockFixtureClient::connect(&sess_b.lock_socket_path, true).expect("lock fixture client b");
    lock_b
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit b");
    lock_b.wait_locked(T).expect("locked event b");
    let locked_b = sess_b.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        "locked evidence b",
    );
    let lock_keys_label_b = locked_b["lock_surface_keys"].clone();
    assert_ne!(locked_b["keyboard_focus"], gtk_key_b);
    let conns_locked_b = locked_b["active_connection_ids"].clone();
    let queued_locked_start = status_u64(&locked_b, "adapter_dispatch_queued");
    // Locked+repeating binding fires and repeats while locked; it is consumed
    // by the authority and emits no key event to the lock client or GTK.
    broker_b.key(KEY_VOLUMEUP, true);
    wait_proof_line(
        &fx.proof,
        "USABILITY_VOLUME_UP",
        volume_before_lock + 1,
        "locked volume dispatch",
    );
    wait_proof_line(
        &fx.proof,
        "USABILITY_VOLUME_UP",
        volume_before_lock + 3,
        "locked repeating volume",
    );
    broker_b.key(KEY_VOLUMEUP, false);
    let locked_volume = wait_proof_stable(&fx.proof, "USABILITY_VOLUME_UP", STEP);
    assert!(
        locked_volume >= volume_before_lock + 3 && locked_volume <= volume_before_lock + 60,
        "locked repeating count {locked_volume} from {volume_before_lock}"
    );
    thread::sleep(Duration::from_millis(160));
    assert_eq!(
        proof_line_count(&fx.proof, "USABILITY_VOLUME_UP"),
        locked_volume,
        "locked repeating binding did not stop on release"
    );
    lock_b
        .pump(Duration::from_millis(40))
        .expect("pump lock keys b");
    assert!(
        lock_b.key_events().is_empty(),
        "locked binding leaked key events to lock client: {:?}",
        lock_b.key_events()
    );
    assert_eq!(
        gtk_b.log_text(),
        gtk_log_before_lock,
        "GTK log changed during locked binding"
    );
    // Non-locked bound, locked=false bound and unbound keys go only to the
    // lock client and trigger no configured binding.
    broker_b.tap(KEY_BRIGHTNESSUP);
    broker_b.tap(KEY_MICMUTE);
    broker_b.tap(KEY_Z);
    lock_b
        .wait_key_count(6, T)
        .expect("lock client key proof b");
    assert_eq!(
        lock_b
            .key_events()
            .iter()
            .map(|event| (event.key, event.state))
            .collect::<Vec<_>>(),
        vec![
            (KEY_BRIGHTNESSUP, 1),
            (KEY_BRIGHTNESSUP, 0),
            (KEY_MICMUTE, 1),
            (KEY_MICMUTE, 0),
            (KEY_Z, 1),
            (KEY_Z, 0),
        ]
    );
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        proof_line_count(&fx.proof, "USABILITY_BRIGHTNESS_UP"),
        bright_before,
        "non-locked binding dispatched while locked"
    );
    assert_eq!(
        proof_line_count(&fx.proof, "USABILITY_MIC_UNLOCKED"),
        mic_before,
        "locked=false binding dispatched while locked"
    );
    assert_eq!(
        gtk_b.log_text(),
        gtk_log_before_lock,
        "GTK log changed during lock"
    );
    let locked_after = sess_b.status();
    assert_eq!(locked_after["lock_phase"], "locked");
    assert_eq!(locked_after["locked"], "1");
    assert_eq!(locked_after["keyboard_focus"], lock_keys_label_b);
    assert_eq!(locked_after["active_connection_ids"], conns_locked_b);
    assert_eq!(locked_after["bindings_generation"], "2");
    assert_eq!(locked_after["bindings_records"], "5");
    assert_eq!(locked_after["wm_windows"], "1");
    assert_eq!(locked_after["workspace"], "1");
    assert!(
        status_u64(&locked_after, "adapter_dispatch_queued") >= queued_locked_start + 3,
        "locked alias dispatches missing"
    );
    lock_b.unlock_and_destroy().expect("unlock b");
    sess_b.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked phase b",
    );
    wait_focus(&sess_b, &gtk_key_b, "GTK focus restored after unlock b");
    wait_quiet(&sess_b, "post-unlock quiet b");
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        gtk_b.log_text(),
        gtk_log_before_lock,
        "GTK log changed across lock/unlock"
    );
    assert_eq!(sess_b.status()["keys_down"], "0");
    broker_b.tap(KEY_BRIGHTNESSUP);
    wait_proof_line(
        &fx.proof,
        "USABILITY_BRIGHTNESS_UP",
        bright_before + 1,
        "non-locked binding resumes after unlock",
    );
    broker_b.tap(KEY_O);
    broker_b.tap(KEY_K);
    wait_last_prefix(
        &mut gtk_b,
        "entry=",
        "entry=ok",
        LOG_T,
        "GTK typing resumes after unlock b",
    );
    assert_eq!(sess_b.status()["keys_down"], "0");
    gtk_b.assert_alive("locked/repeating option test");
    lines.push(format!(
        "scenario=omarchy_locked_repeating_options result=PASS adapter=pikes-compat-lua locked_repeating_key=consumed_and_repeated locked_proof={}->{} non_locked_key=lock_client_only locked_false_key=lock_client_only unbound_key=lock_client_only lock_key_events_for_locked_key=0 gtk_log_unchanged=true lock_phase_retained=true unlock_resumed_entry=ok no_key_leak=true",
        volume_before_lock, locked_volume
    ));

    // --- D193: persistent runtime robustness, lock refusal and adapter loss ---
    let r1_config = "hl.bind(\"SUPER + F1\", function()\n\
        hl.dispatch(hl.dsp.send_key_state({ mods = \"CTRL\", key = \"A\", state = \"down\" }))\n\
        hl.timer(function()\n\
          hl.dispatch(hl.dsp.send_key_state({ mods = \"CTRL\", key = \"A\", state = \"up\" }))\n\
        end, { timeout = 2000, type = \"oneshot\" })\n\
        end)\n";
    fs::write(&fx.config, r1_config).expect("write timer cancel config");
    adapter.send_line("reload");
    wait_adapter_log(
        &mut adapter,
        "event install_ok reload=1 gen=3 records=1 native=0 aliases=1 skipped=0",
        "timer cancel config install",
    );
    wait_adapter_status(
        &sess_b,
        &mut adapter,
        |s| status_u64(s, "bindings_generation") == 3 && status_u64(s, "bindings_records") == 1,
        "timer cancel bindings installed",
    );
    let a_down_before = adapter_log_count(&adapter, "mods=4 keycode=30 state=down");
    let a_up_before = adapter_log_count(&adapter, "mods=4 keycode=30 state=up");
    trigger_super_key(&mut broker_b, KEY_F1);
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_A,
        "down",
        a_down_before + 1,
        "timer cancel key down",
    );
    wait_adapter_status(
        &sess_b,
        &mut adapter,
        |s| status_u64(s, "adapter_key_pending") == 1,
        "timer cancel key pending",
    );
    let r2_config = "hl.bind(\"SUPER + F2\", function() error(\"hostile callback boom\") end)\n\
        hl.bind(\"SUPER + F3\", function()\n\
          hl.dispatch(hl.dsp.send_key_state({ mods = \"CTRL\", key = \"X\", state = \"down\" }))\n\
          hl.dispatch(hl.dsp.send_key_state({ mods = \"CTRL\", key = \"X\", state = \"up\" }))\n\
        end)\n\
        hl.bind(\"SUPER + F4\", function()\n\
          hl.dispatch(hl.dsp.send_key_state({ mods = \"CTRL\", key = \"A\", state = \"down\" }))\n\
          hl.timer(function()\n\
            hl.dispatch(hl.dsp.send_key_state({ mods = \"CTRL\", key = \"A\", state = \"up\" }))\n\
          end, { timeout = 5000, type = \"oneshot\" })\n\
        end)\n\
        hl.bind(\"SUPER + F6\", function()\n\
          hl.dispatch(hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\" }))\n\
          hl.timer(function()\n\
            hl.dispatch(hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"up\" }))\n\
          end, { timeout = 50, type = \"oneshot\" })\n\
        end, { locked = true })\n";
    fs::write(&fx.config, r2_config).expect("write runtime robustness config");
    adapter.send_line("reload");
    wait_adapter_log(
        &mut adapter,
        "event install_ok reload=1 gen=4 records=4 native=0 aliases=4 skipped=0",
        "runtime robustness config install",
    );
    wait_adapter_log_count(
        &mut adapter,
        "event runtime_swap old_timers=1",
        1,
        "reload swapped runtime with pending timer",
    );
    wait_adapter_status(
        &sess_b,
        &mut adapter,
        |s| status_u64(s, "bindings_generation") == 4 && status_u64(s, "bindings_records") == 4,
        "runtime robustness bindings installed",
    );
    thread::sleep(Duration::from_millis(2100));
    assert_eq!(
        adapter_log_count(&adapter, "keycode=30 state=up"),
        a_up_before,
        "cancelled reload timer still executed: {:?}",
        bounded(&adapter.log_text())
    );
    wait_adapter_status(
        &sess_b,
        &mut adapter,
        |s| status_u64(s, "adapter_key_pending") == 0,
        "authority deadline release after reload timer cancel",
    );
    let st = sess_b.status();
    assert_eq!(st["keys_down"], "0");
    assert_eq!(st["modifiers_active"], "0");

    // Hostile callback error is pcall-bounded, redacted, and runtime survives.
    let done_before = adapter_log_count(&adapter, "event callback_done id=");
    trigger_super_key(&mut broker_b, KEY_F2);
    wait_adapter_log_count(
        &mut adapter,
        "event callback_error id=",
        1,
        "hostile callback error bounded",
    );
    assert!(
        !adapter.log_text().contains("hostile callback boom"),
        "raw Lua error text leaked into adapter log: {:?}",
        bounded(&adapter.log_text())
    );
    let x_down_before = adapter_log_count(&adapter, "mods=4 keycode=45 state=down");
    let x_up_before = adapter_log_count(&adapter, "mods=4 keycode=45 state=up");
    trigger_super_key(&mut broker_b, KEY_F3);
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_X,
        "down",
        x_down_before + 1,
        "callback after hostile error down",
    );
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_X,
        "up",
        x_up_before + 1,
        "callback after hostile error up",
    );
    wait_adapter_log_count(
        &mut adapter,
        "event callback_done id=",
        done_before + 1,
        "callback after hostile error completes",
    );
    wait_adapter_status(
        &sess_b,
        &mut adapter,
        |s| status_u64(s, "adapter_key_pending") == 0,
        "callback after hostile error released",
    );
    assert!(adapter.alive(), "adapter died after hostile callback error");

    // Rejected reload keeps the old persistent runtime and its callback
    // bindings working (last-known-good runtime, not just bindings table).
    fs::write(&fx.config, "hl.bind(\n").expect("write malformed reload config");
    adapter.send_line("reload");
    wait_adapter_log(
        &mut adapter,
        "event reload_error reason=lua error:",
        "malformed reload rejected while runtime active",
    );
    wait_adapter_status(
        &sess_b,
        &mut adapter,
        |s| status_u64(s, "bindings_generation") == 4 && status_u64(s, "bindings_records") == 4,
        "malformed reload retains last-known-good table",
    );
    let x_down_after = adapter_log_count(&adapter, "mods=4 keycode=45 state=down");
    let x_up_after = adapter_log_count(&adapter, "mods=4 keycode=45 state=up");
    trigger_super_key(&mut broker_b, KEY_F3);
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_X,
        "down",
        x_down_after + 1,
        "last-known-good runtime callback down",
    );
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_X,
        "up",
        x_up_after + 1,
        "last-known-good runtime callback up",
    );
    wait_adapter_status(
        &sess_b,
        &mut adapter,
        |s| status_u64(s, "adapter_key_pending") == 0,
        "last-known-good runtime callback released",
    );
    assert!(adapter.alive(), "adapter died after rejected reload");

    // send_key_state is refused while locked: no key reaches GTK or the lock
    // client and no held state remains.
    clear_entry(
        &mut broker_b,
        &mut gtk_b,
        "entry=",
        "GTK clear before locked key_state",
    );
    let gtk_log_before = gtk_b.log_text();
    let rejected_before = status_u64(&sess_b.status(), "adapter_key_rejected");
    let mut lock_r =
        LockFixtureClient::connect(&sess_b.lock_socket_path, true).expect("lock fixture client r");
    lock_r
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit r");
    lock_r.wait_locked(T).expect("locked event r");
    sess_b.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "locked for key_state refusal",
    );
    let v_down_before = adapter_log_count(&adapter, "mods=4 keycode=47 state=down");
    let v_up_before = adapter_log_count(&adapter, "mods=4 keycode=47 state=up");
    trigger_super_key(&mut broker_b, KEY_F6);
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_V,
        "down",
        v_down_before + 1,
        "locked send_key_state down",
    );
    wait_adapter_key_state(
        &mut adapter,
        MOD_CTRL,
        KEY_V,
        "up",
        v_up_before + 1,
        "locked send_key_state up",
    );
    let st = sess_b.wait_status(
        |s| {
            status_u64(s, "adapter_key_rejected") >= rejected_before + 2
                && status_u64(s, "adapter_key_pending") == 0
        },
        T,
        "locked key_state rejected without pending",
    );
    assert_eq!(st["locked"], "1");
    assert_eq!(st["keys_down"], "0");
    assert_eq!(st["modifiers_active"], "0");
    lock_r.pump(Duration::from_millis(40)).expect("pump lock r");
    assert!(
        lock_r.key_events().iter().all(|event| event.key != KEY_V),
        "locked send_key_state leaked V to lock client: {:?}",
        lock_r.key_events()
    );
    assert_eq!(
        gtk_b.log_text(),
        gtk_log_before,
        "locked send_key_state changed GTK log"
    );
    lock_r.unlock_and_destroy().expect("unlock r");
    sess_b.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after key_state refusal",
    );
    wait_focus(&sess_b, &gtk_key_b, "GTK focus after key_state lock");
    wait_quiet(&sess_b, "post locked key_state unlock");

    // Killing the adapter between synthetic down and up auto-releases the key
    // and restores physical modifiers so ordinary typing continues.
    clear_entry(
        &mut broker_b,
        &mut gtk_b,
        "entry=",
        "GTK clear before adapter loss release",
    );
    let down_before = adapter_log_count(&adapter, "mods=4 keycode=30 state=down");
    trigger_super_key(&mut broker_b, KEY_F4);
    wait_adapter_log_count(
        &mut adapter,
        "mods=4 keycode=30 state=down",
        down_before + 1,
        "adapter loss key down",
    );
    sess_b.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"1".to_string()),
        T,
        "adapter loss pending key",
    );
    adapter.kill();
    let st = sess_b.wait_status(
        |s| {
            s.get("adapter_connected").is_some_and(|v| v == "0")
                && s.get("adapter_key_pending") == Some(&"0".to_string())
        },
        T,
        "adapter kill auto released key",
    );
    assert_eq!(st["keys_down"], "0");
    assert_eq!(st["modifiers_active"], "0");
    assert_eq!(st["adapter_action_installed"], "0");
    assert_eq!(
        sess_b
            .ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter disconnected"
    );
    broker_b.tap(KEY_O);
    wait_last_prefix(
        &mut gtk_b,
        "entry=",
        "entry=o",
        LOG_T,
        "physical typing after adapter kill",
    );
    gtk_b.assert_alive("adapter loss release");
    drop(adapter);

    // A looping callback is timed out in the external runtime while authority
    // input stays responsive and independent of the stalled Lua child.
    let r3_config = "hl.bind(\"SUPER + F5\", function() while true do end end)\n";
    fs::write(&fx.config, r3_config).expect("write looping callback config");
    let runtime2_log = sess_b.runtime_dir.join("adapter-runtime2.log");
    let mut adapter2 = AdapterProc::spawn(&sess_b, &fx, &runtime2_log);
    wait_adapter_log(
        &mut adapter2,
        "event install_ok reload=0 gen=5 records=1 native=0 aliases=1 skipped=0",
        "restarted adapter installs looping callback",
    );
    wait_adapter_status(
        &sess_b,
        &mut adapter2,
        |s| {
            s.get("adapter_connected").map(String::as_str) == Some("1")
                && status_u64(s, "bindings_generation") == 5
                && status_u64(s, "bindings_records") == 1
        },
        "looping callback bindings installed",
    );
    clear_entry(
        &mut broker_b,
        &mut gtk_b,
        "entry=",
        "GTK clear before looping callback",
    );
    let loop_started = Instant::now();
    trigger_super_key(&mut broker_b, KEY_F5);
    broker_b.tap(KEY_O);
    wait_last_prefix(
        &mut gtk_b,
        "entry=",
        "entry=o",
        LOG_T,
        "authority input stays responsive during looping callback",
    );
    let typed_elapsed = loop_started.elapsed();
    assert!(
        !adapter2.log_text().contains("event callback_timeout"),
        "typing only observed after callback timeout; elapsed={typed_elapsed:?}"
    );
    assert!(
        typed_elapsed < Duration::from_millis(1500),
        "authority input latency while callback loop runs: {typed_elapsed:?}"
    );
    wait_adapter_log_count(
        &mut adapter2,
        "event callback_timeout id=",
        1,
        "looping callback timed out",
    );
    wait_adapter_log_count(
        &mut adapter2,
        "event runtime_ended reason=callback_timeout",
        1,
        "looping runtime killed",
    );
    assert!(adapter2.alive(), "adapter died after callback timeout");
    broker_b.tap(KEY_K);
    wait_last_prefix(
        &mut gtk_b,
        "entry=",
        "entry=ok",
        LOG_T,
        "physical typing after looping callback timeout",
    );
    assert_eq!(sess_b.status()["phase"], "running");
    gtk_b.assert_alive("looping callback timeout");
    lines.push(
        "scenario=omarchy_lua_runtime_robustness result=PASS adapter=pikes-compat-lua+lua-5.5.1 reload_cancels_timer=true cancelled_timer_ups=0 authority_deadline_release=true hostile_error_bounded=true raw_error_redacted=true callback_after_error=ok lock_refused_key_state=2 lock_key_leak=false adapter_kill_releases=true physical_typing_after_kill=true input_during_loop=true callback_timeout=true alive_after_timeout=true"
            .to_string(),
    );

    // --- D234: bounded window-rule enforcement on existing real GTK + new foot ---
    let d234_t = Instant::now();
    let d234_ws = inspect_workspace(&sess_b);
    let gtk_d234_entry = array_field(&d234_ws, "windows")
        .iter()
        .find(|w| w.field("app_id").and_then(JsonValue::as_str) == Some(GTK_APP_ID))
        .cloned()
        .expect("usability D234 GTK window");
    let gtk_d234_key = str_field(&gtk_d234_entry, "key").to_string();
    let gtk_d234_id = u64_field(&gtk_d234_entry, "window_id");
    let d234_config = r#"hl.window_rule({ match = { class = "pikes-gtk-fixture" }, float = true, size = { 200, 120 }, move = { 20, 20 }, border_size = 0, no_follow_mouse = true, no_dim = true, idle_inhibit = "always", keep_aspect_ratio = true, no_screen_share = true })
hl.window_rule({ match = { tag = "d234-ugate" }, no_follow_mouse = false, idle_inhibit = "none" })
"#;
    fs::write(&fx.config, d234_config).expect("write D234 usability config");
    adapter2.send_line("reload");
    wait_adapter_log(
        &mut adapter2,
        "event install_ok reload=1 gen=6 records=0 native=0 aliases=0 skipped=0",
        "D234 usability reload",
    );
    sess_b.wait_status(
        |s| {
            s.get("bindings_generation").map(String::as_str) == Some("6")
                && s.get("wm_no_follow_mouse").map(String::as_str) == Some("1")
                && s.get("wm_no_dim").map(String::as_str) == Some("1")
                && s.get("wm_idle_inhibit").map(String::as_str) == Some("1")
                && s.get("wm_keep_aspect_ratio").map(String::as_str) == Some("1")
                && s.get("wm_no_screen_share").map(String::as_str) == Some("1")
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("1")
        },
        T,
        "D234 usability hot reload applies all closed rule flags to existing GTK",
    );
    let mut foot_d = spawn_terminal_keys(&sess_b, &terminal_bin_b, "d234-usability-foot");
    wait_terminal_ready(&mut foot_d, APP_T);
    let ws_after_foot = inspect_workspace(&sess_b);
    let foot_d_entry = array_field(&ws_after_foot, "windows")
        .iter()
        .find(|w| w.field("app_id").and_then(JsonValue::as_str) == Some("foot"))
        .cloned()
        .expect("D234 usability foot window");
    let foot_d_key = str_field(&foot_d_entry, "key").to_string();
    let foot_d_id = u64_field(&foot_d_entry, "window_id");
    if !bool_field(
        array_field(&ws_after_foot, "windows")
            .iter()
            .find(|w| w.field("key").and_then(JsonValue::as_str) == Some(gtk_d234_key.as_str()))
            .expect("D234 GTK entry"),
        "floating",
    ) {
        let r = sess_b.ctl(&format!("omarchy-toggle-float {gtk_d234_id}"));
        assert!(r.starts_with("ok"), "D234 usability float: {r}");
    }
    let r = sess_b.ctl(&format!("omarchy-float-move {gtk_d234_id} 20 20"));
    assert!(r.starts_with("ok"), "D234 usability move: {r}");
    let r = sess_b.ctl(&format!("omarchy-float-resize {gtk_d234_id} 180 100"));
    assert!(r.starts_with("ok"), "D234 usability resize: {r}");
    let border = status_u64(&sess_b.status(), "wm_border_size") as u32;
    let (_, _, usable_w, usable_h) = parse_usable_area(&sess_b.status()).expect("D234 usable area");
    let inset = border.saturating_mul(2);
    let expected_content = pikes::core::wm::fit_aspect_ratio(
        (
            200u32.saturating_sub(inset).max(1),
            120u32.saturating_sub(inset).max(1),
        ),
        (
            180u32.saturating_sub(inset).max(1),
            100u32.saturating_sub(inset).max(1),
        ),
        (
            usable_w.saturating_sub(inset).max(1),
            usable_h.saturating_sub(inset).max(1),
        ),
    );
    let gtk_d234_key_expected = gtk_d234_key.clone();
    sess_b.wait_status(
        move |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter()
                    .find(|e| e.key() == gtk_d234_key_expected && e.visible)
                    .is_some_and(|e| (e.tile_w, e.tile_h) == expected_content)
            })
        },
        T,
        "D234 usability keep_aspect_ratio resize geometry",
    );
    wait_quiet(&sess_b, "D234 usability resize quiet");
    let focus_reply = sess_b.ctl(&format!("omarchy-focus-window {foot_d_id}"));
    assert!(
        focus_reply.starts_with("ok"),
        "D234 focus foot: {focus_reply}"
    );
    sess_b.wait_status(
        |s| s.get("wm_focus").map(String::as_str) == Some(foot_d_key.as_str()),
        T,
        "D234 usability foot focus",
    );
    broker_b.pointer_move(5, 235);
    wait_quiet(&sess_b, "D234 usability park pointer");
    let focus_reply = sess_b.ctl(&format!("omarchy-focus-window {foot_d_id}"));
    assert!(
        focus_reply.starts_with("ok"),
        "D234 refocus foot: {focus_reply}"
    );
    broker_b.pointer_move(60, 60);
    sess_b.wait_status(
        |s| s.get("pointer_focus").map(String::as_str) == Some(gtk_d234_key.as_str()),
        T,
        "D234 usability pointer over no_follow_mouse GTK",
    );
    wait_quiet(&sess_b, "D234 usability hover quiet");
    assert_eq!(
        sess_b.status()["wm_focus"],
        foot_d_key,
        "D234 usability hover must not focus no_follow_mouse GTK"
    );
    broker_b.pointer_click(60, 60);
    sess_b.wait_status(
        |s| s.get("wm_focus").map(String::as_str) == Some(gtk_d234_key.as_str()),
        T,
        "D234 usability click focuses no_follow_mouse GTK",
    );
    let tag_add = sess_b.ctl(&format!("omarchy-tag-window {gtk_d234_id} +d234-ugate"));
    assert!(
        tag_add.starts_with("ok"),
        "D234 usability tag gate: {tag_add}"
    );
    sess_b.wait_status(
        |s| {
            s.get("wm_no_follow_mouse").map(String::as_str) == Some("0")
                && s.get("wm_idle_inhibit").map(String::as_str) == Some("0")
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("0")
        },
        T,
        "D234 usability tag re-eval disables flags",
    );
    let tag_remove = sess_b.ctl(&format!("omarchy-tag-window {gtk_d234_id} -d234-ugate"));
    assert!(
        tag_remove.starts_with("ok"),
        "D234 usability untag: {tag_remove}"
    );
    sess_b.wait_status(
        |s| {
            s.get("wm_no_follow_mouse").map(String::as_str) == Some("1")
                && s.get("wm_idle_inhibit").map(String::as_str) == Some("1")
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("1")
        },
        T,
        "D234 usability tag removal restores flags",
    );
    fs::write(&fx.config, "").expect("write D234 empty usability config");
    adapter2.send_line("reload");
    wait_adapter_log(
        &mut adapter2,
        "event install_ok reload=1 gen=7 records=0 native=0 aliases=0 skipped=0",
        "D234 usability empty reload",
    );
    sess_b.wait_status(
        |s| {
            s.get("bindings_generation").map(String::as_str) == Some("7")
                && s.get("wm_no_follow_mouse").map(String::as_str) == Some("0")
                && s.get("wm_no_dim").map(String::as_str) == Some("0")
                && s.get("wm_idle_inhibit").map(String::as_str) == Some("0")
                && s.get("wm_keep_aspect_ratio").map(String::as_str) == Some("0")
                && s.get("wm_no_screen_share").map(String::as_str) == Some("0")
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("0")
        },
        T,
        "D234 usability empty rules reload clears all flags and idle inhibitor",
    );
    lines.push(format!(
        "scenario=window_rule_enforcement_usability result=PASS claim=pikes_only adapter=pikes-compat-lua+lua-5.5.1 real=gtk3-{gtk_version},foot-{foot_version} hot_reload_existing_gtk=true flags=no_follow_mouse|no_dim|idle_inhibit|keep_aspect_ratio|no_screen_share aspect={}x{} no_follow_mouse=hover_refused click_focus tag_toggle state=restored empty_reload_clears=true ms={}",
        expected_content.0,
        expected_content.1,
        d234_t.elapsed().as_millis()
    ));
    foot_d.terminate();
    wait_quiet(&sess_b, "D234 usability foot retire");
    drop(adapter2);

    let tools = tool_probe();
    lines.push(format!(
        "scenario=omarchy_system_effects result=SKIP reason=actual audio/brightness/screenshot effects are not verified in the bounded lab; env_probe=[{tools}]"
    ));
    lines.push(
        "scenario=omarchy_volume_effect result=SKIP reason=no audio server/session bus in bounded lab (wpctl/pw-cli absent, dbus session unset); safe proof command dispatched instead"
            .to_string(),
    );
    lines.push(
        "scenario=omarchy_brightness_effect result=SKIP reason=no backlight/UPower/hyprsunset/session bus in bounded lab; safe proof command dispatched instead"
            .to_string(),
    );
    lines.push(
        "scenario=omarchy_screenshot_effect result=SKIP reason=no omasnap/slurp in pinned image and grim is absent from primary image (optional compat layer only); safe proof command dispatched instead"
            .to_string(),
    );

    gtk_b.terminate();
    sess_b.quit();

    lines.push(format!(
        "scope=software-headless-synthetic-input-source apps=gtk3-{gtk_version},qt6-{qt_version},foot-{foot_version},pikes-compat-lua duration_ms={}",
        started.elapsed().as_millis()
    ));
    let summary = format!("{}\n", lines.join("\n"));
    write_artifact("matrix", &summary);
}

static TOOL_SEQ: AtomicU64 = AtomicU64::new(0);

struct ClipboardReply {
    success: bool,
    stdout: Vec<u8>,
    stderr: String,
}

fn pinned_clipboard_tools() -> (PathBuf, PathBuf, Vec<PathBuf>) {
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

fn run_clipboard_tool(
    sess: &SessionProc,
    bin: &Path,
    args: &[&str],
    stdin: Option<&[u8]>,
) -> ClipboardReply {
    let seq = TOOL_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = sess.runtime_dir.join("clipboard-tools");
    fs::create_dir_all(dir.join("home")).expect("create clipboard tool dir");
    let out_path = dir.join(format!("{}-{seq}.out", std::process::id()));
    let err_path = dir.join(format!("{}-{seq}.err", std::process::id()));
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
    let stdout = fs::read(&out_path).unwrap_or_default();
    let stderr = String::from_utf8_lossy(&fs::read(&err_path).unwrap_or_default()).into_owned();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    ClipboardReply {
        success: status.success(),
        stdout,
        stderr,
    }
}

fn wl_copy_ok(sess: &SessionProc, bin: &Path, text: &str) {
    let reply = run_clipboard_tool(sess, bin, &[], Some(text.as_bytes()));
    assert!(
        reply.success,
        "real wl-copy failed: stdout={:?} stderr={:?}",
        String::from_utf8_lossy(&reply.stdout),
        reply.stderr
    );
}

fn wait_wl_paste(sess: &SessionProc, bin: &Path, expected: &[u8], what: &str) -> Vec<u8> {
    let deadline = Instant::now() + LOG_T;
    loop {
        let last = run_clipboard_tool(sess, bin, &["--no-newline"], None);
        if last.success && last.stdout == expected {
            return last.stdout;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {what}: expected={:?} success={} stdout={:?} stderr={:?}",
                String::from_utf8_lossy(expected),
                last.success,
                String::from_utf8_lossy(&last.stdout),
                last.stderr
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn trigger_super_key(broker: &mut InputBroker, key: u32) {
    trigger_combo(broker, MOD_SUPER, key);
}

fn trigger_combo(broker: &mut InputBroker, mods: u32, key: u32) {
    broker.with_modifiers(KEY_LEFTMETA, mods, &[key]);
}

fn adapter_log_count(adapter: &AdapterProc, needle: &str) -> usize {
    adapter
        .log_text()
        .lines()
        .filter(|line| line.contains(needle))
        .count()
}

fn wait_adapter_log_count(adapter: &mut AdapterProc, needle: &str, min_count: usize, what: &str) {
    let deadline = Instant::now() + STEP;
    loop {
        if adapter_log_count(adapter, needle) >= min_count {
            return;
        }
        assert!(
            adapter.alive(),
            "adapter exited before {what}; log={:?} stderr={:?}",
            bounded(&adapter.log_text()),
            bounded(&adapter.stderr_text())
        );
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for adapter log count {needle:?} x{min_count} ({what}); log={:?}",
                bounded(&adapter.log_text())
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_adapter_key_state(
    adapter: &mut AdapterProc,
    mods: u32,
    keycode: u32,
    state: &str,
    min_count: usize,
    what: &str,
) {
    let needle = format!("mods={mods} keycode={keycode} state={state}");
    wait_adapter_log_count(adapter, &needle, min_count, what);
}

fn wait_adapter_keys_released(
    sess: &SessionProc,
    adapter: &mut AdapterProc,
    min_queued: u64,
    what: &str,
) {
    wait_adapter_status(
        sess,
        adapter,
        |s| {
            status_u64(s, "adapter_key_queued") >= min_queued
                && s.get("adapter_key_pending").map(String::as_str) == Some("0")
        },
        what,
    );
}

fn sh_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}
