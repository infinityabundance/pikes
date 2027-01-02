//! Default-suite proof for the D237 protected session launch environment and
//! cross-session client isolation.
//!
//! Two concurrent Pikes sessions are launched with deliberately conflicting
//! inherited authority environments (Wayland/X11/Hyprland/DBus/runtime) plus
//! conflicting base and runtime `session-env` overlays. Real
//! `pikes-compat-hypr` adapters register each session signature, session
//! commands dump their effective environment, and real unmodified foot and
//! GTK3 clients launched through `session-exec` must connect exclusively to
//! their own session.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::net::sockopt::socket_peercred;

use common::wait_until;
use pikes::core::control::{parse_json, JsonValue};
use pikes::ctl;

const T: Duration = Duration::from_secs(20);
const GTK_APP_SRC: &str = include_str!("fixtures/gtk_app.c");
static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(label: &str) -> Self {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(std::env::temp_dir);
        let path = base.join(format!(
            "pikes-session-env-{label}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&path)
            .expect("create temp root");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("chmod temp root");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct TestSession {
    runtime_dir: PathBuf,
    child: Child,
    pid: u32,
}

impl TestSession {
    fn launch(root: &Path, label: &str, envs: &[(&str, String)], bus: Option<&str>) -> Self {
        Self::launch_sized(root, label, envs, bus, None)
    }

    fn launch_sized(
        root: &Path,
        label: &str,
        envs: &[(&str, String)],
        bus: Option<&str>,
        output_size: Option<(u32, u32)>,
    ) -> Self {
        let runtime_dir = root.join(format!("{label}-runtime"));
        DirBuilder::new()
            .mode(0o700)
            .create(&runtime_dir)
            .expect("create session runtime");
        fs::set_permissions(&runtime_dir, fs::Permissions::from_mode(0o700))
            .expect("chmod session runtime");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes"));
        cmd.arg("session")
            .arg("--runtime-dir")
            .arg(&runtime_dir)
            .arg("--wm")
            .arg("--worker-stall-ms")
            .arg("1000")
            .arg("--worker-retire-grace-ms")
            .arg("3000");
        if let Some(bus) = bus {
            cmd.arg("--session-bus-address").arg(bus);
        }
        if let Some((width, height)) = output_size {
            cmd.arg("--output-size").arg(format!("{width}x{height}"));
        }
        for (name, value) in envs {
            cmd.env(name, value);
        }
        cmd.env_remove("PIKES_RUNTIME_DIR")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        let child = cmd.spawn().expect("spawn pikes session");
        let pid = child.id();
        let ready = runtime_dir.join("ready");
        wait_until(
            || ready.exists(),
            Duration::from_secs(10),
            "session ready marker",
        )
        .expect("session did not become ready");
        let session = Self {
            runtime_dir,
            child,
            pid,
        };
        session.wait_status(
            |s| {
                s.get("phase").map(String::as_str) == Some("running")
                    && s.get("wm_enabled").map(String::as_str) == Some("1")
            },
            "session running with wm",
        );
        session
    }

    fn ctl(&self, command: &str) -> String {
        ctl::ctl_request(&self.runtime_dir, command).expect("ctl request")
    }

    fn status(&self) -> BTreeMap<String, String> {
        ctl::status(&self.runtime_dir).expect("ctl status")
    }

    fn wait_status<F: FnMut(&BTreeMap<String, String>) -> bool>(
        &self,
        mut pred: F,
        what: &str,
    ) -> BTreeMap<String, String> {
        let deadline = Instant::now() + T;
        loop {
            let status = self.status();
            if pred(&status) {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for {what}; status={status:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn session_env(&self, name: &str, value: &str, runtime: bool) -> String {
        let hex: String = if value.is_empty() {
            "-".to_string()
        } else {
            value.bytes().map(|byte| format!("{byte:02x}")).collect()
        };
        let mut request = format!("session-env {name} {hex}");
        if runtime {
            request.push_str(" runtime");
        }
        self.ctl(&request)
    }

    fn session_exec_response(&self, command: &str, startup: Option<u32>) -> String {
        let hex: String = command.bytes().map(|byte| format!("{byte:02x}")).collect();
        let mut request = format!("session-exec {hex}");
        if let Some(index) = startup {
            request.push_str(&format!(" startup {index}"));
        }
        self.ctl(&request)
    }

    fn session_exec(&self, command: &str, startup: Option<u32>) -> (u32, String) {
        let response = self.session_exec_response(command, startup);
        let pid = response
            .trim()
            .strip_prefix("ok exec pid=")
            .and_then(|raw| raw.split_whitespace().next())
            .and_then(|raw| raw.parse::<u32>().ok())
            .unwrap_or_else(|| panic!("session-exec failed: {response:?}"));
        (pid, response)
    }

    fn quit(&mut self) {
        let _ = ctl::ctl_request(&self.runtime_dir, "quit");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(None) | Err(_) => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
    }
}

impl Drop for TestSession {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = ctl::ctl_request(&self.runtime_dir, "quit");
            let deadline = Instant::now() + Duration::from_millis(500);
            while Instant::now() < deadline {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

struct AdapterProc {
    child: Child,
    request_socket: PathBuf,
}

impl AdapterProc {
    fn spawn(sess: &TestSession, root: &Path, signature: &str) -> Self {
        Self::spawn_at(sess, root, signature, &sess.runtime_dir)
    }

    fn spawn_at(sess: &TestSession, root: &Path, signature: &str, xdg: &Path) -> Self {
        let log_path = root.join(format!("compat-hypr-{signature}.log"));
        let err_path = root.join(format!("compat-hypr-{signature}.err"));
        let err_file = fs::File::create(&err_path).expect("create adapter stderr");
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
            .stderr(Stdio::from(err_file))
            .spawn()
            .expect("spawn pikes-compat-hypr");
        let request_socket = xdg.join("hypr").join(signature).join(".socket.sock");
        wait_until(
            || {
                request_socket.exists()
                    && try_request(&request_socket, "j/status").as_deref()
                        == Ok("{\"configProvider\":\"lua\",\"backend\":\"error\"}")
            },
            T,
            "compat adapter request socket",
        )
        .unwrap_or_else(|e| {
            panic!(
                "{e}; log={:?} err={:?}",
                fs::read_to_string(&log_path).unwrap_or_default(),
                fs::read_to_string(&err_path).unwrap_or_default()
            )
        });
        sess.wait_status(
            |s| {
                s.get("session_identity_signature").map(String::as_str) == Some(signature)
                    && s.get("session_exec_startup_service_initialized")
                        .map(String::as_str)
                        == Some("unknown")
            },
            "adapter signature registered as session identity",
        );
        Self {
            child,
            request_socket,
        }
    }

    fn request(&self, request: &str) -> String {
        try_request(&self.request_socket, request)
            .unwrap_or_else(|e| panic!("adapter request {request:?} failed: {e}"))
    }

    fn dispatch(&self, expression: &str) -> String {
        self.request(&format!("dispatch {expression}"))
    }
}

impl Drop for AdapterProc {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

fn try_request(path: &Path, request: &str) -> Result<String, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;
    let _ = stream.shutdown(Shutdown::Write);
    let mut out = Vec::new();
    stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

fn shell_quote_path(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

fn pkg_config(package: &str, mode: &str) -> Vec<String> {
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

fn compile_gtk_fixture(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).expect("create fixture dir");
    let source = dir.join("gtk_app.c");
    let binary = dir.join("pikes-gtk-env-fixture");
    fs::write(&source, GTK_APP_SRC).expect("write gtk fixture source");
    let mut args = vec!["-O0".to_string(), "-o".to_string()];
    args.push(binary.to_string_lossy().into_owned());
    args.push(source.to_string_lossy().into_owned());
    args.extend(pkg_config("gtk+-3.0", "--cflags"));
    args.extend(pkg_config("gtk+-3.0", "--libs"));
    let output = Command::new("gcc")
        .args(&args)
        .env("TMPDIR", dir)
        .output()
        .expect("run gcc for GTK fixture");
    assert!(
        output.status.success(),
        "gcc GTK fixture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    binary
}

fn seed_session_env(sess: &TestSession, root: &Path, label: &str) {
    let home = root.join(format!("{label}-home"));
    for sub in ["config", "cache", "data", "state"] {
        fs::create_dir_all(home.join(sub)).expect("create home subdir");
    }
    let path = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
    let entries: Vec<(String, String)> = vec![
        ("PATH".into(), path.into()),
        ("HOME".into(), home.to_string_lossy().into_owned()),
        (
            "XDG_CONFIG_HOME".into(),
            home.join("config").to_string_lossy().into_owned(),
        ),
        (
            "XDG_CACHE_HOME".into(),
            home.join("cache").to_string_lossy().into_owned(),
        ),
        (
            "XDG_DATA_HOME".into(),
            home.join("data").to_string_lossy().into_owned(),
        ),
        (
            "XDG_STATE_HOME".into(),
            home.join("state").to_string_lossy().into_owned(),
        ),
        ("LANG".into(), "C.UTF-8".into()),
        ("LC_ALL".into(), "C.UTF-8".into()),
        ("TMPDIR".into(), "/tmp".into()),
        ("SHELL".into(), "/bin/sh".into()),
        ("XDG_SESSION_TYPE".into(), "wayland".into()),
        ("GDK_BACKEND".into(), "wayland".into()),
        ("GDK_GL".into(), "disable".into()),
        ("GDK_SCALE".into(), "1".into()),
        ("NO_AT_BRIDGE".into(), "1".into()),
        ("XMARKER".into(), format!("marker-{label}")),
        ("XCURSOR_THEME".into(), "Adwaita".into()),
        // Conflicting base overlays: none may reach the launched child.
        (
            "WAYLAND_DISPLAY".into(),
            format!("evil-base-display-{label}"),
        ),
        ("WAYLAND_SOCKET".into(), "9".into()),
        (
            "XDG_RUNTIME_DIR".into(),
            format!("/evil/base/runtime-{label}"),
        ),
        (
            "HYPRLAND_INSTANCE_SIGNATURE".into(),
            format!("evil-base-sig-{label}"),
        ),
        ("DISPLAY".into(), ":91".into()),
        (
            "DBUS_SESSION_BUS_ADDRESS".into(),
            format!("unix:path=/evil/base/bus-{label}"),
        ),
    ];
    for (name, value) in &entries {
        let response = sess.session_env(name, value, false);
        assert!(
            response.starts_with("ok env"),
            "session-env {name}: {response}"
        );
    }
    // Conflicting adapter-style runtime config overlay.
    let runtime_entries = [
        (
            "WAYLAND_DISPLAY".to_string(),
            format!("evil-config-display-{label}"),
        ),
        ("WAYLAND_SOCKET".to_string(), "8".to_string()),
        (
            "XDG_RUNTIME_DIR".to_string(),
            format!("/evil/config/runtime-{label}"),
        ),
        (
            "HYPRLAND_INSTANCE_SIGNATURE".to_string(),
            format!("evil-config-sig-{label}"),
        ),
        ("DISPLAY".to_string(), ":92".to_string()),
        (
            "DBUS_SESSION_BUS_ADDRESS".to_string(),
            format!("unix:path=/evil/config/bus-{label}"),
        ),
    ];
    for (name, value) in &runtime_entries {
        let response = sess.session_env(name, value, true);
        assert!(
            response.starts_with("ok env"),
            "session-env runtime {name}: {response}"
        );
    }
}

fn dump_environment(sess: &TestSession, root: &Path, label: &str) -> BTreeMap<String, String> {
    let path = root.join(format!("env-{label}.txt"));
    let command = format!("/usr/bin/env > {}", shell_quote_path(&path));
    sess.session_exec(&command, None);
    wait_until(
        || fs::metadata(&path).is_ok_and(|meta| meta.len() > 0),
        T,
        "environment dump",
    )
    .expect("environment dump");
    let text = fs::read_to_string(&path).expect("read environment dump");
    let mut map = BTreeMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            map.insert(key.to_string(), value.to_string());
        }
    }
    map
}

fn assert_protected_environment(
    dump: &BTreeMap<String, String>,
    sess: &TestSession,
    root: &Path,
    label: &str,
    signature: &str,
    bus: &str,
) {
    let runtime = fs::canonicalize(&sess.runtime_dir).expect("canonical session runtime");
    let expected_display = runtime.join("wayland-0");
    let display = dump
        .get("WAYLAND_DISPLAY")
        .unwrap_or_else(|| panic!("{label}: missing WAYLAND_DISPLAY: {dump:?}"));
    assert!(
        Path::new(display).is_absolute(),
        "{label}: WAYLAND_DISPLAY not absolute: {display:?}"
    );
    assert_eq!(
        display.as_str(),
        expected_display.to_string_lossy().as_ref(),
        "{label}: WAYLAND_DISPLAY must address own session socket"
    );
    assert_eq!(
        dump.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(runtime.to_string_lossy().as_ref()),
        "{label}: XDG_RUNTIME_DIR must be own session runtime"
    );
    assert_eq!(
        dump.get("HYPRLAND_INSTANCE_SIGNATURE").map(String::as_str),
        Some(signature),
        "{label}: adapter signature identity"
    );
    assert_eq!(
        dump.get("DBUS_SESSION_BUS_ADDRESS").map(String::as_str),
        Some(bus),
        "{label}: configured session bus"
    );
    assert!(
        !dump.contains_key("WAYLAND_SOCKET"),
        "{label}: WAYLAND_SOCKET must be removed: {dump:?}"
    );
    assert!(
        !dump.contains_key("DISPLAY"),
        "{label}: DISPLAY must be removed: {dump:?}"
    );
    assert_eq!(
        dump.get("XMARKER").cloned(),
        Some(format!("marker-{label}")),
        "{label}: preserved user marker"
    );
    assert_eq!(
        dump.get("XCURSOR_THEME").map(String::as_str),
        Some("Adwaita"),
        "{label}: preserved config env"
    );
    let home = root.join(format!("{label}-home"));
    assert_eq!(
        dump.get("HOME").map(String::as_str),
        Some(home.to_string_lossy().as_ref()),
        "{label}: preserved HOME"
    );
    assert_eq!(
        dump.get("XDG_CONFIG_HOME").map(String::as_str),
        Some(home.join("config").to_string_lossy().as_ref()),
        "{label}: preserved XDG_CONFIG_HOME"
    );
    assert!(
        dump.get("PATH")
            .is_some_and(|value| value.contains("/usr/bin")),
        "{label}: preserved PATH"
    );
}

fn proc_environ(pid: u32) -> BTreeMap<String, String> {
    let bytes = fs::read(format!("/proc/{pid}/environ")).expect("read /proc environ");
    let mut map = BTreeMap::new();
    for chunk in bytes.split(|byte| *byte == 0) {
        if chunk.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(chunk);
        if let Some((key, value)) = text.split_once('=') {
            map.insert(key.to_string(), value.to_string());
        }
    }
    map
}

fn launch_foot(sess: &TestSession, root: &Path, app_id: &str) -> u32 {
    let out = root.join(format!("{app_id}.out"));
    let err = root.join(format!("{app_id}.err"));
    let command = format!(
        "exec /usr/bin/foot -a '{}' -o 'font=DejaVu Sans Mono:size=8' -o 'pad=0x0' -o 'csd.preferred=none' -w 180x120 /bin/sh -c 'sleep 120' > {} 2> {}",
        app_id,
        shell_quote_path(&out),
        shell_quote_path(&err)
    );
    let (pid, response) = sess.session_exec(&command, None);
    assert!(
        response.starts_with("ok exec pid="),
        "foot launch failed: {response}"
    );
    pid
}

fn launch_gtk(sess: &TestSession, root: &Path, binary: &Path, app_id: &str, title: &str) -> u32 {
    let log = root.join(format!("{app_id}.log"));
    let out = root.join(format!("{app_id}.out"));
    let err = root.join(format!("{app_id}.err"));
    let command = format!(
        "exec {} --log {} --app-id '{}' --title '{}' > {} 2> {}",
        shell_quote_path(binary),
        shell_quote_path(&log),
        app_id,
        title,
        shell_quote_path(&out),
        shell_quote_path(&err)
    );
    let (pid, response) = sess.session_exec(&command, None);
    assert!(
        response.starts_with("ok exec pid="),
        "GTK launch failed: {response}"
    );
    wait_until(
        || {
            fs::read_to_string(&log)
                .unwrap_or_default()
                .lines()
                .any(|line| line == "ready")
        },
        T,
        "GTK fixture ready",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; log={:?} err={:?}",
            fs::read_to_string(&log).unwrap_or_default(),
            fs::read_to_string(&err).unwrap_or_default()
        )
    });
    pid
}

fn clients(adapter: &AdapterProc) -> (Vec<String>, Vec<u32>) {
    let raw = adapter.request("j/clients");
    let value = parse_json(raw.trim_end(), 64 * 1024).expect("parse j/clients");
    let entries = value.as_array().expect("j/clients array");
    let mut classes = Vec::new();
    let mut pids = Vec::new();
    for entry in entries {
        classes.push(
            entry
                .field("class")
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string(),
        );
        pids.push(
            entry
                .field("pid")
                .and_then(JsonValue::as_u64)
                .expect("client pid") as u32,
        );
    }
    (classes, pids)
}

fn client_entry(adapter: &AdapterProc, class: &str) -> Option<JsonValue> {
    let raw = adapter.request("j/clients");
    let value = parse_json(raw.trim_end(), 64 * 1024).expect("parse j/clients");
    value
        .as_array()
        .expect("j/clients array")
        .iter()
        .find(|entry| entry.field("class").and_then(JsonValue::as_str) == Some(class))
        .cloned()
}

fn wait_client_entry<F: Fn(&JsonValue) -> bool>(
    adapter: &AdapterProc,
    class: &str,
    predicate: F,
    what: &str,
) -> JsonValue {
    let deadline = Instant::now() + T;
    loop {
        if let Some(entry) = client_entry(adapter, class) {
            if predicate(&entry) {
                return entry;
            }
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for client {class} {what}; clients={}",
            adapter.request("j/clients")
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_active_class(adapter: &AdapterProc, class: &str, what: &str) {
    let deadline = Instant::now() + T;
    loop {
        let raw = adapter.request("j/activewindow");
        let value = parse_json(raw.trim_end(), 64 * 1024).expect("parse j/activewindow");
        if value.field("class").and_then(JsonValue::as_str) == Some(class) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for active class {class} {what}: {raw}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn kill_pid(pid: u32) {
    if let Some(pid) = rustix::process::Pid::from_raw(pid as i32) {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
    }
}

fn wait_clients(adapter: &AdapterProc, expected: &[&str], what: &str) -> (Vec<String>, Vec<u32>) {
    let deadline = Instant::now() + T;
    loop {
        let (classes, pids) = clients(adapter);
        let matches = classes.len() == expected.len()
            && expected
                .iter()
                .all(|app| classes.iter().any(|class| class == app));
        if matches {
            return (classes, pids);
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for {what}; classes={classes:?} pids={pids:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn state_window_pids(state: &str) -> Vec<u32> {
    state
        .lines()
        .filter_map(|line| line.strip_prefix("window_pid="))
        .filter_map(|rest| rest.rsplit_once(',').and_then(|(_, pid)| pid.parse().ok()))
        .collect()
}

fn first_window_id(state: &str) -> u64 {
    state
        .lines()
        .find_map(|line| line.strip_prefix("window_meta="))
        .and_then(|rest| rest.split(',').nth(1))
        .and_then(|id| id.parse().ok())
        .expect("window_meta id")
}

fn proc_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

const PROBE_SRC: &str = include_str!("fixtures/session_env_probe.c");

fn compile_probe_fixture(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).expect("create probe fixture dir");
    let source = dir.join("session_env_probe.c");
    let binary = dir.join("session-env-probe");
    fs::write(&source, PROBE_SRC).expect("write probe fixture source");
    let output = Command::new("gcc")
        .args(["-O2", "-Wall", "-Wextra", "-o"])
        .arg(&binary)
        .arg(&source)
        .env("TMPDIR", dir)
        .output()
        .expect("run gcc for session env probe fixture");
    assert!(
        output.status.success(),
        "gcc probe fixture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    binary
}

struct UnixService {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    pids: Arc<Mutex<Vec<u32>>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl UnixService {
    fn bind(path: &Path) -> Self {
        if let Some(parent) = path.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)
                .unwrap_or_else(|e| panic!("create socket dir {}: {e}", parent.display()));
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
                .unwrap_or_else(|e| panic!("chmod socket dir {}: {e}", parent.display()));
        }
        let _ = fs::remove_file(path);
        let listener = UnixListener::bind(path)
            .unwrap_or_else(|e| panic!("bind service socket {}: {e}", path.display()));
        listener
            .set_nonblocking(true)
            .expect("nonblocking service listener");
        let stop = Arc::new(AtomicBool::new(false));
        let pids = Arc::new(Mutex::new(Vec::new()));
        let stop_thread = stop.clone();
        let pids_thread = pids.clone();
        let handle = thread::spawn(move || {
            let mut held: Vec<UnixStream> = Vec::new();
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if let Ok(cred) = socket_peercred(&stream) {
                            if let Ok(pid) = u32::try_from(cred.pid.as_raw_pid()) {
                                if pid != 0 {
                                    pids_thread.lock().expect("service pids").push(pid);
                                }
                            }
                        }
                        held.push(stream);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            path: path.to_path_buf(),
            stop,
            pids,
            handle: Some(handle),
        }
    }

    fn accepted(&self) -> Vec<u32> {
        self.pids.lock().expect("service pids").clone()
    }

    fn wait_for(&self, pid: u32, what: &str) {
        wait_until(|| self.accepted().contains(&pid), T, what)
            .unwrap_or_else(|e| panic!("{e}; accepted={:?}", self.accepted()));
    }
}

impl Drop for UnixService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

struct SessionServices {
    bus: UnixService,
    pulse: UnixService,
    pipewire: UnixService,
}

impl SessionServices {
    fn start(desktop_runtime: &Path) -> Self {
        let bus = UnixService::bind(&desktop_runtime.join("bus"));
        let pulse = UnixService::bind(&desktop_runtime.join("pulse/native"));
        let pipewire = UnixService::bind(&desktop_runtime.join("pipewire-0"));
        Self {
            bus,
            pulse,
            pipewire,
        }
    }

    fn wait_for_all(&self, pids: &[u32], label: &str) {
        for service in [&self.bus, &self.pulse, &self.pipewire] {
            for pid in pids {
                service.wait_for(*pid, &format!("{label}: service accepted probe pid {pid}"));
            }
        }
    }

    fn assert_only(&self, expected: &[u32], label: &str) {
        let mut expected_sorted = expected.to_vec();
        expected_sorted.sort_unstable();
        for (name, service) in [
            ("bus", &self.bus),
            ("pulse", &self.pulse),
            ("pipewire", &self.pipewire),
        ] {
            let mut accepted = service.accepted();
            accepted.sort_unstable();
            assert_eq!(
                accepted, expected_sorted,
                "{label}: {name} service accepted unexpected peer pids"
            );
        }
    }
}

struct LuaAdapterProc {
    child: Child,
    stdin: Option<ChildStdin>,
    log: PathBuf,
    config_path: PathBuf,
    base: PathBuf,
    reaped: bool,
}

impl LuaAdapterProc {
    fn spawn(
        sess: &TestSession,
        root: &Path,
        tag: &str,
        signature: &str,
        desktop_runtime: &Path,
        config: &str,
    ) -> Self {
        let base = root.join(format!("lua-adapter-{tag}"));
        let home = base.join("home");
        for dir in [
            home.join(".config"),
            home.join(".local/state"),
            home.join(".local/share"),
            home.join(".cache"),
        ] {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)
                .expect("create lua adapter home dir");
        }
        let config_path = home.join(".config/hyprland.lua");
        fs::write(&config_path, config).expect("write lua adapter config");
        let log = base.join("adapter.log");
        let display = fs::canonicalize(&sess.runtime_dir)
            .expect("canonical session runtime")
            .join("wayland-0");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes-compat-lua"));
        cmd.arg("--runtime-dir")
            .arg(&sess.runtime_dir)
            .arg("--config")
            .arg(&config_path)
            .arg("--home")
            .arg(&home)
            .arg("--omarchy-path")
            .arg("/usr/share/omarchy")
            .arg("--log")
            .arg(&log)
            .arg("--lua-timeout-ms")
            .arg("3000")
            .arg("--config-mode")
            .arg("trusted")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.env_clear()
            .env(
                "PATH",
                "/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            )
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_RUNTIME_DIR", desktop_runtime)
            .env("WAYLAND_DISPLAY", &display)
            .env("HYPRLAND_INSTANCE_SIGNATURE", signature)
            .env("XDG_CURRENT_DESKTOP", "Hyprland")
            .env("OMARCHY_PATH", "/usr/share/omarchy")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp");
        let mut child = cmd.spawn().expect("spawn pikes-compat-lua");
        let stdin = child.stdin.take();
        let adapter = Self {
            child,
            stdin,
            log,
            config_path,
            base,
            reaped: false,
        };
        adapter.wait_log_contains("event ready", "lua adapter ready");
        adapter.wait_log_contains("event install_ok reload=0", "lua adapter initial install");
        adapter
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn log_count(&self, needle: &str) -> usize {
        self.log_text().matches(needle).count()
    }

    fn wait_log_contains(&self, needle: &str, what: &str) {
        wait_until(|| self.log_text().contains(needle), T, what)
            .unwrap_or_else(|e| panic!("{e} ({needle:?}); log={}", self.log_text()));
    }

    fn wait_log_count(&self, needle: &str, count: usize, what: &str) {
        wait_until(|| self.log_count(needle) >= count, T, what).unwrap_or_else(|e| {
            panic!(
                "{e} ({needle:?} count={}); log={}",
                self.log_count(needle),
                self.log_text()
            )
        });
    }

    fn send_stdin(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("lua adapter stdin");
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .expect("write lua adapter stdin");
        stdin.flush().expect("flush lua adapter stdin");
    }

    fn reload(&mut self, config: &str, what: &str) {
        fs::write(&self.config_path, config).expect("rewrite lua adapter config");
        let before = self.log_count("event install_ok reload=1");
        self.send_stdin("reload");
        self.wait_log_count("event install_ok reload=1", before + 1, what);
    }

    fn kill(&mut self) {
        if self.reaped {
            return;
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        self.stdin = None;
        self.reaped = true;
    }
}

impl Drop for LuaAdapterProc {
    fn drop(&mut self) {
        self.kill();
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn lua_env_config(label: &str, marker: &str, event: Option<(&str, &str)>) -> String {
    let mut text = format!("hl.env(\"PIKES_LUA_MARKER\", \"{marker}\")\n");
    for (name, value) in [
        ("WAYLAND_DISPLAY", format!("evil-lua-display-{label}")),
        ("WAYLAND_SOCKET", "7".to_string()),
        ("XDG_RUNTIME_DIR", format!("/evil/lua/runtime-{label}")),
        (
            "HYPRLAND_INSTANCE_SIGNATURE",
            format!("evil-lua-sig-{label}"),
        ),
        ("DISPLAY", ":96".to_string()),
        (
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path=/evil/lua/bus-{label}"),
        ),
    ] {
        text.push_str(&format!("hl.env(\"{name}\", \"{value}\")\n"));
    }
    if let Some((event, command)) = event {
        let escaped = command.replace('\\', "\\\\").replace('"', "\\\"");
        text.push_str(&format!(
            "hl.on(\"{event}\", function()\n  hl.exec_cmd(\"{escaped}\")\nend)\n"
        ));
    }
    text
}

fn probe_output(done: &Path) -> bool {
    fs::read_to_string(done)
        .map(|text| text.lines().any(|line| line == "probe_done=1"))
        .unwrap_or(false)
}

fn wait_probe_output(path: &Path, what: &str) -> BTreeMap<String, String> {
    wait_until(|| probe_output(path), T, what).unwrap_or_else(|e| {
        panic!(
            "{e}; probe output={:?}",
            fs::read_to_string(path).unwrap_or_default()
        )
    });
    let text = fs::read_to_string(path).expect("read probe output");
    let mut map = BTreeMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            map.insert(key.to_string(), value.to_string());
        }
    }
    map
}

fn assert_probe_env(
    dump: &BTreeMap<String, String>,
    sess: &TestSession,
    desktop_runtime: &Path,
    label: &str,
    signature: &str,
    bus: &str,
    marker: &str,
) -> u32 {
    let session_runtime = fs::canonicalize(&sess.runtime_dir).expect("canonical session runtime");
    let expected_display = session_runtime.join("wayland-0");
    let expected_runtime = fs::canonicalize(desktop_runtime).expect("canonical desktop runtime");
    assert_eq!(
        dump.get("WAYLAND_DISPLAY").map(String::as_str),
        Some(expected_display.to_string_lossy().as_ref()),
        "{label}: WAYLAND_DISPLAY must address own Pikes session socket"
    );
    assert_eq!(
        dump.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(expected_runtime.to_string_lossy().as_ref()),
        "{label}: XDG_RUNTIME_DIR must be the real session runtime"
    );
    assert_eq!(
        dump.get("HYPRLAND_INSTANCE_SIGNATURE").map(String::as_str),
        Some(signature),
        "{label}: adapter signature identity"
    );
    assert_eq!(
        dump.get("DBUS_SESSION_BUS_ADDRESS").map(String::as_str),
        Some(bus),
        "{label}: session bus address"
    );
    assert!(
        !dump.contains_key("WAYLAND_SOCKET"),
        "{label}: WAYLAND_SOCKET must be removed"
    );
    assert!(
        !dump.contains_key("DISPLAY"),
        "{label}: DISPLAY must be removed"
    );
    assert_eq!(
        dump.get("PIKES_LUA_MARKER").map(String::as_str),
        Some(marker),
        "{label}: Lua config env overlay"
    );
    let expected_pulse = expected_runtime.join("pulse/native");
    assert_eq!(
        dump.get("PULSE_SERVER").map(String::as_str),
        Some(format!("unix:{}", expected_pulse.display()).as_str()),
        "{label}: inherited Pulse socket preserved"
    );
    assert_eq!(
        dump.get("PIPEWIRE_RUNTIME_DIR").map(String::as_str),
        Some(expected_runtime.to_string_lossy().as_ref()),
        "{label}: inherited PipeWire runtime preserved"
    );
    assert_eq!(
        dump.get("XMARKER").cloned(),
        Some(format!("marker-{label}")),
        "{label}: preserved base env marker"
    );
    for key in [
        "probe_wayland",
        "probe_bus",
        "probe_pulse",
        "probe_pipewire",
        "probe_hypr",
    ] {
        assert_eq!(
            dump.get(key).map(String::as_str),
            Some("ok"),
            "{label}: {key} must connect; dump={dump:?}"
        );
    }
    dump.get("probe_pid")
        .and_then(|raw| raw.parse::<u32>().ok())
        .unwrap_or_else(|| panic!("{label}: missing probe pid: {dump:?}"))
}

fn dispatch_probe(adapter: &AdapterProc, probe: &Path, out: &Path, keep: bool, what: &str) {
    let command = if keep {
        format!(
            "PIKES_PROBE_KEEP=1 exec {} {}",
            shell_quote_path(probe),
            shell_quote_path(out)
        )
    } else {
        format!("exec {} {}", shell_quote_path(probe), shell_quote_path(out))
    };
    let response = adapter.dispatch(&format!("hl.dsp.exec_cmd(\"{command}\")"));
    assert_eq!(
        response.trim(),
        "ok",
        "{what}: adapter dispatch failed: {response:?}"
    );
}

fn socket_fd_count(pid: u32) -> usize {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| {
                    fs::read_link(entry.path())
                        .map(|target| target.to_string_lossy().starts_with("socket:["))
                        .unwrap_or(false)
                })
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn two_sessions_enforce_protected_launch_identity_and_client_isolation() {
    let root = TempRoot::new("isolation");
    let gtk_bin = compile_gtk_fixture(&root.path().join("fixtures"));

    let evil_env = |label: &str| -> Vec<(&'static str, String)> {
        vec![
            ("WAYLAND_DISPLAY", format!("evil-inherited-display-{label}")),
            (
                "WAYLAND_SOCKET",
                format!("{}", if label == "a" { 6 } else { 5 }),
            ),
            (
                "XDG_RUNTIME_DIR",
                format!("/evil/inherited/runtime-{label}"),
            ),
            (
                "HYPRLAND_INSTANCE_SIGNATURE",
                format!("evil-inherited-sig-{label}"),
            ),
            (
                "DISPLAY",
                if label == "a" { ":93" } else { ":94" }.to_string(),
            ),
            (
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path=/evil/inherited/bus-{label}"),
            ),
        ]
    };
    let bus_a = format!("unix:path={}/pikes-session-bus-a", root.path().display());
    let bus_b = format!("unix:path={}/pikes-session-bus-b", root.path().display());
    let mut sess_a = TestSession::launch(root.path(), "a", &evil_env("a"), Some(&bus_a));
    let mut sess_b = TestSession::launch(root.path(), "b", &evil_env("b"), Some(&bus_b));

    seed_session_env(&sess_a, root.path(), "a");
    seed_session_env(&sess_b, root.path(), "b");

    let sig_a = "pikes-env-session-a";
    let sig_b = "pikes-env-session-b";
    let adapter_a = AdapterProc::spawn(&sess_a, root.path(), sig_a);
    let adapter_b = AdapterProc::spawn(&sess_b, root.path(), sig_b);

    // Session identity is session-owned: same signature is idempotent, a
    // conflicting replacement is rejected and the original identity remains.
    assert_eq!(
        sess_a
            .ctl("session-identity signature pikes-env-session-a")
            .trim(),
        "ok identity"
    );
    assert_eq!(
        sess_a
            .ctl("session-identity signature pikes-env-other")
            .trim(),
        "err identity conflict"
    );
    assert_eq!(
        sess_a.status()["session_identity_signature"],
        sig_a,
        "conflicting identity must not replace original"
    );
    assert_eq!(sess_b.status()["session_identity_signature"], sig_b);

    // Authority environments still carry their deliberately conflicting
    // inherited values (the session launch overlay never mutates them).
    let authority_env_a = proc_environ(sess_a.pid);
    let authority_env_b = proc_environ(sess_b.pid);
    assert_eq!(
        authority_env_a.get("WAYLAND_DISPLAY").map(String::as_str),
        Some("evil-inherited-display-a")
    );
    assert_eq!(
        authority_env_a.get("DISPLAY").map(String::as_str),
        Some(":93")
    );
    assert_eq!(
        authority_env_a
            .get("DBUS_SESSION_BUS_ADDRESS")
            .map(String::as_str),
        Some("unix:path=/evil/inherited/bus-a")
    );
    assert_eq!(
        authority_env_b.get("WAYLAND_DISPLAY").map(String::as_str),
        Some("evil-inherited-display-b")
    );
    assert_eq!(
        authority_env_b
            .get("HYPRLAND_INSTANCE_SIGNATURE")
            .map(String::as_str),
        Some("evil-inherited-sig-b")
    );

    let dump_a = dump_environment(&sess_a, root.path(), "a");
    let dump_b = dump_environment(&sess_b, root.path(), "b");
    assert_protected_environment(&dump_a, &sess_a, root.path(), "a", sig_a, &bus_a);
    assert_protected_environment(&dump_b, &sess_b, root.path(), "b", sig_b, &bus_b);
    assert_ne!(dump_a.get("WAYLAND_DISPLAY"), dump_b.get("WAYLAND_DISPLAY"));
    assert_ne!(dump_a.get("XDG_RUNTIME_DIR"), dump_b.get("XDG_RUNTIME_DIR"));
    assert_ne!(
        dump_a.get("HYPRLAND_INSTANCE_SIGNATURE"),
        dump_b.get("HYPRLAND_INSTANCE_SIGNATURE")
    );
    assert_ne!(
        dump_a.get("DBUS_SESSION_BUS_ADDRESS"),
        dump_b.get("DBUS_SESSION_BUS_ADDRESS")
    );

    // Real unmodified foot and GTK3 clients are launched by each session's
    // authority through session-exec and must connect only to that session.
    let foot_a_pid = launch_foot(&sess_a, root.path(), "pikes-env-foot-a");
    let gtk_a_pid = launch_gtk(
        &sess_a,
        root.path(),
        &gtk_bin,
        "pikes-env-gtk-a",
        "Pikes Env GTK A",
    );
    let foot_b_pid = launch_foot(&sess_b, root.path(), "pikes-env-foot-b");
    let gtk_b_pid = launch_gtk(
        &sess_b,
        root.path(),
        &gtk_bin,
        "pikes-env-gtk-b",
        "Pikes Env GTK B",
    );
    let (_, clients_a_pids) = wait_clients(
        &adapter_a,
        &["pikes-env-foot-a", "pikes-env-gtk-a"],
        "session A clients only",
    );
    let (_, clients_b_pids) = wait_clients(
        &adapter_b,
        &["pikes-env-foot-b", "pikes-env-gtk-b"],
        "session B clients only",
    );
    let expected_a = [foot_a_pid, gtk_a_pid];
    let expected_b = [foot_b_pid, gtk_b_pid];
    for pid in expected_a {
        assert!(
            clients_a_pids.contains(&pid),
            "session A client pid {pid} missing from A clients {clients_a_pids:?}"
        );
        assert!(
            !clients_b_pids.contains(&pid),
            "session A client pid {pid} leaked into B clients {clients_b_pids:?}"
        );
    }
    for pid in expected_b {
        assert!(
            clients_b_pids.contains(&pid),
            "session B client pid {pid} missing from B clients {clients_b_pids:?}"
        );
        assert!(
            !clients_a_pids.contains(&pid),
            "session B client pid {pid} leaked into A clients {clients_a_pids:?}"
        );
    }
    assert_eq!(clients_a_pids.len(), 2, "session A only its own clients");
    assert_eq!(clients_b_pids.len(), 2, "session B only its own clients");
    let status_a = sess_a.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("2"),
        "session A two active client connections",
    );
    let status_b = sess_b.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("2"),
        "session B two active client connections",
    );
    assert_eq!(status_a["active_connections"], "2");
    assert_eq!(status_b["active_connections"], "2");
    assert_ne!(
        status_a["authority_session_id"],
        status_b["authority_session_id"]
    );

    let state_a = sess_a.ctl("omarchy-state");
    let state_b = sess_b.ctl("omarchy-state");
    let mut pids_a = state_window_pids(&state_a);
    pids_a.sort_unstable();
    let mut expected_a_sorted = expected_a.to_vec();
    expected_a_sorted.sort_unstable();
    assert_eq!(
        pids_a, expected_a_sorted,
        "session A omarchy-state windows only its own pids"
    );
    let mut pids_b = state_window_pids(&state_b);
    pids_b.sort_unstable();
    let mut expected_b_sorted = expected_b.to_vec();
    expected_b_sorted.sort_unstable();
    assert_eq!(
        pids_b, expected_b_sorted,
        "session B omarchy-state windows only its own pids"
    );
    assert!(pids_a.iter().all(|pid| !pids_b.contains(pid)));

    // Control target identity cannot cross sessions: using session B's
    // authority_session_id against session A's runtime is refused.
    let window_id_a = first_window_id(&state_a);
    let sid_b = status_b["authority_session_id"].clone();
    let cross = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args([
            "input",
            "--window",
            &window_id_a.to_string(),
            "--session",
            &sid_b,
            "--runtime-dir",
            sess_a.runtime_dir.to_str().expect("runtime dir utf8"),
            "move",
            "10",
            "10",
        ])
        .output()
        .expect("run cross-session input CLI");
    assert!(
        !cross.status.success(),
        "cross-session input unexpectedly succeeded: stdout={} stderr={}",
        String::from_utf8_lossy(&cross.stdout),
        String::from_utf8_lossy(&cross.stderr)
    );
    let cross_text = format!(
        "{}{}",
        String::from_utf8_lossy(&cross.stdout),
        String::from_utf8_lossy(&cross.stderr)
    );
    let cross_lower = cross_text.to_ascii_lowercase();
    assert!(
        cross_lower.contains("session") || cross_lower.contains("unauthorized"),
        "cross-session refusal must be explicit: {cross_text:?}"
    );

    // Clean shutdown terminates every tracked session child (real foot/GTK).
    sess_a.quit();
    sess_b.quit();
    drop(adapter_a);
    drop(adapter_b);
    for (pid, what) in [
        (foot_a_pid, "session A foot"),
        (gtk_a_pid, "session A GTK"),
        (foot_b_pid, "session B foot"),
        (gtk_b_pid, "session B GTK"),
    ] {
        wait_until(
            || !proc_alive(pid),
            Duration::from_secs(10),
            "session child terminated on clean shutdown",
        )
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    }
}

#[test]
fn startup_dedup_reports_accepted_once_without_claiming_initialization() {
    let root = TempRoot::new("startup");
    let mut sess = TestSession::launch(root.path(), "startup", &[], None);
    let proof = root.path().join("startup-proof.txt");
    let command = format!("printf 'once\\n' >> {}", shell_quote_path(&proof));
    let (pid, first) = sess.session_exec(&command, Some(7));
    assert!(pid > 0 && first.starts_with("ok exec pid="), "{first}");
    wait_until(
        || {
            fs::read_to_string(&proof)
                .map(|text| text.lines().filter(|line| *line == "once").count() == 1)
                .unwrap_or(false)
        },
        T,
        "first startup command ran",
    )
    .expect("first startup command ran");
    let second = sess.session_exec_response(&command, Some(7));
    assert_eq!(
        second.trim(),
        "ok exec skipped startup=7 accepted_once=1 service_initialized=unknown"
    );
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(
        fs::read_to_string(&proof)
            .expect("read startup proof")
            .lines()
            .filter(|line| *line == "once")
            .count(),
        1,
        "duplicate startup index must not spawn"
    );
    let status = sess.status();
    assert_eq!(status["session_exec_startup"], "1");
    assert_eq!(status["session_exec_startup_skipped"], "1");
    assert_eq!(
        status["session_exec_startup_service_initialized"],
        "unknown"
    );
    assert_eq!(status["session_identity_signature"], "-");
    assert_eq!(status["session_bus_configured"], "0");
    assert_eq!(
        sess.ctl("session-identity signature bad/sig").trim(),
        "err identity invalid"
    );
    assert_eq!(
        sess.ctl("session-identity unknown value").trim(),
        "err identity usage"
    );
    assert_eq!(
        sess.ctl("session-identity signature sig-without-adapter")
            .trim(),
        "ok identity"
    );
    let status = sess.status();
    assert_eq!(status["session_identity_signature"], "sig-without-adapter");
    sess.quit();
}

#[test]
fn default_launch_inherits_real_session_runtime_and_bus_per_session() {
    let root = TempRoot::new("default-launch-env");
    let mut sessions = Vec::new();
    for label in ["a", "b"] {
        let desktop_runtime = root.path().join(format!("desktop-{label}"));
        DirBuilder::new()
            .mode(0o700)
            .create(&desktop_runtime)
            .expect("create desktop runtime");
        let bus = format!(
            "unix:path={}",
            root.path().join(format!("session-bus-{label}")).display()
        );
        let envs = [
            (
                "XDG_RUNTIME_DIR",
                desktop_runtime.to_string_lossy().into_owned(),
            ),
            ("DBUS_SESSION_BUS_ADDRESS", bus.clone()),
            (
                "PULSE_SERVER",
                format!(
                    "unix:{}",
                    root.path().join(format!("pulse-{label}")).display()
                ),
            ),
        ];
        let sess = TestSession::launch(root.path(), label, &envs, None);
        // Conflicting overlays must not replace the inherited session services
        // or the protected Pikes Wayland/Hyprland identity.
        assert!(sess
            .session_env("XDG_RUNTIME_DIR", "/evil/overlay-runtime", false)
            .starts_with("ok env"));
        assert!(sess
            .session_env(
                "DBUS_SESSION_BUS_ADDRESS",
                "unix:path=/evil/overlay-bus",
                true
            )
            .starts_with("ok env"));
        let dump = dump_environment(&sess, root.path(), label);
        let expected_runtime =
            fs::canonicalize(&desktop_runtime).expect("canonical desktop runtime");
        assert_eq!(
            dump.get("XDG_RUNTIME_DIR").map(String::as_str),
            Some(expected_runtime.to_string_lossy().as_ref()),
            "{label}: default launch must preserve the real session runtime"
        );
        assert_eq!(
            dump.get("DBUS_SESSION_BUS_ADDRESS").map(String::as_str),
            Some(bus.as_str()),
            "{label}: default launch must preserve the inherited session bus"
        );
        let expected_pulse = format!(
            "unix:{}",
            root.path().join(format!("pulse-{label}")).display()
        );
        assert_eq!(
            dump.get("PULSE_SERVER").map(String::as_str),
            Some(expected_pulse.as_str()),
            "{label}: inherited audio socket must be preserved"
        );
        let own_display = fs::canonicalize(&sess.runtime_dir)
            .expect("canonical session runtime")
            .join("wayland-0");
        assert_eq!(
            dump.get("WAYLAND_DISPLAY").map(String::as_str),
            Some(own_display.to_string_lossy().as_ref()),
            "{label}: applications always target their own Pikes Wayland socket"
        );
        assert!(!dump.contains_key("WAYLAND_SOCKET"));
        assert!(!dump.contains_key("DISPLAY"));
        sessions.push((label.to_string(), sess, expected_runtime));
    }
    assert_ne!(sessions[0].1.runtime_dir, sessions[1].1.runtime_dir);
    assert_ne!(sessions[0].2, sessions[1].2);
    for (_, mut sess, _) in sessions {
        sess.quit();
    }
}

#[test]
fn default_launch_services_reload_and_adapter_replacement_end_to_end() {
    let root = TempRoot::new("launch-svc");
    let probe = compile_probe_fixture(&root.path().join("fixtures"));
    let mut rigs = Vec::new();
    for label in ["a", "b"] {
        let desktop_raw = root.path().join(format!("desktop-{label}"));
        DirBuilder::new()
            .mode(0o700)
            .create(&desktop_raw)
            .expect("create desktop runtime");
        fs::set_permissions(&desktop_raw, fs::Permissions::from_mode(0o700))
            .expect("chmod desktop runtime");
        let desktop_runtime = fs::canonicalize(&desktop_raw).expect("canonical desktop runtime");
        let services = SessionServices::start(&desktop_runtime);
        let bus_path = desktop_runtime.join("bus");
        let pulse_path = desktop_runtime.join("pulse/native");
        let bus = format!("unix:path={}", bus_path.display());
        let inherited = [
            ("WAYLAND_DISPLAY", format!("evil-inherited-display-{label}")),
            (
                "WAYLAND_SOCKET",
                if label == "a" { "6" } else { "5" }.to_string(),
            ),
            (
                "XDG_RUNTIME_DIR",
                desktop_runtime.to_string_lossy().into_owned(),
            ),
            (
                "HYPRLAND_INSTANCE_SIGNATURE",
                format!("evil-inherited-sig-{label}"),
            ),
            (
                "DISPLAY",
                if label == "a" { ":93" } else { ":94" }.to_string(),
            ),
            ("DBUS_SESSION_BUS_ADDRESS", bus.clone()),
            ("PULSE_SERVER", format!("unix:{}", pulse_path.display())),
            (
                "PIPEWIRE_RUNTIME_DIR",
                desktop_runtime.to_string_lossy().into_owned(),
            ),
        ];
        let sess = TestSession::launch(root.path(), label, &inherited, None);
        seed_session_env(&sess, root.path(), label);
        let signature = format!("pikes-svc-{label}-{}", std::process::id());
        let hypr = AdapterProc::spawn_at(&sess, root.path(), &signature, &desktop_runtime);
        assert_eq!(sess.status()["session_identity_signature"], signature);

        // Actual Lua adapter path: conflicting hl.env config overlay plus the
        // stock startup exec action must still launch into the protected
        // session identity and reach every session service socket.
        let initial_out = root.path().join(format!("probe-{label}-initial.txt"));
        let initial_cmd = format!(
            "exec {} {}",
            shell_quote_path(&probe),
            shell_quote_path(&initial_out)
        );
        let config1 = lua_env_config(
            label,
            &format!("marker-{label}-1"),
            Some(("hyprland.start", &initial_cmd)),
        );
        let mut lua = LuaAdapterProc::spawn(
            &sess,
            root.path(),
            &format!("{label}-1"),
            &signature,
            &desktop_runtime,
            &config1,
        );
        let dump = wait_probe_output(&initial_out, &format!("{label}: Lua startup probe"));
        let pid1 = assert_probe_env(
            &dump,
            &sess,
            &desktop_runtime,
            label,
            &signature,
            &bus,
            &format!("marker-{label}-1"),
        );
        services.wait_for_all(&[pid1], &format!("{label}: initial"));
        wait_until(
            || !proc_alive(pid1),
            T,
            &format!("{label}: initial probe exit"),
        )
        .expect("initial probe exit");

        // Accepted Lua config reload: the reloaded config re-applies
        // conflicting protected variables and its config.reloaded action
        // still launches with the protected environment.
        let reload_out = root.path().join(format!("probe-{label}-reload.txt"));
        let reload_cmd = format!(
            "exec {} {}",
            shell_quote_path(&probe),
            shell_quote_path(&reload_out)
        );
        let config2 = lua_env_config(
            label,
            &format!("marker-{label}-2"),
            Some(("config.reloaded", &reload_cmd)),
        );
        lua.reload(&config2, &format!("{label}: lua config reload"));
        let dump = wait_probe_output(&reload_out, &format!("{label}: reload probe"));
        let pid2 = assert_probe_env(
            &dump,
            &sess,
            &desktop_runtime,
            label,
            &signature,
            &bus,
            &format!("marker-{label}-2"),
        );
        services.wait_for_all(&[pid2], &format!("{label}: reload"));
        wait_until(
            || !proc_alive(pid2),
            T,
            &format!("{label}: reload probe exit"),
        )
        .expect("reload probe exit");

        // A long-lived application retains its Wayland connection and service
        // sockets across adapter replacement and later launches.
        let keep_out = root.path().join(format!("probe-{label}-keep.txt"));
        dispatch_probe(
            &hypr,
            &probe,
            &keep_out,
            true,
            &format!("{label}: keep probe"),
        );
        let dump = wait_probe_output(&keep_out, &format!("{label}: keep probe"));
        let keep_pid = assert_probe_env(
            &dump,
            &sess,
            &desktop_runtime,
            label,
            &signature,
            &bus,
            &format!("marker-{label}-2"),
        );
        services.wait_for_all(&[keep_pid], &format!("{label}: keep"));
        let keep_sockets = socket_fd_count(keep_pid);
        assert!(
            keep_sockets >= 5,
            "{label}: keep probe expected retained sockets, found {keep_sockets}"
        );

        // Replace the Hypr adapter with the same session signature: identity
        // stays session-owned and new launches still discover its socket from
        // the real XDG_RUNTIME_DIR.
        let identity_before = sess.status()["session_identity_signature"].clone();
        drop(hypr);
        let hypr2 = AdapterProc::spawn_at(&sess, root.path(), &signature, &desktop_runtime);
        assert_eq!(
            sess.status()["session_identity_signature"],
            identity_before,
            "{label}: adapter replacement must not change session identity"
        );
        let replaced_hypr_out = root.path().join(format!("probe-{label}-hypr-replaced.txt"));
        dispatch_probe(
            &hypr2,
            &probe,
            &replaced_hypr_out,
            false,
            &format!("{label}: hypr replacement probe"),
        );
        let dump = wait_probe_output(
            &replaced_hypr_out,
            &format!("{label}: hypr replacement probe"),
        );
        let pid3 = assert_probe_env(
            &dump,
            &sess,
            &desktop_runtime,
            label,
            &signature,
            &bus,
            &format!("marker-{label}-2"),
        );
        services.wait_for_all(&[pid3], &format!("{label}: hypr replacement"));
        wait_until(
            || !proc_alive(pid3),
            T,
            &format!("{label}: hypr replacement probe exit"),
        )
        .expect("hypr replacement probe exit");
        assert!(
            proc_alive(keep_pid),
            "{label}: existing app must survive Hypr adapter replacement"
        );
        assert!(
            socket_fd_count(keep_pid) >= keep_sockets,
            "{label}: existing app lost session sockets after Hypr adapter replacement"
        );

        // Replace the Lua adapter too: its config env overlay is re-applied
        // and subsequent launches still receive the protected identity.
        lua.kill();
        let config3 = lua_env_config(label, &format!("marker-{label}-3"), None);
        let lua2 = LuaAdapterProc::spawn(
            &sess,
            root.path(),
            &format!("{label}-2"),
            &signature,
            &desktop_runtime,
            &config3,
        );
        let replaced_lua_out = root.path().join(format!("probe-{label}-lua-replaced.txt"));
        dispatch_probe(
            &hypr2,
            &probe,
            &replaced_lua_out,
            false,
            &format!("{label}: lua replacement probe"),
        );
        let dump = wait_probe_output(
            &replaced_lua_out,
            &format!("{label}: lua replacement probe"),
        );
        let pid4 = assert_probe_env(
            &dump,
            &sess,
            &desktop_runtime,
            label,
            &signature,
            &bus,
            &format!("marker-{label}-3"),
        );
        services.wait_for_all(&[pid4], &format!("{label}: lua replacement"));
        wait_until(
            || !proc_alive(pid4),
            T,
            &format!("{label}: lua replacement probe exit"),
        )
        .expect("lua replacement probe exit");
        assert!(
            proc_alive(keep_pid),
            "{label}: existing app must survive Lua adapter replacement"
        );
        assert!(
            socket_fd_count(keep_pid) >= keep_sockets,
            "{label}: existing app lost session sockets after Lua adapter replacement"
        );

        let expected_pids = vec![pid1, pid2, keep_pid, pid3, pid4];
        services.wait_for_all(&expected_pids, &format!("{label}: all probes"));
        rigs.push(LaunchRig {
            label: label.to_string(),
            desktop_runtime,
            bus,
            signature,
            sess,
            services,
            _hypr: hypr2,
            _lua: lua2,
            expected_pids,
            keep_pid,
        });
    }

    assert_ne!(rigs[0].sess.runtime_dir, rigs[1].sess.runtime_dir);
    assert_ne!(rigs[0].desktop_runtime, rigs[1].desktop_runtime);
    assert_ne!(rigs[0].bus, rigs[1].bus);
    assert_ne!(rigs[0].signature, rigs[1].signature);
    for rig in &rigs {
        rig.services.assert_only(&rig.expected_pids, &rig.label);
    }
    for pid in &rigs[0].expected_pids {
        assert!(
            !rigs[1].expected_pids.contains(pid),
            "session A probe pid {pid} leaked into session B"
        );
    }
    for rig in &mut rigs {
        rig.sess.quit();
    }
    for rig in &rigs {
        wait_until(
            || !proc_alive(rig.keep_pid),
            Duration::from_secs(10),
            "keep probe terminated on clean shutdown",
        )
        .unwrap_or_else(|e| panic!("{}: {e}", rig.label));
    }
}

struct LaunchRig {
    label: String,
    desktop_runtime: PathBuf,
    bus: String,
    signature: String,
    sess: TestSession,
    services: SessionServices,
    _hypr: AdapterProc,
    _lua: LuaAdapterProc,
    expected_pids: Vec<u32>,
    keep_pid: u32,
}

#[test]
fn adapter_exec_cmd_placement_maps_float_size_special_and_focus() {
    let root = TempRoot::new("ep");
    let gtk_bin = compile_gtk_fixture(&root.path().join("fixtures"));
    let mut sess = TestSession::launch_sized(root.path(), "ep", &[], None, Some((1400, 900)));
    seed_session_env(&sess, root.path(), "ep");
    let signature = format!("pikes-ep-{}", std::process::id());
    let adapter = AdapterProc::spawn(&sess, root.path(), &signature);

    let _base_pid = launch_gtk(
        &sess,
        root.path(),
        &gtk_bin,
        "pikes.placed.base",
        "Placed Base",
    );
    let _ = wait_client_entry(
        &adapter,
        "pikes.placed.base",
        |entry| entry.field("visible").and_then(JsonValue::as_bool) == Some(true),
        "base window visible",
    );
    wait_active_class(&adapter, "pikes.placed.base", "base focused");

    // (a) Consumer-style setsid bash wrapper with float + no_initial_focus +
    // size table; the spawned descendant carries the launch token in environ.
    let float_log = root.path().join("placed-float.log");
    let float_command = format!(
        "setsid bash -c 'exec {} --log {} --app-id pikes.placed.float --title PlacedFloat --resizable'",
        gtk_bin.display(),
        float_log.display()
    );
    let response = adapter.dispatch(&format!(
        "hl.dsp.exec_cmd(\"{float_command}\", {{ float = true, no_initial_focus = true, size = {{ 1280, 800 }} }})"
    ));
    assert_eq!(response, "ok", "float placement dispatch: {response:?}");
    let float_entry = wait_client_entry(
        &adapter,
        "pikes.placed.float",
        |entry| {
            let floating = entry
                .field("floating")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false);
            let size = entry
                .field("size")
                .and_then(JsonValue::as_array)
                .map(|parts| {
                    (
                        parts.first().and_then(JsonValue::as_u64),
                        parts.get(1).and_then(JsonValue::as_u64),
                    )
                });
            floating && size == Some((Some(1280), Some(800)))
        },
        "floating 1280x800 client",
    );
    let float_pid = float_entry
        .field("pid")
        .and_then(JsonValue::as_u64)
        .expect("float client pid") as u32;
    wait_active_class(&adapter, "pikes.placed.base", "focus stays on base");

    // (b) Special workspace silent placement stays hidden and does not change
    // the active normal workspace; toggling qconsole reveals the window.
    let special_log = root.path().join("placed-special.log");
    let special_command = format!(
        "exec {} --log {} --app-id pikes.placed.special --title PlacedSpecial",
        gtk_bin.display(),
        special_log.display()
    );
    let response = adapter.dispatch(&format!(
        "hl.dsp.exec_cmd(\"{special_command}\", {{ workspace = \"special:qconsole silent\" }})"
    ));
    assert_eq!(response, "ok", "special placement dispatch: {response:?}");
    let special_entry = wait_client_entry(
        &adapter,
        "pikes.placed.special",
        |entry| {
            let workspace = entry.field("workspace");
            let hidden = entry.field("visible").and_then(JsonValue::as_bool) == Some(false);
            hidden
                && workspace
                    .and_then(|ws| ws.field("type"))
                    .and_then(JsonValue::as_str)
                    == Some("special")
                && workspace
                    .and_then(|ws| ws.field("name"))
                    .and_then(JsonValue::as_str)
                    == Some("special:qconsole")
        },
        "hidden qconsole client",
    );
    let special_pid = special_entry
        .field("pid")
        .and_then(JsonValue::as_u64)
        .expect("special client pid") as u32;
    let status = sess.status();
    assert_eq!(status["workspace"], "1", "active workspace unchanged");
    assert_eq!(status["wm_special_active"], "-", "qconsole not activated");
    assert_eq!(
        adapter.dispatch("hl.dsp.workspace.toggle_special(\"qconsole\")"),
        "ok"
    );
    let status = sess.wait_status(
        |s| s.get("wm_special_active").map(String::as_str) == Some("qconsole"),
        "qconsole revealed",
    );
    assert_eq!(status["workspace"], "1");
    let _ = wait_client_entry(
        &adapter,
        "pikes.placed.special",
        |entry| entry.field("visible").and_then(JsonValue::as_bool) == Some(true),
        "qconsole client visible after activation",
    );

    // (c) Unsupported option keys/types fail closed and spawn nothing.
    let marker = root.path().join("placement-never.txt");
    for options in [
        "{ opacity = \"1 1\" }",
        "{ float = \"yes\" }",
        "{ floating = true, float = false }",
        "{ workspace = \"special:bad name\" }",
        "{ size = { 0, 100 } }",
        "{ unknown = true }",
        "{ float = true, }",
    ] {
        let expression = format!(
            "hl.dsp.exec_cmd(\"printf placed > {}\", {options})",
            marker.display()
        );
        let response = adapter.dispatch(&expression);
        assert!(
            response != "ok" && !response.starts_with("ok"),
            "options {options} must be refused: {response:?}"
        );
    }
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        !marker.exists(),
        "refused exec_cmd options must not spawn a process"
    );

    kill_pid(float_pid);
    kill_pid(special_pid);
    sess.quit();
}

#[test]
fn invalid_session_bus_address_cli_is_rejected() {
    let root = TempRoot::new("bad-bus");
    let runtime = root.path().join("runtime");
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args([
            "session",
            "--runtime-dir",
            runtime.to_str().expect("runtime utf8"),
            "--session-bus-address",
            "unix:path=/tmp/bad\nbus",
        ])
        .stdin(Stdio::null())
        .output()
        .expect("run pikes session with invalid bus");
    assert!(!output.status.success(), "invalid bus must be rejected");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--session-bus-address"),
        "invalid bus error must name option: {stderr:?}"
    );
}
