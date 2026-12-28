//! Default-suite end-to-end tests for the standalone external Hyprland IPC
//! compatibility adapter (`pikes-compat-hypr`): bounded authority state,
//! Quickshell-style request/event sockets, closed dispatch subset, fail-closed
//! refusal matrix, lock behavior and stale-socket restart.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder};
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{LockFixtureClient, SessionProc, WmFixtureClient};

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const STATUS_JSON: &str = "{\"configProvider\":\"lua\"}";

fn file_mode(path: &Path) -> u32 {
    fs::metadata(path)
        .unwrap_or_else(|e| panic!("metadata {}: {e}", path.display()))
        .permissions()
        .mode()
        & 0o777
}

fn try_raw_request(path: &Path, bytes: &[u8], shutdown_write: bool) -> Result<String, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream.write_all(bytes).map_err(|e| e.to_string())?;
    let _ = stream.flush();
    if shutdown_write {
        let _ = stream.shutdown(Shutdown::Write);
    }
    let mut out = Vec::new();
    stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

fn raw_request(path: &Path, bytes: &[u8], shutdown_write: bool) -> String {
    try_raw_request(path, bytes, shutdown_write)
        .unwrap_or_else(|e| panic!("request to {} failed: {e}", path.display()))
}

struct AdapterProc {
    child: Child,
    socket_dir: PathBuf,
    request_socket: PathBuf,
    event_socket: PathBuf,
    log_path: PathBuf,
}

impl AdapterProc {
    fn spawn(sess: &SessionProc, xdg: &Path, signature: &str) -> Self {
        let log_path = xdg.join(format!("adapter-{signature}.log"));
        let child = Command::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"))
            .env("XDG_RUNTIME_DIR", xdg)
            .arg("--runtime-dir")
            .arg(&sess.runtime_dir)
            .arg("--signature")
            .arg(signature)
            .arg("--interval-ms")
            .arg("20")
            .arg("--log")
            .arg(&log_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn pikes-compat-hypr");
        let socket_dir = xdg.join("hypr").join(signature);
        let request_socket = socket_dir.join(".socket.sock");
        let event_socket = socket_dir.join(".socket2.sock");
        let deadline = Instant::now() + T;
        loop {
            if request_socket.exists()
                && event_socket.exists()
                && UnixStream::connect(&event_socket).is_ok()
                && try_raw_request(&request_socket, b"j/status", false).as_deref()
                    == Ok(STATUS_JSON)
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for hypr adapter sockets under {}",
                socket_dir.display()
            );
            thread::sleep(Duration::from_millis(5));
        }
        Self {
            child,
            socket_dir,
            request_socket,
            event_socket,
            log_path,
        }
    }

    fn request(&self, request: &str, shutdown_write: bool) -> String {
        raw_request(&self.request_socket, request.as_bytes(), shutdown_write)
    }

