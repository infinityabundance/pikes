//! Neutral input-source IPC tests for the authority's optional private
//! `input.sock` channel. A fake broker connects directly over the socket and
//! sends bounded normalized key/modifier/pointer/button/axis events. These
//! tests run without a guest and exercise only the authority-side protocol,
//! capabilities, bounds, D34 held-state release, lock/lock-isolation routing
//! and worker-replacement independence (no device nodes or drivers are used).

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{
    expected_output, expected_solid_scene, parse_wm_layout, FixtureClient, LockFixtureClient,
    SessionProc, SolidLayer, WmFixtureClient, WmLayoutEntry,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const KEY_MINUS: u32 = 12;
const KEY_EQUAL: u32 = 13;
const KEY_TAB: u32 = 15;
const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_J: u32 = 36;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_X: u32 = 45;
const KEY_UP: u32 = 103;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
const KEY_DOWN: u32 = 108;
const BTN_LEFT: u32 = 272;
const MOD_SHIFT: u32 = 1;
const MOD_ALT: u32 = 8;
const MOD_CTRL: u32 = 4;
const MOD_SUPER: u32 = 64;
const KEYCODE_MOUSE_DOWN: u32 = 0x3fd;

fn full_scene(color: [u8; 4]) -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color,
    }])
}

struct FakeBroker {
    stream: UnixStream,
}

impl FakeBroker {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.input_socket_path()).expect("connect input.sock");
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        Self { stream }
    }

    fn hello(&mut self, caps: &str, name: &str) {
        self.send(&format!("hello caps={caps} name={name}"));
    }

    fn hello_epoch(&mut self, caps: &str, name: &str, epoch: u64, token: &str) {
        self.send(&format!(
            "hello caps={caps} name={name} epoch={epoch} token={token}"
        ));
    }

    fn hello_epoch_allowing_closure(&mut self, caps: &str, name: &str, epoch: u64, token: &str) {
        self.send_allowing_closure(&format!(
            "hello caps={caps} name={name} epoch={epoch} token={token}"
        ));
    }

    fn try_send(&mut self, line: &str) -> std::io::Result<()> {
        self.stream.write_all(line.as_bytes())?;
        self.stream.write_all(b"\n")?;
        self.stream.flush()
    }

    fn send(&mut self, line: &str) {
        self.try_send(line)
            .unwrap_or_else(|e| panic!("send {line:?}: {e}"));
    }

    /// The authority is entitled to reject and close a connection immediately
    /// (for example an untrusted peer at accept). Accept that specific
    /// connection-closure outcome on write while callers still independently
    /// assert the rejection via authority state/counters.
    fn send_allowing_closure(&mut self, line: &str) {
        if let Err(e) = self.try_send(line) {
            assert!(
                is_connection_closure(&e),
                "unexpected send error for {line:?}: {e}"
            );
        }
    }

    fn hello_allowing_closure(&mut self, caps: &str, name: &str) {
        self.send_allowing_closure(&format!("hello caps={caps} name={name}"));
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).expect("raw write");
        self.stream.flush().expect("raw flush");
    }

    fn raw_allowing_closure(&mut self, bytes: &[u8]) {
        let result = self
            .stream
            .write_all(bytes)
            .and_then(|_| self.stream.flush());
        if let Err(e) = result {
            assert!(is_connection_closure(&e), "unexpected raw write error: {e}");
        }
    }

    fn disconnect(self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn is_connection_closure(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::BrokenPipe
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::NotConnected
            | std::io::ErrorKind::WriteZero
    ) || matches!(error.raw_os_error(), Some(32) | Some(104))
}

fn wait_status<F: FnMut(&BTreeMap<String, String>) -> bool>(
    sess: &SessionProc,
    what: &str,
    mut pred: F,
) -> BTreeMap<String, String> {
    sess.wait_status(|s| pred(s), T, what)
}

fn wait_layout<F: FnMut(&[WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (BTreeMap<String, String>, Vec<WmLayoutEntry>) {
    let deadline = Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if pred(&layout) {
            return (status, layout);
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for wm layout {what}; status={status:?}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn key_chord(broker: &mut FakeBroker, modifiers: u32, keycode: u32) {
    broker.send(&format!("modifiers {modifiers} 0 0 0"));
    broker.send(&format!("key {keycode} pressed"));
    broker.send(&format!("key {keycode} released"));
    broker.send("modifiers 0 0 0 0");
}

fn wait_source_connected(sess: &SessionProc) {
    wait_status(sess, "input source connected", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "1")
    });
}

struct TestAdapter {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

impl TestAdapter {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.runtime_dir.join("adapter.sock"))
            .expect("connect adapter.sock");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
        let clone = stream.try_clone().expect("clone adapter socket");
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
}

fn wheel(broker: &mut FakeBroker, modifiers: u32, axis: u32, value: f64) {
    broker.send(&format!("modifiers {modifiers} 0 0 0"));
    broker.send(&format!("pointer-axis {axis} {value:.3}"));
    broker.send("modifiers 0 0 0 0");
}

fn connect_seat_client(sess: &SessionProc) -> FixtureClient {
    let mut client = FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("client seat");
    client.wait_seat_capabilities(T).expect("seat caps");
    client.wait_keymap_count(1, T).expect("keymap");
    client
}

fn status_u64(st: &BTreeMap<String, String>, key: &str) -> u64 {
    st.get(key)
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("missing numeric status {key}: {st:?}"))
}

fn state_window_id(state: &str, key: &str) -> u64 {
    state
        .lines()
        .find_map(|line| {
            let rest = line.strip_prefix(&format!("window_meta={key},"))?;
            rest.split(',').next()?.parse::<u64>().ok()
        })
        .unwrap_or_else(|| panic!("missing window_meta id for {key}: {state:?}"))
}

#[test]
fn input_source_protocol_translation_capabilities_and_replacement() {
    let mut sess = SessionProc::launch_with_input_source(1000, 3000);
    sess.wait_epoch_running(1, T);
    let st = sess.status();
    assert_eq!(
        st.get("input_source_enabled").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        st.get("input_source_connected").map(String::as_str),
        Some("0")
    );
    assert_eq!(st.get("input_source_name").map(String::as_str), Some("-"));
    assert_eq!(st.get("input_source_caps").map(String::as_str), Some("-"));
    assert_eq!(
        st.get("input_source_accepted").map(String::as_str),
        Some("0")
    );
    assert_eq!(st.get("input_source_events").map(String::as_str), Some("0"));
    assert_eq!(
        st.get("input_source_rejected").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        st.get("input_source_disconnects").map(String::as_str),
        Some("0")
    );
    let dir_mode = fs::metadata(&sess.runtime_dir)
        .expect("runtime dir metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(dir_mode, 0o700, "runtime dir must be private");
    let sock_path = sess.input_socket_path();
    let sock_mode = fs::metadata(&sock_path)
        .expect("input.sock metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(sock_mode, 0o600, "input.sock must be 0600");

    let mut client = connect_seat_client(&sess);
    client.commit_frame(1, T).expect("commit frame 1");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard focus");

    let mut broker = FakeBroker::connect(&sess);
    broker.hello("keyboard,pointer", "guest-seat0");
    let st = wait_status(&sess, "source hello", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "1")
    });
    assert_eq!(st["input_source_name"], "guest-seat0");
    assert_eq!(st["input_source_caps"], "keyboard,pointer");
    assert_eq!(st["input_source_accepted"], "1");

    broker.send(&format!("key {KEY_A} pressed"));
    broker.send("modifiers 1 0 0 0");
    broker.send(&format!("key {KEY_A} released"));
    broker.send("modifiers 0 0 0 0");
    broker.send("pointer-move 50 60");
    broker.send("pointer-move 55 65");
    broker.send(&format!("pointer-button {BTN_LEFT} pressed"));
    broker.send(&format!("pointer-button {BTN_LEFT} released"));
    broker.send("pointer-axis 0 15.0");
    broker.send("pointer-axis 1 -7.5");

    client.wait_key_count(2, T).expect("key events");
    client.wait_modifier_count(3, T).expect("modifier events");
    client
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter");
    client
        .wait_pointer_motion_count(1, T)
        .expect("pointer motion");
    client
        .wait_pointer_button_count(2, T)
        .expect("pointer buttons");
    client.wait_pointer_axis_count(2, T).expect("pointer axes");

    let keys = client.key_events();
    assert_eq!((keys[0].key, keys[0].state), (KEY_A, 1));
    assert_eq!((keys[1].key, keys[1].state), (KEY_A, 0));
    assert!(keys[0].serial != 0 && keys[1].serial > keys[0].serial);
    let mods = client.modifier_events();
    let n = mods.len();
    assert!(
        n >= 3,
        "expected enter modifiers plus explicit modifiers: {mods:?}"
    );
    assert_eq!((mods[n - 2].depressed, mods[n - 1].depressed), (1, 0));
    let enter = &client.pointer_enters()[0];
    assert_eq!((enter.x, enter.y), (50.0, 60.0));
    assert!(enter.serial != 0);
    let motion = &client.pointer_motions()[0];
    assert_eq!((motion.x, motion.y), (55.0, 65.0));
    let buttons = client.pointer_buttons();
    assert_eq!((buttons[0].button, buttons[0].state), (BTN_LEFT, 1));
    assert_eq!((buttons[1].button, buttons[1].state), (BTN_LEFT, 0));
    assert!(buttons[1].serial > buttons[0].serial);
    let axes = client.pointer_axes();
    assert_eq!((axes[0].axis, axes[0].value), (0, 15.0));
    assert_eq!((axes[1].axis, axes[1].value), (1, -7.5));

    let st = wait_status(&sess, "source events counted", |s| {
        s.get("input_source_events").is_some_and(|v| v == "10")
    });
    assert_eq!(st["keys_down"], "0");
    assert_eq!(st["pointer_buttons"], "0");
    assert_eq!(st["modifiers_active"], "0");
    assert_eq!(st["input_source_rejected"], "0");

    // A new same-uid connection replaces the old source deterministically.
    let mut second = FakeBroker::connect(&sess);
    second.hello("keyboard", "second-seat");
    let st = wait_status(&sess, "source replaced", |s| {
        s.get("input_source_name")
            .is_some_and(|v| v == "second-seat")
    });
    assert_eq!(st["input_source_caps"], "keyboard");
    assert_eq!(st["input_source_accepted"], "2");
    assert!(status_u64(&st, "input_source_disconnects") >= 1);
    // Pointer event without the announced pointer capability fails closed and
    // drops the source without delivering anything.
    let before = client.pointer_enters().len();
    second.send("pointer-move 70 80");
    let st = wait_status(&sess, "capability rejection", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "0")
            && s.get("input_source_rejected").is_some_and(|v| v == "1")
    });
    assert!(status_u64(&st, "input_source_disconnects") >= 2);
    client.pump(Duration::from_millis(50)).expect("pump");
    assert_eq!(client.pointer_enters().len(), before);
    // A fresh source can attach and deliver keyboard input again.
    let mut third = FakeBroker::connect(&sess);
    third.hello("keyboard,pointer", "third-seat");
    wait_source_connected(&sess);
    third.send(&format!("key {KEY_B} pressed"));
    third.send(&format!("key {KEY_B} released"));
    client.wait_key_count(4, T).expect("third source keys");
    let keys = client.key_events();
    assert_eq!((keys[2].key, keys[2].state), (KEY_B, 1));
    assert_eq!((keys[3].key, keys[3].state), (KEY_B, 0));
    assert!(keys[2].serial > keys[1].serial);
    third.disconnect();
    let st = wait_status(&sess, "source EOF", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "0")
    });
    assert!(status_u64(&st, "input_source_disconnects") >= 3);
    sess.quit();
}

