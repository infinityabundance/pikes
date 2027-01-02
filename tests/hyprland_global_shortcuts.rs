//! Default-suite tests for bounded real `hyprland_global_shortcuts_v1` (v1)
//! authority support: global advertisement, registration/duplicate protocol
//! error, metadata bounds, manager/shortcut bounds, manager destroy keeping
//! shortcuts, shortcut destroy, disconnect cleanup, lock suppression/release
//! cleanup, worker SIGKILL preservation and adapter global-binding dispatch
//! with exact pressed/released timestamp pairing.

mod common;

mod generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod client {
        use wayland_client;
        use wayland_client::protocol::*;

        pub mod __interfaces {
            use wayland_client::backend as wayland_backend;
            use wayland_client::protocol::__interfaces::*;

            wayland_scanner::generate_interfaces!(
                "protocols/hyprland/hyprland-global-shortcuts-v1.xml"
            );
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!(
            "protocols/hyprland/hyprland-global-shortcuts-v1.xml"
        );
    }
}

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::{LockFixtureClient, SessionProc};
use generated::client::hyprland_global_shortcut_v1::{self, HyprlandGlobalShortcutV1};
use generated::client::hyprland_global_shortcuts_manager_v1::{
    self, HyprlandGlobalShortcutsManagerV1,
};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};

const T: Duration = Duration::from_secs(10);
const MOD_SUPER: u32 = 64;
const KEY_COMMA: u32 = 51;
const KEY_SLASH: u32 = 53;
const KEY_G: u32 = 34;
const KEY_M: u32 = 50;
const KEY_PERIOD: u32 = 52;
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const MAX_MANAGERS: usize = 16;
const MAX_MANAGERS_PER_CONNECTION: usize = 4;
const MAX_SHORTCUTS_PER_MANAGER: usize = 64;
const MAX_SHORTCUTS_PER_CONNECTION: usize = 128;
const MAX_SHORTCUTS_GLOBAL: usize = 256;

#[derive(Default)]
struct ShortcutObs {
    pressed: Vec<(u32, u32, u32)>,
    released: Vec<(u32, u32, u32)>,
}

#[derive(Default)]
struct ShortcutState {
    shortcuts: BTreeMap<u32, ShortcutObs>,
}

impl ShortcutState {
    fn pressed_count(&self, id: u32) -> usize {
        self.shortcuts
            .get(&id)
            .map(|obs| obs.pressed.len())
            .unwrap_or(0)
    }

    fn released_count(&self, id: u32) -> usize {
        self.shortcuts
            .get(&id)
            .map(|obs| obs.released.len())
            .unwrap_or(0)
    }

    fn pressed(&self, id: u32) -> Vec<(u32, u32, u32)> {
        self.shortcuts
            .get(&id)
            .map(|obs| obs.pressed.clone())
            .unwrap_or_default()
    }

