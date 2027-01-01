//! Executable M1 headless seat/input court.
//!
//! Scope: one real Wayland client connection with `wl_seat` v5, keyboard and
//! pointer objects, SHM xdg_toplevel frames, and authority-injected synthetic
//! input through the private `ctl.sock` hook. This is headless synthetic input
//! evidence only: no physical devices, `/dev/input`, libinput, evdev, logind,
//! seatd/libseat, lock state, or nested/physical presentation are exercised.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use common::{FixtureClient, SessionProc};
use pikes::ctl::parse_status;
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(10);
/// Deterministic bound for a synthetic control-socket injection response while
/// the presentation worker is stalled or dead. The control client itself uses a
/// 5 s read timeout; a blocked authority path would exceed this bound.
const INJECT_BOUND: Duration = Duration::from_secs(2);
/// Conservative but meaningful bounds for the control-plane churn court: a
/// healthy authority serves frames/recovery in milliseconds; a monopolized
/// event loop would exceed seconds.
const CHURN_PRESENT_BOUND: Duration = Duration::from_secs(3);
const CHURN_RECOVERY_BOUND: Duration = Duration::from_secs(4);
const KEY_A: u32 = 30;
const KEY_S: u32 = 31;
const KEY_DISTINCT: u32 = 917;
const BTN_LEFT: u32 = 272;
const BTN_DISTINCT: u32 = 60013;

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

fn ctl_exchange(runtime_dir: &Path, payload: &[u8], timeout: Duration) -> io::Result<String> {
    let mut stream = UnixStream::connect(runtime_dir.join("ctl.sock"))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(payload)?;
    stream.flush()?;
    let _ = stream.shutdown(Shutdown::Write);
    let mut out = String::new();
    stream.read_to_string(&mut out)?;
    Ok(out)
}

/// Retry a legitimate control request through transient slot-full drops during
/// hostile churn; the overall elapsed bound is asserted by the caller.
fn ctl_retry_ok(sess: &SessionProc, command: &str, bound: Duration) -> Duration {
    let started = Instant::now();
    let deadline = started + bound;
    let payload = format!("{command}\n");
    loop {
        let last = match ctl_exchange(
            &sess.runtime_dir,
            payload.as_bytes(),
            Duration::from_millis(1000),
        ) {
            Ok(resp) if resp.starts_with("ok") => return started.elapsed(),
            Ok(resp) => format!("unexpected response {resp:?}"),
            Err(e) => format!("io error {e}"),
        };
        if Instant::now() >= deadline {
            panic!("ctl {command:?} failed within {bound:?}: {last}");
        }
        thread::sleep(Duration::from_millis(2));
    }
}

