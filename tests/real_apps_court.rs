//! Bounded real-toolkit application/agent-workload court (ignored; run via
//! `./lab/run real-apps-court`).
//!
//! Compiles three tiny real Wayland clients offline inside the pinned lab image
//! (real GTK3 3.24.52 C fixture, real Qt6 6.12.1 Widgets C++ fixture and a real
//! GTK3 + gtk-layer-shell 0.10.1 layer-shell bar fixture) into a writable
//! runtime directory and drives them through real Wayland connections to the
//! production Pikes software-headless authority. The apps write their own
//! bounded state logs as the independent oracle; Pikes only observes them
//! through the authorized capture/input primitives, synthetic layer input and
//! standard inspect/control queries. The GTK3 + gtk-layer-shell bar exercises
//! panel menus, a nested submenu, null-buffer popup lifecycle, popup grab
//! focus/pointer routing and presentation-worker SIGKILL recovery while its
//! menu and submenu are open.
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
use common::{parse_layer_layout, parse_usable_area, LockFixtureClient, SessionProc};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InputAction, InspectTarget,
    JsonValue,
};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::output::OutputHeader;
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const APP_T: Duration = Duration::from_secs(20);
const LOG_T: Duration = Duration::from_secs(15);

const GTK_APP_ID: &str = "pikes-gtk-fixture";
const QT_APP_ID: &str = "pikes-qt-fixture";
const GTK_APP_SRC: &str = include_str!("fixtures/gtk_app.c");
const QT_APP_SRC: &str = include_str!("fixtures/qt_app.cpp");
const GTK_LAYER_BAR_SRC: &str = include_str!("fixtures/gtk_layer_bar.c");
const GTK_LAYER_BAR_NAMESPACE_LEN: usize = 19;
const LAYER_KIND_TOP: u32 = 2;
const BAR_ANCHORS_TOP_SIDES: u32 = 1 | 4 | 8;
const KEYBOARD_ON_DEMAND: u32 = 2;
const KEY_ESC: u32 = 1;
const BAR_BG_COL: [u8; 4] = [0x40, 0x30, 0x20, 0xFF];
const BAR_BUTTON_COL: [u8; 4] = [0x32, 0x7D, 0x2E, 0xFF];
const MENU_BG_COL: [u8; 4] = [0x4F, 0x38, 0x20, 0xFF];
const ROOT_BG_COL: [u8; 4] = [0x20, 0x18, 0x10, 0xFF];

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
        expected_hierarchy_generation: None,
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
            x: x as i32,
            y: y as i32,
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
        InputAction::PointerMove {
            x: x as i32,
            y: y as i32,
        },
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
    let packages: Vec<&str> = package.split_whitespace().collect();
    let mut args = vec!["--modversion"];
    args.extend(packages.iter().copied());
    let output = Command::new("pkg-config")
        .args(&args)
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

fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * OUTPUT_WIDTH as usize + x) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn region_all(pixels: &[u8], x0: usize, x1: usize, y0: usize, y1: usize, color: [u8; 4]) -> bool {
    for y in y0..y1 {
        for x in x0..x1 {
            if pixel(pixels, x, y) != color {
                return false;
            }
        }
    }
    true
}

fn count_color(pixels: &[u8], x0: usize, x1: usize, y0: usize, y1: usize, color: [u8; 4]) -> usize {
    let mut count = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if pixel(pixels, x, y) == color {
                count += 1;
            }
        }
    }
    count
}

fn bar_band_ok(pixels: &[u8]) -> bool {
    region_all(pixels, 0, 16, 0, 24, BAR_BG_COL)
        && region_all(pixels, 120, 320, 0, 24, BAR_BG_COL)
        && count_color(pixels, 16, 116, 0, 24, BAR_BUTTON_COL) >= 800
}

fn bar_pixels_ok(pixels: &[u8]) -> bool {
    bar_band_ok(pixels) && region_all(pixels, 0, 320, 24, 240, ROOT_BG_COL)
}

fn popup_color_ok(pixels: &[u8], layer: &SceneLayerInfo, color: [u8; 4], divisor: usize) -> bool {
    if layer.x < 0 || layer.y < 0 {
        return false;
    }
    let x0 = layer.x as usize;
    let y0 = layer.y as usize;
    let x1 = (layer.x + layer.tile_w as i64).min(i64::from(OUTPUT_WIDTH)) as usize;
    let y1 = (layer.y + layer.tile_h as i64).min(i64::from(OUTPUT_HEIGHT)) as usize;
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    let area = (x1 - x0) * (y1 - y0);
    count_color(pixels, x0, x1, y0, y1, color) * divisor >= area
}

