//! Default-suite tests for bounded real
//! `zwp_keyboard_shortcuts_inhibit_manager_v1` (v1) authority support: global
//! registration, real configured-shortcut suppression, focus loss/gain
//! transition and `active` re-emission, no `inactive` on focus loss, inhibitor
//! and manager destroy, surface destroy cleanup, duplicate protocol error
//! `already_inhibited`, and second-client isolation.

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::{parse_wm_layout, SessionProc, WmFixtureClient, WmLayoutEntry};

const T: Duration = Duration::from_secs(10);
const KEY_H: u32 = 35;
const KEY_L: u32 = 38;
const MOD_ALT: u32 = 8;

const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];

fn start_wm() -> SessionProc {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn install_bindings(sess: &SessionProc) {
    let stream =
        UnixStream::connect(sess.runtime_dir.join("adapter.sock")).expect("adapter socket");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .expect("write timeout");
    let mut writer = stream.try_clone().expect("clone adapter socket");
    let mut reader = BufReader::new(stream);
    writer.write_all(b"hello 5\n").expect("hello");
    writer.flush().expect("flush hello");
    let mut line = String::new();
    reader.read_line(&mut line).expect("hello response");
    assert_eq!(line, "ok hello\n");
    let records = ["rec 8 35 native focus_prev", "rec 8 38 native focus_next"];
    let mut text = format!("install 1 {}\n", records.len());
    for record in records {
        text.push_str(record);
        text.push('\n');
    }
    text.push_str("end 1\n");
    writer.write_all(text.as_bytes()).expect("install");
    writer.flush().expect("flush install");
    line.clear();
    reader.read_line(&mut line).expect("install response");
    assert!(
        line.starts_with("ok install token=1 gen=1 records=2 native=2"),
        "unexpected install response: {line:?}"
    );
    sess.wait_status(
        |s| s.get("bindings_mode").map(String::as_str) == Some("configured"),
        T,
        "configured bindings active",
    );
}

fn synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = ctl_ok(sess, &format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(
        response.contains("applied") || response.contains("no-focus"),
        "modifiers {depressed} unexpected: {response}"
    );
    std::thread::sleep(Duration::from_millis(2));
}

/// Inject a configured binding chord and assert the authority consumes it.
fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) {
    synth_modifiers(sess, depressed);
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("consumed"),
        "bound key {keycode} was not consumed: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("consumed"),
        "bound key {keycode} release was not consumed: {release}"
    );
    synth_modifiers(sess, 0);
}

/// Inject a chord that must reach the focused client instead of firing a
/// configured binding.
fn pass_through(sess: &SessionProc, depressed: u32, keycode: u32) {
    synth_modifiers(sess, depressed);
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("applied"),
        "inhibited key {keycode} was not delivered: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("applied"),
        "inhibited key {keycode} release was not delivered: {release}"
    );
    synth_modifiers(sess, 0);
}