fn status_with_retry(sess: &SessionProc, timeout: Duration) -> Option<BTreeMap<String, String>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(resp) = ctl_exchange(&sess.runtime_dir, b"status\n", Duration::from_millis(250)) {
            if resp.starts_with("ok\n") {
                return Some(parse_status(&resp));
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn sample_metrics(sess: &SessionProc, fd_max: &mut usize, rss_min: &mut u64, rss_max: &mut u64) {
    *fd_max = (*fd_max).max(sess.fd_count());
    let rss = sess.rss_kib();
    *rss_min = (*rss_min).min(rss);
    *rss_max = (*rss_max).max(rss);
}

struct ChurnGuard {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<(u64, u64, u64, u64)>>,
}

impl ChurnGuard {
    fn finish(mut self) -> (u64, u64, u64, u64) {
        self.stop.store(true, Ordering::Relaxed);
        let handle = self.handle.take().expect("churn thread handle");
        handle.join().expect("join churn thread")
    }
}

impl Drop for ChurnGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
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
    assert_eq!(client.repeat_info(), Some((40, 250)), "stock repeat info");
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
    // Stock `input:numlock_by_default=true` derives Mod2 (16) from the default
    // keymap's own Num_Lock modifier_map; no other modifier state is active.
    assert_eq!(
        (
            modifiers.depressed,
            modifiers.latched,
            modifiers.locked,
            modifiers.group
        ),
        (0, 0, 16, 0)
    );
    let initial_status = sess.status();
    assert_eq!(
        initial_status["modifiers_active"], "0",
        "locked NumLock is state, not a held/latched active modifier"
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
    // Explicit modifier updates replace the whole state, including locked
    // NumLock (broker/device owns the real modifier state once it reports).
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
    assert_eq!(status["modifiers_active"], "1");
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
    assert_eq!(status["pointer_inside"], "1");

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
    assert_eq!(between["pointer_inside"], "1");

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

/// Regression for held-input state stale on focus loss: releases injected
/// while no client has focus must clear the authority's physical held state so
/// a later focused client never inherits phantom keys/buttons.
#[test]
fn unfocused_releases_clear_physical_input_before_next_client_focus() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = connect_seat(&sess);
    a.commit_frame(1, T).expect("a frame");
    sess.wait_output(1, 1, T);
    a.wait_keyboard_enter_count(1, T).expect("a enter");
    a.wait_modifier_count(1, T).expect("a modifiers");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    a.wait_pointer_enter_count(1, T).expect("a pointer enter");

    ctl_ok(&sess, &format!("synthetic-key {KEY_DISTINCT} pressed"));
    a.wait_key_count(1, T).expect("a key press");
    assert_eq!(
        (a.key_events()[0].key, a.key_events()[0].state),
        (KEY_DISTINCT, 1)
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_DISTINCT} pressed"),
    );
    a.wait_pointer_button_count(1, T).expect("a button press");
    assert_eq!(
        (a.pointer_buttons()[0].button, a.pointer_buttons()[0].state),
        (BTN_DISTINCT, 1)
    );
    let held = sess.status();
    assert_eq!(held["keys_down"], "1");
    assert_eq!(held["pointer_buttons"], "1");

    // Client A disconnects while the key and button are still physically held.
    drop(a);
    let gone = sess.wait_status(
        |s| {
            s["active_connections"] == "0"
                && s["keyboard_focus"] == "-"
                && s["pointer_focus"] == "-"
        },
        T,
        "client A disconnect clears focus",
    );
    assert_eq!(gone["seat_objects"], "0");
    assert_eq!(gone["keys_down"], "1");
    assert_eq!(gone["pointer_buttons"], "1");

    // Releases injected while no client has focus still update physical state
    // and emit no protocol events.
    let released_key = ctl_ok(&sess, &format!("synthetic-key {KEY_DISTINCT} released"));
    assert!(
        released_key.contains("no-focus"),
        "unexpected release response: {released_key}"
    );
    let released_button = ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_DISTINCT} released"),
    );
    assert!(
        released_button.contains("no-focus"),
        "unexpected button release response: {released_button}"
    );
    let cleared = sess.status();
    assert_eq!(cleared["keys_down"], "0");
    assert_eq!(cleared["pointer_buttons"], "0");
    // Duplicate/no-prior-press semantics remain accurate without focus.
    assert!(ctl_ok(&sess, &format!("synthetic-key {KEY_DISTINCT} released")).contains("ignored"));
    assert!(ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_DISTINCT} released")
    )
    .contains("ignored"));

    // Client B connects and becomes focused: no phantom key/button state.
    let mut b = connect_seat(&sess);
    b.commit_frame(2, T).expect("b frame");
    sess.wait_output(1, 2, T);
    b.wait_keyboard_enter_count(1, T).expect("b enter");
    b.wait_modifier_count(1, T).expect("b modifiers");
    let enter = b.keyboard_enters()[0].clone();
    assert!(
        enter.keys.is_empty(),
        "B inherited phantom held keys: {:?}",
        enter.keys
    );
    ctl_ok(&sess, "synthetic-pointer-move 20 30");
    b.wait_pointer_enter_count(1, T).expect("b pointer enter");
    b.pump(Duration::from_millis(30)).expect("b settle");
    assert!(b.key_events().is_empty(), "B received stale key events");
    assert!(
        b.pointer_buttons().is_empty(),
        "B received stale pointer button events"
    );

    // A second release on B is ignored: the physical set is clear.
    assert!(ctl_ok(&sess, &format!("synthetic-key {KEY_DISTINCT} released")).contains("ignored"));
    assert!(ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_DISTINCT} released")
    )
    .contains("ignored"));
    b.pump(Duration::from_millis(20)).expect("b settle 2");
    assert!(b.key_events().is_empty());
    assert!(b.pointer_buttons().is_empty());

    // Later press/release of the same keycode/button works correctly on B.
    ctl_ok(&sess, &format!("synthetic-key {KEY_DISTINCT} pressed"));
    b.wait_key_count(1, T).expect("b key press");
    assert_eq!(
        (b.key_events()[0].key, b.key_events()[0].state),
        (KEY_DISTINCT, 1)
    );
    ctl_ok(&sess, &format!("synthetic-key {KEY_DISTINCT} released"));
    b.wait_key_count(2, T).expect("b key release");
    assert_eq!(b.key_events()[1].state, 0);
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_DISTINCT} pressed"),
    );
    b.wait_pointer_button_count(1, T).expect("b button press");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_DISTINCT} released"),
    );
    b.wait_pointer_button_count(2, T).expect("b button release");
    assert_eq!(b.pointer_buttons()[1].state, 0);

    // Status/journal stay consistent and redacted (no keycodes/buttons).
    let status = sess.status();
    assert_eq!(status["keys_down"], "0");
    assert_eq!(status["pointer_buttons"], "0");
    assert_eq!(status["synthetic_input_rejected"], "0");
    let journal = sess.ctl("journal");
    assert!(journal.starts_with("ok"));
    assert!(journal.contains("kind=input_injection"));
    assert!(
        !journal.contains(&KEY_DISTINCT.to_string()),
        "journal leaked keycode: {journal}"
    );
    assert!(
        !journal.contains(&BTN_DISTINCT.to_string()),
        "journal leaked button: {journal}"
    );
    sess.quit();
}

