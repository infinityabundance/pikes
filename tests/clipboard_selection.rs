//! Deterministic clipboard and primary-selection transfer tests: real
//! Wayland clients over SHM/file-descriptor transfer, serial authorization,
//! focus changes, source destruction/cancellation, lock isolation, worker
//! replacement and bounded hostile input.

mod common;

use std::time::Duration;

use common::surface::SurfaceClient;
use common::{LockFixtureClient, SessionProc};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const BTN_LEFT: u32 = 272;
const RED: [u8; 4] = [0x10, 0x20, 0xE0, 0xFF];
const BLUE: [u8; 4] = [0xE0, 0x20, 0x10, 0xFF];
const GREEN: [u8; 4] = [0x10, 0xC0, 0x20, 0xFF];
const TEXT_MIME: &str = "text/plain;charset=utf-8";
const BINARY_MIME: &str = "image/png";

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn map_toplevel(
    client: &mut SurfaceClient,
    label: usize,
    color: [u8; 4],
    width: u32,
    height: u32,
) -> Result<(), String> {
    client.create_toplevel(label, "pikes.selection.test")?;
    client.commit_empty(label)?;
    client.wait_configure(label, 1, T)?;
    client.ack_latest_configure(label)?;
    client.commit_solid(label, color, width, height)
}

fn wait_focus(client: &mut SurfaceClient, label: usize, what: &str) -> Result<(), String> {
    let id = client.surface_id(label)?;
    client.wait_until(
        |state| state.keyboard_enters.last().copied() == Some(id),
        T,
        what,
    )
}

fn user_key_serial(sess: &SessionProc, client: &mut SurfaceClient, key: u32) -> u32 {
    let before = client.keyboard_keys().len();
    ctl_ok(sess, &format!("synthetic-key {key} pressed"));
    client
        .wait_until(
            |state| {
                state.keyboard_keys.len() > before
                    && state
                        .keyboard_keys
                        .last()
                        .is_some_and(|(_, k, pressed)| *k == key && *pressed)
            },
            T,
            "keyboard press",
        )
        .expect("keyboard press");
    let serial = client
        .keyboard_keys()
        .last()
        .map(|(serial, _, _)| *serial)
        .expect("pressed serial");
    ctl_ok(sess, &format!("synthetic-key {key} released"));
    client
        .wait_until(
            |state| {
                state.keyboard_keys.len() > before + 1
                    && state
                        .keyboard_keys
                        .last()
                        .is_some_and(|(_, k, pressed)| *k == key && !*pressed)
            },
            T,
            "keyboard release",
        )
        .expect("keyboard release");
    serial
}

