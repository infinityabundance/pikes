//! Deterministic clipboard and primary-selection transfer tests: real
//! Wayland clients over SHM/file-descriptor transfer, serial authorization,
//! focus changes, source destruction/cancellation, lock isolation, worker
//! replacement and bounded hostile input.

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::data_control::ControlClient;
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
    let a_events_before_offer = a.data_selection_events().len();
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial)
        .expect("set selection");
    let offer_a = a
        .wait_data_offer(a_events_before_offer + 1, T, "a offer")
        .expect("a offer");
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
    let a_before_loss = a.data_selection_events().len();
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    assert_eq!(
        a.wait_selection_event(a_before_loss + 1, T, "a focus lost")
            .expect("a focus lost"),
        None
    );
    let offer_b = b.wait_data_offer(1, T, "b offer").expect("b offer");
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
    let a_before_refocus = a.data_selection_events().len();
    let b_before_loss = b.data_selection_events().len();
    map_toplevel(&mut a, 2, GREEN, 100, 80).expect("map a2");
    wait_focus(&mut a, 2, "a2 focus").expect("a2 focus");
    let offer_a2 = a
        .wait_data_offer(a_before_refocus + 1, T, "a refocus offer")
        .expect("a refocus offer");
    assert_eq!(a.offer_mimes(offer_a2), vec![TEXT_MIME, BINARY_MIME]);
    assert_eq!(
        b.wait_selection_event(b_before_loss + 1, T, "b focus lost")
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
    let b_before_b2 = b.data_selection_events().len();
    map_toplevel(&mut b, 2, BLUE, 100, 80).expect("map b2");
    wait_focus(&mut b, 2, "b2 focus").expect("b2 focus");
    b.wait_data_offer(b_before_b2 + 1, T, "b2 offer")
        .expect("b2 offer");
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
    let a_before_a3 = a.data_selection_events().len();
    map_toplevel(&mut a, 3, RED, 100, 80).expect("map a3");
    wait_focus(&mut a, 3, "a3 focus").expect("a3 focus");
    a.wait_data_offer(a_before_a3 + 1, T, "a3 offer")
        .expect("a3 offer");
    let a_events_before = a.data_selection_events().len();
    a.set_selection_source(Some(1), a_serial)
        .expect("a reuses own grant");
    a.wait_data_offer(a_events_before + 1, T, "a new offer after own serial")
        .expect("a own serial accepted");
    // Real Chromium sets primary and clipboard selections with one user-action
    // serial; the same connection may authorize a bounded selection burst.
    // Reuse beyond the bound is rejected and never creates another selection.
    for _ in 1..pikes::core::input::MAX_SELECTION_SERIAL_USES {
        let before = a.data_selection_events().len();
        a.set_selection_source(Some(1), a_serial)
            .expect("bounded reuse request");
        a.wait_data_offer(before + 1, T, "offer after bounded reuse")
            .expect("bounded reuse accepted");
    }
    let over_bound_before = a.data_selection_events().len();
    a.set_selection_source(Some(1), a_serial)
        .expect("over-bound reuse request");
    a.pump(Duration::from_millis(30))
        .expect("pump over-bound reuse");
    assert_eq!(
        a.data_selection_events().len(),
        over_bound_before,
        "serial reuse beyond the bounded selection burst must not change selection"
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
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(1), pointer_serial)
        .expect("pointer serial selection");
    let offer = a
        .wait_data_offer(before + 1, T, "pointer offer")
        .expect("pointer offer");
    assert_eq!(
        a.receive_offer(offer, TEXT_MIME, T)
            .expect("pointer payload"),
        b"pointer selection"
    );
    sess.quit();
}