fn wait_output_stable<F: FnMut(&[u8]) -> bool>(
    sess: &SessionProc,
    min_epoch: u64,
    timeout: Duration,
    mut accept: F,
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + timeout;
    let mut last: Option<Vec<u8>> = None;
    loop {
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        if quiet {
            if let Some((header, pixels)) = sess.read_output() {
                if header.epoch >= min_epoch && header.seq > 0 && accept(&pixels) {
                    if last.as_ref() == Some(&pixels) {
                        return (header, pixels);
                    }
                    last = Some(pixels);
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct SceneLayerInfo {
    stack_index: u64,
    surface: String,
    kind: String,
    x: i64,
    y: i64,
    tile_w: u64,
    tile_h: u64,
    src_w: u64,
    src_h: u64,
    window_id: Option<u64>,
}

fn scene_layers(sess: &SessionProc) -> Vec<SceneLayerInfo> {
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    array_field(&scene, "layers")
        .iter()
        .map(|layer| SceneLayerInfo {
            stack_index: layer
                .field("stack_index")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            surface: layer
                .field("surface")
                .and_then(JsonValue::as_str)
                .unwrap_or("-")
                .to_string(),
            kind: layer
                .field("kind")
                .and_then(JsonValue::as_str)
                .unwrap_or("-")
                .to_string(),
            x: layer.field("x").and_then(JsonValue::as_i64).unwrap_or(0),
            y: layer.field("y").and_then(JsonValue::as_i64).unwrap_or(0),
            tile_w: layer
                .field("tile_width")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            tile_h: layer
                .field("tile_height")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            src_w: layer
                .field("src_width")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            src_h: layer
                .field("src_height")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            window_id: layer.field("window_id").and_then(JsonValue::as_u64),
        })
        .collect()
}

fn scene_summary(layers: &[SceneLayerInfo]) -> String {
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

fn wait_scene_layers<F: FnMut(&[SceneLayerInfo]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    timeout: Duration,
    what: &str,
) -> Vec<SceneLayerInfo> {
    let deadline = Instant::now() + timeout;
    loop {
        let layers = scene_layers(sess);
        if pred(&layers) {
            return layers;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for scene {what}; layers={}",
                scene_summary(&layers)
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn parse_key_u32(line: &str, key: &str) -> u32 {
    let needle = format!("{key}=");
    line.split_whitespace()
        .find_map(|token| token.strip_prefix(&needle))
        .unwrap_or_else(|| panic!("missing {key} in {line:?}"))
        .parse()
        .unwrap_or_else(|_| panic!("bad {key} in {line:?}"))
}

fn parse_key_i32(line: &str, key: &str) -> i32 {
    let needle = format!("{key}=");
    line.split_whitespace()
        .find_map(|token| token.strip_prefix(&needle))
        .unwrap_or_else(|| panic!("missing {key} in {line:?}"))
        .parse()
        .unwrap_or_else(|_| panic!("bad {key} in {line:?}"))
}

#[derive(Clone, Debug)]
struct LogAllocation {
    w: u32,
    h: u32,
    items: Vec<(i32, i32, u32, u32)>,
}

fn parse_alloc_line(line: &str) -> LogAllocation {
    let w = parse_key_u32(line, "w");
    let h = parse_key_u32(line, "h");
    let mut items: Vec<(usize, (i32, i32, u32, u32))> = Vec::new();
    for token in line.split_whitespace() {
        let Some(rest) = token.strip_prefix('i') else {
            continue;
        };
        let Some((index_text, coords)) = rest.split_once('=') else {
            continue;
        };
        let Ok(index) = index_text.parse::<usize>() else {
            continue;
        };
        let parts: Vec<&str> = coords.split(',').collect();
        assert_eq!(parts.len(), 4, "bad item allocation {token:?} in {line:?}");
        let values: Vec<i32> = parts
            .iter()
            .map(|part| {
                part.parse::<i32>()
                    .unwrap_or_else(|_| panic!("bad alloc coord {part:?} in {line:?}"))
            })
            .collect();
        assert!(
            values[0] >= 0 && values[1] >= 0 && values[2] > 0 && values[3] > 0,
            "invalid item allocation {token:?} in {line:?}"
        );
        items.push((
            index,
            (values[0], values[1], values[2] as u32, values[3] as u32),
        ));
    }
    items.sort_by_key(|(index, _)| *index);
    let mut out = Vec::new();
    for (expected, (index, rect)) in items.into_iter().enumerate() {
        assert_eq!(index, expected, "non-contiguous item indices in {line:?}");
        out.push(rect);
    }
    LogAllocation { w, h, items: out }
}

fn format_items(alloc: &LogAllocation) -> String {
    alloc
        .items
        .iter()
        .enumerate()
        .map(|(index, (x, y, w, h))| format!("i{index}={x},{y},{w},{h}"))
        .collect::<Vec<_>>()
        .join(";")
}

fn wait_log_prefix_count(
    app: &mut AppProc,
    prefix: &str,
    min_count: usize,
    timeout: Duration,
) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        let lines: Vec<String> = app
            .log_text()
            .lines()
            .filter(|line| line.starts_with(prefix))
            .map(str::to_string)
            .collect();
        if lines.len() >= min_count {
            return lines.last().expect("matching log line").clone();
        }
        if !app.alive() {
            panic!(
                "app {} exited waiting for {min_count} x prefix {prefix:?}; log={:?} err={:?} out={:?}",
                app.pid,
                app.log_text(),
                app.err_text(),
                app.out_text()
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {min_count} x prefix {prefix:?}; log={:?} err={:?} out={:?}",
                app.log_text(),
                app.err_text(),
                app.out_text()
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn synth_ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn synth_move(sess: &SessionProc, x: i32, y: i32) -> String {
    let response = synth_ctl_ok(sess, &format!("synthetic-pointer-move {x} {y}"));
    assert!(
        response.contains("applied"),
        "synthetic-pointer-move {x} {y} unexpected: {response}"
    );
    response
}

fn synth_button(sess: &SessionProc, button: u32, pressed: bool) -> String {
    let state = if pressed { "pressed" } else { "released" };
    synth_ctl_ok(sess, &format!("synthetic-pointer-button {button} {state}"))
}

fn synth_click(sess: &SessionProc, x: i32, y: i32) {
    let _ = synth_move(sess, x, y);
    thread::sleep(Duration::from_millis(10));
    let press = synth_button(sess, BTN_LEFT, true);
    assert!(
        press.contains("applied") || press.contains("consumed"),
        "button press at ({x},{y}) unexpected: {press}"
    );
    thread::sleep(Duration::from_millis(10));
    let release = synth_button(sess, BTN_LEFT, false);
    assert!(
        release.contains("applied") || release.contains("consumed") || release.contains("no-focus"),
        "button release at ({x},{y}) unexpected: {release}"
    );
    thread::sleep(Duration::from_millis(10));
}

fn synth_key_tap(sess: &SessionProc, keycode: u32) -> String {
    let press = synth_ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("applied") || press.contains("consumed"),
        "key press {keycode} unexpected: {press}"
    );
    thread::sleep(Duration::from_millis(10));
    let release = synth_ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    // A press consumed to dismiss a grabbing popup (Escape) never enters the
    // held-key set, so its paired release is legitimately ignored.
    assert!(
        release.contains("applied")
            || release.contains("consumed")
            || release.contains("no-focus")
            || release.contains("ignored"),
        "key release {keycode} unexpected: {release}"
    );
    press
}

fn item_center(scene: &SceneLayerInfo, alloc: &LogAllocation, index: usize) -> (i32, i32) {
    let Some(&(x, y, w, h)) = alloc.items.get(index) else {
        panic!("missing item {index} in {alloc:?}");
    };
    assert!(
        x >= 0 && y >= 0 && x + w as i32 <= alloc.w as i32 && y + h as i32 <= alloc.h as i32,
        "item {index} outside menu allocation: alloc={alloc:?}"
    );
    let center_x = scene.x + i64::from(x) + i64::from(w) / 2;
    let center_y = scene.y + i64::from(y) + i64::from(h) / 2;
    (
        i32::try_from(center_x).expect("item center x"),
        i32::try_from(center_y).expect("item center y"),
    )
}

fn assert_submenu_constrained(submenu: &SceneLayerInfo, menu: &SceneLayerInfo) {
    assert!(
        submenu.x >= 0 && submenu.y >= 0,
        "submenu outside output origin: {submenu:?}"
    );
    assert!(
        submenu.x + submenu.tile_w as i64 <= i64::from(OUTPUT_WIDTH),
        "submenu not constrained to output width: menu={menu:?} submenu={submenu:?}"
    );
    assert!(
        submenu.y + submenu.tile_h as i64 <= i64::from(OUTPUT_HEIGHT),
        "submenu not constrained to output height: menu={menu:?} submenu={submenu:?}"
    );
    let raw_right = menu.x + menu.tile_w as i64;
    assert!(
        raw_right + submenu.tile_w as i64 > i64::from(OUTPUT_WIDTH),
        "fixture geometry must require right-edge constraint resolution: menu={menu:?} submenu={submenu:?}"
    );
}

fn open_real_menu(
    sess: &SessionProc,
    bar: &mut AppProc,
    bar_key: &str,
    button_point: (i32, i32),
    map_count: usize,
) -> (SceneLayerInfo, LogAllocation) {
    let _ = synth_move(sess, button_point.0, button_point.1);
    sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|v| v == bar_key),
        T,
        "pointer over GTK layer bar Menu button",
    );
    synth_click(sess, button_point.0, button_point.1);
    wait_log_line_count(bar, "menu-mapped", map_count, LOG_T);
    let geometry_line = wait_log_prefix_count(bar, "menu-geometry ", map_count, LOG_T);
    let alloc = parse_alloc_line(&geometry_line);
    assert_eq!(alloc.items.len(), 2, "menu geometry line={geometry_line}");
    assert!(alloc.w >= 140, "menu width too small: {geometry_line}");
    let scene = wait_scene_layers(
        sess,
        |layers| {
            layers.len() == 2
                && layers[0].surface == bar_key
                && layers[1].surface != bar_key
                && layers[1].window_id.is_none()
                && layers[1].stack_index > layers[0].stack_index
                && layers[1].tile_w == u64::from(alloc.w)
                && layers[1].tile_h == u64::from(alloc.h)
        },
        T,
        "real GTK layer menu popup scene",
    );
    let layer = scene[1].clone();
    assert!(
        layer.x >= 0 && layer.y >= 24,
        "menu popup must drop below the top bar: {layer:?}"
    );
    assert!(
        layer.x + layer.tile_w as i64 <= i64::from(OUTPUT_WIDTH)
            && layer.y + layer.tile_h as i64 <= i64::from(OUTPUT_HEIGHT),
        "menu popup outside output: {layer:?}"
    );
    let menu_key = layer.surface.clone();
    sess.wait_status(
        |s| {
            s.get("pointer_focus").is_some_and(|v| v == &menu_key)
                && s.get("keyboard_focus").is_some_and(|v| v == &menu_key)
        },
        T,
        "grabbing menu popup owns pointer/keyboard focus",
    );
    wait_quiet(sess, "real GTK layer menu presented");
    let _ = wait_output_stable(
        sess,
        1,
        T,
        |pixels| bar_band_ok(pixels) && popup_color_ok(pixels, &layer, MENU_BG_COL, 3),
        "real GTK layer menu pixels",
    );
    (layer, alloc)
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

    // Second popup: keyboard focus on grabbing popup; the fixture selects the
    // first item on map, so Down moves selection to Option Beta and Return
    // activates it.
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
    wait_log_line_count(&mut gtk, "menu-selected=Option Beta", 1, LOG_T);
    thread::sleep(Duration::from_millis(80));
    let (_, ret) = key_tap(&sess, gtk_id, &session, Some(layout), KEY_RETURN, 0);
    assert_dispatched(&ret, "key");
    wait_log_line_count(&mut gtk, "menu-activated=Option Beta", 1, LOG_T);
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
            x: SUBMIT_POINT.0 as i32,
            y: SUBMIT_POINT.1 as i32,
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

#[ignore = "run via ./lab/run real-apps-court (bounded real GTK3/Qt6 software-headless court)"]
#[test]
fn real_gtk_layer_shell_bar_menu_submenu_recovery() {
    let started = Instant::now();
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let fixture_dir = sess.runtime_dir.join("fixtures");
    let bar_bin = compile_fixture(
        &fixture_dir,
        "gtk_layer_bar.c",
        GTK_LAYER_BAR_SRC,
        "pikes-gtk-layer-bar",
        "gcc",
        "gtk-layer-shell-0 gtk+-3.0",
        &[],
    );
    let gtk_version = pkg_version("gtk+-3.0");
    let gls_version = pkg_version("gtk-layer-shell-0");
    println!(
        "real-apps-court: layer-bar toolkits gtk3={gtk_version} gtk-layer-shell={gls_version}"
    );

    let mut bar = spawn_app(&sess, &bar_bin, "gtk_layer_bar", AppKind::Gtk);
    wait_log_line(&mut bar, "ready", APP_T);

    // Real layer bar configure/ack/map in the authority layer layout.
    let deadline = Instant::now() + APP_T;
    let (bar_status, bar_entry, bar_key) = loop {
        let status = sess.status();
        let layout = parse_layer_layout(&status).unwrap_or_default();
        if status.get("phase").is_some_and(|v| v == "running")
            && status.get("accepted_connections").is_some_and(|v| v == "1")
            && status.get("active_connections").is_some_and(|v| v == "1")
            && layout.len() == 1
            && parse_usable_area(&status).ok() == Some((0, 24, 320, 216))
        {
            let entry = layout[0].clone();
            // gtk-layer-shell requests width 0 for left+right anchored layer
            // surfaces (compositor owns the width); the fixture's GTK default
            // and allocation are 320x24 and Pikes configures 320x24 here.
            if entry.layer == LAYER_KIND_TOP
                && entry.anchors == BAR_ANCHORS_TOP_SIDES
                && entry.req_w == 0
                && entry.req_h == 24
                && entry.exclusive_zone == 24
                && entry.keyboard == KEYBOARD_ON_DEMAND
                && entry.x == 0
                && entry.y == 0
                && entry.width == 320
                && entry.height == 24
                && entry.mapped
                && entry.initial_configured
                && entry.configured
                && entry.acked_serial == Some(entry.serial)
                && entry.namespace_len == GTK_LAYER_BAR_NAMESPACE_LEN
            {
                let key = entry.key();
                break (status, entry, key);
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for real GTK layer bar mapped; status={status:?}");
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(bar_status["layer_count"], "1");
    assert_eq!(bar_status["layer_mapped"], "1");
    assert_eq!(bar_status["layer_configured"], "1");
    assert_eq!(bar_status["usable_area"], "0,24,320,216");

    let bar_cfg_line = wait_log_prefix_count(&mut bar, "bar-configured ", 1, LOG_T);
    assert_eq!(
        parse_key_u32(&bar_cfg_line, "w"),
        320,
        "line={bar_cfg_line}"
    );
    assert_eq!(parse_key_u32(&bar_cfg_line, "h"), 24, "line={bar_cfg_line}");
    let bar_alloc_line = wait_log_prefix_count(&mut bar, "bar-allocation ", 1, LOG_T);
    assert_eq!(
        parse_key_u32(&bar_alloc_line, "x"),
        0,
        "line={bar_alloc_line}"
    );
    assert_eq!(
        parse_key_u32(&bar_alloc_line, "y"),
        0,
        "line={bar_alloc_line}"
    );
    assert_eq!(
        parse_key_u32(&bar_alloc_line, "w"),
        320,
        "line={bar_alloc_line}"
    );
    assert_eq!(
        parse_key_u32(&bar_alloc_line, "h"),
        24,
        "line={bar_alloc_line}"
    );
    let button_alloc_line = wait_log_prefix_count(&mut bar, "button-allocation ", 1, LOG_T);
    let button_x = parse_key_i32(&button_alloc_line, "x");
    let button_y = parse_key_i32(&button_alloc_line, "y");
    let button_w = parse_key_u32(&button_alloc_line, "w");
    let button_h = parse_key_u32(&button_alloc_line, "h");
    assert_eq!(
        (button_x, button_y, button_w, button_h),
        (16, 0, 100, 24),
        "button allocation line={button_alloc_line}"
    );
    let button_point = (
        button_x + button_w as i32 / 2,
        button_y + button_h as i32 / 2,
    );

    // Independent output-pixel oracle for the bar band and empty root below.
    let (_, bar_only) = wait_output_stable(&sess, 1, T, bar_pixels_ok, "GTK layer bar pixels");
    let initial_scene = wait_scene_layers(
        &sess,
        |layers| {
            layers.len() == 1
                && layers[0].surface == bar_key
                && layers[0].kind == "top"
                && layers[0].x == 0
                && layers[0].y == 0
                && layers[0].tile_w == 320
                && layers[0].tile_h == 24
        },
        T,
        "GTK layer bar scene",
    );
    let bar_scene_layer = initial_scene[0].clone();
    bar.assert_alive("initial GTK layer bar map");

    // --- Scenario 1: open menu, open real submenu, activate Sub B ---
    let (menu_layer, menu_alloc) = open_real_menu(&sess, &mut bar, &bar_key, button_point, 1);
    let menu_key = menu_layer.surface.clone();
    let (more_x, more_y) = item_center(&menu_layer, &menu_alloc, 1);
    let _ = synth_move(&sess, more_x, more_y);
    thread::sleep(Duration::from_millis(20));
    synth_click(&sess, more_x, more_y);
    wait_log_line_count(&mut bar, "submenu-mapped", 1, LOG_T);
    let submenu_geom_line = wait_log_prefix_count(&mut bar, "submenu-geometry ", 1, LOG_T);
    let submenu_alloc = parse_alloc_line(&submenu_geom_line);
    assert_eq!(
        submenu_alloc.items.len(),
        2,
        "submenu geometry line={submenu_geom_line}"
    );
    assert!(
        submenu_alloc.w >= 180,
        "submenu width too small: {submenu_geom_line}"
    );
    let both_scene = wait_scene_layers(
        &sess,
        |layers| {
            layers.len() == 3
                && layers[0].surface == bar_key
                && layers[1].surface == menu_key
                && layers[2].surface != menu_key
                && layers[2].surface != bar_key
                && layers[2].window_id.is_none()
                && layers[2].stack_index > layers[1].stack_index
                && layers[2].tile_w == u64::from(submenu_alloc.w)
                && layers[2].tile_h == u64::from(submenu_alloc.h)
        },
        T,
        "real GTK layer submenu popup scene",
    );
    let submenu_layer = both_scene[2].clone();
    let submenu_key = submenu_layer.surface.clone();
    assert_submenu_constrained(&submenu_layer, &menu_layer);
    let _ = sess.wait_status(
        |s| {
            let pointer = s.get("pointer_focus").map(String::as_str);
            let keyboard = s.get("keyboard_focus").map(String::as_str);
            let focused = |focus: Option<&str>| {
                focus == Some(menu_key.as_str()) || focus == Some(submenu_key.as_str())
            };
            focused(pointer) && focused(keyboard) && pointer == keyboard
        },
        T,
        "submenu/popup grab pointer-keyboard focus routing",
    );
    wait_quiet(&sess, "real GTK layer submenu presented");
    let (_, submenu_pixels) = wait_output_stable(
        &sess,
        1,
        T,
        |pixels| {
            bar_band_ok(pixels)
                && popup_color_ok(pixels, &menu_layer, MENU_BG_COL, 4)
                && popup_color_ok(pixels, &submenu_layer, MENU_BG_COL, 5)
        },
        "real GTK layer menu+submenu pixels",
    );
    assert_ne!(submenu_pixels, bar_only);

    let (sub_b_x, sub_b_y) = item_center(&submenu_layer, &submenu_alloc, 1);
    let _ = synth_move(&sess, sub_b_x, sub_b_y);
    synth_click(&sess, sub_b_x, sub_b_y);
    wait_log_line(&mut bar, "submenu-activated=sub-b", LOG_T);
    wait_log_line(&mut bar, "submenu-closed", LOG_T);
    wait_log_line(&mut bar, "menu-closed", LOG_T);
    let _ = wait_scene_layers(
        &sess,
        |layers| {
            layers.len() == 1
                && layers[0].surface == bar_key
                && layers[0].kind == "top"
                && layers[0].tile_w == 320
                && layers[0].tile_h == 24
        },
        T,
        "scene back to layer bar only after submenu activation",
    );
    let closed_scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    assert_eq!(u64_field(&closed_scene, "visible_count"), 1);
    assert_eq!(u64_field(&closed_scene, "retained_count"), 1);
    assert_eq!(u64_field(&closed_scene, "hidden_retained"), 0);
    wait_quiet(&sess, "submenu item activation closed popups");
    let (_, after_submenu_pixels) = wait_output_stable(
        &sess,
        1,
        T,
        bar_pixels_ok,
        "bar-only pixels after submenu activation",
    );
    assert_eq!(
        after_submenu_pixels, bar_only,
        "popup pixels remained after submenu activation"
    );
    let reverted = sess.wait_status(
        |s| {
            let pointer = s.get("pointer_focus").map(String::as_str);
            let keyboard = s.get("keyboard_focus").map(String::as_str);
            keyboard == Some(bar_key.as_str())
                && pointer != Some(menu_key.as_str())
                && pointer != Some(submenu_key.as_str())
        },
        T,
        "input reverts to layer bar after menu close",
    );
    assert_eq!(reverted["keys_down"], "0");
    assert_eq!(reverted["modifiers_active"], "0");
    let _ = synth_move(&sess, 200, 12);
    let _ = sess.wait_status(
        |s| {
            s.get("pointer_focus").is_some_and(|v| v == &bar_key)
                && s.get("keyboard_focus").is_some_and(|v| v == &bar_key)
        },
        T,
        "pointer focus on layer bar after menu close",
    );
    // No popup resurrection over the former popup area or on bar interaction.
    let mapped_before = log_count(&bar, "menu-mapped");
    let _ = synth_move(
        &sess,
        (menu_layer.x + menu_layer.tile_w as i64 / 2) as i32,
        (menu_layer.y + menu_layer.tile_h as i64 / 2) as i32,
    );
    thread::sleep(Duration::from_millis(80));
    let _ = synth_move(&sess, 200, 12);
    synth_click(&sess, 200, 12);
    wait_quiet(&sess, "layer bar background click");
    assert_eq!(
        log_count(&bar, "menu-mapped"),
        mapped_before,
        "popup resurrected on bar interaction"
    );
    let _ = wait_scene_layers(
        &sess,
        |layers| layers.len() == 1 && layers[0].surface == bar_key,
        T,
        "scene remains layer bar only after bar interaction",
    );
    let (_, after_bar_click_pixels) = wait_output_stable(
        &sess,
        1,
        T,
        bar_pixels_ok,
        "bar-only pixels after bar background click",
    );
    assert_eq!(after_bar_click_pixels, bar_only);

    // --- Scenario 2: Escape dismissal/null-buffer lifecycle ---
    let (menu_layer_2, _menu_alloc_2) = open_real_menu(&sess, &mut bar, &bar_key, button_point, 2);
    let escape_press = synth_key_tap(&sess, KEY_ESC);
    assert!(
        escape_press.contains("consumed"),
        "Escape must dismiss the grabbing layer popup: {escape_press}"
    );
    wait_log_line_count(&mut bar, "menu-closed", 2, LOG_T);
    let _ = wait_scene_layers(
        &sess,
        |layers| {
            layers.len() == 1
                && layers[0].surface == bar_key
                && layers[0].kind == "top"
                && layers[0].tile_w == 320
                && layers[0].tile_h == 24
        },
        T,
        "scene back to layer bar only after Escape",
    );
    wait_quiet(&sess, "Escape dismissed layer menu");
    let (_, after_escape_pixels) =
        wait_output_stable(&sess, 1, T, bar_pixels_ok, "bar-only pixels after Escape");
    assert_eq!(
        after_escape_pixels, bar_only,
        "Escape left stale popup pixels"
    );
    let after_escape_status = sess.wait_status(
        |s| {
            s.get("pointer_focus").is_some_and(|v| v == &bar_key)
                && s.get("keyboard_focus").is_some_and(|v| v == &bar_key)
        },
        T,
        "focus restored to layer bar after Escape",
    );
    assert_ne!(after_escape_status["keyboard_focus"], menu_layer_2.surface);
    assert_ne!(after_escape_status["pointer_focus"], menu_layer_2.surface);
    assert_eq!(after_escape_status["keys_down"], "0");
    assert_eq!(after_escape_status["modifiers_active"], "0");

    // --- Scenario 3: first-level real menu item activation (One) ---
    let (menu_layer_3, menu_alloc_3) = open_real_menu(&sess, &mut bar, &bar_key, button_point, 3);
    let (one_x, one_y) = item_center(&menu_layer_3, &menu_alloc_3, 0);
    let _ = synth_move(&sess, one_x, one_y);
    synth_click(&sess, one_x, one_y);
    wait_log_line(&mut bar, "menu-activated=one", LOG_T);
    wait_log_line_count(&mut bar, "menu-closed", 3, LOG_T);
    let _ = wait_scene_layers(
        &sess,
        |layers| layers.len() == 1 && layers[0].surface == bar_key,
        T,
        "scene back to layer bar only after menu item activation",
    );
    wait_quiet(&sess, "menu item One activated");
    let (_, after_one_pixels) = wait_output_stable(
        &sess,
        1,
        T,
        bar_pixels_ok,
        "bar-only pixels after menu item activation",
    );
    assert_eq!(after_one_pixels, bar_only);

    // --- Scenario 4: outside click consumes press and dismisses popup ---
    let (_menu_layer_4, _menu_alloc_4) = open_real_menu(&sess, &mut bar, &bar_key, button_point, 4);
    let _ = synth_move(&sess, 240, 200);
    thread::sleep(Duration::from_millis(10));
    let outside_press = synth_button(&sess, BTN_LEFT, true);
    assert!(
        outside_press.contains("consumed"),
        "outside press should be consumed by popup dismissal: {outside_press}"
    );
    let _ = synth_button(&sess, BTN_LEFT, false);
    wait_log_line_count(&mut bar, "menu-closed", 4, LOG_T);
    let _ = wait_scene_layers(
        &sess,
        |layers| layers.len() == 1 && layers[0].surface == bar_key,
        T,
        "scene back to layer bar only after outside click",
    );
    wait_quiet(&sess, "outside click dismissed layer menu");
    let (_, after_outside_pixels) = wait_output_stable(
        &sess,
        1,
        T,
        bar_pixels_ok,
        "bar-only pixels after outside click",
    );
    assert_eq!(after_outside_pixels, bar_only);
    assert_eq!(log_count(&bar, "menu-mapped"), 4);

    // --- Scenario 5: worker SIGKILL with real submenu open, then recover ---
    let (menu_layer_5, menu_alloc_5) = open_real_menu(&sess, &mut bar, &bar_key, button_point, 5);
    let (more5_x, more5_y) = item_center(&menu_layer_5, &menu_alloc_5, 1);
    let _ = synth_move(&sess, more5_x, more5_y);
    thread::sleep(Duration::from_millis(20));
    synth_click(&sess, more5_x, more5_y);
    wait_log_line_count(&mut bar, "submenu-mapped", 2, LOG_T);
    let submenu_geom_line_5 = wait_log_prefix_count(&mut bar, "submenu-geometry ", 2, LOG_T);
    let submenu_alloc_5 = parse_alloc_line(&submenu_geom_line_5);
    assert_eq!(submenu_alloc_5.items.len(), 2);
    let pre_kill_scene = wait_scene_layers(
        &sess,
        |layers| {
            layers.len() == 3
                && layers[0].surface == bar_key
                && layers[1].surface == menu_layer_5.surface
                && layers[2].surface != menu_layer_5.surface
                && layers[2].surface != bar_key
                && layers[2].window_id.is_none()
                && layers[2].stack_index > layers[1].stack_index
                && layers[2].tile_w == u64::from(submenu_alloc_5.w)
                && layers[2].tile_h == u64::from(submenu_alloc_5.h)
        },
        T,
        "real GTK layer submenu popup scene before worker kill",
    );
    let submenu_layer_5 = pre_kill_scene[2].clone();
    assert_submenu_constrained(&submenu_layer_5, &menu_layer_5);
    wait_quiet(&sess, "real GTK layer submenu presented before worker kill");
    let (pre_kill_header, pre_kill_pixels) = wait_output_stable(
        &sess,
        1,
        T,
        |pixels| {
            bar_band_ok(pixels)
                && popup_color_ok(pixels, &menu_layer_5, MENU_BG_COL, 4)
                && popup_color_ok(pixels, &submenu_layer_5, MENU_BG_COL, 5)
        },
        "real GTK layer menu+submenu pixels before worker kill",
    );
    let pre_kill_status = sess.status();
    let epoch_before = sess.epoch();
    let worker_before = sess.worker_pid();
    let accepted_before = pre_kill_status["accepted_connections"].clone();
    let active_before = pre_kill_status["active_connections"].clone();
    let ids_before = pre_kill_status["active_connection_ids"].clone();
    let bar_pid = bar.pid;
    let ready_before = log_count(&bar, "ready");
    assert_eq!(accepted_before, "1");
    assert_eq!(active_before, "1");
    assert_eq!(ready_before, 1);

    sess.kill_worker(Signal::KILL);
    let recovered_running = sess.wait_epoch_running(epoch_before + 1, T);
    wait_quiet(&sess, "replacement worker running with open layer submenu");
    assert_eq!(recovered_running["phase"], "running");
    bar.assert_alive("worker kill recovery with open layer submenu");
    assert_eq!(bar.pid, bar_pid, "GTK layer bar process replaced");
    assert_eq!(
        log_count(&bar, "ready"),
        ready_before,
        "GTK layer bar reconnected/restarted"
    );
    let worker_after = sess.worker_pid();
    assert_ne!(
        worker_after, worker_before,
        "worker pid unchanged after SIGKILL"
    );
    let status_after = sess.status();
    assert_eq!(status_after["accepted_connections"], accepted_before);
    assert_eq!(status_after["active_connections"], active_before);
    assert_eq!(status_after["active_connection_ids"], ids_before);
    assert_eq!(status_after["layer_count"], "1");
    assert_eq!(status_after["layer_mapped"], "1");
    assert_eq!(status_after["layer_configured"], "1");
    assert_eq!(status_after["usable_area"], "0,24,320,216");
    let restored_scene = wait_scene_layers(
        &sess,
        |layers| layers == pre_kill_scene.as_slice(),
        T,
        "restored layer bar+menu+submenu scene after worker kill",
    );
    assert_eq!(restored_scene, pre_kill_scene);
    let (restored_header, restored_pixels) = wait_output_stable(
        &sess,
        epoch_before + 1,
        T,
        |pixels| pixels == pre_kill_pixels.as_slice(),
        "byte-exact restored layer bar+menu+submenu pixels after worker kill",
    );
    assert!(restored_header.epoch > pre_kill_header.epoch);
    assert_eq!(restored_header.epoch, epoch_before + 1);
    assert_eq!(
        restored_pixels, pre_kill_pixels,
        "restored layer popup pixels differ after worker kill"
    );

    let (recovered_sub_a_x, recovered_sub_a_y) = item_center(&submenu_layer_5, &submenu_alloc_5, 0);
    let (recovered_sub_b_x, recovered_sub_b_y) = item_center(&submenu_layer_5, &submenu_alloc_5, 1);
    let sub_a_before = log_count(&bar, "submenu-selected=sub-a");
    let _ = synth_move(&sess, recovered_sub_a_x, recovered_sub_a_y);
    wait_log_line_count(&mut bar, "submenu-selected=sub-a", sub_a_before + 1, LOG_T);
    let _ = synth_move(&sess, recovered_sub_b_x, recovered_sub_b_y);
    thread::sleep(Duration::from_millis(20));
    synth_click(&sess, recovered_sub_b_x, recovered_sub_b_y);
    wait_log_line_count(&mut bar, "submenu-activated=sub-b", 2, LOG_T);
    wait_log_line_count(&mut bar, "submenu-closed", 2, LOG_T);
    wait_log_line_count(&mut bar, "menu-closed", 5, LOG_T);
    let _ = wait_scene_layers(
        &sess,
        |layers| {
            layers.len() == 1
                && layers[0].surface == bar_key
                && layers[0].kind == "top"
                && layers[0].tile_w == 320
                && layers[0].tile_h == 24
        },
        T,
        "scene back to layer bar only after recovery activation",
    );
    wait_quiet(&sess, "submenu item activation after worker recovery");
    let (_, after_recovery_pixels) = wait_output_stable(
        &sess,
        epoch_before + 1,
        T,
        bar_pixels_ok,
        "bar-only pixels after recovery activation",
    );
    assert_eq!(
        after_recovery_pixels, bar_only,
        "popup pixels remained after recovery activation"
    );
    let _ = synth_move(&sess, 200, 12);
    let final_focus = sess.wait_status(
        |s| {
            s.get("pointer_focus").is_some_and(|v| v == &bar_key)
                && s.get("keyboard_focus").is_some_and(|v| v == &bar_key)
        },
        T,
        "input restored to layer bar after recovery activation",
    );
    assert_eq!(final_focus["phase"], "running");
    assert_eq!(final_focus["keys_down"], "0");
    assert_eq!(final_focus["modifiers_active"], "0");

    // Bounded fixture log and closure counters.
    assert_eq!(log_count(&bar, "menu-mapped"), 5);
    assert_eq!(log_prefix_count(&bar, "menu-geometry "), 5);
    assert_eq!(log_count(&bar, "submenu-mapped"), 2);
    assert_eq!(log_prefix_count(&bar, "submenu-geometry "), 2);
    assert_eq!(log_count(&bar, "menu-button-clicked"), 5);
    assert_eq!(log_count(&bar, "menu-closed"), 5);
    assert_eq!(log_count(&bar, "submenu-closed"), 2);
    assert_eq!(log_count(&bar, "menu-activated=one"), 1);
    assert_eq!(log_count(&bar, "submenu-activated=sub-b"), 2);
    assert!(
        bar.log_text().contains("menu-selected="),
        "menu select log missing: {:?}",
        bar.log_text()
    );
    assert!(
        bar.log_text().contains("submenu-selected="),
        "submenu select log missing: {:?}",
        bar.log_text()
    );
    assert!(
        bar.log_text().lines().count() < 256,
        "GTK layer bar log not bounded: {} lines",
        bar.log_text().lines().count()
    );
    let bar_err = bar.err_text();
    assert!(
        !bar_err.contains("Protocol error") && !bar_err.contains("Lost connection"),
        "GTK layer bar stderr: {bar_err}"
    );
    assert!(!bar.log_text().contains("layer-init-failed"));
    bar.assert_alive("final");

    // Truthful status/inspect facts and no raw app metadata/pixel leak.
    let workspace = inspect_workspace(&sess);
    assert!(
        array_field(&workspace, "windows").is_empty(),
        "layer bar must not appear as a WM window: {workspace:?}"
    );
    let scene_raw = sess.control(
        &ControlCommand::Inspect {
            target: InspectTarget::Scene,
        }
        .render_request_json(),
    );
    assert!(!scene_raw.contains("P6\n"));
    for needle in ["Sub A", "Sub B", "sub-b", "menu-activated=sub-b"] {
        assert!(
            !scene_raw.contains(needle),
            "scene leaked raw app metadata {needle:?}: {scene_raw}"
        );
    }
    assert_no_raw_leak(
        &sess,
        &[
            "Sub A",
            "Sub B",
            "menu-activated=sub-b",
            "submenu-activated=sub-b",
        ],
    );

    let elapsed_ms = started.elapsed().as_millis();
    let mut summary_lines = vec![
        "test=real_gtk_layer_shell_bar_menu_submenu_recovery".to_string(),
        "result=PASS".to_string(),
        "backend=software-headless".to_string(),
        "scope=real-gtk3-gtk-layer-shell-layer-bar".to_string(),
        format!("toolkits=gtk3-{gtk_version}+gtk-layer-shell-{gls_version}"),
        "fixture=unmodified GTK3 gtk-layer-shell layer bar compiled offline with gcc/pkg-config".to_string(),
        "bar_namespace=pikes-gtk-layer-bar".to_string(),
        format!(
            "bar_layout=layer={}:anchors={}:req={}x{}:zone={}:keyboard={}:rect={},{},{}x{}:usable=0,24,320x216",
            bar_entry.layer,
            bar_entry.anchors,
            bar_entry.req_w,
            bar_entry.req_h,
            bar_entry.exclusive_zone,
            bar_entry.keyboard,
            bar_entry.x,
            bar_entry.y,
            bar_entry.width,
            bar_entry.height
        ),
        format!(
            "bar_scene=surface={}:kind={}:x={}:y={}:tile={}x{}",
            bar_scene_layer.surface,
            bar_scene_layer.kind,
            bar_scene_layer.x,
            bar_scene_layer.y,
            bar_scene_layer.tile_w,
            bar_scene_layer.tile_h
        ),
        format!(
            "menu_scene=surface={}:x={}:y={}:tile={}x{}:stack={}",
            menu_layer.surface,
            menu_layer.x,
            menu_layer.y,
            menu_layer.tile_w,
            menu_layer.tile_h,
            menu_layer.stack_index
        ),
        format!(
            "menu_geometry=w={}:h={}:items={}",
            menu_alloc.w,
            menu_alloc.h,
            format_items(&menu_alloc)
        ),
        format!(
            "submenu_scene=surface={}:x={}:y={}:tile={}x{}:stack={}:constrained=yes",
            submenu_layer.surface,
            submenu_layer.x,
            submenu_layer.y,
            submenu_layer.tile_w,
            submenu_layer.tile_h,
            submenu_layer.stack_index
        ),
        format!(
            "submenu_geometry=w={}:h={}:items={}",
            submenu_alloc.w,
            submenu_alloc.h,
            format_items(&submenu_alloc)
        ),
        "activation=menu-activated=one,submenu-activated=sub-b".to_string(),
        "dismissals=item-activation,escape,outside-click".to_string(),
        "menu_opens=5:menu_closes=5:submenu_maps=2:submenu_closes=2".to_string(),
        format!(
            "worker_recovery=epoch {}->{}:worker_pid {}->{}:accepted_connections={}:active_connections={}:connection_ids={}",
            epoch_before,
            restored_header.epoch,
            worker_before,
            worker_after,
            status_after["accepted_connections"],
            status_after["active_connections"],
            status_after["active_connection_ids"]
        ),
        "recovery_pixels=byte-exact:scene_restored=yes:connection_preserved=yes".to_string(),
        format!(
            "input_focus_after_close=pointer={}:keyboard={}",
            final_focus["pointer_focus"], final_focus["keyboard_focus"]
        ),
        "journal_raw_leak=none:workspace_windows=0".to_string(),
        "chromium=NOT_RUN".to_string(),
        "firefox=NOT_RUN".to_string(),
        "electron=NOT_RUN".to_string(),
        "quickshell_omarchy_shell_menu=NOT_RUN".to_string(),
        "nested_parent_hidden=NOT_RUN".to_string(),
        "physical_gpu_presentation=NOT_RUN".to_string(),
        format!("elapsed_ms={elapsed_ms}"),
    ];
    summary_lines.push(String::new());
    let summary = summary_lines.join("\n");
    write_artifact("layer-bar", &summary);
    println!(
        "real-apps-court: layer-bar PASS backend=software-headless toolkits=gtk3-{gtk_version}+gtk-layer-shell-{gls_version} bar=320x24 zone=24 menus=5 popup_layers=2 recovery_epoch={epoch_before}->{} elapsed_ms={elapsed_ms}",
        restored_header.epoch
    );
    bar.terminate();
    sess.quit();
}
