//! Bounded real-toolkit application/agent-workload court (ignored; run via
//! `./lab/run real-apps-court`).
//!
//! Compiles two tiny real Wayland clients offline inside the pinned lab image
//! (real GTK3 3.24.52 C fixture and real Qt6 6.12.1 Widgets C++ fixture) into a
//! writable runtime directory and drives them through real Wayland
//! connections to the production Pikes software-headless authority. The apps
//! write their own bounded state logs as the independent oracle; Pikes only
//! observes them through the authorized capture/input primitives and standard
//! inspect/control queries.
//!
//! Scope: software-headless presentation, real toolkit client processes.
//! Explicitly NOT Chromium/Firefox/Electron, NOT parent-hidden/nested, NOT
//! physical GPU/presentation.

mod common;

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::capture::{
    array_field, assert_capture_error, bool_field, capture_raw, capture_request_json, fnv1a64,
    parse_ppm_p6, str_field, u64_field, CaptureReply,
};
use common::{LockFixtureClient, SessionProc};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InputAction, InspectTarget,
    JsonValue,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const APP_T: Duration = Duration::from_secs(20);
const LOG_T: Duration = Duration::from_secs(15);

const GTK_APP_ID: &str = "pikes-gtk-fixture";
const QT_APP_ID: &str = "pikes-qt-fixture";
const GTK_APP_SRC: &str = include_str!("fixtures/gtk_app.c");
const QT_APP_SRC: &str = include_str!("fixtures/qt_app.cpp");

const BTN_LEFT: u32 = 272;
const MOD_SHIFT: u32 = 1;
const MOD_CTRL: u32 = 4;
const KEY_RETURN: u32 = 28;
const KEY_A: u32 = 30;
const KEY_C: u32 = 46;
const KEY_V: u32 = 47;
const KEY_DOWN: u32 = 108;
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

// Fixture window-local coordinates (300x220 content layout).
const ENTRY_POINT: (u32, u32) = (100, 36);
const SUBMIT_POINT: (u32, u32) = (80, 80);
const MENU_POINT: (u32, u32) = (220, 80);
const ANIMATE_POINT: (u32, u32) = (80, 136);
const OUTSIDE_POPUP_POINT: (u32, u32) = (10, 200);