#[test]
fn input_source_rejects_malformed_oversized_and_unauthenticated_like_input() {
    let mut sess = SessionProc::launch_with_input_source(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat_client(&sess);
    client.commit_frame(1, T).expect("commit frame 1");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard focus");
    let path = sess.input_socket_path();
    let path_str = path.to_string_lossy().to_string();

    // Event before handshake is rejected and drops the source.
    let mut early = FakeBroker::connect(&sess);
    early.send_allowing_closure(&format!("key {KEY_A} pressed"));
    let st = wait_status(&sess, "event before hello", |s| {
        s.get("input_source_rejected").is_some_and(|v| v == "1")
            && s.get("input_source_connected").is_some_and(|v| v == "0")
    });
    assert_eq!(st["keys_down"], "0");
    assert_eq!(client.key_events().len(), 0);

    // Bad hello fields (unknown capability, invalid name, extra token) are
    // rejected fail-closed.
    for bad in [
        "hello caps=touch name=bad",
        "hello caps=keyboard name=bad name=duplicate",
        "hello caps=keyboard",
        "hello caps=keyboard name=has space",
        "hello caps=keyboard name=this-name-is-far-too-long-for-the-bound",
    ] {
        let before = status_u64(&sess.status(), "input_source_rejected");
        let mut broker = FakeBroker::connect(&sess);
        broker.send_allowing_closure(bad);
        wait_status(&sess, "bad hello rejected", |s| {
            status_u64(s, "input_source_rejected") > before
        });
        let st = sess.status();
        assert_eq!(
            st.get("input_source_connected").map(String::as_str),
            Some("0")
        );
    }

    // Oversized line is rejected without unbounded buffering; client unaffected.
    let before = status_u64(&sess.status(), "input_source_rejected");
    let mut oversized = FakeBroker::connect(&sess);
    oversized.hello("keyboard", "oversize");
    wait_source_connected(&sess);
    let mut payload = vec![b'k'; 512];
    payload.extend_from_slice(b"\n");
    oversized.raw_allowing_closure(&payload);
    let st = wait_status(&sess, "oversized line rejected", |s| {
        status_u64(s, "input_source_rejected") > before
            && s.get("input_source_connected").is_some_and(|v| v == "0")
    });
    assert_eq!(st["keys_down"], "0");

    // Malformed numeric event after a valid hello is rejected fail-closed.
    let mut malformed = FakeBroker::connect(&sess);
    malformed.hello("keyboard,pointer", "malformed");
    wait_source_connected(&sess);
    malformed.send_allowing_closure("pointer-move not-a-number 4");
    let st = wait_status(&sess, "malformed event rejected", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "0")
    });
    assert_eq!(st["keys_down"], "0");
    assert_eq!(client.key_events().len(), 0);
    // Client still gets normal synthetic control-path input (unaffected).
    assert!(sess
        .ctl(&format!("synthetic-key {KEY_A} pressed"))
        .starts_with("ok"));
    assert!(sess
        .ctl(&format!("synthetic-key {KEY_A} released"))
        .starts_with("ok"));
    client.wait_key_count(2, T).expect("ctl input still works");

    // Unauthenticated-like: a socket path that is not a same-user private
    // endpoint is never created; we verify the mode/ownership invariants and
    // that connecting to a regular path fails rather than being accepted.
    let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let file = session_tmp(&path_str);
    let _ = fs::remove_file(&file);
    let mut regular = fs::File::create(&file).expect("regular file");
    regular.write_all(b"not a socket").expect("write");
    assert!(UnixStream::connect(&file).is_err());
    let _ = fs::remove_file(&file);
    sess.quit();
}

fn session_tmp(sock: &str) -> std::path::PathBuf {
    Path::new(sock)
        .parent()
        .expect("parent")
        .join("not-a-socket")
}

#[test]
fn input_source_disconnect_releases_held_physical_state_and_partial_lines_are_bounded() {
    let mut sess = SessionProc::launch_with_input_source(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat_client(&sess);
    client.commit_frame(1, T).expect("commit frame 1");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard focus");

    let mut broker = FakeBroker::connect(&sess);
    broker.hello("keyboard,pointer", "held");
    wait_source_connected(&sess);
    broker.send(&format!("key {KEY_LEFTSHIFT} pressed"));
    broker.send(&format!("key {KEY_A} pressed"));
    broker.send("modifiers 1 0 0 0");
    broker.send("pointer-move 20 30");
    broker.send(&format!("pointer-button {BTN_LEFT} pressed"));
    let st = wait_status(&sess, "held state recorded", |s| {
        s.get("keys_down").is_some_and(|v| v == "2")
            && s.get("pointer_buttons").is_some_and(|v| v == "1")
            && s.get("modifiers_active").is_some_and(|v| v == "1")
    });
    assert_eq!(st["input_source_events"], "5");
    client.wait_key_count(2, T).expect("two key presses");
    client
        .wait_pointer_button_count(1, T)
        .expect("button press");
    client.wait_modifier_count(1, T).expect("modifier press");

    // Partial line without newline must not stall the authority: status and a
    // frame commit stay responsive while the source is mid-line.
    broker.raw(b"key ");
    let started = Instant::now();
    let st = sess.status();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(st["input_source_connected"], "1");
    client
        .commit_frame(2, T)
        .expect("commit while partial line");
    broker.raw(format!("{KEY_B} pressed\n").as_bytes());
    client
        .wait_key_count(3, T)
        .expect("completed partial line key");

    // Broker loss cancels all held physical input and emits legal releases to
    // the focused client; no lock state is involved here.
    broker.disconnect();
    let st = wait_status(&sess, "broker loss clears held state", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "0")
            && s.get("keys_down").is_some_and(|v| v == "0")
            && s.get("pointer_buttons").is_some_and(|v| v == "0")
            && s.get("modifiers_active").is_some_and(|v| v == "0")
    });
    assert!(status_u64(&st, "input_source_disconnects") >= 1);
    client.wait_key_count(6, T).expect("held keys released");
    client
        .wait_pointer_button_count(2, T)
        .expect("button released");
    client.wait_modifier_count(2, T).expect("modifiers cleared");
    let keys = client.key_events();
    let presses: Vec<u32> = keys
        .iter()
        .filter(|k| k.state == 1)
        .map(|k| k.key)
        .collect();
    let releases: Vec<u32> = keys
        .iter()
        .filter(|k| k.state == 0)
        .map(|k| k.key)
        .collect();
    for k in [KEY_LEFTSHIFT, KEY_A, KEY_B] {
        assert!(presses.contains(&k), "missing press {k}: {presses:?}");
        assert!(releases.contains(&k), "missing release {k}: {releases:?}");
    }
    let buttons = client.pointer_buttons();
    assert_eq!(
        buttons.last().map(|b| (b.button, b.state)),
        Some((BTN_LEFT, 0))
    );
    assert_eq!(
        client.modifier_events().last().map(|m| m.depressed),
        Some(0)
    );

    // A second client focused after source loss must not inherit phantom keys
    // in its keyboard enter keys array.
    let mut second = connect_seat_client(&sess);
    second.commit_frame(3, T).expect("second client frame");
    second
        .wait_keyboard_enter_count(1, T)
        .expect("second focus");
    assert!(second
        .keyboard_enters()
        .last()
        .is_some_and(|e| e.keys.is_empty()));

    // Reconnect works without replacing client connections.
    let mut reconnected = FakeBroker::connect(&sess);
    reconnected.hello("keyboard,pointer", "reconnected");
    wait_source_connected(&sess);
    reconnected.send(&format!("key {KEY_A} pressed"));
    reconnected.send(&format!("key {KEY_A} released"));
    second
        .wait_key_count(2, T)
        .expect("reconnected source input");
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "2");
    sess.quit();
}

#[test]
fn configured_wheel_bindings_switch_workspaces_and_respect_lock_and_recovery() {
    let mut sess = SessionProc::launch_with_input_source_wm(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect window");
    a.commit_solid([0x10, 0x20, 0x30, 0xFF], 320, 240, T)
        .expect("commit window");
    sess.wait_status(
        |s| s.get("wm_windows") == Some(&"1".to_string()),
        T,
        "window mapped",
    );
    let mut broker = FakeBroker::connect(&sess);
    broker.hello("keyboard,pointer", "wheel-seat");
    wait_source_connected(&sess);
    broker.send("pointer-move 100 100");
    a.wait_pointer_enter_count(1, T).expect("pointer focus");

    let mut adapter = TestAdapter::connect(&sess);
    adapter.send("hello 5\n");
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = adapter.install(
        1,
        &[
            "rec 64 1021 native workspace_rel:1",
            "rec 64 1022 native workspace_rel:-1",
            "rec 0 1021 alias wheel-forward",
        ],
    );
    assert_eq!(
        ok,
        "ok install token=1 gen=1 records=3 native=2 aliases=1 defaults=0\n"
    );
    assert_eq!(sess.status()["bindings_generation"], "1");
    assert_eq!(sess.status()["bindings_records"], "3");

    // Bare wheel down dispatches the configured alias without a workspace change.
    broker.send("pointer-axis 0 15.0");
    assert_eq!(adapter.recv(), "dispatch wheel-forward\n");
    let st = sess.wait_status(
        |s| s.get("adapter_dispatch_queued") == Some(&"1".to_string()),
        T,
        "wheel alias dispatch",
    );
    assert_eq!(st["workspace"], "1");
    a.pump(Duration::from_millis(60)).expect("pump alias");
    assert!(
        a.pointer_axes().is_empty(),
        "matched alias axis leaked to client: {:?}",
        a.pointer_axes()
    );

    // SUPER+wheel down/up switches workspaces and delivers no axis to the client.
    wheel(&mut broker, MOD_SUPER, 0, 15.0);
    let st = sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "scroll forward workspace",
    );
    assert_eq!(st["adapter_dispatch_queued"], "1");
    a.pump(Duration::from_millis(60))
        .expect("pump matched down");
    assert!(
        a.pointer_axes().is_empty(),
        "matched vertical down leaked to client"
    );
    wheel(&mut broker, MOD_SUPER, 0, -15.0);
    let st = sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "scroll backward workspace",
    );
    assert_eq!(st["bindings_generation"], "1");
    a.pump(Duration::from_millis(60)).expect("pump matched up");
    assert!(
        a.pointer_axes().is_empty(),
        "matched vertical up leaked to client"
    );

    // A physical /input key line with a reserved pseudo-keycode stays a key
    // event and never triggers the wheel binding.
    broker.send(&format!("modifiers {MOD_SUPER} 0 0 0"));
    broker.send(&format!("key {KEYCODE_MOUSE_DOWN} pressed"));
    broker.send(&format!("key {KEYCODE_MOUSE_DOWN} released"));
    broker.send("modifiers 0 0 0 0");
    a.wait_key_count(2, T)
        .expect("physical pseudo-key passthrough");
    assert_eq!(sess.status()["workspace"], "1");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "1");

    // Wrong modifiers, horizontal axis and wrong pointer button pass through.
    wheel(&mut broker, 8, 0, 15.0);
    a.wait_pointer_axis_count(1, T)
        .expect("wrong modifier axis passthrough");
    let axes = a.pointer_axes();
    assert_eq!((axes[0].axis, axes[0].value), (0, 15.0));
    wheel(&mut broker, MOD_SUPER, 1, -7.5);
    a.wait_pointer_axis_count(2, T)
        .expect("horizontal axis passthrough");
    let axes = a.pointer_axes();
    assert_eq!((axes[1].axis, axes[1].value), (1, -7.5));
    broker.send(&format!("modifiers {MOD_SUPER} 0 0 0"));
    broker.send(&format!("pointer-button {BTN_LEFT} pressed"));
    broker.send(&format!("pointer-button {BTN_LEFT} released"));
    broker.send("modifiers 0 0 0 0");
    a.wait_pointer_button_count(2, T)
        .expect("wrong button passthrough");
    assert_eq!(sess.status()["workspace"], "1");

    // While locked the axis goes only to the lock client: no workspace change,
    // no ordinary-client axis and no adapter dispatch.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock flow");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "locked status",
    );
    broker.send("pointer-move 40 50");
    lock.wait_pointer_enter_count(1, T)
        .expect("lock pointer enter");
    broker.send(&format!("modifiers {MOD_SUPER} 0 0 0"));
    broker.send("pointer-axis 0 15.0");
    lock.wait_pointer_axis_count(1, T).expect("lock axis");
    assert_eq!(
        (lock.pointer_axes()[0].axis, lock.pointer_axes()[0].value),
        (0, 15.0)
    );
    broker.send("modifiers 0 0 0 0");
    let st = sess.status();
    assert_eq!(st["workspace"], "1");
    assert_eq!(st["adapter_dispatch_queued"], "1");
    a.pump(Duration::from_millis(60))
        .expect("ordinary pump locked");
    assert_eq!(
        a.pointer_axes().len(),
        2,
        "locked axis leaked to ordinary client"
    );
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );

    // Worker replacement retains the configured bindings and continues routing.
    let pre = sess.status();
    let old_pid = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    let st = sess.wait_status(
        |s| {
            s.get("worker_pid")
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|pid| pid != 0 && pid != old_pid)
                && s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
        },
        T,
        "worker recovered",
    );
    assert_eq!(st["bindings_generation"], "1");
    assert_eq!(st["bindings_records"], "3");
    assert_eq!(st["input_source_connected"], "1");
    assert_eq!(st["accepted_connections"], pre["accepted_connections"]);
    assert_eq!(st["active_connection_ids"], pre["active_connection_ids"]);
    wheel(&mut broker, MOD_SUPER, 0, 15.0);
    sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "scroll after worker recovery",
    );
    a.pump(Duration::from_millis(60)).expect("pump recovered");
    assert_eq!(a.pointer_axes().len(), 2, "recovered axis leaked");
    wheel(&mut broker, MOD_SUPER, 0, -15.0);
    sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "scroll back after worker recovery",
    );

    // A replacement table without wheel records lets SUPER+vertical pass through.
    let ok2 = adapter.install(2, &["rec 64 28 native focus_next"]);
    assert_eq!(
        ok2,
        "ok install token=2 gen=2 records=1 native=1 aliases=0 defaults=0\n"
    );
    let st = sess.wait_status(
        |s| s.get("bindings_generation") == Some(&"2".to_string()),
        T,
        "generation 2",
    );
    assert_eq!(st["bindings_records"], "1");
    broker.send("pointer-move 100 100");
    a.pump(Duration::from_millis(40)).expect("pointer restore");
    wheel(&mut broker, MOD_SUPER, 0, 15.0);
    a.wait_pointer_axis_count(3, T)
        .expect("unbound axis passthrough");
    let axes = a.pointer_axes();
    assert_eq!((axes[2].axis, axes[2].value), (0, 15.0));
    assert_eq!(sess.status()["workspace"], "1");
    sess.quit();
}