/// Focus moves carry accurate physically held keys; a client that disconnects
/// with keys held is cleaned by a later unfocused release so a reconnect works.
#[test]
fn focus_move_reports_physical_keys_and_disconnect_release_clears() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = connect_seat(&sess);
    a.commit_frame(1, T).expect("a frame");
    sess.wait_output(1, 1, T);
    a.wait_keyboard_enter_count(1, T).expect("a enter");
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    a.wait_key_count(1, T).expect("a key press");

    // Focus moves to B while KEY_A is still physically held: B's enter keys
    // array reflects physical state (accurate, not per-client phantom state).
    let mut b = connect_seat(&sess);
    b.commit_frame(2, T).expect("b frame");
    sess.wait_output(1, 2, T);
    b.wait_keyboard_enter_count(1, T).expect("b enter");
    a.wait_keyboard_leave_count(1, T).expect("a leave");
    assert_eq!(b.keyboard_enters()[0].keys, vec![KEY_A]);
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    b.wait_key_count(1, T).expect("b release");
    assert_eq!((b.key_events()[0].key, b.key_events()[0].state), (KEY_A, 0));
    assert_eq!(sess.status()["keys_down"], "0");

    // Client B disconnects with KEY_S held; focus falls back to A while the
    // key is still physically held, so A's enter carries it accurately.
    ctl_ok(&sess, &format!("synthetic-key {KEY_S} pressed"));
    b.wait_key_count(2, T).expect("b key S press");
    drop(b);
    let fallback = sess.wait_status(
        |s| s["active_connections"] == "1" && s["keyboard_focus"] != "-" && s["keys_down"] == "1",
        T,
        "b disconnect fallback with held key",
    );
    assert_ne!(fallback["keyboard_focus"], "-");
    a.wait_keyboard_enter_count(2, T).expect("a fallback enter");
    assert_eq!(a.keyboard_enters()[1].keys, vec![KEY_S]);

    // Drop the last mapped client, inject the release while unfocused, then
    // reconnect and verify the same key works without phantom state.
    drop(a);
    let none = sess.wait_status(
        |s| s["active_connections"] == "0" && s["keyboard_focus"] == "-",
        T,
        "all clients disconnected with key still physically held",
    );
    assert_eq!(none["keys_down"], "1");
    let released = ctl_ok(&sess, &format!("synthetic-key {KEY_S} released"));
    assert!(released.contains("no-focus"), "unexpected: {released}");
    assert_eq!(sess.status()["keys_down"], "0");
    assert!(ctl_ok(&sess, &format!("synthetic-key {KEY_S} released")).contains("ignored"));

    let mut c = connect_seat(&sess);
    c.commit_frame(3, T).expect("c frame");
    sess.wait_output(1, 3, T);
    c.wait_keyboard_enter_count(1, T).expect("c enter");
    assert!(c.keyboard_enters()[0].keys.is_empty());
    assert!(ctl_ok(&sess, &format!("synthetic-key {KEY_S} released")).contains("ignored"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_S} pressed"));
    c.wait_key_count(1, T).expect("c key S press");
    assert_eq!((c.key_events()[0].key, c.key_events()[0].state), (KEY_S, 1));
    ctl_ok(&sess, &format!("synthetic-key {KEY_S} released"));
    c.wait_key_count(2, T).expect("c key S release");
    assert_eq!(c.key_events()[1].state, 0);
    assert_eq!(sess.status()["keys_down"], "0");
    sess.quit();
}