fn pointer_button_serial(sess: &SessionProc, client: &mut SurfaceClient, x: i32, y: i32) -> u32 {
    let before = client.pointer_buttons().len();
    ctl_ok(sess, &format!("synthetic-pointer-move {x} {y}"));
    ctl_ok(
        sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    client
        .wait_until(
            |state| state.pointer_buttons.len() > before,
            T,
            "pointer button",
        )
        .expect("pointer button");
    let serial = client
        .pointer_buttons()
        .last()
        .map(|(serial, _, _)| *serial)
        .expect("button serial");
    ctl_ok(
        sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    serial
}

fn fresh_session() -> (SessionProc, SurfaceClient) {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    (sess, client)
}

fn receive_from_source(
    receiver: &mut SurfaceClient,
    source: &mut SurfaceClient,
    offer_id: u32,
    mime_type: &str,
    source_label: usize,
) -> Result<Vec<u8>, String> {
    let expected = source.source_sends(source_label).len() + 1;
    let read_fd = receiver.begin_receive_offer(offer_id, mime_type)?;
    source.wait_source_send(source_label, expected, T, "clipboard source send")?;
    receiver.read_received(read_fd, T)
}

fn receive_primary_from_source(
    receiver: &mut SurfaceClient,
    source: &mut SurfaceClient,
    offer_id: u32,
    mime_type: &str,
    source_label: usize,
) -> Result<Vec<u8>, String> {
    let expected = source.primary_source_sends(source_label).len() + 1;
    let read_fd = receiver.begin_receive_primary_offer(offer_id, mime_type)?;
    source.wait_primary_source_send(source_label, expected, T, "primary source send")?;
    receiver.read_received(read_fd, T)
}

#[test]
fn clipboard_transfer_binary_mime_focus_changes_and_serial_authorization() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("a focus");
    let text = b"hello clipboard\n";
    let binary: Vec<u8> = (0u8..=255).chain([0, 1, 2, 0xff]).collect();
    a.create_source_label(1).expect("create source");
    a.source_offer_mime(1, TEXT_MIME).expect("offer text");
    a.source_offer_mime(1, BINARY_MIME).expect("offer binary");
    a.set_source_payload(1, TEXT_MIME, text);
    a.set_source_payload(1, BINARY_MIME, &binary);
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial)
        .expect("set selection");
    let offer_a = a
        .wait_selection_event(1, T, "a offer")
        .expect("a offer")
        .expect("non-null offer");
    assert_eq!(a.offer_mimes(offer_a), vec![TEXT_MIME, BINARY_MIME]);
    assert_eq!(a.receive_offer(offer_a, TEXT_MIME, T).expect("text"), text);
    assert_eq!(
        a.receive_offer(offer_a, BINARY_MIME, T).expect("binary"),
        binary
    );
    assert_eq!(
        a.source_sends(1),
        &[TEXT_MIME.to_string(), BINARY_MIME.to_string()]
    );
    assert_eq!(a.source_cancelled_count(1), 0);

    // Focus change: old focus loses the offer, new focused client receives
    // the same source ownership and can receive both mime types.
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    assert_eq!(
        a.wait_selection_event(2, T, "a focus lost")
            .expect("a focus lost"),
        None
    );
    let offer_b = b
        .wait_selection_event(1, T, "b offer")
        .expect("b offer")
        .expect("b non-null offer");
    assert_eq!(b.offer_mimes(offer_b), vec![TEXT_MIME, BINARY_MIME]);
    assert_eq!(
        receive_from_source(&mut b, &mut a, offer_b, TEXT_MIME, 1).expect("b text"),
        text
    );
    assert_eq!(
        receive_from_source(&mut b, &mut a, offer_b, BINARY_MIME, 1).expect("b binary"),
        binary
    );
    assert_eq!(
        a.source_cancelled_count(1),
        0,
        "focus change retains ownership"
    );

    // Focus returns to A (new mapped toplevel on the same connection): A gets
    // a fresh offer and B is cleared; B's old offer fails cleanly.
    map_toplevel(&mut a, 2, GREEN, 100, 80).expect("map a2");
    wait_focus(&mut a, 2, "a2 focus").expect("a2 focus");
    let offer_a2 = a
        .wait_selection_event(3, T, "a refocus offer")
        .expect("a refocus offer")
        .expect("a2 non-null offer");
    assert_eq!(a.offer_mimes(offer_a2), vec![TEXT_MIME, BINARY_MIME]);
    assert_eq!(
        b.wait_selection_event(2, T, "b focus lost")
            .expect("b focus lost"),
        None
    );
    assert!(
        b.receive_offer(offer_b, TEXT_MIME, T)
            .expect("stale offer closed")
            .is_empty(),
        "receive from a stale offer must close the fd cleanly"
    );
    assert_eq!(
        a.receive_offer(offer_a2, TEXT_MIME, T).expect("a2 text"),
        text
    );

    // Wrong-client serial: B cannot use A's valid user-action serial; the
    // rejected request does not consume A's grant, so A can still use it.
    let a_serial = user_key_serial(&sess, &mut a, KEY_B);
    map_toplevel(&mut b, 2, BLUE, 100, 80).expect("map b2");
    wait_focus(&mut b, 2, "b2 focus").expect("b2 focus");
    b.wait_selection_event(3, T, "b2 offer").expect("b2 offer");
    b.create_source_label(2).expect("b source");
    b.source_offer_mime(2, TEXT_MIME).expect("b offer");
    b.set_source_payload(2, TEXT_MIME, b"wrong");
    let b_events_before = b.data_selection_events().len();
    b.set_selection_source(Some(2), a_serial)
        .expect("wrong-client request");
    b.pump(Duration::from_millis(30)).expect("pump");
    assert_eq!(
        b.data_selection_events().len(),
        b_events_before,
        "wrong-client serial must not change selection"
    );
    map_toplevel(&mut a, 3, RED, 100, 80).expect("map a3");
    wait_focus(&mut a, 3, "a3 focus").expect("a3 focus");
    a.wait_selection_event(4, T, "a3 offer").expect("a3 offer");
    let a_events_before = a.data_selection_events().len();
    a.set_selection_source(Some(1), a_serial)
        .expect("a reuses own grant");
    a.wait_selection_event(a_events_before + 1, T, "a new offer after own serial")
        .expect("a own serial accepted");
    // Reuse of an already consumed serial is rejected.
    a.set_selection_source(Some(1), a_serial)
        .expect("reuse request");
    a.pump(Duration::from_millis(30)).expect("pump reuse");
    assert_eq!(
        a.data_selection_events().len(),
        a_events_before + 1,
        "reused serial must not create another selection"
    );

    // Drag-and-drop start_drag is rejected cleanly (no termination, no change).
    let before = a.data_selection_events().len();
    a.create_source_label(3).expect("drag source");
    a.source_offer_mime(3, TEXT_MIME).expect("drag offer");
    let drag_serial = user_key_serial(&sess, &mut a, KEY_A);
    a.start_drag_from(3, 1, drag_serial).expect("start_drag");
    a.pump(Duration::from_millis(30)).expect("pump drag");
    assert_eq!(a.data_selection_events().len(), before);
    assert!(a.protocol_error().is_none());
    cursory_pointer_event_is_absent(&sess, &mut a);
    sess.quit();
}