#[test]
fn configured_resize_bindings_adjust_geometry_pixels_recovery_and_lock() {
    const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
    let scene = |a: (i32, i32, u32, u32), b: (i32, i32, u32, u32)| {
        expected_solid_scene(&[
            SolidLayer {
                x: a.0,
                y: a.1,
                tile_w: a.2,
                tile_h: a.3,
                src_w: 320,
                src_h: 240,
                color: COL_A,
            },
            SolidLayer {
                x: b.0,
                y: b.1,
                tile_w: b.2,
                tile_h: b.3,
                src_w: 320,
                src_h: 240,
                color: COL_B,
            },
        ])
    };
    let mut sess = SessionProc::launch_with_input_source_wm(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut broker = FakeBroker::connect(&sess);
    broker.hello("keyboard,pointer", "resize-seat");
    wait_source_connected(&sess);
    let mut adapter = TestAdapter::connect(&sess);
    adapter.send("hello 5\n");
    assert_eq!(adapter.recv(), "ok hello\n");
    let records = [
        "rec 64 12 native resize:-100:0",
        "rec 64 13 native resize:100:0",
        "rec 65 12 native resize:0:-100",
        "rec 65 13 native resize:0:100",
        "rec 72 12 native resize:-25:0",
        "rec 72 13 native resize:25:0",
        "rec 73 12 native resize:0:-25",
        "rec 73 13 native resize:0:25",
        "rec 68 12 native resize:-300:0",
        "rec 68 13 native resize:300:0",
        "rec 69 12 native resize:0:-300",
        "rec 69 13 native resize:0:300",
        "rec 64 36 native toggle_split",
    ];
    assert_eq!(
        adapter.install(1, &records),
        "ok install token=1 gen=1 records=13 native=13 aliases=0 defaults=0\n"
    );
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].x == 0
                && l[0].tile_w == 160
                && l[1].x == 160
                && l[1].tile_w == 160
                && l[1].focused
        },
        "initial two tiled windows",
    );
    let a_key = layout[0].key();
    let b_key = layout[1].key();
    assert_eq!(sess.status()["wm_focus"], b_key);
    sess.wait_output_raw(
        1,
        &scene((0, 0, 160, 240), (160, 0, 160, 240)),
        T,
        "initial solid scene",
    );

    // Pinned SUPER+code:20 (resize -100:0) expands the focused right window
    // leftwards to 60/260 px through the configured binding and trusted input.
    key_chord(&mut broker, MOD_SUPER, KEY_MINUS);
    let (st, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == a_key
                && l[0].x == 0
                && l[0].tile_w == 60
                && l[1].key() == b_key
                && l[1].x == 60
                && l[1].tile_w == 260
                && l[1].focused
                && l[1].configured_w == 260
        },
        "configured SUPER+code:20 resize",
    );
    assert_eq!(st["bindings_generation"], "1");
    assert_eq!(st["bindings_records"], "13");
    assert_eq!(st["bindings_native"], "13");
    assert_eq!(st["adapter_dispatch_queued"], "0");
    assert_eq!(st["adapter_installs_ok"], "1");
    let commands_after_resize = status_u64(&st, "wm_commands");
    a.wait_toplevel_configure(60, 240, false, T)
        .expect("a configure after resize");
    b.wait_toplevel_configure(260, 240, true, T)
        .expect("b configure after resize");
    a.pump(Duration::from_millis(30)).expect("a pump");
    b.pump(Duration::from_millis(30)).expect("b pump");
    assert!(a.key_events().is_empty() && b.key_events().is_empty());
    sess.wait_output_raw(
        1,
        &scene((0, 0, 60, 240), (60, 0, 260, 240)),
        T,
        "exact solid pixels after resize -100",
    );

    // Pinned small deltas: SUPER+ALT+code:20 (-25) then code:21 (+25) restore
    // the exact 60/260 boundary; repeated resize is deterministic.
    key_chord(&mut broker, MOD_SUPER | MOD_ALT, KEY_MINUS);
    wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].tile_w == 35 && l[1].x == 35 && l[1].tile_w == 285,
        "resize -25",
    );
    sess.wait_output_raw(
        1,
        &scene((0, 0, 35, 240), (35, 0, 285, 240)),
        T,
        "exact solid pixels after resize -25",
    );
    key_chord(&mut broker, MOD_SUPER | MOD_ALT, KEY_EQUAL);
    let (st, _) = wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].tile_w == 60 && l[1].x == 60 && l[1].tile_w == 260,
        "resize +25 back",
    );
    assert_eq!(st["bindings_generation"], "1");
    assert_eq!(status_u64(&st, "wm_commands"), commands_after_resize + 2);

    // Worker SIGKILL replacement preserves resized geometry, exact pixels,
    // connection identity and bindings generation.
    let pre = sess.status();
    let pre_epoch = status_u64(&pre, "epoch");
    let old_pid = sess.worker_pid();
    let pre_connections = pre["active_connection_ids"].clone();
    let pre_accepted = pre["accepted_connections"].clone();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        T,
        "worker recovery after resize",
    );
    assert_ne!(sess.worker_pid(), old_pid);
    assert_eq!(recovered["active_connection_ids"], pre_connections);
    assert_eq!(recovered["accepted_connections"], pre_accepted);
    assert_eq!(recovered["bindings_generation"], "1");
    assert_eq!(recovered["bindings_records"], "13");
    let (_, recovered_layout) = wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].tile_w == 60 && l[1].x == 60 && l[1].tile_w == 260 && l[1].focused,
        "resized geometry after recovery",
    );
    assert_eq!(recovered_layout[0].key(), a_key);
    assert_eq!(recovered_layout[1].key(), b_key);
    sess.wait_output_raw(
        recovered["epoch"].parse().unwrap(),
        &scene((0, 0, 60, 240), (60, 0, 260, 240)),
        T,
        "recovered resized solid pixels",
    );

    // Lock suppresses configured native resize: key goes to the lock surface,
    // no WM mutation, no layout generation change, no command count change.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock flow");
    lock.wait_locked(T).expect("locked event");
    let locked_before = sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "locked status",
    );
    let locked_generation = locked_before["layout_generation"].clone();
    let locked_commands = status_u64(&locked_before, "wm_commands");
    let locked_queued = locked_before["adapter_dispatch_queued"].clone();
    key_chord(&mut broker, MOD_SUPER, KEY_MINUS);
    lock.wait_key_count(2, T).expect("lock receives resize key");
    let locked_after = sess.status();
    assert_eq!(locked_after["lock_phase"], "locked");
    assert_eq!(locked_after["layout_generation"], locked_generation);
    assert_eq!(status_u64(&locked_after, "wm_commands"), locked_commands);
    assert_eq!(locked_after["adapter_dispatch_queued"], locked_queued);
    assert_eq!(locked_after["bindings_generation"], "1");
    assert_eq!(locked_after["bindings_records"], "13");
    let (_, locked_layout) = wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].tile_w == 60 && l[1].x == 60 && l[1].tile_w == 260,
        "locked resize suppressed geometry",
    );
    assert_eq!(locked_layout[0].key(), a_key);
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );
    // Unlocked resize resumes: SUPER+code:21 (+100:0) restores 160/160.
    key_chord(&mut broker, MOD_SUPER, KEY_EQUAL);
    let (st, _) = wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].tile_w == 160 && l[1].x == 160 && l[1].tile_w == 160,
        "resize resumes after unlock",
    );
    assert_eq!(st["bindings_generation"], "1");
    assert!(status_u64(&st, "wm_commands") > locked_commands);
    sess.wait_output_raw(
        1,
        &scene((0, 0, 160, 240), (160, 0, 160, 240)),
        T,
        "restored solid pixels after unlock",
    );

    // Toggle split (pinned SUPER+J) then vertical pinned resize deltas and
    // ratio clamps, with exact solid scene oracles throughout.
    key_chord(&mut broker, MOD_SUPER, KEY_J);
    wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].x == 0
                && l[0].y == 0
                && l[0].tile_w == 320
                && l[0].tile_h == 120
                && l[1].x == 0
                && l[1].y == 120
                && l[1].tile_w == 320
                && l[1].tile_h == 120
        },
        "vertical split after toggle_split",
    );
    sess.wait_output_raw(
        1,
        &scene((0, 0, 320, 120), (0, 120, 320, 120)),
        T,
        "vertical split solid scene",
    );
    key_chord(&mut broker, MOD_SUPER | MOD_SHIFT, KEY_MINUS);
    wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].tile_h == 20 && l[1].y == 20 && l[1].tile_h == 220,
        "vertical resize -100",
    );
    sess.wait_output_raw(
        1,
        &scene((0, 0, 320, 20), (0, 20, 320, 220)),
        T,
        "vertical resize -100 pixels",
    );
    key_chord(&mut broker, MOD_SUPER | MOD_SHIFT, KEY_EQUAL);
    wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].tile_h == 120 && l[1].y == 120 && l[1].tile_h == 120,
        "vertical resize +100 back",
    );
    key_chord(&mut broker, MOD_SUPER | MOD_CTRL | MOD_SHIFT, KEY_EQUAL);
    wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].tile_h == 228 && l[1].y == 228 && l[1].tile_h == 12,
        "vertical resize +300 clamped",
    );
    sess.wait_output_raw(
        1,
        &scene((0, 0, 320, 228), (0, 228, 320, 12)),
        T,
        "vertical clamp +300 pixels",
    );
    key_chord(&mut broker, MOD_SUPER | MOD_CTRL | MOD_SHIFT, KEY_MINUS);
    wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].tile_h == 12 && l[1].y == 12 && l[1].tile_h == 228,
        "vertical resize -300 clamped",
    );
    sess.wait_output_raw(
        1,
        &scene((0, 0, 320, 12), (0, 12, 320, 228)),
        T,
        "vertical clamp -300 pixels",
    );
    let final_status = sess.status();
    assert_eq!(final_status["bindings_generation"], "1");
    assert_eq!(final_status["bindings_records"], "13");
    assert_eq!(final_status["adapter_dispatch_queued"], "0");
    sess.quit();
}

