//! Default-suite end-to-end tests for the standalone external Hyprland IPC
//! compatibility adapter (`pikes-compat-hypr`): bounded authority state,
//! Quickshell-style request/event sockets, closed dispatch subset, fail-closed
//! refusal matrix, lock behavior and stale-socket restart.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    parse_wm_layout, wait_until, FixtureLayer, LayerFixtureClient, LockFixtureClient, SessionProc,
    WmFixtureClient,
};
use pikes::core::control::JsonValue;
use rustix::net::sockopt::set_socket_recv_buffer_size;
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(10);
// Mirrors the bounded review/reference capacity documented in D223; bursts up
// to this capacity are served directly while the kernel backlog absorbs the
// connect burst.
const REQUEST_CLIENT_CAPACITY: usize = 128;
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const STATUS_JSON: &str = "{\"configProvider\":\"lua\",\"backend\":\"error\"}";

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
        Self::spawn_with_interval(sess, xdg, signature, Some(20))
    }

    fn spawn_with_interval(
        sess: &SessionProc,
        xdg: &Path,
        signature: &str,
        interval_ms: Option<u64>,
    ) -> Self {
        Self::spawn_in(&sess.runtime_dir, xdg, signature, interval_ms)
    }

    fn spawn_in(runtime_dir: &Path, xdg: &Path, signature: &str, interval_ms: Option<u64>) -> Self {
        Self::spawn_in_expecting(runtime_dir, xdg, signature, interval_ms, STATUS_JSON)
    }

    fn spawn_in_expecting(
        runtime_dir: &Path,
        xdg: &Path,
        signature: &str,
        interval_ms: Option<u64>,
        expected_status: &str,
    ) -> Self {
        let log_path = xdg.join(format!("adapter-{signature}.log"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"));
        command
            .env("XDG_RUNTIME_DIR", xdg)
            .arg("--runtime-dir")
            .arg(runtime_dir)
            .arg("--signature")
            .arg(signature);
        if let Some(interval_ms) = interval_ms {
            command.arg("--interval-ms").arg(interval_ms.to_string());
        }
        let child = command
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
                    == Ok(expected_status)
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

static NEXT_SHIM_RUN: AtomicU64 = AtomicU64::new(0);

fn create_hyprctl_symlink(xdg: &Path) -> PathBuf {
    let bin_dir = xdg.join("hyprctl-bin");
    fs::create_dir_all(&bin_dir).expect("create hyprctl bin dir");
    let link = bin_dir.join("hyprctl");
    let _ = fs::remove_file(&link);
    symlink(env!("CARGO_BIN_EXE_pikes-compat-hypr"), &link)
        .expect("symlink pikes-compat-hypr as hyprctl");
    link
}

fn create_shim_workdir(xdg: &Path) -> PathBuf {
    let dir = xdg.join("shim-work");
    fs::create_dir_all(&dir).expect("create shim work dir");
    dir
}

fn write_test_artifact(name: &str, text: &str) {
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let _ = fs::write(Path::new(&dir).join(name), text);
    }
}

fn proc_cpu_ns(pid: u32) -> u64 {
    let entries = match fs::read_dir(format!("/proc/{pid}/task")) {
        Ok(entries) => entries,
        Err(_) => return 0,
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        if let Ok(text) = fs::read_to_string(entry.path().join("schedstat")) {
            if let Some(first) = text.split_whitespace().next() {
                total = total.saturating_add(first.parse::<u64>().unwrap_or(0));
            }
        }
    }
    total
}

fn proc_ctxt_switches(pid: u32) -> (u64, u64) {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let mut voluntary = 0u64;
    let mut nonvoluntary = 0u64;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("voluntary_ctxt_switches:") {
            voluntary = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("nonvoluntary_ctxt_switches:") {
            nonvoluntary = rest.trim().parse().unwrap_or(0);
        }
    }
    (voluntary, nonvoluntary)
}

#[test]
fn hyprctl_watch_feed_latency_and_idle_evidence() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d208-watch-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, None);
    let mut events = EventReader::connect(&adapter.event_socket);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("d208-alpha");
    client.set_app_id("d208.alpha");
    let open_started = Instant::now();
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    events.wait_line(|line| line.starts_with("openwindow>>"), "openwindow");
    let open_ms = open_started.elapsed().as_millis();
    assert_eq!(task_count(&adapter.log_path, "event ready"), 1);
    let title_started = Instant::now();
    client.set_title("d208-alpha-title-2");
    events.wait_line(|line| line.starts_with("windowtitlev2>>"), "windowtitlev2");
    let title_ms = title_started.elapsed().as_millis();
    // Settle any immediate follow-up event, then measure idle adapter and
    // authority wakeups/CPU over a 1000 ms quiet window.
    thread::sleep(Duration::from_millis(80));
    events.clear();
    let adapter_pid = adapter.child.id();
    let adapter_cpu0 = proc_cpu_ns(adapter_pid);
    let (adapter_vol0, adapter_nonvol0) = proc_ctxt_switches(adapter_pid);
    let auth_cpu0 = proc_cpu_ns(sess.pid);
    let (auth_vol0, auth_nonvol0) = proc_ctxt_switches(sess.pid);
    let idle_started = Instant::now();
    thread::sleep(Duration::from_millis(1000));
    let idle_wall_ms = idle_started.elapsed().as_millis();
    let adapter_cpu = proc_cpu_ns(adapter_pid).saturating_sub(adapter_cpu0);
    let (adapter_vol, adapter_nonvol) = proc_ctxt_switches(adapter_pid);
    let adapter_ctxt = adapter_vol
        .saturating_sub(adapter_vol0)
        .saturating_add(adapter_nonvol.saturating_sub(adapter_nonvol0));
    let auth_cpu = proc_cpu_ns(sess.pid).saturating_sub(auth_cpu0);
    let (auth_vol, auth_nonvol) = proc_ctxt_switches(sess.pid);
    let auth_ctxt = auth_vol
        .saturating_sub(auth_vol0)
        .saturating_add(auth_nonvol.saturating_sub(auth_nonvol0));
    let summary = format!(
        "court=hypr-ipc-adapter-d208\nresult=PASS\nbackend=software-headless\ninterval_arg=default\nopen_ms={open_ms} title_ms={title_ms} idle_wall_ms={idle_wall_ms} adapter_cpu_ns={adapter_cpu} adapter_ctxt_switches={adapter_ctxt} authority_cpu_ns={auth_cpu} authority_ctxt_switches={auth_ctxt}\n"
    );
    write_test_artifact("d208-hypr-watch-summary.txt", &summary);
    println!("d208_hypr {summary}");
    assert!(
        open_ms < 30,
        "state-change event latency too high: {open_ms} ms"
    );
    assert!(title_ms < 30, "title event latency too high: {title_ms} ms");
    assert!(
        adapter_ctxt < 20,
        "adapter idle wakeups too high: {adapter_ctxt}"
    );
    assert!(
        adapter_cpu < 5_000_000,
        "adapter idle CPU too high: {adapter_cpu} ns in {idle_wall_ms} ms"
    );
    sess.quit();
}

fn task_count(log: &Path, needle: &str) -> usize {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(needle))
        .count()
}

fn spawn_shim(
    args: Vec<&'static str>,
    link: &Path,
    work: &Path,
    xdg: &Path,
    signature: &str,
) -> thread::JoinHandle<(bool, String, String)> {
    let link = link.to_path_buf();
    let work = work.to_path_buf();
    let xdg = xdg.to_path_buf();
    let signature = signature.to_string();
    thread::spawn(move || run_shim(&link, &work, &args, Some(&xdg), Some(&signature)))
}

struct ScriptActionAdapter {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

impl ScriptActionAdapter {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.runtime_dir.join("adapter.sock"))
            .expect("connect adapter socket");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("write timeout");
        let clone = stream.try_clone().expect("clone socket");
        let mut adapter = Self {
            stream,
            reader: BufReader::new(clone),
        };
        adapter.send_line("hello 5");
        assert_eq!(adapter.recv(), "ok hello\n");
        adapter
    }

    fn send_line(&mut self, line: &str) {
        self.stream
            .write_all(line.as_bytes())
            .and_then(|_| self.stream.write_all(b"\n"))
            .expect("write adapter line");
    }

    fn recv(&mut self) -> String {
        let mut line = String::new();
        self.reader.read_line(&mut line).expect("read adapter line");
        line
    }

    fn install_action(&mut self, token: u64, alias: &str) -> String {
        self.send_line(&format!(
            "install {token} 0\naction universal_paste {alias}\nend {token}"
        ));
        let reply = self.recv();
        assert!(
            reply.contains("action=1"),
            "action install reply missing action=1: {reply:?}"
        );
        reply
    }
}

fn assert_shim_rejected(
    program: &Path,
    work: &Path,
    args: &[&str],
    xdg: Option<&Path>,
    signature: Option<&str>,
    what: &str,
) -> String {
    let (ok, stdout, stderr) = run_shim(program, work, args, xdg, signature);
    assert!(!ok, "{what}: shim command {args:?} must fail closed");
    assert!(
        stdout.is_empty(),
        "{what}: rejected shim command {args:?} must not write stdout: {stdout:?}"
    );
    assert!(
        !stderr.is_empty(),
        "{what}: rejected shim command {args:?} needs bounded stderr"
    );
    assert!(
        stderr.len() <= 300 && stderr.ends_with('\n'),
        "{what}: stderr must stay bounded: {stderr:?}"
    );
    assert!(
        stderr.starts_with("pikes-compat-hypr: "),
        "{what}: unexpected stderr prefix: {stderr:?}"
    );
    stderr
}

fn run_shim(
    program: &Path,
    work: &Path,
    args: &[&str],
    xdg: Option<&Path>,
    signature: Option<&str>,
) -> (bool, String, String) {
    let seq = NEXT_SHIM_RUN.fetch_add(1, Ordering::Relaxed);
    let out_path = work.join(format!("shim-{}-{seq}.out", std::process::id()));
    let err_path = work.join(format!("shim-{}-{seq}.err", std::process::id()));
    let out_file = fs::File::create(&out_path).expect("create shim stdout");
    let err_file = fs::File::create(&err_path).expect("create shim stderr");
    let mut cmd = Command::new(program);
    cmd.args(args).env_clear();
    if let Some(xdg) = xdg {
        cmd.env("XDG_RUNTIME_DIR", xdg);
    }
    if let Some(signature) = signature {
        cmd.env("HYPRLAND_INSTANCE_SIGNATURE", signature);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    let mut child = cmd.spawn().expect("spawn hyprctl shim");
    let deadline = Instant::now() + T;
    let status = loop {
        match child.try_wait().expect("wait hyprctl shim") {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let stdout = fs::read_to_string(&out_path).unwrap_or_default();
                let stderr = fs::read_to_string(&err_path).unwrap_or_default();
                let _ = fs::remove_file(&out_path);
                let _ = fs::remove_file(&err_path);
                panic!("hyprctl shim {args:?} timed out; stdout={stdout:?} stderr={stderr:?}");
            }
            None => thread::sleep(Duration::from_millis(5)),
        }
    };
    let stdout = fs::read_to_string(&out_path).unwrap_or_default();
    let stderr = fs::read_to_string(&err_path).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    (status.success(), stdout, stderr)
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
            thread::sleep(Duration::from_millis(1));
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
    fullscreen: u8,
    fullscreen_client: u8,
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
            assert_eq!(meta_fields.len(), 5, "window_meta fields: {meta}");
            assert_eq!(meta_fields[0], key, "window_meta key mismatch");
            let id: u64 = meta_fields[1].parse().expect("window id");
            windows.push(StateWin {
                key,
                id,
                workspace,
                x,
                visible,
                floating: meta_fields[2] == "1",
                fullscreen: meta_fields[3].parse().expect("fullscreen mode"),
                fullscreen_client: meta_fields[4].parse().expect("fullscreen client mode"),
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
    let lock_path = adapter.socket_dir.join("hyprland.lock");
    assert_eq!(file_mode(&lock_path), 0o600);
    let lock_pid: u32 = fs::read_to_string(&lock_path)
        .expect("read hyprland.lock")
        .trim()
        .parse()
        .expect("numeric hyprland.lock pid");
    assert_eq!(lock_pid, sess.pid, "hyprland.lock reports authority pid");

    // Quickshell writes raw bytes without newline or write shutdown; both that
    // and a half-closed request client must receive one complete response.
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    assert_eq!(adapter.request("j/status", true), STATUS_JSON);
    let version = adapter.request("j/version", false);
    assert!(
        version.starts_with("{\"compositor\":\"pikes\",\"version\":\"") && version.ends_with('}'),
        "j/version: {version:?}"
    );
    assert!(version.contains("\"commit\":\"unknown\""));
    assert!(version.contains("\"date\":\"unknown\""));
    assert!(!version.contains("Hyprland") && !version.contains("hyprland"));
    let plain_version = adapter.request("version", false);
    assert!(
        plain_version.starts_with(&format!("pikes {} ", env!("CARGO_PKG_VERSION")))
            && plain_version.contains("compositor: pikes")
            && plain_version.contains("commit: unknown"),
        "version plain: {plain_version:?}"
    );
    assert_eq!(adapter.request("j/version extra", false), "unknown request");
    assert_eq!(adapter.request("version\n", false), "invalid request");

    let monitors = adapter.request("j/monitors", false);
    assert!(monitors.starts_with('[') && monitors.ends_with(']'));
    assert!(monitors.contains("\"name\":\"HEADLESS-1\""));
    assert!(monitors.contains("\"width\":320,\"height\":240"));
    assert!(monitors.contains("\"focused\":true"));
    assert!(monitors.contains("\"locked\":false,\"lockPhase\":\"unlocked\""));
    assert!(monitors.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    assert!(monitors.contains("\"reserved\":[0,0,0,0]"));
    assert!(!monitors.ends_with('\n'));

    let workspaces = adapter.request("j/workspaces", false);
    assert!(workspaces.contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\""));
    assert!(workspaces.contains("\"windows\":0"));
    assert_eq!(adapter.request("j/clients", false), "[]");
    assert_eq!(adapter.request("j/activewindow", false), "{}");
    assert_eq!(
        adapter.request("j/activeworkspace", false),
        "{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":0,\"hasfullscreen\":false,\"lastwindow\":\"0x0\",\"lastwindowtitle\":\"\",\"ispersistent\":false,\"tiledLayout\":\"dwindle\"}"
    );
    assert_eq!(adapter.request("cursorpos", false), "-1, -1");
    assert_eq!(adapter.request("j/cursorpos", false), "{\"x\":-1,\"y\":-1}");

    // Authority-owned pointer coordinates flow into both cursorpos forms.
    let moved = sess.ctl("synthetic-pointer-move 42 84");
    assert!(moved.starts_with("ok"), "pointer move failed: {moved}");
    assert_eq!(
        wait_request(
            &adapter,
            "cursorpos",
            |response| response == "42, 84",
            "cursorpos plain"
        ),
        "42, 84"
    );
    assert_eq!(adapter.request("j/cursorpos", false), "{\"x\":42,\"y\":84}");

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
    assert!(
        clients.contains(&format!("\"pid\":{}", std::process::id())),
        "clients must report the verified peer pid: {clients}"
    );
    assert!(clients
        .contains("\"workspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"));
    assert!(clients.contains("\"monitor\":0"));
    assert!(clients.contains("\"at\":["));
    assert!(clients.contains("\"size\":["));
    assert!(clients.contains("\"floating\":false,\"fullscreen\":0,\"fullscreenClient\":0"));
    assert!(clients.contains("\"pinned\":false,\"tags\":[],\"hidden\":false,\"mapped\":true"));
    assert!(clients.contains("\"focusHistoryID\":0"));
    assert!(clients.contains(&format!("\"stableId\":\"{id_a}\"")));
    let active = wait_request_contains(
        &adapter,
        "j/activewindow",
        &format!("\"address\":\"{addr_a}\""),
        "activewindow alpha",
    );
    assert!(active.contains("\"title\":\"alpha-title\""));
    assert!(active.contains("\"class\":\"pikes.alpha\",\"initialClass\":\"pikes.alpha\""));
    assert!(active
        .contains("\"workspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"));
    assert!(active.contains("\"size\":["));
    assert!(active.contains("\"pinned\":false"));
    assert!(active.contains("\"fullscreenClient\":0"));
    assert!(active.contains("\"focusHistoryID\":0"));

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
    let active = wait_request_contains(
        &adapter,
        "j/activewindow",
        &format!("\"address\":\"{addr_b}\""),
        "activewindow beta",
    );
    assert!(active.contains("\"title\":\"beta-title\""));
    assert!(active.contains("\"class\":\"pikes.beta\",\"initialClass\":\"pikes.beta\""));
    assert!(active.contains("\"focusHistoryID\":0"));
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
    let plain_active = adapter.request("activewindow", false);
    assert!(
        plain_active == "Invalid" || plain_active.starts_with("Window "),
        "plain activewindow: {plain_active:?}"
    );
    assert_eq!(adapter.request("activeworkspace", false), "unknown request");
    assert_eq!(adapter.request("j/status\n", false), "invalid request");
    let oversized = "a".repeat(4097);
    assert_eq!(adapter.request(&oversized, false), "invalid request");
    let rejected_dispatch = [
        "hl.dsp.focus({ workspace = \"m+2\" })".to_string(),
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
        format!("hl.dsp.window.fullscreen({{ mode = \"maximized\", action = \"bogus\", window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.move({{ workspace = \"special:\", window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.move({{ workspace = \"special:bad name\", window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.move({{ workspace = \"special:{}\", window = \"address:{addr_a}\" }})", "a".repeat(33)),
        "hl.dsp.workspace.toggle_special(\"\")".to_string(),
        "hl.dsp.workspace.toggle_special(\"bad name\")".to_string(),
        "hl.dsp.workspace.toggle_special(\"special:scratchpad\")".to_string(),
        "hl.dsp.workspace.toggle_special({ name = \"scratchpad\" })".to_string(),
        format!("hl.dsp.window.move({{ workspace = \"2\", follow = \"false\", window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.float({{ window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.alter_zorder({{ window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.alter_zorder({{ window = \"address:{addr_a}\", mode = \"side\" }})"),
        format!("hl.dsp.window.pin({{ window = \"address:{addr_a}\", action = \"set\" }})"),
        format!("hl.dsp.window.tag({{ window = \"address:{addr_a}\" }})"),
        format!("hl.dsp.window.tag({{ tag = \"+bad name\", window = \"address:{addr_a}\" }})"),
        "hl.dsp.window.tag({ tag = \"+omarchy-minimized-from-1\", window = \"address:deadbeef\" })"
            .to_string(),
        format!("hl.dsp.window.resize({{ window = \"address:{addr_a}\", x = 1 }})"),
        format!("hl.dsp.window.resize({{ window = \"address:{addr_a}\", x = 0, y = 10 }})"),
        format!("hl.dsp.window.resize({{ window = \"address:{addr_a}\", x = 16385, y = 10 }})"),
        format!("hl.dsp.window.move({{ window = \"address:{addr_a}\", x = 10, y = 0, relative = true }})"),
        format!("hl.dsp.window.center({{ window = \"address:{addr_a}\", extra = 1 }})"),
        "hl.dsp.layout(\"dwindle\")".to_string(),
        "hl.dsp.global(\"fullscreen\")".to_string(),
        "hl.dsp.exec_cmd(\"command\", { opacity = \"1 1\" })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { float = \"yes\" })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { floating = true, float = false })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { size = { 0, 100 } })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { size = \"1920 0\" })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { workspace = \"special:bad name\" })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { workspace = \"11\" })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { workspace = \"2 extra\" })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { float = true, })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { unknown = true })".to_string(),
        "hl.dsp.exec_cmd(\"command\", { no_initial_focus = 1 })".to_string(),
        "hl.dsp.exec_cmd(\"unterminated)".to_string(),
        "o.workspaces.focus(2, \"DVI-1\")".to_string(),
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
    events.wait_exact("focusedmonv2>>HEADLESS-1,2");
    events.wait_exact("workspacev2>>2,2");
    assert_eq!(
        wait_request(
            &adapter,
            "j/activeworkspace",
            |response| response.contains("\"id\":2"),
            "activeworkspace 2"
        ),
        "{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":0,\"hasfullscreen\":false,\"lastwindow\":\"0x0\",\"lastwindowtitle\":\"\",\"ispersistent\":false,\"tiledLayout\":\"dwindle\"}"
    );
    let monitors = wait_request_contains(
        &adapter,
        "j/monitors",
        "\"activeWorkspace\":{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"}",
        "monitor workspace 2",
    );
    assert!(monitors.contains("\"reserved\":[0,0,0,0]"));
    let workspaces = wait_request_contains(
        &adapter,
        "j/workspaces",
        "{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"",
        "workspace 2 list",
    );
    assert!(workspaces.contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\""));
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
    events.wait_exact("focusedmonv2>>HEADLESS-1,1");
    events.wait_exact("workspacev2>>1,1");
    events.wait_exact("destroyworkspacev2>>2,2");
    let workspaces = wait_request(
        &adapter,
        "j/workspaces",
        |response| !response.contains("\"id\":2,"),
        "workspace 2 removed",
    );
    assert!(workspaces.contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\""));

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
        "\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"",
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
                .any(|window| window.id == id_a && window.fullscreen == 2)
        },
        "alpha fullscreen",
    );
    events.wait_exact("fullscreen>>1");
    wait_request_contains(
        &adapter,
        "j/activewindow",
        "\"fullscreen\":2,\"fullscreenClient\":2",
        "activewindow fullscreen mode 2",
    );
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
                .any(|window| window.id == id_a && window.fullscreen == 0)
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
    assert!(adapter.request("j/monitors", false).contains(
        "\"activeWorkspace\":{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"}"
    ));
}

#[test]
fn hypr_ipc_serves_delayed_and_concurrent_request_writes() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-delayed-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);

    // Quickshell can complete a request-socket connection before its event
    // loop writes the request; an accepted socket must stay polled instead of
    // being dropped after one short read timeout.
    for delay_ms in [20u64, 80, 250] {
        let mut stream =
            UnixStream::connect(&adapter.request_socket).expect("connect delayed request");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("delayed read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("delayed write timeout");
        thread::sleep(Duration::from_millis(delay_ms));
        stream
            .write_all(b"j/monitors")
            .expect("write delayed j/monitors");
        let _ = stream.flush();
        let mut out = Vec::new();
        stream.read_to_end(&mut out).expect("read delayed response");
        let text = String::from_utf8(out).expect("utf8 delayed response");
        assert!(
            text.starts_with('[')
                && text.ends_with(']')
                && text.contains("\"name\":\"HEADLESS-1\""),
            "delayed request ({delay_ms} ms) response={text:?}"
        );
    }

    // Several connected clients whose writes arrive after a delay are all
    // served without loss, and an idle connected socket does not block other
    // requests.
    let silent = UnixStream::connect(&adapter.request_socket).expect("connect silent client");
    let mut delayed = Vec::new();
    for _ in 0..8 {
        let stream =
            UnixStream::connect(&adapter.request_socket).expect("connect concurrent delayed");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("concurrent read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("concurrent write timeout");
        delayed.push(stream);
    }
    thread::sleep(Duration::from_millis(60));
    for stream in &mut delayed {
        stream
            .write_all(b"j/workspaces")
            .expect("write concurrent delayed j/workspaces");
        let _ = stream.flush();
    }
    for (index, stream) in delayed.iter_mut().enumerate() {
        let mut out = Vec::new();
        stream
            .read_to_end(&mut out)
            .expect("read concurrent delayed response");
        let text = String::from_utf8(out).expect("utf8 concurrent response");
        assert!(
            text.starts_with('[')
                && text.ends_with(']')
                && text.contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\""),
            "concurrent delayed request {index} response={text:?}"
        );
    }
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    drop(silent);
}

#[test]
fn fullscreen_state_distinct_modes_configure_json_and_actions() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d319-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let mut alpha = WmFixtureClient::connect(&sess.socket_path, true).expect("connect alpha");
    alpha.set_title("alpha-d319");
    alpha.set_app_id("pikes.alpha");
    alpha
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "alpha mapped",
    );
    let id_a = wins[0].id;
    let mut beta = WmFixtureClient::connect(&sess.socket_path, true).expect("connect beta");
    beta.set_title("beta-d319");
    beta.set_app_id("pikes.beta");
    beta.commit_solid(COL_B, 320, 240, T).expect("commit beta");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| {
            windows.len() == 2
                && windows.iter().all(|window| window.visible)
                && windows.iter().any(|window| window.id != id_a)
        },
        "beta mapped",
    );
    let id_b = wins
        .iter()
        .find(|window| window.id != id_a)
        .expect("beta id")
        .id;
    let addr_b = format!("address:0x{id_b:x}");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("beta tiled configure");
    wait_request_contains(
        &adapter,
        "j/activewindow",
        &format!("\"address\":\"0x{id_b:x}\""),
        "adapter beta focused",
    );
    let expect_win = |sess: &SessionProc, fullscreen: u8, client: u8, what: &str| {
        wait_authority(
            sess,
            |_, windows| {
                windows.iter().any(|window| {
                    window.id == id_b
                        && window.fullscreen == fullscreen
                        && window.fullscreen_client == client
                })
            },
            what,
        );
    };
    let expect_json = |adapter: &AdapterProc, expected: &str, what: &str| {
        wait_request_contains(adapter, "j/activewindow", expected, what);
    };
    let dispatch = |expression: &str| {
        let response = adapter.dispatch(expression);
        assert_eq!(response, "ok", "dispatch {expression:?}");
    };

    // Client-only fullscreen state keeps internal tiled layout/geometry but
    // tells the client xdg_toplevel FULLSCREEN while emitting distinct JSON.
    dispatch(&format!(
        "hl.dsp.window.fullscreen_state({{ internal = 0, client = 2, window = \"{addr_b}\" }})"
    ));
    expect_win(&sess, 0, 2, "client-only fullscreen state");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 2, 4], T)
        .expect("client-only fullscreen configure keeps tiled size");
    expect_json(
        &adapter,
        "\"fullscreen\":0,\"fullscreenClient\":2",
        "client-only activewindow JSON",
    );

    // Internal fullscreen changes layout/geometry and the client configure.
    dispatch(&format!(
        "hl.dsp.window.fullscreen_state({{ internal = 2, client = 2, action = \"set\", window = \"{addr_b}\" }})"
    ));
    expect_win(&sess, 2, 2, "internal fullscreen state");
    beta.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("internal fullscreen configure");
    expect_json(
        &adapter,
        "\"fullscreen\":2,\"fullscreenClient\":2",
        "internal fullscreen activewindow JSON",
    );

    // Keep client (-1) and clear only the internal axis.
    dispatch(&format!(
        "hl.dsp.window.fullscreen_state({{ internal = 0, client = -1, action = \"set\", window = \"{addr_b}\" }})"
    ));
    expect_win(&sess, 0, 2, "internal cleared with client kept");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 2, 4], T)
        .expect("client kept while internal returns to tiled");
    expect_json(
        &adapter,
        "\"fullscreen\":0,\"fullscreenClient\":2",
        "kept client JSON",
    );

    // Unset away from the exact requested pair is a no-op.
    let before = beta.toplevel_configures().len();
    dispatch(&format!(
        "hl.dsp.window.fullscreen_state({{ internal = 2, client = 2, action = \"unset\", window = \"{addr_b}\" }})"
    ));
    expect_win(&sess, 0, 2, "unset away from pair preserves modes");
    assert_eq!(beta.toplevel_configures().len(), before);

    // Set/toggle/unset on the exact pair and legacy fullscreenstate pairs.
    dispatch(&format!(
        "hl.dsp.window.fullscreen_state({{ internal = 2, client = 2, action = \"set\", window = \"{addr_b}\" }})"
    ));
    expect_win(&sess, 2, 2, "set exact pair");
    beta.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("set exact pair configure");
    dispatch(&format!(
        "hl.dsp.window.fullscreen_state({{ internal = 2, client = 2, action = \"toggle\", window = \"{addr_b}\" }})"
    ));
    expect_win(&sess, 0, 0, "toggle matched pair clears both");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("toggle off configure");
    dispatch(&format!(
        "hl.dsp.window.fullscreen_state({{ internal = 2, client = 2, action = \"toggle\", window = \"{addr_b}\" }})"
    ));
    expect_win(&sess, 2, 2, "toggle unmatched pair sets both");
    beta.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("toggle on configure");
    dispatch(&format!(
        "hl.dsp.window.fullscreen_state({{ internal = 2, client = 2, action = \"unset\", window = \"{addr_b}\" }})"
    ));
    expect_win(&sess, 0, 0, "unset matched pair clears both");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("unset configure");
    assert_eq!(adapter.dispatch("fullscreenstate 1 2"), "ok");
    expect_win(&sess, 1, 2, "legacy nonzero internal/client pair");
    beta.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("legacy internal maximized configure");
    expect_json(
        &adapter,
        "\"fullscreen\":1,\"fullscreenClient\":2",
        "legacy pair JSON",
    );
    // Legacy `fullscreenstate` calls the pair action directly: repeating the
    // active pair clears both axes.
    assert_eq!(adapter.dispatch("fullscreenstate 1 2"), "ok");
    expect_win(&sess, 0, 0, "legacy exact pair repeat clears both");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("legacy repeat clear configure");
    assert_eq!(adapter.dispatch("fullscreenstate 0 0"), "ok");
    expect_win(&sess, 0, 0, "legacy clear");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("legacy clear configure");

    // Legacy typed `fullscreen [0|1|2]` uses both-axis single-mode semantics.
    assert_eq!(adapter.dispatch("fullscreen 1"), "ok");
    expect_win(&sess, 1, 1, "legacy fullscreen 1 maximized pair");
    beta.wait_toplevel_configure_states(320, 240, &[1, 4], T)
        .expect("legacy fullscreen 1 configure");
    assert_eq!(adapter.dispatch("fullscreen 1 unset"), "ok");
    expect_win(&sess, 0, 0, "legacy fullscreen 1 unset");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("legacy fullscreen unset configure");
    assert_eq!(adapter.dispatch("fullscreen 2"), "ok");
    expect_win(&sess, 2, 2, "legacy fullscreen 2 toggle pair");
    beta.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("legacy fullscreen 2 configure");
    assert_eq!(
        adapter.dispatch("hl.dsp.window.fullscreen({ layout_aware = false })"),
        "ok"
    );
    expect_win(&sess, 0, 0, "typed fullscreen default mode toggle off");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("typed fullscreen default mode configure");

    // Real xdg_toplevel client requests still sync internal + client.
    beta.set_fullscreen_request();
    expect_win(&sess, 2, 2, "client set_fullscreen request");
    beta.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("client fullscreen request configure");
    beta.unset_fullscreen_request();
    expect_win(&sess, 0, 0, "client unset_fullscreen request");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("client unset fullscreen request configure");
    beta.set_maximized_request();
    expect_win(&sess, 1, 1, "client set_maximized request");
    beta.wait_toplevel_configure_states(320, 240, &[1, 4], T)
        .expect("client maximized request configure");
    beta.unset_maximized_request();
    expect_win(&sess, 0, 0, "client unset_maximized request");
    beta.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("client unset maximized request configure");

    // A client request that does not act on its client axis is a pinned no-op
    // and must not collapse a distinct internal mode.
    assert_eq!(adapter.dispatch("fullscreenstate 1 0"), "ok");
    expect_win(&sess, 1, 0, "distinct internal maximized client none");
    beta.wait_toplevel_configure_states(320, 240, &[4], T)
        .expect("distinct internal max configure");
    let before = beta.toplevel_configures().len();
    beta.unset_fullscreen_request();
    expect_win(
        &sess,
        1,
        0,
        "client unfullscreen preserves distinct internal",
    );
    beta.wait_toplevel_configure_count(before + 1, T)
        .expect("no-op unfullscreen configure emitted");
    let last = beta.toplevel_configures().last().expect("configure");
    assert_eq!((last.width, last.height), (320, 240));
    assert_eq!(last.states, vec![4]);
    let before = beta.toplevel_configures().len();
    beta.unset_maximized_request();
    expect_win(&sess, 1, 0, "client unmaximize preserves distinct internal");
    beta.wait_toplevel_configure_count(before + 1, T)
        .expect("no-op unmaximize configure emitted");
    let last = beta.toplevel_configures().last().expect("configure");
    assert_eq!((last.width, last.height), (320, 240));
    assert_eq!(last.states, vec![4]);
    beta.set_maximized_request();
    expect_win(&sess, 1, 1, "client maximize resyncs both axes");
    beta.wait_toplevel_configure_states(320, 240, &[1, 4], T)
        .expect("client resync maximize configure");
    sess.quit();
}