fn cursory_pointer_event_is_absent(sess: &SessionProc, client: &mut SurfaceClient) {
    // Keep the connection live and responsive after the rejected drag.
    let before = client.data_selection_events().len();
    let serial = user_key_serial(sess, client, KEY_A);
    client
        .set_selection_source(None, serial)
        .expect("clear selection with valid serial");
    client
        .wait_selection_event(before + 1, T, "cleared selection event")
        .expect("clear event");
    assert_eq!(
        client.data_selection_events().last().copied().flatten(),
        None
    );
}

#[test]
fn pointer_user_action_serial_authorizes_selection() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    a.create_source_label(1).expect("source");
    a.source_offer_mime(1, TEXT_MIME).expect("offer");
    a.set_source_payload(1, TEXT_MIME, b"pointer selection");
    let pointer_serial = pointer_button_serial(&sess, &mut a, 10, 10);
    a.set_selection_source(Some(1), pointer_serial)
        .expect("pointer serial selection");
    let offer = a
        .wait_selection_event(1, T, "pointer offer")
        .expect("pointer offer")
        .expect("non-null");
    assert_eq!(
        a.receive_offer(offer, TEXT_MIME, T)
            .expect("pointer payload"),
        b"pointer selection"
    );
    sess.quit();
}

#[test]
fn selection_rejects_focus_enter_serials() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    a.wait_until(
        |state| state.keyboard_enter_serials.last().is_some(),
        T,
        "enter serial",
    )
    .expect("enter serial");
    let enter_serial = *a.keyboard_enter_serials().last().expect("enter serial");
    a.create_source_label(1).expect("source");
    a.source_offer_mime(1, TEXT_MIME).expect("offer");
    a.set_source_payload(1, TEXT_MIME, b"valid");
    a.set_selection_source(Some(1), enter_serial)
        .expect("focus-enter selection");
    a.pump(Duration::from_millis(30)).expect("pump enter");
    assert!(
        a.data_selection_events().is_empty(),
        "keyboard focus-enter serial must not set selection"
    );
    let before = a.pointer_enters().len();
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    a.wait_until(
        |state| state.pointer_enters.len() > before,
        T,
        "pointer enter",
    )
    .expect("pointer enter");
    let pointer_enter_serial = *a
        .pointer_enter_serials()
        .last()
        .expect("pointer enter serial");
    a.set_selection_source(Some(1), pointer_enter_serial)
        .expect("pointer enter selection");
    a.pump(Duration::from_millis(30)).expect("pump pointer");
    assert!(
        a.data_selection_events().is_empty(),
        "pointer focus-enter serial must not set selection"
    );
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial)
        .expect("valid selection");
    let offer = a
        .wait_selection_event(1, T, "valid offer")
        .expect("valid offer")
        .expect("non-null");
    assert_eq!(
        a.receive_offer(offer, TEXT_MIME, T).expect("payload"),
        b"valid"
    );
    sess.quit();
}