/// Regression for control-plane fairness/execution time: idle connections are
/// reaped by monotonic deadlines, sustained hostile connection churn is served
/// within per-iteration budgets, and real client presentation, worker recovery
/// and synthetic input dispatch remain bounded concurrently.
#[test]
fn control_plane_churn_is_bounded_and_idle_slots_are_reaped() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat(&sess);
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    client.wait_keyboard_enter_count(1, T).expect("enter");
    client.wait_modifier_count(1, T).expect("modifiers");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    client
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter");
    let connection_ids = sess.status()["active_connection_ids"].clone();
    let baseline_fd = sess.fd_count();
    let mut fd_max = baseline_fd;
    let mut rss_min = sess.rss_kib();
    let mut rss_max = rss_min;

    let ctl_path = sess.runtime_dir.join("ctl.sock");
    // Phase A: fill all 8 control slots with idle/partial-line connections.
    let mut idle = Vec::new();
    for i in 0..8u32 {
        let mut stream = UnixStream::connect(&ctl_path).expect("connect idle ctl");
        if i % 2 == 1 {
            stream.write_all(b"jour").expect("write partial ctl line");
            stream.flush().expect("flush partial");
        }
        idle.push(stream);
    }
    let probe_deadline = Instant::now() + T;
    loop {
        match ctl_exchange(&sess.runtime_dir, b"status\n", Duration::from_millis(200)) {
            Ok(resp) if resp.is_empty() => break, // slot-full drop (EOF)
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                panic!("authority neither answered nor dropped probe: {e}");
            }
            Err(_) => break, // dropped while writing
        }
        assert!(
            Instant::now() < probe_deadline,
            "control slots were never filled by idle connections"
        );
        thread::sleep(Duration::from_millis(5));
    }
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    // Idle and partial-line connections are reaped by their monotonic deadline
    // and their slots are freed.
    for stream in &mut idle {
        stream.set_nonblocking(true).expect("idle ctl nonblocking");
    }
    let mut closed = vec![false; idle.len()];
    let reap_deadline = Instant::now() + T;
    loop {
        for (i, stream) in idle.iter_mut().enumerate() {
            if closed[i] {
                continue;
            }
            let mut buf = [0u8; 64];
            match stream.read(&mut buf) {
                Ok(0) => closed[i] = true,
                Ok(n) => panic!("idle ctl got unexpected data: {:?}", &buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => closed[i] = true,
            }
        }
        if closed.iter().all(|&c| c) {
            break;
        }
        assert!(
            Instant::now() < reap_deadline,
            "idle control connections were not reaped: {closed:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);
    let reaped = sess.status();
    assert!(
        reaped["control_reaped"].parse::<u64>().unwrap_or(0) >= 8,
        "expected >=8 reaped control connections, status={reaped:?}"
    );
    assert_eq!(reaped["control_pending"], "0");

    // A legitimate control connection and input dispatch succeed after reaping.
    let mut expected_keys = 0usize;
    let elapsed = timed_ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    assert!(elapsed < INJECT_BOUND);
    expected_keys += 1;
    client
        .wait_key_count(expected_keys, T)
        .expect("key after reaping");
    timed_ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    expected_keys += 1;
    client
        .wait_key_count(expected_keys, T)
        .expect("key release after reaping");

    // Phase B: sustained hostile churn concurrently with presentation, synthetic
    // input dispatch and one worker kill/recovery.
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let churn_path = ctl_path.clone();
    let handle = thread::spawn(move || {
        let mut connections = 0u64;
        let mut oversized = 0u64;
        let mut garbage = 0u64;
        let mut partial = 0u64;
        let mut short_held: Vec<UnixStream> = Vec::new();
        let mut short_at = Instant::now();
        let mut long_held: Vec<UnixStream> = Vec::new();
        let mut long_at = Instant::now();
        let mut i = 0u64;
        while !stop_thread.load(Ordering::Relaxed) {
            if long_held.len() < 2 && long_at.elapsed() < Duration::from_millis(1200) {
                for slot in long_held.len()..2 {
                    if let Ok(mut stream) = UnixStream::connect(&churn_path) {
                        let _ = stream.set_nonblocking(true);
                        if slot == 0 {
                            let _ = stream.write_all(b"jour");
                            partial += 1;
                        }
                        long_held.push(stream);
                        connections += 1;
                    } else {
                        break;
                    }
                }
            }
            if long_at.elapsed() >= Duration::from_millis(1200) {
                long_held.clear();
                long_at = Instant::now();
            }
            if short_at.elapsed() >= Duration::from_millis(300) {
                short_held.clear();
                short_at = Instant::now();
            }
            while short_held.len() < 3 {
                if let Ok(mut stream) = UnixStream::connect(&churn_path) {
                    let _ = stream.set_nonblocking(true);
                    if short_held.len() == 1 {
                        let _ = stream.write_all(b"st");
                        partial += 1;
                    }
                    short_held.push(stream);
                    connections += 1;
                } else {
                    break;
                }
            }
            match i % 4 {
                0 => {
                    if let Ok(mut stream) = UnixStream::connect(&churn_path) {
                        let _ = stream.write_all(&[b'A'; 640]);
                        let _ = stream.shutdown(Shutdown::Write);
                        oversized += 1;
                        connections += 1;
                    }
                }
                1 => {
                    if let Ok(mut stream) = UnixStream::connect(&churn_path) {
                        let _ = stream.write_all(b"\xff\xfe garbage-title\n");
                        let _ = stream.shutdown(Shutdown::Write);
                        garbage += 1;
                        connections += 1;
                    }
                }
                2 => {
                    if let Ok(mut stream) = UnixStream::connect(&churn_path) {
                        let _ = stream.write_all(b"journal\n");
                        connections += 1;
                    }
                }
                _ => {
                    if let Ok(mut stream) = UnixStream::connect(&churn_path) {
                        let _ = stream.write_all(b"no-such-command\n");
                        let _ = stream.shutdown(Shutdown::Write);
                        connections += 1;
                    }
                }
            }
            i += 1;
            thread::sleep(Duration::from_millis(1));
        }
        (connections, oversized, garbage, partial)
    });
    let churn = ChurnGuard {
        stop,
        handle: Some(handle),
    };

    let mut expected_buttons = 0usize;
    let mut expected_motions = 0usize;
    let mut max_inject = Duration::ZERO;
    let mut max_present = Duration::ZERO;
    let mut max_recover = Duration::ZERO;
    let mut frame = 2u32;
    let mut epoch = 1u64;
    let churn_started = Instant::now();
    let mut round = 0u32;
    while round < 4 || churn_started.elapsed() < Duration::from_millis(1200) {
        let elapsed = ctl_retry_ok(
            &sess,
            &format!("synthetic-key {KEY_S} pressed"),
            INJECT_BOUND,
        );
        assert!(elapsed < INJECT_BOUND);
        max_inject = max_inject.max(elapsed);
        expected_keys += 1;
        client
            .wait_key_count(expected_keys, T)
            .expect("key during churn");
        let elapsed = ctl_retry_ok(
            &sess,
            &format!("synthetic-key {KEY_S} released"),
            INJECT_BOUND,
        );
        assert!(elapsed < INJECT_BOUND);
        max_inject = max_inject.max(elapsed);
        expected_keys += 1;
        client
            .wait_key_count(expected_keys, T)
            .expect("key release during churn");

        let elapsed = ctl_retry_ok(
            &sess,
            &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
            INJECT_BOUND,
        );
        assert!(elapsed < INJECT_BOUND);
        max_inject = max_inject.max(elapsed);
        expected_buttons += 1;
        client
            .wait_pointer_button_count(expected_buttons, T)
            .expect("button during churn");
        let elapsed = ctl_retry_ok(
            &sess,
            &format!("synthetic-pointer-button {BTN_LEFT} released"),
            INJECT_BOUND,
        );
        assert!(elapsed < INJECT_BOUND);
        max_inject = max_inject.max(elapsed);
        expected_buttons += 1;
        client
            .wait_pointer_button_count(expected_buttons, T)
            .expect("button release during churn");

        let pointer_x = if round.is_multiple_of(2) { 20 } else { 30 };
        let elapsed = ctl_retry_ok(
            &sess,
            &format!("synthetic-pointer-move {pointer_x} 30"),
            INJECT_BOUND,
        );
        assert!(elapsed < INJECT_BOUND);
        max_inject = max_inject.max(elapsed);
        expected_motions += 1;
        client
            .wait_pointer_motion_count(expected_motions, T)
            .expect("pointer motion during churn");

        let started = Instant::now();
        client.commit_frame(frame, T).expect("frame during churn");
        sess.wait_output(epoch, frame, T);
        let elapsed = started.elapsed();
        assert!(
            elapsed < CHURN_PRESENT_BOUND,
            "presentation frame {frame} took {elapsed:?} under churn (bound {CHURN_PRESENT_BOUND:?})"
        );
        max_present = max_present.max(elapsed);
        sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);
        frame += 1;

        if round == 1 {
            let last_frame = frame - 1;
            let kill_started = Instant::now();
            let elapsed = ctl_retry_ok(&sess, "arm-fault none", INJECT_BOUND);
            max_inject = max_inject.max(elapsed);
            let before =
                status_with_retry(&sess, INJECT_BOUND).expect("status before kill under churn");
            let pid: u32 = before["worker_pid"].parse().expect("worker pid");
            assert!(pid > 0);
            let pid = Pid::from_raw(pid as i32).expect("valid pid");
            kill_process(pid, Signal::KILL).expect("kill worker during churn");
            epoch += 1;
            let deadline = Instant::now() + T;
            loop {
                if let Some(st) = status_with_retry(&sess, Duration::from_millis(300)) {
                    let pending: usize = st["control_pending"].parse().unwrap_or(0);
                    assert!(
                        pending <= 8,
                        "control_pending exceeded bound under churn: {pending}"
                    );
                    if st["phase"] == "running" && st["epoch"].parse::<u64>().unwrap_or(0) >= epoch
                    {
                        break;
                    }
                }
                assert!(
                    Instant::now() < deadline,
                    "worker recovery under churn did not reach running"
                );
                thread::sleep(Duration::from_millis(10));
            }
            sess.wait_output(epoch, last_frame, T);
            let elapsed = kill_started.elapsed();
            assert!(
                elapsed < CHURN_RECOVERY_BOUND,
                "recovery under churn took {elapsed:?} (bound {CHURN_RECOVERY_BOUND:?})"
            );
            max_recover = max_recover.max(elapsed);
            let after =
                status_with_retry(&sess, INJECT_BOUND).expect("status after recovery under churn");
            assert_eq!(after["accepted_connections"], "1");
            assert_eq!(after["active_connections"], "1");
            assert_eq!(after["active_connection_ids"], connection_ids);
            sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);
        }
        round += 1;
    }

    let (connections, oversized, garbage, partial) = churn.finish();
    assert!(
        connections > 50,
        "churn too weak: {connections} connections"
    );
    assert!(oversized > 0 && garbage > 0 && partial > 0);

    let drain_deadline = Instant::now() + T;
    let final_status = loop {
        if let Some(st) = status_with_retry(&sess, Duration::from_millis(500)) {
            if st["control_pending"] == "0" {
                break st;
            }
        }
        assert!(
            Instant::now() < drain_deadline,
            "control pending did not drain after churn"
        );
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(final_status["phase"], "running");
    assert_eq!(final_status["accepted_connections"], "1");
    assert_eq!(final_status["active_connections"], "1");
    assert_eq!(final_status["active_connection_ids"], connection_ids);
    assert_eq!(final_status["stale_rejected"], "0");
    assert_eq!(final_status["duplicates_ignored"], "0");
    assert_eq!(final_status["synthetic_input_rejected"], "0");
    assert!(
        final_status["control_reaped"].parse::<u64>().unwrap_or(0) >= 8,
        "status={final_status:?}"
    );

    // Legitimate control connections and input still work after churn/reaping.
    let elapsed = timed_ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    assert!(elapsed < INJECT_BOUND);
    max_inject = max_inject.max(elapsed);
    expected_keys += 1;
    client
        .wait_key_count(expected_keys, T)
        .expect("key after churn");
    let elapsed = timed_ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    assert!(elapsed < INJECT_BOUND);
    max_inject = max_inject.max(elapsed);
    expected_keys += 1;
    client
        .wait_key_count(expected_keys, T)
        .expect("key release after churn");
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    assert!(
        fd_max <= baseline_fd + 16,
        "authority FD count exceeded bound: baseline={baseline_fd} max={fd_max}"
    );
    let rss_span = rss_max.saturating_sub(rss_min);
    assert!(
        rss_span <= 32 * 1024,
        "authority RSS span exceeded bound: min={rss_min} max={rss_max} span={rss_span}"
    );
    println!(
        "control-churn: connections={connections} oversized={oversized} garbage={garbage} partial={partial} control_accepted={} control_reaped={} fd_baseline={baseline_fd} fd_max={fd_max} rss_min_kib={rss_min} rss_max_kib={rss_max} max_inject_ms={:.2} max_present_ms={:.2} max_recover_ms={:.2}",
        final_status["control_accepted"],
        final_status["control_reaped"],
        max_inject.as_secs_f64() * 1000.0,
        max_present.as_secs_f64() * 1000.0,
        max_recover.as_secs_f64() * 1000.0
    );
    sess.quit();
}

#[test]
fn implicit_pointer_grab_keeps_release_on_pressed_client() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut pressed = connect_seat(&sess);
    pressed.wait_repeat_info(T).expect("repeat_info");
    pressed.commit_frame(1, T).expect("commit frame A");
    sess.wait_output(1, 1, T);
    pressed
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard enter A");

    ctl_ok(&sess, "synthetic-pointer-move 10 20");
    pressed
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter A");
    pressed.wait_pointer_frame_count(1, T).expect("frame enter");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    pressed
        .wait_pointer_button_count(1, T)
        .expect("button press A");
    pressed.wait_pointer_frame_count(2, T).expect("frame press");

    // A second client maps over the pointer while the button is held. The
    // implicit grab keeps pointer focus on the pressed client.
    let mut overlapped = connect_seat(&sess);
    overlapped.commit_frame(2, T).expect("commit frame B");
    sess.wait_output(1, 2, T);
    overlapped
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard enter B");
    ctl_ok(&sess, "synthetic-pointer-move 20 30");
    pressed
        .wait_pointer_motion_count(1, T)
        .expect("motion stays on pressed client");
    pressed
        .wait_pointer_frame_count(3, T)
        .expect("frame motion");
    assert!(
        overlapped.pointer_enters().is_empty(),
        "overlapping window must not steal pointer focus mid-press"
    );
    assert!(overlapped.pointer_buttons().is_empty());

    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    pressed
        .wait_pointer_button_count(2, T)
        .expect("button release must reach pressed client");
    assert_eq!(pressed.pointer_buttons()[1].state, 0);
    assert!(
        overlapped.pointer_buttons().is_empty(),
        "release must not be delivered to the overlapping client"
    );
    // After the release the pointer reconciles to the surface underneath.
    pressed
        .wait_pointer_leave_count(1, T)
        .expect("pressed client leave after release");
    overlapped
        .wait_pointer_enter_count(1, T)
        .expect("overlapping client enter after release");
    sess.quit();
}

