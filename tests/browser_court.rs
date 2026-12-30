//! Bounded real unmodified Chromium workload court (ignored; run via
//! `./lab/run browser-court` on the optional pinned browser image layer).
//!
//! Launches the real pinned `/usr/bin/chromium` process (Chromium 159.0.8154.112,
//! Arch package `chromium 159.0.8154.112-1` at snapshot 2026/12/20) with a
//! fixed local `file://` page through a real Wayland connection to the
//! production Pikes software-headless authority. The page's own JavaScript
//! state (`document.title`, bounded untrusted desktop metadata) and Chromium's
//! console/stderr log are the application oracles; Pikes only observes them via
//! standard inspect/control/capture and receives authorized target-bound input.
//! A capture-driven form/menu scenario discovers control positions from
//! successful captured pixels instead of blind scripted coordinates.
//!
//! Scope: software-headless presentation, one real unmodified Chromium
//! process, fixed local file page, fixed 320x240 headless output. Explicitly
//! NOT Firefox/Electron, NOT nested/parent-hidden, NOT physical GPU/present
//! ation, NOT general browser/desktop/GPU/video/Web-Store compatibility.

mod common;

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::capture::{
    array_field, assert_capture_error, bool_field, capture_raw, capture_request_json, fnv1a64,
    parse_ppm_p6, str_field, u64_field, CaptureReply,
};
use common::{LockFixtureClient, SessionProc, WmFixtureClient};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InputAction, InspectTarget,
    JsonValue,
};
use rustix::process::{kill_process_group, Pid, Signal};

const T: Duration = Duration::from_secs(10);
const ACT_T: Duration = Duration::from_secs(15);
const APP_T: Duration = Duration::from_secs(45);

const CHROMIUM_BIN: &str = "/usr/bin/chromium";
const PAGE_HTML: &str = include_str!("fixtures/chromium_page.html");
const TITLE_PREFIX: &str = "PIKESCHROM|";
const EXPECTED_APP_ID: &str = "pikes-chromium-fixture";

const BTN_LEFT: u32 = 272;
const MOD_SHIFT: u32 = 1;
const MOD_CTRL: u32 = 4;
const KEY_ESC: u32 = 1;
const KEY_RETURN: u32 = 28;
const KEY_A: u32 = 30;
const KEY_C: u32 = 46;
const KEY_V: u32 = 47;
const KEY_DOWN: u32 = 108;
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const UNRELATED_COL: [u8; 4] = [0x20, 0x40, 0x60, 0xFF];

// Fixture CSS control colors used by capture-driven observation; control
// positions are discovered from captured pixels, never hardcoded.
const CAPTURE_COLOR_TOLERANCE: u8 = 8;
const CAPTURE_DARK_SUM_THRESHOLD: u32 = 120;
const SUBMIT_COLOR: [u8; 3] = [0x33, 0x66, 0xcc];
const CUSTOM_TOGGLE_COLOR: [u8; 3] = [0x66, 0x99, 0x33];
const CUSTOM_BETA_COLOR: [u8; 3] = [0xcc, 0xcc, 0xcc];

// Fixed page layout coordinates (viewport origin == window content origin).
const INPUT_POINT: (u32, u32) = (80, 31);
const INPUT_END_POINT: (u32, u32) = (230, 31);
const SUBMIT_POINT: (u32, u32) = (66, 71);
const SELECT_POINT: (u32, u32) = (90, 111);
const CUSTOM_TOGGLE_POINT: (u32, u32) = (235, 111);
const CUSTOM_BETA_POINT: (u32, u32) = (235, 170);
const ANIMATE_POINT: (u32, u32) = (66, 151);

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

fn inspect_scene(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    })
}

struct InputBroker {
    stream: UnixStream,
}

impl InputBroker {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.input_socket_path()).expect("connect input.sock");
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .expect("input write timeout");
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

    fn keymap(&mut self, text: &[u8]) {
        let mut hex = String::with_capacity(text.len() * 2);
        for byte in text {
            hex.push_str(&format!("{byte:02x}"));
        }
        for (index, chunk) in hex.as_bytes().chunks(1800).enumerate() {
            let chunk = std::str::from_utf8(chunk).expect("hex ascii");
            self.send(&format!("keymap {} {} {chunk}", text.len(), index * 900));
        }
    }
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
    assert!(text.len() > 1000, "compiled {layout} keymap too small");
    text
}