    fn released(&self, id: u32) -> Vec<(u32, u32, u32)> {
        self.shortcuts
            .get(&id)
            .map(|obs| obs.released.clone())
            .unwrap_or_default()
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ShortcutState {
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

impl Dispatch<HyprlandGlobalShortcutsManagerV1, ()> for ShortcutState {
    fn event(
        _state: &mut Self,
        _proxy: &HyprlandGlobalShortcutsManagerV1,
        _event: hyprland_global_shortcuts_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<HyprlandGlobalShortcutV1, ()> for ShortcutState {
    fn event(
        state: &mut Self,
        proxy: &HyprlandGlobalShortcutV1,
        event: hyprland_global_shortcut_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let obs = state.shortcuts.entry(proxy.id().protocol_id()).or_default();
        match event {
            hyprland_global_shortcut_v1::Event::Pressed {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => obs.pressed.push((tv_sec_hi, tv_sec_lo, tv_nsec)),
            hyprland_global_shortcut_v1::Event::Released {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => obs.released.push((tv_sec_hi, tv_sec_lo, tv_nsec)),
        }
    }
}

struct ShortcutClient {
    conn: Connection,
    event_queue: EventQueue<ShortcutState>,
    state: ShortcutState,
    globals: GlobalList,
    managers: Vec<HyprlandGlobalShortcutsManagerV1>,
    shortcuts: BTreeMap<u32, HyprlandGlobalShortcutV1>,
}

impl ShortcutClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        Self::connect_with_managers(socket_path, 1)
    }

    fn connect_with_managers(socket_path: &Path, manager_count: usize) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<ShortcutState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let mut managers = Vec::with_capacity(manager_count);
        for _ in 0..manager_count {
            let manager: HyprlandGlobalShortcutsManagerV1 = globals
                .bind(&qh, 1..=1, ())
                .map_err(|e| format!("bind global shortcuts manager: {e:?}"))?;
            managers.push(manager);
        }
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: ShortcutState::default(),
            globals,
            managers,
            shortcuts: BTreeMap::new(),
        };
        client.roundtrip()?;
        Ok(client)
    }

    fn advertised_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_manager(&mut self) -> Result<usize, String> {
        let qh = self.event_queue.handle();
        let manager: HyprlandGlobalShortcutsManagerV1 = self
            .globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind global shortcuts manager: {e:?}"))?;
        self.managers.push(manager);
        let index = self.managers.len() - 1;
        self.flush()?;
        Ok(index)
    }

    /// Send `register_shortcut` without flushing; callers flush/roundtrip or
    /// await a protocol error.
    fn register_shortcut(
        &mut self,
        manager_index: usize,
        id: &str,
        app_id: &str,
        description: &str,
        trigger_description: &str,
    ) -> Result<u32, String> {
        let manager = self
            .managers
            .get(manager_index)
            .cloned()
            .ok_or_else(|| format!("manager {manager_index} missing"))?;
        let qh = self.event_queue.handle();
        let shortcut = manager.register_shortcut(
            id.to_string(),
            app_id.to_string(),
            description.to_string(),
            trigger_description.to_string(),
            &qh,
            (),
        );
        let object_id = shortcut.id().protocol_id();
        self.shortcuts.insert(object_id, shortcut);
        self.state.shortcuts.entry(object_id).or_default();
        Ok(object_id)
    }

    fn destroy_manager(&mut self, index: usize) -> Result<(), String> {
        if let Some(manager) = self.managers.get(index).cloned() {
            manager.destroy();
        }
        self.flush()
    }

    fn destroy_shortcut(&mut self, id: u32) -> Result<(), String> {
        if let Some(shortcut) = self.shortcuts.remove(&id) {
            shortcut.destroy();
        }
        self.flush()
    }

    fn flush(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn roundtrip(&mut self) -> Result<(), String> {
        self.flush()?;
        self.event_queue
            .roundtrip(&mut self.state)
            .map(|_| ())
            .map_err(|e| format!("roundtrip: {e:?}"))
    }

    fn protocol_error(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }

    fn pump_for(&mut self, duration: Duration) -> Result<(), String> {
        let deadline = Instant::now() + duration;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if self.protocol_error().is_some() {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(now);
            let ms = remaining.as_millis().clamp(1, 5) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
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
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn wait_until<F>(&mut self, timeout: Duration, mut pred: F, what: &str) -> Result<(), String>
    where
        F: FnMut(&ShortcutState) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if let Some((code, message)) = self.protocol_error() {
                return Err(format!(
                    "timeout waiting for {what}: protocol error {code} {message}"
                ));
            }
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let ms = remaining.as_millis().clamp(1, 5) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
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
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String)> {
        let _ = self.conn.flush();
        let deadline = Instant::now() + timeout;
        loop {
            let _ = self.pump_for(Duration::from_millis(5));
            if let Some(err) = self.protocol_error() {
                return Some(err);
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    fn wait_events(
        &mut self,
        shortcut_id: u32,
        pressed: usize,
        released: usize,
        what: &str,
    ) -> Result<(), String> {
        self.wait_until(
            T,
            |state| {
                state.pressed_count(shortcut_id) == pressed
                    && state.released_count(shortcut_id) == released
            },
            what,
        )
    }
}

struct AdapterClient {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

impl AdapterClient {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.runtime_dir.join("adapter.sock"))
            .expect("connect adapter socket");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .expect("write timeout");
        let clone = stream.try_clone().expect("clone socket");
        Self {
            stream,
            reader: BufReader::new(clone),
        }
    }

    fn send(&mut self, text: &str) {
        self.stream
            .write_all(text.as_bytes())
            .expect("write adapter socket");
    }

    fn recv(&mut self) -> String {
        let mut line = String::new();
        self.reader.read_line(&mut line).expect("read adapter line");
        line
    }

    fn hello(&mut self) {
        self.send("hello 5\n");
        assert_eq!(self.recv(), "ok hello\n");
    }

    fn install(&mut self, token: u64, records: &[&str]) -> String {
        let mut text = format!("install {token} {}\n", records.len());
        for record in records {
            text.push_str(record);
            text.push('\n');
        }
        text.push_str(&format!("end {token}\n"));
        self.send(&text);
        self.recv()
    }

    fn disconnect(self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn start_wm() -> SessionProc {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = sess.ctl(&format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(response.starts_with("ok"), "modifiers failed: {response}");
}

fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) -> (String, String) {
    synth_modifiers(sess, depressed);
    let press = sess.ctl(&format!("synthetic-key {keycode} pressed"));
    let release = sess.ctl(&format!("synthetic-key {keycode} released"));
    synth_modifiers(sess, 0);
    (press, release)
}

fn wait_connections_at_most(sess: &SessionProc, max: usize, what: &str) {
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count <= max)
        },
        T,
        what,
    );
}

fn wait_shortcut_counts(sess: &SessionProc, managers: usize, shortcuts: usize, what: &str) {
    sess.wait_status(
        |s| {
            s.get("global_shortcut_managers") == Some(&managers.to_string())
                && s.get("global_shortcuts") == Some(&shortcuts.to_string())
        },
        T,
        what,
    );
}

fn timestamp_seconds(timestamp: (u32, u32, u32)) -> u64 {
    (u64::from(timestamp.0) << 32) | u64::from(timestamp.1)
}

fn check_timestamp(timestamp: (u32, u32, u32), what: &str) {
    let (_, _, nsec) = timestamp;
    let seconds = timestamp_seconds(timestamp);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    assert!(nsec < 1_000_000_000, "{what}: invalid nsec {nsec}");
    assert!(seconds > 0, "{what}: zero seconds");
    assert!(
        seconds <= now + 5 && now <= seconds + 300,
        "{what}: timestamp seconds {seconds} not near now {now}"
    );
}

fn assert_register_rejected(
    sess: &SessionProc,
    id: &str,
    app_id: &str,
    description: &str,
    trigger_description: &str,
    expected_code: u32,
    what: &str,
) {
    let mut client = ShortcutClient::connect(&sess.socket_path).expect("connect invalid client");
    client
        .register_shortcut(0, id, app_id, description, trigger_description)
        .expect("send invalid registration");
    client.flush().expect("flush invalid registration");
    let error = client
        .wait_protocol_error(T)
        .unwrap_or_else(|| panic!("{what}: expected protocol error"));
    assert_eq!(error.0, expected_code, "{what}: error {error:?}");
    drop(client);
}

#[test]
fn hyprland_global_shortcuts_protocol_metadata_bounds_duplicate_and_trigger_pairing() {
    let mut sess = start_wm();
    let baseline: usize = sess.status()["active_connections"]
        .parse()
        .expect("baseline active connections");
    let mut client = ShortcutClient::connect(&sess.socket_path).expect("connect shortcut client");
    assert_eq!(
        client.advertised_version("hyprland_global_shortcuts_manager_v1"),
        Some(1)
    );
    assert_eq!(sess.status()["global_shortcuts"], "0");
    assert_eq!(sess.status()["global_shortcut_managers"], "1");

    // Register two shortcuts (one with a colon in the id) and verify exact
    // app_id/id matching.
    let menu = client
        .register_shortcut(0, "menu.root", "omarchy", "Root menu", "SUPER + M")
        .expect("register menu");
    let panel = client
        .register_shortcut(0, "panelAt.right:1", "omarchy", "Right panel", "SUPER + G")
        .expect("register panel");
    client.roundtrip().expect("registered shortcuts roundtrip");
    assert_eq!(sess.status()["global_shortcuts"], "2");

    // Adapter handshake: invalid global target is rejected fail-closed and
    // valid global records install with globals counted separately from
    // native/aliases while `records` includes all of them.
    let mut adapter = AdapterClient::connect(&sess);
    adapter.hello();
    assert_eq!(
        adapter.install(1, &["rec 64 50 global badtarget"]),
        "err install token=1 reason=invalid_global\n"
    );
    assert_eq!(sess.status()["bindings_installed"], "0");
    let installed = adapter.install(
        2,
        &[
            "rec 64 50 global omarchy:menu.root",
            "rec 64 34 global omarchy:panelAt.right:1",
            "rec 64 51 global omarchy:absent",
            "rec 64 52 global omarchy:panelAt.right:1 locked",
        ],
    );
    assert_eq!(
        installed,
        "ok install token=2 gen=1 records=4 native=0 aliases=0 defaults=0\n"
    );
    let status = sess.status();
    assert_eq!(status["bindings_records"], "4");
    assert_eq!(status["bindings_native"], "0");
    assert_eq!(status["bindings_aliases"], "0");
    assert_eq!(status["bindings_globals"], "4");

    // Press/release pairing: exactly one pressed then one released with valid
    // realtime split timestamps and consumed key semantics.
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_M);
    assert!(
        press.contains("consumed"),
        "global press not consumed: {press}"
    );
    assert!(
        release.contains("consumed"),
        "global release not consumed: {release}"
    );
    client
        .wait_events(menu, 1, 1, "menu pressed+released")
        .expect("menu events");
    let menu_pressed = client.state.pressed(menu);
    let menu_released = client.state.released(menu);
    check_timestamp(menu_pressed[0], "menu pressed");
    check_timestamp(menu_released[0], "menu released");
    assert!(
        (timestamp_seconds(menu_released[0]), menu_released[0].2)
            >= (timestamp_seconds(menu_pressed[0]), menu_pressed[0].2),
        "released timestamp precedes pressed"
    );
    assert_eq!(client.state.pressed_count(panel), 0);
    assert_eq!(client.state.released_count(panel), 0);

    // Duplicate release of the same key does not emit a second released.
    let duplicate_release = sess.ctl(&format!("synthetic-key {KEY_M} released"));
    assert!(duplicate_release.starts_with("ok"));
    client
        .pump_for(Duration::from_millis(40))
        .expect("pump duplicate");
    assert_eq!(client.state.pressed_count(menu), 1);
    assert_eq!(client.state.released_count(menu), 1);

    // Colon-containing name target triggers only the intended shortcut.
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_G);
    assert!(press.contains("consumed") && release.contains("consumed"));
    client
        .wait_events(panel, 1, 1, "panel pressed+released")
        .expect("panel events");
    check_timestamp(client.state.pressed(panel)[0], "panel pressed");
    check_timestamp(client.state.released(panel)[0], "panel released");
    assert_eq!(client.state.pressed_count(menu), 1);
    assert_eq!(client.state.released_count(menu), 1);

    // Known binding whose target has no live shortcut: consumed, no event.
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_COMMA);
    assert!(press.contains("consumed") && release.contains("consumed"));
    // Unrelated unbound key: not consumed, no event.
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_SLASH);
    assert!(!press.contains("consumed") && !release.contains("consumed"));
    client
        .pump_for(Duration::from_millis(40))
        .expect("pump unrelated");
    assert_eq!(client.state.pressed_count(menu), 1);
    assert_eq!(client.state.released_count(menu), 1);
    assert_eq!(client.state.pressed_count(panel), 1);
    assert_eq!(client.state.released_count(panel), 1);

    // Two-client duplicate app_id+id rejection: offending connection gets the
    // protocol-defined already_taken (0); existing shortcut remains live.
    let mut duplicate = ShortcutClient::connect(&sess.socket_path).expect("connect duplicate");
    duplicate
        .register_shortcut(0, "menu.root", "omarchy", "Dup", "Dup")
        .expect("send duplicate registration");
    duplicate.flush().expect("flush duplicate");
    let error = duplicate
        .wait_protocol_error(T)
        .expect("duplicate must raise protocol error");
    assert_eq!(error.0, 0, "duplicate must be already_taken: {error:?}");
    drop(duplicate);
    wait_connections_at_most(&sess, baseline + 1, "duplicate client cleanup");
    wait_shortcut_counts(&sess, 1, 2, "duplicate preserves shortcuts");
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_M);
    assert!(press.contains("consumed") && release.contains("consumed"));
    client
        .wait_events(menu, 2, 2, "menu after duplicate rejection")
        .expect("existing shortcut still triggers");

    // Manager destroy keeps existing shortcut objects valid until their own
    // destroy; shortcut destroy stops events for that shortcut only.
    client.destroy_manager(0).expect("destroy manager");
    client.roundtrip().expect("manager destroy roundtrip");
    wait_shortcut_counts(&sess, 0, 2, "manager destroy keeps shortcut records");
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_M);
    assert!(press.contains("consumed") && release.contains("consumed"));
    client
        .wait_events(menu, 3, 3, "menu after manager destroy")
        .expect("manager destroy keeps shortcut triggerable");
    client
        .destroy_shortcut(menu)
        .expect("destroy menu shortcut");
    client.roundtrip().expect("shortcut destroy roundtrip");
    wait_shortcut_counts(&sess, 0, 1, "shortcut destroy removes one record");
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_M);
    assert!(press.contains("consumed") && release.contains("consumed"));
    client
        .pump_for(Duration::from_millis(40))
        .expect("pump destroyed");
    assert_eq!(client.state.pressed_count(menu), 3);
    assert_eq!(client.state.released_count(menu), 3);
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_G);
    assert!(press.contains("consumed") && release.contains("consumed"));
    client
        .wait_events(panel, 2, 2, "panel still triggers after menu destroy")
        .expect("panel survives menu destroy");

    // Lock clears remembered release pairing and suppresses triggers.
    synth_modifiers(&sess, MOD_SUPER);
    let pre_lock_press = sess.ctl(&format!("synthetic-key {KEY_G} pressed"));
    assert!(pre_lock_press.contains("consumed"));
    synth_modifiers(&sess, 0);
    client
        .wait_events(panel, 3, 2, "panel pressed before lock")
        .expect("panel pre-lock press");
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| {
            s.get("locked") == Some(&"1".to_string())
                && s.get("lock_phase") == Some(&"locked".to_string())
        },
        T,
        "session locked",
    );
    synth_modifiers(&sess, MOD_SUPER);
    let locked_press = sess.ctl(&format!("synthetic-key {KEY_G} pressed"));
    let locked_release = sess.ctl(&format!("synthetic-key {KEY_G} released"));
    assert!(
        !locked_press.contains("consumed"),
        "unflagged global shortcut must be suppressed while locked: {locked_press}"
    );
    assert!(locked_release.starts_with("ok"));
    let locked_flagged_press = sess.ctl(&format!("synthetic-key {KEY_PERIOD} pressed"));
    let locked_flagged_release = sess.ctl(&format!("synthetic-key {KEY_PERIOD} released"));
    synth_modifiers(&sess, 0);
    assert!(
        locked_flagged_press.contains("consumed")
            && locked_flagged_release.contains("consumed"),
        "locked-flagged global shortcut must consume while locked: {locked_flagged_press:?} {locked_flagged_release:?}"
    );
    client
        .wait_events(panel, 4, 3, "locked flagged global shortcut")
        .expect("locked flagged global shortcut emits pressed/released");
    assert_eq!(client.state.pressed_count(panel), 4);
    assert_eq!(client.state.released_count(panel), 3);
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("locked") == Some(&"0".to_string())
                && s.get("lock_phase") == Some(&"unlocked".to_string())
        },
        T,
        "unlocked",
    );
    drop(lock);
    // The remembered pre-lock press must not emit released after unlock.
    let stray_release = sess.ctl(&format!("synthetic-key {KEY_G} released"));
    assert!(stray_release.starts_with("ok"));
    client
        .pump_for(Duration::from_millis(40))
        .expect("pump stray");
    assert_eq!(client.state.released_count(panel), 3);
    let stray_release = sess.ctl(&format!("synthetic-key {KEY_G} released"));
    assert!(stray_release.starts_with("ok"));
    client
        .pump_for(Duration::from_millis(40))
        .expect("pump stray2");
    assert_eq!(client.state.released_count(panel), 3);

    // Fresh pairing works after unlock, and registration survives worker
    // SIGKILL/replacement.
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_G);
    assert!(press.contains("consumed") && release.contains("consumed"));
    client
        .wait_events(panel, 5, 4, "panel after unlock")
        .expect("post-unlock trigger");
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch_before + 1, T);
    assert_eq!(sess.status()["global_shortcuts"], "1");
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_G);
    assert!(press.contains("consumed") && release.contains("consumed"));
    client
        .wait_events(panel, 6, 5, "panel after worker recovery")
        .expect("post-recovery trigger");
    wait_shortcut_counts(&sess, 0, 1, "recovery preserves registration");

    // Disconnect cleanup removes shortcut tracking; triggers no longer emit.
    drop(client);
    wait_connections_at_most(&sess, baseline, "shortcut client disconnect cleanup");
    wait_shortcut_counts(&sess, 0, 0, "disconnect removes shortcuts");
    let (press, release) = shortcut(&sess, MOD_SUPER, KEY_G);
    assert!(press.contains("consumed") && release.contains("consumed"));
    assert_eq!(sess.status()["phase"], "running");
    adapter.disconnect();
    sess.quit();
}

