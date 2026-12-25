//! Executable M1 headless seat/input court.
//!
//! Scope: one real Wayland client connection with `wl_seat` v5, keyboard and
//! pointer objects, SHM xdg_toplevel frames, and authority-injected synthetic
//! input through the private `ctl.sock` hook. This is headless synthetic input
//! evidence only: no physical devices, `/dev/input`, libinput, evdev, logind,
//! seatd/libseat, lock state, or nested/physical presentation are exercised.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{FixtureClient, SessionProc};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
/// Deterministic bound for a synthetic control-socket injection response while
/// the presentation worker is stalled or dead. The control client itself uses a
/// 5 s read timeout; a blocked authority path would exceed this bound.
const INJECT_BOUND: Duration = Duration::from_secs(2);
const KEY_A: u32 = 30;
const KEY_S: u32 = 31;
const BTN_LEFT: u32 = 272;

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn timed_ctl_ok(sess: &SessionProc, command: &str) -> Duration {
    let started = Instant::now();
    let response = ctl_ok(sess, command);
    let elapsed = started.elapsed();
    assert!(
        elapsed < INJECT_BOUND,
        "ctl {command:?} took {elapsed:?} (bound {INJECT_BOUND:?}): {response}"
    );
    elapsed
}

fn release_from_marker(marker: &std::path::Path) {
    let mut path = marker.as_os_str().to_os_string();
    path.push(".release");
    fs::write(PathBuf::from(path), b"go\n").expect("write fault release");
}

fn connect_seat(sess: &SessionProc) -> FixtureClient {
    let mut client =
        FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("connect with wl_seat");
    client.wait_seat_capabilities(T).expect("seat capabilities");
    client.wait_keymap_count(1, T).expect("keymap event");
    client
}