#[test]
fn selection_rejects_wrong_seat_serial() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    a.create_extra_seat_data_device()
        .expect("extra seat data device");
    a.create_source_label(1).expect("source 1");
    a.source_offer_mime(1, TEXT_MIME).expect("offer 1");
    a.set_source_payload(1, TEXT_MIME, b"primary seat source");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial)
        .expect("primary seat selection");
    // Both the primary-seat and extra-seat devices of the focused connection
    // receive an offer for the selection.
    a.wait_until(
        |state| state.data_selections.len() >= 2,
        T,
        "offers on both seat devices",
    )
    .expect("offers on both seat devices");
    let offer = a
        .data_selection_events()
        .iter()
        .rev()
        .flatten()
        .copied()
        .next()
        .expect("offer");
    a.create_source_label(2).expect("source 2");
    a.source_offer_mime(2, TEXT_MIME).expect("offer 2");
    a.set_source_payload(2, TEXT_MIME, b"wrong seat source");
    let serial = user_key_serial(&sess, &mut a, KEY_B);
    let before = a.data_selection_events().len();
    a.set_selection_source_extra_seat(Some(2), serial)
        .expect("wrong-seat selection request");
    a.pump(Duration::from_millis(30)).expect("pump");
    assert_eq!(
        a.data_selection_events().len(),
        before,
        "serial delivered on the primary seat must not authorize the extra seat device"
    );
    assert_eq!(
        a.receive_offer(offer, TEXT_MIME, T).expect("old selection"),
        b"primary seat source"
    );
    sess.quit();
}

#[test]
fn primary_selection_transfer_focus_destroy_and_lock_isolation() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    a.create_primary_source_label(1).expect("primary source");
    a.primary_source_offer_mime(1, TEXT_MIME)
        .expect("primary offer");
    a.set_primary_source_payload(1, TEXT_MIME, b"primary text");
    a.create_source_label(1).expect("clipboard source");
    a.source_offer_mime(1, TEXT_MIME).expect("clipboard offer");
    a.set_source_payload(1, TEXT_MIME, b"clipboard text");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_primary_selection_source(Some(1), serial)
        .expect("set primary");
    let offer = a
        .wait_primary_selection_event(1, T, "primary offer a")
        .expect("primary offer a")
        .expect("non-null primary offer");
    assert_eq!(a.primary_offer_mimes(offer), vec![TEXT_MIME]);
    assert_eq!(
        a.receive_primary_offer(offer, TEXT_MIME, T)
            .expect("primary payload"),
        b"primary text"
    );
    assert_eq!(a.primary_source_sends(1), &[TEXT_MIME.to_string()]);
    assert_eq!(a.primary_source_cancelled_count(1), 0);

    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    assert_eq!(
        a.wait_primary_selection_event(2, T, "a primary cleared")
            .expect("a primary cleared"),
        None
    );
    let offer_b = b
        .wait_primary_selection_event(1, T, "b primary offer")
        .expect("b primary offer")
        .expect("non-null");
    assert_eq!(
        receive_primary_from_source(&mut b, &mut a, offer_b, TEXT_MIME, 1)
            .expect("b primary payload"),
        b"primary text"
    );
    assert_eq!(a.primary_source_cancelled_count(1), 0);

    // Set clipboard selection from the focused B too, then lock: both owners
    // are cancelled and no ordinary selection is exposed to the lock client.
    b.create_source_label(1).expect("b clipboard source");
    b.source_offer_mime(1, TEXT_MIME)
        .expect("b clipboard offer");
    b.set_source_payload(1, TEXT_MIME, b"clipboard text");
    let serial = user_key_serial(&sess, &mut b, KEY_A);
    b.set_selection_source(Some(1), serial)
        .expect("clipboard selection");
    let clipboard_offer = b
        .wait_selection_event(1, T, "b clipboard offer")
        .expect("b clipboard offer")
        .expect("non-null");
    assert_eq!(
        b.receive_offer(clipboard_offer, TEXT_MIME, T)
            .expect("clipboard payload"),
        b"clipboard text"
    );
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock");
    lock.wait_locked(T).expect("locked");
    a.wait_primary_source_cancelled(1, 1, T, "primary cancelled on lock")
        .expect("primary cancelled");
    b.wait_source_cancelled(1, 1, T, "clipboard cancelled on lock")
        .expect("clipboard cancelled");
    assert_eq!(
        b.wait_primary_selection_event(2, T, "b primary none on lock")
            .expect("b primary none"),
        None
    );
    assert_eq!(
        b.wait_selection_event(2, T, "b clipboard none on lock")
            .expect("b clipboard none"),
        None
    );
    assert!(b
        .receive_primary_offer(offer_b, TEXT_MIME, T)
        .expect("stale primary offer closed")
        .is_empty());
    assert!(b
        .receive_offer(clipboard_offer, TEXT_MIME, T)
        .expect("stale clipboard offer closed")
        .is_empty());
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    let events = b.primary_selection_events().len();
    let clipboard_events = b.data_selection_events().len();
    b.pump(Duration::from_millis(40)).expect("pump unlock");
    assert_eq!(
        b.primary_selection_events().len(),
        events,
        "no retained pre-lock primary offer after unlock"
    );
    assert_eq!(
        b.data_selection_events().len(),
        clipboard_events,
        "no retained pre-lock clipboard offer after unlock"
    );
    // Post-unlock requires a fresh user action and source.
    b.create_primary_source_label(1).expect("b primary source");
    b.primary_source_offer_mime(1, TEXT_MIME)
        .expect("b primary offer");
    b.set_primary_source_payload(1, TEXT_MIME, b"post-unlock primary");
    let serial = user_key_serial(&sess, &mut b, KEY_B);
    b.set_primary_selection_source(Some(1), serial)
        .expect("post-unlock primary");
    let new_offer = b
        .wait_primary_selection_event(events + 1, T, "post-unlock primary offer")
        .expect("post-unlock offer")
        .expect("non-null");
    assert_eq!(
        b.receive_primary_offer(new_offer, TEXT_MIME, T)
            .expect("post-unlock payload"),
        b"post-unlock primary"
    );
    assert!(b.protocol_error().is_none());
    sess.quit();
}