#[test]
fn hypr_ipc_dispatch_fullscreen_state_resize_and_focused_defaults() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d194-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);

    let mut alpha = WmFixtureClient::connect(&sess.socket_path, true).expect("connect alpha");
    alpha.set_title("alpha-title");
    alpha.set_app_id("pikes.alpha");
    alpha
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "alpha mapped",
    );
    let id_a = wins[0].id;
    let mut beta = WmFixtureClient::connect(&sess.socket_path, true).expect("connect beta");
    beta.set_title("beta-title");
    beta.set_app_id("pikes.beta");
    beta.commit_solid(COL_B, 320, 240, T).expect("commit beta");
    let (map, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 2 && windows.iter().all(|w| w.visible),
        "two mapped windows",
    );
    let id_b = wins
        .iter()
        .find(|window| window.id != id_a)
        .expect("beta id")
        .id;
    assert_eq!(focused_id(&map, &wins), Some(id_b));
    wait_request_contains(
        &adapter,
        "j/activewindow",
        &format!("\"address\":\"0x{id_b:x}\""),
        "adapter focused beta",
    );
    let layout = parse_wm_layout(&sess.status()).expect("two window layout");
    assert_eq!(layout.iter().filter(|entry| entry.visible).count(), 2);
    assert!(layout
        .iter()
        .all(|entry| entry.tile_w == 160 && entry.tile_h == 240));

    // Omitted window resolves to the focused snapshot window for float.
    assert_eq!(
        adapter.dispatch("hl.dsp.window.float({ action = \"on\" })"),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id_b && window.floating)
        },
        "beta floating via omitted window",
    );
    assert_eq!(
        adapter.dispatch("hl.dsp.window.float({ action = \"off\" })"),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| windows.iter().all(|window| !window.floating),
        "beta tiled via omitted window",
    );

    // fullscreen_state maps omitted focused client 2/0 and legacy fallback.
    assert_eq!(
        adapter.dispatch("hl.dsp.window.fullscreen_state({ internal = 0, client = 2 })"),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows.iter().any(|window| {
                window.id == id_b && window.fullscreen == 0 && window.fullscreen_client == 2
            })
        },
        "beta client fullscreen via fullscreen_state",
    );
    wait_request_contains(
        &adapter,
        "j/activewindow",
        "\"fullscreen\":0,\"fullscreenClient\":2",
        "activewindow fullscreenClient 2",
    );
    assert_eq!(adapter.dispatch("fullscreenstate 2 2"), "ok");
    wait_authority(
        &sess,
        |_, windows| {
            windows.iter().any(|window| {
                window.id == id_b && window.fullscreen == 2 && window.fullscreen_client == 2
            })
        },
        "beta synced fullscreen via legacy fullscreenstate",
    );
    assert_eq!(adapter.dispatch("fullscreenstate 0 0"), "ok");
    wait_authority(
        &sess,
        |_, windows| {
            windows.iter().any(|window| {
                window.id == id_b && window.fullscreen == 0 && window.fullscreen_client == 0
            })
        },
        "beta fullscreen cleared via legacy fullscreenstate",
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.fullscreen_state({{ internal = 0, client = 1, window = \"address:0x{id_b:x}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows.iter().any(|window| {
                window.id == id_b && window.fullscreen == 0 && window.fullscreen_client == 1
            })
        },
        "beta client maximized mode flag",
    );
    wait_request_contains(
        &adapter,
        "j/activewindow",
        "\"fullscreen\":0,\"fullscreenClient\":1",
        "activewindow maximized mode 1",
    );
    assert_eq!(
        adapter.dispatch("hl.dsp.window.fullscreen_state({ internal = 0, client = 0 })"),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows.iter().any(|window| {
                window.id == id_b && window.fullscreen == 0 && window.fullscreen_client == 0
            })
        },
        "beta none via fullscreen_state",
    );
    let layout_before = parse_wm_layout(&sess.status()).expect("layout before resize");
    assert!(layout_before
        .iter()
        .all(|entry| entry.tile_w == 160 && entry.tile_h == 240));

    // Relative resize of the focused window; omitted and explicit address.
    assert_eq!(
        adapter.dispatch("hl.dsp.window.resize({ x = -80, y = 0, relative = true })"),
        "ok"
    );
    let resized = wait_layout(&sess, |layout| {
        let visible: Vec<_> = layout.iter().filter(|entry| entry.visible).collect();
        visible.len() == 2
            && visible.iter().any(|entry| entry.tile_w == 80)
            && visible.iter().any(|entry| entry.tile_w == 240)
    });
    let left = resized
        .iter()
        .filter(|entry| entry.visible)
        .min_by_key(|entry| entry.x)
        .expect("left tile");
    let right = resized
        .iter()
        .filter(|entry| entry.visible)
        .max_by_key(|entry| entry.x)
        .expect("right tile");
    assert_eq!(left.tile_w, 80);
    assert_eq!(right.tile_w, 240);
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.resize({{ window = \"address:0x{id_b:x}\", x = 80, y = 0, relative = true }})"
        )),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout
            .iter()
            .filter(|entry| entry.visible)
            .all(|entry| entry.tile_w == 160 && entry.tile_h == 240)
    });

    // Non-focused explicit target and malformed/bounds are refused with no mutation.
    let baseline = sess.ctl("omarchy-state");
    for expression in [
        format!(
            "hl.dsp.window.resize({{ window = \"address:0x{id_a:x}\", x = 10, y = 0, relative = true }})"
        ),
        "hl.dsp.window.resize({ x = 10, y = 0, relative = false })".to_string(),
        "hl.dsp.window.resize({ x = 1025, y = 0, relative = true })".to_string(),
        "hl.dsp.window.resize({ x = 0, y = 0, relative = true })".to_string(),
        "hl.dsp.window.resize({ x = 1.5, y = 0, relative = true })".to_string(),
        "hl.dsp.window.resize({ x = 2147483648, y = 0, relative = true })".to_string(),
        "hl.dsp.window.fullscreen_state({ internal = 0, client = 2, action = \"bogus\" })"
            .to_string(),
        "hl.dsp.window.fullscreen_state({ internal = 0, client = \"2\" })".to_string(),
        "fullscreenstate 0".to_string(),
        "resizeactive 0 0".to_string(),
        "resizewindowpixel exact 0 10,address:0x1a".to_string(),
        "moveactive 10".to_string(),
    ] {
        let response = adapter.dispatch(&expression);
        assert!(
            response != "ok" && !response.starts_with("ok"),
            "dispatch {expression:?} must be rejected, got {response:?}"
        );
        assert!(response.len() <= 160 && !response.contains('\n'));
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline);
    let log = fs::read_to_string(&adapter.log_path).expect("adapter log");
    assert!(!log.contains("address:") && !log.contains("hl.dsp"));
}

fn wait_layout<F: FnMut(&[common::WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
) -> Vec<common::WmLayoutEntry> {
    let deadline = Instant::now() + T;
    loop {
        let layout = parse_wm_layout(&sess.status()).expect("parse wm_layout");
        if pred(&layout) {
            return layout;
        }
        assert!(Instant::now() < deadline, "timeout waiting for wm layout");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn hypr_ipc_reports_special_workspace_state_events_and_dispatch() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-special-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let mut events = EventReader::connect(&adapter.event_socket);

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
    let id = wins[0].id;
    let addr = format!("0x{id:x}");
    events.wait_exact(&format!("openwindow>>{addr},1,pikes.alpha,alpha-title"));
    events.wait_exact(&format!("activewindowv2>>{addr}"));
    events.clear();

    // Move the focused window into a new named special workspace silently.
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"special:scratchpad\", follow = false, window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id && window.workspace == 11 && !window.visible)
        },
        "alpha hidden on special scratchpad",
    );
    sess.wait_status(
        |s| {
            s.get("wm_special_active").is_some_and(|value| value == "-")
                && s.get("wm_special_count").is_some_and(|v| v == "1")
        },
        T,
        "scratchpad created and hidden",
    );
    events.wait_exact(&format!(
        "movewindowv2>>{addr},special:scratchpad,special:scratchpad"
    ));
    events.wait_exact("activewindowv2>>");
    let workspaces = wait_request_contains(
        &adapter,
        "j/workspaces",
        "{\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\",",
        "hidden special workspace listed",
    );
    assert!(workspaces.contains("\"windows\":1"));
    assert!(!workspaces.contains("\"id\":-"));
    let clients = wait_request_contains(
        &adapter,
        "j/clients",
        "\"workspace\":{\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\"}",
        "client reports special workspace",
    );
    assert!(clients.contains(&format!("\"address\":\"{addr}\"")));
    let monitors = adapter.request("j/monitors", false);
    assert!(monitors.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    assert!(
        monitors.contains("\"specialWorkspace\":{\"address\":\"\",\"type\":\"\",\"name\":\"\"}")
    );

    // Toggle the special workspace on and off: exact event payloads and JSON.
    events.clear();
    assert_eq!(
        adapter.dispatch("hl.dsp.workspace.toggle_special(\"scratchpad\")"),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id && window.visible)
        },
        "scratchpad shown",
    );
    sess.wait_status(
        |s| {
            s.get("wm_special_active")
                .is_some_and(|value| value == "scratchpad")
        },
        T,
        "scratchpad active",
    );
    events.wait_exact("activespecial>>special:scratchpad,HEADLESS-1");
    events.wait_exact("activespecialv2>>special:scratchpad,special:scratchpad,HEADLESS-1");
    events.wait_exact(&format!("activewindowv2>>{addr}"));
    let monitors = wait_request_contains(
        &adapter,
        "j/monitors",
        "\"specialWorkspace\":{\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\"}",
        "monitor active special",
    );
    assert!(monitors.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));

    events.clear();
    assert_eq!(
        adapter.dispatch("hl.dsp.workspace.toggle_special(\"scratchpad\")"),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id && !window.visible)
        },
        "scratchpad hidden again",
    );
    sess.wait_status(
        |s| s.get("wm_special_active").is_some_and(|value| value == "-"),
        T,
        "scratchpad hidden state",
    );
    events.wait_exact("activespecial>>,HEADLESS-1");
    events.wait_exact("activespecialv2>>,,HEADLESS-1");
    events.wait_exact("activewindowv2>>");
    wait_request_contains(
        &adapter,
        "j/monitors",
        "\"specialWorkspace\":{\"address\":\"\",\"type\":\"\",\"name\":\"\"}",
        "monitor no active special",
    );

    // Second named special, active while empty: emitted identity is
    // special:qconsole with no id field or synthetic negative id.
    events.clear();
    assert_eq!(
        adapter.dispatch("hl.dsp.workspace.toggle_special(\"qconsole\")"),
        "ok"
    );
    sess.wait_status(
        |s| {
            s.get("wm_special_active")
                .is_some_and(|value| value == "qconsole")
                && s.get("wm_special_count").is_some_and(|v| v == "2")
        },
        T,
        "qconsole active",
    );
    events.wait_exact("activespecial>>special:qconsole,HEADLESS-1");
    events.wait_exact("activespecialv2>>special:qconsole,special:qconsole,HEADLESS-1");
    let workspaces = wait_request_contains(
        &adapter,
        "j/workspaces",
        "{\"address\":\"special:qconsole\",\"type\":\"special\",\"name\":\"special:qconsole\",",
        "empty active qconsole listed",
    );
    assert!(workspaces.contains(
        "\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\""
    ));
    let monitors = wait_request_contains(
        &adapter,
        "j/monitors",
        "\"specialWorkspace\":{\"address\":\"special:qconsole\",\"type\":\"special\",\"name\":\"special:qconsole\"}",
        "monitor active qconsole",
    );
    assert!(monitors.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    assert_eq!(
        adapter.dispatch("hl.dsp.workspace.toggle_special(\"qconsole\")"),
        "ok"
    );
    sess.wait_status(
        |s| s.get("wm_special_active").is_some_and(|value| value == "-"),
        T,
        "qconsole hidden",
    );

    // Move the window to qconsole with follow=true: switches the overlay,
    // updates workspace identity in movewindowv2 and focus.
    events.clear();
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"special:qconsole\", window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id && window.workspace == 12 && window.visible)
        },
        "alpha moved to qconsole with follow",
    );
    sess.wait_status(
        |s| {
            s.get("wm_special_active")
                .is_some_and(|value| value == "qconsole")
        },
        T,
        "qconsole active with moved window",
    );
    events.wait_exact("activespecial>>special:qconsole,HEADLESS-1");
    events.wait_exact("activespecialv2>>special:qconsole,special:qconsole,HEADLESS-1");
    events.wait_exact(&format!(
        "movewindowv2>>{addr},special:qconsole,special:qconsole"
    ));
    events.wait_exact(&format!("activewindowv2>>{addr}"));
    wait_request_contains(
        &adapter,
        "j/clients",
        "\"workspace\":{\"address\":\"special:qconsole\",\"type\":\"special\",\"name\":\"special:qconsole\"}",
        "client moved to qconsole",
    );

    // Toggle qconsole off and move alpha back to normal workspace 1.
    events.clear();
    assert_eq!(
        adapter.dispatch("hl.dsp.workspace.toggle_special(\"qconsole\")"),
        "ok"
    );
    sess.wait_status(
        |s| s.get("wm_special_active").is_some_and(|value| value == "-"),
        T,
        "qconsole hidden before home move",
    );
    events.wait_exact("activespecial>>,HEADLESS-1");
    events.wait_exact("activespecialv2>>,,HEADLESS-1");
    events.wait_exact("activewindowv2>>");
    events.clear();
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"1\", window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "1")
                && windows
                    .iter()
                    .any(|window| window.id == id && window.workspace == 1 && window.visible)
        },
        "alpha back on workspace 1",
    );
    events.wait_exact(&format!("movewindowv2>>{addr},1,1"));
    events.wait_exact(&format!("activewindowv2>>{addr}"));
    wait_request_contains(
        &adapter,
        "j/clients",
        "\"workspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}",
        "client back on workspace 1",
    );
    // Both named specials are now empty and inactive: they stay out of
    // j/workspaces while the authority retains their names (count=2).
    let workspaces = adapter.request("j/workspaces", false);
    assert!(!workspaces.contains("special:scratchpad"));
    assert!(!workspaces.contains("special:qconsole"));
    assert!(!workspaces.contains("\"id\":-"));
    let (map, _) = wait_authority(&sess, |_, _| true, "final special state");
    let final_status = sess.status();
    assert_eq!(final_status["wm_special_active"], "-");
    assert_eq!(final_status["wm_special_count"], "2");
    assert_eq!(map.get("workspace").map(String::as_str), Some("1"));
}

fn state_tags(response: &str) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for line in response.lines() {
        if let Some(rest) = line.strip_prefix("window_tags=") {
            let mut fields = rest.split(',');
            let key = fields.next().unwrap_or("").to_string();
            out.insert(key, fields.map(str::to_string).collect());
        }
    }
    out
}

fn run_eval_shim_with_socket(
    program: &Path,
    work: &Path,
    args: &[&str],
    xdg: &Path,
    response: Option<&str>,
) -> (Option<String>, bool, String, String) {
    let socket = xdg.join("lua-eval.sock");
    let listener = response.map(|_| {
        let _ = fs::remove_file(&socket);
        UnixListener::bind(&socket).expect("bind fake eval socket")
    });
    let server = listener.map(|listener| {
        let response = response.expect("response").to_string();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept eval client");
            let mut request = Vec::new();
            let mut buf = [0u8; 256];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(read) => {
                        request.extend_from_slice(&buf[..read]);
                        if request.len() > 512 {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.shutdown(Shutdown::Both);
            String::from_utf8_lossy(&request).into_owned()
        })
    });
    let (ok, stdout, stderr) = run_shim(program, work, args, Some(xdg), None);
    let request = server.and_then(|handle| handle.join().ok());
    (request, ok, stdout, stderr)
}

#[test]
fn hyprctl_eval_workspace_mode_forwards_bounded_private_eval_socket() {
    let base = std::env::temp_dir().join(format!(
        "pikes-eval-shim-{}-{}",
        std::process::id(),
        NEXT_SHIM_RUN.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&base);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&base)
        .expect("create eval shim dir");
    let shim_link = create_hyprctl_symlink(&base);
    let work = create_shim_workdir(&base);
    let template = |workspace: &str, mode: &str| {
        format!("o.workspace_mode({{ workspace = \"{workspace}\", mode = \"{mode}\" }})")
    };
    let valid = template("2", "floating");
    let (request, ok, stdout, stderr) = run_eval_shim_with_socket(
        &shim_link,
        &work,
        &["eval", valid.as_str()],
        &base,
        Some("ok\n"),
    );
    assert!(
        ok && stdout.is_empty() && stderr.is_empty(),
        "eval ok failed: stdout={stdout:?} stderr={stderr:?}"
    );
    assert_eq!(request.as_deref(), Some("workspace_mode 2 floating\n"));
    for response in [
        "err locked\n",
        "err unsupported_layout\n",
        "err busy\n",
        "err timeout\n",
        "err rejected\n",
        "err partial\n",
        "err lua_error\n",
        "err uncertain\n",
        "err partial_uncertain\n",
        "err timeout_uncertain\n",
        "err cancelled\n",
        "err unavailable\n",
        "garbage\n",
        "\u{1}\n",
    ] {
        let (request, ok, stdout, stderr) = run_eval_shim_with_socket(
            &shim_link,
            &work,
            &["eval", valid.as_str()],
            &base,
            Some(response),
        );
        assert_eq!(
            request.as_deref(),
            Some("workspace_mode 2 floating\n"),
            "request for response {response:?}"
        );
        assert!(!ok, "response {response:?} must fail closed");
        assert!(stdout.is_empty(), "response {response:?} stdout={stdout:?}");
        assert!(
            stderr.starts_with("pikes-compat-hypr: ")
                && stderr.len() <= 300
                && stderr.ends_with('\n'),
            "bounded stderr for {response:?}: {stderr:?}"
        );
        if response == "err locked\n" {
            assert!(stderr.contains("err locked"), "locked stderr={stderr:?}");
        }
    }
    let (request, ok, stdout, stderr) =
        run_eval_shim_with_socket(&shim_link, &work, &["eval", valid.as_str()], &base, None);
    assert!(request.is_none() && !ok && stdout.is_empty());
    assert!(
        stderr.contains("socket_unavailable"),
        "missing socket stderr={stderr:?}"
    );
    let collision = base.join("lua-eval.sock");
    let _ = fs::remove_file(&collision);
    fs::create_dir(&collision).expect("create collision dir");
    let (_, ok, stdout, stderr) =
        run_eval_shim_with_socket(&shim_link, &work, &["eval", valid.as_str()], &base, None);
    assert!(!ok && stdout.is_empty());
    assert!(
        stderr.contains("socket_path_collision"),
        "collision stderr={stderr:?}"
    );
    fs::remove_dir(&collision).expect("remove collision dir");
    for bad in [
        "o.workspace_mode({ workspace = \"0\", mode = \"floating\" })".to_string(),
        template("11", "floating"),
        template("01", "floating"),
        template("1", "tile"),
        format!("{} extra", template("1", "floating")),
        "hl.config({})".to_string(),
    ] {
        let stderr = assert_shim_rejected(
            &shim_link,
            &work,
            &["eval", bad.as_str()],
            Some(&base),
            None,
            "malformed eval workspace mode",
        );
        assert!(stderr.len() <= 300);
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn hyprctl_eval_window_rule_forwards_bounded_general_eval_socket_request() {
    let base = std::env::temp_dir().join(format!(
        "pikes-eval-general-{}-{}",
        std::process::id(),
        NEXT_SHIM_RUN.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&base);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&base)
        .expect("create eval general shim dir");
    let shim_link = create_hyprctl_symlink(&base);
    let work = create_shim_workdir(&base);
    let hex = |text: &str| -> String { text.bytes().map(|byte| format!("{byte:02x}")).collect() };
    for source in [
        "hl.window_rule({ name = \"omarchy-remote-screen-share\", match = { class = \".*\" }, no_screen_share = false, enabled = true })",
        "if omarchy_about_size_rule then omarchy_about_size_rule:set_enabled(false) end; omarchy_about_size_rule = nil; omarchy_about_size_rule = hl.window_rule({ match = { class = \"org.omarchy.about\" }, size = { 320, 240 } })",
    ] {
        let expected = format!("lua {}\n", hex(source));
        let (request, ok, stdout, stderr) = run_eval_shim_with_socket(
            &shim_link,
            &work,
            &["eval", source],
            &base,
            Some("ok\n"),
        );
        assert!(
            ok && stdout.is_empty() && stderr.is_empty(),
            "eval general ok failed: stdout={stdout:?} stderr={stderr:?}"
        );
        assert_eq!(request.as_deref(), Some(expected.as_str()));
    }
    let _ = fs::remove_dir_all(&base);
}

fn eval_focus_template(workspace: &str) -> String {
    format!(
        "\n  local focus = hl.dsp.focus({{ workspace = \"{workspace}\" }})\n  if hl.get_config('cursor.no_warps') then\n    return hl.dispatch(focus)\n  end\n\n  hl.config({{ cursor = {{ no_warps = true }} }})\n  local ok, result = pcall(hl.dispatch, focus)\n  hl.config({{ cursor = {{ no_warps = false }} }})\n  if not ok then\n    error(result)\n  end\n  return result\n"
    )
}

#[test]
fn hypr_ipc_window_tag_eval_and_minimized_dock_roundtrip() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d197-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let shim_link = create_hyprctl_symlink(&xdg);
    let shim_work = create_shim_workdir(&xdg);

    let mut alpha = WmFixtureClient::connect(&sess.socket_path, true).expect("connect alpha");
    alpha.set_title("alpha-title");
    alpha.set_app_id("pikes.alpha");
    alpha
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "one mapped focused window",
    );
    let key = wins[0].key.clone();
    let id = wins[0].id;
    let addr = format!("0x{id:x}");
    wait_request_contains(
        &adapter,
        "j/clients",
        &format!("\"address\":\"{addr}\""),
        "adapter sees alpha before dispatch",
    );
    let baseline = sess.status();

    let tag_cmd = |op: &str, name: &str| {
        format!("hl.dsp.window.tag({{ tag = \"{op}{name}\", window = \"address:{addr}\" }})")
    };
    assert_eq!(
        adapter.dispatch(&tag_cmd("+", "omarchy-minimized-from-1")),
        "ok"
    );
    let (_, _) = wait_authority(
        &sess,
        |_, _| {
            state_tags(&sess.ctl("omarchy-state")).get(&key)
                == Some(&vec!["omarchy-minimized-from-1".to_string()])
        },
        "tag add",
    );
    wait_request_contains(
        &adapter,
        "j/clients",
        "\"tags\":[\"omarchy-minimized-from-1\"]",
        "clients tag truth",
    );
    wait_request_contains(
        &adapter,
        "j/activewindow",
        "\"tags\":[\"omarchy-minimized-from-1\"]",
        "activewindow tag truth",
    );
    let tagged_state = sess.ctl("omarchy-state");
    assert_eq!(
        adapter.dispatch(&tag_cmd("+", "omarchy-minimized-from-1")),
        "ok"
    );
    let (_, _) = wait_authority(&sess, |_, _| true, "duplicate tag settled");
    assert_eq!(
        state_tags(&sess.ctl("omarchy-state"))
            .get(&key)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        adapter.dispatch(&tag_cmd("+", "omarchy-minimized-from-2")),
        "ok"
    );
    assert_eq!(
        adapter.dispatch(&tag_cmd("-", "omarchy-minimized-from-1")),
        "ok"
    );
    let (_, _) = wait_authority(
        &sess,
        |_, _| {
            state_tags(&sess.ctl("omarchy-state")).get(&key)
                == Some(&vec!["omarchy-minimized-from-2".to_string()])
        },
        "old workspace tag removed",
    );
    assert_eq!(
        adapter.dispatch(&tag_cmd("-", "omarchy-minimized-from-2")),
        "ok"
    );
    let (_, _) = wait_authority(
        &sess,
        |_, _| !state_tags(&sess.ctl("omarchy-state")).contains_key(&key),
        "tag removed",
    );
    assert_eq!(adapter.dispatch(&tag_cmd("-", "absent")), "ok");
    let _ = tagged_state;
    for index in 0..8 {
        assert_eq!(
            adapter.dispatch(&tag_cmd("+", &format!("tag-{index}"))),
            "ok"
        );
    }
    assert_eq!(
        adapter.dispatch(&tag_cmd("+", "tag-overflow")),
        "err window tag limit"
    );
    for index in 0..8 {
        assert_eq!(
            adapter.dispatch(&tag_cmd("-", &format!("tag-{index}"))),
            "ok"
        );
    }
    let (_, _) = wait_authority(
        &sess,
        |_, _| !state_tags(&sess.ctl("omarchy-state")).contains_key(&key),
        "overflow tags removed",
    );
    assert_eq!(sess.status()["wm_layout"], baseline["wm_layout"]);
    assert_eq!(sess.status()["wm_focus"], baseline["wm_focus"]);

    // Closed dispatch with explicit address/follow=false hides on a named
    // special workspace; tags and membership survive, then restore geometrically.
    assert_eq!(
        adapter.dispatch(&tag_cmd("+", "omarchy-minimized-from-1")),
        "ok"
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"special:minimized\", follow = false, window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id && window.workspace == 11 && !window.visible)
        },
        "alpha hidden on special:minimized",
    );
    sess.wait_status(
        |s| {
            s.get("workspace").is_some_and(|v| v == "1")
                && s.get("wm_special_active").is_some_and(|v| v == "-")
        },
        T,
        "minimized keeps workspace and hides special",
    );
    let clients = wait_request_contains(
        &adapter,
        "j/clients",
        "\"workspace\":{\"address\":\"special:minimized\",\"type\":\"special\",\"name\":\"special:minimized\"}",
        "clients minimized special workspace",
    );
    assert!(clients.contains(&format!("\"address\":\"{addr}\"")));
    assert!(clients.contains("\"tags\":[\"omarchy-minimized-from-1\"]"));
    assert!(state_tags(&sess.ctl("omarchy-state"))
        .get(&key)
        .is_some_and(|tags| tags == &vec!["omarchy-minimized-from-1".to_string()]));

    // The pinned script's eval template translates only to a closed focus
    // dispatch: from workspace 2 it returns to workspace 1 without warp.
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"2\" })"),
        "ok"
    );
    wait_workspace(&sess, "2", "workspace 2 before eval focus");
    let (ok, stdout, stderr) = run_shim(
        &shim_link,
        &shim_work,
        &["eval", eval_focus_template("1").as_str()],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stderr.is_empty(),
        "eval template failed: stdout={stdout:?} stderr={stderr:?}"
    );
    assert_eq!(stdout, "ok\n");
    wait_workspace(&sess, "1", "eval focus template returns workspace 1");
    for bad in [
        "hl.config({})".to_string(),
        eval_focus_template("0"),
        eval_focus_template("m+1"),
        format!("{} extra", eval_focus_template("1")),
        eval_focus_template("1").replace("error(result)", "os.execute('true')"),
    ] {
        let stderr = assert_shim_rejected(
            &shim_link,
            &shim_work,
            &["eval", bad.as_str()],
            Some(&xdg),
            Some(&signature),
            "malformed eval",
        );
        assert!(stderr.len() <= 300);
    }
    assert_eq!(
        adapter.request(&format!("eval {}", eval_focus_template("2")), false),
        "invalid request"
    );

    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"1\", follow = false, window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|v| v == "1")
                && windows
                    .iter()
                    .any(|window| window.id == id && window.workspace == 1 && window.visible)
        },
        "alpha restored to workspace 1",
    );
    assert_eq!(sess.status()["wm_layout"], baseline["wm_layout"]);
    wait_request_contains(
        &adapter,
        "j/clients",
        "\"workspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}",
        "clients restored workspace 1",
    );
    assert!(state_tags(&sess.ctl("omarchy-state"))
        .get(&key)
        .is_some_and(|tags| tags == &vec!["omarchy-minimized-from-1".to_string()]));
    assert_eq!(
        adapter.dispatch(&tag_cmd("-", "omarchy-minimized-from-1")),
        "ok"
    );
    let (_, _) = wait_authority(
        &sess,
        |_, _| !state_tags(&sess.ctl("omarchy-state")).contains_key(&key),
        "restored tag removed",
    );
    assert_eq!(sess.status()["wm_layout"], baseline["wm_layout"]);
}