#[test]
fn seat_keyboard_pointer_and_synthetic_input_court() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat(&sess);
    client.wait_repeat_info(T).expect("repeat_info");

    assert_eq!(
        client.seat_capabilities(),
        Some(3),
        "seat must advertise pointer (1) + keyboard (2) and omit touch (4)"
    );
    assert_eq!(client.seat_name(), Some("pikes-seat0"));
    let keymap = &client.keymaps()[0];
    assert_eq!(keymap.format, 1, "XKB_V1 keymap format");
    assert_eq!(
        keymap.size as usize,
        keymap.bytes.len(),
        "keymap size matches fd contents"
    );
    assert_eq!(keymap.bytes.last(), Some(&0), "keymap is NUL terminated");
    assert!(
        keymap.bytes.starts_with(b"xkb_keymap"),
        "keymap text is an XKB keymap"
    );
    assert_eq!(client.repeat_info(), Some((25, 600)), "repeat info");
    assert!(
        client.keyboard_enters().is_empty(),
        "no keyboard focus before a toplevel maps"
    );
    assert!(
        client.pointer_enters().is_empty(),
        "pointer starts outside the output"
    );

    // Map frame A: the authority focuses the newly mapped toplevel and sends
    // keyboard enter followed by modifiers.
    client.commit_frame(1, T).expect("commit frame A");
    sess.wait_output(1, 1, T);
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard enter");
    client.wait_modifier_count(1, T).expect("initial modifiers");
    let enter = client.keyboard_enters()[0].clone();
    assert_eq!(enter.surface_id, client.surface_id());
    assert_ne!(enter.serial, 0);
    assert!(enter.keys.is_empty(), "no keys down on entry");
    let modifiers = client.modifier_events()[0].clone();
    assert_ne!(modifiers.serial, 0);
    assert_eq!(
        (
            modifiers.depressed,
            modifiers.latched,
            modifiers.locked,
            modifiers.group
        ),
        (0, 0, 0, 0)
    );
    let status = sess.status();
    assert_eq!(status["keys_down"], "0");
    assert_ne!(status["keyboard_focus"], "-");

    // Synthetic keyboard press/modifiers/duplicate/release.
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    client.wait_key_count(1, T).expect("key press event");
    let key = client.key_events()[0].clone();
    assert_eq!((key.key, key.state), (KEY_A, 1));
    assert_ne!(key.serial, 0);
    ctl_ok(&sess, "synthetic-modifiers 1 2 0 0");
    client.wait_modifier_count(2, T).expect("modifiers event");
    let modifiers = client.modifier_events()[1].clone();
    assert_ne!(modifiers.serial, 0);
    assert_eq!(
        (
            modifiers.depressed,
            modifiers.latched,
            modifiers.locked,
            modifiers.group
        ),
        (1, 2, 0, 0)
    );
    let duplicate = ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    assert!(
        duplicate.contains("duplicate"),
        "duplicate press must not emit an event: {duplicate}"
    );
    client.pump(Duration::from_millis(30)).expect("pump");
    assert_eq!(client.key_events().len(), 1, "duplicate press event");
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    client.wait_key_count(2, T).expect("key release event");
    let release = client.key_events()[1].clone();
    assert_eq!((release.key, release.state), (KEY_A, 0));
    assert!(release.serial > key.serial, "serials increase");
    let status = sess.status();
    assert_eq!(status["modifiers"], "1:2:0:0");
    assert_eq!(status["keys_down"], "0");
    assert_eq!(status["synthetic_input_rejected"], "0");
    assert!(
        sess.ctl("synthetic-key 999999 pressed").starts_with("err"),
        "out-of-range keycode rejected"
    );
    assert!(
        sess.ctl("synthetic-pointer-axis 2 1.0").starts_with("err"),
        "unknown axis rejected"
    );
    let rejected = sess.status()["synthetic_input_rejected"]
        .parse::<u64>()
        .expect("rejected counter");
    assert_eq!(rejected, 2);

    // Pointer motion enters the mapped surface and emits frame (v5).
    ctl_ok(&sess, "synthetic-pointer-move 10 20");
    client
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter");
    client.wait_pointer_frame_count(1, T).expect("frame enter");
    let pointer_enter = client.pointer_enters()[0].clone();
    assert_eq!(pointer_enter.surface_id, client.surface_id());
    assert_ne!(pointer_enter.serial, 0);
    assert_eq!((pointer_enter.x, pointer_enter.y), (10.0, 20.0));
    let status = sess.status();
    assert_ne!(status["pointer_focus"], "-");
    assert_eq!(
        (status["pointer_x"].as_str(), status["pointer_y"].as_str()),
        ("10", "20")
    );

    ctl_ok(&sess, "synthetic-pointer-move 30 40");
    client
        .wait_pointer_motion_count(1, T)
        .expect("pointer motion");
    client.wait_pointer_frame_count(2, T).expect("frame motion");
    let motion = client.pointer_motions()[0].clone();
    assert_eq!((motion.x, motion.y), (30.0, 40.0));
    assert_eq!(client.pointer_enters().len(), 1);

    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    client
        .wait_pointer_button_count(1, T)
        .expect("button press");
    client
        .wait_pointer_frame_count(3, T)
        .expect("frame button press");
    let press = client.pointer_buttons()[0].clone();
    assert_eq!((press.button, press.state), (BTN_LEFT, 1));
    assert_ne!(press.serial, 0);
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    client
        .wait_pointer_button_count(2, T)
        .expect("button release");
    client
        .wait_pointer_frame_count(4, T)
        .expect("frame button release");
    assert_eq!(client.pointer_buttons()[1].state, 0);

    ctl_ok(&sess, "synthetic-pointer-axis 0 1.5");
    client.wait_pointer_axis_count(1, T).expect("axis event");
    client.wait_pointer_frame_count(5, T).expect("frame axis");
    let axis = client.pointer_axes()[0].clone();
    assert_eq!(axis.axis, 0);
    assert_eq!(axis.value, 1.5);

    ctl_ok(&sess, "synthetic-pointer-move 500 10");
    client
        .wait_pointer_leave_count(1, T)
        .expect("pointer leave");
    client.wait_pointer_frame_count(6, T).expect("frame leave");
    let leave = client.pointer_leaves()[0].clone();
    assert_eq!(leave.surface_id, client.surface_id());
    assert_ne!(leave.serial, 0);
    assert_eq!(sess.status()["pointer_focus"], "-");

    // Second client maps a toplevel on top: keyboard focus moves with leave
    // before enter; pointer hit-testing selects the topmost SurfaceKey.
    let mut second = connect_seat(&sess);
    second.commit_frame(2, T).expect("second frame");
    sess.wait_output(1, 2, T);
    client
        .wait_keyboard_leave_count(1, T)
        .expect("first client keyboard leave");
    second
        .wait_keyboard_enter_count(1, T)
        .expect("second client keyboard enter");
    second.wait_modifier_count(1, T).expect("second modifiers");
    assert_eq!(client.keyboard_leaves()[0].surface_id, client.surface_id());
    assert_eq!(second.keyboard_enters()[0].surface_id, second.surface_id());

    ctl_ok(&sess, "synthetic-pointer-move 20 30");
    second
        .wait_pointer_enter_count(1, T)
        .expect("second pointer enter");
    second.wait_pointer_frame_count(1, T).expect("second frame");
    let second_enter = second.pointer_enters()[0].clone();
    assert_eq!(second_enter.surface_id, second.surface_id());
    assert_eq!((second_enter.x, second_enter.y), (20.0, 30.0));
    assert_eq!(client.pointer_enters().len(), 1);

    // Destroying the topmost toplevel returns keyboard and pointer focus to
    // the remaining mapped toplevel and reveals frame A at the output.
    second.destroy_surface().expect("destroy second surface");
    sess.wait_output(1, 1, T);
    client
        .wait_keyboard_enter_count(2, T)
        .expect("keyboard focus falls back");
    client
        .wait_pointer_enter_count(2, T)
        .expect("pointer focus falls back");
    second
        .wait_keyboard_leave_count(1, T)
        .expect("destroyed toplevel keyboard leave");
    second
        .wait_pointer_leave_count(1, T)
        .expect("destroyed toplevel pointer leave");
    assert_eq!(client.keyboard_enters()[1].surface_id, client.surface_id());
    let fallback_enter = client.pointer_enters()[1].clone();
    assert_eq!(fallback_enter.surface_id, client.surface_id());
    assert_eq!((fallback_enter.x, fallback_enter.y), (20.0, 30.0));
    sess.wait_status(
        |s| s["pending_removes"] == "0" && s["in_flight"] == "0",
        T,
        "removal acknowledged",
    );
    let status = sess.status();
    assert_eq!(status["accepted_connections"], "2");
    assert_eq!(status["active_connections"], "2");
    assert_eq!(status["stale_rejected"], "0");
    assert_eq!(status["duplicates_ignored"], "0");
    assert_eq!(status["synthetic_input_events"], "10");
    sess.quit();
}