#[test]
fn configured_monitor_zorder_and_shared_chord_bindings_consume_keys_and_preserve_order() {
    const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
    const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
    let mut sess = SessionProc::launch_with_input_source_wm(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut broker = FakeBroker::connect(&sess);
    broker.hello("keyboard", "d314-seat");
    wait_source_connected(&sess);
    let mut adapter = TestAdapter::connect(&sess);
    adapter.send("hello 5\n");
    assert_eq!(adapter.recv(), "ok hello\n");
    let records = [
        "rec 12 15 native focus_monitor_next",
        "rec 13 15 native focus_monitor_prev",
        "rec 73 105 native move_to_monitor:left",
        "rec 73 106 native move_to_monitor:right",
        "rec 73 103 native move_to_monitor:up",
        "rec 73 108 native move_to_monitor:down",
        "rec 69 105 native move_window_to_monitor:left",
        "rec 69 106 native move_window_to_monitor:right",
        "rec 69 103 native move_window_to_monitor:up",
        "rec 69 108 native move_window_to_monitor:down",
        "rec 72 30 native alter_zorder_top",
        "rec 72 48 native alter_zorder_bottom",
        "rec 8 15 native focus_next+alter_zorder_top",
        "rec 9 15 native alter_zorder_bottom+focus_prev",
    ];
    assert_eq!(
        adapter.install(1, &records),
        "ok install token=1 gen=1 records=14 native=14 aliases=0 defaults=0\n"
    );
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let (_, layout) = wait_layout(&sess, |l| l.len() == 1 && l[0].focused, "single a");
    let key_a = layout[0].key();
    a.wait_keyboard_enter_count(1, T).expect("a keyboard focus");

    // All ten recovered identity monitor/focus commands consume the chord
    // without mutating WM/workspace/focus state or leaking the key.
    for (mods, keycode, label) in [
        (MOD_CTRL | MOD_ALT, KEY_TAB, "focus_monitor_next"),
        (
            MOD_CTRL | MOD_ALT | MOD_SHIFT,
            KEY_TAB,
            "focus_monitor_prev",
        ),
        (
            MOD_SUPER | MOD_SHIFT | MOD_ALT,
            KEY_LEFT,
            "move_to_monitor:left",
        ),
        (
            MOD_SUPER | MOD_SHIFT | MOD_ALT,
            KEY_RIGHT,
            "move_to_monitor:right",
        ),
        (
            MOD_SUPER | MOD_SHIFT | MOD_ALT,
            KEY_UP,
            "move_to_monitor:up",
        ),
        (
            MOD_SUPER | MOD_SHIFT | MOD_ALT,
            KEY_DOWN,
            "move_to_monitor:down",
        ),
        (
            MOD_SUPER | MOD_SHIFT | MOD_CTRL,
            KEY_LEFT,
            "move_window_to_monitor:left",
        ),
        (
            MOD_SUPER | MOD_SHIFT | MOD_CTRL,
            KEY_RIGHT,
            "move_window_to_monitor:right",
        ),
        (
            MOD_SUPER | MOD_SHIFT | MOD_CTRL,
            KEY_UP,
            "move_window_to_monitor:up",
        ),
        (
            MOD_SUPER | MOD_SHIFT | MOD_CTRL,
            KEY_DOWN,
            "move_window_to_monitor:down",
        ),
    ] {
        let before = sess.status();
        let commands = status_u64(&before, "wm_commands");
        key_chord(&mut broker, mods, keycode);
        let after = wait_status(&sess, label, |s| {
            status_u64(s, "wm_commands") == commands + 1
        });
        assert_eq!(after["workspace"], before["workspace"], "{label}");
        assert_eq!(after["wm_focus"], before["wm_focus"], "{label}");
        assert_eq!(after["wm_layout"], before["wm_layout"], "{label}");
        assert_eq!(
            after["layout_generation"], before["layout_generation"],
            "{label}"
        );
        assert_eq!(after["bindings_records"], "14");
        a.pump(Duration::from_millis(20)).expect("a pump identity");
        assert!(
            a.key_events().is_empty(),
            "identity chord {label} leaked key to focused client"
        );
    }
    // Positive control: an unbound chord reaches the focused client.
    key_chord(&mut broker, 0, KEY_X);
    a.wait_key_count(2, T).expect("unbound key reaches client");
    assert_eq!((a.key_events()[0].key, a.key_events()[0].state), (KEY_X, 1));
    assert_eq!((a.key_events()[1].key, a.key_events()[1].state), (KEY_X, 0));
    let a_keys = a.key_events().len();

    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().any(|e| e.key() == key_a),
        "two windows",
    );
    let key_b = layout
        .iter()
        .find(|e| e.key() != key_a)
        .expect("b key")
        .key();
    wait_layout(
        &sess,
        |l| l.iter().any(|e| e.key() == key_b && e.focused),
        "b focused",
    );
    b.wait_keyboard_enter_count(1, T).expect("b keyboard focus");

    // Tiled windows ignore alter_zorder top/bottom while consuming the key.
    for (keycode, label) in [
        (KEY_A, "tiled alter_zorder_top"),
        (KEY_B, "tiled alter_zorder_bottom"),
    ] {
        let before = sess.status();
        let commands = status_u64(&before, "wm_commands");
        key_chord(&mut broker, MOD_SUPER | MOD_ALT, keycode);
        let after = wait_status(&sess, label, |s| {
            status_u64(s, "wm_commands") == commands + 1
        });
        assert_eq!(after["wm_focus"], before["wm_focus"], "{label}");
        assert_eq!(after["wm_layout"], before["wm_layout"], "{label}");
        assert_eq!(
            after["layout_generation"], before["layout_generation"],
            "{label}"
        );
        b.pump(Duration::from_millis(20)).expect("b pump tiled");
        assert!(b.key_events().is_empty(), "{label} leaked key");
    }

    // Floating windows respect alter_zorder top/bottom on the focused window.
    let state = sess.ctl("omarchy-state");
    let id_a = state_window_id(&state, &key_a);
    let id_b = state_window_id(&state, &key_b);
    for id in [id_a, id_b] {
        assert!(
            sess.ctl(&format!("omarchy-toggle-float {id}"))
                .starts_with("ok"),
            "float window {id}"
        );
    }
    assert_eq!(
        sess.ctl(&format!("omarchy-focus-window {id_a}")).trim_end(),
        format!("ok wm-focus-window {id_a}")
    );
    wait_status(&sess, "focus a floating", |s| {
        s.get("wm_focus") == Some(&key_a)
    });
    let order = |sess: &SessionProc| -> Vec<String> {
        parse_wm_layout(&sess.status())
            .expect("layout")
            .iter()
            .map(|e| e.key())
            .collect()
    };
    assert_eq!(order(&sess), vec![key_a.clone(), key_b.clone()]);
    let before = sess.status();
    let commands = status_u64(&before, "wm_commands");
    key_chord(&mut broker, MOD_SUPER | MOD_ALT, KEY_A);
    let after = wait_status(&sess, "floating alter_zorder_top", |s| {
        status_u64(s, "wm_commands") == commands + 1
    });
    assert_eq!(
        parse_wm_layout(&after)
            .unwrap()
            .iter()
            .map(|e| e.key())
            .collect::<Vec<_>>(),
        vec![key_b.clone(), key_a.clone()]
    );
    assert_eq!(after["wm_focus"], key_a);
    a.pump(Duration::from_millis(20)).expect("a pump top");
    assert_eq!(a.key_events().len(), a_keys, "alter_zorder_top leaked key");
    let before = sess.status();
    let commands = status_u64(&before, "wm_commands");
    key_chord(&mut broker, MOD_SUPER | MOD_ALT, KEY_B);
    let after = wait_status(&sess, "floating alter_zorder_bottom", |s| {
        status_u64(s, "wm_commands") == commands + 1
    });
    assert_eq!(
        parse_wm_layout(&after)
            .unwrap()
            .iter()
            .map(|e| e.key())
            .collect::<Vec<_>>(),
        vec![key_a.clone(), key_b.clone()]
    );
    assert_eq!(after["wm_focus"], key_a);
    a.pump(Duration::from_millis(20)).expect("a pump bottom");
    assert_eq!(
        a.key_events().len(),
        a_keys,
        "alter_zorder_bottom leaked key"
    );

    // Three floating windows prove shared-chord declaration order: ALT+TAB
    // focuses next then raises; ALT+SHIFT+TAB lowers the old active then
    // focuses previous.
    let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("connect c");
    c.commit_solid(COL_C, 320, 240, T).expect("c commit");
    let (_, layout) = wait_layout(&sess, |l| l.len() == 3, "three windows");
    let key_c = layout
        .iter()
        .find(|e| e.key() != key_a && e.key() != key_b)
        .expect("c key")
        .key();
    let state = sess.ctl("omarchy-state");
    let id_c = state_window_id(&state, &key_c);
    assert!(
        sess.ctl(&format!("omarchy-toggle-float {id_c}"))
            .starts_with("ok"),
        "float window c"
    );
    assert_eq!(
        sess.ctl(&format!("omarchy-focus-window {id_a}")).trim_end(),
        format!("ok wm-focus-window {id_a}")
    );
    wait_status(&sess, "focus a sequences", |s| {
        s.get("wm_focus") == Some(&key_a)
    });
    assert_eq!(
        order(&sess),
        vec![key_a.clone(), key_b.clone(), key_c.clone()]
    );
    let before = sess.status();
    let commands = status_u64(&before, "wm_commands");
    key_chord(&mut broker, MOD_ALT, KEY_TAB);
    let after = wait_status(&sess, "ALT+TAB ordered sequence", |s| {
        status_u64(s, "wm_commands") == commands + 2
    });
    assert_eq!(
        parse_wm_layout(&after)
            .unwrap()
            .iter()
            .map(|e| e.key())
            .collect::<Vec<_>>(),
        vec![key_a.clone(), key_c.clone(), key_b.clone()]
    );
    assert_eq!(after["wm_focus"], key_b);
    a.pump(Duration::from_millis(20)).expect("a pump alt-tab");
    b.pump(Duration::from_millis(20)).expect("b pump alt-tab");
    c.pump(Duration::from_millis(20)).expect("c pump alt-tab");
    assert_eq!(a.key_events().len(), a_keys, "ALT+TAB leaked key to a");
    assert!(b.key_events().is_empty(), "ALT+TAB leaked key to b");
    assert!(c.key_events().is_empty(), "ALT+TAB leaked key to c");

    let before = sess.status();
    let commands = status_u64(&before, "wm_commands");
    key_chord(&mut broker, MOD_ALT | MOD_SHIFT, KEY_TAB);
    let after = wait_status(&sess, "ALT+SHIFT+TAB ordered sequence", |s| {
        status_u64(s, "wm_commands") == commands + 2
    });
    assert_eq!(
        parse_wm_layout(&after)
            .unwrap()
            .iter()
            .map(|e| e.key())
            .collect::<Vec<_>>(),
        vec![key_b.clone(), key_a.clone(), key_c.clone()]
    );
    assert_eq!(after["wm_focus"], key_c);
    a.pump(Duration::from_millis(20)).expect("a pump shift-tab");
    b.pump(Duration::from_millis(20)).expect("b pump shift-tab");
    c.pump(Duration::from_millis(20)).expect("c pump shift-tab");
    assert_eq!(
        a.key_events().len(),
        a_keys,
        "ALT+SHIFT+TAB leaked key to a"
    );
    assert!(b.key_events().is_empty(), "ALT+SHIFT+TAB leaked key to b");
    assert!(c.key_events().is_empty(), "ALT+SHIFT+TAB leaked key to c");
    sess.quit();
}