#[test]
fn hyprctl_shim_serves_closed_subset_and_forwards_adapter_requests() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-shim-{}", std::process::id());
    let mut adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);

    // Multi-call argv[0] dispatch: the binary's normal name stays the adapter
    // server; the private symlink named `hyprctl` runs shim mode.
    let direct = Path::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"));
    let (ok, stdout, stderr) = run_shim(direct, &work, &["--help"], None, None);
    assert!(!ok);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains("usage: pikes-compat-hypr"),
        "direct argv[0] must keep adapter mode: {stderr:?}"
    );
    let stderr = assert_shim_rejected(&link, &work, &["--help"], None, None, "shim help");
    assert!(
        !stderr.contains("usage: pikes-compat-hypr") && stderr.contains("unsupported"),
        "argv[0]=hyprctl must select shim mode: {stderr:?}"
    );

    // Observed Quickshell Style.qml startup batch: blank-line separated JSON
    // chunks sourced live from the authority snapshot.
    let batch_spec =
        "getoption decoration:rounding ; getoption general:gaps_out ; getoption animations:enabled";
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "--batch", batch_spec],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "batch getoption failed: {stderr}");
    assert!(stderr.is_empty());
    let expected_batch = "{\"option\":\"decoration:rounding\",\"int\":0}\n\n{\"option\":\"general:gaps_out\",\"int\":0,\"css\":\"0 0 0 0\"}\n\n{\"option\":\"animations:enabled\",\"int\":0,\"bool\":false}\n";
    assert_eq!(stdout, expected_batch);
    let chunks: Vec<&str> = stdout.trim().split("\n\n").collect();
    assert_eq!(chunks.len(), 3);
    assert!(chunks
        .iter()
        .all(|chunk| chunk.starts_with('{') && chunk.ends_with('}')));
    assert_eq!(chunks[0], "{\"option\":\"decoration:rounding\",\"int\":0}");
    assert_eq!(
        chunks[1],
        "{\"option\":\"general:gaps_out\",\"int\":0,\"css\":\"0 0 0 0\"}"
    );
    assert_eq!(
        chunks[2],
        "{\"option\":\"animations:enabled\",\"int\":0,\"bool\":false}"
    );

    // Single closed getoption, with the JSON flag before or after the command.
    for (args, expected) in [
        (
            ["-j", "getoption", "general:layout"],
            "{\"option\":\"general:layout\",\"int\":0,\"str\":\"dwindle\"}",
        ),
        (
            ["getoption", "input:kb_layout", "-j"],
            "{\"option\":\"input:kb_layout\",\"int\":0,\"str\":\"us\"}",
        ),
        (
            ["-j", "getoption", "input:kb_variant"],
            "{\"option\":\"input:kb_variant\",\"int\":0,\"str\":\"\"}",
        ),
        (
            ["-j", "getoption", "misc:disable_autoreload"],
            "{\"option\":\"misc:disable_autoreload\",\"int\":0,\"bool\":true}",
        ),
        (
            ["-j", "getoption", "misc.disable_autoreload"],
            "{\"option\":\"misc:disable_autoreload\",\"int\":0,\"bool\":true}",
        ),
        (
            ["-j", "getoption", "debug.suppress_errors"],
            "{\"option\":\"debug:suppress_errors\",\"int\":0,\"bool\":false}",
        ),
        (
            ["-j", "getoption", "decoration:blur:enabled"],
            "{\"option\":\"decoration:blur:enabled\",\"int\":0,\"bool\":false}",
        ),
        (
            ["-j", "getoption", "decoration:shadow:enabled"],
            "{\"option\":\"decoration:shadow:enabled\",\"int\":0,\"bool\":false}",
        ),
    ] {
        let (ok, stdout, stderr) = run_shim(&link, &work, &args, Some(&xdg), Some(&signature));
        assert!(ok, "getoption {args:?} failed: {stderr}");
        assert!(stderr.is_empty());
        assert_eq!(stdout.trim_end(), expected);
    }

    // Truthful no-Hyprland-plugin-ABI response, flag before or after.
    for args in [["plugin", "list", "-j"], ["-j", "plugin", "list"]] {
        let (ok, stdout, stderr) = run_shim(&link, &work, &args, None, None);
        assert!(ok, "plugin list failed: {stderr}");
        assert!(stderr.is_empty());
        assert_eq!(stdout, "[]\n");
    }

    // Truthful version query forwarded to the adapter (json and plain).
    for args in [["-j", "version"], ["version", "-j"]] {
        let (ok, stdout, stderr) = run_shim(&link, &work, &args, Some(&xdg), Some(&signature));
        assert!(ok, "version failed: {stderr}");
        assert!(stderr.is_empty());
        assert!(
            stdout.starts_with("{\"compositor\":\"pikes\"")
                && stdout.ends_with("}\n")
                && stdout.contains("\"commit\":\"unknown\"")
                && stdout.contains("\"date\":\"unknown\""),
            "version json: {stdout:?}"
        );
    }
    let (ok, stdout, stderr) = run_shim(&link, &work, &["version"], Some(&xdg), Some(&signature));
    assert!(ok, "plain version failed: {stderr}");
    assert!(stderr.is_empty());
    assert!(
        stdout.starts_with(&format!("pikes {} ", env!("CARGO_PKG_VERSION")))
            && stdout.contains("commit: unknown")
            && stdout.ends_with('\n'),
        "version plain: {stdout:?}"
    );

    // Single seat with authority-backed default US layout (stub-backed seat).
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "devices"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "devices failed: {stderr}");
    assert!(stderr.is_empty());
    assert!(stdout.starts_with("{\"pikesSynthetic\":true,\"mice\":[],\"keyboards\":[{"));
    assert!(stdout.ends_with("\"switches\":[]}\n"));
    for needle in [
        "\"name\":\"pikes-seat0\"",
        "\"layout\":\"us\"",
        "\"variant\":\"\"",
        "\"options\":\"\"",
        "\"active_keymap\":\"English (US)\"",
        "\"active_layout_index\":0",
        "\"main\":true",
        "\"tablets\":[]",
        "\"touch\":[]",
    ] {
        assert!(
            stdout.contains(needle),
            "devices JSON missing {needle}: {stdout:?}"
        );
    }
    assert!(!stdout.contains("\"keyboards\":[]"));
    assert_eq!(stdout.matches("\"name\":\"pikes-seat0\"").count(), 1);

    // hyprsunset is absent/honestly rejected nonzero with no stdout.
    for args in [
        vec!["hyprsunset", "temperature"],
        vec!["hyprsunset", "temperature", "4000"],
        vec!["hyprsunset", "identity"],
    ] {
        let stderr = assert_shim_rejected(&link, &work, &args, None, None, "hyprsunset");
        assert!(
            stderr.contains("unsupported"),
            "hyprsunset stderr={stderr:?}"
        );
    }

    // Socket-forwarded commands validate runtime dir/signature and never fall
    // back to /tmp or a host Hyprland socket.
    let stderr = assert_shim_rejected(&link, &work, &["-j", "monitors"], None, None, "missing env");
    assert!(stderr.contains("missing_xdg_runtime_dir"));
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["-j", "monitors"],
        Some(&xdg),
        None,
        "missing signature",
    );
    assert!(stderr.contains("missing_hyprland_signature"));
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["-j", "monitors"],
        Some(Path::new("relative/xdg")),
        Some(&signature),
        "relative runtime dir",
    );
    assert!(stderr.contains("invalid_xdg_runtime_dir"));
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["-j", "monitors"],
        Some(&xdg),
        Some("../bad"),
        "invalid signature",
    );
    assert!(stderr.contains("invalid_hyprland_signature"));
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["dispatch", "hl.dsp.focus({ workspace = \"2\" })"],
        Some(&xdg),
        Some("no-such-adapter"),
        "missing socket",
    );
    assert!(stderr.contains("socket_unavailable"));

    let moved = sess.ctl("synthetic-pointer-move 42 84");
    assert!(moved.starts_with("ok"), "pointer move failed: {moved}");
    // Forwarded closed queries match the adapter socket bytes exactly.
    for (args, request) in [
        (["-j", "status"], "j/status"),
        (["-j", "monitors"], "j/monitors"),
        (["monitors", "-j"], "j/monitors"),
        (["-j", "clients"], "j/clients"),
        (["workspaces", "-j"], "j/workspaces"),
        (["-j", "activewindow"], "j/activewindow"),
        (["activewindow", "-j"], "j/activewindow"),
        (["-j", "activeworkspace"], "j/activeworkspace"),
        (["activeworkspace", "-j"], "j/activeworkspace"),
        (["-j", "layers"], "j/layers"),
        (["-j", "instances"], "j/instances"),
        (["-j", "cursorpos"], "j/cursorpos"),
        (["cursorpos", "-j"], "j/cursorpos"),
    ] {
        let (ok, stdout, stderr) = run_shim(&link, &work, &args, Some(&xdg), Some(&signature));
        assert!(ok, "forwarded {args:?} failed: {stderr}");
        assert!(stderr.is_empty());
        assert!(stdout.ends_with('\n'));
        assert_eq!(
            stdout.trim_end(),
            adapter.request(request, false),
            "forwarded {request} must match socket response"
        );
    }
    for (args, request) in [
        (&["status"][..], "status"),
        (&["monitors"][..], "monitors"),
        (&["monitors", "all"][..], "monitors all"),
        (&["-j", "monitors", "all"][..], "j/monitors all"),
        (&["activewindow"][..], "activewindow"),
        (&["devices"][..], "devices"),
    ] {
        let (ok, stdout, stderr) = run_shim(&link, &work, args, Some(&xdg), Some(&signature));
        assert!(ok, "forwarded {args:?} failed: {stderr}");
        assert!(stderr.is_empty());
        assert_eq!(
            stdout.trim_end(),
            adapter.request(request, false).trim_end(),
            "forwarded plain {request} must match socket response"
        );
    }
    let (ok, stdout, stderr) = run_shim(&link, &work, &["cursorpos"], Some(&xdg), Some(&signature));
    assert!(ok, "forwarded plain cursorpos failed: {stderr}");
    assert!(stderr.is_empty());
    assert_eq!(stdout, "42, 84\n");
    let (ok, stdout, stderr) = run_shim(&link, &work, &["status"], Some(&xdg), Some(&signature));
    assert!(ok, "plain status failed: {stderr}");
    assert!(stderr.is_empty());
    assert_eq!(stdout, "configProvider: lua\nbackend: error\n");
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "status"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "json status failed: {stderr}");
    assert!(stderr.is_empty());
    assert_eq!(
        stdout,
        "{\"configProvider\":\"lua\",\"backend\":\"error\"}\n"
    );

    // Dispatch forwards to the existing closed mapping and lock/authority path.
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["dispatch", "hl.dsp.focus({ workspace = \"2\" })"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "shim dispatch failed: {stderr}");
    assert!(stderr.is_empty());
    assert_eq!(stdout, "ok\n");
    wait_workspace(&sess, "2", "shim workspace 2 dispatch");
    let baseline = sess.ctl("omarchy-state");
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &[
            "dispatch",
            "hl.dsp.exec_cmd(\"command\", { opacity = \"1 1\" })",
        ],
        Some(&xdg),
        Some(&signature),
        "shim rejected dispatch",
    );
    assert!(stderr.contains("dispatch rejected"), "stderr={stderr:?}");
    assert!(!Path::new("/tmp/pikes-hypr-pwned").exists());
    assert_eq!(sess.ctl("omarchy-state"), baseline);
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["dispatch", "o.workspaces.focus(1, \"HEADLESS-1\")"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "shim workspace 1 dispatch failed: {stderr}");
    assert_eq!(stdout, "ok\n");
    wait_workspace(&sess, "1", "shim workspace 1 dispatch");

    // Unsupported/malformed/control/oversized invocations fail closed.
    let oversized = "a".repeat(3000);
    for (args, what) in [
        (vec!["activeworkspace"], "plain activeworkspace"),
        (vec!["-j", "activewindow", "extra"], "activewindow extra"),
        (vec!["cursorpos", "extra"], "cursorpos extra"),
        (vec!["-j", "cursorpos", "-j"], "duplicate json cursorpos"),
        (vec!["-j", "plugin"], "plugin missing list"),
        (vec!["plugin", "list"], "plain plugin list"),
        (
            vec!["--instance", "other", "-j", "layers"],
            "instance mismatch",
        ),
        (
            vec!["--instance", "../bad", "-j", "layers"],
            "invalid instance",
        ),
        (vec!["--instance"], "missing instance"),
        (vec!["-j", "getoption", "general:gaps_in"], "unknown option"),
        (
            vec!["-j", "--batch", "getoption decoration:rounding ; binds"],
            "batch binds",
        ),
        (
            vec!["-j", "--batch", "j/getoption input:kb_layout ; devices"],
            "batch j/getoption",
        ),
        (
            vec!["-j", "switchxkblayout", "--", "pikes-seat0", "1"],
            "switchxkblayout",
        ),
        (
            vec!["-j", "getoption", "decoration:rounding", "extra"],
            "extra arg",
        ),
        (vec!["-j", "monitors\n"], "control char"),
        (vec!["-j", "getoption", oversized.as_str()], "oversized arg"),
        (vec!["dispatch"], "missing dispatch expression"),
        (
            vec!["-j", "dispatch", "hl.dsp.focus({ workspace = \"1\" })"],
            "json dispatch",
        ),
    ] {
        assert_shim_rejected(&link, &work, &args, Some(&xdg), Some(&signature), what);
    }

    // An unavailable authority yields a bounded nonzero dispatch error while
    // the adapter still serves cached reads.
    sess.quit();
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["dispatch", "hl.dsp.focus({ workspace = \"2\" })"],
        Some(&xdg),
        Some(&signature),
        "authority unavailable",
    );
    assert!(
        stderr.contains("authority unavailable"),
        "authority-unavailable stderr={stderr:?}"
    );
    // Lock-sensitive monitor state must never be answered from a stale cache.
    assert_eq!(
        adapter.request("j/monitors", false),
        "err monitors unavailable"
    );
    assert_eq!(
        adapter.request("monitors", false),
        "err monitors unavailable"
    );
    assert_eq!(adapter.request("devices", false), "err devices unavailable");
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["-j", "monitors"],
        Some(&xdg),
        Some(&signature),
        "monitors unavailable",
    );
    assert!(stderr.contains("monitors unavailable"), "stderr={stderr:?}");
    assert_eq!(
        adapter.request("j/getoption input:kb_layout", false),
        "err option unavailable"
    );
    assert_eq!(
        adapter.request("j/devices", false),
        "err devices unavailable"
    );
    let (ok, stdout, stderr) = run_shim(&link, &work, &["cursorpos"], Some(&xdg), Some(&signature));
    assert!(ok, "cached cursorpos after authority quit failed: {stderr}");
    assert_eq!(stdout, "42, 84\n");
    adapter.kill();
}

#[test]
fn hyprctl_eval_cursor_move_and_switchxkblayout_are_bounded_and_truthful() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = sess.runtime_dir.clone();
    let signature = format!("hypr-warp-{}", std::process::id());
    let mut adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);

    let mut first = WmFixtureClient::connect(&sess.socket_path, true).expect("connect first");
    first.set_title("alpha-warp");
    first.set_app_id("pikes.alpha");
    first
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit first");
    let mut second = WmFixtureClient::connect(&sess.socket_path, true).expect("connect second");
    second.set_title("beta-warp");
    second.set_app_id("pikes.beta");
    second
        .commit_solid(COL_B, 320, 240, T)
        .expect("commit second");
    let (map, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 2 && windows.iter().all(|window| window.visible),
        "two mapped windows",
    );
    assert!(focused_id(&map, &wins).is_some());
    let layout = parse_wm_layout(&sess.status()).expect("two window layout");
    assert_eq!(layout.len(), 2);
    assert!(layout
        .iter()
        .all(|entry| entry.visible && entry.tile_w == 160 && entry.tile_h == 240));
    let first_key = layout[0].key();
    let second_key = layout[1].key();
    let second_local = ((layout[1].tile_w / 2) as f64, (layout[1].tile_h / 2) as f64);
    let first_local = ((layout[0].tile_w / 2) as f64, (layout[0].tile_h / 2) as f64);
    let (second_x, second_y) = (
        layout[1].x + layout[1].tile_w as i32 / 2,
        layout[1].y + layout[1].tile_h as i32 / 2,
    );
    let (first_x, first_y) = (
        layout[0].x + layout[0].tile_w as i32 / 2,
        layout[0].y + layout[0].tile_h as i32 / 2,
    );

    // The pinned omarchy-capture-region eval template warps through the real
    // shim -> adapter dispatch -> authority pointer-move path.
    let template = format!("hl.dispatch(hl.dsp.cursor.move({{ x = {second_x}, y = {second_y} }}))");
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["eval", template.as_str()],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stdout.is_empty() && stderr.is_empty(),
        "eval cursor move failed: stdout={stdout:?} stderr={stderr:?}"
    );
    let sx = second_x.to_string();
    let sy = second_y.to_string();
    wait_authority(
        &sess,
        |map, _| {
            map.get("pointer_x") == Some(&sx)
                && map.get("pointer_y") == Some(&sy)
                && map.get("focus_key") == Some(&second_key)
        },
        "warp into second window",
    );
    sess.wait_status(
        |status| {
            status["pointer_focus"] == second_key
                && status["keyboard_focus"] == second_key
                && status["wm_focus"] == second_key
        },
        T,
        "warp hover focus second",
    );
    second
        .wait_pointer_enter_count(1, T)
        .expect("second pointer enter");
    let enter = second.pointer_enters().last().cloned().expect("enter");
    assert_eq!(enter.surface_id, second.surface_id());
    assert_eq!((enter.x, enter.y), second_local);

    assert_eq!(
        adapter.dispatch(&format!("hl.dsp.cursor.move({{x={first_x},y={first_y}}})")),
        "ok"
    );
    let fx = first_x.to_string();
    let fy = first_y.to_string();
    wait_authority(
        &sess,
        |map, _| {
            map.get("pointer_x") == Some(&fx)
                && map.get("pointer_y") == Some(&fy)
                && map.get("focus_key") == Some(&first_key)
        },
        "warp back into first window",
    );
    sess.wait_status(
        |status| {
            status["pointer_focus"] == first_key
                && status["keyboard_focus"] == first_key
                && status["wm_focus"] == first_key
        },
        T,
        "warp hover focus first",
    );
    first
        .wait_pointer_enter_count(1, T)
        .expect("first pointer enter");
    let enter = first.pointer_enters().last().cloned().expect("enter");
    assert_eq!(enter.surface_id, first.surface_id());
    assert_eq!((enter.x, enter.y), first_local);

    let baseline_state = sess.ctl("omarchy-state");
    for bad in [
        "hl.dispatch(hl.dsp.cursor.move({ x = -1, y = 10 }))".to_string(),
        "hl.dispatch(hl.dsp.cursor.move({ x = 320, y = 10 }))".to_string(),
        "hl.dispatch(hl.dsp.cursor.move({ x = 10, y = 240 }))".to_string(),
        "hl.dispatch(hl.dsp.cursor.move({ x = 1.5, y = 10 }))".to_string(),
        "hl.dispatch(hl.dsp.cursor.move({ x = 10, y = 10 })) extra".to_string(),
        "hl.dispatch(hl.dsp.cursor.move({ x = 10, y = 10 }))\nhl.config({})".to_string(),
        "hl.dsp.cursor.move({ x = 10, y = 10 })".to_string(),
    ] {
        let stderr = assert_shim_rejected(
            &link,
            &work,
            &["eval", bad.as_str()],
            Some(&xdg),
            Some(&signature),
            "invalid cursor eval",
        );
        assert!(stderr.len() <= 300);
    }
    for expression in [
        "hl.dsp.cursor.move({ x = -1, y = 10 })",
        "hl.dsp.cursor.move({ x = 320, y = 10 })",
        "hl.dsp.cursor.move({ x = 10, y = 10, extra = 1 })",
        "hl.dispatch(hl.dsp.cursor.move({ x = 10, y = 10 }))",
    ] {
        let response = adapter.dispatch(expression);
        assert!(
            response != "ok",
            "dispatch {expression:?} must be rejected, got {response:?}"
        );
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);

    // Truthful single-layout switchxkblayout identity and honest refusals.
    let baseline_status = sess.status();
    for args in [
        vec!["switchxkblayout", "all", "0"],
        vec!["switchxkblayout", "--", "pikes-seat0", "0"],
        vec!["switchxkblayout", "pikes-seat0", "0"],
    ] {
        let (ok, stdout, stderr) = run_shim(&link, &work, &args, Some(&xdg), Some(&signature));
        assert!(ok, "switchxkblayout {args:?} failed: {stderr}");
        assert!(stderr.is_empty());
        assert_eq!(stdout, "ok\n");
    }
    for args in [
        vec!["switchxkblayout", "all", "1"],
        vec!["switchxkblayout", "--", "pikes-seat0", "1"],
        vec!["switchxkblayout", "--", "unknown-device", "0"],
        vec!["switchxkblayout", "all", "01"],
        vec!["switchxkblayout", "all", "100"],
        vec!["switchxkblayout", "all", "0", "extra"],
        vec!["-j", "switchxkblayout", "all", "0"],
    ] {
        let stderr = assert_shim_rejected(
            &link,
            &work,
            &args,
            Some(&xdg),
            Some(&signature),
            "invalid switchxkblayout",
        );
        assert!(stderr.len() <= 300);
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);
    let status = sess.status();
    for key in [
        "workspace",
        "wm_focus",
        "keyboard_focus",
        "pointer_focus",
        "authority_state_generation",
        "lock_phase",
        "wm_layout",
    ] {
        assert_eq!(status[key], baseline_status[key], "status {key} changed");
    }

    sess.quit();
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["switchxkblayout", "all", "0"],
        Some(&xdg),
        Some(&signature),
        "switchxkblayout authority unavailable",
    );
    assert!(
        stderr.contains("authority unavailable"),
        "stderr={stderr:?}"
    );
    adapter.kill();
}

#[test]
fn hypr_ipc_answers_reads_and_rejects_dispatch_while_locked() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-lock-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let shim_link = create_hyprctl_symlink(&xdg);
    let shim_work = create_shim_workdir(&xdg);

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

    // Reads still answer while locked and monitor lock state is authoritative
    // (queried live rather than from the adapter's cached snapshot).
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    let monitors = adapter.request("j/monitors", false);
    assert!(monitors.contains("\"name\":\"HEADLESS-1\""));
    assert!(
        monitors.contains("\"locked\":true,\"lockPhase\":\"locked\""),
        "locked monitor state: {monitors}"
    );
    assert!(monitors.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    let workspaces = adapter.request("j/workspaces", false);
    assert!(workspaces.starts_with('[') && workspaces.ends_with(']'));
    assert!(workspaces.contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\""));
    let clients = adapter.request("j/clients", false);
    assert!(clients.starts_with('[') && clients.ends_with(']'));
    assert!(clients.len() <= 64 * 1024);
    let active = adapter.request("j/activewindow", false);
    assert!(active.starts_with('{') && active.ends_with('}'));
    assert!(adapter
        .request("j/activeworkspace", false)
        .contains("\"id\":1"));
    assert_eq!(adapter.request("cursorpos", false), "-1, -1");
    assert_eq!(adapter.request("j/cursorpos", false), "{\"x\":-1,\"y\":-1}");

    let baseline = sess.ctl("omarchy-state");
    for expression in [
        "o.workspaces.focus(2, \"HEADLESS-1\")".to_string(),
        "hl.dsp.focus({ workspace = \"2\" })".to_string(),
        format!("hl.dsp.window.move({{ workspace = \"2\", window = \"address:{addr}\" }})"),
        format!("hl.dsp.window.move({{ workspace = \"special:scratchpad\", window = \"address:{addr}\" }})"),
        format!("hl.dsp.window.move({{ workspace = \"special:minimized\", follow = false, window = \"address:{addr}\" }})"),
        format!("hl.dsp.window.tag({{ tag = \"+omarchy-minimized-from-1\", window = \"address:{addr}\" }})"),
        "hl.dsp.workspace.toggle_special(\"scratchpad\")".to_string(),
        format!("hl.dsp.window.close({{ window = \"address:{addr}\" }})"),
        format!("hl.dsp.window.float({{ action = \"toggle\", window = \"address:{addr}\" }})"),
        format!(
            "hl.dsp.window.fullscreen({{ mode = \"fullscreen\", window = \"address:{addr}\" }})"
        ),
        "hl.dsp.window.float({ action = \"off\" })".to_string(),
        "hl.dsp.window.fullscreen_state({ internal = 0, client = 2 })".to_string(),
        "hl.dsp.window.resize({ x = -10, y = 0, relative = true })".to_string(),
        "fullscreenstate 0 2".to_string(),
        "hl.dsp.focus({ monitor = \"HEADLESS-1\" })".to_string(),
        "hl.dsp.window.drag()".to_string(),
        "hl.dsp.window.resize()".to_string(),
        "hl.dsp.exec_cmd(\"touch /tmp/pikes-locked-exec-cmd\")".to_string(),
        "exec touch /tmp/pikes-locked-exec-cmd".to_string(),
        "hl.dsp.exit()".to_string(),
    ] {
        let response = adapter.dispatch(&expression);
        assert_eq!(
            response, "err locked",
            "locked dispatch {expression:?} must fail closed"
        );
    }
    assert!(
        !Path::new("/tmp/pikes-locked-exec-cmd").exists(),
        "locked exec dispatch must not spawn a command"
    );
    let (ok, stdout, stderr) = run_shim(
        &shim_link,
        &shim_work,
        &["-j", "monitors"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "locked shim monitors failed: {stderr}");
    assert!(stderr.is_empty());
    assert_eq!(stdout.trim_end(), adapter.request("j/monitors", false));
    let (ok, stdout, stderr) = run_shim(
        &shim_link,
        &shim_work,
        &["dispatch", "hl.dsp.focus({ workspace = \"2\" })"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(!ok, "locked shim dispatch must fail closed");
    assert!(stdout.is_empty());
    assert!(stderr.contains("err locked"), "locked stderr={stderr:?}");
    assert!(stderr.len() <= 300);
    assert_eq!(adapter.dispatch("o.universal_paste"), "err locked");
    let stderr = assert_shim_rejected(
        &shim_link,
        &shim_work,
        &["eval", eval_focus_template("2").as_str()],
        Some(&xdg),
        Some(&signature),
        "locked eval focus template",
    );
    assert!(
        stderr.contains("err locked"),
        "locked eval stderr={stderr:?}"
    );
    let (ok, stdout, stderr) = run_shim(
        &shim_link,
        &shim_work,
        &["dispatch", "o.universal_paste"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(!ok, "locked universal_paste shim must fail closed");
    assert!(stdout.is_empty());
    assert!(stderr.contains("err locked"), "locked stderr={stderr:?}");
    assert!(stderr.len() <= 300);
    assert_eq!(sess.ctl("omarchy-state"), baseline);
    assert_eq!(sess.status()["workspace"], "1");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |status| {
            status
                .get("lock_phase")
                .is_some_and(|value| value == "unlocked")
        },
        T,
        "session unlocked",
    );
    let monitors = wait_request_contains(
        &adapter,
        "j/monitors",
        "\"locked\":false,\"lockPhase\":\"unlocked\"",
        "unlocked monitor state",
    );
    assert!(monitors.contains("\"name\":\"HEADLESS-1\""));
}

#[test]
fn hypr_ipc_universal_paste_maps_closed_symbol_to_installed_action() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-paste-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let shim_link = create_hyprctl_symlink(&xdg);
    let shim_work = create_shim_workdir(&xdg);
    assert_eq!(
        adapter.dispatch("o.universal_paste"),
        "err adapter disconnected"
    );
    for bad in [
        "o.universal_paste()",
        "o.universal_paste extra",
        "o.universal_paste2",
    ] {
        assert_eq!(
            adapter.dispatch(bad),
            "unsupported request",
            "bad universal paste form {bad:?}"
        );
    }
    let mut script = ScriptActionAdapter::connect(&sess);
    script.install_action(1, "c1-u");
    assert_eq!(adapter.dispatch("o.universal_paste"), "ok");
    assert_eq!(script.recv(), "dispatch c1-u\n");
    let (ok, stdout, stderr) = run_shim(
        &shim_link,
        &shim_work,
        &["dispatch", "o.universal_paste"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok && stderr.is_empty(), "shim dispatch failed: {stderr:?}");
    assert_eq!(stdout, "ok\n");
    assert_eq!(script.recv(), "dispatch c1-u\n");
    script.send_line("install 2 0\nend 2");
    let reply = script.recv();
    assert!(
        reply.starts_with("ok install token=2 gen=2 records=0 native=0 aliases=0 defaults=0"),
        "clear action install: {reply:?}"
    );
    assert_eq!(
        adapter.dispatch("o.universal_paste"),
        "err adapter action unavailable"
    );
    let stderr = assert_shim_rejected(
        &shim_link,
        &shim_work,
        &["dispatch", "o.universal_paste"],
        Some(&xdg),
        Some(&signature),
        "unavailable action shim",
    );
    assert!(
        stderr.contains("err adapter action unavailable"),
        "stderr={stderr:?}"
    );
    script.install_action(3, "c3-u");
    assert_eq!(adapter.dispatch("o.universal_paste"), "ok");
    assert_eq!(script.recv(), "dispatch c3-u\n");
    drop(script);
    sess.wait_status(
        |s| s.get("adapter_connected") == Some(&"0".to_string()),
        T,
        "script adapter disconnect clears action",
    );
    assert_eq!(
        adapter.dispatch("o.universal_paste"),
        "err adapter disconnected"
    );
    assert_eq!(sess.status()["adapter_action_installed"], "0");
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(adapter.dispatch("o.universal_paste"), "err locked");
    lock.unlock_and_destroy().expect("unlock");
    assert_eq!(sess.status()["workspace"], "1");
}

fn state_window_pin(state: &str, key: &str) -> Option<bool> {
    state.lines().find_map(|line| {
        let rest = line.strip_prefix("window_pin=")?;
        let (entry, flag) = rest.split_once(',')?;
        (entry == key).then_some(flag == "1")
    })
}

fn state_window_meta(state: &str, key: &str) -> Vec<String> {
    let prefix = format!("window_meta={key},");
    state
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .map(|rest| rest.split(',').map(str::to_string).collect())
        .unwrap_or_default()
}

#[test]
fn hypr_ipc_window_pop_pin_geometry_zorder_and_batch() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d199-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let shim_link = create_hyprctl_symlink(&xdg);
    let shim_work = create_shim_workdir(&xdg);

    let mut alpha = WmFixtureClient::connect(&sess.socket_path, true).expect("connect alpha");
    alpha.set_title("alpha-title");
    alpha.set_app_id("pikes.alpha");
    alpha
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "alpha mapped",
    );
    let key = wins[0].key.clone();
    let id = wins[0].id;
    let addr = format!("0x{id:x}");
    wait_request_contains(
        &adapter,
        "j/clients",
        &format!("\"address\":\"{addr}\""),
        "adapter sees alpha before window-pop",
    );

    // Pin on a tiled window is rejected with no state mutation.
    let baseline = sess.ctl("omarchy-state");
    let baseline_layout = sess.status()["wm_layout"].clone();
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.pin({{ window = \"address:{addr}\" }})"
        )),
        "err window not floating"
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.alter_zorder({{ window = \"address:{addr}\", mode = \"top\" }})"
        )),
        "err window not floating"
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.resize({{ window = \"address:{addr}\", x = 200, y = 120 }})"
        )),
        "err window not floating"
    );
    assert_eq!(sess.ctl("omarchy-state"), baseline);
    assert_eq!(sess.status()["wm_layout"], baseline_layout);

    // Real shim --batch contract: the stock script's unpinned six-command
    // sequence succeeds with one ok line per command and no -j flag.
    let batch = format!(
        "dispatch hl.dsp.window.float({{ window = \"address:{addr}\", action = \"toggle\" }}) ; \
         dispatch hl.dsp.window.resize({{ window = \"address:{addr}\", x = 1300, y = 900 }}) ; \
         dispatch hl.dsp.window.center({{ window = \"address:{addr}\" }}) ; \
         dispatch hl.dsp.window.pin({{ window = \"address:{addr}\" }}) ; \
         dispatch hl.dsp.window.alter_zorder({{ window = \"address:{addr}\", mode = \"top\" }}) ; \
         dispatch hl.dsp.window.tag({{ window = \"address:{addr}\", tag = \"+pop\" }})"
    );
    let (ok, stdout, stderr) = run_shim(
        &shim_link,
        &shim_work,
        &["--batch", &batch],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "window-pop batch failed: stderr={stderr:?}");
    assert!(stderr.is_empty(), "window-pop batch stderr={stderr:?}");
    assert_eq!(stdout, "ok\nok\nok\nok\nok\nok\n");
    let layout = wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key
                && entry.visible
                && entry.x == 0
                && entry.y == 0
                && entry.tile_w == 320
                && entry.tile_h == 240
        })
    });
    let entry = layout
        .iter()
        .find(|entry| entry.key() == key)
        .expect("alpha layout");
    assert_eq!(
        (entry.x, entry.y, entry.tile_w, entry.tile_h),
        (0, 0, 320, 240)
    );
    wait_until(
        || {
            state_window_pin(&sess.ctl("omarchy-state"), &key) == Some(true)
                && state_tags(&sess.ctl("omarchy-state"))
                    .get(&key)
                    .is_some_and(|tags| tags == &vec!["pop".to_string()])
        },
        T,
        "authority pinned and tagged",
    )
    .expect("authority pinned and tagged");
    let clients = wait_request_contains(
        &adapter,
        "j/clients",
        &format!("\"address\":\"{addr}\""),
        "clients alpha",
    );
    assert!(clients.contains("\"floating\":true"));
    assert!(clients.contains("\"pinned\":true"));
    assert!(clients.contains("\"tags\":[\"pop\"]"));
    let active = wait_request_contains(
        &adapter,
        "j/activewindow",
        "\"pinned\":true",
        "activewindow pinned true",
    );
    assert!(active.contains(&format!("\"address\":\"{addr}\"")));

    // Explicit absolute geometry + center + move clamp through the adapter.
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.resize({{ window = \"address:{addr}\", x = 200, y = 120 }})"
        )),
        "ok"
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ window = \"address:{addr}\", x = 300, y = 300 }})"
        )),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key
                && entry.visible
                && entry.x == 120
                && entry.y == 120
                && entry.tile_w == 200
                && entry.tile_h == 120
        })
    });
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.center({{ window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key
                && entry.visible
                && entry.x == 60
                && entry.y == 60
                && entry.tile_w == 200
                && entry.tile_h == 120
        })
    });
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ window = \"address:{addr}\", x = 40, y = 50 }})"
        )),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key
                && entry.visible
                && entry.x == 40
                && entry.y == 50
                && entry.tile_w == 200
                && entry.tile_h == 120
        })
    });
    // Pinned relative=false absolute resize and relative=true floating move.
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.resize({{ window = \"address:{addr}\", x = 180, y = 100, relative = false }})"
        )),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key
                && entry.visible
                && entry.x == 40
                && entry.y == 50
                && entry.tile_w == 180
                && entry.tile_h == 100
        })
    });
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ window = \"address:{addr}\", x = 10, y = 15, relative = true }})"
        )),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key
                && entry.visible
                && entry.x == 50
                && entry.y == 65
                && entry.tile_w == 180
                && entry.tile_h == 100
        })
    });

    // Pinned window remains visible and above after switching workspace.
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"2\" })"),
        "ok"
    );
    wait_workspace(&sess, "2", "workspace 2 for pinned visibility");
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|layout| {
                layout.iter().any(|entry| {
                    entry.key() == key
                        && entry.workspace == 1
                        && entry.visible
                        && entry.x == 50
                        && entry.y == 65
                })
            }) && sess.status().get("wm_visible").is_some_and(|v| v == "1")
        },
        T,
        "pinned window visible on workspace 2",
    )
    .expect("pinned window visible on workspace 2");
    let (_, wins) = wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "2")
                && windows
                    .iter()
                    .any(|window| window.id == id && window.visible)
        },
        "authority pinned visible on workspace 2",
    );
    assert!(wins.iter().any(|window| window.id == id));
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"1\" })"),
        "ok"
    );
    wait_workspace(&sess, "1", "workspace 1 restored");

    // Lock rejects pin/geometry/zorder/batch with no mutation.
    let lock_state = sess.ctl("omarchy-state");
    let lock_meta = state_window_meta(&lock_state, &key);
    let lock_tags = state_tags(&lock_state).get(&key).cloned();
    let lock_pin = state_window_pin(&lock_state, &key);
    let window_geom = |status: &BTreeMap<String, String>| -> Option<(i32, i32, u32, u32)> {
        parse_wm_layout(status).ok().and_then(|layout| {
            layout
                .iter()
                .find(|entry| entry.key() == key)
                .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h))
        })
    };
    assert_eq!(window_geom(&sess.status()), Some((50, 65, 180, 100)));
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "locked for window-pop",
    );
    let locked_batch = format!(
        "dispatch hl.dsp.window.pin({{ window = \"address:{addr}\" }}) ; \
         dispatch hl.dsp.window.resize({{ window = \"address:{addr}\", x = 100, y = 80 }}) ; \
         dispatch hl.dsp.window.move({{ window = \"address:{addr}\", x = 10, y = 10 }}) ; \
         dispatch hl.dsp.window.center({{ window = \"address:{addr}\" }}) ; \
         dispatch hl.dsp.window.alter_zorder({{ window = \"address:{addr}\", mode = \"bottom\" }}) ; \
         dispatch hl.dsp.window.tag({{ window = \"address:{addr}\", tag = \"+locked\" }})"
    );
    let (ok, stdout, stderr) = run_shim(
        &shim_link,
        &shim_work,
        &["--batch", &locked_batch],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "locked batch shim exits zero with per-command errors");
    assert!(stderr.is_empty(), "locked batch stderr={stderr:?}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines.len(),
        6,
        "one line per locked batch command: {stdout:?}"
    );
    assert!(lines.iter().all(|line| *line == "err locked"));
    let locked_state = sess.ctl("omarchy-state");
    assert_eq!(state_window_meta(&locked_state, &key), lock_meta);
    assert_eq!(state_tags(&locked_state).get(&key).cloned(), lock_tags);
    assert_eq!(state_window_pin(&locked_state, &key), lock_pin);
    assert_eq!(window_geom(&sess.status()), Some((50, 65, 180, 100)));
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.pin({{ window = \"address:{addr}\" }})"
        )),
        "err locked"
    );
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after window-pop lock",
    );
    wait_until(
        || sess.status().get("keyboard_focus") == Some(&key),
        T,
        "focus restored after window-pop unlock",
    )
    .expect("focus restored after window-pop unlock");
    let unlocked_state = sess.ctl("omarchy-state");
    assert_eq!(state_window_meta(&unlocked_state, &key), lock_meta);
    assert_eq!(state_tags(&unlocked_state).get(&key).cloned(), lock_tags);
    assert_eq!(state_window_pin(&unlocked_state, &key), lock_pin);
    assert_eq!(window_geom(&sess.status()), Some((50, 65, 180, 100)));
    thread::sleep(Duration::from_millis(80));

    // Unpinned script path: float toggle off, tag -pop, pin off.
    let unpin_batch = format!(
        "dispatch hl.dsp.window.pin({{ window = \"address:{addr}\" }}) ; \
         dispatch hl.dsp.window.float({{ window = \"address:{addr}\", action = \"toggle\" }}) ; \
         dispatch hl.dsp.window.tag({{ window = \"address:{addr}\", tag = \"-pop\" }})"
    );
    let (ok, stdout, stderr) = run_shim(
        &shim_link,
        &shim_work,
        &["--batch", &unpin_batch],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok && stderr.is_empty(), "unpop batch: {stderr:?}");
    assert_eq!(stdout, "ok\nok\nok\n");
    wait_until(
        || {
            state_window_pin(&sess.ctl("omarchy-state"), &key) == Some(false)
                && !state_tags(&sess.ctl("omarchy-state")).contains_key(&key)
        },
        T,
        "unpinned and untagged",
    )
    .expect("unpinned and untagged");
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key
                && entry.visible
                && entry.x == 0
                && entry.y == 0
                && entry.tile_w == 320
                && entry.tile_h == 240
        })
    });
    let unpinned_clients = wait_request_contains(
        &adapter,
        "j/clients",
        &format!("\"address\":\"{addr}\""),
        "clients alpha unpinned",
    );
    assert!(unpinned_clients.contains("\"floating\":false"));
    assert!(unpinned_clients.contains("\"pinned\":false"));

    // Malformed/oversized/too-many batch chunks reject safely with no stdout.
    let after_unpin_state = sess.ctl("omarchy-state");
    let after_unpin_layout = sess.status()["wm_layout"].clone();
    let mut many = Vec::new();
    // `MAX_BATCH_DISPATCH` (src/compat_adapter/hyprctl.rs) + 1 chunks.
    for _ in 0..=32 {
        many.push(format!(
            "dispatch hl.dsp.window.pin({{ window = \"address:{addr}\" }})"
        ));
    }
    let many = many.join(" ; ");
    assert_shim_rejected(
        &shim_link,
        &shim_work,
        &["--batch", many.as_str()],
        Some(&xdg),
        Some(&signature),
        "too many batch chunks",
    );
    assert_shim_rejected(
        &shim_link,
        &shim_work,
        &["--batch", "getoption decoration:rounding"],
        Some(&xdg),
        Some(&signature),
        "non-dispatch batch without json",
    );
    assert_shim_rejected(
        &shim_link,
        &shim_work,
        &[
            "-j",
            "--batch",
            "dispatch hl.dsp.window.pin({ window = \"address:0x1\" })",
        ],
        Some(&xdg),
        Some(&signature),
        "json dispatch batch rejected",
    );
    let after_reject = sess.ctl("omarchy-state");
    assert_eq!(after_reject, after_unpin_state);
    assert_eq!(sess.status()["wm_layout"], after_unpin_layout);
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.resize({{ window = \"address:{addr}\", x = 16385, y = 10 }})"
        )),
        "unsupported request"
    );
    assert_eq!(sess.ctl("omarchy-state"), after_reject);
}

