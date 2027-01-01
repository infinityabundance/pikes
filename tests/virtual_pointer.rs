//! Default-suite tests for bounded real `zwlr_virtual_pointer_manager_v1`
//! (v1..=v2) authority support: global version, v1/v2 binding, manager destroy
//! no-op, null/live/foreign seat and output handling, absolute/relative
//! motion mapping and clamping, real `wl_pointer` enter/motion/button/axis
//! delivery, click focus, axis enum protocol errors, bounds, destroy and
//! disconnect cleanup, session-lock fail-closed and worker replacement.
//!
//! Honest scope notes:
//! - Pikes' `wl_pointer` path emits only `axis` + `frame`. `axis_source`,
//!   `axis_stop` and `axis_discrete` are validated and accepted without
//!   fabricating extra `wl_pointer` events.
//! - Requests are applied immediately through the existing synthetic pointer
//!   pipeline; the virtual pointer `frame` request does not batch anything.
//! - A cross-connection or dead seat/output resource cannot be expressed by a
//!   well-formed Wayland message: the server transport resolves and type-checks
//!   object arguments (`DisplayError::InvalidObject`) before the manager
//!   handler runs, exactly as documented for screencopy's dead `wl_output`.
//!   The handler's inert branch (invalid/dead/foreign/unbound seat or output
//!   leaves the new pointer inert with no protocol error) is therefore covered
//!   by the wire-level rejection tests below plus the server-side contract.

mod common;

use std::time::{Duration, Instant};

use common::{parse_wm_layout, LockFixtureClient, SessionProc, WmFixtureClient, WmLayoutEntry};
use rustix::process::Signal;
use wayland_client::protocol::wl_pointer;
use wayland_client::WEnum;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1;

const T: Duration = Duration::from_secs(10);
const BTN_LEFT: u32 = 272;
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_LOCK: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

fn start_session() -> SessionProc {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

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

fn omarchy_value(sess: &SessionProc, key: &str) -> Option<String> {
    let response = sess.ctl("omarchy-state");
    response.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name == key).then(|| value.to_string())
    })
}

fn pointer_position(sess: &SessionProc) -> (i32, i32) {
    let x = omarchy_value(sess, "pointer_x").expect("pointer_x in omarchy-state");
    let y = omarchy_value(sess, "pointer_y").expect("pointer_y in omarchy-state");
    (
        x.parse().expect("pointer_x i32"),
        y.parse().expect("pointer_y i32"),
    )
}