#[test]
fn input_source_is_isolated_by_lock_and_cannot_unlock_on_broker_loss_or_worker_kill() {
    let mut sess = SessionProc::launch_with_input_source(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut ordinary = connect_seat_client(&sess);
    ordinary.commit_frame(1, T).expect("ordinary frame 1");
    sess.wait_output(1, 1, T);
    let expected_normal = expected_output(1);

    let mut broker = FakeBroker::connect(&sess);
    broker.hello("keyboard,pointer", "lock-seat");
    wait_source_connected(&sess);
    broker.send(&format!("key {KEY_A} pressed"));
    broker.send(&format!("key {KEY_A} released"));
    ordinary
        .wait_key_count(2, T)
        .expect("ordinary pre-lock input");
    let ordinary_keys_before = ordinary.key_events().len();
    let ordinary_pointers_before = ordinary.pointer_enters().len();

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock flow");
    lock.wait_locked(T).expect("locked event");
    let st = wait_status(&sess, "lock locked", |s| {
        s.get("lock_phase").is_some_and(|v| v == "locked")
    });
    assert_eq!(st["locked"], "1");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "lock output");
    ordinary
        .pump(Duration::from_millis(100))
        .expect("ordinary pump");
    let ordinary_keys_before = ordinary.key_events().len().max(ordinary_keys_before);
    let ordinary_pointers_before = ordinary
        .pointer_enters()
        .len()
        .max(ordinary_pointers_before);
    let ordinary_buttons_before = ordinary.pointer_buttons().len();
    let ordinary_motions_before = ordinary.pointer_motions().len();

    // Virtual input reaches only the lock client.
    broker.send(&format!("key {KEY_B} pressed"));
    broker.send(&format!("key {KEY_B} released"));
    broker.send("pointer-move 40 50");
    broker.send(&format!("pointer-button {BTN_LEFT} pressed"));
    broker.send(&format!("pointer-button {BTN_LEFT} released"));
    broker.send("pointer-axis 0 15.0");
    lock.wait_key_count(2, T).expect("lock key events");
    lock.wait_pointer_enter_count(1, T)
        .expect("lock pointer enter");
    lock.wait_pointer_button_count(2, T).expect("lock buttons");
    lock.wait_pointer_axis_count(1, T).expect("lock axis");
    assert_eq!(
        (lock.key_events()[0].key, lock.key_events()[1].key),
        (KEY_B, KEY_B)
    );
    let lock_enter = &lock.pointer_enters()[0];
    assert_eq!((lock_enter.x, lock_enter.y), (40.0, 50.0));
    ordinary
        .pump(Duration::from_millis(100))
        .expect("ordinary pump");
    assert_eq!(
        ordinary.key_events().len(),
        ordinary_keys_before,
        "ordinary keys leaked"
    );
    assert_eq!(
        ordinary.pointer_enters().len(),
        ordinary_pointers_before,
        "ordinary pointer focus leaked"
    );
    assert_eq!(ordinary.pointer_buttons().len(), ordinary_buttons_before);
    assert_eq!(ordinary.pointer_motions().len(), ordinary_motions_before);

    // Broker disconnect/restart never unlocks; held lock input is cleared and a
    // new source is accepted while the session stays locked.
    broker.send(&format!("key {KEY_A} pressed"));
    lock.wait_key_count(3, T).expect("lock held key press");
    broker.disconnect();
    let st = wait_status(&sess, "broker loss while locked", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "0")
            && s.get("keys_down").is_some_and(|v| v == "0")
    });
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["locked"], "1");
    lock.wait_key_count(4, T).expect("lock sees held release");
    assert_eq!(
        lock.key_events().last().map(|k| (k.key, k.state)),
        Some((KEY_A, 0))
    );
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "lock output after broker loss");
    let mut restarted = FakeBroker::connect(&sess);
    restarted.hello("keyboard,pointer", "lock-seat-restarted");
    wait_source_connected(&sess);
    restarted.send(&format!("key {KEY_B} pressed"));
    restarted.send(&format!("key {KEY_B} released"));
    lock.wait_key_count(6, T)
        .expect("restarted source reaches lock");
    let st = sess.status();
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["locked"], "1");
    ordinary
        .pump(Duration::from_millis(50))
        .expect("ordinary pump");
    assert_eq!(ordinary.key_events().len(), ordinary_keys_before);

    // Worker SIGKILL while locked with the source active: lock state survives,
    // output restores exact lock pixels, source stays connected and input
    // continues to the lock client on the same connections.
    let accepted_before = st["accepted_connections"].clone();
    let active_ids_before = st["active_connection_ids"].clone();
    let old_pid = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    let st = wait_status(&sess, "worker recovered while locked", |s| {
        s.get("worker_pid")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|pid| pid != 0 && pid != old_pid)
            && s.get("phase").is_some_and(|v| v == "running")
            && s.get("restoring").is_some_and(|v| v == "0")
    });
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["input_source_connected"], "1");
    assert_eq!(st["accepted_connections"], accepted_before);
    assert_eq!(st["active_connection_ids"], active_ids_before);
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "restored lock output");
    restarted.send(&format!("key {KEY_A} pressed"));
    restarted.send(&format!("key {KEY_A} released"));
    lock.wait_key_count(8, T)
        .expect("input works after worker recovery");
    ordinary
        .pump(Duration::from_millis(50))
        .expect("ordinary pump");
    assert_eq!(ordinary.key_events().len(), ordinary_keys_before);

    // Unlock restores ordinary content and routing; source input reaches it.
    lock.unlock_and_destroy().expect("unlock");
    wait_status(&sess, "unlocked", |s| {
        s.get("lock_phase").is_some_and(|v| v == "unlocked")
    });
    sess.wait_output_raw(1, &expected_normal, T, "restored ordinary output");
    ordinary
        .wait_keyboard_enter_count(2, T)
        .expect("ordinary focus restored");
    let keys_after_unlock = ordinary.key_events().len();
    restarted.send(&format!("key {KEY_B} pressed"));
    restarted.send(&format!("key {KEY_B} released"));
    ordinary
        .wait_key_count(keys_after_unlock + 2, T)
        .expect("ordinary input after unlock");
    sess.quit();
}

#[test]
fn input_source_survives_worker_replacement_while_worker_is_stalled() {
    let mut sess = SessionProc::launch_with_input_source(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat_client(&sess);
    client.commit_frame(1, T).expect("commit frame 1");
    sess.wait_output(1, 1, T);
    let expected_a = expected_output(1);
    let mut broker = FakeBroker::connect(&sess);
    broker.hello("keyboard,pointer", "recovery-seat");
    wait_source_connected(&sess);
    broker.send(&format!("key {KEY_A} pressed"));
    client.wait_key_count(1, T).expect("key press");
    assert_eq!(sess.status()["keys_down"], "1");

    // Pause the worker before ready (it never presents); input-source events
    // must still be processed and routed to the focused client.
    sess.arm_fault("before_ready_pause");
    let old_pid = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    let st = wait_status(&sess, "replacement paused", |s| {
        s.get("worker_pid")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|pid| pid != 0 && pid != old_pid)
    });
    assert_eq!(st["input_source_connected"], "1");
    let accepted_before = st["accepted_connections"].clone();
    broker.send(&format!("key {KEY_A} released"));
    broker.send(&format!("key {KEY_B} pressed"));
    broker.send(&format!("key {KEY_B} released"));
    client
        .wait_key_count(4, T)
        .expect("input during stalled worker");
    assert_eq!(
        (client.key_events()[1].key, client.key_events()[1].state),
        (KEY_A, 0)
    );
    assert_eq!(
        (client.key_events()[2].key, client.key_events()[2].state),
        (KEY_B, 1)
    );
    assert_eq!(sess.status()["keys_down"], "0");
    // Release the stalled worker; restored output is frame A and input continues.
    release_marker(&marker);
    let st = wait_status(&sess, "worker running", |s| {
        s.get("phase").is_some_and(|v| v == "running")
            && s.get("restoring").is_some_and(|v| v == "0")
    });
    assert_eq!(st["accepted_connections"], accepted_before);
    assert_eq!(st["input_source_connected"], "1");
    sess.wait_output_raw(1, &expected_a, T, "restored frame A");
    broker.send(&format!("key {KEY_A} pressed"));
    broker.send(&format!("key {KEY_A} released"));
    client.wait_key_count(6, T).expect("input after recovery");
    sess.quit();
}

fn release_marker(marker: &Path) {
    let mut path = marker.as_os_str().to_os_string();
    path.push(".release");
    fs::write(std::path::PathBuf::from(path), b"go\n").expect("write release marker");
}

#[test]
fn input_source_trust_policy_is_fail_closed_and_checks_peer_executable() {
    // No configured --trusted-input-source: production default is fail-closed.
    let mut sess = SessionProc::launch_input_source_no_policy(1000, 3000);
    sess.wait_epoch_running(1, T);
    let st = sess.status();
    assert_eq!(st["input_source_policy"], "none");
    assert_eq!(st["input_source_trusted_sources"], "0");
    let mut rejected_broker = FakeBroker::connect(&sess);
    rejected_broker.hello_allowing_closure("keyboard,pointer", "should-not-attach");
    let st = wait_status(&sess, "fail-closed input source rejected", |s| {
        s.get("input_source_rejected").is_some_and(|v| v == "1")
    });
    assert_eq!(st["input_source_connected"], "0");
    assert_eq!(st["input_source_accepted"], "0");
    assert_eq!(st["input_source_pending"], "0");
    assert_eq!(st["input_source_name"], "-");
    drop(rejected_broker);
    sess.quit();

    // Allowlist containing only the test binary: the test process connects as
    // a trusted broker, while a same-uid process with a different executable
    // (the pikes helper binary) is rejected without displacing it.
    let mut sess = SessionProc::launch_with_input_source(1000, 3000);
    sess.wait_epoch_running(1, T);
    let st = sess.status();
    assert_eq!(st["input_source_policy"], "configured");
    assert_eq!(st["input_source_trusted_sources"], "1");
    let mut client = connect_seat_client(&sess);
    client.commit_frame(1, T).expect("commit frame 1");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard focus");
    let mut broker = FakeBroker::connect(&sess);
    broker.hello("keyboard,pointer", "trusted-active");
    wait_source_connected(&sess);
    broker.send(&format!("key {KEY_A} pressed"));
    broker.send(&format!("key {KEY_A} released"));
    client
        .wait_key_count(2, T)
        .expect("trusted input delivered");

    let rejected_before = status_u64(&sess.status(), "input_source_rejected");
    let probe_exe = env!("CARGO_BIN_EXE_pikes");
    let probe = Command::new(probe_exe)
        .arg("input-source-probe")
        .arg("--socket")
        .arg(sess.input_socket_path())
        .arg("--send")
        .arg("hello caps=keyboard,pointer name=untrusted-probe")
        .arg("--hold-ms")
        .arg("20")
        .output()
        .expect("spawn untrusted same-uid probe");
    if !probe.status.success() {
        let stderr = String::from_utf8_lossy(&probe.stderr);
        let closure = stderr.contains("write input line:")
            && (stderr.contains("Broken pipe")
                || stderr.contains("Connection reset")
                || stderr.contains("os error 32")
                || stderr.contains("os error 104"));
        assert!(
            closure,
            "untrusted probe failed unexpectedly: status={:?} stderr={stderr}",
            probe.status
        );
    }
    let st = wait_status(&sess, "untrusted same-uid probe rejected", |s| {
        status_u64(s, "input_source_rejected") > rejected_before
    });
    assert_eq!(st["input_source_connected"], "1");
    assert_eq!(st["input_source_name"], "trusted-active");
    assert_eq!(st["input_source_accepted"], "1");
    assert_eq!(st["input_source_pending"], "0");
    assert_eq!(st["input_source_disconnects"], "0");
    broker.send(&format!("key {KEY_B} pressed"));
    broker.send(&format!("key {KEY_B} released"));
    client
        .wait_key_count(4, T)
        .expect("active trusted broker unaffected by untrusted peer");
    assert_eq!(
        (client.key_events()[2].key, client.key_events()[2].state),
        (KEY_B, 1)
    );
    broker.disconnect();
    wait_status(&sess, "trusted broker detach", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "0")
    });
    sess.quit();

    // A configured allowlist that does not match the test process rejects a
    // same-uid connection even with a valid hello (fail-closed).
    let allow = vec![std::path::PathBuf::from(env!("CARGO_BIN_EXE_pikes"))];
    let mut sess = SessionProc::launch_with_input_source_allowlist(1000, 3000, &allow);
    sess.wait_epoch_running(1, T);
    let mut broker = FakeBroker::connect(&sess);
    broker.hello_allowing_closure("keyboard,pointer", "wrong-executable");
    let st = wait_status(&sess, "unlisted executable rejected", |s| {
        s.get("input_source_rejected").is_some_and(|v| v == "1")
    });
    assert_eq!(st["input_source_connected"], "0");
    assert_eq!(st["input_source_accepted"], "0");
    assert_eq!(st["input_source_pending"], "0");
    sess.quit();
}