#[test]
fn hyprctl_getprop_and_set_prop_opaque_follow_authority_state() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d201-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let shim_link = create_hyprctl_symlink(&xdg);
    let shim_work = create_shim_workdir(&xdg);

    // Fake Lua adapter installs one rule-capability window and answers the
    // pre-map policy with bounded opacity 0.985/0.96.
    let mut policy_adapter = ScriptActionAdapter::connect(&sess);
    policy_adapter.send_line("install 1 0\ncfg window.rules 1\nend 1");
    let reply = policy_adapter.recv();
    assert!(
        reply.starts_with("ok install token=1"),
        "install: {reply:?}"
    );
    sess.wait_status(
        |s| s.get("adapter_rules") == Some(&"1".to_string()),
        T,
        "rules active",
    );
    let mut alpha = WmFixtureClient::connect(&sess.socket_path, true).expect("connect alpha");
    alpha.set_title("alpha-title");
    alpha.set_app_id("pikes.alpha");
    let (seq, released) = alpha.begin_solid(COL_A, 320, 240).unwrap();
    let request = policy_adapter.recv();
    let fields: Vec<&str> = request.split_whitespace().collect();
    assert_eq!(fields.first().copied(), Some("policy?"), "{request:?}");
    let (token, generation) = (fields[1], fields[2]);
    policy_adapter.send_line(&format!(
        "policy {token} {generation} - 0 0 - - 0 - 0 0 985 960"
    ));
    alpha.wait_callback(seq, T).expect("alpha callback");
    alpha.wait_released(released + 1, T).expect("alpha release");
    let (_, wins) = wait_authority(
        &sess,
        |map, windows| {
            windows.len() == 1
                && windows[0].visible
                && map
                    .get("focus_key")
                    .is_some_and(|key| key == &windows[0].key)
        },
        "alpha policy mapped",
    );
    let key = wins[0].key.clone();
    let id = wins[0].id;
    let addr = format!("address:0x{id:x}");
    wait_request_contains(
        &adapter,
        "j/clients",
        &format!("\"address\":\"0x{id:x}\""),
        "adapter snapshot sees alpha",
    );
    let state = sess.ctl("omarchy-state");
    assert!(
        state.contains(&format!("window_opacity={key},985,960,0")),
        "state missing opacity: {state}"
    );
    let getprop = |prop: &str| {
        let (ok, stdout, stderr) = run_shim(
            &shim_link,
            &shim_work,
            &["getprop", &addr, prop],
            Some(&xdg),
            Some(&signature),
        );
        assert!(ok, "getprop {prop} failed: {stderr:?}");
        assert!(stderr.is_empty());
        stdout
    };
    assert_eq!(getprop("opacity"), "0.985\n");
    assert_eq!(getprop("opacity_inactive"), "0.96\n");

    let dispatch_opaque = |value: &str| {
        let expr = format!(
            "hl.dsp.window.set_prop({{ window = \"{addr}\", prop = \"opaque\", value = \"{value}\" }})"
        );
        let (ok, stdout, stderr) = run_shim(
            &shim_link,
            &shim_work,
            &["dispatch", &expr],
            Some(&xdg),
            Some(&signature),
        );
        assert!(ok, "dispatch opaque {value} failed: {stderr:?}");
        assert_eq!(stdout, "ok\n");
    };
    dispatch_opaque("toggle");
    wait_until(
        || {
            sess.ctl("omarchy-state")
                .contains(&format!("window_opacity={key},1000,1000,1"))
        },
        T,
        "opaque toggle on",
    )
    .expect("opaque on");
    assert_eq!(getprop("opacity"), "1\n");
    assert_eq!(getprop("opacity_inactive"), "1\n");
    dispatch_opaque("toggle");
    wait_until(
        || {
            sess.ctl("omarchy-state")
                .contains(&format!("window_opacity={key},985,960,0"))
        },
        T,
        "opaque toggle off",
    )
    .expect("opaque off");
    assert_eq!(getprop("opacity"), "0.985\n");
    assert_eq!(getprop("opacity_inactive"), "0.96\n");

    // Lock refuses opaque mutation with no state change; getprop still reports
    // the authoritative values.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.set_prop({{ window = \"{addr}\", prop = \"opaque\", value = \"toggle\" }})"
        )),
        "err locked"
    );
    assert!(sess
        .ctl("omarchy-state")
        .contains(&format!("window_opacity={key},985,960,0")));
    assert_eq!(getprop("opacity"), "0.985\n");
    lock.unlock_and_destroy().expect("unlock");
    wait_until(|| sess.status()["lock_phase"] == "unlocked", T, "unlocked").expect("unlocked");

    // Closed rejection matrix for getprop and set_prop.
    for (args, what) in [
        (vec!["getprop", addr.as_str(), "border"], "prop border"),
        (vec!["getprop", "class:foot", "opacity"], "class ref"),
        (
            vec!["-j", "getprop", addr.as_str(), "opacity"],
            "json getprop",
        ),
        (vec!["getprop", addr.as_str()], "missing prop"),
        (
            vec!["getprop", "address:0xdeadbeef", "opacity"],
            "unknown window",
        ),
    ] {
        let _ = assert_shim_rejected(
            &shim_link,
            &shim_work,
            &args,
            Some(&xdg),
            Some(&signature),
            what,
        );
    }
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.set_prop({{ window = \"{addr}\", prop = \"opacity\", value = \"0.5\" }})"
        )),
        "unsupported request"
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.set_prop({{ window = \"{addr}\", prop = \"opaque\", value = \"1\" }})"
        )),
        "unsupported request"
    );
    assert!(sess
        .ctl("omarchy-state")
        .contains(&format!("window_opacity={key},985,960,0")));
}

#[test]
fn hyprctl_layers_instances_plugin_options_and_instance_match_authority() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d202-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);

    let state = sess.ctl("omarchy-state");
    let wl_socket = sess
        .socket_path
        .file_name()
        .and_then(|name| name.to_str())
        .expect("wayland socket name")
        .to_string();
    assert!(
        state.contains(&format!("pid={}\n", sess.pid)),
        "state missing authority pid: {state}"
    );
    assert!(state.contains(&format!("wl_socket={wl_socket}\n")));
    let session_time = state
        .lines()
        .find_map(|line| line.strip_prefix("session_time="))
        .and_then(|value| value.parse::<u64>().ok())
        .expect("session_time line");
    assert!(session_time > 0);

    // Real layer-shell client with a predictable namespace, geometry and layer.
    let mut layer = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Overlay,
        "org.omarchy.screensaver",
        false,
    )
    .expect("connect real layer client");
    layer.set_anchor(1 | 4);
    layer.set_size(100, 40);
    layer.set_exclusive_zone(0);
    layer.set_keyboard_interactivity(0);
    let configure = layer.handshake(T).expect("layer handshake");
    assert_eq!((configure.width, configure.height), (100, 40));
    layer
        .commit_solid([0x20, 0x30, 0x40, 0xFF], 100, 40, T)
        .expect("layer solid frame");
    wait_until(
        || {
            let layers = adapter.request("j/layers", false);
            layers.contains("\"namespace\":\"org.omarchy.screensaver\"")
                && layers.contains("\"x\":0,\"y\":0,\"w\":100,\"h\":40")
        },
        T,
        "adapter sees real layer geometry",
    )
    .expect("adapter sees real layer");
    let state = sess.ctl("omarchy-state");
    let ns_hex = "org.omarchy.screensaver"
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    assert!(
        state
            .lines()
            .any(|line| line.starts_with("layer=") && line.contains(&ns_hex)),
        "state missing layer line: {state}"
    );

    let layers_raw = adapter.request("j/layers", false);
    let layers =
        pikes::core::control::parse_json(&layers_raw, 64 * 1024).expect("parse layers JSON");
    let levels = layers
        .field("HEADLESS-1")
        .and_then(|monitor| monitor.field("levels"))
        .and_then(|levels| levels.field("3"))
        .and_then(JsonValue::as_array)
        .expect("overlay level array");
    assert_eq!(levels.len(), 1);
    let entry = &levels[0];
    assert_eq!(
        entry.field("namespace").and_then(JsonValue::as_str),
        Some("org.omarchy.screensaver")
    );
    assert_eq!(
        entry.field("pid").and_then(JsonValue::as_u64),
        Some(u64::from(std::process::id()))
    );
    assert_eq!(entry.field("x").and_then(JsonValue::as_i64), Some(0));
    assert_eq!(entry.field("y").and_then(JsonValue::as_i64), Some(0));
    assert_eq!(entry.field("w").and_then(JsonValue::as_u64), Some(100));
    assert_eq!(entry.field("h").and_then(JsonValue::as_u64), Some(40));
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

    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "layers"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stderr.is_empty(),
        "layers shim: {stdout:?} {stderr:?}"
    );
    assert_eq!(stdout.trim_end(), adapter.request("j/layers", false));

    // Instances carries the live authority pid/socket and adapter signature.
    let instances_raw = adapter.request("j/instances", false);
    let instances =
        pikes::core::control::parse_json(&instances_raw, 64 * 1024).expect("parse instances JSON");
    let entries = instances.as_array().expect("instances array");
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].field("instance").and_then(JsonValue::as_str),
        Some(signature.as_str())
    );
    assert_eq!(
        entries[0].field("pid").and_then(JsonValue::as_u64),
        Some(u64::from(sess.pid))
    );
    assert_eq!(
        entries[0].field("wl_socket").and_then(JsonValue::as_str),
        Some(wl_socket.as_str())
    );
    assert_eq!(
        entries[0].field("time").and_then(JsonValue::as_u64),
        Some(session_time)
    );
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "instances"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stderr.is_empty(),
        "instances shim: {stdout:?} {stderr:?}"
    );
    assert_eq!(stdout.trim_end(), instances_raw);
    // Instances discovery works outside the session (no signature env) and
    // --instance 0 selects the single live authority instance.
    let (ok, stdout, stderr) = run_shim(&link, &work, &["-j", "instances"], Some(&xdg), None);
    assert!(
        ok && stderr.is_empty(),
        "env-less instances: {stdout:?} {stderr:?}"
    );
    assert_eq!(stdout.trim_end(), instances_raw);
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["--instance", "0", "-j", "instances"],
        Some(&xdg),
        None,
    );
    assert!(ok && stderr.is_empty(), "instance 0: {stdout:?} {stderr:?}");
    assert_eq!(stdout.trim_end(), instances_raw);
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &[
            "--instance",
            signature.as_str(),
            "-j",
            "getoption",
            "misc.disable_autoreload",
        ],
        Some(&xdg),
        None,
    );
    assert!(
        ok && stderr.is_empty(),
        "matching instance option: {stdout:?} {stderr:?}"
    );
    assert_eq!(
        stdout.trim_end(),
        "{\"option\":\"misc:disable_autoreload\",\"int\":0,\"bool\":true}"
    );
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["--instance", "other", "-j", "layers"],
        Some(&xdg),
        None,
        "wrong instance",
    );
    assert!(stderr.contains("instance_mismatch"), "stderr={stderr:?}");

    // Plugin list is truthful [] and rejects other plugin arguments.
    let (ok, stdout, stderr) = run_shim(&link, &work, &["plugin", "list", "-j"], None, None);
    assert!(ok && stderr.is_empty());
    assert_eq!(stdout, "[]\n");
    assert_shim_rejected(
        &link,
        &work,
        &["-j", "plugin", "load", "x"],
        None,
        None,
        "plugin load",
    );

    // Locked layer truth: mapped registry geometry remains but onscreen is false.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    wait_until(
        || {
            adapter
                .request("j/layers", false)
                .contains("\"onscreen\":false")
        },
        T,
        "adapter locked layer onscreen false",
    )
    .expect("locked layer truth");
    let locked_layers = adapter.request("j/layers", false);
    assert!(locked_layers.contains("\"mapped\":true,\"onscreen\":false"));
    assert!(locked_layers.contains("\"w\":100,\"h\":40"));
    lock.unlock_and_destroy().expect("unlock");
    wait_until(
        || {
            sess.status().get("lock_phase").map(String::as_str) == Some("unlocked")
                && adapter
                    .request("j/layers", false)
                    .contains("\"onscreen\":true")
        },
        T,
        "unlocked layer onscreen true",
    )
    .expect("unlocked layer truth");

    // Unmapped layer remains in authority registry state but is not listed.
    layer.unmap().expect("unmap layer");
    wait_until(
        || {
            !adapter
                .request("j/layers", false)
                .contains("org.omarchy.screensaver")
        },
        T,
        "unmapped layer removed from j/layers",
    )
    .expect("unmapped layer hidden");
    let state = sess.ctl("omarchy-state");
    let line = state
        .lines()
        .find(|line| line.starts_with("layer=") && line.contains(&ns_hex))
        .expect("unmapped layer state line");
    let fields: Vec<&str> = line
        .strip_prefix("layer=")
        .expect("layer prefix")
        .split(',')
        .collect();
    assert_eq!(fields.len(), 10, "layer line fields: {line}");
    assert_eq!(fields[2], "3");
    assert_eq!(&fields[3..9], ["0", "0", "0", "0", "0", "0"]);
}

#[test]
fn hyprctl_reload_and_configerrors_forward_typed_transaction() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d203-{}", std::process::id());
    let _adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);
    let mut script = ScriptActionAdapter::connect(&sess);
    let initial = script.install_action(1, "c1-u");
    assert!(
        initial.starts_with("ok install token=1 gen=1"),
        "initial install: {initial:?}"
    );
    let (ok, out, err) = run_shim(
        &link,
        &work,
        &["configerrors"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && out.is_empty() && err.is_empty(),
        "clean configerrors: out={out:?} err={err:?}"
    );
    let spawn_reload =
        |args: Vec<&'static str>, link: &Path, work: &Path, xdg: &Path, signature: &str| {
            let link = link.to_path_buf();
            let work = work.to_path_buf();
            let xdg = xdg.to_path_buf();
            let signature = signature.to_string();
            thread::spawn(move || {
                let (ok, out, err) = run_shim(&link, &work, &args, Some(&xdg), Some(&signature));
                (ok, out, err)
            })
        };
    let reload = spawn_reload(vec!["reload"], &link, &work, &xdg, &signature);
    assert_eq!(script.recv(), "reload 1\n");
    assert_eq!(sess.ctl("omarchy-reload").trim_end(), "err reload busy");
    script.send_line("install 2 1 reload 1\nrec 64 105 native focus_left\nend 2");
    let stage = script.recv();
    assert_eq!(
        stage,
        "ok stage token=2 records=1 native=1 aliases=0 defaults=0\n"
    );
    script.send_line("activate 2");
    let ack = script.recv();
    assert!(ack.starts_with("ok install token=2 gen=2"), "{ack:?}");
    script.send_line("active 2 1");
    let (ok, out, err) = reload.join().unwrap();
    assert!(
        ok && out == "ok\n" && err.is_empty(),
        "reload shim: out={out:?} err={err:?}"
    );
    let (ok, out, err) = run_shim(
        &link,
        &work,
        &["configerrors"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && out.is_empty() && err.is_empty(),
        "configerrors after success: out={out:?} err={err:?}"
    );
    // Rejected reload reports a bounded nonzero error and keeps last-good.
    let reload = spawn_reload(vec!["reload"], &link, &work, &xdg, &signature);
    assert_eq!(script.recv(), "reload 2\n");
    script.send_line("reload_error 2 lua_error");
    let (ok, out, err) = reload.join().unwrap();
    assert!(
        !ok && out.is_empty()
            && err == "pikes-compat-hypr: reload rejected: lua_error\n"
            && err.len() <= 300,
        "rejected reload: out={out:?} err={err:?}"
    );
    let (ok, out, err) = run_shim(
        &link,
        &work,
        &["configerrors"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && out == "config error: lua_error\n" && err.is_empty(),
        "configerrors after reject: out={out:?} err={err:?}"
    );
    assert_eq!(sess.status()["bindings_generation"], "2");
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["--instance", "other", "reload"],
        Some(&xdg),
        Some(&signature),
        "wrong instance reload",
    );
    assert!(stderr.contains("instance_mismatch"), "stderr={stderr:?}");
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["reload", "extra"],
        None,
        None,
        "reload extra arg",
    );
    assert!(
        stderr.contains("invalid command arguments"),
        "stderr={stderr:?}"
    );
    // --instance 0 selects the single live instance for reload.
    let reload = spawn_reload(
        vec!["--instance", "0", "reload"],
        &link,
        &work,
        &xdg,
        &signature,
    );
    assert_eq!(script.recv(), "reload 3\n");
    script.send_line("install 3 0 reload 3\nend 3");
    let stage = script.recv();
    assert_eq!(
        stage,
        "ok stage token=3 records=0 native=0 aliases=0 defaults=0\n"
    );
    script.send_line("activate 3");
    let ack = script.recv();
    assert!(ack.starts_with("ok install token=3 gen=3"), "{ack:?}");
    script.send_line("active 3 3");
    let (ok, out, err) = reload.join().unwrap();
    assert!(
        ok && out == "ok\n" && err.is_empty(),
        "instance 0 reload: out={out:?} err={err:?}"
    );
    // Adapter disconnect mid-reload resolves with a bounded error.
    let reload = spawn_reload(vec!["reload"], &link, &work, &xdg, &signature);
    assert_eq!(script.recv(), "reload 4\n");
    script
        .stream
        .shutdown(Shutdown::Both)
        .expect("shutdown adapter");
    let (ok, out, err) = reload.join().unwrap();
    assert!(
        !ok && out.is_empty()
            && err == "pikes-compat-hypr: reload rejected: adapter_disconnected\n"
            && err.len() <= 300,
        "disconnect reload: out={out:?} err={err:?}"
    );
    assert_eq!(sess.status()["adapter_connected"], "0");
    assert_eq!(sess.status()["bindings_generation"], "3");
    sess.quit();
}

#[test]
fn hyprctl_reload_pending_serves_queries_events_and_rejects_duplicates() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d207-pending-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);
    let mut script = ScriptActionAdapter::connect(&sess);
    let initial = script.install_action(1, "c1-u");
    assert!(
        initial.starts_with("ok install token=1 gen=1"),
        "initial install: {initial:?}"
    );
    let mut events = EventReader::connect(&adapter.event_socket);

    let reload = spawn_shim(vec!["reload"], &link, &work, &xdg, &signature);
    assert_eq!(script.recv(), "reload 1\n");
    let pending_started = Instant::now();

    // Real hyprctl queries (including live-authority monitors) complete while
    // the reload transaction is pending, concurrently and without head-of-line
    // blocking; record actual per-query latency.
    let queries = [
        ("status", vec!["-j", "status"]),
        ("workspaces", vec!["-j", "workspaces"]),
        ("clients", vec!["-j", "clients"]),
        ("monitors", vec!["-j", "monitors"]),
    ];
    let mut handles = Vec::new();
    for (name, args) in queries {
        let link = link.clone();
        let work = work.clone();
        let xdg = xdg.clone();
        let signature = signature.clone();
        handles.push((
            name,
            thread::spawn(move || {
                let started = Instant::now();
                let out = run_shim(&link, &work, &args, Some(&xdg), Some(&signature));
                (out, started.elapsed())
            }),
        ));
    }
    let mut query_max = Duration::ZERO;
    for (name, handle) in handles {
        let ((ok, out, err), elapsed) = handle.join().expect("query thread");
        query_max = query_max.max(elapsed);
        assert!(ok && err.is_empty(), "{name}: out={out:?} err={err:?}");
        assert!(
            elapsed < Duration::from_millis(500),
            "{name} delayed while reload pending: {elapsed:?}"
        );
        match name {
            "status" => assert_eq!(out.trim_end(), STATUS_JSON),
            "workspaces" => assert!(out.contains("\"name\":\"1\""), "{out}"),
            "clients" => assert_eq!(out.trim_end(), "[]"),
            "monitors" => assert!(out.contains("\"name\":\"HEADLESS-1\""), "{out}"),
            _ => unreachable!(),
        }
    }

    // Duplicate reloads while pending fail bounded and do not contact authority.
    let started = Instant::now();
    assert_eq!(adapter.request("reload", false), "err reload busy");
    let busy_raw = started.elapsed();
    assert!(busy_raw < Duration::from_millis(500));
    let started = Instant::now();
    let (ok, out, err) = run_shim(&link, &work, &["reload"], Some(&xdg), Some(&signature));
    assert!(
        !ok && out.is_empty() && err == "pikes-compat-hypr: reload rejected: busy\n",
        "duplicate reload: ok={ok} out={out:?} err={err:?}"
    );
    let busy_shim = started.elapsed();
    assert!(busy_shim < Duration::from_millis(500));

    // Dispatch and ordered event broadcast remain responsive during the reload.
    let started = Instant::now();
    assert_eq!(
        adapter.dispatch("o.workspaces.focus(2, \"HEADLESS-1\")"),
        "ok"
    );
    events.wait_exact("createworkspacev2>>2,2");
    events.wait_exact("focusedmon>>HEADLESS-1,2");
    events.wait_exact("workspacev2>>2,2");
    let event_elapsed = started.elapsed();
    assert!(
        event_elapsed < Duration::from_millis(500),
        "events delayed while reload pending: {event_elapsed:?}"
    );
    assert!(
        pending_started.elapsed() < Duration::from_secs(3),
        "queries/events must finish well before the reload deadline: {:?}",
        pending_started.elapsed()
    );
    println!(
        "d207_pending_reload latency query_max_ms<500 event_dispatch_ms={} total_ms={}",
        event_elapsed.as_millis(),
        pending_started.elapsed().as_millis()
    );
    let pending_total = pending_started.elapsed();
    let summarize = |busy_raw: Duration, busy_shim: Duration| {
        write_test_artifact(
            "d207-hypr-pending-summary.txt",
            &format!(
                "court=hypr-ipc-adapter-d207\nresult=PASS\nbackend=software-headless\nquery_max_ms={} event_ms={} busy_raw_ms={} busy_shim_ms={} total_pending_ms={}\n",
                query_max.as_millis(),
                event_elapsed.as_millis(),
                busy_raw.as_millis(),
                busy_shim.as_millis(),
                pending_total.as_millis()
            ),
        );
    };
    summarize(busy_raw, busy_shim);

    // Complete the original reload and verify settlement + resumed events.
    script.send_line("install 2 1 reload 1\nrec 64 105 native focus_left\nend 2");
    assert_eq!(
        script.recv(),
        "ok stage token=2 records=1 native=1 aliases=0 defaults=0\n"
    );
    script.send_line("activate 2");
    let ack = script.recv();
    assert!(ack.starts_with("ok install token=2 gen=2"), "{ack:?}");
    script.send_line("active 2 1");
    let (ok, out, err) = reload.join().expect("reload join");
    assert!(
        ok && out == "ok\n" && err.is_empty(),
        "pending reload: out={out:?} err={err:?}"
    );
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"1\" })"),
        "ok"
    );
    events.wait_exact("focusedmon>>HEADLESS-1,1");
    events.wait_exact("workspacev2>>1,1");
    events.wait_exact("destroyworkspacev2>>2,2");

    // Pending state is cleared: the next reload starts and settles normally.
    let reload = spawn_shim(vec!["reload"], &link, &work, &xdg, &signature);
    assert_eq!(script.recv(), "reload 2\n");
    script.send_line("reload_error 2 lua_error");
    let (ok, out, err) = reload.join().expect("second reload join");
    assert!(
        !ok && out.is_empty() && err == "pikes-compat-hypr: reload rejected: lua_error\n",
        "second reload: ok={ok} out={out:?} err={err:?}"
    );
    sess.quit();
}