fn wait_pointer_position(sess: &SessionProc, expected: (i32, i32), what: &str) {
    let deadline = Instant::now() + T;
    loop {
        if pointer_position(sess) == expected {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for pointer position {expected:?} ({what}); got {:?}",
                pointer_position(sess)
            );
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn pump(client: &mut WmFixtureClient) {
    client.pump(Duration::from_millis(40)).expect("client pump");
}

fn map_window(sess: &SessionProc, color: [u8; 4]) -> WmFixtureClient {
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client
        .commit_solid(color, 160, 120, T)
        .expect("commit window");
    client
}

fn wait_layout<F: FnMut(&[WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> Vec<WmLayoutEntry> {
    let deadline = Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if pred(&layout) {
            return layout;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for wm layout: {what}; status={status:?}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Stable WM window id for a `connection:surface` key from `omarchy-state`.
fn window_id_for(sess: &SessionProc, key: &str) -> Option<u64> {
    let response = sess.ctl("omarchy-state");
    let lines: Vec<&str> = response.lines().collect();
    for pair in lines.windows(2) {
        let Some(value) = pair[0].strip_prefix("window=") else {
            continue;
        };
        if value.split(',').next() != Some(key) {
            continue;
        }
        let meta = pair[1].strip_prefix("window_meta=")?;
        return meta.split(',').nth(1).and_then(|id| id.parse::<u64>().ok());
    }
    None
}

fn wait_window_id(sess: &SessionProc, key: &str, what: &str) -> u64 {
    let deadline = Instant::now() + T;
    loop {
        if let Some(id) = window_id_for(sess, key) {
            return id;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for window id {what} ({key})");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_wm_focus(sess: &SessionProc, key: &str, what: &str) {
    sess.wait_status(
        |s| s.get("wm_focus").map(String::as_str) == Some(key),
        T,
        what,
    );
}

fn wait_active_connections_below(sess: &SessionProc, baseline: usize, what: &str) {
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count < baseline)
        },
        T,
        what,
    );
}

fn active_connections(sess: &SessionProc) -> usize {
    sess.status()["active_connections"]
        .parse()
        .expect("active_connections")
}

fn start_client(sess: &SessionProc, with_seat: bool) -> WmFixtureClient {
    WmFixtureClient::connect(&sess.socket_path, with_seat).expect("connect client")
}

#[test]
fn virtual_pointer_global_v2_binds_v1_v2_and_manager_destroy_is_noop() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    assert_eq!(
        a.advertised_global_version("zwlr_virtual_pointer_manager_v1"),
        Some(2),
        "virtual pointer manager must be advertised at version 2"
    );

    let m1 = a.bind_virtual_pointer_manager(1).expect("bind v1 manager");
    let m2 = a.bind_virtual_pointer_manager(2).expect("bind v2 manager");
    a.create_virtual_pointer(m1, 1, false)
        .expect("create v1 pointer");
    a.create_virtual_pointer(m2, 2, false)
        .expect("create v2 pointer");

    a.virtual_pointer_motion_absolute(1, 0, 40, 30, 320, 240)
        .expect("v1 pointer absolute motion");
    a.wait_pointer_enter_count(1, T).expect("v1 pointer enter");
    let enter = a.pointer_enters()[0].clone();
    assert_eq!((enter.x, enter.y), (40.0, 30.0));
    assert_ne!(enter.serial, 0);

    a.virtual_pointer_motion_absolute(2, 0, 80, 60, 320, 240)
        .expect("v2 pointer absolute motion");
    a.wait_pointer_motion_count(1, T)
        .expect("v2 pointer motion");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (80.0, 60.0));
    assert_eq!(pointer_position(&sess), (80, 60));

    // Manager destroy is a valid no-op: existing pointers stay usable.
    a.destroy_virtual_pointer_manager(m1)
        .expect("destroy v1 manager");
    a.destroy_virtual_pointer_manager(m2)
        .expect("destroy v2 manager");
    pump(&mut a);
    assert!(
        a.protocol_error_detail().is_none(),
        "manager destroy must not raise a protocol error"
    );
    a.virtual_pointer_motion_absolute(1, 0, 20, 10, 320, 240)
        .expect("pointer survives manager destroy");
    a.wait_pointer_motion_count(2, T)
        .expect("motion after manager destroy");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (20.0, 10.0));
    assert_eq!(pointer_position(&sess), (20, 10));
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn virtual_pointer_seat_and_output_validation_and_invalid_creation_inert() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let m = a.bind_virtual_pointer_manager(2).expect("bind v2 manager");

    // Null seat, live same-connection seat, null output and live output are
    // all valid creation paths.
    a.create_virtual_pointer(m, 1, false)
        .expect("null seat pointer");
    a.create_virtual_pointer(m, 2, true)
        .expect("live same-connection seat pointer");
    a.bind_output().expect("bind live same-connection output");
    assert!(a.output_id().is_some());
    a.create_virtual_pointer_with_output(m, 3, false, false)
        .expect("v2 null output pointer");
    a.create_virtual_pointer_with_output(m, 4, false, true)
        .expect("v2 live output pointer");
    a.create_virtual_pointer_with_output(m, 5, true, true)
        .expect("v2 live seat and output pointer");

    a.virtual_pointer_motion_absolute(1, 0, 10, 20, 320, 240)
        .expect("null seat absolute");
    a.wait_pointer_enter_count(1, T)
        .expect("enter via null seat");
    let enter = a.pointer_enters()[0].clone();
    assert_eq!((enter.x, enter.y), (10.0, 20.0));

    for (label, x) in [(2usize, 20u32), (3, 30), (4, 40), (5, 50)] {
        a.virtual_pointer_motion_absolute(label, 0, x, 20, 320, 240)
            .expect("move via validated pointer");
        wait_pointer_position(&sess, (x as i32, 20), "validated pointer motion");
    }
    pump(&mut a);
    let motions_before = a.pointer_motions().len();
    assert_eq!(
        motions_before, 4,
        "each validated pointer delivered wl_pointer.motion"
    );

    // A connection with no wl_seat binding creates a valid null-seat pointer
    // and drives the shared authority pointer.
    let mut seatless = start_client(&sess, false);
    let ms = seatless
        .bind_virtual_pointer_manager(2)
        .expect("seatless manager");
    seatless
        .create_virtual_pointer(ms, 1, false)
        .expect("seatless null seat pointer");
    seatless
        .virtual_pointer_motion_absolute(1, 0, 60, 20, 320, 240)
        .expect("seatless motion");
    a.wait_pointer_motion_count(motions_before + 1, T)
        .expect("motion from seatless client pointer");
    assert_eq!(pointer_position(&sess), (60, 20));
    assert!(seatless.protocol_error_detail().is_none());

    // An unbound/foreign or invalid seat or output object id cannot be
    // expressed through the typed API; raw wire injection is rejected by the
    // transport before the manager handler (no pointer object is created, no
    // crash, other clients unaffected).
    let mut bad_seat = start_client(&sess, false);
    let bm = bad_seat
        .bind_virtual_pointer_manager(2)
        .expect("bad seat manager");
    bad_seat
        .pump(Duration::from_millis(20))
        .expect("bad seat pump");
    let new_id = bad_seat.manager_id(bm).expect("manager id") + 1;
    bad_seat
        .send_raw_create_virtual_pointer(bm, 0x00ff_0000, new_id)
        .expect("raw invalid seat create");
    assert!(
        bad_seat.wait_protocol_error(T),
        "invalid seat object id must be rejected by the transport"
    );
    assert_eq!(bad_seat.pointer_motions().len(), 0);
    drop(bad_seat);

    let mut bad_output = start_client(&sess, false);
    let bom = bad_output
        .bind_virtual_pointer_manager(2)
        .expect("bad output manager");
    bad_output
        .pump(Duration::from_millis(20))
        .expect("bad output pump");
    let new_id = bad_output.manager_id(bom).expect("manager id") + 1;
    bad_output
        .send_raw_create_virtual_pointer_with_output(bom, 0, 0x00ff_0000, new_id)
        .expect("raw invalid output create");
    assert!(
        bad_output.wait_protocol_error(T),
        "invalid output object id must be rejected by the transport"
    );
    assert_eq!(bad_output.pointer_motions().len(), 0);
    drop(bad_output);

    // The authority and the valid client pointers remain healthy.
    a.virtual_pointer_motion_absolute(2, 0, 70, 20, 320, 240)
        .expect("valid pointer after invalid creations");
    a.wait_pointer_motion_count(motions_before + 2, T)
        .expect("motion after invalid creations");
    assert_eq!(pointer_position(&sess), (70, 20));
    assert_eq!(sess.status()["phase"], "running");
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn virtual_pointer_absolute_motion_scales_clamps_and_ignores_zero_extent() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let m = a.bind_virtual_pointer_manager(2).expect("bind manager");
    a.create_virtual_pointer(m, 1, false)
        .expect("create pointer");

    // x/x_extent scaling: 40/160 of a 320-wide output maps to x = 80, and
    // 30/120 of a 240-high output maps to y = 60.
    a.virtual_pointer_motion_absolute(1, 0, 40, 30, 160, 120)
        .expect("scaled absolute");
    a.wait_pointer_enter_count(1, T).expect("pointer enter");
    let enter = a.pointer_enters()[0].clone();
    assert_eq!((enter.x, enter.y), (80.0, 60.0));
    assert_eq!(pointer_position(&sess), (80, 60));

    // Same coordinate expressed in the native output extent frame.
    a.virtual_pointer_motion_absolute(1, 0, 20, 10, 320, 240)
        .expect("native absolute");
    a.wait_pointer_motion_count(1, T).expect("pointer motion");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (20.0, 10.0));

    // Out-of-range values clamp into the valid output range.
    a.virtual_pointer_motion_absolute(1, 0, 1000, 1000, 1, 1)
        .expect("oversized absolute");
    wait_pointer_position(&sess, (319, 239), "clamped to output edge");
    pump(&mut a);

    // Zero extents are invalid input: ignored without division or panic.
    a.virtual_pointer_motion_absolute(1, 0, 10, 10, 0, 240)
        .expect("zero x extent");
    a.virtual_pointer_motion_absolute(1, 0, 10, 10, 320, 0)
        .expect("zero y extent");
    pump(&mut a);
    assert_eq!(pointer_position(&sess), (319, 239), "zero extent ignored");
    assert!(a.protocol_error_detail().is_none(), "no protocol error");

    // Integer scaling truncates the mapped coordinate toward zero.
    a.virtual_pointer_motion_absolute(1, 0, 1, 1, 3, 3)
        .expect("fractional absolute");
    wait_pointer_position(&sess, (106, 80), "integer scaled coordinate");
    pump(&mut a);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn virtual_pointer_relative_motion_accumulates_and_clamps() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let m = a.bind_virtual_pointer_manager(2).expect("bind manager");
    a.create_virtual_pointer(m, 1, true)
        .expect("create pointer with seat");

    a.virtual_pointer_motion_absolute(1, 0, 100, 80, 320, 240)
        .expect("seed absolute position");
    a.wait_pointer_enter_count(1, T).expect("pointer enter");
    assert_eq!(pointer_position(&sess), (100, 80));

    a.virtual_pointer_motion(1, 0, 10.0, -20.0)
        .expect("relative motion");
    a.wait_pointer_motion_count(1, T)
        .expect("relative motion event");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (110.0, 60.0));
    assert_eq!(pointer_position(&sess), (110, 60));

    // Fixed-point deltas truncate toward zero (2.5 -> 2).
    a.virtual_pointer_motion(1, 0, 2.5, 2.5)
        .expect("fractional relative motion");
    wait_pointer_position(&sess, (112, 62), "fixed delta truncation");
    pump(&mut a);

    // Clamp at the top-left and bottom-right output edges.
    a.virtual_pointer_motion(1, 0, -1000.0, -1000.0)
        .expect("clamp low");
    wait_pointer_position(&sess, (0, 0), "clamped to top-left");
    a.virtual_pointer_motion(1, 0, 10000.0, 10000.0)
        .expect("clamp high");
    wait_pointer_position(&sess, (319, 239), "clamped to bottom-right");
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn virtual_pointer_button_delivers_events_and_click_focus() {
    let mut sess = start_wm();
    let mut a = start_client(&sess, true);
    a.commit_solid(COL_A, 160, 120, T).expect("a frame");
    wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].tile_w == 320,
        "a full tile",
    );
    let mut b = start_client(&sess, true);
    b.commit_solid(COL_B, 160, 120, T).expect("b frame");
    let layout = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter()
                    .all(|entry| entry.visible && entry.tile_w == 160 && entry.x >= 0)
        },
        "two tiled windows",
    );
    let key_a = layout[0].key();
    let key_b = layout[1].key();
    let id_b = wait_window_id(&sess, &key_b, "b window id");

    // Virtual pointer owned by window client a with a live same-connection seat.
    let m = a.bind_virtual_pointer_manager(2).expect("bind manager");
    a.create_virtual_pointer(m, 1, true)
        .expect("create virtual pointer");

    // Hover over a's tile (20,10): pointer focus lands on a.
    a.virtual_pointer_motion_absolute(1, 0, 20, 10, 320, 240)
        .expect("move over a");
    a.wait_pointer_enter_count(1, T).expect("a pointer enter");
    let enter = a.pointer_enters()[0].clone();
    assert_eq!((enter.x, enter.y), (20.0, 10.0));
    assert_eq!(sess.status()["pointer_focus"], key_a);

    // Explicitly focus b while the pointer stays over a, then click a through
    // the virtual pointer: existing click-focus moves wm focus back to a and
    // delivers real wl_pointer.button pressed/released to a with serials.
    ctl_ok(&sess, &format!("omarchy-focus-window {id_b}"));
    wait_wm_focus(&sess, &key_b, "explicit focus b");
    assert_eq!(sess.status()["pointer_focus"], key_a);

    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Pressed)
        .expect("virtual press");
    a.wait_pointer_button_count(1, T).expect("a press event");
    wait_wm_focus(&sess, &key_a, "click focus a");
    assert_eq!(sess.status()["pointer_buttons"], "1");
    let press = a.pointer_buttons()[0].clone();
    assert_eq!((press.button, press.state), (BTN_LEFT, 1));
    assert_ne!(press.serial, 0, "press serial");
    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Released)
        .expect("virtual release");
    a.wait_pointer_button_count(2, T).expect("a release event");
    assert_eq!(sess.status()["pointer_buttons"], "0");
    let release = a.pointer_buttons()[1].clone();
    assert_eq!((release.button, release.state), (BTN_LEFT, 0));
    assert_ne!(release.serial, 0, "release serial");
    assert_ne!(release.serial, press.serial, "distinct serials");
    b.pump(Duration::from_millis(20)).expect("b pump");
    assert!(
        b.pointer_buttons().is_empty(),
        "unfocused window must not receive the button"
    );

    // Clicking the other real window delivers to b and keeps b focused.
    a.virtual_pointer_motion_absolute(1, 0, 200, 10, 320, 240)
        .expect("move over b");
    b.wait_pointer_enter_count(1, T).expect("b pointer enter");
    let enter = b.pointer_enters()[0].clone();
    assert_eq!((enter.x, enter.y), (40.0, 10.0));
    wait_wm_focus(&sess, &key_b, "hover focus b");
    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Pressed)
        .expect("press on b");
    b.wait_pointer_button_count(1, T).expect("b press event");
    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Released)
        .expect("release on b");
    b.wait_pointer_button_count(2, T).expect("b release event");
    assert_eq!(
        b.pointer_buttons()
            .iter()
            .map(|e| e.state)
            .collect::<Vec<_>>(),
        vec![1, 0]
    );
    assert!(b.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn virtual_pointer_axis_events_accept_metadata_and_reject_invalid_enums() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let m = a.bind_virtual_pointer_manager(2).expect("bind manager");
    a.create_virtual_pointer(m, 1, false)
        .expect("create pointer");
    a.virtual_pointer_motion_absolute(1, 0, 40, 40, 320, 240)
        .expect("focus pointer");
    a.wait_pointer_enter_count(1, T).expect("pointer enter");
    pump(&mut a);
    let frames_before = a.pointer_frames();

    // Vertical and horizontal axis deliver real wl_pointer.axis + frame.
    a.virtual_pointer_axis(1, 100, wl_pointer::Axis::VerticalScroll, 1.5)
        .expect("vertical axis");
    a.wait_pointer_axis_count(1, T)
        .expect("vertical axis event");
    let axis = a.pointer_axes()[0].clone();
    assert_eq!((axis.axis, axis.value), (0, 1.5));
    a.wait_pointer_frame_count(frames_before + 1, T)
        .expect("vertical axis frame");

    a.virtual_pointer_axis(1, 101, wl_pointer::Axis::HorizontalScroll, -2.5)
        .expect("horizontal axis");
    a.wait_pointer_axis_count(2, T)
        .expect("horizontal axis event");
    let axis = a.pointer_axes()[1].clone();
    assert_eq!((axis.axis, axis.value), (1, -2.5));
    a.wait_pointer_frame_count(frames_before + 2, T)
        .expect("horizontal axis frame");

    // axis_source, axis_stop, axis_discrete and frame are accepted without
    // fabricating extra wl_pointer events (Pikes emits only axis + frame).
    let axes_before = a.pointer_axes().len();
    let frames = a.pointer_frames();
    a.virtual_pointer_axis_source(1, wl_pointer::AxisSource::Finger)
        .expect("axis source");
    a.virtual_pointer_axis_stop(1, 102, wl_pointer::Axis::VerticalScroll)
        .expect("axis stop");
    a.virtual_pointer_axis_discrete(1, 103, wl_pointer::Axis::HorizontalScroll, 1.0, 1)
        .expect("axis discrete");
    a.virtual_pointer_frame(1).expect("frame");
    pump(&mut a);
    assert_eq!(a.pointer_axes().len(), axes_before, "no extra axis event");
    assert_eq!(a.pointer_frames(), frames, "no fabricated frame");
    assert!(a.protocol_error_detail().is_none(), "metadata accepted");

    // Out-of-range axis values are ignored by existing axis validation.
    a.virtual_pointer_axis(1, 104, wl_pointer::Axis::VerticalScroll, 100000.0)
        .expect("oversized axis");
    pump(&mut a);
    assert_eq!(
        a.pointer_axes().len(),
        axes_before,
        "oversized axis value ignored"
    );
    assert!(
        a.protocol_error_detail().is_none(),
        "oversized value must not post a protocol error"
    );

    // Unknown button state is ignored without panic or protocol error.
    let pointer = a.virtual_pointer_proxy(1).expect("pointer proxy");
    let sent = a.connection().send_request(
        &pointer,
        zwlr_virtual_pointer_v1::Request::Button {
            time: 105,
            button: BTN_LEFT,
            state: WEnum::Unknown(7),
        },
        None,
    );
    assert!(sent.is_ok(), "raw invalid button state sent");
    a.connection().flush().expect("flush raw button");
    pump(&mut a);
    assert!(
        a.pointer_buttons().is_empty(),
        "invalid button state ignored"
    );
    assert!(a.protocol_error_detail().is_none(), "no protocol error");

    // Invalid axis enum raises invalid_axis (0) on the pointer resource.
    let sent = a.connection().send_request(
        &pointer,
        zwlr_virtual_pointer_v1::Request::Axis {
            time: 106,
            axis: WEnum::Unknown(7),
            value: 1.0,
        },
        None,
    );
    assert!(sent.is_ok(), "raw invalid axis sent");
    a.connection().flush().expect("flush raw axis");
    assert!(
        a.wait_protocol_error(T),
        "invalid axis must raise a protocol error"
    );
    let (code, interface, message) = a.protocol_error_full().expect("error detail");
    assert_eq!(code, 0, "invalid_axis error code: {message}");
    assert_eq!(
        interface, "zwlr_virtual_pointer_v1",
        "error posted on the virtual pointer resource"
    );
    drop(a);

    // Invalid axis source enum raises invalid_axis_source (1).
    let mut b = start_client(&sess, false);
    let mb = b.bind_virtual_pointer_manager(2).expect("bind manager");
    b.create_virtual_pointer(mb, 1, false)
        .expect("create pointer");
    b.pump(Duration::from_millis(20)).expect("b pump");
    let pointer = b.virtual_pointer_proxy(1).expect("pointer proxy");
    let sent = b.connection().send_request(
        &pointer,
        zwlr_virtual_pointer_v1::Request::AxisSource {
            axis_source: WEnum::Unknown(7),
        },
        None,
    );
    assert!(sent.is_ok(), "raw invalid axis source sent");
    b.connection().flush().expect("flush raw axis source");
    assert!(
        b.wait_protocol_error(T),
        "invalid axis source must raise a protocol error"
    );
    let (code, interface, message) = b.protocol_error_full().expect("error detail");
    assert_eq!(code, 1, "invalid_axis_source error code: {message}");
    assert_eq!(interface, "zwlr_virtual_pointer_v1");
    drop(b);

    // axis_stop and axis_discrete validate their axis enum.
    let mut c = start_client(&sess, false);
    let mc = c.bind_virtual_pointer_manager(2).expect("bind manager");
    c.create_virtual_pointer(mc, 1, false)
        .expect("create pointer");
    c.pump(Duration::from_millis(20)).expect("c pump");
    let pointer = c.virtual_pointer_proxy(1).expect("pointer proxy");
    let sent = c.connection().send_request(
        &pointer,
        zwlr_virtual_pointer_v1::Request::AxisStop {
            time: 0,
            axis: WEnum::Unknown(7),
        },
        None,
    );
    assert!(sent.is_ok(), "raw invalid axis stop sent");
    c.connection().flush().expect("flush raw axis stop");
    assert!(c.wait_protocol_error(T), "axis_stop invalid axis error");
    let (code, _, message) = c.protocol_error_full().expect("error detail");
    assert_eq!(code, 0, "axis_stop invalid_axis error code: {message}");
    drop(c);

    let mut d = start_client(&sess, false);
    let md = d.bind_virtual_pointer_manager(2).expect("bind manager");
    d.create_virtual_pointer(md, 1, false)
        .expect("create pointer");
    d.pump(Duration::from_millis(20)).expect("d pump");
    let pointer = d.virtual_pointer_proxy(1).expect("pointer proxy");
    let sent = d.connection().send_request(
        &pointer,
        zwlr_virtual_pointer_v1::Request::AxisDiscrete {
            time: 0,
            axis: WEnum::Unknown(9),
            value: 1.0,
            discrete: 1,
        },
        None,
    );
    assert!(sent.is_ok(), "raw invalid axis discrete sent");
    d.connection().flush().expect("flush raw axis discrete");
    assert!(d.wait_protocol_error(T), "axis_discrete invalid axis error");
    let (code, _, message) = d.protocol_error_full().expect("error detail");
    assert_eq!(code, 0, "axis_discrete invalid_axis error code: {message}");
    drop(d);
    sess.quit();
}