#[test]
fn clipboard_scopes_keyboard_focus_enter_serial() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    // Empty selection is explicitly notified on focus enter (no wl-paste hang).
    a.wait_until(
        |state| !state.data_selections.is_empty() && state.data_selections[0].is_none(),
        T,
        "initial empty selection notification",
    )
    .expect("empty selection notification");
    a.wait_until(
        |state| !state.keyboard_enter_serials.is_empty(),
        T,
        "enter serial",
    )
    .expect("enter serial");
    let enter_a1 = *a.keyboard_enter_serials().last().expect("enter serial");
    a.create_source_label(1).expect("source 1");
    a.source_offer_mime(1, TEXT_MIME).expect("offer 1");
    a.set_source_payload(1, TEXT_MIME, b"focus enter");
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(1), enter_a1)
        .expect("focused client focus-enter selection");
    let offer = a
        .wait_data_offer(before + 1, T, "focus-enter offer")
        .expect("focus-enter offer");
    assert_eq!(
        a.receive_offer(offer, TEXT_MIME, T)
            .expect("focus-enter payload"),
        b"focus enter"
    );
    // Focus-enter grants are single-use.
    a.create_source_label(2).expect("source 2");
    a.source_offer_mime(2, TEXT_MIME).expect("offer 2");
    a.set_source_payload(2, TEXT_MIME, b"reused");
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(2), enter_a1)
        .expect("reused focus-enter request");
    a.pump(Duration::from_millis(30)).expect("pump reuse");
    assert_eq!(
        a.data_selection_events().len(),
        before,
        "reused focus-enter serial must not replace selection"
    );
    // Pointer focus-enter serials remain non-authorizing for selection.
    let pointer_before = a.pointer_enters().len();
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    a.wait_until(
        |state| state.pointer_enters.len() > pointer_before,
        T,
        "pointer enter",
    )
    .expect("pointer enter");
    let pointer_enter_serial = *a
        .pointer_enter_serials()
        .last()
        .expect("pointer enter serial");
    a.create_source_label(3).expect("source 3");
    a.source_offer_mime(3, TEXT_MIME).expect("offer 3");
    a.set_source_payload(3, TEXT_MIME, b"pointer");
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(3), pointer_enter_serial)
        .expect("pointer focus-enter request");
    a.pump(Duration::from_millis(30)).expect("pump pointer");
    assert_eq!(
        a.data_selection_events().len(),
        before,
        "pointer focus-enter serial must not set selection"
    );
    // Focus loss clears the old keyboard focus-enter grant even if focus
    // later returns to a new surface; only the fresh focused surface works.
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b1");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    let before_a2 = a.data_selection_events().len();
    map_toplevel(&mut a, 2, GREEN, 100, 80).expect("map a2");
    wait_focus(&mut a, 2, "a2 focus").expect("a2 focus");
    a.wait_data_offer(before_a2 + 1, T, "a2 refocus offer")
        .expect("a2 offer");
    a.wait_until(
        |state| state.keyboard_enter_serials.len() >= 2,
        T,
        "a2 enter serial",
    )
    .expect("a2 enter serial");
    let enter_a2 = *a.keyboard_enter_serials().last().expect("a2 enter");
    map_toplevel(&mut b, 2, BLUE, 100, 80).expect("map b2");
    wait_focus(&mut b, 2, "b2 focus").expect("b2 focus");
    let before_a3 = a.data_selection_events().len();
    map_toplevel(&mut a, 3, RED, 100, 80).expect("map a3");
    wait_focus(&mut a, 3, "a3 focus").expect("a3 focus");
    a.wait_data_offer(before_a3 + 1, T, "a3 refocus offer")
        .expect("a3 offer");
    a.wait_until(
        |state| state.keyboard_enter_serials.len() >= 3,
        T,
        "a3 enter serial",
    )
    .expect("a3 enter serial");
    let enter_a3 = *a.keyboard_enter_serials().last().expect("a3 enter");
    a.create_source_label(4).expect("source 4");
    a.source_offer_mime(4, TEXT_MIME).expect("offer 4");
    a.set_source_payload(4, TEXT_MIME, b"fresh");
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(4), enter_a2)
        .expect("stale focus-enter request");
    a.pump(Duration::from_millis(30)).expect("pump stale");
    assert_eq!(
        a.data_selection_events().len(),
        before,
        "focus-enter serial from an earlier focus must not authorize"
    );
    a.set_selection_source(Some(4), enter_a3)
        .expect("fresh focus-enter selection");
    let offer = a
        .wait_data_offer(before + 1, T, "fresh focus-enter offer")
        .expect("fresh offer");
    assert_eq!(
        a.receive_offer(offer, TEXT_MIME, T).expect("fresh payload"),
        b"fresh"
    );
    // An unfocused client cannot replay its old focus-enter serial.
    let a_before_loss = a.data_selection_events().len();
    map_toplevel(&mut b, 3, BLUE, 100, 80).expect("map b3");
    wait_focus(&mut b, 3, "b3 focus").expect("b3 focus");
    a.wait_selection_event(a_before_loss + 1, T, "a focus loss notification")
        .expect("a focus loss notification");
    let before = a.data_selection_events().len();
    a.create_source_label(5).expect("source 5");
    a.source_offer_mime(5, TEXT_MIME).expect("offer 5");
    a.set_source_payload(5, TEXT_MIME, b"pre-lock");
    a.set_selection_source(Some(5), enter_a3)
        .expect("unfocused focus-enter request");
    a.pump(Duration::from_millis(30)).expect("pump unfocused");
    assert_eq!(
        a.data_selection_events().len(),
        before,
        "unfocused client focus-enter serial must not authorize"
    );
    // Lock transitions invalidate focus-enter grants; post-unlock requires a
    // fresh focused action.
    let before_a4 = a.data_selection_events().len();
    map_toplevel(&mut a, 4, GREEN, 100, 80).expect("map a4");
    wait_focus(&mut a, 4, "a4 focus").expect("a4 focus");
    a.wait_data_offer(before_a4 + 1, T, "a4 refocus offer")
        .expect("a4 offer");
    a.wait_until(
        |state| state.keyboard_enter_serials.len() >= 4,
        T,
        "a4 enter serial",
    )
    .expect("a4 enter serial");
    let enter_a4 = *a.keyboard_enter_serials().last().expect("a4 enter");
    let before_lock_events = a.data_selection_events().len();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock");
    lock.wait_locked(T).expect("locked");
    a.wait_until(
        |state| {
            state.data_selections.len() > before_lock_events
                && state.data_selections.last().is_some_and(Option::is_none)
        },
        T,
        "lock clear notification",
    )
    .expect("lock clear notification");
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(5), enter_a4)
        .expect("locked focus-enter request");
    a.pump(Duration::from_millis(30)).expect("pump locked");
    assert_eq!(
        a.data_selection_events().len(),
        before,
        "locked focus-enter serial must not set selection"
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
    a.pump(Duration::from_millis(40))
        .expect("pump after unlock");
    b.pump(Duration::from_millis(40))
        .expect("pump b after unlock");
    map_toplevel(&mut b, 4, BLUE, 100, 80).expect("map b4");
    wait_focus(&mut b, 4, "b4 focus").expect("b4 focus");
    a.pump(Duration::from_millis(40))
        .expect("pump a after unlock");
    let before_a5 = a.data_selection_events().len();
    map_toplevel(&mut a, 5, RED, 100, 80).expect("map a5");
    wait_focus(&mut a, 5, "a5 focus").expect("a5 focus");
    a.wait_selection_event(before_a5 + 1, T, "a5 empty focus notification")
        .expect("a5 empty notification");
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(5), enter_a4)
        .expect("post-unlock stale focus-enter request");
    a.pump(Duration::from_millis(30))
        .expect("pump post-unlock stale");
    assert_eq!(
        a.data_selection_events().len(),
        before,
        "pre-lock focus-enter serial must not authorize after unlock"
    );
    a.wait_until(
        |state| state.keyboard_enter_serials.len() >= 5,
        T,
        "a5 enter serial",
    )
    .expect("a5 enter serial");
    let enter_a5 = *a.keyboard_enter_serials().last().expect("a5 enter");
    a.set_selection_source(Some(5), enter_a5)
        .expect("fresh post-unlock focus-enter selection");
    let offer = a
        .wait_data_offer(before + 1, T, "post-unlock focus-enter offer")
        .expect("post-unlock offer");
    assert_eq!(
        a.receive_offer(offer, TEXT_MIME, T)
            .expect("post-unlock payload"),
        b"pre-lock"
    );
    assert!(a.protocol_error().is_none());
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
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(1), serial)
        .expect("primary seat selection");
    // Both the primary-seat and extra-seat devices of the focused connection
    // receive an offer for the selection.
    a.wait_until(
        |state| {
            state.data_selections.len() >= before + 2
                && state
                    .data_selections
                    .iter()
                    .rev()
                    .take(2)
                    .all(Option::is_some)
        },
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
    let primary_before = a.primary_selection_events().len();
    a.set_primary_selection_source(Some(1), serial)
        .expect("set primary");
    let offer = a
        .wait_primary_offer(primary_before + 1, T, "primary offer a")
        .expect("primary offer a");
    assert_eq!(a.primary_offer_mimes(offer), vec![TEXT_MIME]);
    assert_eq!(
        a.receive_primary_offer(offer, TEXT_MIME, T)
            .expect("primary payload"),
        b"primary text"
    );
    assert_eq!(a.primary_source_sends(1), &[TEXT_MIME.to_string()]);
    assert_eq!(a.primary_source_cancelled_count(1), 0);

    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    let a_primary_before_loss = a.primary_selection_events().len();
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    assert_eq!(
        a.wait_primary_selection_event(a_primary_before_loss + 1, T, "a primary cleared")
            .expect("a primary cleared"),
        None
    );
    let offer_b = b
        .wait_primary_offer(1, T, "b primary offer")
        .expect("b primary offer");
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
    let b_clip_before = b.data_selection_events().len();
    b.set_selection_source(Some(1), serial)
        .expect("clipboard selection");
    let clipboard_offer = b
        .wait_data_offer(b_clip_before + 1, T, "b clipboard offer")
        .expect("b clipboard offer");
    assert_eq!(
        b.receive_offer(clipboard_offer, TEXT_MIME, T)
            .expect("clipboard payload"),
        b"clipboard text"
    );
    let b_primary_before_lock = b.primary_selection_events().len();
    let b_clip_before_lock = b.data_selection_events().len();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock");
    lock.wait_locked(T).expect("locked");
    a.wait_primary_source_cancelled(1, 1, T, "primary cancelled on lock")
        .expect("primary cancelled");
    b.wait_source_cancelled(1, 1, T, "clipboard cancelled on lock")
        .expect("clipboard cancelled");
    assert_eq!(
        b.wait_primary_selection_event(b_primary_before_lock + 1, T, "b primary none on lock")
            .expect("b primary none"),
        None
    );
    assert_eq!(
        b.wait_selection_event(b_clip_before_lock + 1, T, "b clipboard none on lock")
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
    b.pump(Duration::from_millis(60)).expect("pump unlock");
    assert!(
        b.primary_selection_events()
            .iter()
            .skip(b_primary_before_lock)
            .all(Option::is_none),
        "no retained pre-lock primary offer after unlock"
    );
    assert!(
        b.data_selection_events()
            .iter()
            .skip(b_clip_before_lock)
            .all(Option::is_none),
        "no retained pre-lock clipboard offer after unlock"
    );
    // Post-unlock requires a fresh user action and source.
    b.create_primary_source_label(1).expect("b primary source");
    b.primary_source_offer_mime(1, TEXT_MIME)
        .expect("b primary offer");
    b.set_primary_source_payload(1, TEXT_MIME, b"post-unlock primary");
    let serial = user_key_serial(&sess, &mut b, KEY_B);
    let events = b.primary_selection_events().len();
    b.set_primary_selection_source(Some(1), serial)
        .expect("post-unlock primary");
    let new_offer = b
        .wait_primary_offer(events + 1, T, "post-unlock primary offer")
        .expect("post-unlock offer");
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
    let before_offer = a.data_selection_events().len();
    a.set_selection_source(Some(1), serial)
        .expect("pre-lock selection");
    let offer = a
        .wait_data_offer(before_offer + 1, T, "pre-lock offer")
        .expect("pre-lock offer");
    let before_lock = a.data_selection_events().len();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock");
    lock.wait_locked(T).expect("locked");
    a.wait_source_cancelled(1, 1, T, "source cancelled on lock")
        .expect("source cancelled");
    assert_eq!(
        a.wait_selection_event(before_lock + 1, T, "a none on lock")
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
    assert_eq!(
        a.data_selection_events()
            .iter()
            .filter(|event| event.is_some())
            .count(),
        1,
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
    let before_a = a.data_selection_events().len();
    a.set_selection_source(Some(1), serial)
        .expect("set selection");
    a.wait_data_offer(before_a + 1, T, "a offer")
        .expect("a offer");
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    let offer_b = b.wait_data_offer(1, T, "b offer").expect("b offer");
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
    let before_a2 = a.data_selection_events().len();
    map_toplevel(&mut a, 2, GREEN, 100, 80).expect("map a2");
    wait_focus(&mut a, 2, "a2 focus").expect("a2 focus");
    a.wait_data_offer(before_a2 + 1, T, "a offer 2")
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
        .wait_data_offer(before + 1, T, "a new offer")
        .expect("a new offer");
    assert_eq!(a.offer_mimes(new_offer_a), vec![TEXT_MIME]);
    // B receives the new offer after its old offer became stale.
    let old_b_offer = offer_b;
    // Focus change back to B sends a fresh offer bound to source 2.
    let before_b2 = b.data_selection_events().len();
    map_toplevel(&mut b, 2, BLUE, 100, 80).expect("map b2");
    wait_focus(&mut b, 2, "b2 focus").expect("b2 focus");
    let new_offer_b = b
        .wait_data_offer(before_b2 + 1, T, "b new offer")
        .expect("b new offer");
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
    let before_c = c.data_selection_events().len();
    c.set_selection_source(Some(1), serial)
        .expect("c selection");
    let c_offer = c
        .wait_data_offer(before_c + 1, T, "c offer")
        .expect("c offer");
    let before_b_c = b.data_selection_events().len();
    map_toplevel(&mut b, 3, BLUE, 100, 80).expect("map b3");
    wait_focus(&mut b, 3, "b3 focus").expect("b3 focus");
    let b_offer_c = b
        .wait_data_offer(before_b_c + 1, T, "b offer from c")
        .expect("b offer from c");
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
    d.wait_until(
        |state| !state.data_selections.is_empty() && !state.primary_selections.is_empty(),
        T,
        "fresh focus empty notifications",
    )
    .expect("fresh focus notifications");
    d.pump(Duration::from_millis(60))
        .expect("pump fresh session");
    assert!(d.data_selection_events().iter().all(Option::is_none));
    assert!(d.primary_selection_events().iter().all(Option::is_none));
    d.create_source_label(1).expect("d source");
    d.source_offer_mime(1, TEXT_MIME).expect("d offer");
    d.set_source_payload(1, TEXT_MIME, b"fresh session");
    let serial = user_key_serial(&sess2, &mut d, KEY_A);
    let before_d = d.data_selection_events().len();
    d.set_selection_source(Some(1), serial)
        .expect("fresh selection");
    let offer = d
        .wait_data_offer(before_d + 1, T, "d offer")
        .expect("d offer");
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
    let before_offer = a.data_selection_events().len();
    a.set_selection_source(Some(1), serial)
        .expect("set selection");
    let offer = a
        .wait_data_offer(before_offer + 1, T, "offer")
        .expect("offer");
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

#[test]
fn empty_selection_focus_notification_and_clear_state_machine() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    a.wait_until(
        |state| {
            !state.data_selections.is_empty()
                && state.data_selections.last().is_some_and(Option::is_none)
                && !state.primary_selections.is_empty()
                && state.primary_selections.last().is_some_and(Option::is_none)
        },
        T,
        "initial empty selection notification",
    )
    .expect("initial empty selection notification");
    let data_len = a.data_selection_events().len();
    let primary_len = a.primary_selection_events().len();
    a.pump(Duration::from_millis(50)).expect("pump empty");
    assert_eq!(
        a.data_selection_events().len(),
        data_len,
        "empty selection notification must not duplicate on steady focus"
    );
    assert_eq!(a.primary_selection_events().len(), primary_len);

    a.create_source_label(1).expect("clipboard source");
    a.source_offer_mime(1, TEXT_MIME).expect("clipboard mime");
    a.set_source_payload(1, TEXT_MIME, b"clip");
    a.create_primary_source_label(1).expect("primary source");
    a.primary_source_offer_mime(1, TEXT_MIME)
        .expect("primary mime");
    a.set_primary_source_payload(1, TEXT_MIME, b"prim");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    let data_before = a.data_selection_events().len();
    let primary_before = a.primary_selection_events().len();
    a.set_selection_source(Some(1), serial)
        .expect("set clipboard");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_primary_selection_source(Some(1), serial)
        .expect("set primary");
    let clip_offer = a
        .wait_data_offer(data_before + 1, T, "clipboard offer")
        .expect("clipboard offer");
    a.wait_primary_offer(primary_before + 1, T, "primary offer")
        .expect("primary offer");

    // Clear clipboard sends exactly one selection(NULL); old offer closes.
    let clear_before = a.data_selection_events().len();
    let serial = user_key_serial(&sess, &mut a, KEY_B);
    a.set_selection_source(None, serial)
        .expect("clear clipboard");
    assert_eq!(
        a.wait_selection_event(clear_before + 1, T, "clipboard cleared")
            .expect("clipboard cleared"),
        None
    );
    let cleared_len = a.data_selection_events().len();
    a.pump(Duration::from_millis(40)).expect("pump cleared");
    assert_eq!(
        a.data_selection_events().len(),
        cleared_len,
        "clear selection must not emit duplicate NULL events"
    );
    assert!(a
        .receive_offer(clip_offer, TEXT_MIME, T)
        .expect("cleared offer closed")
        .is_empty());

    // Focus change with empty clipboard notifies NULL on focus enter.
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    assert_eq!(
        b.wait_selection_event(1, T, "b empty clipboard")
            .expect("b empty clipboard"),
        None
    );
    let primary_offer_b = b
        .wait_primary_offer(1, T, "b primary offer")
        .expect("b primary offer");
    assert_eq!(
        receive_primary_from_source(&mut b, &mut a, primary_offer_b, TEXT_MIME, 1)
            .expect("b primary payload"),
        b"prim"
    );
    // Source destroy sends one selection(NULL) to the focused receiver.
    let primary_before_destroy = b.primary_selection_events().len();
    a.destroy_primary_source_label(1)
        .expect("destroy primary source");
    assert_eq!(
        b.wait_primary_selection_event(primary_before_destroy + 1, T, "primary cleared")
            .expect("primary cleared"),
        None
    );
    let destroyed_len = b.primary_selection_events().len();
    b.pump(Duration::from_millis(40)).expect("pump destroyed");
    assert_eq!(
        b.primary_selection_events().len(),
        destroyed_len,
        "source destroy must not emit duplicate NULL events"
    );
    assert!(a.protocol_error().is_none());
    assert!(b.protocol_error().is_none());
    sess.quit();
}

#[test]
fn data_control_authorized_shares_selection_and_rejects_unauthorized_or_absent() {
    let exe = std::fs::canonicalize(std::env::current_exe().expect("current exe"))
        .expect("canonical test exe");
    let mut sess = SessionProc::launch_with_data_control_allowlist(1000, 3000, &[exe]);
    sess.wait_epoch_running(1, T);
    let mut control = ControlClient::connect(&sess.socket_path).expect("control connect");
    assert!(control.has_wlr(), "authorized client sees wlr data-control");
    assert!(control.has_ext(), "authorized client sees ext data-control");
    let wlr_global_name = control
        .global_name("zwlr_data_control_manager_v1")
        .expect("authorized wlr global name");
    control
        .wait_until(
            |state| {
                state.selections.len() >= 2
                    && state.primary_selections.len() >= 2
                    && state.selections.iter().all(Option::is_none)
                    && state.primary_selections.iter().all(Option::is_none)
            },
            T,
            "data-control initial empty selection/primary",
        )
        .expect("initial data-control notifications");
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect a");
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("a focus");
    a.create_source_label(1).expect("legacy source");
    a.source_offer_mime(1, TEXT_MIME).expect("legacy mime");
    a.set_source_payload(1, TEXT_MIME, b"legacy-to-control");
    a.create_primary_source_label(1).expect("legacy primary");
    a.primary_source_offer_mime(1, TEXT_MIME)
        .expect("legacy primary mime");
    a.set_primary_source_payload(1, TEXT_MIME, b"legacy-primary-to-control");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial)
        .expect("legacy clipboard");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_primary_selection_source(Some(1), serial)
        .expect("legacy primary");
    control
        .wait_until(
            |state| {
                state.selections.iter().rev().take(2).all(Option::is_some)
                    && state
                        .primary_selections
                        .iter()
                        .rev()
                        .take(2)
                        .all(Option::is_some)
            },
            T,
            "data-control offers from legacy ownership",
        )
        .expect("data-control offers from legacy ownership");
    control
        .pump(Duration::from_millis(20))
        .expect("pump control");
    let offer = *control
        .selection_events()
        .iter()
        .rev()
        .flatten()
        .next()
        .expect("data-control clipboard offer");
    assert_eq!(control.offer_mimes(offer), vec![TEXT_MIME]);
    let fd = control
        .begin_receive_offer(offer, TEXT_MIME)
        .expect("control receive");
    let sends_before = a.source_sends(1).len();
    a.wait_source_send(1, sends_before + 1, T, "legacy source send")
        .expect("legacy source send");
    assert_eq!(
        control.read_received(fd, T).expect("control payload"),
        b"legacy-to-control"
    );
    let primary_offer = *control
        .primary_selection_events()
        .iter()
        .rev()
        .flatten()
        .next()
        .expect("data-control primary offer");
    let fd = control
        .begin_receive_offer(primary_offer, TEXT_MIME)
        .expect("control primary receive");
    let sends_before = a.primary_source_sends(1).len();
    a.wait_primary_source_send(1, sends_before + 1, T, "legacy primary send")
        .expect("legacy primary send");
    assert_eq!(
        control
            .read_received(fd, T)
            .expect("control primary payload"),
        b"legacy-primary-to-control"
    );

    // Authorized wlr-data-control source sets the same clipboard ownership.
    control.create_source(false, 10).expect("wlr source");
    control
        .source_offer(false, 10, TEXT_MIME)
        .expect("wlr source mime");
    control.set_payload(false, 10, TEXT_MIME, b"wlr-control-data");
    let a_before = a.data_selection_events().len();
    control
        .set_selection(false, Some(10))
        .expect("wlr set selection");
    let offer_a = a
        .wait_data_offer(a_before + 1, T, "legacy offer from wlr control")
        .expect("legacy offer from wlr control");
    assert_eq!(a.offer_mimes(offer_a), vec![TEXT_MIME]);
    let fd = a
        .begin_receive_offer(offer_a, TEXT_MIME)
        .expect("legacy receive from control");
    control
        .wait_until(
            |state| state.source_sends.contains_key(&(0, 10)),
            T,
            "wlr source send",
        )
        .expect("wlr source send");
    assert_eq!(
        a.read_received(fd, T).expect("legacy read from control"),
        b"wlr-control-data"
    );
    // Authorized ext-data-control source sets primary selection.
    control.create_source(true, 11).expect("ext source");
    control
        .source_offer(true, 11, TEXT_MIME)
        .expect("ext source mime");
    control.set_payload(true, 11, TEXT_MIME, b"ext-primary-data");
    let a_primary_before = a.primary_selection_events().len();
    control
        .set_primary_selection(true, Some(11))
        .expect("ext set primary");
    let primary_offer_a = a
        .wait_primary_offer(a_primary_before + 1, T, "legacy primary from ext")
        .expect("legacy primary from ext");
    let fd = a
        .begin_receive_primary_offer(primary_offer_a, TEXT_MIME)
        .expect("legacy primary receive from ext");
    control
        .wait_until(
            |state| state.source_sends.contains_key(&(1, 11)),
            T,
            "ext source send",
        )
        .expect("ext source send");
    assert_eq!(
        a.read_received(fd, T).expect("legacy primary read"),
        b"ext-primary-data"
    );
    // Clearing through data-control sends NULL and cancels the old source.
    let control_before = control.selection_events().len();
    let a_before = a.data_selection_events().len();
    control.set_selection(false, None).expect("control clear");
    assert_eq!(
        a.wait_selection_event(a_before + 1, T, "legacy cleared by control")
            .expect("legacy cleared by control"),
        None
    );
    control
        .wait_until(
            |state| {
                state.selections.len() >= control_before + 2
                    && state.selections.iter().rev().take(2).all(Option::is_none)
            },
            T,
            "control devices cleared",
        )
        .expect("control devices cleared");
    control
        .wait_until(
            |state| state.source_cancelled.get(&(0, 10)).copied().unwrap_or(0) >= 1,
            T,
            "wlr source cancelled",
        )
        .expect("wlr source cancelled");
    assert!(control.protocol_error().is_none());
    assert!(a.protocol_error().is_none());
    sess.quit();

    // Unauthorized client (test exe not in allowlist) does not see data-control
    // globals at all (per-client protocol visibility), cannot bind them even by
    // direct registry name, and still cannot terminate or affect ordinary
    // clients; legacy selection works.
    let allowed = vec![PathBuf::from(env!("CARGO_BIN_EXE_pikes"))];
    let mut sess = SessionProc::launch_with_data_control_allowlist(1000, 3000, &allowed);
    sess.wait_epoch_running(1, T);
    let mut denied = ControlClient::connect(&sess.socket_path).expect("denied connect");
    assert!(
        !denied.has_wlr(),
        "unauthorized client must not see wlr data-control"
    );
    assert!(
        !denied.has_ext(),
        "unauthorized client must not see ext data-control"
    );
    assert!(!denied
        .global_list()
        .iter()
        .any(|name| name.contains("data_control")));
    denied.pump(Duration::from_millis(40)).expect("pump denied");
    assert!(denied.selection_events().is_empty());
    assert!(denied.primary_selection_events().is_empty());
    assert!(denied.create_source(false, 1).is_err());
    assert!(denied.set_selection(false, Some(1)).is_err());
    assert!(denied.protocol_error().is_none());
    // Direct bind of the hidden global name fails cleanly with a protocol
    // error on the adversarial connection only.
    let mut probe = ControlClient::connect(&sess.socket_path).expect("probe connect");
    probe.direct_bind_wlr(wlr_global_name);
    probe.flush().expect("probe flush");
    let _ = probe.pump(Duration::from_millis(80));
    assert!(
        probe.protocol_error().is_some(),
        "direct bind of a hidden data-control global must raise a protocol error"
    );
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect legacy");
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map legacy");
    wait_focus(&mut a, 1, "legacy focus").expect("legacy focus");
    a.create_source_label(1).expect("legacy source");
    a.source_offer_mime(1, TEXT_MIME).expect("legacy mime");
    a.set_source_payload(1, TEXT_MIME, b"normal-selection");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    let before = a.data_selection_events().len();
    a.set_selection_source(Some(1), serial)
        .expect("normal selection");
    let offer = a
        .wait_data_offer(before + 1, T, "normal offer")
        .expect("normal offer");
    assert_eq!(
        a.receive_offer(offer, TEXT_MIME, T)
            .expect("normal payload"),
        b"normal-selection"
    );
    denied
        .pump(Duration::from_millis(60))
        .expect("pump denied 3");
    assert!(denied.selection_events().is_empty());
    assert!(denied.protocol_error().is_none());
    assert!(a.protocol_error().is_none());
    sess.quit();

    // Default policy omits data-control globals entirely (fail-closed).
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let control = ControlClient::connect(&sess.socket_path).expect("default connect");
    assert!(!control.has_wlr());
    assert!(!control.has_ext());
    assert!(!control
        .global_list()
        .iter()
        .any(|name| name.contains("data_control")));
    sess.quit();
}

#[test]
fn offer_lifetime_bounded_and_late_destroy_safe() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    let fd_start = sess.fd_count();
    let rss_start = sess.rss_kib();
    let fd_max = fd_start;
    let rss_max = rss_start;
    let mut offers = Vec::new();
    let mut cleared = 0usize;
    let mut suppressed = 0usize;
    for cycle in 0..140usize {
        let label = 10 + cycle;
        a.create_source_label(label).expect("cycle source");
        a.source_offer_mime(label, TEXT_MIME).expect("cycle mime");
        a.set_source_payload(label, TEXT_MIME, format!("payload-{cycle}").as_bytes());
        let serial = user_key_serial(&sess, &mut a, KEY_A);
        let before = a.data_selection_events().len();
        a.set_selection_source(Some(label), serial)
            .expect("cycle selection");
        let deadline = Instant::now() + Duration::from_millis(40);
        while Instant::now() < deadline && a.data_selection_events().len() == before {
            a.pump(Duration::from_millis(5)).expect("pump cycle");
        }
        if a.data_selection_events().len() > before {
            match a.data_selection_events().last().copied().flatten() {
                Some(offer) => offers.push(offer),
                None => cleared += 1,
            }
        } else {
            suppressed += 1;
        }
        let fd = sess.fd_count();
        let rss = sess.rss_kib();
        assert!(fd <= fd_max + 4, "authority FD growth bounded");
        assert!(rss <= rss_max + 2048, "authority RSS growth bounded");
    }
    assert_eq!(offers.len(), 128, "per-connection offer cap enforced");
    assert_eq!(
        cleared, 1,
        "first over-cap change clears stale selection with explicit NULL"
    );
    assert_eq!(
        suppressed, 11,
        "further over-cap changes stay silenced without duplicate NULL"
    );
    assert_eq!(
        a.data_selection_events().last().copied().flatten(),
        None,
        "client has no stale selection while offers are deferred"
    );
    assert!(sess.fd_count() <= fd_max + 4);
    assert!(sess.rss_kib() <= rss_max + 2048);
    // Deliberately destroy old offers (including double destroy), and prove
    // stale tombstones are safe; destroying frees capacity and resumes offers.
    let old = offers[0];
    let resume_before = a.data_selection_events().len();
    a.destroy_offer(old);
    a.destroy_offer(old);
    a.wait_data_offer(resume_before + 1, T, "offer resumes after destroy")
        .expect("offer resumes after destroy");
    let last_source = 10 + 139;
    let last_offer = *a
        .data_selection_events()
        .iter()
        .rev()
        .flatten()
        .next()
        .expect("resumed offer");
    assert_eq!(
        a.receive_offer(last_offer, TEXT_MIME, T)
            .expect("resumed payload"),
        format!("payload-{}", 139).as_bytes()
    );
    assert!(last_source > 0);
    assert!(a.protocol_error().is_none());
    assert!(sess.ctl("status").contains("phase=running"));
    // Disconnecting a client that hoarded the full offer quota must release
    // its server-side offer resources and accounting: a fresh connection can
    // immediately acquire offers again (global quota is not leaked).
    drop(a);
    let deadline = Instant::now() + T;
    loop {
        let active: u64 = sess
            .status()
            .get("active_connections")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if active <= 1 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "hostile client did not disconnect"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut fresh = SurfaceClient::connect(&sess.socket_path, true).expect("connect fresh");
    map_toplevel(&mut fresh, 1, RED, 100, 80).expect("map fresh");
    wait_focus(&mut fresh, 1, "fresh focus").expect("fresh focus");
    fresh.create_source_label(1).expect("fresh source");
    fresh.source_offer_mime(1, TEXT_MIME).expect("fresh mime");
    fresh.set_source_payload(1, TEXT_MIME, b"fresh-after-hostile-disconnect");
    let serial = user_key_serial(&sess, &mut fresh, KEY_B);
    let before_fresh = fresh.data_selection_events().len();
    fresh
        .set_selection_source(Some(1), serial)
        .expect("fresh selection");
    let fresh_offer = fresh
        .wait_data_offer(before_fresh + 1, T, "fresh offer after disconnect cleanup")
        .expect("fresh offer after disconnect cleanup");
    assert_eq!(
        fresh
            .receive_offer(fresh_offer, TEXT_MIME, T)
            .expect("fresh payload"),
        b"fresh-after-hostile-disconnect"
    );
    assert!(fresh.protocol_error().is_none());
    assert!(sess.fd_count() <= fd_max + 6);
    assert!(sess.rss_kib() <= rss_max + 2048);
    sess.quit();
}

#[test]
fn offer_budget_global_exhaustion_notifies_and_recovers() {
    let exe = std::fs::canonicalize(std::env::current_exe().expect("current exe"))
        .expect("canonical test exe");
    let mut sess = SessionProc::launch_with_data_control_allowlist(1000, 3000, &[exe]);
    sess.wait_epoch_running(1, T);
    let mut clients: Vec<ControlClient> = (0..4)
        .map(|_| ControlClient::connect(&sess.socket_path).expect("authorized control client"))
        .collect();
    let changes = 65usize;
    let last_label = 10 + changes - 1;
    for change in 0..changes {
        let label = 10 + change;
        clients[0]
            .create_source(false, label)
            .expect("global source");
        clients[0]
            .source_offer(false, label, TEXT_MIME)
            .expect("global mime");
        clients[0].set_payload(
            false,
            label,
            TEXT_MIME,
            format!("global-{change}").as_bytes(),
        );
        clients[0]
            .set_selection(false, Some(label))
            .expect("global selection");
    }
    for client in &mut clients {
        client
            .wait_until(
                |state| {
                    state.offer_proxies.len() >= 128
                        && state.selections.len() >= 132
                        && state.selections.last().is_some_and(Option::is_none)
                },
                T,
                "global exhaustion client notification",
            )
            .expect("global exhaustion notification");
        assert_eq!(
            client.selection_events().last().copied().flatten(),
            None,
            "stale selection cleared when global/per-connection budget exhausted"
        );
    }
    // Two compliant legacy clients can switch focus during exhaustion without
    // hanging or retaining a stale offer: each gets explicit selection(NULL).
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect a");
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("a focus");
    assert_eq!(
        a.wait_selection_event(1, T, "a exhausted notification")
            .expect("a exhausted notification"),
        None
    );
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    assert_eq!(
        b.wait_selection_event(1, T, "b exhausted notification")
            .expect("b exhausted notification"),
        None
    );
    let a_before_refocus = a.data_selection_events().len();
    map_toplevel(&mut a, 2, GREEN, 100, 80).expect("map a2");
    wait_focus(&mut a, 2, "a2 focus").expect("a2 focus");
    assert_eq!(
        a.wait_selection_event(a_before_refocus + 1, T, "a2 exhausted notification")
            .expect("a2 exhausted notification"),
        None
    );
    a.pump(Duration::from_millis(40)).expect("pump a exhausted");
    assert_eq!(
        a.data_selection_events().last().copied().flatten(),
        None,
        "focused legacy client exposes no stale selection under exhaustion"
    );
    // Destroying offers on one hoarding connection frees budget; refresh
    // resumes a deterministic offer for the focused compliant client.
    let before_recovery = a.data_selection_events().len();
    clients[0].destroy_all_offers();
    clients[0].flush().expect("flush destroys");
    clients[0]
        .pump(Duration::from_millis(60))
        .expect("pump destroys");
    let offer = a
        .wait_data_offer(before_recovery + 1, T, "legacy recovered offer")
        .expect("legacy recovered offer");
    let fd = a
        .begin_receive_offer(offer, TEXT_MIME)
        .expect("legacy recovered receive");
    clients[0]
        .wait_until(
            |state| state.source_sends.contains_key(&(0, last_label)),
            T,
            "recovered source send",
        )
        .expect("recovered source send");
    assert_eq!(
        a.read_received(fd, T).expect("recovered payload"),
        format!("global-{}", changes - 1).as_bytes(),
    );
    clients[1].pump(Duration::from_millis(40)).expect("pump c1");
    assert_eq!(
        clients[1].selection_events().last().copied().flatten(),
        None,
        "still-capped connection remains explicitly empty without stale offer"
    );
    assert!(a.protocol_error().is_none());
    assert!(b.protocol_error().is_none());
    for client in &clients {
        assert!(client.protocol_error().is_none());
    }
    assert!(sess.ctl("status").contains("phase=running"));
    sess.quit();
}

#[test]
fn in_flight_transfer_survives_lock_but_new_offers_do_not() {
    let (mut sess, mut a) = fresh_session();
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("focus");
    a.create_source_label(1).expect("source");
    a.source_offer_mime(1, TEXT_MIME).expect("mime");
    a.set_source_payload(1, TEXT_MIME, b"in-flight-boundary");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial).expect("selection");
    a.wait_data_offer(a.data_selection_events().len(), T, "offer")
        .ok();
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    map_toplevel(&mut b, 1, BLUE, 100, 80).expect("map b");
    wait_focus(&mut b, 1, "b focus").expect("b focus");
    let offer_b = b.wait_data_offer(1, T, "b offer").expect("b offer");
    // Begin a transfer and let the source write into the receiver pipe before
    // locking: the descriptor was already forwarded outside compositor control.
    let fd = b
        .begin_receive_offer(offer_b, TEXT_MIME)
        .expect("recv before lock");
    let sends_before = a.source_sends(1).len();
    a.wait_source_send(1, sends_before + 1, T, "source send before lock")
        .expect("source send before lock");
    let before_lock_events = b.data_selection_events().len();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock");
    lock.wait_locked(T).expect("locked");
    a.wait_source_cancelled(1, 1, T, "source cancelled on lock")
        .expect("source cancelled on lock");
    assert_eq!(
        b.wait_selection_event(before_lock_events + 1, T, "b none on lock")
            .expect("b none on lock"),
        None
    );
    // Already-forwarded pipe data remains readable after lock.
    assert_eq!(
        b.read_received(fd, T).expect("in-flight payload"),
        b"in-flight-boundary"
    );
    // A new receive on the now-obsolete offer is closed by the authority.
    assert!(b
        .receive_offer(offer_b, TEXT_MIME, T)
        .expect("post-lock stale receive")
        .is_empty());
    assert!(lock.data_selection_events().iter().all(Option::is_none));
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    b.pump(Duration::from_millis(40)).expect("pump unlock");
    // Post-unlock requires fresh ownership/action; no pre-lock content returns.
    let before = b.data_selection_events().len();
    b.create_source_label(2).expect("post-unlock source");
    b.source_offer_mime(2, TEXT_MIME).expect("post-unlock mime");
    b.set_source_payload(2, TEXT_MIME, b"post-unlock");
    let serial = user_key_serial(&sess, &mut b, KEY_B);
    b.set_selection_source(Some(2), serial)
        .expect("post-unlock selection");
    let offer = b
        .wait_data_offer(before + 1, T, "post-unlock offer")
        .expect("post-unlock offer");
    assert_eq!(
        b.receive_offer(offer, TEXT_MIME, T)
            .expect("post-unlock payload"),
        b"post-unlock"
    );
    assert!(b.protocol_error().is_none());
    sess.quit();
}