#[test]
fn hyprctl_reload_pending_disconnect_timeout_and_late_response() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d207-abort-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);
    let mut script = ScriptActionAdapter::connect(&sess);
    let initial = script.install_action(1, "c1-u");
    assert!(
        initial.starts_with("ok install token=1 gen=1"),
        "{initial:?}"
    );

    // A disconnected reload client cleans the pending transaction; the late
    // authority/adapter outcome is ignored without disturbing current state.
    let mut client = UnixStream::connect(&adapter.request_socket).expect("connect reload client");
    client.write_all(b"reload").expect("write reload");
    assert_eq!(script.recv(), "reload 1\n");
    drop(client);
    wait_until(
        || {
            fs::read_to_string(&adapter.log_path)
                .unwrap_or_default()
                .contains("event reload_client_disconnected")
        },
        T,
        "client disconnect cleanup",
    )
    .expect("client disconnect cleanup");
    script.send_line("reload_error 1 lua_error");
    let deadline = Instant::now() + T;
    loop {
        if sess
            .status()
            .get("adapter_config_error")
            .map(String::as_str)
            == Some("lua_error")
        {
            break;
        }
        assert!(Instant::now() < deadline, "late outcome did not settle");
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(40));
    let log = fs::read_to_string(&adapter.log_path).unwrap_or_default();
    assert!(
        !log.contains("event reload_rejected") && !log.contains("event reload_ok"),
        "late outcome must be ignored: {log}"
    );
    assert_eq!(sess.status()["bindings_generation"], "1");

    // Authority deadline abort yields a bounded error and frees the pending
    // slot; a query during the wait stays prompt.
    let reload_started = Instant::now();
    let reload = spawn_shim(vec!["reload"], &link, &work, &xdg, &signature);
    assert_eq!(script.recv(), "reload 2\n");
    let query_started = Instant::now();
    assert_eq!(adapter.request("j/status", true), STATUS_JSON);
    let query_ms = query_started.elapsed().as_millis();
    assert!(
        query_started.elapsed() < Duration::from_millis(500),
        "query delayed during timeout wait: {:?}",
        query_started.elapsed()
    );
    let (ok, out, err) = reload.join().expect("timeout reload join");
    let elapsed = reload_started.elapsed();
    assert!(
        !ok && out.is_empty()
            && err == "pikes-compat-hypr: reload rejected: reload_timeout\n"
            && elapsed >= Duration::from_secs(3)
            && elapsed < Duration::from_secs(6),
        "timeout reload: ok={ok} out={out:?} err={err:?} elapsed={elapsed:?}"
    );
    let status = sess.status();
    assert_eq!(status["adapter_config_error"], "reload_timeout");
    assert_eq!(status["adapter_reload_cancelled"], "1");
    // The late fake-adapter outcome for the timed-out token clears the
    // authority fence; the already-cleared hypr pending slot ignores it.
    script.send_line("reload_error 2 reload_timeout");
    let deadline = Instant::now() + T;
    while sess
        .status()
        .get("adapter_reload_cancelled")
        .map(String::as_str)
        != Some("0")
    {
        assert!(
            Instant::now() < deadline,
            "authority reload fence did not clear"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(sess.status()["adapter_config_error"], "reload_timeout");

    // The pending slot is reusable after timeout.
    let reload = spawn_shim(vec!["reload"], &link, &work, &xdg, &signature);
    assert_eq!(script.recv(), "reload 3\n");
    script.send_line("reload_error 3 lua_error");
    let (ok, out, err) = reload.join().expect("post-timeout reload join");
    assert!(
        !ok && out.is_empty() && err == "pikes-compat-hypr: reload rejected: lua_error\n",
        "post-timeout reload: ok={ok} out={out:?} err={err:?}"
    );
    assert_eq!(sess.status()["adapter_config_error"], "lua_error");
    write_test_artifact(
        "d207-hypr-abort-summary.txt",
        &format!(
            "court=hypr-ipc-adapter-d207-abort\nresult=PASS\nclient_disconnect=cleaned late_outcome=ignored timeout_ms={} timeout_query_ms={} late_fence_cleared=yes\n",
            elapsed.as_millis(),
            query_ms
        ),
    );
    sess.quit();
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn compile_keymap_for_test(layout: &str, variant: &str) -> Vec<u8> {
    let mut cmd = Command::new("xkbcli");
    cmd.args(["compile-keymap", "--no-pretty", "--layout", layout]);
    if !variant.is_empty() {
        cmd.args(["--variant", variant]);
    }
    let output = cmd.output().expect("run xkbcli compile-keymap");
    assert!(
        output.status.success(),
        "xkbcli compile-keymap {layout}/{variant} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut text = output.stdout;
    while text.last() == Some(&0) {
        text.pop();
    }
    text
}

fn input_source_connect(sess: &SessionProc) -> UnixStream {
    let mut stream =
        UnixStream::connect(sess.input_socket_path()).expect("connect input source socket");
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .expect("write timeout");
    stream
        .write_all(b"hello caps=keyboard,pointer name=hypr-d205\n")
        .expect("hello input source");
    stream.flush().expect("flush hello");
    sess.wait_status(
        |s| s.get("input_source_connected").is_some_and(|v| v == "1"),
        T,
        "input source connected",
    );
    stream
}

fn input_source_keymap(stream: &mut UnixStream, text: &[u8]) {
    let hex = hex_lower(text);
    for (index, chunk) in hex.as_bytes().chunks(1800).enumerate() {
        let chunk = std::str::from_utf8(chunk).expect("hex ascii");
        writeln!(stream, "keymap {} {} {chunk}", text.len(), index * 900)
            .expect("send keymap chunk");
    }
    stream.flush().expect("flush keymap");
}

fn wait_state_keymap(sess: &SessionProc, expected_layout: &str, what: &str) {
    let deadline = Instant::now() + T;
    loop {
        let state = sess.ctl("omarchy-state");
        if state.contains(&format!("keymap_layout={expected_layout}\n")) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for {what}; state={state}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn hyprctl_reports_authority_pids_config_keymap_devices_and_fullscreen_modes() {
    let mut sess = SessionProc::launch_with_input_source_wm(1000, 3000);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d205-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);

    // Default fallback keymap is truthfully the compact US layout.
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "devices"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok && stderr.is_empty(), "devices: {stdout:?} {stderr:?}");
    assert!(stdout.contains("\"layout\":\"us\""), "{stdout}");
    assert!(
        stdout.contains("\"active_keymap\":\"English (US)\""),
        "{stdout}"
    );
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "getoption", "input:kb_layout"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok && stderr.is_empty(), "{stdout:?} {stderr:?}");
    assert_eq!(
        stdout.trim_end(),
        "{\"option\":\"input:kb_layout\",\"int\":0,\"str\":\"us\"}"
    );

    // Effective gaps come from authority WM config installed by the adapter.
    let mut config_adapter = ScriptActionAdapter::connect(&sess);
    config_adapter.send_line("install 1 0\ncfg general.gaps_out 10\nend 1");
    let ack = config_adapter.recv();
    assert!(ack.starts_with("ok install token=1"), "config ack: {ack:?}");
    let deadline = Instant::now() + T;
    while sess.status().get("wm_gaps_out").map(String::as_str) != Some("10") {
        assert!(Instant::now() < deadline, "timeout waiting wm_gaps_out=10");
        thread::sleep(Duration::from_millis(5));
    }
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "getoption", "general:gaps_out"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok && stderr.is_empty(), "{stdout:?} {stderr:?}");
    assert_eq!(
        stdout.trim_end(),
        "{\"option\":\"general:gaps_out\",\"int\":10,\"css\":\"10 10 10 10\"}"
    );

    // Installed de variant and fr keymaps drive devices/getoption truthfully.
    let mut input = input_source_connect(&sess);
    let de = compile_keymap_for_test("de", "nodeadkeys");
    input_source_keymap(&mut input, &de);
    wait_state_keymap(&sess, "de", "de keymap layout");
    let state = sess.ctl("omarchy-state");
    assert!(state.contains("keymap_variant=nodeadkeys\n"), "{state}");
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "devices"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok && stderr.is_empty(), "de devices: {stdout:?} {stderr:?}");
    assert!(stdout.contains("\"layout\":\"de\""), "{stdout}");
    assert!(stdout.contains("\"variant\":\"nodeadkeys\""), "{stdout}");
    assert!(
        stdout.contains("\"active_keymap\":\"German (nodeadkeys)\""),
        "{stdout}"
    );
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "getoption", "input:kb_variant"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok && stderr.is_empty(), "{stdout:?} {stderr:?}");
    assert_eq!(
        stdout.trim_end(),
        "{\"option\":\"input:kb_variant\",\"int\":0,\"str\":\"nodeadkeys\"}"
    );
    let fr = compile_keymap_for_test("fr", "");
    input_source_keymap(&mut input, &fr);
    wait_state_keymap(&sess, "fr", "fr keymap layout");
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "devices"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok && stderr.is_empty(), "fr devices: {stdout:?} {stderr:?}");
    assert!(stdout.contains("\"layout\":\"fr\""), "{stdout}");
    assert!(stdout.contains("\"active_keymap\":\"French\""), "{stdout}");

    // Unrecognized keymap text reports honest empty layout and refuses layout
    // getoption instead of fabricating US.
    let unknown = b"xkb_keymap { xkb_keycodes \"t\" { <A> = 38; }; xkb_types \"t\" { type \"ONE_LEVEL\" { modifiers = None; map[None] = Level1; }; }; xkb_symbols \"t\" { key <A> { [ a ] }; modifier_map Shift { <A> }; }; };";
    input_source_keymap(&mut input, unknown);
    wait_state_keymap(&sess, "-", "unknown keymap layout");
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "devices"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stderr.is_empty(),
        "unknown devices: {stdout:?} {stderr:?}"
    );
    assert!(stdout.contains("\"layout\":\"\""), "{stdout}");
    assert!(stdout.contains("\"active_keymap\":\"\""), "{stdout}");
    assert!(!stdout.contains("English (US)"), "{stdout}");
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["-j", "getoption", "input:kb_layout"],
        Some(&xdg),
        Some(&signature),
        "unknown layout getoption",
    );
    assert!(stderr.contains("getoption rejected"), "stderr={stderr:?}");

    // Real client pid and exact fullscreen modes 0/1/2 in clients/activewindow.
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("d205-client");
    client.set_app_id("pikes.d205");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit d205 window");
    let (_, wins) = wait_authority(
        &sess,
        |map, windows| {
            windows.len() == 1
                && windows[0].visible
                && map
                    .get("focus_key")
                    .is_some_and(|key| *key == windows[0].key)
        },
        "d205 client focused",
    );
    let addr = format!("0x{:x}", wins[0].id);
    let test_pid = std::process::id();
    let clients = wait_request_contains(
        &adapter,
        "j/clients",
        &format!("\"address\":\"{addr}\""),
        "clients d205 window",
    );
    assert!(
        clients.contains(&format!("\"pid\":{test_pid}")),
        "clients pid: {clients}"
    );
    let active = wait_request_contains(
        &adapter,
        "j/activewindow",
        &format!("\"address\":\"{addr}\""),
        "activewindow d205 window",
    );
    assert!(
        active.contains(&format!("\"pid\":{test_pid}")),
        "activewindow pid: {active}"
    );
    for (client_mode, expected) in [(1, 1), (2, 2), (0, 0)] {
        assert_eq!(
            adapter.dispatch(&format!(
                "hl.dsp.window.fullscreen_state({{ internal = 0, client = {client_mode}, window = \"address:{addr}\" }})"
            )),
            "ok"
        );
        wait_authority(
            &sess,
            |_, windows| {
                windows[0].fullscreen == 0 && windows[0].fullscreen_client == expected as u8
            },
            "fullscreen client mode applied",
        );
        let active = wait_request_contains(
            &adapter,
            "j/activewindow",
            &format!("\"fullscreen\":0,\"fullscreenClient\":{expected}"),
            "activewindow fullscreen mode",
        );
        assert!(active.contains(&format!("\"pid\":{test_pid}")), "{active}");
        let clients = adapter.request("j/clients", false);
        assert!(
            clients.contains(&format!("\"fullscreen\":0,\"fullscreenClient\":{expected}")),
            "clients fullscreen mode {expected}: {clients}"
        );
    }
    sess.quit();
}

#[test]
fn hyprctl_watch_rearms_after_timeout_preserves_order_and_serves_requests() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d208-rearm-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, None);
    let mut events = EventReader::connect(&adapter.event_socket);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("d208-rearm");
    client.set_app_id("pikes.d208");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit client");
    events.wait_line(|line| line.starts_with("openwindow>>"), "openwindow");

    // Rapid ordered workspace transitions produce exact, non-duplicated event
    // ordering while the watch transaction is in flight.
    assert_eq!(
        adapter.dispatch("o.workspaces.focus(2, \"HEADLESS-1\")"),
        "ok"
    );
    assert_eq!(
        adapter.dispatch("o.workspaces.focus(1, \"HEADLESS-1\")"),
        "ok"
    );
    thread::sleep(Duration::from_millis(80));
    events.pump();
    let lines = &events.lines;
    let position = |needle: &str| {
        lines
            .iter()
            .position(|line| line == needle)
            .unwrap_or_else(|| panic!("missing event {needle:?} in {lines:?}"))
    };
    let focused2 = position("focusedmon>>HEADLESS-1,2");
    let workspace2 = position("workspacev2>>2,2");
    let focused1 = position("focusedmon>>HEADLESS-1,1");
    let workspace1 = position("workspacev2>>1,1");
    let destroyed = position("destroyworkspacev2>>2,2");
    assert!(
        focused2 < focused1 && workspace2 < workspace1 && workspace1 < destroyed,
        "{lines:?}"
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.as_str() == "focusedmon>>HEADLESS-1,2")
            .count(),
        1,
        "duplicate focusedmon event: {lines:?}"
    );
    events.clear();

    // Idle across at least one bounded watch timeout re-arm cycle while
    // concurrent request clients remain promptly served.
    thread::sleep(Duration::from_millis(2150));
    let workers: Vec<_> = ["j/workspaces", "j/clients", "j/activewindow", "cursorpos"]
        .into_iter()
        .map(|request| {
            let socket = adapter.request_socket.clone();
            thread::spawn(move || {
                let started = Instant::now();
                let response = raw_request(&socket, request.as_bytes(), false);
                (request, response, started.elapsed())
            })
        })
        .collect();
    for worker in workers {
        let (request, response, elapsed) = worker.join().expect("request worker");
        assert!(!response.is_empty(), "empty {request} response");
        assert!(
            elapsed < Duration::from_millis(500),
            "{request} latency {elapsed:?}"
        );
    }
    let title_started = Instant::now();
    client.set_title("d208-rearm-title-2");
    events.wait_line(|line| line.starts_with("windowtitlev2>>"), "windowtitlev2");
    let title_ms = title_started.elapsed().as_millis();
    assert!(title_ms < 50, "post-timeout event latency {title_ms} ms");
    assert!(
        !fs::read_to_string(&adapter.log_path)
            .unwrap_or_default()
            .contains("event authority_error"),
        "watch timeout must not be logged as authority error"
    );
    assert_eq!(task_count(&adapter.log_path, "event ready"), 1);
    sess.quit();
}

#[test]
fn hypr_ipc_events_wait_for_unconsumed_state_response() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d219-drain-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));
    let mut events = EventReader::connect(&adapter.event_socket);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("d219-drain-alpha");
    client.set_app_id("d219.drain");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    let open = events.wait_line(|line| line.starts_with("openwindow>>"), "openwindow");
    let addr = open
        .strip_prefix("openwindow>>")
        .expect("openwindow payload")
        .split(',')
        .next()
        .expect("openwindow address")
        .to_string();
    events.clear();

    // Read a complete j/clients response but keep the request socket open, as
    // an event-loop-busy client does before it parses the response.
    let mut held = UnixStream::connect(&adapter.request_socket).expect("connect request socket");
    held.set_read_timeout(Some(T)).expect("read timeout");
    held.set_write_timeout(Some(T)).expect("write timeout");
    held.write_all(b"j/clients").expect("write request");
    held.flush().expect("flush request");
    let mut response = String::new();
    held.read_to_string(&mut response)
        .expect("read clients response");
    assert!(
        response.contains(&format!("\"address\":\"{addr}\"")),
        "clients response must contain the open window: {response}"
    );
    assert_eq!(response.matches("\"address\":\"0x").count(), 1);

    let events_before = fs::read_to_string(&adapter.log_path)
        .unwrap_or_default()
        .matches("event events count=")
        .count();
    client.destroy_surface().expect("destroy client surface");
    wait_authority(
        &sess,
        |_, windows| windows.is_empty(),
        "window removed before drain releases events",
    );
    wait_until(
        || {
            fs::read_to_string(&adapter.log_path)
                .unwrap_or_default()
                .matches("event events count=")
                .count()
                > events_before
        },
        T,
        "adapter computed closewindow event while response is unconsumed",
    )
    .expect("adapter must observe closewindow");
    thread::sleep(Duration::from_millis(120));
    events.pump();
    assert!(
        !events
            .lines
            .iter()
            .any(|line| line == &format!("closewindow>>{addr}")),
        "closewindow must wait while clients response socket is open: {:?}",
        events.lines
    );

    drop(held);
    events.wait_exact(&format!("closewindow>>{addr}"));
    assert!(
        !adapter.request("j/clients", false).contains(&addr),
        "closed window must be absent from later clients responses"
    );
    sess.quit();
}

const EVENT_STREAM_HELPER_SRC: &str = include_str!("fixtures/unix_event_stream.c");

fn compile_event_stream_fixture(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).expect("create event stream fixture dir");
    let source = dir.join("unix_event_stream.c");
    fs::write(&source, EVENT_STREAM_HELPER_SRC).expect("write event stream fixture source");
    let binary = dir.join("unix_event_stream");
    let compiler = if Path::new("/usr/sbin/gcc").exists() {
        "/usr/sbin/gcc"
    } else {
        "gcc"
    };
    let output = Command::new(compiler)
        .args(["-O2", "-Wall", "-Wextra", "-o"])
        .arg(&binary)
        .arg(&source)
        .output()
        .unwrap_or_else(|e| panic!("spawn {compiler}: {e}"));
    assert!(
        output.status.success(),
        "event stream fixture compile failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    binary
}

struct EventStreamChild {
    child: Child,
    rx: mpsc::Receiver<(Instant, String)>,
    buffered: Vec<(Instant, String)>,
    reader: Option<thread::JoinHandle<()>>,
}

impl EventStreamChild {
    fn spawn(dir: &Path, socket: &Path) -> Self {
        let binary = compile_event_stream_fixture(dir);
        let mut child = Command::new(binary)
            .arg(socket)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn unix_event_stream fixture");
        let stdout = child.stdout.take().expect("event stream stdout");
        let (tx, rx) = mpsc::channel::<(Instant, String)>();
        let reader = thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let now = Instant::now();
                        let clean = line.trim_end_matches('\n').to_string();
                        if tx.send((now, clean)).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            child,
            rx,
            buffered: Vec::new(),
            reader: Some(reader),
        }
    }

    fn wait_line<F: FnMut(&str) -> bool>(
        &mut self,
        mut predicate: F,
        what: &str,
        timeout: Duration,
    ) -> (String, Instant) {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(position) = self.buffered.iter().position(|(_, line)| predicate(line)) {
                let (received, line) = self.buffered.remove(position);
                return (line, received);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                panic!(
                    "timeout waiting for event stream {what}; buffered={:?}",
                    self.buffered
                );
            }
            match self.rx.recv_timeout(remaining) {
                Ok((received, line)) => {
                    if predicate(&line) {
                        return (line, received);
                    }
                    self.buffered.push((received, line));
                }
                Err(_) => panic!(
                    "timeout waiting for event stream {what}; buffered={:?}",
                    self.buffered
                ),
            }
        }
    }
}

impl Drop for EventStreamChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

struct LatencySummary {
    samples: usize,
    median_us: u64,
    p95_us: u64,
    worst_us: u64,
}

fn summarize_latency_us(input: &[u64]) -> LatencySummary {
    assert!(!input.is_empty(), "latency samples required");
    let mut samples = input.to_vec();
    samples.sort_unstable();
    let n = samples.len();
    let rank = |percent: usize| -> u64 {
        let index = (n * percent).div_ceil(100).max(1).min(n) - 1;
        samples[index]
    };
    LatencySummary {
        samples: n,
        median_us: rank(50),
        p95_us: rank(95),
        worst_us: samples[n - 1],
    }
}

fn spawn_slow_reader_storm(
    socket: PathBuf,
    duration: Duration,
    stagger: Duration,
) -> Vec<thread::JoinHandle<()>> {
    let deadline = Instant::now() + duration;
    let mut handles = Vec::new();
    for index in 0..2u32 {
        let socket = socket.clone();
        let delay = stagger * index;
        handles.push(thread::spawn(move || {
            if !delay.is_zero() {
                thread::sleep(delay);
            }
            while Instant::now() < deadline {
                match UnixStream::connect(&socket) {
                    Ok(mut stream) => {
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                        let _ = stream.write_all(b"j/clients");
                        let _ = stream.flush();
                        let hold = deadline
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(140));
                        if !hold.is_zero() {
                            thread::sleep(hold);
                        }
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        }));
    }
    handles
}

#[test]
fn hypr_ipc_slow_request_readers_do_not_delay_unrelated_event_subscriber() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d221-latency-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));
    let mut events = EventStreamChild::spawn(&xdg.join("d221-helper"), &adapter.event_socket);
    events.wait_line(|line| line == "EVENT_READY", "EVENT_READY", T);

    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("d221-latency-base");
    client.set_app_id("d221.latency");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit baseline client");
    let (open, _) = events.wait_line(|line| line.starts_with("openwindow>>"), "openwindow", T);
    let addr = open
        .strip_prefix("openwindow>>")
        .and_then(|rest| rest.split(',').next())
        .expect("openwindow address")
        .to_string();

    let wait_title = |events: &mut EventStreamChild, title: &str| -> Instant {
        let expected = format!("windowtitlev2>>{addr},{title}");
        let (_, received) = events.wait_line(|line| line == expected, &expected, T);
        received
    };

    let mut baseline_us = Vec::new();
    for index in 0..8u32 {
        let title = format!("d221-baseline-{index}");
        let started = Instant::now();
        client.set_title(&title);
        let received = wait_title(&mut events, &title);
        baseline_us.push(received.saturating_duration_since(started).as_micros() as u64);
        thread::sleep(Duration::from_millis(10));
    }

    let storm_duration = Duration::from_millis(420);
    let mut stress_us = Vec::new();
    let mut events_during_storm = 0usize;
    for trial in 0..5u32 {
        let storm_start = Instant::now();
        let handles = spawn_slow_reader_storm(
            adapter.request_socket.clone(),
            storm_duration,
            Duration::from_millis(60),
        );
        thread::sleep(Duration::from_millis(80));
        let title = format!("d221-stress-{trial}");
        let started = Instant::now();
        client.set_title(&title);
        let received = wait_title(&mut events, &title);
        if received.saturating_duration_since(storm_start) < storm_duration {
            events_during_storm += 1;
        }
        stress_us.push(received.saturating_duration_since(started).as_micros() as u64);
        for handle in handles {
            handle.join().expect("slow reader thread");
        }
        thread::sleep(Duration::from_millis(20));
    }

    let baseline = summarize_latency_us(&baseline_us);
    let stress = summarize_latency_us(&stress_us);
    let summary = format!(
        "court=hypr-ipc-reactor-d221\nresult=PASS\nbackend=software-headless\ninterval_ms=20\nbaseline_samples={} baseline_median_us={} baseline_p95_us={} baseline_worst_us={}\nstress_samples={} stress_median_us={} stress_p95_us={} stress_worst_us={}\np95_equals_max={} assertion=stress_worst_us_lt_150000\nslow_readers=2 storm_duration_ms=420 stagger_ms=60\n",
        baseline.samples,
        baseline.median_us,
        baseline.p95_us,
        baseline.worst_us,
        stress.samples,
        stress.median_us,
        stress.p95_us,
        stress.worst_us,
        stress.p95_us == stress.worst_us
    );
    drop(events);
    sess.quit();
    assert_eq!(
        events_during_storm, 5,
        "all stress events must be delivered while the slow readers are active: baseline_us={baseline_us:?} stress_us={stress_us:?}"
    );
    assert!(
        stress.worst_us < 150_000,
        "unrelated event latency under slow readers too high: stress={} us baseline={} us",
        stress.worst_us,
        baseline.median_us
    );
    write_test_artifact("d221-ipc-latency-summary.txt", &summary);
    println!("d221_ipc_latency {summary}");
}

fn fragmented_request(
    path: &Path,
    fragments: &[&[u8]],
    shutdown_write: bool,
    timeout: Duration,
) -> Result<(String, Duration), String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    for fragment in fragments {
        stream.write_all(fragment).map_err(|e| e.to_string())?;
        stream.flush().map_err(|e| e.to_string())?;
        thread::sleep(Duration::from_millis(4));
    }
    let started = Instant::now();
    if shutdown_write {
        let _ = stream.shutdown(Shutdown::Write);
    }
    let mut out = Vec::new();
    stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
    let elapsed = started.elapsed();
    Ok((String::from_utf8(out).map_err(|e| e.to_string())?, elapsed))
}

fn stopped_request(
    path: &Path,
    bytes: &[u8],
    pause: Duration,
    timeout: Duration,
) -> Result<(String, Duration), String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let started = Instant::now();
    stream.write_all(bytes).map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;
    thread::sleep(pause);
    let mut out = Vec::new();
    stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
    let elapsed = started.elapsed();
    Ok((String::from_utf8(out).map_err(|e| e.to_string())?, elapsed))
}

fn timed_raw_request(
    path: &Path,
    bytes: &[u8],
    timeout: Duration,
) -> Result<(String, Duration), String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let started = Instant::now();
    stream.write_all(bytes).map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
    let elapsed = started.elapsed();
    Ok((String::from_utf8(out).map_err(|e| e.to_string())?, elapsed))
}

struct CpuContention {
    stop: Arc<AtomicBool>,
    handles: Vec<thread::JoinHandle<()>>,
}

impl CpuContention {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let handles = (0..2)
            .map(|_| {
                let stop = Arc::clone(&stop);
                thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        std::hint::spin_loop();
                    }
                })
            })
            .collect();
        Self { stop, handles }
    }
}

impl Drop for CpuContention {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

struct StoppedAuthority {
    pid: Pid,
}

impl StoppedAuthority {
    fn stop(sess: &SessionProc) -> Self {
        let pid = Pid::from_raw(sess.pid as i32).expect("authority pid");
        kill_process(pid, Signal::STOP).expect("stop authority");
        let guard = Self { pid };
        wait_until(
            || {
                fs::read_to_string(format!("/proc/{}/status", sess.pid))
                    .map(|status| {
                        status.lines().any(|line| {
                            line.strip_prefix("State:")
                                .is_some_and(|state| state.trim_start().starts_with('T'))
                        })
                    })
                    .unwrap_or(false)
            },
            T,
            "authority stopped",
        )
        .expect("authority entered stopped state");
        guard
    }
}

impl Drop for StoppedAuthority {
    fn drop(&mut self) {
        let _ = kill_process(self.pid, Signal::CONT);
    }
}

#[test]
fn hypr_ipc_stalled_request_clients_do_not_block_healthy_requests_or_events() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d223-stalled-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));
    let mut events = EventReader::connect(&adapter.event_socket);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("d223-stalled-base");
    client.set_app_id("d223.stalled");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit client");
    events.wait_line(|line| line.starts_with("openwindow>>"), "openwindow");
    events.clear();

    // Exceed the active ceiling so kernel backlog plus oldest-silent eviction
    // keeps a slot available for healthy requests.
    let mut silent: Vec<UnixStream> = (0..REQUEST_CLIENT_CAPACITY + 32)
        .map(|_| UnixStream::connect(&adapter.request_socket).expect("connect silent request"))
        .collect();
    thread::sleep(Duration::from_millis(120));

    let started = Instant::now();
    let response = adapter.request("j/status", false);
    assert_eq!(response, STATUS_JSON);
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "healthy request blocked by silent connections: {:?}",
        started.elapsed()
    );
    let started = Instant::now();
    client.set_title("d223-stalled-title-1");
    events.wait_line(
        |line| line.starts_with("windowtitlev2>>"),
        "title event with silent connections",
    );
    assert!(
        started.elapsed() < Duration::from_millis(300),
        "event blocked by silent connections: {:?}",
        started.elapsed()
    );
    events.clear();

    // Reference framing: available bytes are drained to EAGAIN and treated as
    // the request; a paused partial write is answered immediately rather than
    // remaining stalled until a receive deadline.
    let mut partial =
        UnixStream::connect(&adapter.request_socket).expect("connect partial request");
    partial
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("partial read timeout");
    partial
        .write_all(b"dispatch o.workspaces.focus(2, \"HEADLESS-1")
        .expect("write partial request");
    partial.flush().expect("flush partial request");
    let started = Instant::now();
    let mut partial_out = Vec::new();
    partial
        .read_to_end(&mut partial_out)
        .expect("read partial response");
    let partial_text = String::from_utf8(partial_out).expect("partial response utf8");
    assert!(
        !partial_text.is_empty()
            && partial_text != "ok"
            && started.elapsed() < Duration::from_millis(300),
        "paused partial request response={partial_text:?} elapsed={:?}",
        started.elapsed()
    );

    let started = Instant::now();
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "healthy request blocked by paused partial request: {:?}",
        started.elapsed()
    );
    let started = Instant::now();
    client.set_title("d223-stalled-title-2");
    events.wait_line(
        |line| line.starts_with("windowtitlev2>>"),
        "title event after partial request",
    );
    assert!(
        started.elapsed() < Duration::from_millis(300),
        "event blocked by partial request: {:?}",
        started.elapsed()
    );

    wait_until(
        || {
            fs::read_to_string(&adapter.log_path)
                .unwrap_or_default()
                .contains("event request_evicted reason=connection_ceiling")
        },
        T,
        "silent connections beyond the ceiling evicted for healthy requests",
    )
    .expect("ceiling eviction");
    wait_until(
        || {
            fs::read_to_string(&adapter.log_path)
                .unwrap_or_default()
                .matches("event request_stalled_disconnected reason=admission_timeout")
                .count()
                >= REQUEST_CLIENT_CAPACITY - 16
        },
        T,
        "silent clients disconnected at bounded admission deadline",
    )
    .expect("admission deadline");
    let mut probe = [0u8; 16];
    silent[0]
        .set_read_timeout(Some(Duration::from_millis(500)))
        .expect("stalled probe timeout");
    match silent[0].read(&mut probe) {
        Ok(0) => {}
        Err(_) => {}
        Ok(n) => panic!("stalled silent connection remained open and sent {n} bytes"),
    }
    drop(silent);
    sess.quit();
}

