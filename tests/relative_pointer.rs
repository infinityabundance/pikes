//! Default-suite tests for bounded real
//! `zwp_relative_pointer_manager_v1` (v1) authority support: global version,
//! manager/relative-pointer lifecycle, exact relative motion deltas and
//! unaccelerated equality, monotonic microsecond timestamps, focus-only
//! delivery across two clients, focus loss/re-entry, compositor warp
//! suppression, manager destroy persistence, resource destroy, pointer-release
//! inertness and disconnect cleanup.

mod common;

use std::time::Duration;

use common::{parse_wm_layout, FixtureRegionRect, SessionProc, WmFixtureClient, WmLayoutEntry};

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];

fn start_session(wm: bool) -> SessionProc {
    let sess = if wm {
        SessionProc::launch_wm(1000, 3000, None)
    } else {
        SessionProc::launch(1000, 3000, None)
    };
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

fn map_window(sess: &SessionProc, color: [u8; 4]) -> WmFixtureClient {
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client
        .commit_solid(color, 160, 120, T)
        .expect("commit window");
    client
}

fn map_window_region(
    sess: &SessionProc,
    color: [u8; 4],
    region: FixtureRegionRect,
) -> WmFixtureClient {
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client
        .set_input_region(&[region])
        .expect("set input region");
    client
        .commit_solid(color, 160, 120, T)
        .expect("commit window");
    client
}

fn pump(client: &mut WmFixtureClient) {
    client.pump(Duration::from_millis(30)).expect("client pump");
}

fn wait_layout(sess: &SessionProc, count: usize, what: &str) -> Vec<WmLayoutEntry> {
    let deadline = std::time::Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if layout.len() == count {
            return layout;
        }
        if std::time::Instant::now() >= deadline {
            panic!("timeout waiting for wm layout: {what}; status={status:?}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn relative_pointer_advertises_v1_and_manager_destroy_keeps_relative_valid() {
    let mut sess = start_session(false);
    let mut a = map_window(&sess, COL_A);
    assert_eq!(
        a.advertised_global_version("zwp_relative_pointer_manager_v1"),
        Some(1),
        "relative pointer manager must be advertised at version 1"
    );
    let manager = a.bind_relative_pointer_manager().expect("bind manager");
    a.get_relative_pointer(manager, 1)
        .expect("get relative pointer");
    sess.wait_status(
        |s| s.get("relative_pointers").map(String::as_str) == Some("1"),
        T,
        "one live relative pointer",
    );

    ctl_ok(&sess, "synthetic-pointer-move 10 20");
    a.wait_pointer_enter_count(1, T).expect("pointer enter");
    a.wait_relative_motion_count(1, 1, T)
        .expect("initial relative motion");
    let first = a.relative_motions(1)[0].clone();
    assert_eq!(
        (first.dx, first.dy, first.dx_unaccel, first.dy_unaccel),
        (11.0, 21.0, 11.0, 21.0),
        "initial motion delta is measured from the session pointer origin"
    );
    assert_ne!(first.utime(), 0, "relative timestamp must be nonzero");

    // Manager destroy is a valid no-op: the existing relative pointer stays
    // valid and continues to receive events.
    a.destroy_relative_pointer_manager(manager)
        .expect("destroy manager");
    ctl_ok(&sess, "synthetic-pointer-move 40 65");
    a.wait_relative_motion_count(1, 2, T)
        .expect("motion after manager destroy");
    let event = a.relative_motions(1)[1].clone();
    assert_eq!(
        (event.dx, event.dy, event.dx_unaccel, event.dy_unaccel),
        (30.0, 45.0, 30.0, 45.0)
    );
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn relative_pointer_exact_deltas_accumulate_and_timestamps_advance() {
    let mut sess = start_session(false);
    let mut a = map_window(&sess, COL_A);
    let manager = a.bind_relative_pointer_manager().expect("bind manager");
    a.get_relative_pointer(manager, 1)
        .expect("get relative pointer");

    ctl_ok(&sess, "synthetic-pointer-move 10 20");
    a.wait_pointer_enter_count(1, T).expect("pointer enter");
    pump(&mut a);
    let baseline = a.relative_motions(1).len();

    let moves = [
        ((40, 65), (30.0, 45.0)),
        ((50, 70), (10.0, 5.0)),
        ((120, 110), (70.0, 40.0)),
    ];
    for (index, ((x, y), (dx, dy))) in moves.into_iter().enumerate() {
        std::thread::sleep(Duration::from_millis(2));
        ctl_ok(&sess, &format!("synthetic-pointer-move {x} {y}"));
        a.wait_relative_motion_count(1, baseline + index + 1, T)
            .expect("relative motion");
        let event = a
            .relative_motions(1)
            .last()
            .cloned()
            .expect("relative motion record");
        assert_eq!(
            (event.dx, event.dy, event.dx_unaccel, event.dy_unaccel),
            (dx, dy, dx, dy),
            "move {x},{y} exact unclipped delta"
        );
        assert!(
            event.utime() > 0 && event.utime() < 1_000_000_000_000,
            "monotonic session microseconds, not wall-clock epoch: {}",
            event.utime()
        );
    }
    let events = a.relative_motions(1);
    let tail = &events[events.len() - moves.len()..];
    for pair in tail.windows(2) {
        assert!(
            pair[1].utime() >= pair[0].utime(),
            "timestamps must be monotonically non-decreasing"
        );
        assert!(
            pair[1].utime() > pair[0].utime(),
            "distinct moves must advance microsecond timestamps: {} -> {}",
            pair[0].utime(),
            pair[1].utime()
        );
    }
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn relative_pointer_only_focused_client_and_resumes_on_reenter() {
    let mut sess = start_session(false);
    let mut a = map_window_region(&sess, COL_A, FixtureRegionRect::add(0, 0, 80, 120));
    let mut b = map_window_region(&sess, COL_B, FixtureRegionRect::add(80, 0, 80, 120));
    let manager_a = a.bind_relative_pointer_manager().expect("a manager");
    a.get_relative_pointer(manager_a, 1)
        .expect("a relative pointer");
    let manager_b = b.bind_relative_pointer_manager().expect("b manager");
    b.get_relative_pointer(manager_b, 1)
        .expect("b relative pointer");

    // Left half is A's input region (B on top excludes it).
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    a.wait_pointer_enter_count(1, T).expect("a enter");
    a.wait_relative_motion_count(1, 1, T).expect("a motion");
    pump(&mut b);
    assert!(
        b.relative_motions(1).is_empty(),
        "unfocused b must not receive a's relative motion"
    );
    let a_before = a.relative_motions(1).len();
    let b_before = b.relative_motions(1).len();
    assert_eq!((a_before, b_before), (1, 0));

    // Move over B: focus transfers and only post-move focused B receives the
    // full delta (80, 0); A receives no relative event for the focus loss.
    ctl_ok(&sess, "synthetic-pointer-move 100 20");
    b.wait_pointer_enter_count(1, T).expect("b enter");
    b.wait_relative_motion_count(1, 1, T).expect("b motion");
    pump(&mut a);
    let b_event = b.relative_motions(1)[0].clone();
    assert_eq!(
        (
            b_event.dx,
            b_event.dy,
            b_event.dx_unaccel,
            b_event.dy_unaccel
        ),
        (80.0, 0.0, 80.0, 0.0)
    );
    assert_eq!(
        a.relative_motions(1).len(),
        a_before,
        "a must not receive relative motion while unfocused"
    );

    // Motion within focused B reaches only B.
    ctl_ok(&sess, "synthetic-pointer-move 110 30");
    b.wait_relative_motion_count(1, 2, T)
        .expect("b second motion");
    pump(&mut a);
    let b_event = b.relative_motions(1)[1].clone();
    assert_eq!((b_event.dx, b_event.dy), (10.0, 10.0));
    assert_eq!(a.relative_motions(1).len(), a_before);

    // Moving off both surfaces to empty output emits nothing to either client.
    ctl_ok(&sess, "synthetic-pointer-move 200 200");
    sess.wait_status(
        |s| s.get("pointer_focus").map(String::as_str) == Some("-"),
        T,
        "pointer focus cleared",
    );
    pump(&mut a);
    pump(&mut b);
    assert_eq!(a.relative_motions(1).len(), a_before);
    assert_eq!(b.relative_motions(1).len(), 2);

    // Re-entering A resumes relative motion with the full delta from the last
    // pointer position; B stays silent.
    ctl_ok(&sess, "synthetic-pointer-move 30 40");
    a.wait_pointer_enter_count(2, T).expect("a re-enter");
    a.wait_relative_motion_count(1, a_before + 1, T)
        .expect("a resumed motion");
    pump(&mut b);
    let resumed = a.relative_motions(1).last().cloned().expect("a event");
    assert_eq!(
        (
            resumed.dx,
            resumed.dy,
            resumed.dx_unaccel,
            resumed.dy_unaccel
        ),
        (-170.0, -160.0, -170.0, -160.0)
    );
    assert_eq!(b.relative_motions(1).len(), 2);
    assert!(a.protocol_error_detail().is_none());
    assert!(b.protocol_error_detail().is_none());
    sess.quit();
}

#[test]
fn relative_pointer_destroy_and_disconnect_cleanup() {
    let mut sess = start_session(false);
    let mut a = map_window(&sess, COL_A);
    let manager = a.bind_relative_pointer_manager().expect("bind manager");
    a.get_relative_pointer(manager, 1)
        .expect("get relative pointer");
    ctl_ok(&sess, "synthetic-pointer-move 10 20");
    a.wait_relative_motion_count(1, 1, T)
        .expect("relative motion");
    let count = a.relative_motions(1).len();

    a.destroy_relative_pointer(1)
        .expect("destroy relative pointer");
    sess.wait_status(
        |s| s.get("relative_pointers").map(String::as_str) == Some("0"),
        T,
        "relative pointer destroyed",
    );
    ctl_ok(&sess, "synthetic-pointer-move 30 40");
    pump(&mut a);
    assert_eq!(
        a.relative_motions(1).len(),
        count,
        "destroyed relative pointer must not receive further events"
    );
    assert!(a.protocol_error_detail().is_none());

    // A fresh relative pointer on a new manager is cleaned up on disconnect.
    let manager = a.bind_relative_pointer_manager().expect("second manager");
    a.get_relative_pointer(manager, 2)
        .expect("second relative pointer");
    ctl_ok(&sess, "synthetic-pointer-move 50 60");
    a.wait_relative_motion_count(2, 1, T)
        .expect("second relative pointer motion");
    sess.wait_status(
        |s| s.get("relative_pointers").map(String::as_str) == Some("1"),
        T,
        "one live relative pointer before disconnect",
    );
    drop(a);
    sess.wait_status(
        |s| {
            s.get("relative_pointers").map(String::as_str) == Some("0")
                && s.get("active_connections").map(String::as_str) == Some("0")
        },
        T,
        "disconnect cleans relative pointer",
    );

    // The authority remains usable for another client.
    let mut b = map_window(&sess, COL_B);
    let manager = b.bind_relative_pointer_manager().expect("b manager");
    b.get_relative_pointer(manager, 1)
        .expect("b relative pointer");
    ctl_ok(&sess, "synthetic-pointer-move 70 80");
    b.wait_relative_motion_count(1, 1, T)
        .expect("b relative motion");
    assert!(b.protocol_error_detail().is_none());
    sess.quit();
}

#[test]
fn relative_pointer_pointer_release_leaves_relative_pointer_inert() {
    let mut sess = start_session(false);
    let mut a = map_window(&sess, COL_A);
    let manager = a.bind_relative_pointer_manager().expect("bind manager");
    a.get_relative_pointer(manager, 1)
        .expect("get relative pointer");
    ctl_ok(&sess, "synthetic-pointer-move 10 20");
    a.wait_relative_motion_count(1, 1, T)
        .expect("relative motion");
    let count = a.relative_motions(1).len();

    a.release_pointer().expect("release wl_pointer");
    sess.wait_status(
        |s| s.get("seat_pointer_objects").map(String::as_str) == Some("0"),
        T,
        "pointer object released",
    );
    ctl_ok(&sess, "synthetic-pointer-move 30 40");
    pump(&mut a);
    assert_eq!(
        a.relative_motions(1).len(),
        count,
        "relative pointer associated with a released wl_pointer is inert"
    );
    a.destroy_relative_pointer(1)
        .expect("destroy inert relative pointer");
    sess.wait_status(
        |s| s.get("relative_pointers").map(String::as_str) == Some("0"),
        T,
        "inert relative pointer destroyed",
    );
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn relative_pointer_compositor_warp_emits_no_relative_motion() {
    let mut sess = start_session(true);
    let mut a = map_window(&sess, COL_A);
    let layout = wait_layout(&sess, 1, "one tiled window");
    let tile = &layout[0];
    let x = tile.x + 10;
    let y = tile.y + 10;
    let manager = a.bind_relative_pointer_manager().expect("bind manager");
    a.get_relative_pointer(manager, 1)
        .expect("get relative pointer");

    let reply = ctl_ok(&sess, &format!("omarchy-pointer-warp {x} {y}"));
    assert!(reply.contains("wm-pointer-warp"), "warp reply: {reply}");
    a.wait_pointer_enter_count(1, T).expect("pointer enter");
    pump(&mut a);
    assert!(
        a.relative_motions(1).is_empty(),
        "compositor warp must not emit relative motion"
    );

    // Genuine pointer motion from the warped position still reaches it.
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-move {} {}", x + 10, y + 5),
    );
    a.wait_relative_motion_count(1, 1, T)
        .expect("genuine motion after warp");
    let event = a.relative_motions(1)[0].clone();
    assert_eq!(
        (event.dx, event.dy, event.dx_unaccel, event.dy_unaccel),
        (10.0, 5.0, 10.0, 5.0)
    );
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}