fn wait_quiet(sess: &SessionProc, what: &str) {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("wm_tx_pending").is_some_and(|v| v == "0")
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

fn window_id_for_app(sess: &SessionProc, app_id: &str) -> u64 {
    find_window(sess, app_id)
        .and_then(|window| window.field("window_id").and_then(JsonValue::as_u64))
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"))
}

fn wait_window(sess: &SessionProc, app_id: &str, timeout: Duration) -> JsonValue {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(entry) = find_window(sess, app_id) {
            return entry;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for window {app_id}; workspace={:?}",
                inspect_workspace(sess)
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_window_gone(sess: &SessionProc, app_id: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        if find_window(sess, app_id).is_none() {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for window {app_id} gone; workspace={:?}",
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

/// Ensure the app window is on the current workspace, visible and focused.
/// Returns the fresh session/layout generation after any focus transition.
fn focus_app(sess: &SessionProc, app_id: &str) -> (String, u64) {
    let workspace = inspect_workspace(sess);
    let entry = array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .cloned()
        .unwrap_or_else(|| panic!("window {app_id} missing while focusing"));
    let window_id = u64_field(&entry, "window_id");
    let entry_key = str_field(&entry, "key").to_string();
    let entry_workspace = u64_field(&entry, "workspace");
    let current_workspace = u64_field(&workspace, "workspace");
    let focus = workspace
        .field("focus")
        .and_then(JsonValue::as_str)
        .unwrap_or("-");
    let visible = bool_field(&entry, "visible");
    if focus != entry_key || entry_workspace != current_workspace || !visible {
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
    let (session, layout) = session_and_layout(sess);
    (session, layout)
}

fn input_raw(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout: Option<u64>,
    action: InputAction,
) -> (String, JsonValue) {
    let command = ControlCommand::Input {
        window_id,
        expected_layout_generation: layout,
        expected_session_id: session.to_string(),
        action,
    };
    let raw = sess.control(&command.render_request_json());
    let value = validate_response_envelope(raw.trim())
        .unwrap_or_else(|e| panic!("non-canonical input response {raw:?}: {e}"));
    (raw, value)
}

fn input_action(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout: Option<u64>,
    action: InputAction,
) -> JsonValue {
    input_raw(sess, window_id, session, layout, action).1
}

fn assert_dispatched(reply: &JsonValue, action: &str) -> u64 {
    assert!(bool_field(reply, "ok"), "input failed: {reply:?}");
    assert_eq!(str_field(reply, "op"), "input");
    assert_eq!(str_field(reply, "input_action"), action);
    let events = u64_field(reply, "dispatched_events");
    assert_eq!(bool_field(reply, "dispatched"), events > 0);
    assert_eq!(str_field(reply, "status"), "dispatched");
    assert!(events > 0, "expected dispatched events: {reply:?}");
    events
}

fn assert_error_in(reply: &JsonValue, codes: &[&str]) {
    assert!(
        !bool_field(reply, "ok"),
        "expected error {codes:?}: {reply:?}"
    );
    assert_eq!(str_field(reply, "op"), "input");
    let code = str_field(reply, "error");
    assert!(
        codes.contains(&code),
        "unexpected error {code} (expected one of {codes:?}): {reply:?}"
    );
}

fn click_at(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout: Option<u64>,
    x: u32,
    y: u32,
) -> JsonValue {
    input_action(
        sess,
        window_id,
        session,
        layout,
        InputAction::PointerClick {
            x,
            y,
            button: BTN_LEFT,
        },
    )
}

fn move_at(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout: Option<u64>,
    x: u32,
    y: u32,
) -> JsonValue {
    input_action(
        sess,
        window_id,
        session,
        layout,
        InputAction::PointerMove { x, y },
    )
}

fn key_tap(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout: Option<u64>,
    keycode: u32,
    modifiers: u32,
) -> (String, JsonValue) {
    input_raw(
        sess,
        window_id,
        session,
        layout,
        InputAction::Key { keycode, modifiers },
    )
}

fn key_for_char(ch: char) -> Option<(u32, bool)> {
    let letter = match ch.to_ascii_lowercase() {
        'q' => Some(16),
        'w' => Some(17),
        'e' => Some(18),
        'r' => Some(19),
        't' => Some(20),
        'y' => Some(21),
        'u' => Some(22),
        'i' => Some(23),
        'o' => Some(24),
        'p' => Some(25),
        'a' => Some(30),
        's' => Some(31),
        'd' => Some(32),
        'f' => Some(33),
        'g' => Some(34),
        'h' => Some(35),
        'j' => Some(36),
        'k' => Some(37),
        'l' => Some(38),
        'z' => Some(44),
        'x' => Some(45),
        'c' => Some(46),
        'v' => Some(47),
        'b' => Some(48),
        'n' => Some(49),
        'm' => Some(50),
        _ => None,
    };
    if let Some(code) = letter {
        return Some((code, ch.is_ascii_uppercase()));
    }
    let (code, shift) = match ch {
        '1' => (2, false),
        '2' => (3, false),
        '3' => (4, false),
        '4' => (5, false),
        '5' => (6, false),
        '6' => (7, false),
        '7' => (8, false),
        '8' => (9, false),
        '9' => (10, false),
        '0' => (11, false),
        ' ' => (57, false),
        '-' => (12, false),
        '_' => (12, true),
        _ => return None,
    };
    Some((code, shift))
}

fn send_text(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout: Option<u64>,
    text: &str,
) -> u64 {
    let mut dispatched = 0;
    for ch in text.chars() {
        let (keycode, shift) = key_for_char(ch)
            .unwrap_or_else(|| panic!("fixture text contains unsupported character {ch:?}"));
        let (raw, reply) = key_tap(
            sess,
            window_id,
            session,
            layout,
            keycode,
            if shift { MOD_SHIFT } else { 0 },
        );
        assert!(
            !raw.contains(text),
            "input response leaked typed text: {raw}"
        );
        dispatched += assert_dispatched(&reply, "key");
    }
    dispatched
}

fn shortcut(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout: Option<u64>,
    keycode: u32,
) -> JsonValue {
    let (_, reply) = key_tap(sess, window_id, session, layout, keycode, MOD_CTRL);
    assert_dispatched(&reply, "key");
    reply
}

fn capture_app(sess: &SessionProc, window_id: u64, expected_layout: Option<u64>) -> CaptureReply {
    let reply = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, expected_layout, None),
    );
    assert!(
        bool_field(&reply.value, "ok"),
        "capture failed: {}",
        reply.raw
    );
    let image = reply
        .image
        .as_ref()
        .expect("successful capture must deliver an image descriptor");
    let (width, height, rgb) = parse_ppm_p6(image).unwrap_or_else(|e| panic!("parse PPM: {e}"));
    assert_eq!(u64_field(&reply.value, "width"), u64::from(width));
    assert_eq!(u64_field(&reply.value, "height"), u64::from(height));
    assert_eq!(u64_field(&reply.value, "image_bytes"), image.len() as u64);
    assert_eq!(str_field(&reply.value, "format"), "ppm_p6");
    assert_eq!(str_field(&reply.value, "hash_algorithm"), "fnv1a64");
    assert_eq!(str_field(&reply.value, "fd_mode"), "scm_rights");
    assert_eq!(str_field(&reply.value, "freshness"), "fresh_worker");
    assert_eq!(
        str_field(&reply.value, "materializer"),
        "presentation_worker"
    );
    assert_eq!(
        str_field(&reply.value, "image_hash"),
        format!("{:016x}", fnv1a64(image)),
        "image_hash matches descriptor content"
    );
    assert_eq!(rgb.len(), (width as usize) * (height as usize) * 3);
    assert!(!reply.raw.contains("P6\n"), "encoded pixels in JSON");
    if let Some(layout) = expected_layout {
        assert_eq!(u64_field(&reply.value, "geometry_generation"), layout);
    }
    reply
}

fn wait_content_change(
    sess: &SessionProc,
    window_id: u64,
    expected_layout: u64,
    old_content: u64,
    timeout: Duration,
) -> CaptureReply {
    let deadline = Instant::now() + timeout;
    loop {
        let reply = capture_app(sess, window_id, Some(expected_layout));
        let content = u64_field(&reply.value, "content_generation");
        if content != old_content {
            return reply;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for content_generation change from {old_content} on window {window_id}"
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn assert_capture_error_in(sess: &SessionProc, window_id: u64, codes: &[&str]) {
    let reply = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert!(!bool_field(&reply.value, "ok"), "expected capture error");
    assert_eq!(str_field(&reply.value, "op"), "capture");
    let code = str_field(&reply.value, "error");
    assert!(
        codes.contains(&code),
        "unexpected capture error {code} (expected {codes:?}): {}",
        reply.raw
    );
    assert!(reply.image.is_none());
    assert!(reply.value.field("image_hash").is_none());
    assert!(!reply.raw.contains("P6\n"));
}

fn pkg_version(package: &str) -> String {
    let output = Command::new("pkg-config")
        .args(["--modversion", package])
        .output()
        .unwrap_or_else(|e| panic!("run pkg-config --modversion {package}: {e}"));
    assert!(
        output.status.success(),
        "pkg-config --modversion {package} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn pkg_args(package: &str, mode: &str) -> Vec<String> {
    let output = Command::new("pkg-config")
        .args([mode, package])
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
    package: &str,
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
    args.extend(pkg_args(package, "--cflags"));
    args.extend(pkg_args(package, "--libs"));
    let output = Command::new(compiler(compiler_name))
        .args(&args)
        .env("TMPDIR", dir)
        .output()
        .unwrap_or_else(|e| panic!("spawn {compiler_name}: {e}"));
    assert!(
        output.status.success(),
        "{compiler_name} fixture compile failed for {package}:\nargs={args:?}\nstdout={}\nstderr={}",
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
    println!(
        "real-apps-court: compiled {} ({}) with {} ({}) {}",
        binary_path.display(),
        source_name,
        compiler_name,
        package,
        pkg_version(package)
    );
    binary_path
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
            self.log_text(),
            self.err_text(),
            self.out_text()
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
    let home = runtime.join("home");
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

fn input_fingerprint(app: &AppProc) -> (usize, usize, usize, usize) {
    (
        log_prefix_count(app, "entry="),
        log_prefix_count(app, "submit="),
        log_prefix_count(app, "qt-entry="),
        log_prefix_count(app, "qt-submit="),
    )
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
                "app {} exited waiting for log line {line:?}; log={:?} err={:?} out={:?}",
                app.pid,
                app.log_text(),
                app.err_text(),
                app.out_text()
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for log line {line:?}; log={:?} err={:?} out={:?}",
                app.log_text(),
                app.err_text(),
                app.out_text()
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_log_line_count(
    app: &mut AppProc,
    line: &str,
    min_count: usize,
    timeout: Duration,
) -> usize {
    let deadline = Instant::now() + timeout;
    loop {
        let count = log_count(app, line);
        if count >= min_count {
            return count;
        }
        if !app.alive() {
            panic!(
                "app {} exited waiting for {min_count} x {line:?}; log={:?} err={:?} out={:?}",
                app.pid,
                app.log_text(),
                app.err_text(),
                app.out_text()
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {min_count} x {line:?}; log={:?} err={:?} out={:?}",
                app.log_text(),
                app.err_text(),
                app.out_text()
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_log_prefix(app: &mut AppProc, prefix: &str, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(found) = app
            .log_text()
            .lines()
            .find(|line| line.starts_with(prefix))
            .map(str::to_string)
        {
            return found;
        }
        if !app.alive() {
            panic!(
                "app {} exited waiting for log prefix {prefix:?}; log={:?} err={:?} out={:?}",
                app.pid,
                app.log_text(),
                app.err_text(),
                app.out_text()
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for log prefix {prefix:?}; log={:?} err={:?} out={:?}",
                app.log_text(),
                app.err_text(),
                app.out_text()
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn popup_local_geometry(sess: &SessionProc, root_window_id: u64) -> Option<(u32, u32, u32, u32)> {
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    let layers = array_field(&scene, "layers");
    let root = layers.iter().find(|layer| {
        layer.field("window_id").and_then(JsonValue::as_u64) == Some(root_window_id)
    })?;
    let root_x = root.field("x").and_then(JsonValue::as_i64)?;
    let root_y = root.field("y").and_then(JsonValue::as_i64)?;
    let root_w = root.field("tile_width").and_then(JsonValue::as_i64)?.max(0);
    let root_h = root
        .field("tile_height")
        .and_then(JsonValue::as_i64)?
        .max(0);
    let popup = layers.iter().rev().find(|layer| {
        let Some(x) = layer.field("x").and_then(JsonValue::as_i64) else {
            return false;
        };
        let Some(y) = layer.field("y").and_then(JsonValue::as_i64) else {
            return false;
        };
        layer.field("window_id").is_none()
            && layer.field("kind").and_then(JsonValue::as_str) == Some("toplevel")
            && x >= root_x
            && y >= root_y
            && x < root_x + root_w
            && y < root_y + root_h
    })?;
    let x = popup.field("x").and_then(JsonValue::as_i64)? - root_x;
    let y = popup.field("y").and_then(JsonValue::as_i64)? - root_y;
    let w = popup.field("tile_width").and_then(JsonValue::as_u64)?;
    let h = popup.field("tile_height").and_then(JsonValue::as_u64)?;
    if w == 0 || h == 0 {
        return None;
    }
    Some((x as u32, y as u32, w as u32, h as u32))
}

fn popup_surface_key(sess: &SessionProc, root_window_id: u64) -> Option<String> {
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    let layers = array_field(&scene, "layers");
    let root = layers.iter().find(|layer| {
        layer.field("window_id").and_then(JsonValue::as_u64) == Some(root_window_id)
    })?;
    let root_x = root.field("x").and_then(JsonValue::as_i64)?;
    let root_y = root.field("y").and_then(JsonValue::as_i64)?;
    let root_w = root.field("tile_width").and_then(JsonValue::as_i64)?.max(0);
    let root_h = root
        .field("tile_height")
        .and_then(JsonValue::as_i64)?
        .max(0);
    let popup = layers.iter().rev().find(|layer| {
        let Some(x) = layer.field("x").and_then(JsonValue::as_i64) else {
            return false;
        };
        let Some(y) = layer.field("y").and_then(JsonValue::as_i64) else {
            return false;
        };
        layer.field("window_id").is_none()
            && layer.field("kind").and_then(JsonValue::as_str) == Some("toplevel")
            && x >= root_x
            && y >= root_y
            && x < root_x + root_w
            && y < root_y + root_h
    })?;
    popup
        .field("surface")
        .and_then(JsonValue::as_str)
        .map(str::to_string)
}

fn wait_popup_local(
    sess: &SessionProc,
    root_window_id: u64,
    timeout: Duration,
) -> (u32, u32, u32, u32) {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(geometry) = popup_local_geometry(sess, root_window_id) {
            return geometry;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for popup layer; scene={:?}",
                sess.control_cmd(&ControlCommand::Inspect {
                    target: InspectTarget::Scene,
                })
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_popup_gone(sess: &SessionProc, root_window_id: u64, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        if popup_local_geometry(sess, root_window_id).is_none() {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for popup gone; scene={:?}",
                sess.control_cmd(&ControlCommand::Inspect {
                    target: InspectTarget::Scene,
                })
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn assert_redacted_input_events(sess: &SessionProc) -> usize {
    let events = sess.control_cmd(&ControlCommand::Events { since: 0 });
    let input_events: Vec<&JsonValue> = array_field(&events, "events")
        .iter()
        .filter(|event| event.field("kind").and_then(JsonValue::as_str) == Some("agent_input"))
        .collect();
    assert!(!input_events.is_empty(), "expected agent_input events");
    for event in &input_events {
        assert!(
            event
                .field("window_id")
                .and_then(JsonValue::as_u64)
                .is_some(),
            "agent_input event missing window_id: {event:?}"
        );
        assert!(
            event.field("keycode").is_none()
                && event.field("button").is_none()
                && event.field("x").is_none()
                && event.field("y").is_none()
                && event.field("modifiers").is_none()
                && event.field("text").is_none(),
            "agent_input event leaked raw input field: {event:?}"
        );
        if let Some(outcome) = event.field("outcome").and_then(JsonValue::as_str) {
            assert!(
                ["dispatched", "accepted", "consumed", "rejected"].contains(&outcome),
                "unexpected agent_input outcome {outcome}"
            );
        }
    }
    assert!(input_events.iter().any(|event| {
        event.field("input_action").and_then(JsonValue::as_str) == Some("pointer_click")
    }));
    assert!(input_events
        .iter()
        .any(|event| { event.field("input_action").and_then(JsonValue::as_str) == Some("key") }));
    input_events.len()
}

fn assert_no_raw_leak(sess: &SessionProc, forbidden: &[&str]) {
    let events = sess.control(&ControlCommand::Events { since: 0 }.render_request_json());
    let workspace = sess.control(
        &ControlCommand::Inspect {
            target: InspectTarget::Workspace,
        }
        .render_request_json(),
    );
    let texts = [
        ("status", sess.ctl("status")),
        ("diagnose", sess.ctl("diagnose")),
        ("journal", sess.ctl("journal")),
        ("events", events),
        ("inspect_workspace", workspace),
    ];
    for (name, text) in texts {
        assert!(!text.contains("P6\n"), "{name} leaked encoded pixels");
        for needle in forbidden {
            assert!(
                !text.contains(needle),
                "{name} leaked raw input content {needle:?}"
            );
        }
    }
}

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("real-apps-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("real-apps-court-{name}.txt"));
        fs::write(&path, summary).expect("write real-apps-court artifact");
        println!("real-apps-court artifact: {}", path.display());
    }
}

#[ignore = "run via ./lab/run real-apps-court (bounded real GTK3/Qt6 software-headless court)"]
#[test]
fn real_apps_court_matrix_summary() {
    let started = Instant::now();
    let exe = std::fs::canonicalize(std::env::current_exe().expect("test exe"))
        .expect("canonical test exe");
    let spec = format!("{},capture,input", exe.display());
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    sess.wait_epoch_running(1, T);

    // Compile both real toolkit fixtures offline into the executable runtime
    // filesystem (never /tmp, never the read-only repository).
    let fixture_dir = sess.runtime_dir.join("fixtures");
    let gtk_bin = compile_fixture(
        &fixture_dir,
        "gtk_app.c",
        GTK_APP_SRC,
        "pikes-gtk-fixture",
        "gcc",
        "gtk+-3.0",
        &[],
    );
    let qt_bin = compile_fixture(
        &fixture_dir,
        "qt_app.cpp",
        QT_APP_SRC,
        "pikes-qt-fixture",
        "g++",
        "Qt6Widgets",
        &["-fPIC", "-pie"],
    );
    let gtk_version = pkg_version("gtk+-3.0");
    let qt_version = pkg_version("Qt6Widgets");
    println!("real-apps-court: toolkits gtk3={gtk_version} qt6={qt_version}");

    // Launch both real applications; keep them on separate workspaces so each
    // owns a full deterministic 320x240 output tile.
    let mut gtk = spawn_app(&sess, &gtk_bin, "gtk", AppKind::Gtk);
    wait_log_line(&mut gtk, "ready", APP_T);
    let gtk_entry = wait_window(&sess, GTK_APP_ID, APP_T);
    let gtk_id = u64_field(&gtk_entry, "window_id");
    let mut qt = spawn_app(&sess, &qt_bin, "qt", AppKind::Qt);
    wait_log_line(&mut qt, "qt-ready", APP_T);
    let qt_entry = wait_window(&sess, QT_APP_ID, APP_T);
    let qt_id = u64_field(&qt_entry, "window_id");
    let (session, layout) = session_and_layout(&sess);
    apply_action(
        &sess,
        ControlAction::MoveWindow {
            window_id: qt_id,
            target_workspace: 2,
            follow: false,
        },
        layout,
        &session,
    );
    wait_quiet(&sess, "qt moved to workspace 2");
    let _ = focus_app(&sess, GTK_APP_ID);
    assert!(gtk_id != qt_id);
    assert_ne!(qt_id, 0);
    wait_quiet(&sess, "apps mapped");
    let gtk_mapped = gtk.log_text();
    assert_eq!(gtk_mapped.lines().filter(|l| *l == "ready").count(), 1);
    assert!(log_count(&qt, "qt-ready") == 1);

    // --- Scenario 1: real GTK3 form fill/click, capture metadata/generations ---
    let (session, layout) = session_and_layout(&sess);
    let click_entry = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    assert_dispatched(&click_entry, "pointer_click");
    assert_eq!(u64_field(&click_entry, "geometry_generation"), layout);
    let content_before_text = u64_field(&click_entry, "content_generation");
    let sent_text = "Hello Pikes";
    send_text(&sess, gtk_id, &session, Some(layout), sent_text);
    wait_log_line(&mut gtk, "entry=Hello Pikes", LOG_T);
    gtk.assert_alive("GTK form typing");
    let typed_capture = wait_content_change(&sess, gtk_id, layout, content_before_text, T);
    assert_eq!(
        u64_field(&typed_capture.value, "geometry_generation"),
        layout
    );
    let qt_before = input_fingerprint(&qt);
    assert_eq!(
        input_fingerprint(&qt),
        qt_before,
        "Qt log changed before Qt input"
    );
    let click_submit = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    assert_dispatched(&click_submit, "pointer_click");
    assert_eq!(u64_field(&click_submit, "geometry_generation"), layout);
    assert_ne!(
        u64_field(&click_submit, "content_generation"),
        content_before_text
    );
    wait_log_line(&mut gtk, "submit=Hello Pikes", LOG_T);
    assert_eq!(
        input_fingerprint(&qt),
        qt_before,
        "GTK typing leaked into Qt log"
    );
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");
    wait_quiet(&sess, "GTK form filled");
    let base_capture = capture_app(&sess, gtk_id, Some(layout));
    let base_layers = u64_field(&base_capture.value, "layers");
    let base_hash = str_field(&base_capture.value, "image_hash").to_string();
    assert!(base_layers >= 1);
    let (gtk_cap_w, gtk_cap_h) = (
        u64_field(&base_capture.value, "width"),
        u64_field(&base_capture.value, "height"),
    );
    assert!(
        gtk_cap_w >= 300 && gtk_cap_h >= 220,
        "GTK capture too small {gtk_cap_w}x{gtk_cap_h}"
    );

    // --- Scenario 2: real GTK3 popup menu capture/pointer/keyboard/dismissal ---
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let open_menu = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        MENU_POINT.0,
        MENU_POINT.1,
    );
    assert_dispatched(&open_menu, "pointer_click");
    wait_log_line_count(&mut gtk, "menu-mapped", 1, LOG_T);
    let _menu_geometry = wait_log_prefix(&mut gtk, "menu-geometry ", LOG_T);
    let (popup_x, popup_y, popup_w, popup_h) = wait_popup_local(&sess, gtk_id, T);
    wait_quiet(&sess, "GTK popup presented");
    let popup_capture = capture_app(&sess, gtk_id, Some(layout));
    let popup_layers = u64_field(&popup_capture.value, "layers");
    assert!(
        popup_layers > base_layers,
        "popup layer missing from capture: base={base_layers} popup={popup_layers}"
    );
    assert_ne!(
        str_field(&popup_capture.value, "image_hash"),
        base_hash,
        "popup capture must differ from baseline"
    );
    let popup_center_x = popup_x + popup_w / 2;
    let first_item_y = popup_y + popup_h / 4;
    assert!(
        popup_center_x < gtk_cap_w as u32 && first_item_y < gtk_cap_h as u32,
        "popup item point outside content: ({popup_center_x},{first_item_y}) content={gtk_cap_w}x{gtk_cap_h} popup=({popup_x},{popup_y},{popup_w},{popup_h})"
    );
    let menu_click = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        popup_center_x,
        first_item_y,
    );
    assert_dispatched(&menu_click, "pointer_click");
    wait_log_line(&mut gtk, "menu-activated=Option Alpha", LOG_T);
    wait_popup_gone(&sess, gtk_id, T);
    wait_quiet(&sess, "GTK popup activated");
    assert_eq!(
        input_fingerprint(&qt),
        qt_before,
        "popup click leaked into Qt log"
    );

    // Second popup: keyboard focus on grabbing popup; Down/Return activates.
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let open_menu = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        MENU_POINT.0,
        MENU_POINT.1,
    );
    assert_dispatched(&open_menu, "pointer_click");
    wait_log_line_count(&mut gtk, "menu-mapped", 2, LOG_T);
    let _ = wait_popup_local(&sess, gtk_id, T);
    wait_log_line_count(&mut gtk, "menu-selected=Option Alpha", 2, LOG_T);
    let root_key = str_field(&find_window(&sess, GTK_APP_ID).expect("gtk"), "key").to_string();
    let popup_key = popup_surface_key(&sess, gtk_id).expect("popup surface key");
    assert_ne!(popup_key, root_key);
    let popup_status = sess.status();
    assert_eq!(
        popup_status["keyboard_focus"], popup_key,
        "grabbing popup must own effective keyboard focus"
    );
    assert_eq!(popup_status["pointer_focus"], popup_key);
    let (raw_down, down) = key_tap(&sess, gtk_id, &session, Some(layout), KEY_DOWN, 0);
    assert!(!raw_down.contains("Option"));
    assert_dispatched(&down, "key");
    thread::sleep(Duration::from_millis(80));
    let (_, ret) = key_tap(&sess, gtk_id, &session, Some(layout), KEY_RETURN, 0);
    assert_dispatched(&ret, "key");
    wait_log_line_count(&mut gtk, "menu-activated=Option Alpha", 2, LOG_T);
    wait_popup_gone(&sess, gtk_id, T);
    wait_quiet(&sess, "GTK popup keyboard activated");
    assert_eq!(sess.status()["keys_down"], "0");

    // Third popup: click outside consumes press/status=consumed and dismisses.
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let open_menu = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        MENU_POINT.0,
        MENU_POINT.1,
    );
    assert_dispatched(&open_menu, "pointer_click");
    wait_log_line_count(&mut gtk, "menu-mapped", 3, LOG_T);
    let _ = wait_popup_local(&sess, gtk_id, T);
    let move_out = move_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        OUTSIDE_POPUP_POINT.0,
        OUTSIDE_POPUP_POINT.1,
    );
    assert!(
        bool_field(&move_out, "ok"),
        "move outside popup failed: {move_out:?}"
    );
    let dismiss = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        OUTSIDE_POPUP_POINT.0,
        OUTSIDE_POPUP_POINT.1,
    );
    assert!(
        bool_field(&dismiss, "ok"),
        "dismiss click failed: {dismiss:?}"
    );
    assert_eq!(str_field(&dismiss, "status"), "consumed");
    assert!(!bool_field(&dismiss, "dispatched"));
    assert_eq!(u64_field(&dismiss, "dispatched_events"), 0);
    wait_popup_gone(&sess, gtk_id, T);
    wait_quiet(&sess, "GTK popup dismissed");
    let after_dismiss = capture_app(&sess, gtk_id, Some(layout));
    assert_eq!(
        u64_field(&after_dismiss.value, "layers"),
        base_layers,
        "popup layer remained after dismissal"
    );

    // --- Scenario 3: real Qt6 form fill/click + GTK<->Qt clipboard ---
    let (session, layout) = focus_app(&sess, QT_APP_ID);
    let gtk_before_qt = input_fingerprint(&gtk);
    let qt_click_entry = click_at(
        &sess,
        qt_id,
        &session,
        Some(layout),
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    assert_dispatched(&qt_click_entry, "pointer_click");
    let qt_content_before = u64_field(&qt_click_entry, "content_generation");
    send_text(&sess, qt_id, &session, Some(layout), "QtHello");
    wait_log_line(&mut qt, "qt-entry=QtHello", LOG_T);
    qt.assert_alive("Qt form typing");
    let qt_typed_capture = wait_content_change(&sess, qt_id, layout, qt_content_before, T);
    assert_eq!(
        u64_field(&qt_typed_capture.value, "geometry_generation"),
        layout
    );
    let qt_submit = click_at(
        &sess,
        qt_id,
        &session,
        Some(layout),
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    assert_dispatched(&qt_submit, "pointer_click");
    assert_eq!(u64_field(&qt_submit, "geometry_generation"), layout);
    assert_ne!(
        u64_field(&qt_submit, "content_generation"),
        qt_content_before
    );
    wait_log_line(&mut qt, "qt-submit=QtHello", LOG_T);
    assert_eq!(
        input_fingerprint(&gtk),
        gtk_before_qt,
        "Qt input leaked into GTK log"
    );
    wait_quiet(&sess, "Qt form filled");
    let qt_capture = capture_app(&sess, qt_id, Some(layout));
    assert!(u64_field(&qt_capture.value, "layers") >= 1);

    // GTK -> Qt clipboard: type/select/copy in GTK, paste in Qt with real
    // wl_data_device serial-authorized transfer.
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let _ = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    shortcut(&sess, gtk_id, &session, Some(layout), KEY_A);
    send_text(&sess, gtk_id, &session, Some(layout), "Clipboard42");
    wait_log_line(&mut gtk, "entry=Clipboard42", LOG_T);
    shortcut(&sess, gtk_id, &session, Some(layout), KEY_A);
    shortcut(&sess, gtk_id, &session, Some(layout), KEY_C);
    thread::sleep(Duration::from_millis(80));

    let (session, layout) = focus_app(&sess, QT_APP_ID);
    let _ = click_at(
        &sess,
        qt_id,
        &session,
        Some(layout),
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    shortcut(&sess, qt_id, &session, Some(layout), KEY_A);
    shortcut(&sess, qt_id, &session, Some(layout), KEY_V);
    wait_log_line(&mut qt, "qt-entry=Clipboard42", LOG_T);
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");

    // Qt -> GTK clipboard direction with a distinct sentinel.
    shortcut(&sess, qt_id, &session, Some(layout), KEY_A);
    send_text(&sess, qt_id, &session, Some(layout), "QtToGtk77");
    wait_log_line(&mut qt, "qt-entry=QtToGtk77", LOG_T);
    shortcut(&sess, qt_id, &session, Some(layout), KEY_A);
    shortcut(&sess, qt_id, &session, Some(layout), KEY_C);
    thread::sleep(Duration::from_millis(80));
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let _ = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    shortcut(&sess, gtk_id, &session, Some(layout), KEY_A);
    shortcut(&sess, gtk_id, &session, Some(layout), KEY_V);
    wait_log_line(&mut gtk, "entry=QtToGtk77", LOG_T);
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");

    // --- Scenario 4: continuous animation does not invalidate input/layout ---
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let start_anim = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        ANIMATE_POINT.0,
        ANIMATE_POINT.1,
    );
    assert_dispatched(&start_anim, "pointer_click");
    wait_log_line(&mut gtk, "animation=start", LOG_T);
    let before_anim = capture_app(&sess, gtk_id, Some(layout));
    let before_anim_content = u64_field(&before_anim.value, "content_generation");
    thread::sleep(Duration::from_millis(180));
    let anim_click = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    assert_dispatched(&anim_click, "pointer_click");
    assert_eq!(u64_field(&anim_click, "geometry_generation"), layout);
    assert_ne!(
        u64_field(&anim_click, "content_generation"),
        before_anim_content,
        "animation commits did not advance content_generation"
    );
    for _ in 0..3 {
        let reply = click_at(
            &sess,
            gtk_id,
            &session,
            Some(layout),
            ENTRY_POINT.0,
            ENTRY_POINT.1,
        );
        assert_dispatched(&reply, "pointer_click");
        assert_eq!(u64_field(&reply, "geometry_generation"), layout);
        thread::sleep(Duration::from_millis(55));
    }
    let anim_capture = capture_app(&sess, gtk_id, Some(layout));
    assert!(u64_field(&anim_capture.value, "layers") >= 1);
    let stop_anim = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        ANIMATE_POINT.0,
        ANIMATE_POINT.1,
    );
    assert_dispatched(&stop_anim, "pointer_click");
    wait_log_line(&mut gtk, "animation=stop", LOG_T);
    let ticks_after_stop = log_prefix_count(&gtk, "animation=ticks ");
    thread::sleep(Duration::from_millis(180));
    assert_eq!(
        log_prefix_count(&gtk, "animation=ticks "),
        ticks_after_stop,
        "GTK animation kept ticking after stop"
    );
    gtk.assert_alive("GTK animation stop");

    let (session, layout) = focus_app(&sess, QT_APP_ID);
    let qt_start_anim = click_at(
        &sess,
        qt_id,
        &session,
        Some(layout),
        ANIMATE_POINT.0,
        ANIMATE_POINT.1,
    );
    assert_dispatched(&qt_start_anim, "pointer_click");
    wait_log_line(&mut qt, "qt-animation=start", LOG_T);
    let qt_anim_before = capture_app(&sess, qt_id, Some(layout));
    let qt_anim_content = u64_field(&qt_anim_before.value, "content_generation");
    thread::sleep(Duration::from_millis(180));
    let qt_anim_submit = click_at(
        &sess,
        qt_id,
        &session,
        Some(layout),
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    assert_dispatched(&qt_anim_submit, "pointer_click");
    assert_eq!(u64_field(&qt_anim_submit, "geometry_generation"), layout);
    assert_ne!(
        u64_field(&qt_anim_submit, "content_generation"),
        qt_anim_content
    );
    let qt_stop = click_at(
        &sess,
        qt_id,
        &session,
        Some(layout),
        ANIMATE_POINT.0,
        ANIMATE_POINT.1,
    );
    assert_dispatched(&qt_stop, "pointer_click");
    wait_log_line(&mut qt, "qt-animation=stop", LOG_T);
    let qt_ticks = log_prefix_count(&qt, "qt-animation=ticks ");
    thread::sleep(Duration::from_millis(180));
    assert_eq!(
        log_prefix_count(&qt, "qt-animation=ticks "),
        qt_ticks,
        "Qt animation kept ticking after stop"
    );
    qt.assert_alive("Qt animation stop");

    // --- Scenario 5: worker SIGKILL mid-task preserves real app state ---
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let _ = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    shortcut(&sess, gtk_id, &session, Some(layout), KEY_A);
    send_text(&sess, gtk_id, &session, Some(layout), "Hel");
    wait_log_line(&mut gtk, "entry=Hel", LOG_T);
    let gtk_key_before =
        str_field(&find_window(&sess, GTK_APP_ID).expect("gtk"), "key").to_string();
    let (pre_kill_session, pre_kill_layout) = session_and_layout(&sess);
    let pre_kill_capture = capture_app(&sess, gtk_id, Some(pre_kill_layout));
    let pre_kill_content = u64_field(&pre_kill_capture.value, "content_generation");
    let epoch_before = sess.epoch();
    let gtk_pid = gtk.pid;
    let status_before = sess.status();
    let accepted_before = status_before["accepted_connections"].clone();
    let active_ids_before = status_before["active_connection_ids"].clone();
    let active_before = status_before["active_connections"].clone();
    let qt_id_before = window_id_for_app(&sess, QT_APP_ID);
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch_before + 1, T);
    wait_quiet(&sess, "replacement worker running");
    gtk.assert_alive("worker kill recovery");
    qt.assert_alive("worker kill recovery");
    assert_eq!(gtk.pid, gtk_pid, "GTK process replaced");
    let gtk_after = find_window(&sess, GTK_APP_ID).expect("gtk window after recovery");
    assert_eq!(u64_field(&gtk_after, "window_id"), gtk_id);
    assert_eq!(str_field(&gtk_after, "key"), gtk_key_before.as_str());
    assert_eq!(window_id_for_app(&sess, QT_APP_ID), qt_id_before);
    let status_after = sess.status();
    assert_eq!(status_after["accepted_connections"], accepted_before);
    assert_eq!(status_after["active_connection_ids"], active_ids_before);
    assert_eq!(status_after["active_connections"], active_before);
    assert_eq!(log_count(&gtk, "ready"), 1, "GTK reconnected/restarted");
    assert_eq!(log_count(&qt, "qt-ready"), 1, "Qt reconnected/restarted");
    let (_, layout_after_kill) = session_and_layout(&sess);
    assert_eq!(layout_after_kill, pre_kill_layout);
    assert_eq!(pre_kill_session, session);
    send_text(&sess, gtk_id, &session, Some(layout_after_kill), "lo Pikes");
    wait_log_line(&mut gtk, "entry=Hello Pikes", LOG_T);
    let post_type_capture =
        wait_content_change(&sess, gtk_id, pre_kill_layout, pre_kill_content, T);
    assert!(u64_field(&post_type_capture.value, "worker_epoch") > epoch_before);
    let submit_after_kill = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout_after_kill),
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    assert_dispatched(&submit_after_kill, "pointer_click");
    assert_eq!(
        u64_field(&submit_after_kill, "geometry_generation"),
        pre_kill_layout
    );
    assert_ne!(
        u64_field(&submit_after_kill, "content_generation"),
        pre_kill_content
    );
    wait_log_line(&mut gtk, "submit=Hello Pikes", LOG_T);
    wait_quiet(&sess, "post-kill input presented");
    let post_kill_capture = capture_app(&sess, gtk_id, Some(pre_kill_layout));
    assert!(u64_field(&post_kill_capture.value, "worker_epoch") > epoch_before);
    assert_ne!(
        u64_field(&post_kill_capture.value, "content_generation"),
        pre_kill_content
    );

    // --- Scenario 6: target lifecycle and stale identity ---
    let (session, _) = focus_app(&sess, GTK_APP_ID);
    let old_gtk_id = gtk_id;
    gtk.terminate();
    wait_window_gone(&sess, GTK_APP_ID, T);
    wait_quiet(&sess, "old GTK window gone");
    let old_input = click_at(
        &sess,
        old_gtk_id,
        &session,
        None,
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    assert_error_in(&old_input, &["unknown_window", "window_gone"]);
    assert_capture_error_in(&sess, old_gtk_id, &["unknown_window", "window_gone"]);
    assert!(qt.alive());
    assert_eq!(window_id_for_app(&sess, QT_APP_ID), qt_id_before);
    let mut gtk2 = spawn_app(&sess, &gtk_bin, "gtk2", AppKind::Gtk);
    wait_log_line(&mut gtk2, "ready", APP_T);
    let new_entry = wait_window(&sess, GTK_APP_ID, APP_T);
    let new_gtk_id = u64_field(&new_entry, "window_id");
    assert_ne!(new_gtk_id, old_gtk_id, "relaunched window reused stale id");
    let old_again = click_at(
        &sess,
        old_gtk_id,
        &session,
        None,
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    assert_error_in(&old_again, &["unknown_window", "window_gone"]);
    assert_capture_error_in(&sess, old_gtk_id, &["unknown_window", "window_gone"]);
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let _ = click_at(
        &sess,
        new_gtk_id,
        &session,
        Some(layout),
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    send_text(&sess, new_gtk_id, &session, Some(layout), "NewWin");
    wait_log_line(&mut gtk2, "entry=NewWin", LOG_T);
    let _ = click_at(
        &sess,
        new_gtk_id,
        &session,
        Some(layout),
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    wait_log_line(&mut gtk2, "submit=NewWin", LOG_T);
    wait_quiet(&sess, "new GTK window used");
    let new_capture = capture_app(&sess, new_gtk_id, Some(layout));
    assert!(u64_field(&new_capture.value, "layers") >= 1);
    drop(gtk);
    gtk = gtk2;
    let gtk_id = new_gtk_id;

    // --- Scenario 7: lock mid-task rejects input/capture, preserves state ---
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let _ = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    shortcut(&sess, gtk_id, &session, Some(layout), KEY_A);
    send_text(&sess, gtk_id, &session, Some(layout), "LockKeep");
    wait_log_line(&mut gtk, "entry=LockKeep", LOG_T);
    let _ = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    wait_log_line(&mut gtk, "submit=LockKeep", LOG_T);
    wait_quiet(&sess, "pre-lock submit");
    let lock_gtk_log = input_fingerprint(&gtk);
    let lock_qt_log = input_fingerprint(&qt);
    let lock_pid = gtk.pid;
    let (_, layout_before_lock) = session_and_layout(&sess);
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    let lock_status = sess.status();
    let lock_active_ids = lock_status["active_connection_ids"].clone();
    let lock_accepted = lock_status["accepted_connections"].clone();
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    for reply in [
        click_at(
            &sess,
            gtk_id,
            &session,
            None,
            SUBMIT_POINT.0,
            SUBMIT_POINT.1,
        ),
        key_tap(&sess, gtk_id, &session, None, KEY_A, 0).1,
    ] {
        assert_error_in(&reply, &["locked"]);
    }
    let locked_capture = capture_raw(&sess.runtime_dir, &capture_request_json(gtk_id, None, None));
    assert_capture_error(&locked_capture, "locked");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        input_fingerprint(&gtk),
        lock_gtk_log,
        "app log changed while engaging lock"
    );
    assert_eq!(
        input_fingerprint(&qt),
        lock_qt_log,
        "Qt log changed while engaging lock"
    );
    gtk.assert_alive("lock engaging");
    lock.get_lock_surface().expect("lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("ack lock");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("commit lock");
    lock.wait_locked(T).expect("locked");
    let locked_input = click_at(
        &sess,
        gtk_id,
        &session,
        None,
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    assert_error_in(&locked_input, &["locked"]);
    let locked_capture = capture_raw(&sess.runtime_dir, &capture_request_json(gtk_id, None, None));
    assert_capture_error(&locked_capture, "locked");
    let locked_status = sess.status();
    assert_eq!(locked_status["active_connection_ids"], lock_active_ids);
    assert_eq!(locked_status["accepted_connections"], lock_accepted);
    gtk.assert_alive("locked");
    qt.assert_alive("locked");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    wait_quiet(&sess, "post-unlock quiet");
    let (post_session, protected_layout) = session_and_layout(&sess);
    assert!(protected_layout > layout_before_lock);
    let stale = click_at(
        &sess,
        gtk_id,
        &post_session,
        Some(layout_before_lock),
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    assert_error_in(&stale, &["stale_layout_generation"]);
    let preserved_submit = click_at(
        &sess,
        gtk_id,
        &post_session,
        Some(protected_layout),
        SUBMIT_POINT.0,
        SUBMIT_POINT.1,
    );
    assert_dispatched(&preserved_submit, "pointer_click");
    wait_log_line_count(&mut gtk, "submit=LockKeep", 2, LOG_T);
    wait_quiet(&sess, "post-unlock submit");
    let unlocked_capture = capture_app(&sess, gtk_id, Some(protected_layout));
    assert!(u64_field(&unlocked_capture.value, "layers") >= 1);
    assert_eq!(gtk.pid, lock_pid);
    assert_eq!(log_count(&gtk, "ready"), 1);
    gtk.assert_alive("post-unlock");
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");

    // --- Scenario 8: no raw typed text / input fields leak into Pikes ---
    let (session, layout) = focus_app(&sess, GTK_APP_ID);
    let _ = click_at(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        ENTRY_POINT.0,
        ENTRY_POINT.1,
    );
    shortcut(&sess, gtk_id, &session, Some(layout), KEY_A);
    let sentinel = "PikesSecretXYZ";
    send_text(&sess, gtk_id, &session, Some(layout), sentinel);
    wait_log_line(&mut gtk, "entry=PikesSecretXYZ", LOG_T);
    let (submit_raw, submit_reply) = input_raw(
        &sess,
        gtk_id,
        &session,
        Some(layout),
        InputAction::PointerClick {
            x: SUBMIT_POINT.0,
            y: SUBMIT_POINT.1,
            button: BTN_LEFT,
        },
    );
    assert_dispatched(&submit_reply, "pointer_click");
    assert!(!submit_raw.contains(sentinel));
    wait_log_line(&mut gtk, "submit=PikesSecretXYZ", LOG_T);
    assert!(
        gtk.log_text().contains(sentinel),
        "app oracle missing sentinel"
    );
    assert!(
        !qt.log_text().contains(sentinel),
        "sentinel reached unrelated app"
    );
    let event_count = assert_redacted_input_events(&sess);
    assert_no_raw_leak(
        &sess,
        &[
            sentinel,
            "Hello Pikes",
            "Clipboard42",
            "QtToGtk77",
            "LockKeep",
        ],
    );

    // Final app liveness and Pikes session truthfulness.
    gtk.assert_alive("final");
    qt.assert_alive("final");
    let final_status = sess.status();
    assert_eq!(final_status["phase"], "running");
    assert_eq!(final_status["keys_down"], "0");
    assert_eq!(final_status["modifiers_active"], "0");
    let final_capture = capture_app(&sess, qt_id, None);
    assert!(u64_field(&final_capture.value, "layers") >= 1);

    let elapsed_ms = started.elapsed().as_millis();
    let summary = format!(
        "test=real_apps_court_matrix_summary\n\
         result=PASS\n\
         backend=software-headless\n\
         scope=real-process-toolkit-clients\n\
         toolkits=gtk3-{gtk_version}+qt6-{qt_version}\n\
         fixture_compile=gcc+g+++pkg-config\n\
         gtk_app=GTK3-{gtk_version}\n\
         qt_app=Qt6Widgets-{qt_version}\n\
         scenario_gtk_form=PASS\n\
         scenario_gtk_popup_capture_pointer_keyboard_dismiss=PASS\n\
         scenario_qt_form=PASS\n\
         scenario_clipboard_gtk_to_qt=PASS\n\
         scenario_clipboard_qt_to_gtk=PASS\n\
         scenario_animation=PASS\n\
         scenario_worker_kill_recovery=PASS\n\
         scenario_stale_target_lifecycle=PASS\n\
         scenario_lock_mid_task=PASS\n\
         scenario_redaction_no_raw_text=PASS\n\
         chromium=NOT_RUN\n\
         firefox=NOT_RUN\n\
         electron=NOT_RUN\n\
         nested_parent_hidden=NOT_RUN\n\
         physical_gpu_presentation=NOT_RUN\n\
         gtk_capture_dimensions={}x{}\n\
         gtk_baseline_layers={}\n\
         gtk_popup_layers={}\n\
         agent_input_events={}\n\
         elapsed_ms={}\n",
        gtk_cap_w, gtk_cap_h, base_layers, popup_layers, event_count, elapsed_ms
    );
    write_artifact("summary", &summary);
    println!(
        "real-apps-court: PASS backend=software-headless toolkits=gtk3-{gtk_version}+qt6-{qt_version} chromium=NOT_RUN firefox=NOT_RUN electron=NOT_RUN nested=NOT_RUN scenarios=10/10 elapsed_ms={elapsed_ms}"
    );
    gtk.terminate();
    qt.terminate();
    sess.quit();
}