#[test]
fn hypr_ipc_fragmented_half_closed_and_unknown_requests_are_prompt() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d223-frag-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));

    // A write followed by a pause is one request at EAGAIN: available bytes
    // are classified as-is, not combined with bytes written later.
    let (response, elapsed) = stopped_request(
        &adapter.request_socket,
        b"j/sta",
        Duration::from_millis(80),
        Duration::from_secs(5),
    )
    .expect("paused partial query");
    assert_eq!(response, "unknown request");
    assert!(elapsed < Duration::from_millis(300));
    let (response, elapsed) = stopped_request(
        &adapter.request_socket,
        b"dispatch o.workspaces.focus(2, \"HEADLESS-1",
        Duration::from_millis(80),
        Duration::from_secs(5),
    )
    .expect("paused partial dispatch");
    assert!(!response.is_empty() && response != "ok");
    assert!(elapsed < Duration::from_millis(300));

    // Complete payloads need neither a newline nor a half-close.
    for request in ["j/status", "j/activewindow", "j/clients"] {
        let started = Instant::now();
        let response = adapter.request(request, false);
        let elapsed = started.elapsed();
        assert!(
            !response.is_empty(),
            "empty response for complete request {request}"
        );
        assert!(
            elapsed < Duration::from_millis(250),
            "complete request {request} delayed: {elapsed:?}"
        );
    }

    // Half-closing complete and incomplete payloads yields bounded responses
    // promptly.
    let (response, elapsed) = fragmented_request(
        &adapter.request_socket,
        &[b"j/status"],
        true,
        Duration::from_secs(5),
    )
    .expect("half-closed complete request");
    assert_eq!(response, STATUS_JSON);
    assert!(elapsed < Duration::from_millis(300));
    let (response, elapsed) = fragmented_request(
        &adapter.request_socket,
        &[b"j/cli"],
        true,
        Duration::from_secs(5),
    )
    .expect("half-closed incomplete request");
    assert!(!response.is_empty() && response != "[]");
    assert!(elapsed < Duration::from_millis(300));

    // Requests larger than the per-iteration read budget accumulate until
    // EAGAIN and remain bounded.
    let long = format!("j/getoption {}", "a".repeat(3000));
    let (response, elapsed) = timed_raw_request(
        &adapter.request_socket,
        long.as_bytes(),
        Duration::from_secs(5),
    )
    .expect("large request");
    assert_eq!(response, "unsupported request");
    assert!(elapsed < Duration::from_millis(500));
    let oversized = vec![b'a'; 5000];
    let (response, elapsed) =
        timed_raw_request(&adapter.request_socket, &oversized, Duration::from_secs(5))
            .expect("oversized request");
    assert_eq!(response, "invalid request");
    assert!(elapsed < Duration::from_millis(500));

    for request in ["j/bogus", "dispatch o.universal_paste extra"] {
        let started = Instant::now();
        let response = adapter.request(request, false);
        let elapsed = started.elapsed();
        assert!(!response.is_empty(), "empty response for {request}");
        assert!(
            elapsed < Duration::from_millis(250),
            "unrecognized request {request} delayed: {elapsed:?}"
        );
    }
    sess.quit();
}

fn spawn_plain_windows(
    sess: &SessionProc,
    count: usize,
    title_prefix: &str,
) -> Vec<WmFixtureClient> {
    let mut windows = Vec::new();
    for index in 0..count {
        let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect window");
        let title = format!("{title_prefix}-{index}-{}", "x".repeat(180));
        client.set_title(&title);
        client.set_app_id("d221.large");
        client
            .commit_solid(COL_A, 320, 240, T)
            .expect("commit large-response window");
        windows.push(client);
    }
    windows
}

#[test]
fn hypr_ipc_large_response_slow_reader_does_not_block_healthy_clients() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d221-large-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));
    let windows = spawn_plain_windows(&sess, 16, "d221-large");
    let full = wait_request(
        &adapter,
        "j/clients",
        |response| response.matches("\"address\":\"0x").count() == windows.len(),
        "all large-response windows visible",
    );
    assert!(
        full.len() > 8_000,
        "expected a large clients response > 8 KiB, got {} bytes",
        full.len()
    );

    let request_socket = adapter.request_socket.clone();
    let slow_reader = thread::spawn(move || {
        let mut stream = UnixStream::connect(&request_socket).expect("connect slow reader");
        set_socket_recv_buffer_size(&stream, 2048).expect("small recv buffer");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("slow reader timeout");
        stream.write_all(b"j/clients").expect("slow write request");
        stream.flush().expect("slow flush request");
        thread::sleep(Duration::from_millis(150));
        let mut out = Vec::new();
        let result = stream.read_to_end(&mut out);
        (result, out)
    });
    thread::sleep(Duration::from_millis(60));
    let started = Instant::now();
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "healthy request delayed by large slow reader: {:?}",
        started.elapsed()
    );
    let started = Instant::now();
    let healthy_clients = adapter.request("j/clients", false);
    assert!(healthy_clients.len() > 8_000);
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "healthy large response delayed by slow reader: {:?}",
        started.elapsed()
    );
    let (result, out) = slow_reader.join().expect("slow reader thread");
    result.expect("slow reader complete response");
    let slow_text = String::from_utf8(out).expect("slow reader utf8");
    assert!(
        slow_text.starts_with('[') && slow_text.len() > 8_000,
        "slow reader response len={}",
        slow_text.len()
    );
    assert_eq!(slow_text.matches("\"address\":\"0x").count(), windows.len());
    sess.quit();
}

#[test]
fn hypr_ipc_request_connection_saturation_rejects_overload_and_recovers() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d223-overload-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));
    let windows = spawn_plain_windows(&sess, 32, "d223-overload");
    let full = wait_request(
        &adapter,
        "j/clients",
        |response| response.matches("\"address\":\"0x").count() == windows.len(),
        "overload windows visible",
    );
    assert!(
        full.len() > 8_000,
        "expected saturated response > 8 KiB, got {} bytes",
        full.len()
    );

    let mut slow = Vec::new();
    for _ in 0..REQUEST_CLIENT_CAPACITY {
        let mut stream =
            UnixStream::connect(&adapter.request_socket).expect("connect saturated reader");
        set_socket_recv_buffer_size(&stream, 2048).expect("small saturated buffer");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("saturated timeout");
        stream.write_all(b"j/clients").expect("saturated write");
        stream.flush().expect("saturated flush");
        slow.push(stream);
    }
    // Read one byte from each response to synchronise on all active slots
    // being genuine slow Writing clients (the response is far larger than the
    // bounded kernel buffers, so none can finish).
    for stream in &mut slow {
        let mut byte = [0u8; 1];
        stream
            .read_exact(&mut byte)
            .expect("saturated response started");
    }
    let started = Instant::now();
    let mut extra = UnixStream::connect(&adapter.request_socket).expect("connect extra request");
    extra
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("extra timeout");
    extra.write_all(b"j/status").expect("extra write");
    extra.flush().expect("extra flush");
    let mut response = String::new();
    extra.read_to_string(&mut response).expect("extra read");
    assert!(
        response == "err overloaded" && started.elapsed() < Duration::from_millis(300),
        "saturated request ceiling must reject explicitly: response={response:?} elapsed={:?}",
        started.elapsed()
    );
    wait_until(
        || {
            fs::read_to_string(&adapter.log_path)
                .unwrap_or_default()
                .contains("event request_overload_rejected")
        },
        T,
        "request overload rejection logged",
    )
    .expect("overload rejection log");

    drop(slow);
    thread::sleep(Duration::from_millis(80));
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    // Recovery under sustained contention: the same adapter serves a full
    // legitimate burst after the stalled clients release their slots.
    let (burst, _) = request_burst(&adapter.request_socket, 80);
    assert_eq!(burst, 80);
    sess.quit();
}

fn request_burst(socket: &Path, count: usize) -> (usize, Duration) {
    let mut streams = Vec::with_capacity(count);
    for _ in 0..count {
        let stream = UnixStream::connect(socket).expect("connect burst request");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("burst read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .expect("burst write timeout");
        streams.push(stream);
    }
    let started = Instant::now();
    for stream in &mut streams {
        stream.write_all(b"j/status").expect("burst write");
        stream.flush().expect("burst flush");
    }
    let mut ok = 0usize;
    for stream in &mut streams {
        let mut out = String::new();
        stream.read_to_string(&mut out).expect("burst read");
        if out == STATUS_JSON {
            ok += 1;
        } else {
            eprintln!("burst request returned unexpected response: {out:?}");
        }
    }
    (ok, started.elapsed())
}

#[test]
fn hypr_ipc_burst_of_80_requests_all_served_within_backlog() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d223-burst-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));

    // 80 legitimate connections are opened before their requests are written,
    // so the kernel listen backlog absorbs the connect burst while the
    // adapter accepts fairly at its bounded per-iteration budget.
    let (ok, elapsed) = request_burst(&adapter.request_socket, 80);
    assert_eq!(ok, 80, "all 80 legitimate burst requests must be served");
    assert!(
        elapsed < Duration::from_secs(3),
        "80-request burst delayed: {elapsed:?}"
    );
    let log = fs::read_to_string(&adapter.log_path).unwrap_or_default();
    assert!(
        !log.contains("event request_overload_rejected") && !log.contains("event request_evicted"),
        "legitimate 80-request burst must not hit overload or eviction:\n{log}"
    );

    let contention = CpuContention::start();
    let (ok, contended_elapsed) = request_burst(&adapter.request_socket, 80);
    drop(contention);
    assert_eq!(ok, 80, "all 80 contended burst requests must be served");
    assert!(
        contended_elapsed < Duration::from_secs(5),
        "contended burst delayed: {contended_elapsed:?}"
    );
    let summary = format!(
        "court=hypr-ipc-burst-d223\nresult=PASS\nbackend=software-headless\nburst=80\nidle_elapsed_us={}\ncontended_elapsed_us={}\nbacklog=256\nactive_ceiling=128\n",
        elapsed.as_micros(),
        contended_elapsed.as_micros()
    );
    write_test_artifact("d223-burst-admission.txt", &summary);
    println!("d223_burst {summary}");
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    sess.quit();
}

#[test]
fn hypr_ipc_stalled_client_admission_deadline_measured_under_cpu_contention() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d223-evict-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));

    let contention = CpuContention::start();
    let mut silent = UnixStream::connect(&adapter.request_socket).expect("connect silent client");
    silent
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("silent read timeout");
    let started = Instant::now();
    let mut probe = [0u8; 16];
    let closed = match silent.read(&mut probe) {
        Ok(0) => true,
        Err(_) => true,
        Ok(n) => panic!("silent client stayed open and sent {n} bytes"),
    };
    let elapsed = started.elapsed();
    drop(contention);
    assert!(closed);
    assert!(
        elapsed >= Duration::from_millis(300),
        "silent client evicted before the measured admission deadline: {elapsed:?}"
    );
    assert!(
        elapsed <= Duration::from_millis(2000),
        "silent client eviction not bounded under CPU contention: {elapsed:?}"
    );
    let log = fs::read_to_string(&adapter.log_path).unwrap_or_default();
    assert!(
        log.contains("event request_stalled_disconnected reason=admission_timeout"),
        "admission timeout marker missing:\n{log}"
    );
    let summary = format!(
        "court=hypr-ipc-eviction-d223\nresult=PASS\nbackend=software-headless\npolicy=empty_silent_client_admission_deadline_500ms\nceiling_policy=oldest_empty_reading_then_oldest_draining\neviction_grace=measured_not_fixed_50ms\nmeasured_contended_ms={}\n",
        elapsed.as_millis()
    );
    write_test_artifact("d223-stalled-eviction.txt", &summary);
    println!("d223_eviction {summary}");
    assert_eq!(adapter.request("j/status", false), STATUS_JSON);
    sess.quit();
}

#[test]
fn hypr_ipc_overlapping_requests_and_own_event_subscription_hold_is_bounded() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d223-hold-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));
    let mut windows = spawn_plain_windows(&sess, 32, "d223-hold");
    let full = wait_request(
        &adapter,
        "j/clients",
        |response| response.matches("\"address\":\"0x").count() == windows.len(),
        "hold windows visible",
    );
    assert!(full.len() > 8_000);
    let mut title_client = windows.remove(0);

    let mut own = EventReader::connect(&adapter.event_socket);
    let mut unrelated =
        EventStreamChild::spawn(&xdg.join("d223-hold-helper"), &adapter.event_socket);
    unrelated.wait_line(|line| line == "EVENT_READY", "EVENT_READY", T);
    title_client.set_title("d223-hold-base");
    own.wait_line(|line| line.starts_with("windowtitlev2>>"), "own base title");
    unrelated.wait_line(
        |line| line.starts_with("windowtitlev2>>"),
        "unrelated base title",
        T,
    );
    own.clear();

    // First overlapping request from this process (large response, unread).
    let mut req1 = UnixStream::connect(&adapter.request_socket).expect("connect request 1");
    set_socket_recv_buffer_size(&req1, 2048).expect("request 1 small buffer");
    req1.set_read_timeout(Some(T)).expect("request 1 timeout");
    req1.set_write_timeout(Some(T))
        .expect("request 1 write timeout");
    req1.write_all(b"j/clients").expect("request 1 write");
    req1.flush().expect("request 1 flush");
    let mut first = [0u8; 1];
    req1.read_exact(&mut first).expect("request 1 response");
    let hold_started = Instant::now();

    thread::sleep(Duration::from_millis(20));
    let event_started = Instant::now();
    title_client.set_title("d223-hold-during");
    let (line, unrelated_received) = unrelated.wait_line(
        |line| line.starts_with("windowtitlev2>>") && line.ends_with(",d223-hold-during"),
        "unrelated title during hold",
        T,
    );
    assert!(line.ends_with(",d223-hold-during"));
    let unrelated_latency = unrelated_received.saturating_duration_since(event_started);
    assert!(
        unrelated_latency < Duration::from_millis(150),
        "unrelated event subscriber delayed during same-peer hold: {unrelated_latency:?}"
    );

    // Second overlapping request before the fixed 250 ms hold deadline.
    let target = hold_started + Duration::from_millis(150);
    let now = Instant::now();
    if target > now {
        thread::sleep(target - now);
    }
    let mut req2 = UnixStream::connect(&adapter.request_socket).expect("connect request 2");
    set_socket_recv_buffer_size(&req2, 2048).expect("request 2 small buffer");
    req2.set_read_timeout(Some(T)).expect("request 2 timeout");
    req2.set_write_timeout(Some(T))
        .expect("request 2 write timeout");
    req2.write_all(b"j/clients").expect("request 2 write");
    req2.flush().expect("request 2 flush");
    let mut second = [0u8; 1];
    req2.read_exact(&mut second).expect("request 2 response");

    let own_line = own.wait_line(
        |line| line.starts_with("windowtitlev2>>") && line.ends_with(",d223-hold-during"),
        "own title after bounded hold",
    );
    assert!(own_line.ends_with(",d223-hold-during"));
    let own_latency = event_started.elapsed();
    assert!(
        own_latency >= Duration::from_millis(80),
        "own event bypassed the active consistency hold: {own_latency:?}"
    );
    assert!(
        own_latency < Duration::from_millis(330),
        "overlapping request extended the fixed consistency hold: {own_latency:?}"
    );
    // Both request responses remain unread/open, so delivery at the fixed
    // deadline was not cleared by consuming a request socket.
    assert!(
        req1.take_error().expect("req1 error").is_none()
            && req2.take_error().expect("req2 error").is_none()
    );
    let summary = format!(
        "court=hypr-ipc-hold-d223\nresult=PASS\nbackend=software-headless\noverlapping_requests=2\nunrelated_latency_us={}\nown_held_latency_us={}\nhold_deadline_ms=250\n",
        unrelated_latency.as_micros(),
        own_latency.as_micros()
    );
    write_test_artifact("d223-hold-overlap.txt", &summary);
    println!("d223_hold {summary}");
    drop(unrelated);
    sess.quit();
}

#[test]
fn hypr_ipc_synchronous_authority_stall_is_observable_and_bounded() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d223-syncstall-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));

    let stopped = StoppedAuthority::stop(&sess);
    let mut stalled = UnixStream::connect(&adapter.request_socket).expect("connect monitors");
    stalled
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("monitors timeout");
    stalled
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("monitors write timeout");
    let monitors_started = Instant::now();
    stalled.write_all(b"j/monitors").expect("write j/monitors");
    stalled.flush().expect("flush j/monitors");
    thread::sleep(Duration::from_millis(300));

    let started = Instant::now();
    let response = adapter.request("j/status", false);
    let unrelated_elapsed = started.elapsed();
    assert_eq!(response, STATUS_JSON);
    assert!(
        unrelated_elapsed >= Duration::from_millis(500),
        "synchronous authority stall must remain observable (not claimed nonblocking): {unrelated_elapsed:?}"
    );
    assert!(
        unrelated_elapsed < Duration::from_millis(3500),
        "synchronous authority stall must stay bounded by CTL_TIMEOUT: {unrelated_elapsed:?}"
    );
    let mut out = Vec::new();
    stalled
        .read_to_end(&mut out)
        .expect("read monitors response");
    let monitors_text = String::from_utf8(out).expect("monitors utf8");
    assert_eq!(monitors_text, "err monitors unavailable");
    let monitors_elapsed = monitors_started.elapsed();
    assert!(
        monitors_elapsed < Duration::from_millis(4000),
        "stalled authority request not bounded: {monitors_elapsed:?}"
    );
    drop(stopped);
    let recovered = wait_request(
        &adapter,
        "j/monitors",
        |response| response.contains("HEADLESS-1"),
        "monitors recovered after authority resume",
    );
    assert!(recovered.starts_with('['));
    let summary = format!(
        "court=hypr-ipc-sync-authority-stall-d223\nresult=PASS\nbackend=software-headless\nctl_timeout_ms=2000\nmonitors_request_elapsed_ms={}\nunrelated_status_elapsed_ms={}\nlimitation=synchronous_fetch_snapshot_and_ctl_request_bounded\n",
        monitors_elapsed.as_millis(),
        unrelated_elapsed.as_millis()
    );
    write_test_artifact("d223-authority-stall.txt", &summary);
    println!("d223_authority_stall {summary}");
    sess.quit();
}

#[test]
fn hypr_ipc_event_subscriber_ceiling_and_queue_saturation_recover() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d221-eventsat-{}", std::process::id());
    let adapter = AdapterProc::spawn_with_interval(&sess, &xdg, &signature, Some(20));
    let mut fast = EventReader::connect(&adapter.event_socket);
    let slow = EventReader::connect(&adapter.event_socket);
    set_socket_recv_buffer_size(&slow.stream, 2048).expect("slow event recv buffer");
    let mut dummies = Vec::new();
    for _ in 0..6 {
        let reader = EventReader::connect(&adapter.event_socket);
        set_socket_recv_buffer_size(&reader.stream, 2048).expect("dummy event buffer");
        dummies.push(reader);
    }
    wait_until(
        || {
            fs::read_to_string(&adapter.log_path)
                .unwrap_or_default()
                .matches("event event_client count=8")
                .count()
                > 0
        },
        T,
        "eight event subscribers accepted",
    )
    .expect("eight event subscribers");

    let mut extra =
        UnixStream::connect(&adapter.event_socket).expect("connect extra event subscriber");
    extra
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("extra event read timeout");
    let mut probe = [0u8; 8];
    match extra.read(&mut probe) {
        Ok(0) => {}
        Err(_) => {}
        Ok(n) => panic!("ninth event subscriber was not rejected: {n} bytes"),
    }
    wait_until(
        || {
            fs::read_to_string(&adapter.log_path)
                .unwrap_or_default()
                .contains("event event_client_rejected reason=ceiling")
        },
        T,
        "event subscriber ceiling rejection logged",
    )
    .expect("event ceiling rejection");

    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("d221-sat-base");
    client.set_app_id("d221.sat");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit saturation client");
    fast.wait_line(|line| line.starts_with("openwindow>>"), "openwindow");
    fast.clear();

    let suffix = "s".repeat(123);
    for index in 0..2100u32 {
        let title = format!("{index:04}-{suffix}");
        client.set_title(&title);
        let expected_prefix = "windowtitlev2>>";
        fast.wait_line(
            |line| line.starts_with(expected_prefix),
            "fast subscriber title event",
        );
        if index % 50 == 49
            && fs::read_to_string(&adapter.log_path)
                .unwrap_or_default()
                .contains("event event_client_dropped reason=queue_full")
        {
            break;
        }
    }
    wait_until(
        || {
            fs::read_to_string(&adapter.log_path)
                .unwrap_or_default()
                .contains("event event_client_dropped reason=queue_full")
        },
        T,
        "slow event subscriber dropped on bounded queue saturation",
    )
    .expect("event queue saturation drop");
    drop(slow);
    drop(dummies);
    thread::sleep(Duration::from_millis(40));

    let mut recovered = EventReader::connect(&adapter.event_socket);
    thread::sleep(Duration::from_millis(40));
    client.set_title("d221-sat-recovered");
    recovered.wait_line(
        |line| line.starts_with("windowtitlev2>>"),
        "recovered event subscriber",
    );
    fast.wait_line(
        |line| line.starts_with("windowtitlev2>>"),
        "fast event subscriber continues after saturation",
    );
    sess.quit();
}

#[test]
fn hypr_ipc_plain_queries_plugin_locked_and_extended_dispatch() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-d240-{}", std::process::id());
    let mut adapter = AdapterProc::spawn(&sess, &xdg, &signature);

    let monitors = adapter.request("monitors", false);
    assert!(monitors.starts_with("Monitor HEADLESS-1 (ID 0):\n"));
    assert!(monitors.contains("\t320x240@60.00000 at 0x0\n"));
    assert!(monitors.contains("\tfocused: yes\n"));
    assert!(adapter
        .request("monitors all", false)
        .contains("\t320x240@60.00000 at 0x0\n"));
    let devices = adapter.request("devices", false);
    assert!(devices.contains("\t\t\tactive keymap:"), "{devices:?}");
    assert_eq!(adapter.request("plugin list -j", false), "[]");
    assert_eq!(adapter.request("plugin list", false), "no plugins loaded");
    assert_eq!(adapter.request("locked", false), "false");
    assert_eq!(adapter.request("j/locked", false), "{\"locked\":false}");
    assert_eq!(adapter.request("activewindow", false), "Invalid\n");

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
    let id = wins[0].id;
    let addr = format!("0x{id:x}");
    wait_request_contains(
        &adapter,
        "j/activewindow",
        &format!("\"address\":\"{addr}\""),
        "alpha focused",
    );
    let plain = adapter.request("activewindow", false);
    assert!(
        plain.starts_with(&format!("Window {id:x} -> alpha-title:\n")),
        "{plain:?}"
    );
    assert!(plain.contains("\tpid: "), "{plain:?}");

    let maximize = format!(
        "hl.dsp.window.fullscreen({{ mode = \"maximized\", action = \"toggle\", window = \"address:{addr}\" }})"
    );
    assert_eq!(adapter.dispatch(&maximize), "ok");
    wait_request_contains(&adapter, "j/clients", "\"fullscreen\":1", "maximized");
    assert_eq!(adapter.dispatch(&maximize), "ok");
    wait_request_contains(&adapter, "j/clients", "\"fullscreen\":0", "unmaximized");

    let marker = format!("/tmp/pikes-d240-exec-{}", std::process::id());
    let _ = fs::remove_file(&marker);
    let command = format!("printf ok > {marker}");
    assert_eq!(
        adapter.dispatch(&format!("hl.dsp.exec_cmd(\"{command}\")")),
        "ok"
    );
    wait_until(
        || fs::read_to_string(&marker).is_ok_and(|text| text == "ok"),
        T,
        "exec_cmd real effect",
    )
    .expect("exec_cmd marker");
    let _ = fs::remove_file(&marker);

    assert_eq!(adapter.dispatch("o.workspaces.focus(2)"), "ok");
    wait_workspace(&sess, "2", "single-argument o.workspaces.focus");
    assert_eq!(adapter.dispatch("workspace 1"), "ok");
    wait_workspace(&sess, "1", "legacy workspace dispatch");
    assert_eq!(
        adapter.dispatch(&format!("focuswindow address:{addr}")),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| focused_id(map, windows) == Some(id),
        "legacy focuswindow",
    );

    adapter.kill();
    sess.quit();
}

#[test]
fn hypr_ipc_workspace_move_relative_and_single_output_replay() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-q98-{}", std::process::id());
    let mut adapter = AdapterProc::spawn(&sess, &xdg, &signature);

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

    assert_eq!(adapter.dispatch("o.workspaces.move_window(2)"), "ok");
    wait_workspace(&sess, "2", "move_window follow switches workspace 2");
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "2")
                && windows
                    .iter()
                    .any(|window| window.id == id_a && window.workspace == 2 && window.visible)
        },
        "window moved following to workspace 2",
    );
    assert_eq!(adapter.dispatch("o.workspaces.move_window(1, false)"), "ok");
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "2")
                && windows
                    .iter()
                    .any(|window| window.id == id_a && window.workspace == 1 && !window.visible)
        },
        "window moved silently to workspace 1",
    );

    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"m-1\" })"),
        "ok"
    );
    wait_workspace(&sess, "1", "m-1 switches to workspace 1");
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"m+1\" })"),
        "ok"
    );
    wait_workspace(&sess, "2", "m+1 switches to workspace 2");
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"previous_per_monitor\" })"),
        "ok"
    );
    wait_workspace(&sess, "1", "previous_per_monitor returns to workspace 1");

    for expression in [
        "hl.dsp.focus({ monitor = \"+1\" })",
        "hl.dsp.focus({ monitor = \"-1\" })",
        "o.workspaces.move_to_monitor(\"l\")",
        "o.workspaces.move_to_monitor(\"r\")",
        "o.workspaces.move_to_monitor(\"u\")",
        "o.workspaces.move_to_monitor(\"d\")",
        "o.workspaces.move_window_to_monitor(\"l\")",
        "o.workspaces.move_window_to_monitor(\"r\")",
        "o.workspaces.move_window_to_monitor(\"u\")",
        "o.workspaces.move_window_to_monitor(\"d\")",
    ] {
        assert_eq!(
            adapter.dispatch(expression),
            "ok",
            "single-output identity dispatch {expression:?}"
        );
    }
    wait_workspace(&sess, "1", "single-output identity leaves workspace 1");
    adapter.kill();
    sess.quit();
}

#[test]
fn hypr_ipc_relative_workspace_selectors_focus_and_move() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-relative-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);

    let mut alpha = WmFixtureClient::connect(&sess.socket_path, true).expect("connect alpha");
    alpha.set_title("alpha-title");
    alpha.set_app_id("pikes.alpha");
    alpha
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible && windows[0].workspace == 1,
        "one mapped window on workspace 1",
    );
    let id_a = wins[0].id;
    let addr = format!("0x{id_a:x}");

    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"r-1\" })"),
        "ok"
    );
    wait_workspace(&sess, "10", "r-1 wraps focus from workspace 1 to 10");
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"r+1\" })"),
        "ok"
    );
    wait_workspace(&sess, "1", "r+1 wraps focus from workspace 10 to 1");
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"m+1\" })"),
        "ok"
    );
    wait_workspace(&sess, "2", "m+1 switches focus to workspace 2");
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"m-1\" })"),
        "ok"
    );
    wait_workspace(&sess, "1", "m-1 switches focus back to workspace 1");

    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"r-1\", follow = false, window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "1")
                && windows
                    .iter()
                    .any(|window| window.id == id_a && window.workspace == 10 && !window.visible)
        },
        "window moved r-1 to wrapped workspace 10 without following",
    );

    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"10\" })"),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "10")
                && windows
                    .iter()
                    .any(|window| window.id == id_a && window.workspace == 10 && window.visible)
        },
        "focus workspace 10 with alpha visible",
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"r+1\", follow = false, window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "10")
                && windows
                    .iter()
                    .any(|window| window.id == id_a && window.workspace == 1 && !window.visible)
        },
        "window moved r+1 to wrapped workspace 1 without following",
    );

    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"r-1\", window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| {
            map.get("workspace").is_some_and(|value| value == "9")
                && windows
                    .iter()
                    .any(|window| window.id == id_a && window.workspace == 9 && window.visible)
        },
        "window moved r-1 following to workspace 9",
    );

    drop(alpha);
    sess.quit();
}

#[test]
fn hypr_ipc_dispatch_exit_quits_real_authority() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-exit-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);

    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("exit-title");
    client.set_app_id("pikes.exit");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit window");
    wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "one mapped window before exit",
    );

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
    wait_request_contains(&adapter, "j/locked", "true", "adapter locked state");

    assert_eq!(adapter.dispatch("hl.dsp.exit()"), "err locked");
    assert!(
        sess.is_running(),
        "locked exit dispatch must leave the authority alive"
    );
    assert!(sess.ctl("omarchy-state").starts_with("ok\n"));

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |status| {
            status
                .get("lock_phase")
                .is_some_and(|value| value == "unlocked")
        },
        T,
        "session unlocked",
    );
    wait_request_contains(&adapter, "j/locked", "false", "adapter unlocked state");

    assert_eq!(adapter.dispatch("hl.dsp.exit()"), "ok");
    sess.wait_exit_success(T, "hl.dsp.exit() quits real authority");
    assert!(
        !sess.runtime_dir.join("ready").exists(),
        "ready marker removed"
    );
    assert!(
        !sess.runtime_dir.join("ctl.sock").exists(),
        "authority ctl socket removed"
    );
    assert!(
        !sess.socket_path.exists(),
        "authority wayland socket removed"
    );
    assert!(
        try_raw_request(&sess.runtime_dir.join("ctl.sock"), b"omarchy-state", true).is_err(),
        "exited authority control socket must refuse connections"
    );
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"1\" })"),
        "authority unavailable"
    );
    drop(client);
}