#[test]
fn seat_client_disconnect_cleans_focus_and_seat_resources() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = connect_seat(&sess);
    a.commit_frame(1, T).expect("a frame 1");
    sess.wait_output(1, 1, T);
    a.wait_keyboard_enter_count(1, T).expect("a enter");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    a.wait_pointer_enter_count(1, T).expect("a pointer enter");

    let mut b = connect_seat(&sess);
    b.commit_frame(5, T).expect("b frame 5");
    sess.wait_output(1, 5, T);
    b.wait_keyboard_enter_count(1, T).expect("b enter");
    b.wait_modifier_count(1, T).expect("b modifiers");
    sess.wait_status(
        |s| {
            s["active_connections"] == "2"
                && s["seat_objects"] == "2"
                && s["seat_keyboard_objects"] == "2"
                && s["seat_pointer_objects"] == "2"
        },
        T,
        "two seat-bound clients tracked",
    );
    let focused = sess.status();
    assert_ne!(focused["keyboard_focus"], "-");
    assert_ne!(focused["pointer_focus"], "-");
    let focus_before = (
        focused["keyboard_focus"].clone(),
        focused["pointer_focus"].clone(),
    );

    // Disconnect the unfocused first client; focus and the second client stay.
    drop(a);
    let after_a = sess.wait_status(
        |s| {
            s["active_connections"] == "1"
                && s["seat_objects"] == "1"
                && s["seat_keyboard_objects"] == "1"
                && s["seat_pointer_objects"] == "1"
        },
        T,
        "first client seat resources retired",
    );
    assert_eq!(after_a["accepted_connections"], "2");
    assert_eq!(after_a["keyboard_focus"], focus_before.0);
    assert_eq!(after_a["pointer_focus"], focus_before.1);
    assert_eq!(after_a["active_connection_ids"].split(',').count(), 1);

    // Disconnecting the focused client clears focus and all seat objects.
    drop(b);
    let after_b = sess.wait_status(
        |s| {
            s["active_connections"] == "0"
                && s["seat_objects"] == "0"
                && s["seat_keyboard_objects"] == "0"
                && s["seat_pointer_objects"] == "0"
        },
        T,
        "all clients disconnected",
    );
    assert_eq!(after_b["keyboard_focus"], "-");
    assert_eq!(after_b["pointer_focus"], "-");
    assert_eq!(after_b["accepted_connections"], "2");
    assert_eq!(after_b["keys_down"], "0");
    assert_eq!(after_b["pointer_buttons"], "0");

    // A fresh connection still binds the seat and receives input after cleanup.
    let mut c = connect_seat(&sess);
    c.commit_frame(7, T).expect("c frame 7");
    sess.wait_output(1, 7, T);
    c.wait_keyboard_enter_count(1, T).expect("c enter");
    ctl_ok(&sess, &format!("synthetic-key {KEY_S} pressed"));
    c.wait_key_count(1, T).expect("c key");
    assert_eq!(c.key_events()[0].key, KEY_S);
    let status = sess.status();
    assert_eq!(status["accepted_connections"], "3");
    assert_eq!(status["active_connections"], "1");
    sess.quit();
}