#[test]
fn virtual_pointer_destroy_disconnect_and_bounds() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let ma = a.bind_virtual_pointer_manager(2).expect("bind manager");
    a.create_virtual_pointer(ma, 1, false)
        .expect("create pointer");

    // destroy removes tracking; a recreated pointer on the same connection works.
    a.virtual_pointer_motion_absolute(1, 0, 20, 20, 320, 240)
        .expect("move");
    a.wait_pointer_enter_count(1, T).expect("pointer enter");
    assert_eq!(pointer_position(&sess), (20, 20));
    a.destroy_virtual_pointer(1).expect("destroy pointer");
    pump(&mut a);
    assert!(a.protocol_error_detail().is_none(), "destroy is clean");
    a.create_virtual_pointer(ma, 2, false)
        .expect("recreate pointer");
    a.virtual_pointer_motion_absolute(2, 0, 40, 20, 320, 240)
        .expect("move recreated");
    a.wait_pointer_motion_count(1, T)
        .expect("motion from recreated pointer");
    assert_eq!(pointer_position(&sess), (40, 20));

    // Per-connection bound: client a has 1 live pointer (label 2); create 7
    // more to reach 8, then the 9th creation is inert.
    for label in 3..=9usize {
        a.create_virtual_pointer(ma, label, false)
            .expect("fill per-connection capacity");
    }
    a.create_virtual_pointer(ma, 10, false)
        .expect("over-limit creation returns normally");
    a.virtual_pointer_motion_absolute(9, 0, 50, 20, 320, 240)
        .expect("move via last live pointer");
    a.wait_pointer_motion_count(2, T)
        .expect("motion from last live pointer");
    assert_eq!(pointer_position(&sess), (50, 20));
    a.virtual_pointer_motion_absolute(10, 0, 60, 20, 320, 240)
        .expect("over-limit pointer request");
    pump(&mut a);
    assert_eq!(
        pointer_position(&sess),
        (50, 20),
        "over-limit pointer is inert"
    );
    assert!(a.protocol_error_detail().is_none(), "no protocol error");

    // Freeing a slot allows another creation on the same connection.
    a.destroy_virtual_pointer(2).expect("destroy one pointer");
    a.create_virtual_pointer(ma, 11, false)
        .expect("create after free");
    a.virtual_pointer_motion_absolute(11, 0, 60, 20, 320, 240)
        .expect("move after free");
    a.wait_pointer_motion_count(3, T)
        .expect("motion after freeing a slot");
    assert_eq!(pointer_position(&sess), (60, 20));

    // Session-wide bound: 4 connections x 8 live pointers = 32.
    let mut b = start_client(&sess, false);
    let mb = b.bind_virtual_pointer_manager(2).expect("bind b manager");
    let mut c = start_client(&sess, false);
    let mc = c.bind_virtual_pointer_manager(2).expect("bind c manager");
    let mut d = start_client(&sess, false);
    let md = d.bind_virtual_pointer_manager(2).expect("bind d manager");
    for label in 1..=8usize {
        b.create_virtual_pointer(mb, label, false)
            .expect("fill b capacity");
        c.create_virtual_pointer(mc, label, false)
            .expect("fill c capacity");
        d.create_virtual_pointer(md, label, false)
            .expect("fill d capacity");
    }
    let mut e = start_client(&sess, false);
    let me = e.bind_virtual_pointer_manager(2).expect("bind e manager");
    e.create_virtual_pointer(me, 1, false)
        .expect("session-wide over-limit creation");
    e.virtual_pointer_motion_absolute(1, 0, 70, 20, 320, 240)
        .expect("session-wide over-limit request");
    pump(&mut e);
    assert_eq!(
        pointer_position(&sess),
        (60, 20),
        "session-wide over-limit pointer is inert"
    );
    a.virtual_pointer_motion_absolute(11, 0, 80, 20, 320, 240)
        .expect("live pointer still works at capacity");
    a.wait_pointer_motion_count(4, T)
        .expect("motion at full capacity");
    assert_eq!(pointer_position(&sess), (80, 20));

    // Client disconnect removes that connection's pointers and frees capacity.
    let baseline = active_connections(&sess);
    drop(c);
    wait_active_connections_below(&sess, baseline, "client c disconnect");
    e.create_virtual_pointer(me, 2, false)
        .expect("create after disconnect cleanup");
    e.virtual_pointer_motion_absolute(2, 0, 90, 20, 320, 240)
        .expect("move via freed capacity");
    wait_pointer_position(&sess, (90, 20), "motion via freed capacity");
    assert!(e.protocol_error_detail().is_none(), "no protocol error");
    drop((b, d, e));
    sess.quit();
}