    fn dispatch(&self, expression: &str) -> String {
        self.request(&format!("dispatch {expression}"), false)
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for AdapterProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct EventReader {
    stream: UnixStream,
    buf: String,
    lines: Vec<String>,
}

impl EventReader {
    fn connect(path: &Path) -> Self {
        let stream = UnixStream::connect(path)
            .unwrap_or_else(|e| panic!("connect event socket {}: {e}", path.display()));
        stream
            .set_nonblocking(true)
            .expect("nonblocking event socket");
        Self {
            stream,
            buf: String::new(),
            lines: Vec::new(),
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
                        self.lines.push(line);
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }

    fn clear(&mut self) {
        self.pump();
        self.lines.clear();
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
                "timeout waiting for event {what}; pending={:?}",
                self.lines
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

#[derive(Clone, Debug)]
struct StateWin {
    key: String,
    id: u64,
    workspace: u32,
    x: i32,
    visible: bool,
    floating: bool,
    fullscreen: bool,
}

fn parse_state(response: &str) -> (BTreeMap<String, String>, Vec<StateWin>) {
    let lines: Vec<&str> = response.lines().collect();
    assert_eq!(
        lines.first().copied(),
        Some("ok"),
        "state header: {response}"
    );
    let mut map = BTreeMap::new();
    let mut windows = Vec::new();
    let mut index = 1usize;
    while index < lines.len() {
        let line = lines[index];
        if line == "end" || line.is_empty() {
            index += 1;
            continue;
        }
        if let Some(value) = line.strip_prefix("window=") {
            let fields: Vec<&str> = value.split(',').collect();
            assert_eq!(fields.len(), 10, "window fields: {value}");
            let key = fields[0].to_string();
            let workspace: u32 = fields[1].parse().expect("window workspace");
            let x: i32 = fields[2].parse().expect("window x");
            let visible = fields[7] == "1";
            let meta = lines
                .get(index + 1)
                .and_then(|next| next.strip_prefix("window_meta="))
                .unwrap_or_else(|| panic!("window missing meta: {line}"));
            let meta_fields: Vec<&str> = meta.split(',').collect();
            assert_eq!(meta_fields.len(), 4, "window_meta fields: {meta}");
            assert_eq!(meta_fields[0], key, "window_meta key mismatch");
            let id: u64 = meta_fields[1].parse().expect("window id");
            windows.push(StateWin {
                key,
                id,
                workspace,
                x,
                visible,
                floating: meta_fields[2] == "1",
                fullscreen: meta_fields[3] == "1",
            });
            index += 2;
            continue;
        }
        assert!(
            !line.starts_with("window_meta="),
            "unpaired window_meta: {line}"
        );
        if let Some((key, value)) = line.split_once('=') {
            map.insert(key.to_string(), value.to_string());
        }
        index += 1;
    }
    (map, windows)
}

fn wait_authority<F: FnMut(&BTreeMap<String, String>, &[StateWin]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (BTreeMap<String, String>, Vec<StateWin>) {
    let deadline = Instant::now() + T;
    loop {
        let response = sess.ctl("omarchy-state");
        let (map, windows) = parse_state(&response);
        if pred(&map, &windows) {
            return (map, windows);
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for authority {what}; state={response}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn focused_id(map: &BTreeMap<String, String>, windows: &[StateWin]) -> Option<u64> {
    let key = map.get("focus_key")?;
    if key == "-" {
        return None;
    }
    windows
        .iter()
        .find(|window| &window.key == key)
        .map(|window| window.id)
}

fn wait_request<F: FnMut(&str) -> bool>(
    adapter: &AdapterProc,
    request: &str,
    mut pred: F,
    what: &str,
) -> String {
    let deadline = Instant::now() + T;
    loop {
        let response = adapter.request(request, false);
        if pred(&response) {
            return response;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for adapter {what}; response={response}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_request_contains(adapter: &AdapterProc, request: &str, needle: &str, what: &str) -> String {
    let needle_owned = needle.to_string();
    wait_request(
        adapter,
        request,
        |response| response.contains(&needle_owned),
        what,
    )
}

fn wait_workspace(sess: &SessionProc, workspace: &str, what: &str) {
    wait_authority(
        sess,
        |map, _| map.get("workspace").is_some_and(|value| value == workspace),
        what,
    );
}

fn create_private_xdg(sess: &SessionProc) -> PathBuf {
    let xdg = sess.runtime_dir.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create private XDG_RUNTIME_DIR");
    xdg
}

#[test]
fn hypr_ipc_serves_state_dispatch_events_and_refusals() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-main-{}", std::process::id());
    let mut adapter = AdapterProc::spawn(&sess, &xdg, &signature);

    assert_eq!(file_mode(&xdg.join("hypr")), 0o700);
    assert_eq!(file_mode(&adapter.socket_dir), 0o700);
    assert_eq!(file_mode(&adapter.request_socket), 0o600);
    assert_eq!(file_mode(&adapter.event_socket), 0o600);

    // Quickshell writes raw bytes without newline or write shutdown; both that
    // and a half-closed request client must receive one complete response.
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    assert_eq!(adapter.request("j/status", true), STATUS_JSON);

    let monitors = adapter.request("j/monitors", false);
    assert!(monitors.starts_with('[') && monitors.ends_with(']'));
    assert!(monitors.contains("\"name\":\"HEADLESS-1\""));
    assert!(monitors.contains("\"width\":320,\"height\":240"));
    assert!(monitors.contains("\"focused\":true"));
    assert!(monitors.contains("\"activeWorkspace\":{\"id\":1,\"name\":\"1\"}"));
    assert!(monitors.contains("\"reserved\":[0,0,0,0]"));
    assert!(!monitors.contains("\"address\""));
    assert!(!monitors.ends_with('\n'));

    let workspaces = adapter.request("j/workspaces", false);
    assert!(workspaces.contains("{\"id\":1,\"name\":\"1\""));
    assert!(workspaces.contains("\"windows\":0"));
    assert!(!workspaces.contains("address"));
    assert_eq!(adapter.request("j/clients", false), "[]");

    let mut events = EventReader::connect(&adapter.event_socket);
    let _slow_events = EventReader::connect(&adapter.event_socket);

    let mut alpha = WmFixtureClient::connect(&sess.socket_path, true).expect("connect alpha");
    alpha.set_title("alpha-title");
    alpha.set_app_id("pikes.alpha");
    alpha
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "one mapped window",
    );
    let id_a = wins[0].id;
    assert!(id_a > 0);
    let addr_a = format!("0x{id_a:x}");
    events.wait_exact(&format!("openwindow>>{addr_a},1,pikes.alpha,alpha-title"));
    events.wait_exact(&format!("activewindowv2>>{addr_a}"));

    let clients = wait_request_contains(
        &adapter,
        "j/clients",
        &format!("\"address\":\"{addr_a}\""),
        "alpha client",
    );
    assert!(clients.contains("\"title\":\"alpha-title\""));
    assert!(clients.contains("\"class\":\"pikes.alpha\",\"initialClass\":\"pikes.alpha\""));
    assert!(clients.contains("\"initialTitle\":\"alpha-title\""));
    assert!(clients.contains("\"pid\":0"));
    assert!(clients.contains("\"workspace\":{\"id\":1,\"name\":\"1\"}"));
    assert!(clients.contains("\"monitor\":0"));
    assert!(clients.contains("\"at\":["));
    assert!(clients.contains("\"size\":["));
    assert!(clients.contains("\"floating\":false,\"fullscreen\":0,\"fullscreenClient\":0"));
    assert!(clients.contains("\"pinned\":false,\"tags\":[],\"hidden\":false,\"mapped\":true"));
    assert!(clients.contains("\"focusHistoryID\":0"));
    assert!(clients.contains(&format!("\"stableId\":\"{id_a}\"")));

    wait_request_contains(
        &adapter,
        "j/workspaces",
        "\"windows\":1",
        "workspace one window",
    );

    let mut beta = WmFixtureClient::connect(&sess.socket_path, true).expect("connect beta");
    beta.set_title("beta-title");
    beta.set_app_id("pikes.beta");
    beta.commit_solid(COL_B, 320, 240, T).expect("commit beta");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| {
            windows.len() == 2
                && windows.iter().all(|window| window.visible)
                && windows.iter().any(|window| window.id != id_a)
        },
        "two mapped windows",
    );
    let id_b = wins
        .iter()
        .find(|window| window.id != id_a)
        .expect("beta window id")
        .id;
    let addr_b = format!("0x{id_b:x}");
    events.wait_exact(&format!("openwindow>>{addr_b},1,pikes.beta,beta-title"));
    events.wait_exact(&format!("activewindowv2>>{addr_b}"));
    let clients = wait_request_contains(
        &adapter,
        "j/clients",
        &format!("\"address\":\"{addr_b}\""),
        "beta client",
    );
    assert!(clients.contains("\"title\":\"beta-title\""));
    assert!(clients.contains("\"class\":\"pikes.beta\""));
    assert_eq!(clients.matches("\"address\":\"0x").count(), 2);
    wait_request_contains(
        &adapter,
        "j/workspaces",
        "\"windows\":2",
        "workspace two windows",
    );
    // A connected slow event client must not block request handling.
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);

    // Closed-subset refusals: non-ok responses, no authority mutation and no
    // command execution from client text.
    let baseline_state = sess.ctl("omarchy-state");
    assert_eq!(adapter.request("j/unknown", false), "unknown request");
    assert_eq!(adapter.request("j/status\n", false), "invalid request");
    let oversized = "a".repeat(4097);
    assert_eq!(adapter.request(&oversized, false), "invalid request");
    let rejected_dispatch = [
        "hl.dsp.focus({ workspace = \"m+1\" })".to_string(),
        "hl.dsp.focus({ workspace = \"special:scratchpad\" })".to_string(),
        "hl.dsp.focus({ workspace = \"0\" })".to_string(),
        "hl.dsp.focus({ workspace = \"11\" })".to_string(),
        "hl.dsp.focus({ monitor = \"HEADLESS-2\" })".to_string(),
        "hl.dsp.focus({ window = \"address:0xdeadbeef\" })".to_string(),
        "hl.dsp.focus(function() return 1 end)".to_string(),
        "hl.dsp.focus({\nworkspace = \"2\"\n})".to_string(),
        "hl.dsp.focus({ workspace = \"2\", workspace = \"1\" })".to_string(),
        "hl.dsp.focus({ workspace = \"2\", extra = true })".to_string(),
        "hl.dsp.focus({ workspace = \"2\\\" })".to_string(),
        format!("hl.dsp.window.fullscreen({{ mode = \"maximized\", window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.move({{ workspace = \"special:scratchpad\", window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.move({{ workspace = \"2\", follow = \"false\", window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.float({{ window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.alter_zorder({{ window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.pin({{ window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.tag({{ window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.resize({{ window = \"address:{addr_a}\", x = 1 }})"),
        format!("hl.dsp.window.center({{ window = \"address:{addr_a}\" }})"),
        "hl.dsp.layout(\"dwindle\")".to_string(),
        "hl.dsp.global(\"fullscreen\")".to_string(),
        "hl.dsp.exec_cmd(\"touch /tmp/pikes-hypr-pwned\")".to_string(),
        "o.workspaces.focus(2, \"DVI-1\")".to_string(),
        "workspace 2".to_string(),
    ];
    for expression in &rejected_dispatch {
        let response = adapter.dispatch(expression);
        assert!(
            response != "ok" && !response.starts_with("ok"),
            "dispatch {expression:?} must be rejected, got {response:?}"
        );
        assert!(
            response.len() <= 160 && !response.contains('\n'),
            "bounded safe error for {expression:?}: {response:?}"
        );
    }
    for raw in [
        "eval hl.config({})",
        "workspace 2",
        "hyprctl dispatch workspace 2",
        "dispatch workspace 2",
    ] {
        let response = adapter.request(raw, false);
        assert!(
            response != "ok" && !response.starts_with("ok"),
            "raw {raw:?} must be rejected, got {response:?}"
        );
    }
    assert!(!Path::new("/tmp/pikes-hypr-pwned").exists());
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);

    // Workspace dispatch and event ordering (create before switch/destroy).
    assert_eq!(
        adapter.dispatch("o.workspaces.focus(2, \"HEADLESS-1\")"),
        "ok"
    );
    wait_workspace(&sess, "2", "workspace 2");
    events.wait_exact("createworkspacev2>>2,2");
    events.wait_exact("focusedmon>>HEADLESS-1,2");
    events.wait_exact("workspacev2>>2,2");
    let monitors = wait_request_contains(
        &adapter,
        "j/monitors",
        "\"activeWorkspace\":{\"id\":2,\"name\":\"2\"}",
        "monitor workspace 2",
    );
    assert!(monitors.contains("\"reserved\":[0,0,0,0]"));
    let workspaces = wait_request_contains(
        &adapter,
        "j/workspaces",
        "{\"id\":2,\"name\":\"2\"",
        "workspace 2 list",
    );
    assert!(workspaces.contains("{\"id\":1,\"name\":\"1\""));
    assert!(workspaces.contains("\"windows\":0"));
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ monitor = \"HEADLESS-1\" })"),
        "ok"
    );
    wait_workspace(&sess, "2", "monitor focus remains workspace 2");
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"1\" })"),
        "ok"
    );
    wait_workspace(&sess, "1", "workspace 1");
    events.wait_exact("focusedmon>>HEADLESS-1,1");
    events.wait_exact("workspacev2>>1,1");
    events.wait_exact("destroyworkspacev2>>2,2");
    let workspaces = wait_request(
        &adapter,
        "j/workspaces",
        |response| !response.contains("\"id\":2,"),
        "workspace 2 removed",
    );
    assert!(workspaces.contains("{\"id\":1,\"name\":\"1\""));

    // Focus by synthetic address with and without 0x / hl.get_window.
    let (map, wins) = wait_authority(&sess, |_, _| true, "current state");
    let current_focus = focused_id(&map, &wins);
    let target_first = if current_focus == Some(id_a) {
        id_b
    } else {
        id_a
    };
    let target_second = if target_first == id_a { id_b } else { id_a };
    events.clear();
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.focus({{ window = \"address:0x{target_first:x}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| focused_id(map, windows) == Some(target_first),
        "focus first target",
    );
    events.wait_exact(&format!("activewindowv2>>0x{target_first:x}"));
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.focus({{ window = hl.get_window(\"address:{target_second:x}\") }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| focused_id(map, windows) == Some(target_second),
        "focus second target",
    );
    events.wait_exact(&format!("activewindowv2>>0x{target_second:x}"));

    // Move alpha to workspace 2 without following, then back with follow.
    events.clear();
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"2\", follow = false, window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "1")
                && windows
                    .iter()
                    .any(|window| window.id == id_a && window.workspace == 2)
        },
        "alpha moved to workspace 2 without follow",
    );
    events.wait_exact("createworkspacev2>>2,2");
    events.wait_exact(&format!("movewindowv2>>{addr_a},2,2"));
    let workspaces = wait_request_contains(
        &adapter,
        "j/workspaces",
        "\"id\":2,\"name\":\"2\"",
        "workspace 2 occupied",
    );
    assert!(workspaces.contains("\"windows\":1"));
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"1\", window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "1")
                && windows
                    .iter()
                    .any(|window| window.id == id_a && window.workspace == 1)
        },
        "alpha moved back to workspace 1",
    );
    events.wait_exact(&format!("movewindowv2>>{addr_a},1,1"));
    events.wait_exact("destroyworkspacev2>>2,2");
    wait_request(
        &adapter,
        "j/workspaces",
        |response| !response.contains("\"id\":2,"),
        "workspace 2 removed after move",
    );

    // Floating toggle plus on/off no-op semantics.
    events.clear();
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.float({{ action = \"toggle\", window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id_a && window.floating)
        },
        "alpha floating",
    );
    events.wait_exact(&format!("changefloatingmode>>{addr_a},1"));
    let floating_state = sess.ctl("omarchy-state");
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.float({{ action = \"on\", window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    assert_eq!(sess.ctl("omarchy-state"), floating_state);
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.float({{ action = \"off\", window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id_a && !window.floating)
        },
        "alpha tiled again",
    );
    events.wait_exact(&format!("changefloatingmode>>{addr_a},0"));

    // set_prop no_anim is an ok no-op without state mutation.
    let noop_state = sess.ctl("omarchy-state");
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.set_prop({{ prop = \"no_anim\", value = \"1\", window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.set_prop({{ prop = \"no_anim\", value = \"unset\", window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    assert_eq!(sess.ctl("omarchy-state"), noop_state);

    // Fullscreen toggle maps to authority fullscreen metadata plus aggregate
    // focused-workspace fullscreen event.
    events.clear();
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.fullscreen({{ mode = \"fullscreen\", window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id_a && window.fullscreen)
        },
        "alpha fullscreen",
    );
    events.wait_exact("fullscreen>>1");
    wait_request_contains(
        &adapter,
        "j/workspaces",
        "\"hasfullscreen\":true",
        "workspace fullscreen aggregate",
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.fullscreen({{ mode = \"fullscreen\", window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id_a && !window.fullscreen)
        },
        "alpha leaves fullscreen",
    );
    events.wait_exact("fullscreen>>0");

    // Directional focus between the two tiled columns; derive left/right from
    // the actual tile x positions (moving a window re-appends it to the tile
    // order, so column order is not assumed).
    let (map, wins) = wait_authority(&sess, |_, _| true, "focus precondition");
    let x_a = wins
        .iter()
        .find(|window| window.id == id_a)
        .expect("alpha position")
        .x;
    let x_b = wins
        .iter()
        .find(|window| window.id == id_b)
        .expect("beta position")
        .x;
    assert_ne!(x_a, x_b, "tiled windows must occupy distinct columns");
    let (left_id, right_id) = if x_a < x_b {
        (id_a, id_b)
    } else {
        (id_b, id_a)
    };
    events.clear();
    if focused_id(&map, &wins) != Some(left_id) {
        assert_eq!(
            adapter.dispatch(&format!(
                "hl.dsp.focus({{ window = \"address:0x{left_id:x}\" }})"
            )),
            "ok"
        );
        wait_authority(
            &sess,
            |map, windows| focused_id(map, windows) == Some(left_id),
            "left column focused before direction",
        );
        events.wait_exact(&format!("activewindowv2>>0x{left_id:x}"));
    }
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ direction = \"r\" })"),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| focused_id(map, windows) == Some(right_id),
        "direction right focuses right column",
    );
    events.wait_exact(&format!("activewindowv2>>0x{right_id:x}"));
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ direction = \"l\" })"),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| focused_id(map, windows) == Some(left_id),
        "direction left focuses left column",
    );
    events.wait_exact(&format!("activewindowv2>>0x{left_id:x}"));

    // Close beta: xdg close request, authority removal, closewindow event.
    events.clear();
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.close({{ window = \"address:{addr_b}\" }})"
        )),
        "ok"
    );
    beta.wait_close(T).expect("beta receives xdg close");
    assert_eq!(beta.close_count(), 1);
    beta.destroy_surface().expect("destroy beta surface");
    wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].id == id_a,
        "beta removed after destroy",
    );
    events.wait_exact(&format!("closewindow>>{addr_b}"));
    let clients = wait_request(
        &adapter,
        "j/clients",
        |response| response.matches("\"address\":\"0x").count() == 1,
        "one adapter client",
    );
    assert!(clients.contains(&format!("\"address\":\"{addr_a}\"")));
    assert!(!clients.contains(&addr_b));
    wait_request_contains(
        &adapter,
        "j/workspaces",
        "\"windows\":1",
        "one window workspace",
    );

    // Log never contains raw titles, app ids or dispatch expressions.
    let log = fs::read_to_string(&adapter.log_path).expect("adapter log readable");
    assert!(!log.contains("alpha-title"));
    assert!(!log.contains("beta-title"));
    assert!(!log.contains("pikes.alpha"));
    assert!(!log.contains("pikes.beta"));
    assert!(!log.contains("o.workspaces.focus"));
    assert!(!log.contains("hl.dsp"));
    assert!(!log.contains("address:"));

    // Kill the adapter, leave stale socket files, restart with the same
    // signature and verify clean rebind and state fetch.
    adapter.kill();
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    let clients = adapter.request("j/clients", false);
    assert!(clients.contains(&format!("\"address\":\"{addr_a}\"")));
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"2\" })"),
        "ok"
    );
    wait_workspace(&sess, "2", "workspace 2 after restart dispatch");
    assert!(adapter
        .request("j/monitors", false)
        .contains("\"activeWorkspace\":{\"id\":2,\"name\":\"2\"}"));
}

#[test]
fn hypr_ipc_answers_reads_and_rejects_dispatch_while_locked() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-lock-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);

    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("locked-title");
    client.set_app_id("pikes.locked");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit window");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "one mapped window",
    );
    let addr = format!("0x{:x}", wins[0].id);

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |status| {
            status
                .get("lock_phase")
                .is_some_and(|value| value == "locked")
                && status.get("locked").is_some_and(|value| value == "1")
        },
        T,
        "session locked",
    );
    // Allow the adapter's 20 ms state poll to observe locked=1.
    thread::sleep(Duration::from_millis(100));

    // Reads still answer while locked.
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    let monitors = adapter.request("j/monitors", false);
    assert!(monitors.contains("\"name\":\"HEADLESS-1\""));
    assert!(monitors.contains("\"activeWorkspace\":{\"id\":1,\"name\":\"1\"}"));
    let workspaces = adapter.request("j/workspaces", false);
    assert!(workspaces.starts_with('[') && workspaces.ends_with(']'));
    assert!(workspaces.contains("{\"id\":1,\"name\":\"1\""));
    let clients = adapter.request("j/clients", false);
    assert!(clients.starts_with('[') && clients.ends_with(']'));
    assert!(clients.len() <= 64 * 1024);

    let baseline = sess.ctl("omarchy-state");
    for expression in [
        "o.workspaces.focus(2, \"HEADLESS-1\")".to_string(),
        "hl.dsp.focus({ workspace = \"2\" })".to_string(),
        format!("hl.dsp.window.move({{ workspace = \"2\", window = \"address:{addr}\" }})"),
        format!("hl.dsp.window.close({{ window = \"address:{addr}\" }})"),
        format!("hl.dsp.window.float({{ action = \"toggle\", window = \"address:{addr}\" }})"),
        format!(
            "hl.dsp.window.fullscreen({{ mode = \"fullscreen\", window = \"address:{addr}\" }})"
        ),
        "hl.dsp.focus({ monitor = \"HEADLESS-1\" })".to_string(),
    ] {
        let response = adapter.dispatch(&expression);
        assert_eq!(
            response, "err locked",
            "locked dispatch {expression:?} must fail closed"
        );
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline);
    assert_eq!(sess.status()["workspace"], "1");
    lock.unlock_and_destroy().expect("unlock");
}