#[test]
fn input_source_pending_handshake_never_displaces_active_source_until_swap() {
    let mut sess = SessionProc::launch_with_input_source(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat_client(&sess);
    client.commit_frame(1, T).expect("commit frame 1");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard focus");
    let mut active = FakeBroker::connect(&sess);
    active.hello("keyboard,pointer", "active-seat");
    wait_source_connected(&sess);
    active.send(&format!("key {KEY_A} pressed"));
    active.send(&format!("key {KEY_A} released"));
    client.wait_key_count(2, T).expect("active input initial");

    // 1. A stalled new connection (no hello) occupies a pending slot only.
    let stalled = FakeBroker::connect(&sess);
    let st = wait_status(&sess, "stalled pending slot", |s| {
        s.get("input_source_pending").is_some_and(|v| v == "1")
    });
    assert_eq!(st["input_source_connected"], "1");
    assert_eq!(st["input_source_name"], "active-seat");
    assert_eq!(st["input_source_accepted"], "1");
    assert_eq!(st["input_source_disconnects"], "0");
    active.send(&format!("key {KEY_B} pressed"));
    active.send(&format!("key {KEY_B} released"));
    client
        .wait_key_count(4, T)
        .expect("active source works with stalled pending");
    assert_eq!(
        (client.key_events()[2].key, client.key_events()[2].state),
        (KEY_B, 1)
    );

    // The stalled pending connection times out without touching the active
    // source (bounded handshake timeout).
    let st = wait_status(&sess, "pending handshake timeout", |s| {
        s.get("input_source_pending").is_some_and(|v| v == "0")
            && status_u64(s, "input_source_rejected") >= 1
    });
    assert_eq!(st["input_source_connected"], "1");
    assert_eq!(st["input_source_name"], "active-seat");
    assert_eq!(st["input_source_disconnects"], "0");
    drop(stalled);
    active.send(&format!("key {KEY_A} pressed"));
    active.send(&format!("key {KEY_A} released"));
    client.wait_key_count(6, T).expect("active after timeout");

    // 2. Malformed and incomplete pending hellos are rejected without
    // displacing the active source. Bounded pending slots reject excess.
    let before = status_u64(&sess.status(), "input_source_rejected");
    let mut bad = FakeBroker::connect(&sess);
    bad.send("hello caps=touch name=bad");
    let st = wait_status(&sess, "bad pending hello rejected", |s| {
        status_u64(s, "input_source_rejected") > before
    });
    assert_eq!(st["input_source_connected"], "1");
    assert_eq!(st["input_source_name"], "active-seat");
    assert_eq!(st["input_source_accepted"], "1");
    drop(bad);

    let before = status_u64(&sess.status(), "input_source_rejected");
    let mut partial = FakeBroker::connect(&sess);
    partial.raw(b"hello caps=keyboard");
    let st = wait_status(&sess, "partial pending hello slot", |s| {
        s.get("input_source_pending").is_some_and(|v| v == "1")
    });
    assert_eq!(st["input_source_name"], "active-seat");
    let mut excess = Vec::new();
    for _ in 0..3 {
        excess.push(FakeBroker::connect(&sess));
    }
    let st = wait_status(&sess, "bounded pending slots", |s| {
        s.get("input_source_pending").is_some_and(|v| v == "2")
            && status_u64(s, "input_source_rejected") > before
    });
    assert_eq!(st["input_source_connected"], "1");
    assert_eq!(st["input_source_name"], "active-seat");
    active.send(&format!("key {KEY_B} pressed"));
    active.send(&format!("key {KEY_B} released"));
    client
        .wait_key_count(8, T)
        .expect("active source works under pending churn");
    drop(partial);
    drop(excess);
    wait_status(&sess, "pending churn cleared", |s| {
        s.get("input_source_pending").is_some_and(|v| v == "0")
    });

    // 3. Valid trusted replacement swaps only after hello; old held physical
    // state is released per D34 before detaching the old source.
    active.send(&format!("key {KEY_A} pressed"));
    let st = wait_status(&sess, "held key before replacement", |s| {
        s.get("keys_down").is_some_and(|v| v == "1")
    });
    client
        .wait_key_count(9, T)
        .expect("held key press delivered");
    assert_eq!(st["input_source_name"], "active-seat");
    let accepted_before = status_u64(&st, "input_source_accepted");
    let disconnects_before = status_u64(&st, "input_source_disconnects");
    let keys_before = client.key_events().len();
    assert_eq!(keys_before, 9);
    let mut replacement = FakeBroker::connect(&sess);
    replacement.hello("keyboard", "replacement-seat");
    let st = wait_status(&sess, "replacement swapped", |s| {
        s.get("input_source_name")
            .is_some_and(|v| v == "replacement-seat")
    });
    assert_eq!(st["input_source_connected"], "1");
    assert_eq!(st["input_source_caps"], "keyboard");
    assert_eq!(st["input_source_pending"], "0");
    assert_eq!(
        status_u64(&st, "input_source_accepted"),
        accepted_before + 1
    );
    assert!(status_u64(&st, "input_source_disconnects") > disconnects_before);
    assert_eq!(st["keys_down"], "0");
    client
        .wait_key_count(keys_before + 1, T)
        .expect("old held key released on swap");
    assert_eq!(
        client
            .key_events()
            .last()
            .map(|event| (event.key, event.state)),
        Some((KEY_A, 0))
    );
    drop(active);
    replacement.send(&format!("key {KEY_B} pressed"));
    replacement.send(&format!("key {KEY_B} released"));
    client
        .wait_key_count(keys_before + 3, T)
        .expect("replacement input delivered");
    assert_eq!(
        client
            .key_events()
            .last()
            .map(|event| (event.key, event.state)),
        Some((KEY_B, 0))
    );
    let st = sess.status();
    assert_eq!(st["input_source_name"], "replacement-seat");
    assert_eq!(st["accepted_connections"], "1");
    sess.quit();
}

#[test]
fn input_source_epoch_fencing_revokes_retired_worker_and_releases_held_state() {
    let mut sess = SessionProc::launch_with_input_source_epoch_fence(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock flow");
    lock.wait_locked(T).expect("locked event");
    let st = wait_status(&sess, "lock locked", |s| {
        s.get("lock_phase").is_some_and(|v| v == "locked")
    });
    assert_eq!(st["locked"], "1");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "lock output");

    let pid1 = sess.worker_pid();
    assert_ne!(pid1, 0);
    let (epoch1, token1) = sess
        .input_epoch_token_args(pid1)
        .expect("epoch 1 worker input token");
    let st = sess.status();
    assert_eq!(st["input_source_token_epoch"], epoch1.to_string());
    assert_eq!(st["input_source_epoch"], "0");
    assert_eq!(st["input_source_connected"], "0");
    let raw_status = sess.ctl("status");
    assert!(
        !raw_status.contains(&token1),
        "input epoch token exposed in status"
    );
    for forbidden in [
        "pointer_x=",
        "pointer_y=",
        "modifiers=",
        "key code",
        "keysym",
    ] {
        assert!(
            !raw_status.contains(forbidden),
            "status exposed raw input content marker {forbidden:?}: {raw_status}"
        );
    }

    // Wrong and absent tokens are rejected before any connection exists.
    let mut wrong = FakeBroker::connect(&sess);
    wrong.hello_epoch_allowing_closure("keyboard,pointer", "wrong-token", epoch1, &"00".repeat(16));
    let st = wait_status(&sess, "wrong epoch token rejected", |s| {
        status_u64(s, "input_source_token_rejected") >= 1
    });
    assert_eq!(st["input_source_connected"], "0");
    assert_eq!(st["input_source_accepted"], "0");

    // The current worker epoch token attaches once.
    let mut old = FakeBroker::connect(&sess);
    old.hello_epoch("keyboard,pointer", "epoch-one", epoch1, &token1);
    let st = wait_status(&sess, "epoch token attached", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "1")
            && s.get("input_source_name").is_some_and(|v| v == "epoch-one")
    });
    assert_eq!(st["input_source_token_epoch"], epoch1.to_string());
    assert_eq!(st["input_source_epoch"], epoch1.to_string());
    assert_eq!(st["input_source_accepted"], "1");

    // The token is single-use: replay cannot attach or displace the active
    // connection of the same epoch.
    let rejected_before = status_u64(&st, "input_source_token_rejected");
    let mut replay = FakeBroker::connect(&sess);
    replay.hello_epoch_allowing_closure("keyboard,pointer", "replay", epoch1, &token1);
    let st = wait_status(&sess, "token replay rejected", |s| {
        status_u64(s, "input_source_token_rejected") > rejected_before
    });
    assert_eq!(st["input_source_name"], "epoch-one");
    assert_eq!(st["input_source_connected"], "1");
    assert_eq!(st["input_source_accepted"], "1");

    // Hold physical state from the current worker connection; only aggregate
    // counts appear in status (no raw keycodes/modifier masks/coordinates).
    old.send(&format!("key {KEY_A} pressed"));
    old.send(&format!("key {KEY_LEFTSHIFT} pressed"));
    old.send("modifiers 1 0 0 0");
    old.send("pointer-move 17 23");
    old.send(&format!("pointer-button {BTN_LEFT} pressed"));
    let st = wait_status(&sess, "held worker input state", |s| {
        s.get("keys_down").is_some_and(|v| v == "2")
            && s.get("pointer_buttons").is_some_and(|v| v == "1")
            && s.get("modifiers_active").is_some_and(|v| v == "1")
    });
    assert_eq!(st["pointer_inside"], "1");
    let raw_status = sess.ctl("status");
    for forbidden in [
        "pointer_x=",
        "pointer_y=",
        "modifiers=",
        "1 0 0 0",
        "1:0:0:0",
    ] {
        assert!(
            !raw_status.contains(forbidden),
            "status exposed raw input content marker {forbidden:?}: {raw_status}"
        );
    }
    lock.wait_key_count(2, T).expect("lock sees held keys");
    lock.wait_modifier_count(1, T).expect("lock modifier");
    lock.wait_pointer_button_count(1, T).expect("lock button");

    // Buffer a partial input line from the worker connection before retiring
    // it; the rest arrives after the fence and must never be delivered.
    old.raw(b"key ");
    lock.pump(Duration::from_millis(30))
        .expect("lock pump partial");

    // Worker retirement fences immediately: token invalidated, connection
    // dropped, held D34 state released through normal lock routing, lock state
    // and client connections unchanged and no replacement connection accepted.
    let active_before = st["active_connection_ids"].clone();
    let accepted_before = st["accepted_connections"].clone();
    sess.kill_worker(Signal::KILL);
    let st = wait_status(&sess, "worker epoch fence", |s| {
        s.get("phase").is_some_and(|v| v == "running")
            && s.get("worker_pid")
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|pid| pid != 0 && pid != pid1)
            && s.get("input_source_token_epoch")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|epoch| epoch > epoch1)
            && s.get("input_source_connected").is_some_and(|v| v == "0")
            && s.get("keys_down").is_some_and(|v| v == "0")
            && s.get("pointer_buttons").is_some_and(|v| v == "0")
            && s.get("modifiers_active").is_some_and(|v| v == "0")
            && status_u64(s, "input_source_epoch_fenced") >= 1
    });
    assert_eq!(st["input_source_token_epoch"], "2");
    assert_eq!(st["input_source_epoch"], "0");
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["locked"], "1");
    assert_eq!(st["active_connection_ids"], active_before);
    assert_eq!(st["accepted_connections"], accepted_before);
    let epoch2: u64 = st["input_source_token_epoch"].parse().expect("epoch 2");
    lock.wait_key_count(4, T)
        .expect("held keys released after fence");
    lock.wait_modifier_count(2, T)
        .expect("modifiers cleared after fence");
    lock.wait_pointer_button_count(2, T)
        .expect("button released after fence");
    let keys = lock.key_events();
    assert!(
        keys[2..].iter().all(|event| event.state == 0),
        "expected releases for both held keys: {:?}",
        &keys[2..]
    );
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "lock pixels preserved");
    lock.pump(Duration::from_millis(50))
        .expect("lock pump after fence");
    let lock_keys_after_fence = lock.key_events().len();

    // The retired worker's connection is closed; late/completed buffered
    // events cannot reach the lock client (or any focused client).
    old.raw_allowing_closure(format!("{KEY_B} pressed\n").as_bytes());
    old.send_allowing_closure(&format!("key {KEY_B} released"));
    lock.pump(Duration::from_millis(80))
        .expect("lock pump late old events");
    assert_eq!(
        lock.key_events().len(),
        lock_keys_after_fence,
        "late/buffered events from retired worker were delivered"
    );

    // Old token reconnect is rejected; no connection appears or replaces.
    let rejected_before = status_u64(&st, "input_source_token_rejected");
    let mut old_reconnect = FakeBroker::connect(&sess);
    old_reconnect.hello_epoch_allowing_closure("keyboard,pointer", "stale", epoch1, &token1);
    let st = wait_status(&sess, "old token reconnect rejected", |s| {
        status_u64(s, "input_source_token_rejected") > rejected_before
    });
    assert_eq!(st["input_source_connected"], "0");
    assert_eq!(st["input_source_name"], "-");
    assert_eq!(st["lock_phase"], "locked");

    // The replacement epoch has a fresh distinct token and works end to end.
    let pid2: u32 = st["worker_pid"].parse().expect("replacement pid");
    let (epoch2_args, token2) = sess
        .input_epoch_token_args(pid2)
        .expect("replacement worker input token");
    assert_eq!(epoch2_args, epoch2);
    assert_ne!(token2, token1);
    assert_eq!(token2.len(), 32);
    let mut replacement = FakeBroker::connect(&sess);
    replacement.hello_epoch("keyboard,pointer", "epoch-two", epoch2, &token2);
    let st = wait_status(&sess, "replacement token attached", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "1")
            && s.get("input_source_name").is_some_and(|v| v == "epoch-two")
            && s.get("input_source_token_epoch")
                .is_some_and(|v| v == &epoch2.to_string())
    });
    assert_eq!(st["input_source_accepted"], "2");
    assert_eq!(st["input_source_epoch"], epoch2.to_string());
    replacement.send(&format!("key {KEY_B} pressed"));
    lock.wait_key_count(lock_keys_after_fence + 1, T)
        .expect("replacement key press reaches lock");
    replacement.send(&format!("key {KEY_B} released"));
    lock.wait_key_count(lock_keys_after_fence + 2, T)
        .expect("replacement key release reaches lock");
    assert_eq!(
        lock.key_events().last().map(|k| (k.key, k.state)),
        Some((KEY_B, 0))
    );
    let st = sess.status();
    assert_eq!(st["keys_down"], "0");
    assert_eq!(st["modifiers_active"], "0");
    assert_eq!(st["pointer_buttons"], "0");
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["locked"], "1");
    sess.quit();
}