#[test]
fn hypr_ipc_exact_stock_shell_launcher_dispatch_marks_locker_launcher_role() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let stub_dir = xdg.join("stub-bin");
    fs::create_dir_all(&stub_dir).expect("create launcher stub dir");
    let stub = stub_dir.join("omarchy-launch-shell");
    fs::write(&stub, "#!/bin/sh\nexec sleep 30\n").expect("write launcher stub");
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod launcher stub");
    let path = format!(
        "{}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        stub_dir.display()
    );
    assert!(sess.session_env("PATH", &path).starts_with("ok env"));
    let signature = format!("hypr-d226-{}", std::process::id());
    let mut adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let rejected = adapter.dispatch("hl.dsp.exec_cmd(\"command\", { opacity = \"1 1\" })");
    assert!(
        rejected != "ok" && !rejected.starts_with("ok"),
        "unsupported exec_cmd options must stay refused: {rejected:?}"
    );
    assert!(!Path::new("/tmp/pikes-hypr-pwned").exists());
    assert_eq!(
        adapter.dispatch("hl.dsp.exec_cmd(\"omarchy-launch-shell\")"),
        "ok"
    );
    let st = sess.wait_status(
        |s| {
            s.get("session_locker_group")
                .is_some_and(|group| group.parse::<u32>().is_ok())
                && s.get("session_exec_live") == Some(&"1".to_string())
        },
        T,
        "hypr exact launcher dispatch marks locker-launcher role",
    );
    let group: u32 = st["session_locker_group"]
        .parse()
        .expect("marked group pid");
    assert!(group > 1);
    let busy = adapter.dispatch("hl.dsp.exec_cmd(\"omarchy-launch-shell\")");
    assert!(
        busy != "ok" && !busy.starts_with("ok"),
        "second live marked launcher must be refused: {busy:?}"
    );
    assert!(
        busy.contains("role_busy"),
        "unexpected busy error: {busy:?}"
    );
    adapter.kill();
    sess.quit();
    wait_until(
        || !Path::new(&format!("/proc/{group}")).exists(),
        T,
        "hypr marked launcher child reaped",
    )
    .expect("hypr marked launcher child reaped");
}

fn fake_authority_state(output: &str) -> String {
    format!(
        "ok\nv=1\nsession_id=0123456789abcdef\npid=1000\nwl_socket=wayland-0\nsession_time=1700000000\noutput_name={output}\noutput_width=320\noutput_height=240\noutput_scale=1\nwm=1\nworkspace=1\nworkspace_count=1\nworkspace_entry=1,1,0\nfocus_key=-\nfocus_app_hex=\nfocus_title_hex=\npointer_x=-1\npointer_y=-1\nlocked=0\nlock_phase=unlocked\ndpms_status=1\nbackend=error\nwm_layout=dwindle\nwm_gaps_in=0\nwm_gaps_out=0\nwm_border_size=0\ndecoration_rounding=0\nanimations_enabled=0\ndecoration_blur=0\ndecoration_shadow=0\nmisc_disable_autoreload=1\ndebug_suppress_errors=0\nkeymap_layout=us\nkeymap_variant=\nusable_area=0,0,320,240\nwindows_total=0\nwindows_emitted=0\ntruncated=0\nend\n"
    )
}

fn selector_authority_state(locked: bool) -> String {
    let app_a = hex_lower(b"chrome-example.com__default");
    let title_a = hex_lower(b"Portal");
    let app_b = hex_lower(b"kitty");
    let title_b = hex_lower(b"Terminal");
    let app_c = hex_lower(b"other");
    let title_c = hex_lower(b"Other");
    format!(
        "ok\nv=1\nsession_id=0123456789abcdef\npid=1000\nwl_socket=wayland-0\nsession_time=1700000000\noutput_name=HEADLESS-1\noutput_width=320\noutput_height=240\noutput_scale=1\nwm=1\nworkspace=1\nworkspace_count=1\nworkspace_entry=1,1,3\nfocus_key=1:11\nfocus_app_hex=\nfocus_title_hex=\npointer_x=-1\npointer_y=-1\nlocked={}\nlock_phase={}\ndpms_status=1\nbackend=error\nwm_layout=dwindle\nwm_gaps_in=0\nwm_gaps_out=0\nwm_border_size=0\ndecoration_rounding=0\nanimations_enabled=0\ndecoration_blur=0\ndecoration_shadow=0\nmisc_disable_autoreload=1\ndebug_suppress_errors=0\nkeymap_layout=us\nkeymap_variant=\nusable_area=0,0,320,240\nwindow=1:10,1,0,0,160,240,0,1,{app_a},{title_a}\nwindow_meta=1:10,26,0,0,0\nwindow_tags=1:10,portal\nwindow_pin=1:10,0\nwindow_pid=1:10,77\nwindow=1:11,1,0,0,160,240,1,1,{app_b},{title_b}\nwindow_meta=1:11,27,1,0,0\nwindow_tags=1:11,terminal*\nwindow_pin=1:11,0\nwindow_pid=1:11,78\nwindow=1:12,1,0,0,160,240,0,1,{app_c},{title_c}\nwindow_meta=1:12,28,0,0,0\nwindow_pin=1:12,0\nwindow_pid=1:12,79\nwindows_total=3\nwindows_emitted=3\ntruncated=0\nend\n",
        u8::from(locked),
        if locked { "locked" } else { "unlocked" },
    )
}

/// Full bounded window set (authority `MAX_LAYERS` / adapter `MAX_WINDOWS`):
/// 32 windows with ids 1..=32 on workspace 1, window 1 focused.
fn full_window_set_authority_state(locked: bool) -> String {
    let app = hex_lower(b"close-all");
    let title = hex_lower(b"Close All");
    let mut state = format!(
        "ok\nv=1\nsession_id=0123456789abcdef\npid=1000\nwl_socket=wayland-0\nsession_time=1700000000\noutput_name=HEADLESS-1\noutput_width=320\noutput_height=240\noutput_scale=1\nwm=1\nworkspace=1\nworkspace_count=1\nworkspace_entry=1,1,32\nfocus_key=1:1\nfocus_app_hex=\nfocus_title_hex=\npointer_x=-1\npointer_y=-1\nlocked={}\nlock_phase={}\ndpms_status=1\nbackend=error\nwm_layout=dwindle\nwm_gaps_in=0\nwm_gaps_out=0\nwm_border_size=0\ndecoration_rounding=0\nanimations_enabled=0\ndecoration_blur=0\ndecoration_shadow=0\nmisc_disable_autoreload=1\ndebug_suppress_errors=0\nkeymap_layout=us\nkeymap_variant=\nusable_area=0,0,320,240\n",
        u8::from(locked),
        if locked { "locked" } else { "unlocked" },
    );
    for id in 1..=32u64 {
        let focused = u8::from(id == 1);
        let pid = id + 100;
        state.push_str(&format!(
            "window=1:{id},1,0,0,160,240,{focused},1,{app},{title}\nwindow_meta=1:{id},{id},0,0,0\nwindow_pid=1:{id},{pid}\n"
        ));
    }
    state.push_str("windows_total=32\nwindows_emitted=32\ntruncated=0\nend\n");
    state
}

fn spawn_recording_authority(
    runtime_dir: &Path,
    locked: bool,
) -> (
    Arc<AtomicBool>,
    Arc<Mutex<Vec<String>>>,
    thread::JoinHandle<()>,
) {
    spawn_recording_authority_with_state(runtime_dir, locked, fake_authority_state("HEADLESS-1"))
}

fn spawn_recording_authority_with_state(
    runtime_dir: &Path,
    locked: bool,
    state: String,
) -> (
    Arc<AtomicBool>,
    Arc<Mutex<Vec<String>>>,
    thread::JoinHandle<()>,
) {
    let listener = UnixListener::bind(runtime_dir.join("ctl.sock")).expect("bind fake ctl.sock");
    listener
        .set_nonblocking(true)
        .expect("nonblocking fake ctl listener");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let requests_thread = requests.clone();
    let handle = thread::spawn(move || {
        while !stop_thread.load(Ordering::Relaxed) {
            let (mut stream, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(_) => break,
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
            let mut request = String::new();
            let _ = BufReader::new(&stream).read_line(&mut request);
            let request = request.trim_end().to_string();
            requests_thread
                .lock()
                .expect("record fake request")
                .push(request.clone());
            let state = state.clone();
            let state = if locked {
                state.replace(
                    "locked=0\nlock_phase=unlocked",
                    "locked=1\nlock_phase=locked",
                )
            } else {
                state
            };
            let response =
                if request.starts_with("omarchy-state") || request.starts_with("omarchy-watch") {
                    state
                } else if request.starts_with("session-identity") {
                    "ok identity\n".to_string()
                } else if request == "omarchy-end-interaction" {
                    "ok wm-end-interaction\n".to_string()
                } else if request.starts_with("omarchy-") {
                    "ok\n".to_string()
                } else {
                    "err unknown command\n".to_string()
                };
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.shutdown(Shutdown::Both);
        }
    });
    (stop, requests, handle)
}

#[test]
fn hypr_ipc_status_reports_pinned_fields_and_truthful_backend() {
    // Real software-headless authority: omarchy-state reports backend=error and
    // both adapter status forms match pinned Hyprland 0.57.2 getStatus fields.
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let state = sess.ctl("omarchy-state");
    assert!(state.contains("backend=error\n"), "omarchy-state={state}");
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-status-{}", std::process::id());
    let mut adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    assert_eq!(
        adapter.request("j/status", false),
        "{\"configProvider\":\"lua\",\"backend\":\"error\"}"
    );
    assert_eq!(
        adapter.request("status", false),
        "configProvider: lua\nbackend: error\n"
    );
    adapter.kill();

    // A nested parent-Wayland presenter snapshot reports backend=wayland.
    let runtime =
        std::env::temp_dir().join(format!("pikes-hypr-status-nested-{}", std::process::id()));
    let _ = fs::remove_dir_all(&runtime);
    fs::create_dir_all(&runtime).expect("create fake authority runtime");
    let state = fake_authority_state("HEADLESS-1").replace("backend=error", "backend=wayland");
    let (stop, _requests, handle) = spawn_recording_authority_with_state(&runtime, false, state);
    let xdg = runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create fake xdg dir");
    let signature = format!("hypr-status-nested-{}", std::process::id());
    let mut adapter = AdapterProc::spawn_in_expecting(
        &runtime,
        &xdg,
        &signature,
        Some(20),
        "{\"configProvider\":\"lua\",\"backend\":\"wayland\"}",
    );
    assert_eq!(
        adapter.request("j/status", false),
        "{\"configProvider\":\"lua\",\"backend\":\"wayland\"}"
    );
    assert_eq!(
        adapter.request("status", false),
        "configProvider: lua\nbackend: wayland\n"
    );
    adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&runtime);
}

#[test]
fn hypr_ipc_fieldless_window_drag_and_resize_dispatch_end_interaction() {
    let runtime =
        std::env::temp_dir().join(format!("pikes-hypr-end-interaction-{}", std::process::id()));
    let _ = fs::remove_dir_all(&runtime);
    fs::create_dir_all(&runtime).expect("create fake authority runtime");
    let (stop, requests, handle) = spawn_recording_authority(&runtime, false);
    let xdg = runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create fake xdg dir");
    let signature = format!("hypr-end-interaction-{}", std::process::id());
    let mut adapter = AdapterProc::spawn_in(&runtime, &xdg, &signature, Some(20));
    for (expression, expected) in [
        ("hl.dsp.window.drag()", "ok"),
        ("hl.dsp.window.resize()", "ok"),
    ] {
        assert_eq!(adapter.dispatch(expression), expected, "{expression}");
    }
    for expression in [
        "hl.dsp.window.drag({})",
        "hl.dsp.window.drag({ window = \"address:0x1a\" })",
        "hl.dsp.window.resize({})",
    ] {
        let response = adapter.dispatch(expression);
        assert!(
            response != "ok" && !response.starts_with("ok"),
            "{expression:?} must be rejected: {response:?}"
        );
    }
    let end_count = requests
        .lock()
        .expect("recorded requests")
        .iter()
        .filter(|request| request.as_str() == "omarchy-end-interaction")
        .count();
    assert_eq!(end_count, 2, "two fieldless dispatches reach authority");
    adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&runtime);
}

#[test]
fn hypr_ipc_locked_fieldless_window_drag_and_resize_reject_without_authority_call() {
    let runtime = std::env::temp_dir().join(format!(
        "pikes-hypr-end-interaction-locked-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&runtime);
    fs::create_dir_all(&runtime).expect("create fake authority runtime");
    let (stop, requests, handle) = spawn_recording_authority(&runtime, true);
    let xdg = runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create fake xdg dir");
    let signature = format!("hypr-end-interaction-locked-{}", std::process::id());
    let mut adapter = AdapterProc::spawn_in(&runtime, &xdg, &signature, Some(20));
    wait_until(
        || adapter.request("j/locked", false) == "{\"locked\":true}",
        T,
        "locked fake snapshot",
    )
    .expect("adapter observed locked fake snapshot");
    for expression in ["hl.dsp.window.drag()", "hl.dsp.window.resize()"] {
        assert_eq!(adapter.dispatch(expression), "err locked", "{expression}");
    }
    assert!(
        requests
            .lock()
            .expect("recorded requests")
            .iter()
            .all(|request| request.as_str() != "omarchy-end-interaction"),
        "locked dispatch must not call the authority"
    );
    adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&runtime);
}

fn recorded_command_count(requests: &Arc<Mutex<Vec<String>>>) -> usize {
    requests
        .lock()
        .expect("recorded requests")
        .iter()
        .filter(|request| {
            request.starts_with("omarchy-")
                && !request.starts_with("omarchy-state")
                && !request.starts_with("omarchy-watch")
        })
        .count()
}

fn wait_recorded(requests: &Arc<Mutex<Vec<String>>>, expected: &str) {
    let expected = expected.to_string();
    wait_until(
        || {
            requests
                .lock()
                .expect("recorded requests")
                .iter()
                .any(|request| request == &expected)
        },
        T,
        "recorded authority request",
    )
    .unwrap_or_else(|_| panic!("missing recorded authority request {expected}"));
}

#[test]
fn hypr_ipc_window_selectors_dispatch_to_matched_window() {
    let runtime = std::env::temp_dir().join(format!("pikes-hypr-selectors-{}", std::process::id()));
    let _ = fs::remove_dir_all(&runtime);
    fs::create_dir_all(&runtime).expect("create fake authority runtime");
    let (stop, requests, handle) =
        spawn_recording_authority_with_state(&runtime, false, selector_authority_state(false));
    let xdg = runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create fake xdg dir");
    let signature = format!("hypr-selectors-{}", std::process::id());
    let mut adapter = AdapterProc::spawn_in(&runtime, &xdg, &signature, Some(20));
    wait_request_contains(
        &adapter,
        "j/clients",
        "\"address\":\"0x1a\"",
        "selector snapshot windows",
    );
    for (expression, expected) in [
        (
            "hl.dsp.window.close({ window = \"pid:77\" })",
            "omarchy-close-window 26",
        ),
        (
            "hl.dsp.window.close({ window = \"class:^chrome-example[.]com__.*$\" })",
            "omarchy-close-window 26",
        ),
        (
            "hl.dsp.focus({ window = \"tag:terminal.*\" })",
            "omarchy-focus-window 27",
        ),
        (
            "hl.dsp.window.move({ workspace = \"1\", window = \"class:^kitty$\" })",
            "omarchy-move-window 27 1 follow",
        ),
        (
            "hl.dsp.window.close({ window = \"floating\" })",
            "omarchy-close-window 27",
        ),
        (
            "hl.dsp.window.close({ window = \"tiled\" })",
            "omarchy-close-window 26",
        ),
        (
            "hl.dsp.window.close({ window = \"active\" })",
            "omarchy-close-window 27",
        ),
    ] {
        assert_eq!(adapter.dispatch(expression), "ok", "{expression}");
        wait_recorded(&requests, expected);
    }
    let before = recorded_command_count(&requests);
    for expression in [
        "hl.dsp.window.close({ window = \"pid:999\" })",
        "hl.dsp.window.close({ window = \"class:^missing$\" })",
        "hl.dsp.window.close({ window = \"stableid:1a\" })",
        "hl.dsp.window.close({ window = \"class:a{2}\" })",
        "hl.dsp.focus({ window = \"class:kit\" })",
    ] {
        let response = adapter.dispatch(expression);
        assert!(
            response != "ok" && !response.starts_with("ok"),
            "{expression:?} must be rejected: {response:?}"
        );
    }
    assert_eq!(
        recorded_command_count(&requests),
        before,
        "rejected selectors must not send authority commands"
    );
    let log = fs::read_to_string(&adapter.log_path).expect("adapter log");
    assert!(
        !log.contains("chrome-example") && !log.contains("pid:77") && !log.contains("tag:"),
        "adapter log must not leak selectors: {log}"
    );
    adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&runtime);
}

#[test]
fn hypr_ipc_locked_window_selector_rejects_without_authority_call() {
    let runtime = std::env::temp_dir().join(format!(
        "pikes-hypr-selectors-locked-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&runtime);
    fs::create_dir_all(&runtime).expect("create fake authority runtime");
    let (stop, requests, handle) =
        spawn_recording_authority_with_state(&runtime, true, selector_authority_state(true));
    let xdg = runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create fake xdg dir");
    let signature = format!("hypr-selectors-locked-{}", std::process::id());
    let mut adapter = AdapterProc::spawn_in(&runtime, &xdg, &signature, Some(20));
    wait_request(
        &adapter,
        "j/locked",
        |response| response == "{\"locked\":true}",
        "locked selector snapshot",
    );
    wait_request_contains(
        &adapter,
        "j/clients",
        "\"address\":\"0x1a\"",
        "locked selector windows",
    );
    let before = recorded_command_count(&requests);
    for expression in [
        "hl.dsp.window.close({ window = \"pid:77\" })",
        "hl.dsp.window.close({ window = \"class:^chrome-example[.]com__.*$\" })",
        "hl.dsp.focus({ window = \"tag:terminal.*\" })",
        "hl.dsp.window.close({ window = \"class:^missing$\" })",
    ] {
        assert_eq!(adapter.dispatch(expression), "err locked", "{expression}");
    }
    assert_eq!(
        recorded_command_count(&requests),
        before,
        "locked selector dispatch must not call the authority"
    );
    adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&runtime);
}

#[test]
fn hypr_ipc_close_all_batch_covers_full_bounded_window_set() {
    // The bounded window set is 32 (authority `MAX_LAYERS`, adapter
    // `state::MAX_WINDOWS` caps `j/clients`), so the stock close-all batch has
    // at most 32 `dispatch hl.dsp.window.close` chunks.
    const WINDOWS: usize = 32;
    let runtime = std::env::temp_dir().join(format!("pikes-hypr-close-all-{}", std::process::id()));
    let _ = fs::remove_dir_all(&runtime);
    fs::create_dir_all(&runtime).expect("create fake authority runtime");
    let (stop, requests, handle) = spawn_recording_authority_with_state(
        &runtime,
        false,
        full_window_set_authority_state(false),
    );
    let xdg = runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create fake xdg dir");
    let signature = format!("hypr-close-all-{}", std::process::id());
    let mut adapter = AdapterProc::spawn_in(&runtime, &xdg, &signature, Some(20));
    let shim_link = create_hyprctl_symlink(&xdg);
    let shim_work = create_shim_workdir(&xdg);

    // Build the batch exactly like omarchy-hyprland-window-close-all: one
    // `dispatch hl.dsp.window.close({ window = "address:<addr>" })` per
    // non-empty address in `hyprctl clients -j`, joined with ` ; `.
    let clients = wait_request_contains(
        &adapter,
        "j/clients",
        "\"address\":\"0x20\"",
        "close-all full bounded window snapshot",
    );
    let mut addresses = Vec::new();
    let mut rest = clients.as_str();
    while let Some(start) = rest.find("\"address\":\"0x") {
        let after = &rest[start + "\"address\":\"".len()..];
        let end = after.find('"').expect("address terminator");
        addresses.push(after[..end].to_string());
        rest = &after[end..];
    }
    addresses.sort();
    addresses.dedup();
    assert_eq!(
        addresses.len(),
        WINDOWS,
        "bounded j/clients window set: {clients}"
    );
    let batch = addresses
        .iter()
        .map(|address| {
            format!("dispatch hl.dsp.window.close({{ window = \"address:{address}\" }})")
        })
        .collect::<Vec<_>>()
        .join(" ; ");
    let (ok, stdout, stderr) = run_shim(
        &shim_link,
        &shim_work,
        &["--batch", &batch],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "close-all batch failed: stderr={stderr:?}");
    assert!(stderr.is_empty(), "close-all batch stderr={stderr:?}");
    assert_eq!(
        stdout,
        "ok\n".repeat(WINDOWS),
        "one ok line per close-all chunk"
    );
    let recorded = requests.lock().expect("recorded requests").clone();
    for id in 1..=WINDOWS {
        let expected = format!("omarchy-close-window {id}");
        assert!(
            recorded.iter().any(|request| request == &expected),
            "missing recorded {expected}: {recorded:?}"
        );
    }
    assert_eq!(
        recorded_command_count(&requests),
        WINDOWS,
        "one authority close command per reported window"
    );
    adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&runtime);

    // The same 32-chunk batch while locked exits zero with 32 per-command
    // error lines and sends no authority mutation.
    let locked_runtime = std::env::temp_dir().join(format!(
        "pikes-hypr-close-all-locked-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&locked_runtime);
    fs::create_dir_all(&locked_runtime).expect("create locked fake authority runtime");
    let (stop, locked_requests, handle) = spawn_recording_authority_with_state(
        &locked_runtime,
        true,
        full_window_set_authority_state(true),
    );
    let locked_xdg = locked_runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&locked_xdg)
        .expect("create locked fake xdg dir");
    let locked_signature = format!("hypr-close-all-locked-{}", std::process::id());
    let mut locked_adapter =
        AdapterProc::spawn_in(&locked_runtime, &locked_xdg, &locked_signature, Some(20));
    wait_request(
        &locked_adapter,
        "j/locked",
        |response| response == "{\"locked\":true}",
        "locked close-all snapshot",
    );
    wait_request_contains(
        &locked_adapter,
        "j/clients",
        "\"address\":\"0x20\"",
        "locked close-all windows",
    );
    let locked_link = create_hyprctl_symlink(&locked_xdg);
    let locked_work = create_shim_workdir(&locked_xdg);
    let (ok, stdout, stderr) = run_shim(
        &locked_link,
        &locked_work,
        &["--batch", &batch],
        Some(&locked_xdg),
        Some(&locked_signature),
    );
    assert!(
        ok,
        "locked close-all batch exits zero with per-command errors"
    );
    assert!(
        stderr.is_empty(),
        "locked close-all batch stderr={stderr:?}"
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines.len(),
        WINDOWS,
        "one line per locked close-all chunk: {stdout:?}"
    );
    assert!(
        lines.iter().all(|line| *line == "err locked"),
        "locked close-all lines: {stdout:?}"
    );
    assert_eq!(
        recorded_command_count(&locked_requests),
        0,
        "locked close-all must not mutate authority state"
    );
    locked_adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&locked_runtime);
}

#[test]
fn hypr_ipc_class_selector_controls_intended_real_window() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-class-selector-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let mut portal = WmFixtureClient::connect(&sess.socket_path, true).expect("connect portal");
    portal.set_title("portal-title");
    portal.set_app_id("chrome-example.com__default");
    portal
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit portal");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "portal mapped",
    );
    let id_portal = wins[0].id;
    let mut other = WmFixtureClient::connect(&sess.socket_path, true).expect("connect other");
    other.set_title("other-title");
    other.set_app_id("chrome-exampleXcom__default");
    other
        .commit_solid(COL_B, 320, 240, T)
        .expect("commit other");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 2 && windows.iter().all(|window| window.visible),
        "two real class windows",
    );
    let id_other = wins
        .iter()
        .find(|window| window.id != id_portal)
        .expect("other window id")
        .id;
    wait_request_contains(
        &adapter,
        "j/clients",
        "\"class\":\"chrome-example.com__default\"",
        "adapter sees portal class",
    );
    wait_request_contains(
        &adapter,
        "j/clients",
        "\"class\":\"chrome-exampleXcom__default\"",
        "adapter sees other class",
    );
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.tag({{ tag = \"+portal\", window = \"address:0x{id_other:x}\" }})"
        )),
        "ok"
    );
    wait_request_contains(
        &adapter,
        "j/clients",
        "\"tags\":[\"portal\"]",
        "other window tagged",
    );
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ window = \"tag:portal\" })"),
        "ok"
    );
    wait_authority(
        &sess,
        |map, windows| focused_id(map, windows) == Some(id_other),
        "tag selector focuses other window",
    );
    assert_eq!(
        adapter.dispatch("hl.dsp.window.close({ window = \"class:^chrome-example[.]com__.*$\" })"),
        "ok"
    );
    portal.wait_close(T).expect("portal receives close");
    assert_eq!(portal.close_count(), 1);
    assert_eq!(
        other.close_count(),
        0,
        "non-matching class window stays open"
    );
    portal.destroy_surface().expect("destroy portal surface");
    wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].id == id_other,
        "portal removed after class close",
    );
    assert_eq!(
        adapter.dispatch(
            "hl.dsp.window.move({ workspace = \"2\", window = \"class:^chrome-exampleXcom__default$\" })"
        ),
        "ok"
    );
    wait_authority(
        &sess,
        |_, windows| {
            windows
                .iter()
                .any(|window| window.id == id_other && window.workspace == 2)
        },
        "other moved by class selector",
    );
    assert_eq!(
        adapter
            .dispatch("hl.dsp.window.close({ window = \"class:^chrome-exampleXcom__default$\" })"),
        "ok"
    );
    other.wait_close(T).expect("other receives close");
    assert_eq!(other.close_count(), 1);
    sess.quit();
}

fn spawn_fake_authority(
    runtime_dir: &Path,
    output: Arc<Mutex<String>>,
) -> (Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = UnixListener::bind(runtime_dir.join("ctl.sock")).expect("bind fake ctl.sock");
    listener
        .set_nonblocking(true)
        .expect("nonblocking fake ctl listener");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    let handle = thread::spawn(move || {
        while !stop_thread.load(Ordering::Relaxed) {
            let (mut stream, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(_) => break,
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
            let mut request = String::new();
            let _ = BufReader::new(&stream).read_line(&mut request);
            let request = request.trim_end();
            let response =
                if request.starts_with("omarchy-state") || request.starts_with("omarchy-watch") {
                    fake_authority_state(&output.lock().expect("fake output state"))
                } else if request.starts_with("session-identity") {
                    "ok identity\n".to_string()
                } else {
                    "err unknown command\n".to_string()
                };
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.shutdown(Shutdown::Both);
        }
    });
    (stop, handle)
}

#[test]
fn hypr_ipc_emits_monitor_removed_and_added_on_output_identity_change() {
    let runtime =
        std::env::temp_dir().join(format!("pikes-hypr-monitor-events-{}", std::process::id()));
    let _ = fs::remove_dir_all(&runtime);
    fs::create_dir_all(&runtime).expect("create fake authority runtime");
    let output = Arc::new(Mutex::new("HEADLESS-1".to_string()));
    let (stop, handle) = spawn_fake_authority(&runtime, output.clone());
    let xdg = runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create fake xdg dir");
    let signature = format!("hypr-monitor-{}", std::process::id());
    let mut adapter = AdapterProc::spawn_in(&runtime, &xdg, &signature, Some(20));
    let mut events = EventReader::connect(&adapter.event_socket);

    *output.lock().expect("fake output state") = "HEADLESS-2".to_string();
    events.wait_exact("monitorremoved>>HEADLESS-1");
    events.wait_exact("monitorremovedv2>>0,HEADLESS-1,Pikes Software Headless");
    events.wait_exact("monitoradded>>HEADLESS-2");
    events.wait_exact("monitoraddedv2>>0,HEADLESS-2,Pikes Software Headless");
    events.wait_exact("configreloaded>>");

    // A static output emits nothing (the event socket has no initial replay).
    events.clear();
    thread::sleep(Duration::from_millis(120));
    events.pump();
    assert!(
        events.lines.is_empty(),
        "static output replayed events: {:?}",
        events.lines
    );
    adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&runtime);
}

#[test]
fn binds_query_reports_metadata_and_shim_forwards_plain_and_json() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-binds-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);
    assert_eq!(adapter.request("binds", false), "");
    assert_eq!(adapter.request("j/binds", false), "[]");
    let (ok, stdout, stderr) = run_shim(&link, &work, &["binds"], Some(&xdg), Some(&signature));
    assert!(
        ok && stdout.is_empty() && stderr.is_empty(),
        "empty binds: {stdout:?} {stderr:?}"
    );
    let (ok, stdout, stderr) =
        run_shim(&link, &work, &["-j", "binds"], Some(&xdg), Some(&signature));
    assert!(
        ok && stdout == "[]\n" && stderr.is_empty(),
        "empty j/binds: {stdout:?} {stderr:?}"
    );
    let mut script = ScriptActionAdapter::connect(&sess);
    script.send_line("install 1 2");
    script.send_line("rec 64 28 alias c1-0 - 52455455524e 5465726d696e616c");
    script.send_line("rec 64 105 native focus_left - 4c454654 466f637573206c656674");
    script.send_line("end 1");
    let reply = script.recv();
    assert!(
        reply.starts_with("ok install token=1 gen=1 records=2 native=1 aliases=1 defaults=0"),
        "install reply: {reply:?}"
    );
    let plain = "bind\n\tflags: 0\n\tmodmask: 64\n\tsubmap: \n\tkey: RETURN\n\tkeycode: 36\n\tcatchall: 0\n\tdescription: Terminal\n\tdispatcher: __lua\n\targ: \nbind\n\tflags: 0\n\tmodmask: 64\n\tsubmap: \n\tkey: LEFT\n\tkeycode: 113\n\tcatchall: 0\n\tdescription: Focus left\n\tdispatcher: __lua\n\targ: \n";
    assert_eq!(adapter.request("binds", false), plain);
    let json = "[{\"locked\":false,\"mouse\":false,\"release\":false,\"repeat\":false,\"longPress\":false,\"non_consuming\":false,\"auto_consuming\":false,\"has_description\":true,\"modmask\":64,\"submap\":\"\",\"submap_universal\":\"\",\"key\":\"RETURN\",\"keycode\":36,\"catch_all\":false,\"description\":\"Terminal\",\"allow_input_capture\":false,\"dispatcher\":\"__lua\",\"arg\":\"\"},{\"locked\":false,\"mouse\":false,\"release\":false,\"repeat\":false,\"longPress\":false,\"non_consuming\":false,\"auto_consuming\":false,\"has_description\":true,\"modmask\":64,\"submap\":\"\",\"submap_universal\":\"\",\"key\":\"LEFT\",\"keycode\":113,\"catch_all\":false,\"description\":\"Focus left\",\"allow_input_capture\":false,\"dispatcher\":\"__lua\",\"arg\":\"\"}]";
    assert_eq!(adapter.request("j/binds", false), json);
    for (args, expected) in [
        (&["binds"][..], plain.to_string()),
        (&["-j", "binds"][..], format!("{json}\n")),
        (&["binds", "-j"][..], format!("{json}\n")),
    ] {
        let (ok, stdout, stderr) = run_shim(&link, &work, args, Some(&xdg), Some(&signature));
        assert!(
            ok && stderr.is_empty(),
            "shim {args:?}: {stdout:?} {stderr:?}"
        );
        assert_eq!(stdout, expected, "shim {args:?}");
    }
    script.send_line("install 2 1");
    script.send_line("rec 64 30 alias c2-0 - 41 4e6577");
    script.send_line("end 2");
    assert!(script
        .recv()
        .starts_with("ok install token=2 gen=2 records=1"));
    let fresh = adapter.request("binds", false);
    assert!(
        fresh.contains("\tkey: A\n") && fresh.contains("\tdescription: New\n"),
        "fresh binds: {fresh:?}"
    );
    assert!(!fresh.contains("RETURN"));
    sess.quit();
}