#[test]
fn hyprland_global_shortcuts_string_metadata_rejection_and_disconnect_bounds() {
    let mut sess = start_wm();
    let baseline: usize = sess.status()["active_connections"]
        .parse()
        .expect("baseline active connections");

    // Invalid metadata fails closed with bounded protocol error (code 1).
    let long = "a".repeat(129);
    let long_description = "d".repeat(257);
    let long_trigger = "t".repeat(257);
    let cases = [
        ("badé", "omarchy", "d", "t", "non-ASCII id"),
        ("bad\x01", "omarchy", "d", "t", "control id"),
        ("", "omarchy", "d", "t", "empty id"),
        ("id", "", "d", "t", "empty app_id"),
        ("id", "appé", "d", "t", "non-ASCII app_id"),
        (long.as_str(), "omarchy", "d", "t", "overlong id"),
        ("id", long.as_str(), "d", "t", "overlong app_id"),
        (
            "id",
            "omarchy",
            long_description.as_str(),
            "t",
            "overlong description",
        ),
        (
            "id",
            "omarchy",
            "d",
            long_trigger.as_str(),
            "overlong trigger",
        ),
    ];
    for (id, app_id, description, trigger, what) in cases {
        assert_register_rejected(&sess, id, app_id, description, trigger, 1, what);
        wait_connections_at_most(&sess, baseline, what);
        wait_shortcut_counts(&sess, 0, 0, what);
    }

    // Per-connection manager bound is 4; 5th fails closed with capacity error.
    let mut managers =
        ShortcutClient::connect_with_managers(&sess.socket_path, 4).expect("connect four managers");
    assert_eq!(managers.managers.len(), 4);
    managers.bind_manager().expect("5th manager request");
    let error = managers
        .wait_protocol_error(T)
        .expect("5th manager protocol error");
    assert_eq!(error.0, 2, "capacity error code: {error:?}");
    drop(managers);
    wait_connections_at_most(&sess, baseline, "manager per-conn cleanup");
    wait_shortcut_counts(&sess, 0, 0, "manager per-conn counts");

    // Global manager bound is 16 (4 connections x 4 managers); 17th fails.
    let mut global_clients = Vec::new();
    for _ in 0..MAX_MANAGERS / MAX_MANAGERS_PER_CONNECTION {
        let mut client =
            ShortcutClient::connect_with_managers(&sess.socket_path, MAX_MANAGERS_PER_CONNECTION)
                .expect("connect global manager budget");
        client.roundtrip().expect("global managers roundtrip");
        global_clients.push(client);
    }
    let mut over =
        ShortcutClient::connect_with_managers(&sess.socket_path, 0).expect("connect over managers");
    over.bind_manager().expect("17th manager request");
    let error = over
        .wait_protocol_error(T)
        .expect("17th global manager protocol error");
    assert_eq!(error.0, 2, "global manager capacity error: {error:?}");
    drop(over);
    drop(global_clients);
    wait_connections_at_most(&sess, baseline, "global manager cleanup");
    wait_shortcut_counts(&sess, 0, 0, "global manager counts");

    // Per-manager shortcut bound is 64; 65th fails closed.
    let mut per_manager =
        ShortcutClient::connect(&sess.socket_path).expect("connect per-manager bounds");
    for index in 0..MAX_SHORTCUTS_PER_MANAGER {
        per_manager
            .register_shortcut(0, &format!("s{index}"), "bounds.app", "d", "t")
            .expect("register within per-manager bound");
    }
    per_manager.roundtrip().expect("64 shortcut roundtrip");
    assert_eq!(sess.status()["global_shortcuts"], "64");
    per_manager
        .register_shortcut(0, "overflow", "bounds.app", "d", "t")
        .expect("65th shortcut request");
    let error = per_manager
        .wait_protocol_error(T)
        .expect("65th shortcut protocol error");
    assert_eq!(error.0, 2, "per-manager shortcut capacity: {error:?}");
    drop(per_manager);
    wait_connections_at_most(&sess, baseline, "per-manager shortcut cleanup");
    wait_shortcut_counts(&sess, 0, 0, "per-manager shortcut counts");

    // Per-connection shortcut bound is 128 (2 managers x 64); 129th fails.
    let mut per_connection = ShortcutClient::connect_with_managers(&sess.socket_path, 2)
        .expect("connect per-connection bounds");
    for index in 0..MAX_SHORTCUTS_PER_CONNECTION {
        let manager = index / MAX_SHORTCUTS_PER_MANAGER;
        per_connection
            .register_shortcut(manager, &format!("c{index}"), "bounds.conn", "d", "t")
            .expect("register within per-connection bound");
    }
    per_connection.roundtrip().expect("128 shortcut roundtrip");
    assert_eq!(sess.status()["global_shortcuts"], "128");
    per_connection
        .register_shortcut(1, "overflow", "bounds.conn", "d", "t")
        .expect("129th shortcut request");
    let error = per_connection
        .wait_protocol_error(T)
        .expect("129th shortcut protocol error");
    assert_eq!(error.0, 2, "per-connection shortcut capacity: {error:?}");
    drop(per_connection);
    wait_connections_at_most(&sess, baseline, "per-connection shortcut cleanup");
    wait_shortcut_counts(&sess, 0, 0, "per-connection shortcut counts");

    // Global shortcut bound is 256 (4 connections x 64); 257th fails closed.
    let mut shortcut_clients = Vec::new();
    for conn in 0..4 {
        let mut client =
            ShortcutClient::connect(&sess.socket_path).expect("connect global shortcut budget");
        for index in 0..MAX_SHORTCUTS_PER_MANAGER {
            client
                .register_shortcut(0, &format!("g{conn}-{index}"), "bounds.global", "d", "t")
                .expect("register within global bound");
        }
        client
            .roundtrip()
            .expect("global bounded shortcuts roundtrip");
        shortcut_clients.push(client);
    }
    assert_eq!(
        sess.status()["global_shortcuts"],
        MAX_SHORTCUTS_GLOBAL.to_string()
    );
    let mut over_shortcut =
        ShortcutClient::connect(&sess.socket_path).expect("connect global shortcut over");
    over_shortcut
        .register_shortcut(0, "overflow", "bounds.global", "d", "t")
        .expect("257th shortcut request");
    let error = over_shortcut
        .wait_protocol_error(T)
        .expect("257th shortcut protocol error");
    assert_eq!(error.0, 2, "global shortcut capacity: {error:?}");
    drop(over_shortcut);
    drop(shortcut_clients);
    wait_connections_at_most(&sess, baseline, "global shortcut cleanup");
    wait_shortcut_counts(&sess, 0, 0, "global shortcut counts");
    assert_eq!(sess.status()["phase"], "running");
    sess.quit();
}