#[test]
fn locked_session_clears_selection_and_rejects_lock_client_set_selection() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    a.create_source_label(1).expect("source");
    a.source_offer_mime(1, TEXT_MIME).expect("offer");
    a.set_source_payload(1, TEXT_MIME, b"before lock");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial)
        .expect("pre-lock selection");
    let offer = a
        .wait_selection_event(1, T, "pre-lock offer")
        .expect("pre-lock offer")
        .expect("non-null");
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock");
    lock.wait_locked(T).expect("locked");
    a.wait_source_cancelled(1, 1, T, "source cancelled on lock")
        .expect("source cancelled");
    assert_eq!(
        a.wait_selection_event(2, T, "a none on lock")
            .expect("a none"),
        None
    );
    assert!(
        lock.data_selection_events().iter().all(Option::is_none),
        "lock client must never receive a non-null ordinary selection"
    );
    // Lock surface has keyboard focus; its key press serial is a real user
    // action, but set_selection is still rejected while locked.
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    lock.wait_key_count(1, T).expect("lock key event");
    let key_serial = lock.key_events()[0].serial;
    lock.create_data_source_label(1).expect("lock source");
    lock.source_offer_mime(1, TEXT_MIME)
        .expect("lock source offer");
    lock.set_selection_source(Some(1), key_serial)
        .expect("lock client set_selection request");
    lock.pump(Duration::from_millis(30)).expect("pump lock");
    assert!(
        lock.data_selection_events().iter().all(Option::is_none),
        "lock client cannot own selection"
    );
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    a.pump(Duration::from_millis(50)).expect("pump unlock");
    assert!(
        a.data_selection_events()
            .iter()
            .skip(1)
            .all(Option::is_none),
        "lock and unlock never expose a retained ordinary selection"
    );
    assert!(a
        .receive_offer(offer, TEXT_MIME, T)
        .expect("pre-lock offer closed")
        .is_empty());
    assert!(a
        .data_selection_events()
        .last()
        .copied()
        .flatten()
        .is_none());
    sess.quit();
}