#[test]
fn hypr_ipc_legacy_pixel_resize_move_and_shim_dispatch() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-legacy-pixel-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);
    let mut alpha = WmFixtureClient::connect(&sess.socket_path, true).expect("connect alpha");
    alpha.set_title("alpha-title");
    alpha.set_app_id("pikes.alpha");
    alpha
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "alpha mapped",
    );
    let key_a = wins[0].key.clone();
    let id_a = wins[0].id;
    let mut beta = WmFixtureClient::connect(&sess.socket_path, true).expect("connect beta");
    beta.set_title("beta-title");
    beta.set_app_id("pikes.beta");
    beta.commit_solid(COL_B, 320, 240, T).expect("commit beta");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 2 && windows.iter().all(|window| window.visible),
        "two mapped windows",
    );
    let (id_b, key_b) = wins
        .iter()
        .find(|window| window.id != id_a)
        .map(|window| (window.id, window.key.clone()))
        .expect("beta window");
    let addr_a = format!("0x{id_a:x}");
    let addr_b = format!("0x{id_b:x}");
    let geom = |key: &str| -> Option<(i32, i32, u32, u32)> {
        parse_wm_layout(&sess.status()).ok().and_then(|layout| {
            layout
                .iter()
                .find(|entry| entry.key() == key)
                .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h))
        })
    };
    // Relative legacy resize maps to the focused tiled resize path.
    let beta_before = geom(&key_b).expect("beta geometry");
    assert_eq!(
        adapter.dispatch(&format!("resizeactive -40 0 address:{addr_b}")),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout
            .iter()
            .any(|entry| entry.key() == key_b && entry.tile_w != beta_before.2)
    });
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.float({{ window = \"address:{addr_a}\", action = \"on\" }})"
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

    assert_eq!(
        adapter.dispatch(&format!("resizewindowpixel exact 200 120,address:{addr_a}")),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout
            .iter()
            .any(|entry| entry.key() == key_a && entry.tile_w == 200 && entry.tile_h == 120)
    });
    assert_eq!(
        adapter.dispatch(&format!("movewindowpixel exact 40 50,address:{addr_a}")),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key_a
                && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (40, 50, 200, 120)
        })
    });
    assert_eq!(
        adapter.dispatch(&format!("resizeactive exact 180 100 address:{addr_a}")),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key_a
                && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (40, 50, 180, 100)
        })
    });
    assert_eq!(
        adapter.dispatch(&format!("moveactive 30 35 address:{addr_a}")),
        "ok"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key_a
                && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (30, 35, 180, 100)
        })
    });
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.focus({{ window = \"address:{addr_a}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, wins| {
            wins.iter()
                .any(|window| window.id == id_a && window.visible)
                && focused_id(map, wins) == Some(id_a)
        },
        "alpha focused",
    );
    assert_eq!(adapter.dispatch("moveactive 20 25"), "ok");
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key_a
                && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (20, 25, 180, 100)
        })
    });
    assert_eq!(adapter.dispatch("resizeactive exact 160 90"), "ok");
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key_a
                && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (20, 25, 160, 90)
        })
    });

    // Focus a tiled window for tiled exact errors and the focused guard.
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.focus({{ window = \"address:{addr_b}\" }})"
        )),
        "ok"
    );
    wait_authority(
        &sess,
        |map, wins| focused_id(map, wins) == Some(id_b),
        "beta focused",
    );
    let alpha_before = geom(&key_a).expect("alpha geometry");
    assert_eq!(
        adapter.dispatch(&format!("resizeactive 40 0 address:{addr_a}")),
        "err window not focused"
    );
    assert_eq!(geom(&key_a), Some(alpha_before));
    let baseline = sess.ctl("omarchy-state");
    let baseline_layout = sess.status()["wm_layout"].clone();
    for expression in [
        format!("resizewindowpixel exact 200 120,address:{addr_b}"),
        format!("resizeactive exact 200 120 address:{addr_b}"),
        format!("movewindowpixel exact 10 10,address:{addr_b}"),
        format!("moveactive 10 10 address:{addr_b}"),
    ] {
        assert_eq!(adapter.dispatch(&expression), "err window not floating");
    }
    for expression in [
        format!("resizewindowpixel 200 120,address:{addr_a}"),
        format!("movewindowpixel exact 10 10,address:{addr_a} extra"),
        "resizeactive 0 0".to_string(),
        "moveactive 10 20 extra extra".to_string(),
    ] {
        let response = adapter.dispatch(&expression);
        assert!(
            response != "ok" && !response.starts_with("ok"),
            "dispatch {expression:?} must be rejected: {response:?}"
        );
        assert!(response.len() <= 160 && !response.contains('\n'));
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline);
    assert_eq!(sess.status()["wm_layout"], baseline_layout);

    // Multi-argument hyprctl dispatch joins tokens like stock hyprctl and
    // reaches the exact legacy closed forms.
    let exact_resize = format!("exact 150 80,address:{addr_a}");
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["dispatch", "resizewindowpixel", exact_resize.as_str()],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stdout == "ok\n" && stderr.is_empty(),
        "shim {stdout:?} {stderr:?}"
    );
    wait_layout(&sess, |layout| {
        layout
            .iter()
            .any(|entry| entry.key() == key_a && entry.tile_w == 150 && entry.tile_h == 80)
    });
    let exact_move = format!("exact 35 45,address:{addr_a}");
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["dispatch", "movewindowpixel", exact_move.as_str()],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stdout == "ok\n" && stderr.is_empty(),
        "shim {stdout:?} {stderr:?}"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key_a
                && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (35, 45, 150, 80)
        })
    });
    let addr_a_arg = format!("address:{addr_a}");
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &[
            "dispatch",
            "resizeactive",
            "exact",
            "140",
            "75",
            addr_a_arg.as_str(),
        ],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stdout == "ok\n" && stderr.is_empty(),
        "shim {stdout:?} {stderr:?}"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key_a
                && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (35, 45, 140, 75)
        })
    });
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["dispatch", "moveactive", "15", "22", addr_a_arg.as_str()],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stdout == "ok\n" && stderr.is_empty(),
        "shim {stdout:?} {stderr:?}"
    );
    wait_layout(&sess, |layout| {
        layout.iter().any(|entry| {
            entry.key() == key_a
                && (entry.x, entry.y, entry.tile_w, entry.tile_h) == (15, 22, 140, 75)
        })
    });
    let bad = format!("exact 0 80,address:{addr_a}");
    let stderr = assert_shim_rejected(
        &link,
        &work,
        &["dispatch", "resizewindowpixel", bad.as_str()],
        Some(&xdg),
        Some(&signature),
        "legacy pixel dispatch rejected",
    );
    assert!(stderr.contains("dispatch rejected"), "stderr={stderr:?}");
    sess.quit();
}

#[test]
fn hyprctl_batch_mixed_query_reports_options_devices_and_binds() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-batch-query-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);
    let mut script = ScriptActionAdapter::connect(&sess);
    script.send_line("install 1 2");
    script.send_line("rec 64 28 alias c1-0 - 52455455524e 5465726d696e616c");
    script.send_line("rec 64 105 native focus_left - 4c454654 466f637573206c656674");
    script.send_line("end 1");
    let reply = script.recv();
    assert!(
        reply.starts_with("ok install token=1 gen=1 records=2 native=1 aliases=1 defaults=0"),
        "install reply: {reply:?}"
    );
    let spec = "j/getoption input:kb_layout ; j/getoption input:kb_variant ; devices ; binds";
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["--batch", spec],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "mixed query batch failed: {stderr:?}");
    assert!(stderr.is_empty(), "mixed query batch stderr={stderr:?}");
    let layout = "{\"option\":\"input:kb_layout\",\"int\":0,\"str\":\"us\"}";
    let variant = "{\"option\":\"input:kb_variant\",\"int\":0,\"str\":\"\"}";
    let devices = adapter.request("devices", false);
    let binds = adapter.request("binds", false);
    assert!(!devices.is_empty() && binds.contains("\tdescription: Terminal\n"));
    let expected = format!("{layout}\n\n{variant}\n\n{devices}\n\n{binds}");
    assert_eq!(stdout, expected);
    assert!(stdout.contains("active keymap: English (US)"));
    sess.quit();
}

#[test]
fn hypr_ipc_key_state_and_legacy_sendshortcut_replay_to_focused_client() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-key-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect key target");
    client.set_title("key-target");
    client.set_app_id("pikes.key");
    client.commit_solid(COL_A, 320, 240, T).expect("commit");
    wait_layout(&sess, |layout| {
        layout.len() == 1 && layout[0].visible && layout[0].focused
    });
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard enter");

    let mut script = ScriptActionAdapter::connect(&sess);
    script.send_line("install 1 1");
    script.send_line("rec 9 38 alias c1-0 - 4c 4c");
    script.send_line("end 1");
    let reply = script.recv();
    assert!(
        reply.starts_with("ok install token=1 gen=1 records=1 native=0 aliases=1"),
        "install reply: {reply:?}"
    );
    script
        .stream
        .set_read_timeout(Some(Duration::from_millis(250)))
        .expect("short probe timeout");

    let key_base = client.key_events().len();
    let mod_base = client.modifier_events().len();
    let down = "hl.dsp.send_key_state({ mods = \"SHIFT ALT\", key = \"L\", state = \"down\", window = \"activewindow\" })";
    let up = "hl.dsp.send_key_state({ mods = \"SHIFT ALT\", key = \"L\", state = \"up\", window = \"activewindow\" })";
    assert_eq!(adapter.dispatch(down), "ok");
    client
        .wait_modifier_count(mod_base + 1, T)
        .expect("temporary modifiers");
    client.wait_key_count(key_base + 1, T).expect("key press");
    assert_eq!(client.modifier_events().last().unwrap().depressed, 9);
    let press = client.key_events().last().unwrap().clone();
    assert_eq!((press.key, press.state), (38, 1));
    let status = sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"1".to_string()),
        T,
        "key held",
    );
    assert_eq!(status["keys_down"], "0");
    assert_eq!(status["modifiers_active"], "0");
    assert!(!sess.ctl("omarchy-state").contains("focus_key=-"));

    assert_eq!(adapter.dispatch(up), "ok");
    client.wait_key_count(key_base + 2, T).expect("key release");
    let release = client.key_events().last().unwrap().clone();
    assert_eq!((release.key, release.state), (38, 0));
    client
        .wait_modifier_count(mod_base + 2, T)
        .expect("modifiers restored");
    assert_eq!(client.modifier_events().last().unwrap().depressed, 0);
    sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"0".to_string()),
        T,
        "key released",
    );
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");

    assert_eq!(adapter.dispatch("sendshortcut SHIFT ALT,L,"), "ok");
    client
        .wait_key_count(key_base + 4, T)
        .expect("shortcut L press/release");
    let keys = client.key_events();
    assert_eq!(
        (keys[keys.len() - 2].key, keys[keys.len() - 2].state),
        (38, 1)
    );
    assert_eq!(
        (keys[keys.len() - 1].key, keys[keys.len() - 1].state),
        (38, 0)
    );
    client
        .wait_modifier_count(mod_base + 4, T)
        .expect("shortcut L modifiers restored");
    assert_eq!(client.modifier_events().last().unwrap().depressed, 0);
    sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"0".to_string()),
        T,
        "shortcut L cleanup",
    );
    assert_eq!(adapter.dispatch("sendshortcut SHIFT ALT,D,"), "ok");
    client
        .wait_key_count(key_base + 6, T)
        .expect("shortcut D press/release");
    let keys = client.key_events();
    assert_eq!(
        (keys[keys.len() - 2].key, keys[keys.len() - 2].state),
        (32, 1)
    );
    assert_eq!(
        (keys[keys.len() - 1].key, keys[keys.len() - 1].state),
        (32, 0)
    );
    client
        .wait_modifier_count(mod_base + 6, T)
        .expect("shortcut D modifiers restored");
    assert_eq!(client.modifier_events().last().unwrap().depressed, 0);
    let status = sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"0".to_string()),
        T,
        "shortcut D cleanup",
    );
    assert_eq!(status["keys_down"], "0");
    assert_eq!(status["modifiers_active"], "0");

    // Configured compositor bindings are neither consumed nor fired by replay.
    let mut probe = String::new();
    assert!(
        script.reader.read_line(&mut probe).is_err(),
        "replay fired configured binding: {probe:?}"
    );

    let keys_before_reject = client.key_events().len();
    for bad in [
        "hl.dsp.send_key_state({ mods = \"SHIFT ALT\", key = \"L\" })",
        "hl.dsp.send_key_state({ mods = \"SHIFT ALT\", key = \"L\", state = \"down\", window = \"address:0x1\" })",
        "hl.dsp.send_key_state({ mods = \"SHIFT  ALT\", key = \"L\", state = \"down\" })",
        "hl.dsp.send_key_state({ mods = \"SHIFT ALT\", key = \"mouse_down\", state = \"down\" })",
        "sendshortcut SHIFT ALT,L",
        "sendshortcut SHIFT ALT,L,address:0x1",
        "sendshortcut SHIFT ALT,,",
    ] {
        assert_eq!(
            adapter.dispatch(bad),
            "unsupported request",
            "bad expression {bad:?}"
        );
    }
    client
        .pump(Duration::from_millis(30))
        .expect("pump rejects");
    assert_eq!(client.key_events().len(), keys_before_reject);
    assert_eq!(sess.status()["adapter_key_pending"], "0");

    // The hyprctl shim forwards the legacy multi-word form and Lua expression.
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["dispatch", "sendshortcut", "SHIFT ALT,L,"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stdout == "ok\n" && stderr.is_empty(),
        "shim sendshortcut {stdout:?} {stderr:?}"
    );
    client
        .wait_key_count(keys_before_reject + 2, T)
        .expect("shim shortcut L press/release");
    let keys = client.key_events();
    assert_eq!(
        (keys[keys.len() - 2].key, keys[keys.len() - 2].state),
        (38, 1)
    );
    assert_eq!(
        (keys[keys.len() - 1].key, keys[keys.len() - 1].state),
        (38, 0)
    );
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["dispatch", down],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stdout == "ok\n" && stderr.is_empty(),
        "shim send_key_state down {stdout:?} {stderr:?}"
    );
    sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"1".to_string()),
        T,
        "shim key held",
    );
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["dispatch", up],
        Some(&xdg),
        Some(&signature),
    );
    assert!(
        ok && stdout == "ok\n" && stderr.is_empty(),
        "shim send_key_state up {stdout:?} {stderr:?}"
    );
    client
        .wait_key_count(keys_before_reject + 4, T)
        .expect("shim key state press/release");
    sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"0".to_string()),
        T,
        "shim key cleanup",
    );
    assert_eq!(client.modifier_events().last().unwrap().depressed, 0);

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| {
            s.get("locked") == Some(&"1".to_string())
                && s.get("lock_phase").is_some_and(|v| v == "locked")
        },
        T,
        "session locked",
    );
    thread::sleep(Duration::from_millis(100));
    let locked_keys = client.key_events().len();
    assert_eq!(
        adapter.dispatch(down),
        "err locked",
        "locked key_state must fail closed"
    );
    assert_eq!(
        adapter.dispatch("sendshortcut SHIFT ALT,D,"),
        "err locked",
        "locked sendshortcut must fail closed"
    );
    client.pump(Duration::from_millis(30)).expect("pump locked");
    lock.pump(Duration::from_millis(30))
        .expect("pump lock client");
    assert_eq!(client.key_events().len(), locked_keys);
    assert!(
        lock.key_events().is_empty(),
        "locked replay leaked key to lock client"
    );
    assert_eq!(sess.status()["adapter_key_pending"], "0");
    lock.unlock_and_destroy().expect("unlock");
    sess.quit();
}

#[test]
fn hypr_ipc_key_replay_rejects_without_focused_target() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-key-nofocus-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    assert_eq!(
        adapter.dispatch("hl.dsp.send_key_state({ mods = \"SHIFT ALT\", key = \"L\", state = \"down\", window = \"activewindow\" })"),
        "err no keyboard target"
    );
    assert_eq!(
        adapter.dispatch("sendshortcut SHIFT ALT,D,"),
        "err no keyboard target"
    );
    let status = sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"0".to_string()),
        T,
        "no focused key cleanup",
    );
    assert_eq!(status["keys_down"], "0");
    assert_eq!(status["modifiers_active"], "0");
    sess.quit();
}

/// Pinned Omarchy Dock.qml (Dock.qml:287-293) multiline dispatch function.
const DOCK_DISPATCH_FUNCTION: &str = "function()\n      local window = hl.get_window(\"address:0x1a\")\n      if window and window.floating then\n        hl.dispatch(hl.dsp.window.alter_zorder({ mode = \"top\", window = window }))\n      end\n    end";

fn spawn_eval_server(
    xdg: &Path,
    count: usize,
    response: &'static str,
) -> thread::JoinHandle<Vec<String>> {
    let socket = xdg.join("lua-eval.sock");
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).expect("bind fake eval socket");
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600)).expect("eval socket mode");
    thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..count {
            let (mut stream, _) = listener.accept().expect("accept eval client");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("eval read timeout");
            let mut request = Vec::new();
            let mut buf = [0u8; 512];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(read) => {
                        request.extend_from_slice(&buf[..read]);
                        if request.contains(&b'\n') {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            seen.push(String::from_utf8_lossy(&request).into_owned());
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.shutdown(Shutdown::Both);
        }
        seen
    })
}

#[test]
fn hypr_ipc_forwards_closed_multiline_dock_dispatch_to_eval_socket() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-dockfn-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let hex: String = DOCK_DISPATCH_FUNCTION
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let server = spawn_eval_server(&xdg, 2, "ok\n");
    assert_eq!(adapter.dispatch(DOCK_DISPATCH_FUNCTION), "ok");
    assert_eq!(
        adapter.request(&format!("dispatch {DOCK_DISPATCH_FUNCTION}"), false),
        "ok"
    );
    assert_eq!(
        server.join().expect("eval server"),
        vec![format!("dispatch_fn {hex}\n"); 2],
        "multiline dispatch is forwarded unchanged as one bounded hex eval request"
    );
    for bad in [
        "function() hl.dsp.window.center({}) ".to_string(),
        "function() end extra".to_string(),
        format!("function() {} end", "a".repeat(600)),
        "function()\u{7} end".to_string(),
        "function() end\r".to_string(),
    ] {
        let response = adapter.dispatch(&bad);
        assert!(
            response != "ok" && !response.starts_with("ok") && response.len() <= 160,
            "{bad:?} must be rejected: {response:?}"
        );
    }
    assert_eq!(adapter.request("j/status\n", false), "invalid request");
    let rejected = spawn_eval_server(&xdg, 1, "err lua_error\n");
    assert_eq!(adapter.dispatch(DOCK_DISPATCH_FUNCTION), "err lua_error");
    assert_eq!(
        rejected.join().expect("eval server"),
        vec![format!("dispatch_fn {hex}\n")]
    );
    let _ = fs::remove_file(xdg.join("lua-eval.sock"));
    assert_eq!(
        adapter.dispatch(DOCK_DISPATCH_FUNCTION),
        "err runtime_unavailable"
    );
    let log = fs::read_to_string(&adapter.log_path).expect("adapter log");
    assert!(
        !log.contains("hl.get_window") && !log.contains("address:"),
        "adapter log must not leak the function source: {log}"
    );
    sess.quit();
}

#[test]
fn hypr_ipc_multiline_dispatch_fails_closed_while_locked() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-docklock-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit window");
    let (_, wins) = wait_authority(
        &sess,
        |_, windows| windows.len() == 1 && windows[0].visible,
        "one mapped window",
    );
    assert_eq!(wins.len(), 1);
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
        },
        T,
        "session locked",
    );
    thread::sleep(Duration::from_millis(100));
    let socket = xdg.join("lua-eval.sock");
    let listener = UnixListener::bind(&socket).expect("bind eval listener");
    listener
        .set_nonblocking(true)
        .expect("nonblocking eval listener");
    assert_eq!(adapter.dispatch(DOCK_DISPATCH_FUNCTION), "err locked");
    assert_eq!(
        listener.accept().err().map(|error| error.kind()),
        Some(ErrorKind::WouldBlock),
        "locked multiline dispatch must not contact the eval socket"
    );
    let log = fs::read_to_string(&adapter.log_path).expect("adapter log");
    assert!(log.contains("event dispatch_locked"), "log={log}");
    lock.unlock_and_destroy().expect("unlock");
    drop(listener);
    sess.wait_status(
        |status| {
            status
                .get("lock_phase")
                .is_some_and(|value| value == "unlocked")
        },
        T,
        "session unlocked",
    );
    thread::sleep(Duration::from_millis(100));
    let server = spawn_eval_server(&xdg, 1, "ok\n");
    assert_eq!(adapter.dispatch(DOCK_DISPATCH_FUNCTION), "ok");
    assert!(server.join().expect("eval server")[0].starts_with("dispatch_fn "));
    sess.quit();
}

#[test]
fn hypr_ipc_dpms_dispatch_maps_closed_forms_and_rejects_invalid() {
    let runtime = std::env::temp_dir().join(format!("pikes-hypr-dpms-{}", std::process::id()));
    let _ = fs::remove_dir_all(&runtime);
    fs::create_dir_all(&runtime).expect("create fake authority runtime");
    let (stop, requests, handle) =
        spawn_recording_authority_with_state(&runtime, false, fake_authority_state("HEADLESS-1"));
    let xdg = runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create fake xdg dir");
    let signature = format!("hypr-dpms-{}", std::process::id());
    let mut adapter = AdapterProc::spawn_in(&runtime, &xdg, &signature, Some(20));
    wait_request_contains(
        &adapter,
        "j/monitors",
        "\"name\":\"HEADLESS-1\"",
        "dpms fake authority state",
    );
    for (expression, expected) in [
        (
            "hl.dsp.dpms({ action = \"disable\" })",
            "omarchy-dpms disable",
        ),
        (
            "hl.dsp.dpms({ action = \"enable\" })",
            "omarchy-dpms enable",
        ),
        (
            "hl.dsp.dpms({ action = \"enable\", monitor = \"HEADLESS-1\" })",
            "omarchy-dpms enable",
        ),
        (
            "hl.dsp.dpms({ action = \"disable\", monitor = \"current\" })",
            "omarchy-dpms disable",
        ),
        ("hl.dsp.dpms({})", "omarchy-dpms toggle"),
        (
            "hl.dsp.dpms({ action = \"toggle\" })",
            "omarchy-dpms toggle",
        ),
        ("hl.dsp.dpms({ action = \"\" })", "omarchy-dpms toggle"),
        (
            "hl.dsp.dpms({ monitor = \"current\" })",
            "omarchy-dpms toggle",
        ),
        ("hl.dsp.dpms({ action = \"on\" })", "omarchy-dpms enable"),
        ("hl.dsp.dpms({ action = \"off\" })", "omarchy-dpms disable"),
    ] {
        let before_len = requests.lock().expect("recorded requests").len();
        assert_eq!(adapter.dispatch(expression), "ok", "{expression}");
        wait_until(
            || {
                requests
                    .lock()
                    .expect("recorded requests")
                    .get(before_len..)
                    .is_some_and(|tail| tail.iter().any(|request| request == expected))
            },
            T,
            "dpms authority dispatch",
        )
        .unwrap_or_else(|_| panic!("missing authority dispatch for {expression}"));
    }
    let before = recorded_command_count(&requests);
    for expression in [
        "hl.dsp.dpms({ action = \"maybe\" })",
        "hl.dsp.dpms({ action = 1 })",
        "hl.dsp.dpms({ action = \"disable\", monitor = \"HEADLESS-2\" })",
        "hl.dsp.dpms({ action = \"disable\", monitor = \"\" })",
        "hl.dsp.dpms({ action = \"disable\", monitor = 1 })",
        "hl.dsp.dpms({ action = \"disable\", extra = \"x\" })",
        "hl.dsp.dpms({ action = \"disable\" }) extra",
        "hl.dsp.dpms({ action = \"disable\", action = \"enable\" })",
        "hl.dsp.dpms(\"disable\")",
        "hl.dsp.dpms()",
        "hl.dispatch(hl.dsp.dpms({ action = \"disable\" }))",
    ] {
        let response = adapter.dispatch(expression);
        assert!(
            !response.starts_with("ok"),
            "{expression:?} must be rejected: {response:?}"
        );
    }
    assert_eq!(
        recorded_command_count(&requests),
        before,
        "rejected dpms forms must not reach the authority"
    );
    adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&runtime);
}

#[test]
fn hypr_ipc_dpms_dispatch_follows_existing_locked_refusal() {
    let runtime = std::env::temp_dir().join(format!("pikes-hypr-dpms-lock-{}", std::process::id()));
    let _ = fs::remove_dir_all(&runtime);
    fs::create_dir_all(&runtime).expect("create fake authority runtime");
    let (stop, requests, handle) =
        spawn_recording_authority_with_state(&runtime, true, fake_authority_state("HEADLESS-1"));
    let xdg = runtime.join("xdg");
    DirBuilder::new()
        .mode(0o700)
        .create(&xdg)
        .expect("create fake xdg dir");
    let signature = format!("hypr-dpms-lock-{}", std::process::id());
    let mut adapter = AdapterProc::spawn_in(&runtime, &xdg, &signature, Some(20));
    wait_request_contains(
        &adapter,
        "j/monitors",
        "\"locked\":true",
        "locked fake authority state",
    );
    let before = recorded_command_count(&requests);
    assert_eq!(
        adapter.dispatch("hl.dsp.dpms({ action = \"disable\" })"),
        "err locked"
    );
    assert_eq!(
        recorded_command_count(&requests),
        before,
        "locked dpms dispatch must fail closed without an authority command"
    );
    adapter.kill();
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&runtime);
}

#[test]
fn hypr_ipc_dpms_monitor_status_tracks_authority_state() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-dpms-monitors-{}", std::process::id());
    let mut adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);
    let monitors_on = wait_request_contains(
        &adapter,
        "j/monitors",
        "\"dpmsStatus\":true",
        "initial monitor dpms true",
    );
    assert!(monitors_on.contains("\"dpmsStatus\":true"));
    assert!(wait_request_contains(
        &adapter,
        "monitors",
        "dpmsStatus: 1",
        "initial plain monitor dpms on"
    )
    .contains("dpmsStatus: 1"));

    assert_eq!(
        adapter.dispatch("hl.dsp.dpms({ action = \"disable\" })"),
        "ok"
    );
    sess.wait_status(
        |status| status.get("dpms_status").is_some_and(|value| value == "0"),
        T,
        "authority dpms off",
    );
    let monitors_off = wait_request_contains(
        &adapter,
        "j/monitors",
        "\"dpmsStatus\":false",
        "monitor dpms false",
    );
    assert!(monitors_off.contains("\"dpmsStatus\":false"));
    assert!(wait_request_contains(
        &adapter,
        "monitors",
        "dpmsStatus: 0",
        "plain monitor dpms off"
    )
    .contains("dpmsStatus: 0"));
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "monitors"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "monitors -j shim failed: {stderr}");
    assert!(stderr.is_empty(), "monitors -j stderr={stderr:?}");
    assert!(
        stdout.contains("\"dpmsStatus\":false"),
        "monitors -j output: {stdout}"
    );

    assert_eq!(
        adapter.dispatch("hl.dsp.dpms({ action = \"enable\" })"),
        "ok"
    );
    sess.wait_status(
        |status| status.get("dpms_status").is_some_and(|value| value == "1"),
        T,
        "authority dpms on",
    );
    let monitors_back = wait_request_contains(
        &adapter,
        "j/monitors",
        "\"dpmsStatus\":true",
        "monitor dpms true after enable",
    );
    assert!(monitors_back.contains("\"dpmsStatus\":true"));
    assert!(wait_request_contains(
        &adapter,
        "monitors",
        "dpmsStatus: 1",
        "plain monitor dpms on after enable"
    )
    .contains("dpmsStatus: 1"));
    adapter.kill();
    sess.quit();
}

#[test]
fn hyprctl_legacy_keyword_and_seterror_match_pinned_reference_refusal() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let xdg = create_private_xdg(&sess);
    let signature = format!("hypr-legacy-{}", std::process::id());
    let mut adapter = AdapterProc::spawn(&sess, &xdg, &signature);
    let link = create_hyprctl_symlink(&xdg);
    let work = create_shim_workdir(&xdg);
    let baseline = sess.ctl("omarchy-state");

    // Pinned 0.57.2 `dispatchSeterror`: `seterror disable` returns `ok` and
    // destroys the Hyprland error overlay. Pikes returns the same `ok` reply
    // with no error overlay state to destroy.
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["seterror", "disable"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "seterror disable failed: {stderr}");
    assert!(stderr.is_empty(), "seterror disable stderr: {stderr:?}");
    assert_eq!(stdout, "ok\n");
    assert_eq!(adapter.request("seterror disable", false), "ok");
    assert_eq!(
        adapter.request("j/seterror disable", false),
        "unknown request"
    );
    assert_eq!(sess.ctl("omarchy-state"), baseline);

    // Pinned 0.57.2 uses a Lua-only config manager, registers no `keyword`
    // command and replies `unknown request` (exit 0) for `hyprctl keyword`.
    for (args, request) in [
        (
            vec!["keyword", "misc:disable_autoreload", "true"],
            "keyword misc:disable_autoreload true",
        ),
        (
            vec!["keyword", "debug:suppress_errors", "true"],
            "keyword debug:suppress_errors true",
        ),
        (
            vec!["keyword", "cursor:invisible", "false"],
            "keyword cursor:invisible false",
        ),
    ] {
        let (ok, stdout, stderr) = run_shim(&link, &work, &args, Some(&xdg), Some(&signature));
        assert!(ok, "{request} failed: {stderr}");
        assert!(stderr.is_empty(), "{request} stderr: {stderr:?}");
        assert_eq!(stdout, "unknown request\n", "{request} stdout");
        assert_eq!(adapter.request(request, false), "unknown request");
        assert_eq!(sess.ctl("omarchy-state"), baseline);
    }
    let (ok, stdout, stderr) = run_shim(
        &link,
        &work,
        &["-j", "keyword", "cursor:invisible", "false"],
        Some(&xdg),
        Some(&signature),
    );
    assert!(ok, "json keyword failed: {stderr}");
    assert!(stderr.is_empty());
    assert_eq!(stdout, "unknown request\n");
    assert_eq!(sess.ctl("omarchy-state"), baseline);

    // Malformed/other legacy forms remain fail-closed with no stdout.
    for (args, what) in [
        (vec!["seterror"], "seterror missing value"),
        (vec!["seterror", "extra"], "seterror extra"),
        (
            vec!["seterror", "disable", "extra"],
            "seterror disable extra",
        ),
        (vec!["-j", "seterror", "disable"], "json seterror"),
        (vec!["keyword"], "keyword missing arguments"),
        (
            vec!["keyword", "misc:disable_autoreload"],
            "keyword one argument",
        ),
    ] {
        assert_shim_rejected(&link, &work, &args, Some(&xdg), Some(&signature), what);
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline);
    adapter.kill();
    sess.quit();
}