fn keymap_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        hex.push(DIGITS[(byte >> 4) as usize] as char);
        hex.push(DIGITS[(byte & 15) as usize] as char);
    }
    hex
}

fn send_keymap_chunk(broker: &mut FakeBroker, total: usize, offset: usize, chunk: &[u8]) {
    broker.send(&format!("keymap {total} {offset} {}", keymap_hex(chunk)));
}

fn send_keymap_chunks(broker: &mut FakeBroker, text: &[u8]) {
    let mut offset = 0;
    for chunk in text.chunks(900) {
        send_keymap_chunk(broker, text.len(), offset, chunk);
        offset += chunk.len();
    }
}

#[test]
fn keymap_descriptor_install_is_atomic_bounded_retained_and_recovered() {
    let de = Command::new("xkbcli")
        .args(["compile-keymap", "--no-pretty", "--layout", "de"])
        .output()
        .expect("run xkbcli compile-keymap");
    assert!(
        de.status.success(),
        "xkbcli compile-keymap failed: {}",
        String::from_utf8_lossy(&de.stderr)
    );
    let mut de_text = de.stdout;
    while de_text.last() == Some(&0) {
        de_text.pop();
    }
    assert!(de_text.len() > 1000, "compiled German keymap size");
    let mut expected = de_text.clone();
    expected.push(0);

    let mut sess = SessionProc::launch_with_input_source(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat_client(&sess);
    client.commit_frame(1, T).expect("commit frame");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard focus");
    let default_bytes = client.keymaps()[0].bytes.clone();
    let default_text = std::str::from_utf8(&default_bytes[..default_bytes.len() - 1])
        .expect("default keymap utf8");
    for needed in [
        "[ Delete ]",
        "[ Home ]",
        "[ End ]",
        "[ Prior ]",
        "[ Next ]",
        "[ F5 ]",
        "[ Print ]",
        "[ Super_L ]",
        "[ KP_7 ]",
    ] {
        assert!(
            default_text.contains(needed),
            "default keymap missing {needed}"
        );
    }
    assert_eq!(status_u64(&sess.status(), "keymap_generation"), 1);
    let state = sess.ctl("omarchy-state");
    assert!(
        state.contains("keymap_layout=us\n"),
        "default layout: {state}"
    );
    assert!(
        state.contains("keymap_variant=\n"),
        "default variant: {state}"
    );

    // Keymap chunks require the announced keyboard capability; a pointer-only
    // source is rejected fail-closed without touching the retained keymap.
    let mut pointer_only = FakeBroker::connect(&sess);
    pointer_only.hello("pointer", "pointer-only");
    wait_source_connected(&sess);
    pointer_only.send("keymap 1 0 00");
    let st = wait_status(&sess, "pointer-only keymap rejected", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "0")
            && s.get("input_source_rejected").is_some_and(|v| v == "1")
    });
    assert_eq!(st["keymap_generation"], "1");
    assert_eq!(st["keymap_rejected"], "0");
    assert_eq!(st["keymap_installs"], "0");

    let mut broker = FakeBroker::connect(&sess);
    broker.hello("keyboard", "keymap-broker");
    wait_source_connected(&sess);

    // Bounded staged replacement: only a complete valid descriptor commits.
    send_keymap_chunks(&mut broker, &de_text);
    let st = wait_status(&sess, "valid keymap installed", |s| {
        s.get("keymap_generation").is_some_and(|v| v == "2")
            && s.get("keymap_installs").is_some_and(|v| v == "1")
            && s.get("keymap_rejected").is_some_and(|v| v == "0")
    });
    assert_eq!(st["keymap_last_error"], "-");
    let state = sess.ctl("omarchy-state");
    assert!(state.contains("keymap_layout=de\n"), "de layout: {state}");
    client.wait_keymap_count(2, T).expect("replacement keymap");
    assert_eq!(client.keymaps()[1].bytes, expected);
    assert_eq!(client.keymaps()[1].size as usize, expected.len());

    // A new keyboard reuses the retained sealed descriptor.
    let mut second = connect_seat_client(&sess);
    second.commit_frame(1, T).expect("second commit");
    assert_eq!(second.keymaps()[0].bytes, expected);

    // High evdev keycodes are delivered unchanged through the seat path.
    broker.send("modifiers 0 0 0 0");
    broker.send("key 111 pressed");
    broker.send("key 111 released");
    broker.send("key 248 pressed");
    broker.send("key 248 released");
    second.wait_key_count(4, T).expect("high keycode delivery");
    assert_eq!(second.key_events()[0].key, 111);
    assert_eq!(second.key_events()[2].key, 248);

    // Invalid text, oversized declarations and malformed hex reject while
    // retaining the last-known-good descriptor.
    send_keymap_chunks(&mut broker, b"not an xkb keymap\n");
    wait_status(&sess, "invalid keymap rejected", |s| {
        s.get("keymap_generation").is_some_and(|v| v == "2")
            && s.get("keymap_rejected").is_some_and(|v| v == "1")
            && s.get("keymap_last_error")
                .is_some_and(|v| v == "keymap_structure")
    });
    broker.send(&format!("keymap {} 0 00", 256 * 1024 + 1));
    wait_status(&sess, "oversized keymap total rejected", |s| {
        s.get("keymap_rejected").is_some_and(|v| v == "2")
            && s.get("keymap_last_error")
                .is_some_and(|v| v == "keymap_chunk")
    });
    client
        .pump(Duration::from_millis(50))
        .expect("pump rejects");
    assert_eq!(client.keymaps().len(), 2);
    let mut third = connect_seat_client(&sess);
    third.commit_frame(1, T).expect("third commit");
    assert_eq!(third.keymaps()[0].bytes, expected);

    // Worker replacement retains the authority keymap descriptor.
    let epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
        },
        T,
        "worker recovery with keymap",
    );
    let st = sess.status();
    assert_eq!(st["keymap_generation"], "2");
    assert_eq!(st["keymap_rejected"], "2");
    let mut recovered = connect_seat_client(&sess);
    recovered.commit_frame(1, T).expect("recovered commit");
    assert_eq!(recovered.keymaps()[0].bytes, expected);
    assert_eq!(recovered.keymaps().len(), 1);
    assert_eq!(client.keymaps().len(), 2);
    sess.quit();
}