fn js_encode_component(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(byte) {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn cli_agent_text(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    text: &str,
) -> (bool, String, String) {
    let window = window_id.to_string();
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args([
            "input",
            "--window",
            &window,
            "--session",
            session,
            "--json",
            "text",
            text,
        ])
        .args([
            "--runtime-dir",
            sess.runtime_dir.to_str().expect("runtime dir"),
        ])
        .output()
        .expect("run pikes input text CLI");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn wait_console_field(
    chromium: &ChromiumProc,
    key: &str,
    expected: &str,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if chromium
            .console_states()
            .iter()
            .any(|state| title_field(state, key) == Some(expected))
        {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn find_window_by_title(sess: &SessionProc) -> Option<JsonValue> {
    array_field(&inspect_workspace(sess), "windows")
        .iter()
        .find(|window| {
            window
                .field("title")
                .and_then(JsonValue::as_str)
                .is_some_and(|title| title.starts_with(TITLE_PREFIX))
        })
        .cloned()
}

fn wait_chromium_ready(sess: &SessionProc, timeout: Duration) -> JsonValue {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(entry) = find_window_by_title(sess) {
            let title = entry
                .field("title")
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            if title_field(title, "ready") == Some("1") {
                return entry;
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for Chromium page ready; workspace={:?}",
                inspect_workspace(sess)
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn wait_window_gone_by_title(sess: &SessionProc, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        if find_window_by_title(sess).is_none() {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for Chromium window gone; workspace={:?}",
                inspect_workspace(sess)
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn window_title(sess: &SessionProc, window_id: u64) -> String {
    array_field(&inspect_workspace(sess), "windows")
        .iter()
        .find(|window| window.field("window_id").and_then(JsonValue::as_u64) == Some(window_id))
        .and_then(|window| window.field("title").and_then(JsonValue::as_str))
        .unwrap_or("")
        .to_string()
}

fn title_field<'a>(title: &'a str, key: &str) -> Option<&'a str> {
    title.split('|').skip(1).find_map(|part| {
        part.strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
    })
}

fn wait_title_field(
    sess: &SessionProc,
    window_id: u64,
    key: &str,
    expected: &str,
    timeout: Duration,
) {
    let deadline = Instant::now() + timeout;
    loop {
        let title = window_title(sess, window_id);
        if title_field(&title, key) == Some(expected) {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for title {key}={expected:?}; last title={title:?} workspace={:?}",
                inspect_workspace(sess)
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn try_wait_title_field(
    sess: &SessionProc,
    window_id: u64,
    key: &str,
    expected: &str,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let title = window_title(sess, window_id);
        if title_field(&title, key) == Some(expected) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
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

/// Ensure the Chromium window is on the current workspace, visible and focused.
/// Returns the fresh session/layout generation after any focus transition.
fn focus_chromium(sess: &SessionProc, window_id: u64) -> (String, u64) {
    let workspace = inspect_workspace(sess);
    let entry = array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("window_id").and_then(JsonValue::as_u64) == Some(window_id))
        .cloned()
        .unwrap_or_else(|| panic!("window {window_id} missing while focusing"));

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
        wait_quiet(sess, "focus Chromium window");
    }
    session_and_layout(sess)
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
    point: (u32, u32),
) -> JsonValue {
    input_action(
        sess,
        window_id,
        session,
        layout,
        InputAction::PointerClick {
            x: point.0 as i32,
            y: point.1 as i32,
            button: BTN_LEFT,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PixelRect {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl PixelRect {
    fn width(self) -> u32 {
        self.right - self.left + 1
    }

    fn height(self) -> u32 {
        self.bottom - self.top + 1
    }

    fn area(self) -> u32 {
        self.width().saturating_mul(self.height())
    }

    fn center(self) -> (u32, u32) {
        ((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }

    fn describe(self) -> String {
        format!(
            "x={}..={} y={}..={} ({}x{})",
            self.left,
            self.right,
            self.top,
            self.bottom,
            self.width(),
            self.height()
        )
    }
}

struct CapturedPixels {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl CapturedPixels {
    fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let index = ((y * self.width + x) as usize) * 3;
        [self.rgb[index], self.rgb[index + 1], self.rgb[index + 2]]
    }
}

fn capture_pixels(
    sess: &SessionProc,
    window_id: u64,
    expected_layout: Option<u64>,
) -> (CaptureReply, CapturedPixels) {
    let reply = capture_app(sess, window_id, expected_layout);
    let image = reply
        .image
        .as_ref()
        .expect("successful capture must deliver an image descriptor");
    let (width, height, rgb) = parse_ppm_p6(image).unwrap_or_else(|e| panic!("parse PPM: {e}"));
    assert_eq!(
        rgb.len(),
        (width as usize) * (height as usize) * 3,
        "captured RGB payload length"
    );
    (reply, CapturedPixels { width, height, rgb })
}

fn color_near(pixel: [u8; 3], target: [u8; 3], tolerance: u8) -> bool {
    pixel[0].abs_diff(target[0]) <= tolerance
        && pixel[1].abs_diff(target[1]) <= tolerance
        && pixel[2].abs_diff(target[2]) <= tolerance
}

fn scan_pixels<F>(
    pixels: &CapturedPixels,
    region: (u32, u32, u32, u32),
    matches: F,
) -> Option<(PixelRect, usize)>
where
    F: Fn([u8; 3]) -> bool,
{
    let x_start = region.0.min(pixels.width);
    let y_start = region.1.min(pixels.height);
    let x_end = region.2.min(pixels.width);
    let y_end = region.3.min(pixels.height);
    let mut bbox: Option<PixelRect> = None;
    let mut count = 0usize;
    for y in y_start..y_end {
        for x in x_start..x_end {
            if matches(pixels.pixel(x, y)) {
                count += 1;
                let point = PixelRect {
                    left: x,
                    top: y,
                    right: x,
                    bottom: y,
                };
                bbox = Some(match bbox {
                    None => point,
                    Some(mut existing) => {
                        existing.left = existing.left.min(x);
                        existing.top = existing.top.min(y);
                        existing.right = existing.right.max(x);
                        existing.bottom = existing.bottom.max(y);
                        existing
                    }
                });
            }
        }
    }
    bbox.map(|rect| (rect, count))
}

/// Locate the largest 4-connected component matching a solid control color.
/// Antialiased glyph pixels from neighboring controls can accidentally fall
/// within the per-channel tolerance, so isolated specks must not widen the
/// detected control bounding box.
fn find_solid_color(
    pixels: &CapturedPixels,
    target: [u8; 3],
    tolerance: u8,
    region: (u32, u32, u32, u32),
) -> Option<(PixelRect, usize)> {
    let x_start = region.0.min(pixels.width);
    let y_start = region.1.min(pixels.height);
    let x_end = region.2.min(pixels.width);
    let y_end = region.3.min(pixels.height);
    if x_start >= x_end || y_start >= y_end {
        return None;
    }
    let region_w = (x_end - x_start) as usize;
    let region_h = (y_end - y_start) as usize;
    let mut matching = vec![false; region_w * region_h];
    for y in y_start..y_end {
        for x in x_start..x_end {
            let index = (y - y_start) as usize * region_w + (x - x_start) as usize;
            matching[index] = color_near(pixels.pixel(x, y), target, tolerance);
        }
    }
    let mut visited = vec![false; region_w * region_h];
    let mut best: Option<(PixelRect, usize)> = None;
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for start_y in 0..region_h {
        for start_x in 0..region_w {
            let start_index = start_y * region_w + start_x;
            if !matching[start_index] || visited[start_index] {
                continue;
            }
            visited[start_index] = true;
            stack.push((start_x, start_y));
            let mut left = x_start + start_x as u32;
            let mut right = left;
            let mut top = y_start + start_y as u32;
            let mut bottom = top;
            let mut count = 0usize;
            while let Some((cx, cy)) = stack.pop() {
                count += 1;
                let x = x_start + cx as u32;
                let y = y_start + cy as u32;
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
                if cx > 0 {
                    let index = cy * region_w + cx - 1;
                    if matching[index] && !visited[index] {
                        visited[index] = true;
                        stack.push((cx - 1, cy));
                    }
                }
                if cx + 1 < region_w {
                    let index = cy * region_w + cx + 1;
                    if matching[index] && !visited[index] {
                        visited[index] = true;
                        stack.push((cx + 1, cy));
                    }
                }
                if cy > 0 {
                    let index = (cy - 1) * region_w + cx;
                    if matching[index] && !visited[index] {
                        visited[index] = true;
                        stack.push((cx, cy - 1));
                    }
                }
                if cy + 1 < region_h {
                    let index = (cy + 1) * region_w + cx;
                    if matching[index] && !visited[index] {
                        visited[index] = true;
                        stack.push((cx, cy + 1));
                    }
                }
            }
            if best.is_none_or(|(_, best_count)| count > best_count) {
                best = Some((
                    PixelRect {
                        left,
                        top,
                        right,
                        bottom,
                    },
                    count,
                ));
            }
        }
    }
    best
}

fn detect_solid_color(
    pixels: &CapturedPixels,
    label: &str,
    target: [u8; 3],
    tolerance: u8,
    region: (u32, u32, u32, u32),
) -> (PixelRect, usize) {
    find_solid_color(pixels, target, tolerance, region).unwrap_or_else(|| {
        panic!(
            "{label}: no pixels near rgb({},{},{}) ±{tolerance} in search region {:?} of {}x{} capture",
            target[0], target[1], target[2], region, pixels.width, pixels.height
        )
    })
}

fn detect_dark_border(
    pixels: &CapturedPixels,
    label: &str,
    region: (u32, u32, u32, u32),
    dark_sum_threshold: u32,
) -> (PixelRect, usize) {
    scan_pixels(pixels, region, |pixel| {
        u32::from(pixel[0]) + u32::from(pixel[1]) + u32::from(pixel[2]) < dark_sum_threshold
    })
    .unwrap_or_else(|| {
        panic!(
            "{label}: no dark pixels (r+g+b < {dark_sum_threshold}) in search region {:?} of {}x{} capture",
            region, pixels.width, pixels.height
        )
    })
}

fn assert_detected_dims(
    label: &str,
    detection: (PixelRect, usize),
    pixels: &CapturedPixels,
    expected_width: (u32, u32),
    expected_height: (u32, u32),
) -> PixelRect {
    let (rect, matches) = detection;
    let width = rect.width();
    let height = rect.height();
    assert!(
        (expected_width.0..=expected_width.1).contains(&width),
        "{label}: detected bbox {} width {width} outside expected {}..={}; image={}x{} matches={matches}",
        rect.describe(),
        expected_width.0,
        expected_width.1,
        pixels.width,
        pixels.height
    );
    assert!(
        (expected_height.0..=expected_height.1).contains(&height),
        "{label}: detected bbox {} height {height} outside expected {}..={}; image={}x{} matches={matches}",
        rect.describe(),
        expected_height.0,
        expected_height.1,
        pixels.width,
        pixels.height
    );
    rect
}

fn assert_solid_density(
    label: &str,
    detection: (PixelRect, usize),
    pixels: &CapturedPixels,
    min_density_pct: u32,
) {
    let (rect, matches) = detection;
    let density_pct = (matches as u64 * 100) / u64::from(rect.area().max(1));
    assert!(
        density_pct >= u64::from(min_density_pct),
        "{label}: detected bbox {} solid-color density {density_pct}% below {min_density_pct}%; image={}x{} matches={matches}",
        rect.describe(),
        pixels.width,
        pixels.height
    );
}

fn rect_pixel_diff(a: &CapturedPixels, b: &CapturedPixels, rect: PixelRect) -> usize {
    assert_eq!(
        (a.width, a.height),
        (b.width, b.height),
        "pixel diff capture dimensions"
    );
    assert!(
        rect.right < a.width && rect.bottom < a.height,
        "pixel diff rect {} outside {}x{} capture",
        rect.describe(),
        a.width,
        a.height
    );
    let mut diff = 0usize;
    for y in rect.top..=rect.bottom {
        for x in rect.left..=rect.right {
            if a.pixel(x, y) != b.pixel(x, y) {
                diff += 1;
            }
        }
    }
    diff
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

fn scene_layer_summary(sess: &SessionProc, root_window_id: u64) -> String {
    let scene = inspect_scene(sess);
    let mut out = String::new();
    for layer in array_field(&scene, "layers") {
        let surface = layer
            .field("surface")
            .and_then(JsonValue::as_str)
            .unwrap_or("-");
        let window_id = layer
            .field("window_id")
            .and_then(JsonValue::as_u64)
            .map(|id| id.to_string())
            .unwrap_or_else(|| "none".to_string());
        let kind = layer
            .field("kind")
            .and_then(JsonValue::as_str)
            .unwrap_or("-");
        let x = layer.field("x").and_then(JsonValue::as_i64).unwrap_or(0);
        let y = layer.field("y").and_then(JsonValue::as_i64).unwrap_or(0);
        let w = layer
            .field("tile_width")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0);
        let h = layer
            .field("tile_height")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0);
        let src_w = layer
            .field("src_width")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0);
        let src_h = layer
            .field("src_height")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0);
        let marker = if window_id == "none" {
            " child_or_popup"
        } else if window_id == root_window_id.to_string() {
            " root"
        } else {
            " other"
        };
        out.push_str(&format!(
            "{marker}[surface={surface} window_id={window_id} kind={kind} rect={x},{y},{w},{h} src={src_w}x{src_h}]"
        ));
    }
    if out.is_empty() {
        out.push_str("empty");
    }
    out
}

fn popup_layer_count(sess: &SessionProc) -> usize {
    let scene = inspect_scene(sess);
    array_field(&scene, "layers")
        .iter()
        .filter(|layer| {
            layer.field("window_id").is_none()
                && u64_field(layer, "tile_width") > 0
                && u64_field(layer, "tile_height") > 0
                && layer.field("surface").is_some()
        })
        .count()
}

fn tool_path(name: &str) -> PathBuf {
    for dir in ["/usr/bin", "/bin"] {
        let path = Path::new(dir).join(name);
        if path.exists() {
            return fs::canonicalize(&path).unwrap_or(path);
        }
    }
    panic!("required pinned wl-clipboard tool missing: {name}");
}

fn tool_env_command(sess: &SessionProc, bin: &Path, args: &[&str]) -> Command {
    let home = sess.runtime_dir.join("tools-home");
    let tmp = sess.runtime_dir.join("tools-tmp");
    let _ = fs::create_dir_all(&home);
    let _ = fs::create_dir_all(&tmp);
    let wayland_display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let mut cmd = Command::new("timeout");
    cmd.arg("8s").arg(bin).args(args);
    cmd.env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", &home)
        .env("TMPDIR", &tmp)
        .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
        .env("WAYLAND_DISPLAY", &wayland_display)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null());
    cmd
}

fn wl_copy_text(sess: &SessionProc, payload: &str) {
    let bin = tool_path("wl-copy");
    let mut cmd = tool_env_command(sess, &bin, &["--type", "text/plain"]);
    cmd.stdin(Stdio::piped()).stdout(Stdio::null());
    let mut child = cmd.spawn().expect("spawn wl-copy");
    child
        .stdin
        .take()
        .expect("wl-copy stdin")
        .write_all(payload.as_bytes())
        .expect("write wl-copy stdin");
    let output = child.wait_with_output().expect("wait wl-copy");
    assert_eq!(
        output.status.code(),
        Some(0),
        "wl-copy failed: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

fn wl_paste_text(sess: &SessionProc) -> String {
    let bin = tool_path("wl-paste");
    let output = tool_env_command(sess, &bin, &["--no-newline"])
        .output()
        .expect("run wl-paste");
    assert_eq!(
        output.status.code(),
        Some(0),
        "wl-paste failed: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

struct ChromiumProc {
    child: Child,
    pid: u32,
    err_path: PathBuf,
    process_group: bool,
    reaped: bool,
}

impl ChromiumProc {
    fn alive(&mut self) -> bool {
        if self.reaped {
            return false;
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    fn assert_alive(&mut self, context: &str) {
        assert!(
            self.alive(),
            "Chromium process {} exited during {context}; stderr={:?}",
            self.pid,
            self.err_tail()
        );
    }

    fn err_text(&self) -> String {
        fs::read_to_string(&self.err_path).unwrap_or_default()
    }

    fn err_tail(&self) -> String {
        let text = self.err_text();
        let mut lines: Vec<&str> = text.lines().collect();
        if lines.len() > 40 {
            lines = lines.split_off(lines.len() - 40);
        }
        lines.join("\n")
    }

    fn console_states(&self) -> Vec<String> {
        self.err_text()
            .lines()
            .filter_map(|line| {
                let idx = line.find("PIKESCHROM-STATE ")?;
                let rest = &line[idx + "PIKESCHROM-STATE ".len()..];
                let title = rest.split(['"', '\n', ']']).next().unwrap_or("").trim();
                if title.starts_with(TITLE_PREFIX) {
                    Some(title.to_string())
                } else {
                    None
                }
            })
            .collect()
    }

    fn console_has_state(&self, title: &str) -> bool {
        self.console_states().iter().any(|state| state == title)
    }

    fn wait_console_state(&self, title: &str, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.console_has_state(title) {
                return true;
            }
            if !self.console_states().is_empty() && Instant::now() >= deadline {
                return false;
            }
            if Instant::now() >= deadline {
                return self.console_has_state(title);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn terminate(&mut self) {
        if self.reaped {
            return;
        }
        if let Some(pid) = Pid::from_raw(self.pid as i32) {
            if self.process_group {
                let _ = kill_process_group(pid, Signal::KILL);
            }
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait().expect("reap Chromium process");
        self.reaped = true;
    }
}

impl Drop for ChromiumProc {
    fn drop(&mut self) {
        if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
            let dir = PathBuf::from(dir);
            let _ = fs::create_dir_all(&dir);
            let name = self
                .err_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("chromium.err");
            let _ = fs::copy(&self.err_path, dir.join(format!("{name}.log")));
        }
        if !self.reaped {
            if let Some(pid) = Pid::from_raw(self.pid as i32) {
                if self.process_group {
                    let _ = kill_process_group(pid, Signal::KILL);
                }
            }
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn chromium_version() -> String {
    let output = Command::new(CHROMIUM_BIN)
        .args(["--no-sandbox", "--version"])
        .env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", "/tmp")
        .env("TMPDIR", "/tmp")
        .stdin(Stdio::null())
        .output()
        .expect("run chromium --version");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    text.lines()
        .find(|line| line.contains("Chromium"))
        .unwrap_or("unknown")
        .trim()
        .to_string()
}

fn chromium_launch_args(page_url: &str, profile: &Path, cache: &Path) -> Vec<String> {
    vec![
        "--no-sandbox".to_string(),
        "--test-type".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--disable-background-networking".to_string(),
        "--disable-component-update".to_string(),
        "--disable-sync".to_string(),
        "--disable-translate".to_string(),
        "--disable-extensions".to_string(),
        "--disable-default-apps".to_string(),
        "--disable-crash-reporter".to_string(),
        "--disable-breakpad".to_string(),
        "--disable-dev-shm-usage".to_string(),
        "--disable-gpu".to_string(),
        "--disable-gpu-compositing".to_string(),
        "--password-store=basic".to_string(),
        "--ozone-platform=wayland".to_string(),
        "--force-device-scale-factor=1".to_string(),
        "--window-size=320,240".to_string(),
        format!("--class={EXPECTED_APP_ID}"),
        format!("--app={page_url}"),
        format!("--user-data-dir={}", profile.display()),
        format!("--disk-cache-dir={}", cache.display()),
        "--enable-logging=stderr".to_string(),
        "--v=0".to_string(),
    ]
}

fn spawn_chromium(
    sess: &SessionProc,
    index: usize,
    page_path: &Path,
) -> (ChromiumProc, Vec<String>) {
    let runtime = &sess.runtime_dir;
    let base = runtime.join(format!("chromium-{index}"));
    let home = base.join("home");
    let config = home.join("config");
    let cache = base.join("cache");
    let data = home.join("data");
    let profile = base.join("profile");
    let disk_cache = base.join("disk-cache");
    fs::create_dir_all(&config).expect("create Chromium config dir");
    fs::create_dir_all(&cache).expect("create Chromium cache dir");
    fs::create_dir_all(&data).expect("create Chromium data dir");
    fs::create_dir_all(&profile).expect("create Chromium profile dir");
    fs::create_dir_all(&disk_cache).expect("create Chromium disk cache dir");
    let out_path = runtime.join(format!("chromium-{index}.out"));
    let err_path = runtime.join(format!("chromium-{index}.err"));
    let out_file = File::create(&out_path).expect("create Chromium stdout");
    let err_file = File::create(&err_path).expect("create Chromium stderr");
    let wayland_display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let page_url = format!("file://{}", page_path.display());
    let launch_args = chromium_launch_args(&page_url, &profile, &disk_cache);
    let mut cmd = Command::new(CHROMIUM_BIN);
    cmd.args(&launch_args);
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
        .env("XDG_SESSION_TYPE", "wayland")
        .env("WAYLAND_DISPLAY", &wayland_display)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp")
        .env("NO_AT_BRIDGE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    // Own process group so cleanup terminates Chromium zygote/renderer/gpu
    // children together and never leaves tasks behind inside the container.
    cmd.process_group(0);
    let child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn Chromium {}: {e}; args={launch_args:?}", CHROMIUM_BIN));
    let pid = child.id();
    (
        ChromiumProc {
            child,
            pid,
            err_path,
            process_group: true,
            reaped: false,
        },
        launch_args,
    )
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
    let texts = [
        ("status", sess.ctl("status")),
        ("diagnose", sess.ctl("diagnose")),
        ("journal", sess.ctl("journal")),
        ("events", events),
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
        println!("browser-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("browser-court-{name}.txt"));
        fs::write(&path, summary).expect("write browser-court artifact");
        println!("browser-court artifact: {}", path.display());
    }
}

fn cgroup_metric(name: &str) -> String {
    fs::read_to_string(format!("/sys/fs/cgroup/{name}"))
        .unwrap_or_default()
        .trim()
        .replace('\n', " ")
}

fn proc_rss_kib(pid: u32) -> u64 {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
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

struct NativeSelectProbe {
    status: &'static str,
    detail: String,
}

fn probe_native_select(
    sess: &SessionProc,
    chromium: &mut ChromiumProc,
    window_id: u64,
    session: &str,
    layout: u64,
) -> NativeSelectProbe {
    let scene_before = scene_layer_summary(sess, window_id);
    let capture_before = capture_app(sess, window_id, Some(layout));
    let layers_before = u64_field(&capture_before.value, "layers");
    let hash_before = str_field(&capture_before.value, "image_hash").to_string();
    let popups_before = popup_layer_count(sess);
    let windows_before = inspect_workspace(sess);
    let windows_before_count = array_field(&windows_before, "windows").len();

    let open = click_at(sess, window_id, session, Some(layout), SELECT_POINT);
    if !bool_field(&open, "ok") {
        return NativeSelectProbe {
            status: "FAIL",
            detail: format!("select click failed: {open:?}"),
        };
    }
    thread::sleep(Duration::from_millis(500));
    let alive_after_open = chromium.alive();
    let scene_after = scene_layer_summary(sess, window_id);
    let popups_after = popup_layer_count(sess);
    let windows_after = inspect_workspace(sess);
    let windows_after_count = array_field(&windows_after, "windows").len();
    let capture_after = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, Some(layout), None),
    );
    let layers_after = capture_after
        .value
        .field("layers")
        .and_then(JsonValue::as_u64);
    let hash_after = capture_after
        .value
        .field("image_hash")
        .and_then(JsonValue::as_str)
        .map(str::to_string);
    if !alive_after_open {
        return NativeSelectProbe {
            status: "FAIL",
            detail: format!(
                "Chromium exited after native select click; scene_before={scene_before} scene_after={scene_after} stderr_tail={}",
                chromium.err_tail()
            ),
        };
    }

    let (current_session, current_layout) = session_and_layout(sess);
    let (_, down) = key_tap(
        sess,
        window_id,
        &current_session,
        Some(current_layout),
        KEY_DOWN,
        0,
    );
    let down_ok = bool_field(&down, "ok");
    let (_, ret) = key_tap(
        sess,
        window_id,
        &current_session,
        Some(current_layout),
        KEY_RETURN,
        0,
    );
    let ret_ok = bool_field(&ret, "ok");
    let changed = try_wait_title_field(sess, window_id, "choice", "Beta", Duration::from_secs(2));
    let title_after = window_title(sess, window_id);
    let alive_after_keys = chromium.alive();

    if changed {
        return NativeSelectProbe {
            status: "PASS",
            detail: format!(
                "choice=Beta via native select popup keyboard Down+Return; layers {layers_before}->{layers_after:?} popup_layers {popups_before}->{popups_after} windows {windows_before_count}->{windows_after_count} hash_changed={} scene_after={scene_after}",
                hash_before != hash_after.clone().unwrap_or_default()
            ),
        };
    }

    // Close any still-open native popup before continuing.
    let (_, esc) = key_tap(sess, window_id, session, None, KEY_ESC, 0);
    thread::sleep(Duration::from_millis(200));
    NativeSelectProbe {
        status: "FAIL",
        detail: format!(
            "native select did not reach choice=Beta; down_ok={down_ok} ret_ok={ret_ok} esc_ok={} alive_after_keys={alive_after_keys} title_after={title_after:?} layers {layers_before}->{layers_after:?} popup_layers {popups_before}->{popups_after} windows {windows_before_count}->{windows_after_count} hash_changed={} scene_before={scene_before} scene_after={scene_after} stderr_tail={}",
            bool_field(&esc, "ok"),
            hash_before != hash_after.unwrap_or_default(),
            chromium.err_tail()
        ),
    }
}

#[ignore = "run via ./lab/run browser-court (bounded real unmodified Chromium software-headless court)"]
#[test]
fn browser_court_matrix_summary() {
    let started = Instant::now();
    assert!(
        Path::new(CHROMIUM_BIN).exists(),
        "pinned Chromium binary missing at {CHROMIUM_BIN}; run ./lab/run browser-image"
    );
    let chrome_version = chromium_version();
    let exe = std::fs::canonicalize(std::env::current_exe().expect("test exe"))
        .expect("canonical test exe");
    let pikes_bin = std::fs::canonicalize(PathBuf::from(env!("CARGO_BIN_EXE_pikes")))
        .expect("canonical pikes binary");
    let controllers = vec![
        format!("{},capture,input", exe.display()),
        format!("{},input", pikes_bin.display()),
    ];
    let mut sess =
        SessionProc::launch_with_input_source_wm_and_controllers(1000, 3000, &controllers);
    sess.wait_epoch_running(1, T);

    // The repository is mounted read-only at /pikes inside the bounded court
    // container, so the fixture URL (and Chromium's path-derived app_id) is
    // stable across relaunches.
    let page_path = PathBuf::from("/pikes/tests/fixtures/chromium_page.html");
    assert!(page_path.exists(), "fixture page missing at {page_path:?}");
    assert_eq!(
        fs::read_to_string(&page_path).expect("read fixture page"),
        PAGE_HTML,
        "mounted fixture page differs from embedded copy"
    );
    println!("browser-court: chromium_version={chrome_version}");

    // --- Scenario 1: startup/window map/geometry/capture ---
    let (mut chromium, launch_args) = spawn_chromium(&sess, 0, &page_path);
    let launch_args_display = launch_args.join(" ");
    println!("browser-court: chromium_launch_args={launch_args_display}");
    let entry = wait_chromium_ready(&sess, APP_T);
    chromium.assert_alive("startup ready");
    let window_id = u64_field(&entry, "window_id");
    assert_ne!(window_id, 0);
    let app_id = str_field(&entry, "app_id").to_string();
    let title_ready = str_field(&entry, "title").to_string();
    assert!(title_ready.starts_with(TITLE_PREFIX));
    assert_eq!(title_field(&title_ready, "ready"), Some("1"));
    assert_eq!(title_field(&title_ready, "name"), Some(""));
    assert_eq!(title_field(&title_ready, "choice"), Some("Alpha"));
    assert_eq!(title_field(&title_ready, "anim"), Some("off"));
    assert!(
        !app_id.is_empty(),
        "Chromium window has empty app_id; workspace={:?}",
        inspect_workspace(&sess)
    );
    let ws = inspect_workspace(&sess);
    let windows = array_field(&ws, "windows");
    assert_eq!(
        windows.len(),
        1,
        "unexpected extra windows at Chromium startup: {ws:?}"
    );
    assert_eq!(
        windows[0].field("title").and_then(JsonValue::as_str),
        Some(title_ready.as_str())
    );
    println!(
        "browser-court: startup window_id={window_id} app_id={app_id} title={title_ready:?} rect={},{} {}x{} src={}x{}",
        u64_field(&entry, "x"),
        u64_field(&entry, "y"),
        u64_field(&entry, "width"),
        u64_field(&entry, "height"),
        u64_field(&entry, "src_width"),
        u64_field(&entry, "src_height"),
    );
    let (_, layout) = focus_chromium(&sess, window_id);
    wait_quiet(&sess, "Chromium startup quiet");
    let startup_capture = capture_app(&sess, window_id, Some(layout));
    let startup_w = u64_field(&startup_capture.value, "width");
    let startup_h = u64_field(&startup_capture.value, "height");
    let startup_layers = u64_field(&startup_capture.value, "layers");
    assert!(startup_w >= 280 && startup_h >= 200);
    assert!(startup_layers >= 1);
    let startup_hash = str_field(&startup_capture.value, "image_hash").to_string();
    assert!(!startup_hash.is_empty());
    let console_oracle_present = !chromium.console_states().is_empty();

    // Deterministic unrelated window on workspace 2 must receive no input.
    let mut unrelated =
        WmFixtureClient::connect(&sess.socket_path, true).expect("connect unrelated fixture");
    unrelated.set_title("pikes-unrelated-fixture");
    unrelated.set_app_id("pikes.unrelated");
    unrelated
        .commit_solid(UNRELATED_COL, 320, 240, T)
        .expect("unrelated solid frame");
    let unrel_id = u64_field(
        &array_field(&inspect_workspace(&sess), "windows")
            .iter()
            .find(|window| {
                window.field("app_id").and_then(JsonValue::as_str) == Some("pikes.unrelated")
            })
            .cloned()
            .expect("unrelated window entry"),
        "window_id",
    );
    let (sess_id, layout_now) = session_and_layout(&sess);
    apply_action(
        &sess,
        ControlAction::MoveWindow {
            window_id: unrel_id,
            target_workspace: 2,
            follow: false,
        },
        layout_now,
        &sess_id,
    );
    focus_chromium(&sess, window_id);
    wait_quiet(&sess, "unrelated moved away");
    unrelated
        .pump(Duration::from_millis(50))
        .expect("pump unrelated");
    let unrel_keys_before = unrelated.key_count();
    let unrel_buttons_before = unrelated.pointer_buttons().len();
    let unrel_enters_before = unrelated.pointer_enters().len();
    wait_quiet(&sess, "Chromium refocused");

    // --- Scenario 2: agent form fill + submit (target-bound input) ---
    let (session, layout) = focus_chromium(&sess, window_id);
    let before_click_content = u64_field(
        &capture_app(&sess, window_id, Some(layout)).value,
        "content_generation",
    );
    let click_input = click_at(&sess, window_id, &session, Some(layout), INPUT_POINT);
    assert_dispatched(&click_input, "pointer_click");
    assert_eq!(u64_field(&click_input, "geometry_generation"), layout);
    let sentinel = "PikesChrom42";
    let typed_events = send_text(&sess, window_id, &session, Some(layout), sentinel);
    wait_title_field(&sess, window_id, "name", sentinel, ACT_T);
    chromium.assert_alive("form typing");
    let typed_capture = wait_content_change(&sess, window_id, layout, before_click_content, T);
    assert_eq!(
        u64_field(&typed_capture.value, "geometry_generation"),
        layout
    );
    let submit_click = click_at(&sess, window_id, &session, Some(layout), SUBMIT_POINT);
    assert_dispatched(&submit_click, "pointer_click");
    assert_eq!(u64_field(&submit_click, "geometry_generation"), layout);
    assert_ne!(
        u64_field(&submit_click, "content_generation"),
        before_click_content
    );
    wait_title_field(&sess, window_id, "submit", sentinel, ACT_T);
    let full_state = window_title(&sess, window_id);
    if console_oracle_present {
        assert!(
            chromium.wait_console_state(&full_state, T),
            "Chromium console oracle missing state {full_state:?}; stderr_tail={}",
            chromium.err_tail()
        );
    }
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");
    wait_quiet(&sess, "form submitted");
    capture_app(&sess, window_id, Some(layout));
    unrelated
        .pump(Duration::from_millis(50))
        .expect("pump unrelated after form");
    assert_eq!(unrelated.key_count(), unrel_keys_before);
    assert_eq!(unrelated.pointer_buttons().len(), unrel_buttons_before);
    assert_eq!(unrelated.pointer_enters().len(), unrel_enters_before);

    // --- Scenario 3: native select popup probe + deterministic custom menu ---
    let (session, layout) = focus_chromium(&sess, window_id);
    let native = probe_native_select(&sess, &mut chromium, window_id, &session, layout);
    println!(
        "browser-court: native_select status={} detail={}",
        native.status, native.detail
    );
    assert_eq!(
        native.status, "PASS",
        "real Chromium native select popup failed: {}",
        native.detail
    );
    chromium.assert_alive("after native select probe");
    let (session, layout) = focus_chromium(&sess, window_id);
    let base_content = u64_field(
        &capture_app(&sess, window_id, Some(layout)).value,
        "content_generation",
    );
    // The in-page custom menu is independent of the native select value.
    let toggle = click_at(
        &sess,
        window_id,
        &session,
        Some(layout),
        CUSTOM_TOGGLE_POINT,
    );
    assert_dispatched(&toggle, "pointer_click");
    thread::sleep(Duration::from_millis(120));
    let beta_click = click_at(&sess, window_id, &session, Some(layout), CUSTOM_BETA_POINT);
    assert_dispatched(&beta_click, "pointer_click");
    wait_title_field(&sess, window_id, "custom", "Two", ACT_T);
    let custom_capture = wait_content_change(&sess, window_id, layout, base_content, T);
    assert_eq!(
        u64_field(&custom_capture.value, "geometry_generation"),
        layout
    );
    chromium.assert_alive("custom menu selection");

    // --- Scenario 2b: capture-driven form + menu task ---
    // Repeat the form/menu task using successful capture observation to find
    // each control instead of blind scripted coordinates.
    let (session, layout) = focus_chromium(&sess, window_id);
    wait_quiet(&sess, "capture-driven focus quiet");
    let (baseline_reply, baseline_pixels) = capture_pixels(&sess, window_id, Some(layout));
    assert_eq!(
        str_field(&baseline_reply.value, "freshness"),
        "fresh_worker"
    );
    assert_eq!(
        u64_field(&baseline_reply.value, "geometry_generation"),
        layout
    );
    let baseline_content = u64_field(&baseline_reply.value, "content_generation");
    let baseline_hash = str_field(&baseline_reply.value, "image_hash").to_string();

    let input_search = (
        0,
        0,
        baseline_pixels.width.min(280),
        baseline_pixels.height.min(52),
    );
    let input_detected = detect_dark_border(
        &baseline_pixels,
        "capture-driven input border",
        input_search,
        CAPTURE_DARK_SUM_THRESHOLD,
    );
    assert!(
        input_detected.1 >= 100,
        "capture-driven input border: too few dark pixels {} in search region {:?}; image={}x{}",
        input_detected.1,
        input_search,
        baseline_pixels.width,
        baseline_pixels.height
    );
    let input_rect = assert_detected_dims(
        "capture-driven input border",
        input_detected,
        &baseline_pixels,
        (150, 260),
        (20, 44),
    );
    let submit_detected = detect_solid_color(
        &baseline_pixels,
        "capture-driven submit button",
        SUBMIT_COLOR,
        CAPTURE_COLOR_TOLERANCE,
        (0, 0, baseline_pixels.width, baseline_pixels.height),
    );
    let submit_rect = assert_detected_dims(
        "capture-driven submit button",
        submit_detected,
        &baseline_pixels,
        (70, 130),
        (20, 44),
    );
    assert_solid_density(
        "capture-driven submit button",
        submit_detected,
        &baseline_pixels,
        50,
    );
    let input_center = input_rect.center();
    let submit_center = submit_rect.center();

    let click_input = click_at(&sess, window_id, &session, Some(layout), input_center);
    assert_dispatched(&click_input, "pointer_click");
    assert_eq!(u64_field(&click_input, "geometry_generation"), layout);
    shortcut(&sess, window_id, &session, Some(layout), KEY_A);
    let capture_sentinel = "CaptureDriven7";
    send_text(&sess, window_id, &session, Some(layout), capture_sentinel);
    wait_title_field(&sess, window_id, "name", capture_sentinel, ACT_T);
    let deadline = Instant::now() + T;
    let (typed_reply, _typed_pixels, input_diff) = loop {
        let (reply, pixels) = capture_pixels(&sess, window_id, Some(layout));
        let content = u64_field(&reply.value, "content_generation");
        let hash = str_field(&reply.value, "image_hash");
        let diff = rect_pixel_diff(&baseline_pixels, &pixels, input_rect);
        if content != baseline_content && hash != baseline_hash && diff > 0 {
            break (reply, pixels, diff);
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for capture-driven input pixels to change; content {baseline_content}->{content} hash_changed={} input={} pixel_diff={diff} image={}x{}",
                hash != baseline_hash,
                input_rect.describe(),
                pixels.width,
                pixels.height
            );
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert!(
        input_diff > 0,
        "capture-driven input region did not change pixels"
    );
    assert_eq!(u64_field(&typed_reply.value, "geometry_generation"), layout);
    let typed_content = u64_field(&typed_reply.value, "content_generation");
    let typed_hash = str_field(&typed_reply.value, "image_hash").to_string();
    chromium.assert_alive("capture-driven form typing");

    let submit_click = click_at(&sess, window_id, &session, Some(layout), submit_center);
    assert_dispatched(&submit_click, "pointer_click");
    assert_eq!(u64_field(&submit_click, "geometry_generation"), layout);
    wait_title_field(&sess, window_id, "submit", capture_sentinel, ACT_T);
    let deadline = Instant::now() + T;
    let (submitted_reply, _submitted_pixels) = loop {
        let (reply, pixels) = capture_pixels(&sess, window_id, Some(layout));
        let content = u64_field(&reply.value, "content_generation");
        let hash = str_field(&reply.value, "image_hash");
        if content != typed_content && hash != typed_hash {
            break (reply, pixels);
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for capture-driven submit capture change; content {typed_content}->{content} hash_changed={} image={}x{}",
                hash != typed_hash,
                pixels.width,
                pixels.height
            );
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        u64_field(&submitted_reply.value, "geometry_generation"),
        layout
    );
    let submitted_content = u64_field(&submitted_reply.value, "content_generation");
    let submitted_hash = str_field(&submitted_reply.value, "image_hash").to_string();

    let (menu_before_reply, menu_before_pixels) = capture_pixels(&sess, window_id, Some(layout));
    let menu_before_content = u64_field(&menu_before_reply.value, "content_generation");
    let menu_before_hash = str_field(&menu_before_reply.value, "image_hash").to_string();
    let toggle_detected = detect_solid_color(
        &menu_before_pixels,
        "capture-driven custom toggle",
        CUSTOM_TOGGLE_COLOR,
        CAPTURE_COLOR_TOLERANCE,
        (0, 0, menu_before_pixels.width, menu_before_pixels.height),
    );
    let toggle_rect = assert_detected_dims(
        "capture-driven custom toggle",
        toggle_detected,
        &menu_before_pixels,
        (60, 120),
        (20, 44),
    );
    assert_solid_density(
        "capture-driven custom toggle",
        toggle_detected,
        &menu_before_pixels,
        50,
    );
    let toggle_center = toggle_rect.center();
    let toggle_click = click_at(&sess, window_id, &session, Some(layout), toggle_center);
    assert_dispatched(&toggle_click, "pointer_click");
    assert_eq!(u64_field(&toggle_click, "geometry_generation"), layout);
    let deadline = Instant::now() + T;
    let (opened_reply, opened_pixels, beta_detected) = loop {
        let (reply, pixels) = capture_pixels(&sess, window_id, Some(layout));
        let content = u64_field(&reply.value, "content_generation");
        let hash = str_field(&reply.value, "image_hash");
        let region = (pixels.width / 2, 0, pixels.width, pixels.height);
        let beta = find_solid_color(&pixels, CUSTOM_BETA_COLOR, CAPTURE_COLOR_TOLERANCE, region);
        if content != menu_before_content && hash != menu_before_hash {
            if let Some(detection) = beta {
                if detection.1 >= 200 {
                    break (reply, pixels, detection);
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for capture-driven custom menu open; content {menu_before_content}->{content} hash_changed={} beta={beta:?} image={}x{}",
                hash != menu_before_hash,
                pixels.width,
                pixels.height
            );
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        u64_field(&opened_reply.value, "geometry_generation"),
        layout
    );
    let beta_rect = assert_detected_dims(
        "capture-driven custom beta",
        beta_detected,
        &opened_pixels,
        (60, 120),
        (20, 44),
    );
    assert_solid_density(
        "capture-driven custom beta",
        beta_detected,
        &opened_pixels,
        50,
    );
    let beta_center = beta_rect.center();
    let opened_content = u64_field(&opened_reply.value, "content_generation");
    let opened_hash = str_field(&opened_reply.value, "image_hash").to_string();
    assert_ne!(opened_content, submitted_content);
    assert_ne!(opened_hash, submitted_hash);

    let beta_click = click_at(&sess, window_id, &session, Some(layout), beta_center);
    assert_dispatched(&beta_click, "pointer_click");
    assert_eq!(u64_field(&beta_click, "geometry_generation"), layout);
    wait_title_field(&sess, window_id, "custom", "Two", ACT_T);
    let full_state = window_title(&sess, window_id);
    if console_oracle_present {
        assert!(
            chromium.wait_console_state(&full_state, T),
            "Chromium console oracle missing capture-driven state {full_state:?}; stderr_tail={}",
            chromium.err_tail()
        );
    }
    let deadline = Instant::now() + T;
    let (closed_reply, closed_pixels, beta_remaining) = loop {
        let (reply, pixels) = capture_pixels(&sess, window_id, Some(layout));
        let content = u64_field(&reply.value, "content_generation");
        let hash = str_field(&reply.value, "image_hash");
        let region = (pixels.width / 2, 0, pixels.width, pixels.height);
        let remaining =
            find_solid_color(&pixels, CUSTOM_BETA_COLOR, CAPTURE_COLOR_TOLERANCE, region)
                .map_or(0, |(_, count)| count);
        if content != opened_content && hash != opened_hash && remaining < 64 {
            break (reply, pixels, remaining);
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for capture-driven custom menu close; content {opened_content}->{content} hash_changed={} beta_remaining={remaining} image={}x{}",
                hash != opened_hash,
                pixels.width,
                pixels.height
            );
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        u64_field(&closed_reply.value, "geometry_generation"),
        layout
    );
    assert_eq!(
        (closed_pixels.width, closed_pixels.height),
        (menu_before_pixels.width, menu_before_pixels.height)
    );
    assert!(
        beta_remaining < 64,
        "capture-driven custom menu still shows beta color pixels: {beta_remaining}"
    );

    chromium.assert_alive("capture-driven form and menu");
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");
    wait_quiet(&sess, "capture-driven form and menu done");
    capture_app(&sess, window_id, Some(layout));
    unrelated
        .pump(Duration::from_millis(50))
        .expect("pump unrelated after capture-driven task");
    assert_eq!(unrelated.key_count(), unrel_keys_before);
    assert_eq!(unrelated.pointer_buttons().len(), unrel_buttons_before);
    assert_eq!(unrelated.pointer_enters().len(), unrel_enters_before);
    let (capture_input_x, capture_input_y) = input_center;
    let (capture_submit_x, capture_submit_y) = submit_center;
    let (capture_toggle_x, capture_toggle_y) = toggle_center;
    let (capture_beta_x, capture_beta_y) = beta_center;
    println!(
        "browser-court: capture_driven input=({capture_input_x},{capture_input_y}) submit=({capture_submit_x},{capture_submit_y}) toggle=({capture_toggle_x},{capture_toggle_y}) beta=({capture_beta_x},{capture_beta_y})"
    );

    // --- Scenario 4: clipboard interoperability (Chromium <-> wl-clipboard) ---
    let (session, layout) = focus_chromium(&sess, window_id);
    let _ = click_at(&sess, window_id, &session, Some(layout), INPUT_POINT);
    shortcut(&sess, window_id, &session, Some(layout), KEY_A);
    let clip_sentinel = "ClipChrom99";
    send_text(&sess, window_id, &session, Some(layout), clip_sentinel);
    wait_title_field(&sess, window_id, "name", clip_sentinel, ACT_T);
    shortcut(&sess, window_id, &session, Some(layout), KEY_A);
    shortcut(&sess, window_id, &session, Some(layout), KEY_C);
    thread::sleep(Duration::from_millis(600));
    assert_eq!(
        wl_paste_text(&sess),
        clip_sentinel,
        "Chromium copy -> wl-paste"
    );
    let paste_sentinel = "PasteFromWl77";
    wl_copy_text(&sess, paste_sentinel);
    let (session, layout) = focus_chromium(&sess, window_id);
    let _ = click_at(&sess, window_id, &session, Some(layout), INPUT_POINT);
    shortcut(&sess, window_id, &session, Some(layout), KEY_A);
    shortcut(&sess, window_id, &session, Some(layout), KEY_V);
    wait_title_field(&sess, window_id, "name", paste_sentinel, ACT_T);
    chromium.assert_alive("clipboard paste");
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");

    // --- Scenario 5: continuous animation stability ---
    let (session, layout) = focus_chromium(&sess, window_id);
    let start_anim = click_at(&sess, window_id, &session, Some(layout), ANIMATE_POINT);
    assert_dispatched(&start_anim, "pointer_click");
    wait_title_field(&sess, window_id, "anim", "on", ACT_T);
    let anim_before = capture_app(&sess, window_id, Some(layout));
    let anim_content = u64_field(&anim_before.value, "content_generation");
    thread::sleep(Duration::from_millis(250));
    let anim_after = wait_content_change(&sess, window_id, layout, anim_content, T);
    assert_eq!(u64_field(&anim_after.value, "geometry_generation"), layout);
    let anim_click = click_at(&sess, window_id, &session, Some(layout), INPUT_POINT);
    assert_dispatched(&anim_click, "pointer_click");
    assert_eq!(u64_field(&anim_click, "geometry_generation"), layout);
    assert_ne!(
        u64_field(&anim_click, "content_generation"),
        anim_content,
        "animation commits did not advance content_generation"
    );
    shortcut(&sess, window_id, &session, Some(layout), KEY_A);
    send_text(&sess, window_id, &session, Some(layout), "AnimKey");
    wait_title_field(&sess, window_id, "name", "AnimKey", ACT_T);
    for _ in 0..3 {
        let reply = click_at(&sess, window_id, &session, Some(layout), SUBMIT_POINT);
        assert_dispatched(&reply, "pointer_click");
        assert_eq!(u64_field(&reply, "geometry_generation"), layout);
        thread::sleep(Duration::from_millis(60));
    }
    let anim_capture = capture_app(&sess, window_id, Some(layout));
    assert!(u64_field(&anim_capture.value, "layers") >= 1);
    let stop_anim = click_at(&sess, window_id, &session, Some(layout), ANIMATE_POINT);
    assert_dispatched(&stop_anim, "pointer_click");
    wait_title_field(&sess, window_id, "anim", "off", ACT_T);
    chromium.assert_alive("animation stop");
    wait_quiet(&sess, "animation stopped");

    // --- Scenario 6: Pikes presentation-worker SIGKILL mid-task ---
    let (session, layout) = focus_chromium(&sess, window_id);
    let _ = click_at(&sess, window_id, &session, Some(layout), INPUT_POINT);
    shortcut(&sess, window_id, &session, Some(layout), KEY_A);
    let partial = "Recov";
    send_text(&sess, window_id, &session, Some(layout), partial);
    wait_title_field(&sess, window_id, "name", partial, ACT_T);
    shortcut(&sess, window_id, &session, Some(layout), KEY_A);
    shortcut(&sess, window_id, &session, Some(layout), KEY_C);
    thread::sleep(Duration::from_millis(180));
    let (pre_kill_session, pre_kill_layout) = focus_chromium(&sess, window_id);
    wait_quiet(&sess, "pre-kill quiet");
    let epoch_before = sess.epoch();
    let chrome_pid = chromium.pid;
    let status_before = sess.status();
    let accepted_before = status_before["accepted_connections"].clone();
    let active_ids_before = status_before["active_connection_ids"].clone();
    let active_before = status_before["active_connections"].clone();
    let entry_before = find_window_by_title(&sess).expect("Chromium window before kill");
    let window_key_before = str_field(&entry_before, "key").to_string();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch_before + 1, T);
    wait_quiet(&sess, "replacement worker running");
    chromium.assert_alive("worker kill recovery");
    assert_eq!(chromium.pid, chrome_pid, "Chromium process replaced");
    let entry_after = find_window_by_title(&sess).expect("Chromium window after recovery");
    assert_eq!(u64_field(&entry_after, "window_id"), window_id);
    assert_eq!(str_field(&entry_after, "key"), window_key_before.as_str());
    wait_title_field(&sess, window_id, "name", partial, T);
    let status_after = sess.status();
    assert_eq!(status_after["accepted_connections"], accepted_before);
    assert_eq!(status_after["active_connection_ids"], active_ids_before);
    assert_eq!(status_after["active_connections"], active_before);
    // Worker replacement preserves layout/session and the restored scene.
    let (_, layout_after_kill) = session_and_layout(&sess);
    assert_eq!(layout_after_kill, pre_kill_layout);
    assert_eq!(pre_kill_session, session);
    let recovery_capture = capture_app(&sess, window_id, Some(pre_kill_layout));
    assert!(u64_field(&recovery_capture.value, "worker_epoch") > epoch_before);
    let recovery_content = u64_field(&recovery_capture.value, "content_generation");
    // Continue typing the remaining sentinel + submit without relaunching.
    // Click at the far right of the input so the caret collapses to the end.
    let end_click = click_at(
        &sess,
        window_id,
        &session,
        Some(pre_kill_layout),
        INPUT_END_POINT,
    );
    assert_dispatched(&end_click, "pointer_click");
    assert_eq!(
        u64_field(&end_click, "geometry_generation"),
        pre_kill_layout
    );
    let suffix = "ery42";
    send_text(&sess, window_id, &session, Some(pre_kill_layout), suffix);
    let full_recovered = "Recovery42";
    wait_title_field(&sess, window_id, "name", full_recovered, ACT_T);
    let post_type_capture =
        wait_content_change(&sess, window_id, pre_kill_layout, recovery_content, T);
    assert!(u64_field(&post_type_capture.value, "worker_epoch") > epoch_before);
    let submit_after_kill = click_at(
        &sess,
        window_id,
        &session,
        Some(pre_kill_layout),
        SUBMIT_POINT,
    );
    assert_dispatched(&submit_after_kill, "pointer_click");
    assert_eq!(
        u64_field(&submit_after_kill, "geometry_generation"),
        pre_kill_layout
    );
    wait_title_field(&sess, window_id, "submit", full_recovered, ACT_T);
    wait_quiet(&sess, "post-kill submit");
    let post_kill_capture = capture_app(&sess, window_id, Some(pre_kill_layout));
    assert!(u64_field(&post_kill_capture.value, "worker_epoch") > epoch_before);
    chromium.assert_alive("post worker recovery");
    // Clipboard selection made before the worker kill still serves the text.
    // Pinned wl-paste 2.3.0 maps a transient 1x1 toplevel to receive offers;
    // this is the last step of the scenario so its layout churn is isolated.
    assert_eq!(wl_paste_text(&sess), partial, "clipboard after worker kill");
    wait_quiet(&sess, "post-kill clipboard check");

    // --- Scenario 7: stale target lifecycle / relaunch ---
    let (session, _) = focus_chromium(&sess, window_id);
    let old_window_id = window_id;
    chromium.terminate();
    wait_window_gone_by_title(&sess, T);
    wait_quiet(&sess, "old Chromium window gone");
    let old_input = click_at(&sess, old_window_id, &session, None, INPUT_POINT);
    assert_error_in(&old_input, &["unknown_window", "window_gone"]);
    assert_capture_error_in(&sess, old_window_id, &["unknown_window", "window_gone"]);
    let (mut chromium2, _) = spawn_chromium(&sess, 1, &page_path);
    let entry2 = wait_chromium_ready(&sess, APP_T);
    chromium2.assert_alive("relaunch ready");
    let new_window_id = u64_field(&entry2, "window_id");
    assert_ne!(
        new_window_id, old_window_id,
        "relaunched window reused stale id"
    );
    let old_again = click_at(&sess, old_window_id, &session, None, INPUT_POINT);
    assert_error_in(&old_again, &["unknown_window", "window_gone"]);
    assert_capture_error_in(&sess, old_window_id, &["unknown_window", "window_gone"]);
    let (session, layout) = focus_chromium(&sess, new_window_id);
    let _ = click_at(&sess, new_window_id, &session, Some(layout), INPUT_POINT);
    send_text(&sess, new_window_id, &session, Some(layout), "NewWin");
    wait_title_field(&sess, new_window_id, "name", "NewWin", ACT_T);
    let _ = click_at(&sess, new_window_id, &session, Some(layout), SUBMIT_POINT);
    wait_title_field(&sess, new_window_id, "submit", "NewWin", ACT_T);
    wait_quiet(&sess, "new Chromium window used");
    let new_capture = capture_app(&sess, new_window_id, Some(layout));
    assert!(u64_field(&new_capture.value, "layers") >= 1);
    drop(chromium);
    chromium = chromium2;
    let window_id = new_window_id;

    // --- Scenario 8: lock mid-task rejects input/capture, preserves state ---
    let (session, layout) = focus_chromium(&sess, window_id);
    let _ = click_at(&sess, window_id, &session, Some(layout), INPUT_POINT);
    shortcut(&sess, window_id, &session, Some(layout), KEY_A);
    let lock_text = "LockKeep";
    send_text(&sess, window_id, &session, Some(layout), lock_text);
    wait_title_field(&sess, window_id, "name", lock_text, ACT_T);
    wait_quiet(&sess, "pre-lock Chromium state");
    let lock_pid = chromium.pid;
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
        click_at(&sess, window_id, &session, None, SUBMIT_POINT),
        key_tap(&sess, window_id, &session, None, KEY_A, 0).1,
    ] {
        assert_error_in(&reply, &["locked"]);
    }
    let locked_capture = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&locked_capture, "locked");
    thread::sleep(Duration::from_millis(120));
    wait_title_field(&sess, window_id, "name", lock_text, T);
    chromium.assert_alive("lock engaging");
    lock.get_lock_surface().expect("lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("ack lock");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("commit lock");
    lock.wait_locked(T).expect("locked");
    let locked_input = click_at(&sess, window_id, &session, None, SUBMIT_POINT);
    assert_error_in(&locked_input, &["locked"]);
    let locked_capture = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&locked_capture, "locked");
    let locked_status = sess.status();
    assert_eq!(locked_status["active_connection_ids"], lock_active_ids);
    assert_eq!(locked_status["accepted_connections"], lock_accepted);
    chromium.assert_alive("locked");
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
        window_id,
        &post_session,
        Some(layout_before_lock),
        SUBMIT_POINT,
    );
    assert_error_in(&stale, &["stale_layout_generation"]);
    wait_title_field(&sess, window_id, "name", lock_text, T);
    let preserved_submit = click_at(
        &sess,
        window_id,
        &post_session,
        Some(protected_layout),
        SUBMIT_POINT,
    );
    assert_dispatched(&preserved_submit, "pointer_click");
    wait_title_field(&sess, window_id, "submit", lock_text, ACT_T);
    wait_quiet(&sess, "post-unlock submit");
    let unlocked_capture = capture_app(&sess, window_id, Some(protected_layout));
    assert!(u64_field(&unlocked_capture.value, "layers") >= 1);
    assert_eq!(chromium.pid, lock_pid);
    chromium.assert_alive("post-unlock");
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");

    // --- Scenario 9: D204 ordinary-keycode-pool agent text under us/de/fr ---
    let mut text_broker = InputBroker::connect(&sess);
    text_broker.hello("browser-text-broker");
    sess.wait_status(
        |s| s.get("input_source_connected").is_some_and(|v| v == "1"),
        T,
        "browser text input source connected",
    );
    let mut text_generation = sess
        .status()
        .get("keymap_generation")
        .and_then(|v| v.parse::<u64>().ok())
        .expect("browser initial keymap generation");
    let mut text_installs = sess
        .status()
        .get("keymap_installs")
        .and_then(|v| v.parse::<u64>().ok())
        .expect("browser initial keymap installs");
    let us_keymap = compile_keymap("us");
    let de_keymap = compile_keymap("de");
    let fr_keymap = compile_keymap("fr");
    let text_a = "yz r@example.com {a}/b-c";
    let text_b = "ß ü @ €";
    // BMP mixed punctuation/Unicode; Chromium 159's key-event converter
    // rejects non-BMP keysyms (observed Check failed 0xF600 vs 0x1F600), so
    // the emoji payload is covered by GTK3/Qt6/foot and recorded as SKIP here.
    let text_c = "a\"b\\c{}/[]<>@€é";
    let text_wide: String = (0..130u32)
        .map(|index| char::from_u32(0x0400 + index).expect("multi-phase symbol"))
        .collect();
    for (layout, keymap_text) in [("us", &us_keymap), ("de", &de_keymap), ("fr", &fr_keymap)] {
        text_generation += 1;
        text_installs += 1;
        text_broker.keymap(keymap_text);
        let generation = text_generation;
        let installs = text_installs;
        sess.wait_status(
            |s| {
                s.get("keymap_generation")
                    .and_then(|v| v.parse::<u64>().ok())
                    == Some(generation)
                    && s.get("keymap_installs").and_then(|v| v.parse::<u64>().ok())
                        == Some(installs)
            },
            T,
            &format!("install browser layout {layout}"),
        );
        let (session, layout_gen) = focus_chromium(&sess, window_id);
        let _ = click_at(&sess, window_id, &session, Some(layout_gen), INPUT_POINT);
        wait_quiet(&sess, "browser text input focus");
        let mut payloads = vec![text_a, text_b, text_c];
        if layout == "de" {
            payloads.push(text_wide.as_str());
        }
        for payload in payloads {
            shortcut(&sess, window_id, &session, Some(layout_gen), KEY_A);
            let (ok, stdout, stderr) = cli_agent_text(&sess, window_id, &session, payload);
            assert!(
                ok,
                "browser {layout} CLI text failed for {payload:?}: stdout={stdout} stderr={stderr}"
            );
            let reply =
                validate_response_envelope(stdout.trim()).expect("canonical browser text response");
            assert!(bool_field(&reply, "ok"), "browser text: {reply:?}");
            assert_eq!(str_field(&reply, "input_action"), "text");
            assert_eq!(str_field(&reply, "status"), "dispatched");
            assert_eq!(str_field(&reply, "delivery"), "dispatched");
            assert_eq!(str_field(&reply, "acceptance"), "unconfirmed");
            assert_eq!(
                u64_field(&reply, "text_chars"),
                payload.chars().count() as u64
            );
            assert!(
                !stdout.contains(payload),
                "browser text response leaked payload"
            );
            let expected_name = js_encode_component(payload);
            let matched = if console_oracle_present {
                wait_console_field(&chromium, "name", &expected_name, ACT_T)
            } else {
                let ok = try_wait_title_field(&sess, window_id, "name", &expected_name, ACT_T);
                if !ok {
                    panic!(
                        "browser {layout} read-back mismatch; last title={:?} err={}",
                        window_title(&sess, window_id),
                        chromium.err_tail()
                    );
                }
                true
            };
            assert!(
                matched,
                "browser {layout} {payload:?} read-back missing; last title={:?} err={}",
                window_title(&sess, window_id),
                chromium.err_tail()
            );
            chromium.assert_alive("agent text injection");
        }
        assert_eq!(sess.status()["keys_down"], "0");
        assert_eq!(sess.status()["modifiers_active"], "0");
    }
    // Restore a US human keymap for the remaining physical-key scenarios.
    text_generation += 1;
    text_installs += 1;
    text_broker.keymap(&us_keymap);
    let generation = text_generation;
    let installs = text_installs;
    sess.wait_status(
        |s| {
            s.get("keymap_generation")
                .and_then(|v| v.parse::<u64>().ok())
                == Some(generation)
                && s.get("keymap_installs").and_then(|v| v.parse::<u64>().ok()) == Some(installs)
        },
        T,
        "restore browser us layout",
    );
    println!(
        "browser-court: agent_text_layouts=us,de,fr payloads={} multi_phase={} readback=chromium-console title-bound={} non_bmp_emoji=SKIP(chromium_159_key_event_converter) keymaps_restored=true",
        if console_oracle_present { "A,B,C(BMP)" } else { "A,B,C(BMP,title)" },
        if console_oracle_present { "130" } else { "SKIP(console-absent)" },
        console_oracle_present
    );

    // --- Scenario 10: truthful/redacted evidence ---
    let (session, layout) = focus_chromium(&sess, window_id);
    let _ = click_at(&sess, window_id, &session, Some(layout), INPUT_POINT);
    shortcut(&sess, window_id, &session, Some(layout), KEY_A);
    let secret = "SecretChr7";
    send_text(&sess, window_id, &session, Some(layout), secret);
    wait_title_field(&sess, window_id, "name", secret, ACT_T);
    let (submit_raw, submit_reply) = input_raw(
        &sess,
        window_id,
        &session,
        Some(layout),
        InputAction::PointerClick {
            x: SUBMIT_POINT.0 as i32,
            y: SUBMIT_POINT.1 as i32,
            button: BTN_LEFT,
        },
    );
    assert_dispatched(&submit_reply, "pointer_click");
    assert!(!submit_raw.contains(secret));
    wait_title_field(&sess, window_id, "submit", secret, ACT_T);
    let event_count = assert_redacted_input_events(&sess);
    assert_no_raw_leak(
        &sess,
        &[
            sentinel,
            partial,
            "Recovery42",
            clip_sentinel,
            paste_sentinel,
            lock_text,
            "NewWin",
            "AnimKey",
            capture_sentinel,
            secret,
            text_a,
            text_b,
            text_c,
            text_wide.as_str(),
        ],
    );
    let ws_final = inspect_workspace(&sess);
    assert_eq!(
        str_field(&ws_final, "metadata_policy"),
        "untrusted_desktop_metadata"
    );
    let final_entry = array_field(&ws_final, "windows")
        .iter()
        .find(|window| window.field("window_id").and_then(JsonValue::as_u64) == Some(window_id))
        .cloned()
        .expect("final Chromium window entry");
    let final_title = str_field(&final_entry, "title").to_string();
    assert!(
        final_title.contains(secret),
        "title oracle missing final sentinel"
    );
    assert!(final_title.len() <= 128, "untrusted title exceeded bound");
    let final_capture = capture_app(&sess, window_id, Some(layout));
    assert!(u64_field(&final_capture.value, "layers") >= 1);
    chromium.assert_alive("final");
    let chrome_rss_kib = proc_rss_kib(chromium.pid);
    let final_status = sess.status();
    assert_eq!(final_status["phase"], "running");
    assert_eq!(final_status["keys_down"], "0");
    assert_eq!(final_status["modifiers_active"], "0");

    let elapsed_ms = started.elapsed().as_millis();
    let memory_peak = cgroup_metric("memory.peak");
    let memory_events = cgroup_metric("memory.events");
    let summary = format!(
        "test=browser_court_matrix_summary\n\
         result=PASS\n\
         backend=software-headless\n\
         scope=real-unmodified-chromium-process\n\
         chromium_version={chrome_version}\n\
         chromium_app_id={app_id}\n\
         chromium_capture_dimensions={startup_w}x{startup_h}\n\
         chromium_startup_layers={startup_layers}\n\
         chromium_launch_args={launch_args_display}\n\
         chromium_console_oracle={}\n\
         scenario_startup_map_geometry_capture=PASS\n\
         scenario_form_fill_submit=PASS\n\
         scenario_capture_driven_form_menu=PASS\n\
         capture_driven_input={capture_input_x},{capture_input_y}\n\
         capture_driven_submit={capture_submit_x},{capture_submit_y}\n\
         capture_driven_toggle={capture_toggle_x},{capture_toggle_y}\n\
         capture_driven_beta={capture_beta_x},{capture_beta_y}\n\
         scenario_native_select={}\n\
         scenario_custom_menu_pointer=PASS\n\
         scenario_clipboard_interop=PASS\n\
         scenario_animation=PASS\n\
         scenario_worker_kill_recovery=PASS\n\
         scenario_stale_target_lifecycle=PASS\n\
         scenario_lock_mid_task=PASS\n\
         scenario_agent_text_layout_independent=PASS\n\
         agent_text_layouts=us,de,fr\n\
         agent_text_multi_phase={}\n\
         agent_text_non_bmp_emoji=SKIP(chromium_159_key_event_converter_U1F600_mismatch_recorded)\n\
         scenario_redaction_no_raw_text=PASS\n\
         agent_input_events={event_count}\n\
         typed_key_events={typed_events}\n\
         chromium_rss_kib={chrome_rss_kib}\n\
         container_memory_peak={memory_peak}\n\
         container_memory_events={memory_events}\n\
         firefox=NOT_RUN\n\
         electron=NOT_RUN\n\
         nested_parent_hidden=NOT_RUN\n\
         physical_gpu_presentation=NOT_RUN\n\
         general_browser_compatibility=NOT_RUN\n\
         elapsed_ms={elapsed_ms}\n",
        if console_oracle_present {
            "present"
        } else {
            "absent"
        },
        native.status,
        if console_oracle_present {
            "130"
        } else {
            "SKIP"
        },
    );
    write_artifact("summary", &summary);
    if native.status != "PASS" {
        write_artifact(
            "native-select-detail",
            &format!("status={}\ndetail={}\n", native.status, native.detail),
        );
    }
    println!(
        "browser-court: PASS backend=software-headless chromium={} app_id={} native_select={} agent_text=PASS layouts=us,de,fr firefox=NOT_RUN electron=NOT_RUN nested=NOT_RUN physical=NOT_RUN scenarios=11/11 elapsed_ms={}",
        chrome_version, app_id, native.status, elapsed_ms
    );
    chromium.terminate();
    drop(unrelated);
    sess.quit();
}