#[test]
fn virtual_pointer_is_fail_closed_while_session_locked() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let m = a.bind_virtual_pointer_manager(2).expect("bind manager");
    a.create_virtual_pointer(m, 1, false)
        .expect("create pointer");
    a.virtual_pointer_motion_absolute(1, 0, 40, 40, 320, 240)
        .expect("focus pointer");
    a.wait_pointer_enter_count(1, T).expect("pointer enter");
    assert_eq!(pointer_position(&sess), (40, 40));

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock");
    lock.lock_and_commit(COL_LOCK, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "locked phase",
    );
    lock.pump(Duration::from_millis(40)).expect("lock pump");
    pump(&mut a);
    let a_enters = a.pointer_enters().len();
    let a_motions = a.pointer_motions().len();
    let a_buttons = a.pointer_buttons().len();
    let a_axes = a.pointer_axes().len();
    let lock_motions = lock.pointer_motions().len();
    let lock_buttons = lock.pointer_buttons().len();
    let lock_axes = lock.pointer_axes().len();

    // Every motion, button and axis request is inert while locked.
    a.virtual_pointer_motion_absolute(1, 0, 100, 80, 320, 240)
        .expect("locked absolute");
    a.virtual_pointer_motion(1, 0, 10.0, 10.0)
        .expect("locked relative");
    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Pressed)
        .expect("locked press");
    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Released)
        .expect("locked release");
    a.virtual_pointer_axis(1, 0, wl_pointer::Axis::VerticalScroll, 1.5)
        .expect("locked axis");
    pump(&mut a);
    lock.pump(Duration::from_millis(40)).expect("lock pump");
    assert_eq!(
        pointer_position(&sess),
        (40, 40),
        "pointer position unchanged while locked"
    );
    assert_eq!(a.pointer_enters().len(), a_enters);
    assert_eq!(a.pointer_motions().len(), a_motions);
    assert_eq!(a.pointer_buttons().len(), a_buttons);
    assert_eq!(a.pointer_axes().len(), a_axes);
    assert_eq!(lock.pointer_motions().len(), lock_motions);
    assert_eq!(lock.pointer_buttons().len(), lock_buttons);
    assert_eq!(lock.pointer_axes().len(), lock_axes);
    assert_eq!(sess.status()["pointer_buttons"], "0");
    assert!(a.protocol_error_detail().is_none(), "no error while locked");
    assert!(
        lock.protocol_error_detail().is_none(),
        "lock client untouched"
    );

    // After unlock the same virtual pointer delivers input again.
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked phase",
    );
    pump(&mut a);
    let enters_after = a.pointer_enters().len();
    let motions_after = a.pointer_motions().len();
    a.virtual_pointer_motion_absolute(1, 0, 100, 80, 320, 240)
        .expect("post-unlock move");
    wait_pointer_position(&sess, (100, 80), "post-unlock pointer move");
    pump(&mut a);
    assert!(
        a.pointer_enters().len() > enters_after || a.pointer_motions().len() > motions_after,
        "event delivered after unlock"
    );
    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Pressed)
        .expect("post-unlock press");
    a.wait_pointer_button_count(1, T)
        .expect("button after unlock");
    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Released)
        .expect("post-unlock release");
    a.wait_pointer_button_count(2, T)
        .expect("release after unlock");
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn virtual_pointer_survives_worker_replacement() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let m = a.bind_virtual_pointer_manager(2).expect("bind manager");
    a.create_virtual_pointer(m, 1, true)
        .expect("create pointer with seat");
    a.virtual_pointer_motion_absolute(1, 0, 30, 30, 320, 240)
        .expect("move before worker kill");
    a.wait_pointer_enter_count(1, T)
        .expect("pointer enter before kill");

    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    pump(&mut a);
    assert!(
        a.protocol_error_detail().is_none(),
        "client connection survived worker replacement"
    );

    // The authority-owned virtual pointer object remains usable and delivers
    // real input on the recovered presentation epoch.
    a.virtual_pointer_motion_absolute(1, 0, 100, 80, 320, 240)
        .expect("move after recovery");
    a.wait_pointer_motion_count(1, T)
        .expect("motion after recovery");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (100.0, 80.0));
    assert_eq!(pointer_position(&sess), (100, 80));
    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Pressed)
        .expect("press after recovery");
    a.wait_pointer_button_count(1, T)
        .expect("button press after recovery");
    assert_eq!(a.pointer_buttons()[0].state, 1);
    a.virtual_pointer_button(1, 0, BTN_LEFT, wl_pointer::ButtonState::Released)
        .expect("release after recovery");
    a.wait_pointer_button_count(2, T)
        .expect("button release after recovery");
    assert_eq!(a.pointer_buttons()[1].state, 0);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}