fn wait_layout<F: FnMut(&[WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> Vec<WmLayoutEntry> {
    let deadline = std::time::Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if pred(&layout) {
            return layout;
        }
        if std::time::Instant::now() >= deadline {
            panic!("timeout waiting for wm layout: {what}; status={status:?}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn u64_status(status: &BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("status key {key} missing or not u64: {status:?}"))
}

fn wait_shortcuts_status(sess: &SessionProc, inhibitors: &str, active: &str, what: &str) {
    sess.wait_status(
        |s| {
            s.get("shortcuts_inhibitors").map(String::as_str) == Some(inhibitors)
                && s.get("shortcuts_inhibitors_active").map(String::as_str) == Some(active)
        },
        T,
        what,
    );
}

fn map_window(sess: &SessionProc, color: [u8; 4]) -> WmFixtureClient {
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client
        .commit_solid(color, 160, 120, T)
        .expect("commit window");
    client
}

#[test]
fn shortcuts_inhibit_advertises_suppresses_and_restores_after_destroy() {
    let mut sess = start_wm();
    install_bindings(&sess);
    let mut a = map_window(&sess, COL_A);
    assert_eq!(
        a.advertised_global_version("zwp_keyboard_shortcuts_inhibit_manager_v1"),
        Some(1)
    );
    let manager = a.bind_shortcuts_inhibit_manager().expect("bind manager");
    wait_layout(&sess, |l| l.len() == 1 && l[0].focused, "a mapped focused");
    a.wait_keyboard_enter_count(1, T).expect("a keyboard enter");
    let key_a = sess.status()["wm_focus"].clone();
    assert_ne!(key_a, "-");
    wait_shortcuts_status(&sess, "0", "0", "no inhibitors initially");

    // Before inhibiting, the configured Alt+H binding is consumed by the
    // authority and the focused client receives no key events.
    let commands_before = u64_status(&sess.status(), "wm_commands");
    shortcut(&sess, MOD_ALT, KEY_H);
    wait_shortcuts_status(&sess, "0", "0", "still no inhibitors");
    assert!(
        u64_status(&sess.status(), "wm_commands") > commands_before,
        "configured binding must fire before inhibition"
    );
    a.pump(Duration::from_millis(20)).expect("a pump");
    assert!(
        a.key_events().is_empty(),
        "consumed shortcut leaked to client: {:?}",
        a.key_events()
    );

    // Inhibit: the focused surface immediately receives `active`.
    a.inhibit_shortcuts(manager, 1).expect("inhibit shortcuts");
    a.wait_shortcuts_inhibitor_events(1, 1, T)
        .expect("active event");
    assert_eq!(a.shortcuts_inhibitor_events(1), vec![true]);
    wait_shortcuts_status(&sess, "1", "1", "inhibitor active");

    // The same chord now reaches the focused client as press+release and the
    // configured binding does not fire.
    let commands_before = u64_status(&sess.status(), "wm_commands");
    let keys_before = a.key_count();
    pass_through(&sess, MOD_ALT, KEY_H);
    a.wait_key_count(keys_before + 2, T)
        .expect("inhibited chord delivered to client");
    assert_eq!(
        (
            a.key_events()[keys_before].key,
            a.key_events()[keys_before].state
        ),
        (KEY_H, 1)
    );
    assert_eq!(
        (
            a.key_events()[keys_before + 1].key,
            a.key_events()[keys_before + 1].state
        ),
        (KEY_H, 0)
    );
    assert_eq!(
        u64_status(&sess.status(), "wm_commands"),
        commands_before,
        "binding must not fire while inhibited"
    );
    assert_eq!(sess.status()["wm_focus"], key_a);

    // Destroying the manager object is a no-op: existing inhibitors stay active.
    a.destroy_shortcuts_inhibit_manager(manager)
        .expect("destroy manager");
    wait_shortcuts_status(&sess, "1", "1", "inhibitor survives manager destroy");
    let keys_before = a.key_count();
    pass_through(&sess, MOD_ALT, KEY_L);
    a.wait_key_count(keys_before + 2, T)
        .expect("inhibited chord delivered after manager destroy");
    wait_shortcuts_status(&sess, "1", "1", "inhibitor still active");

    // Destroying the inhibitor restores normal shortcut consumption.
    a.destroy_shortcuts_inhibitor(1).expect("destroy inhibitor");
    wait_shortcuts_status(&sess, "0", "0", "inhibitor destroyed");
    let commands_before = u64_status(&sess.status(), "wm_commands");
    let keys_before = a.key_count();
    shortcut(&sess, MOD_ALT, KEY_H);
    assert!(
        u64_status(&sess.status(), "wm_commands") > commands_before,
        "binding must fire after inhibitor destroy"
    );
    a.pump(Duration::from_millis(20)).expect("a pump");
    assert_eq!(
        a.key_count(),
        keys_before,
        "restored shortcut must not reach client"
    );
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn shortcuts_inhibit_focus_changes_second_client_and_surface_destroy_cleanup() {
    let mut sess = start_wm();
    install_bindings(&sess);
    let mut a = map_window(&sess, COL_A);
    let mut b = map_window(&sess, COL_B);
    let layout = wait_layout(&sess, |l| l.len() == 2, "two windows mapped");
    assert_eq!(layout.len(), 2);
    b.wait_keyboard_enter_count(1, T).expect("b keyboard enter");
    let key_b = sess.status()["wm_focus"].clone();
    let key_a = layout
        .iter()
        .find(|entry| entry.key() != key_b)
        .map(|entry| entry.key())
        .expect("second window key");

    let manager = b.bind_shortcuts_inhibit_manager().expect("bind manager");
    b.inhibit_shortcuts(manager, 1).expect("inhibit shortcuts");
    b.wait_shortcuts_inhibitor_events(1, 1, T)
        .expect("b active event");
    assert_eq!(b.shortcuts_inhibitor_events(1), vec![true]);
    wait_shortcuts_status(&sess, "1", "1", "b inhibitor active");

    // Map a third client: it takes keyboard focus from B. B's inhibitor
    // deactivates silently (the protocol emits no `inactive` on focus loss).
    let mut c = map_window(&sess, COL_C);
    let layout = wait_layout(&sess, |l| l.len() == 3, "three windows mapped");
    let focused_index = layout
        .iter()
        .position(|entry| entry.focused)
        .expect("focused window in layout");
    let key_c = layout[focused_index].key();
    assert_eq!(sess.status()["wm_focus"], key_c);
    assert_ne!(key_c, key_b);
    assert_ne!(key_c, key_a);
    c.wait_keyboard_enter_count(1, T).expect("c keyboard enter");
    wait_shortcuts_status(&sess, "1", "0", "b inhibitor inactive while c focused");
    b.pump(Duration::from_millis(20)).expect("b pump");
    assert_eq!(
        b.shortcuts_inhibitor_events(1),
        vec![true],
        "no inactive event on focus loss"
    );

    // With C focused, the chord is consumed by the authority and the binding
    // fires; C receives no keys. B's inhibitor does not leak across clients.
    let previous_index = (focused_index + layout.len() - 1) % layout.len();
    let previous_key = layout[previous_index].key();
    let commands_before = u64_status(&sess.status(), "wm_commands");
    shortcut(&sess, MOD_ALT, KEY_H);
    assert!(
        u64_status(&sess.status(), "wm_commands") > commands_before,
        "configured binding must fire on uninhibited focus"
    );
    c.pump(Duration::from_millis(20)).expect("c pump");
    assert!(
        c.key_events().is_empty(),
        "consumed shortcut leaked to c: {:?}",
        c.key_events()
    );
    assert_eq!(
        sess.status()["wm_focus"],
        previous_key,
        "focus_prev must move focus"
    );
    assert_eq!(previous_key, key_b, "dwindle order: c -> previous is b");
    assert_eq!(sess.status()["wm_focus"], key_b);

    // Focus returned to B: `active` is re-emitted and suppression resumes.
    b.wait_shortcuts_inhibitor_events(1, 2, T)
        .expect("b second active event");
    assert_eq!(b.shortcuts_inhibitor_events(1), vec![true, true]);
    wait_shortcuts_status(&sess, "1", "1", "b inhibitor active again");
    let commands_before = u64_status(&sess.status(), "wm_commands");
    let keys_before = b.key_count();
    pass_through(&sess, MOD_ALT, KEY_H);
    b.wait_key_count(keys_before + 2, T)
        .expect("suppression resumed on b");
    assert_eq!(
        (
            b.key_events()[keys_before].key,
            b.key_events()[keys_before].state
        ),
        (KEY_H, 1)
    );
    assert_eq!(
        u64_status(&sess.status(), "wm_commands"),
        commands_before,
        "binding must not fire after focus returns to inhibited b"
    );
    assert_eq!(sess.status()["wm_focus"], key_b);

    // Surface destruction removes the inhibitor with no event and no error.
    let events_before = b.shortcuts_inhibitor_events(1);
    b.destroy_surface().expect("destroy b surface");
    wait_shortcuts_status(&sess, "0", "0", "surface destroy cleaned inhibitor");
    b.pump(Duration::from_millis(20)).expect("b pump");
    assert_eq!(
        b.shortcuts_inhibitor_events(1),
        events_before,
        "no event on surface destruction"
    );
    assert!(b.protocol_error_detail().is_none(), "no protocol error");
    wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().filter(|e| e.focused).count() == 1,
        "remaining windows focused",
    );
    let commands_before = u64_status(&sess.status(), "wm_commands");
    shortcut(&sess, MOD_ALT, KEY_L);
    assert!(
        u64_status(&sess.status(), "wm_commands") > commands_before,
        "binding restored after surface destroy"
    );
    a.drain_now().expect("a drain");
    c.drain_now().expect("c drain");
    sess.quit();
}

#[test]
fn shortcuts_inhibit_duplicate_surface_reports_already_inhibited() {
    let mut sess = start_wm();
    install_bindings(&sess);
    let mut a = map_window(&sess, COL_A);
    wait_layout(&sess, |l| l.len() == 1 && l[0].focused, "a mapped focused");
    a.wait_keyboard_enter_count(1, T).expect("a keyboard enter");
    let manager = a.bind_shortcuts_inhibit_manager().expect("bind manager");
    a.inhibit_shortcuts(manager, 1).expect("first inhibitor");
    a.wait_shortcuts_inhibitor_events(1, 1, T)
        .expect("active event");
    wait_shortcuts_status(&sess, "1", "1", "first inhibitor active");

    // A second inhibitor for the same surface raises the protocol-defined
    // `already_inhibited` error (manager error code 0) and disconnects the
    // client; the duplicate never becomes a second registered inhibitor.
    a.inhibit_shortcuts(manager, 2)
        .expect("send duplicate inhibitor");
    assert!(
        a.wait_protocol_error(T),
        "duplicate inhibitor must raise a protocol error"
    );
    let (code, message) = a
        .protocol_error_detail()
        .expect("protocol error detail present");
    assert_eq!(code, 0, "already_inhibited error code");
    assert!(
        message.contains("already inhibited"),
        "unexpected already_inhibited message: {message:?}"
    );
    wait_shortcuts_status(&sess, "0", "0", "disconnected client inhibitor cleaned");
    assert_ne!(sess.status()["shortcuts_inhibitors"], "2");

    // The authority stays healthy for another client: shortcuts behave normally.
    let mut b = map_window(&sess, COL_B);
    wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].focused,
        "fresh client mapped",
    );
    b.wait_keyboard_enter_count(1, T).expect("b keyboard enter");
    let commands_before = u64_status(&sess.status(), "wm_commands");
    shortcut(&sess, MOD_ALT, KEY_H);
    assert!(
        u64_status(&sess.status(), "wm_commands") > commands_before,
        "shortcuts work normally for another client"
    );
    b.pump(Duration::from_millis(20)).expect("b pump");
    assert!(
        b.key_events().is_empty(),
        "consumed shortcut leaked to new client"
    );
    sess.quit();
}