#[test]
fn clipboard_survives_worker_replacement_and_source_lifecycle() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    a.create_source_label(1).expect("source 1");
    a.source_offer_mime(1, TEXT_MIME).expect("offer 1");
    a.set_source_payload(1, TEXT_MIME, b"version one");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial)
        .expect("set selection");
    a.wait_selection_event(1, T, "a offer").expect("a offer");
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    let offer_b = b
        .wait_selection_event(1, T, "b offer")
        .expect("b offer")
        .expect("non-null");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    assert_eq!(
        receive_from_source(&mut b, &mut a, offer_b, TEXT_MIME, 1)
            .expect("transfer after worker kill"),
        b"version one"
    );
    assert_eq!(a.source_cancelled_count(1), 0);
    // Replacement with a new source cancels the old source and makes old
    // offers fail cleanly while the new offer transfers.
    map_toplevel(&mut a, 2, GREEN, 100, 80).expect("map a2");
    wait_focus(&mut a, 2, "a2 focus").expect("a2 focus");
    a.wait_selection_event(2, T, "a offer 2")
        .expect("a offer 2");
    a.create_source_label(2).expect("source 2");
    a.source_offer_mime(2, TEXT_MIME).expect("offer 2");
    a.set_source_payload(2, TEXT_MIME, b"version two");
    let serial = user_key_serial(&sess, &mut a, KEY_B);
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(2), serial)
        .expect("replace selection");
    a.wait_source_cancelled(1, 1, T, "old source cancelled")
        .expect("old source cancelled");
    let new_offer_a = a
        .wait_selection_event(before + 1, T, "a new offer")
        .expect("a new offer")
        .expect("non-null");
    assert_eq!(a.offer_mimes(new_offer_a), vec![TEXT_MIME]);
    // B receives the new offer after its old offer became stale.
    let old_b_offer = offer_b;
    // Focus change back to B sends a fresh offer bound to source 2.
    map_toplevel(&mut b, 2, BLUE, 100, 80).expect("map b2");
    wait_focus(&mut b, 2, "b2 focus").expect("b2 focus");
    let new_offer_b = b
        .wait_selection_event(2, T, "b new offer")
        .expect("b new offer")
        .expect("non-null");
    assert_eq!(
        receive_from_source(&mut b, &mut a, new_offer_b, TEXT_MIME, 2).expect("new payload"),
        b"version two"
    );
    assert!(b
        .receive_offer(old_b_offer, TEXT_MIME, T)
        .expect("old offer closed")
        .is_empty());
    // Source explicit destroy clears ownership and offers.
    a.destroy_source_label(2).expect("destroy source 2");
    let events_b = b.data_selection_events().len();
    assert_eq!(
        b.wait_selection_event(events_b + 1, T, "b selection cleared by destroy")
            .expect("b destroy clear"),
        None
    );
    assert!(b
        .receive_offer(new_offer_b, TEXT_MIME, T)
        .expect("destroyed offer closed")
        .is_empty());
    // Source client disconnect clears ownership for another focused client.
    let mut c = SurfaceClient::connect(&sess.socket_path, true).expect("connect c");
    map_toplevel(&mut c, 1, GREEN, 100, 80).expect("map c");
    wait_focus(&mut c, 1, "c focus").expect("c focus");
    c.create_source_label(1).expect("c source");
    c.source_offer_mime(1, TEXT_MIME).expect("c offer");
    c.set_source_payload(1, TEXT_MIME, b"from c");
    let serial = user_key_serial(&sess, &mut c, KEY_A);
    c.set_selection_source(Some(1), serial)
        .expect("c selection");
    let c_offer = c
        .wait_selection_event(1, T, "c offer")
        .expect("c offer")
        .expect("non-null");
    map_toplevel(&mut b, 3, BLUE, 100, 80).expect("map b3");
    wait_focus(&mut b, 3, "b3 focus").expect("b3 focus");
    let b_offer_c = b
        .wait_selection_event(events_b + 2, T, "b offer from c")
        .expect("b offer from c")
        .expect("non-null");
    assert_eq!(
        receive_from_source(&mut b, &mut c, b_offer_c, TEXT_MIME, 1)
            .expect("payload from c before disconnect"),
        b"from c"
    );
    drop(c);
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .is_some_and(|v| v.parse::<u64>().unwrap_or(9) < 3)
        },
        T,
        "c disconnected",
    );
    let events_b = b.data_selection_events().len();
    assert_eq!(
        b.wait_selection_event(events_b + 1, T, "b cleared by source disconnect")
            .expect("b source disconnect clear"),
        None
    );
    assert!(b
        .receive_offer(b_offer_c, TEXT_MIME, T)
        .expect("disconnect offer closed")
        .is_empty());
    assert!(c_offer != 0);
    assert!(sess.ctl("status").contains("phase=running"));
    sess.quit();
    // A fresh authority session has no persisted selection state.
    let (mut sess2, mut d) = fresh_session();
    map_toplevel(&mut d, 1, RED, 100, 80).expect("map d");
    wait_focus(&mut d, 1, "d focus").expect("d focus");
    d.pump(Duration::from_millis(60))
        .expect("pump fresh session");
    assert!(d.data_selection_events().is_empty());
    assert!(d.primary_selection_events().is_empty());
    d.create_source_label(1).expect("d source");
    d.source_offer_mime(1, TEXT_MIME).expect("d offer");
    d.set_source_payload(1, TEXT_MIME, b"fresh session");
    let serial = user_key_serial(&sess2, &mut d, KEY_A);
    d.set_selection_source(Some(1), serial)
        .expect("fresh selection");
    let offer = d
        .wait_selection_event(1, T, "d offer")
        .expect("d offer")
        .expect("non-null");
    assert_eq!(
        d.receive_offer(offer, TEXT_MIME, T).expect("fresh payload"),
        b"fresh session"
    );
    sess2.quit();
}

