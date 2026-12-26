//! Neutral input-source IPC tests for the authority's optional private
//! `input.sock` channel. A fake broker connects directly over the socket and
//! sends bounded normalized key/modifier/pointer/button/axis events. These
//! tests run without a guest and exercise only the authority-side protocol,
//! capabilities, bounds, D34 held-state release, lock/lock-isolation routing
//! and worker-replacement independence (no device nodes or drivers are used).

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{
    expected_output, expected_solid_scene, FixtureClient, LockFixtureClient, SessionProc,
    SolidLayer,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_LEFTSHIFT: u32 = 42;
const BTN_LEFT: u32 = 272;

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

fn wait_source_connected(sess: &SessionProc) {
    wait_status(sess, "input source connected", |s| {
        s.get("input_source_connected").is_some_and(|v| v == "1")
    });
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
    assert_eq!(st["modifiers"], "0:0:0:0");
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
            && s.get("modifiers").is_some_and(|v| v == "1:0:0:0")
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
            && s.get("modifiers").is_some_and(|v| v == "0:0:0:0")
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