#[test]
fn hyprland_global_shortcuts_adapter_global_dispatch_activates_live_shortcut() {
    let mut sess = start_wm();
    let mut client = ShortcutClient::connect(&sess.socket_path).expect("connect shortcut client");
    let menu = client
        .register_shortcut(0, "menu.root", "omarchy", "Root menu", "SUPER + M")
        .expect("register menu shortcut");
    let panel = client
        .register_shortcut(0, "panelAt.right:1", "omarchy", "Right panel", "SUPER + G")
        .expect("register panel shortcut");
    client.roundtrip().expect("registered shortcuts roundtrip");

    let xdg = std::env::temp_dir().join(format!(
        "pikes-global-shortcut-adapter-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&xdg);
    fs::create_dir_all(&xdg).expect("create adapter xdg dir");
    let signature = format!("hypr-hs-{}", std::process::id());
    let log = xdg.join("adapter.log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"))
        .env("XDG_RUNTIME_DIR", &xdg)
        .arg("--runtime-dir")
        .arg(&sess.runtime_dir)
        .arg("--signature")
        .arg(&signature)
        .arg("--interval-ms")
        .arg("20")
        .arg("--log")
        .arg(&log)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn pikes-compat-hypr");
    let request_path = xdg.join("hypr").join(&signature).join(".socket.sock");
    let send = |text: &str| -> Result<String, String> {
        let mut stream = UnixStream::connect(&request_path).map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(T))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(T))
            .map_err(|e| e.to_string())?;
        stream
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())?;
        stream
            .shutdown(Shutdown::Write)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
        String::from_utf8(out).map_err(|e| e.to_string())
    };
    let deadline = Instant::now() + T;
    loop {
        if send("j/status").as_deref() == Ok("{\"configProvider\":\"lua\",\"backend\":\"error\"}") {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "hypr adapter did not become ready; log={:?}",
                fs::read_to_string(&log)
            );
        }
        thread::sleep(Duration::from_millis(5));
    }

    assert_eq!(
        send("dispatch hl.dsp.global(\"omarchy:menu.root\")").as_deref(),
        Ok("ok")
    );
    client
        .wait_events(menu, 1, 1, "adapter global dispatch pressed+released")
        .expect("menu shortcut activation");
    check_timestamp(client.state.pressed(menu)[0], "menu pressed");
    check_timestamp(client.state.released(menu)[0], "menu released");
    assert!(
        (
            timestamp_seconds(client.state.released(menu)[0]),
            client.state.released(menu)[0].2
        ) >= (
            timestamp_seconds(client.state.pressed(menu)[0]),
            client.state.pressed(menu)[0].2
        ),
        "released timestamp precedes pressed"
    );
    assert_eq!(client.state.pressed_count(panel), 0);
    assert_eq!(client.state.released_count(panel), 0);

    // An unmatched target is still an accepted dispatch (Hyprland returns ok)
    // and the adapter never fabricates events for it.
    assert_eq!(
        send("dispatch hl.dsp.global(\"omarchy:absent\")").as_deref(),
        Ok("ok")
    );
    let invalid = send("dispatch hl.dsp.global(\"omarchy:bad/name\")").expect("invalid send");
    assert!(
        !invalid.starts_with("ok") && invalid != "ok",
        "invalid global target must be rejected: {invalid:?}"
    );
    client
        .pump_for(Duration::from_millis(40))
        .expect("pump unmatched/invalid dispatch");
    assert_eq!(client.state.pressed_count(menu), 1);
    assert_eq!(client.state.released_count(menu), 1);
    assert_eq!(client.state.pressed_count(panel), 0);
    assert_eq!(client.state.released_count(panel), 0);

    // Colon-containing name targets activate only the intended shortcut.
    assert_eq!(
        send("dispatch hl.dsp.global(\"omarchy:panelAt.right:1\")").as_deref(),
        Ok("ok")
    );
    client
        .wait_events(panel, 1, 1, "adapter global dispatch panel")
        .expect("panel shortcut activation");
    check_timestamp(client.state.pressed(panel)[0], "panel pressed");
    check_timestamp(client.state.released(panel)[0], "panel released");
    assert_eq!(client.state.pressed_count(menu), 1);
    assert_eq!(client.state.released_count(menu), 1);

    let _ = child.kill();
    let _ = child.wait();
    drop(client);
    let _ = fs::remove_dir_all(&xdg);
    sess.quit();
}