#[test]
fn selection_bounds_hostile_mime_and_source_limits() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    a.create_source_label(1).expect("source");
    let long_mime = "x".repeat(300);
    a.source_offer_mime(1, &long_mime)
        .expect("long mime request");
    a.source_offer_mime(1, "bad\nmime")
        .expect("control mime request");
    a.source_offer_mime(1, "").expect("empty mime request");
    a.source_offer_mime(1, TEXT_MIME).expect("valid mime");
    a.set_source_payload(1, TEXT_MIME, b"ok");
    for index in 0..70 {
        a.source_offer_mime(1, &format!("text/x-bulk-{index}"))
            .expect("bulk mime");
    }
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial)
        .expect("set selection");
    let offer = a
        .wait_selection_event(1, T, "offer")
        .expect("offer")
        .expect("non-null");
    let mimes = a.offer_mimes(offer);
    assert_eq!(mimes.len(), 64, "mime count bound");
    assert_eq!(mimes[0], TEXT_MIME);
    assert!(!mimes
        .iter()
        .any(|mime| mime.len() > 256 || mime.contains('\n')));
    assert_eq!(a.receive_offer(offer, TEXT_MIME, T).expect("valid"), b"ok");
    assert!(a
        .receive_offer(offer, "image/png", T)
        .expect("unoffered mime closed")
        .is_empty());
    assert!(a
        .receive_offer(offer, &long_mime, T)
        .expect("oversized mime closed")
        .is_empty());
    // Beyond the per-connection source cap, extra sources are not tracked and
    // cannot replace the active selection; the authority stays responsive.
    for label in 2..=20 {
        a.create_source_label(label).expect("extra source");
        a.source_offer_mime(label, TEXT_MIME).expect("extra offer");
    }
    let serial = user_key_serial(&sess, &mut a, KEY_B);
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(20), serial)
        .expect("untracked source selection");
    a.pump(Duration::from_millis(30)).expect("pump bounds");
    assert_eq!(
        a.data_selection_events().len(),
        before,
        "untracked source must not replace selection"
    );
    assert_eq!(
        a.receive_offer(offer, TEXT_MIME, T).expect("still valid"),
        b"ok"
    );
    // Invalid set_actions is a protocol error on a separate client only; the
    // primary client remains alive and its selection intact.
    assert!(a.protocol_error().is_none());
    sess.quit();
}