#[test]
fn keymap_chunks_are_fenced_across_worker_epochs() {
    const TINY: &str = "xkb_keymap { xkb_keycodes \"t\" { <A> = 38; }; xkb_types \"t\" { type \"ONE_LEVEL\" { modifiers = None; map[None] = Level1; }; }; xkb_symbols \"t\" { key <A> { [ a ] }; modifier_map Shift { <A> }; }; };";
    const TINY_MOD4: &str = "xkb_keymap { xkb_keycodes \"t\" { <A> = 38; }; xkb_types \"t\" { type \"ONE_LEVEL\" { modifiers = None; map[None] = Level1; }; }; xkb_symbols \"t\" { key <A> { [ a ] }; modifier_map Shift { <A> }; modifier_map Mod4 { <A> }; }; };";
    let mut sess = SessionProc::launch_with_input_source_epoch_fence(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat_client(&sess);
    client.commit_frame(1, T).expect("commit frame");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard focus");
    assert_eq!(status_u64(&sess.status(), "keymap_generation"), 1);
    let pid1 = sess.worker_pid();
    let (epoch1, token1) = sess
        .input_epoch_token_args(pid1)
        .expect("epoch 1 input token");
    let mut old = FakeBroker::connect(&sess);
    old.hello_epoch("keyboard", "epoch-one", epoch1, &token1);
    wait_source_connected(&sess);
    send_keymap_chunks(&mut old, TINY.as_bytes());
    wait_status(&sess, "epoch keymap install", |s| {
        s.get("keymap_generation").is_some_and(|v| v == "2")
            && s.get("keymap_installs").is_some_and(|v| v == "1")
            && s.get("keymap_rejected").is_some_and(|v| v == "0")
    });
    let state = sess.ctl("omarchy-state");
    assert!(
        state.contains("keymap_layout=-\n"),
        "unknown layout: {state}"
    );
    assert!(
        state.contains("keymap_variant=-\n"),
        "unknown variant: {state}"
    );
    sess.kill_worker(Signal::KILL);
    let st = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch1)
                && s.get("input_source_connected").is_some_and(|v| v == "0")
        },
        T,
        "worker fence clears keymap source",
    );
    assert_eq!(st["keymap_generation"], "2");
    assert_eq!(st["keymap_installs"], "1");
    old.send_allowing_closure(&format!(
        "keymap {} 0 {}",
        TINY.len(),
        keymap_hex(TINY.as_bytes())
    ));
    client
        .pump(Duration::from_millis(50))
        .expect("pump fenced keymap");
    let st = sess.status();
    assert_eq!(st["keymap_generation"], "2");
    assert_eq!(st["keymap_installs"], "1");
    let mut stale = FakeBroker::connect(&sess);
    stale.hello_epoch_allowing_closure("keyboard", "stale-keymap", epoch1, &token1);
    let st = wait_status(&sess, "stale keymap token rejected", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "0")
            && status_u64(s, "input_source_token_rejected") >= 1
    });
    assert_eq!(st["keymap_generation"], "2");
    let pid2: u32 = st["worker_pid"].parse().expect("replacement pid");
    let (epoch2, token2) = sess
        .input_epoch_token_args(pid2)
        .expect("replacement input token");
    let mut replacement = FakeBroker::connect(&sess);
    replacement.hello_epoch("keyboard", "epoch-two", epoch2, &token2);
    wait_source_connected(&sess);
    send_keymap_chunks(&mut replacement, TINY_MOD4.as_bytes());
    let st = wait_status(&sess, "replacement keymap install", |s| {
        s.get("keymap_generation").is_some_and(|v| v == "3")
            && s.get("keymap_installs").is_some_and(|v| v == "2")
    });
    assert_eq!(st["keymap_rejected"], "0");
    sess.quit();
}

#[test]
fn interrupted_keymap_transfer_is_discarded_and_replacement_installs_exactly() {
    const KEYMAP_A: &str = "xkb_keymap { xkb_keycodes \"t\" { <A> = 38; }; xkb_types \"t\" { type \"ONE_LEVEL\" { modifiers = None; map[None] = Level1; }; }; xkb_symbols \"t\" { key <A> { [ a ] }; modifier_map Shift { <A> }; }; };";
    const KEYMAP_B: &str = "xkb_keymap { xkb_keycodes \"t\" { <A> = 38; }; xkb_types \"t\" { type \"ONE_LEVEL\" { modifiers = None; map[None] = Level1; }; }; xkb_symbols \"t\" { key <A> { [ b ] }; modifier_map Shift { <A> }; }; };";
    assert_eq!(KEYMAP_A.len(), KEYMAP_B.len());
    let a = KEYMAP_A.as_bytes();
    let b = KEYMAP_B.as_bytes();
    let total = a.len();
    let part = total / 3;
    let (a1, rest) = a.split_at(part);
    let (a2, a3) = rest.split_at(part);
    let (b1, rest) = b.split_at(part);
    let (b2, b3) = rest.split_at(part);
    let mut expected_a = a.to_vec();
    expected_a.push(0);
    let mut expected_b = b.to_vec();
    expected_b.push(0);

    let mut sess = SessionProc::launch_with_input_source_epoch_fence(1000, 3000);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat_client(&sess);
    client.commit_frame(1, T).expect("commit frame");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard focus");
    client.wait_keymap_count(1, T).expect("default keymap");
    let default_bytes = client.keymaps()[0].bytes.clone();
    assert_eq!(status_u64(&sess.status(), "keymap_generation"), 1);

    let pid1 = sess.worker_pid();
    let (epoch1, token1) = sess
        .input_epoch_token_args(pid1)
        .expect("epoch 1 input token");
    let mut old = FakeBroker::connect(&sess);
    old.hello_epoch("keyboard", "old-transfer", epoch1, &token1);
    wait_source_connected(&sess);
    let mut events = status_u64(&sess.status(), "input_source_events");

    // Start a transfer of KEYMAP_A and stage only the first two chunks.
    send_keymap_chunk(&mut old, total, 0, a1);
    send_keymap_chunk(&mut old, total, part, a2);
    events += 2;
    wait_status(&sess, "partial transfer staged", |s| {
        status_u64(s, "input_source_events") >= events
    });
    let st = sess.status();
    assert_eq!(st["keymap_generation"], "1");
    assert_eq!(st["keymap_installs"], "0");
    assert_eq!(st["keymap_rejected"], "0");
    assert_eq!(client.keymaps().len(), 1);

    // Kill the worker mid-transfer: the incomplete staged bytes are discarded,
    // the last-known-good descriptor is retained and the rejection is bounded.
    sess.kill_worker(Signal::KILL);
    let st = wait_status(&sess, "worker fence discards partial keymap", |s| {
        s.get("phase").is_some_and(|v| v == "running")
            && s.get("epoch")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|v| v > epoch1)
            && s.get("input_source_connected").is_some_and(|v| v == "0")
            && s.get("keymap_rejected").is_some_and(|v| v == "1")
    });
    assert_eq!(st["keymap_generation"], "1");
    assert_eq!(st["keymap_installs"], "0");
    assert_eq!(st["keymap_last_error"], "keymap_interrupted");
    let pid2: u32 = st["worker_pid"].parse().expect("replacement pid");
    let (epoch2, token2) = sess
        .input_epoch_token_args(pid2)
        .expect("replacement input token");

    // The retired connection cannot finish the old transfer.
    old.send_allowing_closure(&format!("keymap {total} {} {}", part * 2, keymap_hex(a3)));
    client
        .pump(Duration::from_millis(50))
        .expect("pump fenced keymap");
    assert_eq!(client.keymaps().len(), 1);
    assert_eq!(sess.status()["keymap_generation"], "1");

    let mut replacement = FakeBroker::connect(&sess);
    replacement.hello_epoch("keyboard", "replacement-transfer", epoch2, &token2);
    wait_source_connected(&sess);
    events = status_u64(&sess.status(), "input_source_events");

    // A continuation for the same total with no active transfer is rejected;
    // the replacement's transfer can never splice the old partial bytes.
    send_keymap_chunk(&mut replacement, total, part * 2, a3);
    events += 1;
    let st = wait_status(&sess, "stale continuation rejected", |s| {
        status_u64(s, "input_source_events") >= events
    });
    assert_eq!(st["keymap_rejected"], "2");
    assert_eq!(st["keymap_last_error"], "keymap_interrupted");
    assert_eq!(st["keymap_generation"], "1");
    assert_eq!(st["keymap_installs"], "0");
    assert_eq!(client.keymaps().len(), 1);

    // Stage KEYMAP_B (same total as A) partially: last-known-good retained.
    send_keymap_chunk(&mut replacement, total, 0, b1);
    send_keymap_chunk(&mut replacement, total, part, b2);
    events += 2;
    let st = wait_status(&sess, "replacement partial staged", |s| {
        status_u64(s, "input_source_events") >= events
    });
    assert_eq!(st["keymap_generation"], "1");
    assert_eq!(st["keymap_installs"], "0");
    assert_eq!(st["keymap_rejected"], "2");
    assert_eq!(client.keymaps().len(), 1);
    assert_eq!(client.keymaps()[0].bytes, default_bytes);

    // Completing B installs exactly B, never mixed with A's staged prefix.
    send_keymap_chunk(&mut replacement, total, part * 2, b3);
    events += 1;
    let st = wait_status(&sess, "replacement keymap installed", |s| {
        status_u64(s, "input_source_events") >= events
            && s.get("keymap_generation").is_some_and(|v| v == "2")
    });
    assert_eq!(st["keymap_installs"], "1");
    assert_eq!(st["keymap_rejected"], "2");
    assert_eq!(st["keymap_last_error"], "-");
    client.wait_keymap_count(2, T).expect("replacement keymap");
    assert_eq!(client.keymaps()[1].bytes, expected_b);
    assert_eq!(client.keymaps()[1].size as usize, expected_b.len());

    // Post-completion chunk cannot append to the completed transfer.
    send_keymap_chunk(&mut replacement, total, part, b2);
    events += 1;
    let st = wait_status(&sess, "post-completion chunk rejected", |s| {
        status_u64(s, "input_source_events") >= events
    });
    assert_eq!(st["keymap_rejected"], "3");
    assert_eq!(st["keymap_last_error"], "keymap_interrupted");
    assert_eq!(st["keymap_generation"], "2");
    assert_eq!(st["keymap_installs"], "1");
    assert_eq!(client.keymaps().len(), 2);

    // Explicit offset semantics: wrong and duplicated offsets reject and
    // abandon; offset 0 starts a fresh transfer discarding the partial.
    send_keymap_chunk(&mut replacement, total, 0, a1);
    events += 1;
    wait_status(&sess, "offset start staged", |s| {
        status_u64(s, "input_source_events") >= events
    });
    send_keymap_chunk(&mut replacement, total, part + 1, a2);
    events += 1;
    let st = wait_status(&sess, "wrong offset rejected", |s| {
        status_u64(s, "input_source_events") >= events
    });
    assert_eq!(st["keymap_rejected"], "4");
    assert_eq!(st["keymap_last_error"], "keymap_offset");
    assert_eq!(st["keymap_generation"], "2");
    send_keymap_chunk(&mut replacement, total, part, a2);
    events += 1;
    let st = wait_status(&sess, "continuation after abandon rejected", |s| {
        status_u64(s, "input_source_events") >= events
    });
    assert_eq!(st["keymap_rejected"], "5");
    assert_eq!(st["keymap_last_error"], "keymap_interrupted");
    send_keymap_chunk(&mut replacement, total, 0, a1);
    send_keymap_chunk(&mut replacement, total, part, a2);
    send_keymap_chunk(&mut replacement, total, part, a2);
    events += 3;
    let st = wait_status(&sess, "duplicate offset rejected", |s| {
        status_u64(s, "input_source_events") >= events
    });
    assert_eq!(st["keymap_rejected"], "6");
    assert_eq!(st["keymap_last_error"], "keymap_offset");
    assert_eq!(st["keymap_generation"], "2");
    send_keymap_chunk(&mut replacement, total, part * 2, a3);
    events += 1;
    let st = wait_status(&sess, "post-duplicate continuation rejected", |s| {
        status_u64(s, "input_source_events") >= events
    });
    assert_eq!(st["keymap_rejected"], "7");
    assert_eq!(st["keymap_last_error"], "keymap_interrupted");

    // Offset 0 after a staged partial resets and installs A exactly.
    send_keymap_chunk(&mut replacement, total, 0, a1);
    send_keymap_chunk(&mut replacement, total, 0, a);
    events += 2;
    let st = wait_status(&sess, "offset zero reset installs A", |s| {
        status_u64(s, "input_source_events") >= events
            && s.get("keymap_generation").is_some_and(|v| v == "3")
    });
    assert_eq!(st["keymap_installs"], "2");
    assert_eq!(st["keymap_rejected"], "7");
    assert_eq!(st["keymap_last_error"], "-");
    client.wait_keymap_count(3, T).expect("reset keymap");
    assert_eq!(client.keymaps()[2].bytes, expected_a);

    // A chunk after completion still cannot append to the active keymap.
    send_keymap_chunk(&mut replacement, total, 1, &a[1..]);
    events += 1;
    let st = wait_status(&sess, "final post-completion rejected", |s| {
        status_u64(s, "input_source_events") >= events
    });
    assert_eq!(st["keymap_rejected"], "8");
    assert_eq!(st["keymap_last_error"], "keymap_interrupted");
    assert_eq!(st["keymap_generation"], "3");
    assert_eq!(st["keymap_installs"], "2");
    assert_eq!(client.keymaps().len(), 3);
    sess.quit();
}