#[test]
fn seat_focus_and_synthetic_input_survive_worker_replacement() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat(&sess);
    client.commit_frame(1, T).expect("commit frame A");
    sess.wait_output(1, 1, T);
    client.wait_keyboard_enter_count(1, T).expect("enter");
    client.wait_modifier_count(1, T).expect("modifiers");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    client
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter");
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    client.wait_key_count(1, T).expect("key press");

    // Overwrite released SHM without committing: restoration must still show A.
    client
        .overwrite_backing_without_commit(99)
        .expect("overwrite released backing");

    let before = sess.status();
    assert_eq!(before["accepted_connections"], "1");
    assert_eq!(before["active_connections"], "1");
    let connection_ids = before["active_connection_ids"].clone();
    let keyboard_focus = before["keyboard_focus"].clone();
    let pointer_focus = before["pointer_focus"].clone();
    let surface_id = client.surface_id();
    assert_ne!(keyboard_focus, "-");
    assert_ne!(pointer_focus, "-");

    // Hold the replacement worker before it reports Ready (phase recovering).
    let epoch0 = sess.epoch();
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    sess.wait_status(
        |s| {
            s["phase"] == "recovering"
                && s["epoch"].parse::<u64>().unwrap_or(0) > epoch0
                && s["accepted_connections"] == "1"
        },
        T,
        "recovering with replacement worker held",
    );

    // Synthetic input during recovery is dispatched by the authority without
    // waiting for the worker.
    timed_ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    client
        .wait_key_count(2, T)
        .expect("release during recovery");
    assert_eq!(client.key_events()[1].state, 0);
    timed_ctl_ok(&sess, "synthetic-pointer-move 40 50");
    client
        .wait_pointer_motion_count(1, T)
        .expect("motion during recovery");
    let between = sess.status();
    assert_eq!(between["phase"], "recovering");
    assert_eq!(between["accepted_connections"], "1");
    assert_eq!(between["active_connection_ids"], connection_ids);
    assert_eq!(between["keyboard_focus"], keyboard_focus);
    assert_eq!(between["pointer_focus"], pointer_focus);
    assert_eq!(
        (between["pointer_x"].as_str(), between["pointer_y"].as_str()),
        ("40", "50")
    );

    // Release the worker barrier; restored output is frame A from the authority
    // snapshot (not the overwritten client backing).
    release_from_marker(&marker);
    let epoch1 = epoch0 + 1;
    sess.wait_epoch_running(epoch1, T);
    let (hdr, _) = sess.wait_output(epoch1, 1, T);
    assert_eq!(hdr.epoch, epoch1);
    let recovered = sess.status();
    assert_eq!(recovered["accepted_connections"], "1");
    assert_eq!(recovered["active_connections"], "1");
    assert_eq!(recovered["active_connection_ids"], connection_ids);
    assert_eq!(recovered["keyboard_focus"], keyboard_focus);
    assert_eq!(recovered["pointer_focus"], pointer_focus);

    // Input after recovery reaches the same connection; focus still targets the
    // original surface; a distinct frame B commits and presents legally.
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    client.wait_key_count(3, T).expect("key after recovery");
    assert_eq!(client.key_events()[2].key, KEY_A);
    assert_eq!(client.key_events()[2].state, 1);
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    client.wait_key_count(4, T).expect("release after recovery");
    ctl_ok(&sess, "synthetic-pointer-move 60 70");
    client
        .wait_pointer_motion_count(2, T)
        .expect("motion after recovery");
    assert_eq!(
        client.keyboard_enters().last().unwrap().surface_id,
        surface_id
    );

    client.commit_frame(2, T).expect("commit frame B");
    sess.wait_output(epoch1, 2, T);
    let status = sess.status();
    assert_eq!(status["accepted_connections"], "1");
    assert_eq!(status["active_connection_ids"], connection_ids);
    assert_eq!(status["keyboard_focus"], keyboard_focus);
    assert_eq!(status["pointer_focus"], pointer_focus);
    assert_eq!(status["stale_rejected"], "0");
    assert_eq!(status["duplicates_ignored"], "0");
    assert_eq!(status["in_flight"], "0");
    assert_eq!(status["pending_callbacks"], "0");
    sess.quit();
}