#[test]
fn renderer_stall_timeout_fences_stalled_worker_but_not_progressing_worker() {
    // D257: progression below `worker_stall_ms` must not fence; a paused
    // worker must be stall-fenced and restored exactly (WM: faults_extended).
    const STALL_MS: u64 = 600;
    const PACE: Duration = Duration::from_millis(200);
    const FRAMES: u32 = 11;
    let mut sess = SessionProc::launch(STALL_MS, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat(&sess);
    client.commit_frame(1, T).expect("commit frame 1");
    client.wait_keyboard_enter_count(1, T).expect("enter");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    client
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter");
    let baseline = sess.status();
    let epoch0 = sess.epoch();
    let pid0 = sess.worker_pid();
    let spawned0: u64 = baseline["workers_spawned"].parse().expect("spawns");
    let (epoch0s, pid0s) = (epoch0.to_string(), pid0.to_string());
    let spawned0s = spawned0.to_string();
    let assert_identity = |s: &BTreeMap<String, String>| {
        for key in ["accepted_connections", "active_connections"] {
            assert_eq!(s[key], "1", "{key}");
        }
        for key in ["active_connection_ids", "keyboard_focus", "pointer_focus"] {
            assert_eq!(s[key], baseline[key], "{key}");
        }
    };
    let started = Instant::now();
    let mut last_start = started;
    for frame in 2..=FRAMES {
        let gap = last_start.elapsed();
        if gap < PACE {
            thread::sleep(PACE - gap);
        }
        let now = Instant::now();
        assert!(
            now.duration_since(last_start).as_millis() < STALL_MS as u128,
            "pace"
        );
        last_start = now;
        client.commit_frame(frame, T).expect("progress frame");
        let (header, _) = sess.wait_output(epoch0, frame, T);
        assert_eq!((header.epoch, header.pid), (epoch0, pid0));
        if frame == 5 {
            timed_ctl_ok(&sess, "synthetic-pointer-move 30 40");
            client
                .wait_pointer_motion_count(1, T)
                .expect("motion during progress");
        }
    }
    let elapsed = started.elapsed();
    assert!(
        elapsed > Duration::from_millis(STALL_MS * 2),
        "short: {elapsed:?}"
    );
    client.pump(Duration::from_millis(50)).expect("settle pump");
    assert_eq!(client.released_count(), FRAMES as u64);
    for seq in 0..FRAMES as u64 {
        assert_eq!(client.callback_count(seq), 1, "callback count {seq}");
    }
    let after_progress = sess.status();
    assert_eq!(after_progress["epoch"], epoch0s);
    assert_eq!(after_progress["worker_pid"], pid0s);
    assert_eq!(after_progress["workers_spawned"], spawned0s);
    assert_identity(&after_progress);
    // Pause the next worker, commit B, then let the stall timeout fence it.
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    let paused_epoch = epoch0 + 1;
    sess.wait_epoch_running(paused_epoch, T);
    let paused_pid = sess.worker_pid();
    assert_ne!(paused_pid, pid0);
    assert_eq!(sess.status()["workers_spawned"], (spawned0 + 1).to_string());
    let frame_b = FRAMES + 1;
    let released_before_b = client.released_count();
    let seq_b = client.begin_frame(frame_b).expect("begin frame B");
    let _marker = sess.wait_fault_marker(T);
    client
        .wait_released(released_before_b + 1, T)
        .expect("release B");
    client
        .overwrite_backing_without_commit(99)
        .expect("overwrite backing");
    timed_ctl_ok(&sess, &format!("synthetic-key {KEY_S} pressed"));
    client.wait_key_count(1, T).expect("key while stalled");
    timed_ctl_ok(&sess, &format!("synthetic-key {KEY_S} released"));
    client.wait_key_count(2, T).expect("release while stalled");
    assert_identity(&sess.status());
    let recovered_epoch = paused_epoch + 1;
    let recovered = sess.wait_epoch_running(recovered_epoch, T);
    let recovered_pid = sess.worker_pid();
    assert_ne!(recovered_pid, paused_pid, "replacement pid");
    let recovered_spawned = (spawned0 + 2).to_string();
    assert_eq!(recovered["workers_spawned"], recovered_spawned);
    let (header, _) = sess.wait_output(recovered_epoch, frame_b, T);
    assert_eq!((header.epoch, header.pid), (recovered_epoch, recovered_pid));
    client
        .wait_callback(seq_b, T)
        .expect("callback B after stall fence");
    assert_eq!(client.callback_count(seq_b), 1);
    assert_eq!(client.released_count(), released_before_b + 1);
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    client.wait_key_count(3, T).expect("key after recovery");
    assert_eq!(client.key_events()[2].key, KEY_A);
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    client.wait_key_count(4, T).expect("release after recovery");
    let status = sess.status();
    assert_identity(&status);
    assert_eq!(status["workers_spawned"], recovered_spawned);
    assert_eq!(status["stale_rejected"], "0");
    assert_eq!(status["duplicates_ignored"], "0");
    assert_eq!(status["pending_callbacks"], "0");
    assert_eq!(status["in_flight"], "0");
    sess.quit();
}