#[test]
fn input_dispatch_is_bounded_while_worker_stalled_or_killed() {
    let mut sess = SessionProc::launch(1500, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat(&sess);
    client.commit_frame(1, T).expect("commit frame A");
    sess.wait_output(1, 1, T);
    client.wait_keyboard_enter_count(1, T).expect("enter");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    client
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter");
    let before = sess.status();
    let connection_ids = before["active_connection_ids"].clone();
    let keyboard_focus = before["keyboard_focus"].clone();
    let pointer_focus = before["pointer_focus"].clone();

    // Replace the worker with one armed to pause at the next Present.
    let epoch0 = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    let epoch1 = epoch0 + 1;
    sess.wait_epoch_running(epoch1, T);
    sess.wait_output(epoch1, 1, T);

    // Commit frame B; the worker stalls at Recv and holds the submission.
    let seq_b = client.begin_frame(2).expect("begin frame B");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "worker did not stall at recv_pause");

    // Input injected while the worker is stalled completes within the bound
    // and reaches the original client while the worker marker is still held.
    timed_ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    client.wait_key_count(1, T).expect("key while stalled");
    assert_eq!(client.key_events()[0].key, KEY_A);
    timed_ctl_ok(&sess, "synthetic-pointer-move 20 30");
    client
        .wait_pointer_motion_count(1, T)
        .expect("motion while stalled");
    assert!(marker.exists(), "worker stall marker disappeared");
    let stalled = sess.status();
    assert_eq!(stalled["keyboard_focus"], keyboard_focus);
    assert_eq!(stalled["pointer_focus"], pointer_focus);
    assert_eq!(stalled["accepted_connections"], "1");

    // Kill the stalled worker and inject immediately: the authority control and
    // input paths stay responsive across the failure/recovery transition.
    sess.kill_worker(Signal::KILL);
    timed_ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    client.wait_key_count(2, T).expect("release across kill");
    assert_eq!(client.key_events()[1].state, 0);
    let after_kill = sess.status();
    assert_eq!(after_kill["accepted_connections"], "1");
    assert_eq!(after_kill["active_connection_ids"], connection_ids);
    assert_eq!(after_kill["keyboard_focus"], keyboard_focus);
    assert_eq!(after_kill["pointer_focus"], pointer_focus);

    // Replacement worker restores committed frame B; callbacks/releases are
    // legal once and input continues to reach the same connection.
    let epoch2 = epoch0 + 2;
    sess.wait_epoch_running(epoch2, T);
    sess.wait_output(epoch2, 2, T);
    client.wait_callback(seq_b, T).expect("callback B");
    client.wait_released(seq_b + 1, T).expect("release B");
    assert_eq!(client.callback_count(seq_b), 1);
    ctl_ok(&sess, &format!("synthetic-key {KEY_S} pressed"));
    client.wait_key_count(3, T).expect("key after recovery");
    ctl_ok(&sess, &format!("synthetic-key {KEY_S} released"));
    client.wait_key_count(4, T).expect("release after recovery");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    client
        .wait_pointer_button_count(1, T)
        .expect("button after recovery");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    client
        .wait_pointer_button_count(2, T)
        .expect("button release after recovery");

    let status = sess.status();
    assert_eq!(status["accepted_connections"], "1");
    assert_eq!(status["active_connection_ids"], connection_ids);
    assert_eq!(status["keyboard_focus"], keyboard_focus);
    assert_eq!(status["pointer_focus"], pointer_focus);
    assert_eq!(status["stale_rejected"], "0");
    assert_eq!(status["duplicates_ignored"], "0");
    assert_eq!(status["pending_callbacks"], "0");
    sess.quit();
}
