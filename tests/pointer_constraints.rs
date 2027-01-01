//! Default-suite tests for bounded real `zwp_pointer_constraints_v1` (v1)
//! authority support: global version, lock/confine activation, region add/
//! subtract and null-region surface input semantics, double-buffered
//! `set_region`, lock motion suppression with raw relative pointer deltas,
//! confine clamping with unclipped relative deltas, oneshot/persistent
//! deactivation and reactivation, surface unmap/destroy cleanup,
//! `already_constrained` protocol error, bounded cursor hints and fail-closed
//! session lock deactivation.

mod common;

use std::time::Duration;

use common::{FixtureRegionRect, LockFixtureClient, SessionProc, WmFixtureClient};

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_LOCK: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const BTN_LEFT: u32 = 272;

fn start_session() -> SessionProc {
    let sess = SessionProc::launch(1000, 3000, None);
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

fn wait_constraints(sess: &SessionProc, count: &str, active: &str, what: &str) {
    sess.wait_status(
        |s| {
            s.get("pointer_constraints").map(String::as_str) == Some(count)
                && s.get("pointer_constraints_active").map(String::as_str) == Some(active)
        },
        T,
        what,
    );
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

fn focus_pointer(sess: &SessionProc, client: &mut WmFixtureClient, x: i32, y: i32) {
    ctl_ok(sess, &format!("synthetic-pointer-move {x} {y}"));
    client
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter");
    pump(client);
}

#[test]
fn pointer_constraints_advertises_v1_and_lock_activates() {
    let sess = start_session();
    let mut a = map_window(&sess, COL_A);
    assert_eq!(
        a.advertised_global_version("zwp_pointer_constraints_v1"),
        Some(1),
        "pointer constraints manager must be advertised at version 1"
    );
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    focus_pointer(&sess, &mut a, 10, 10);
    a.lock_pointer(manager, 1, None, false)
        .expect("lock pointer");
    a.wait_locked_pointer_events(1, 1, T).expect("locked event");
    assert_eq!(a.locked_pointer_events(1), vec![true]);
    wait_constraints(&sess, "1", "1", "lock active");

    // Manager destroy is a valid no-op: the existing constraint stays active.
    a.destroy_pointer_constraints_manager(manager)
        .expect("destroy manager");
    pump(&mut a);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    wait_constraints(&sess, "1", "1", "constraint survives manager destroy");

    a.destroy_locked_pointer(1).expect("destroy locked pointer");
    wait_constraints(&sess, "0", "0", "constraint destroy cleanup");
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    drop(sess);
}

#[test]
fn locked_pointer_suppresses_motion_delivers_relative_and_buttons() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    let relative_manager = a
        .bind_relative_pointer_manager()
        .expect("bind relative pointer manager");
    a.get_relative_pointer(relative_manager, 1)
        .expect("get relative pointer");
    focus_pointer(&sess, &mut a, 10, 10);
    a.lock_pointer(manager, 1, None, false)
        .expect("lock pointer");
    a.wait_locked_pointer_events(1, 1, T).expect("locked event");
    wait_constraints(&sess, "1", "1", "lock active");
    pump(&mut a);

    let motion_before = a.pointer_motions().len();
    let relative_before = a.relative_motions(1).len();
    assert_eq!(pointer_position(&sess), (10, 10));

    ctl_ok(&sess, "synthetic-pointer-move 13 14");
    a.wait_relative_motion_count(1, relative_before + 1, T)
        .expect("relative delta 3,4");
    let event = a
        .relative_motions(1)
        .last()
        .cloned()
        .expect("relative motion record");
    assert_eq!((event.dx, event.dy), (3.0, 4.0));
    assert_eq!((event.dx_unaccel, event.dy_unaccel), (3.0, 4.0));
    pump(&mut a);
    assert_eq!(
        a.pointer_motions().len(),
        motion_before,
        "locked pointer must not emit wl_pointer.motion"
    );
    assert_eq!(pointer_position(&sess), (10, 10), "pointer stays frozen");

    ctl_ok(&sess, "synthetic-pointer-move 20 14");
    a.wait_relative_motion_count(1, relative_before + 2, T)
        .expect("relative delta 7,0");
    let event = a
        .relative_motions(1)
        .last()
        .cloned()
        .expect("relative motion record");
    assert_eq!((event.dx, event.dy), (7.0, 0.0));
    pump(&mut a);
    assert_eq!(a.pointer_motions().len(), motion_before);
    assert_eq!(pointer_position(&sess), (10, 10));

    // Button and axis events are unaffected while locked.
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    a.wait_pointer_button_count(1, T).expect("button press");
    let press = a.pointer_buttons()[0].clone();
    assert_eq!((press.button, press.state), (BTN_LEFT, 1));
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    a.wait_pointer_button_count(2, T).expect("button release");
    assert_eq!(a.pointer_buttons()[1].state, 0);
    ctl_ok(&sess, "synthetic-pointer-axis 0 1.5");
    a.wait_pointer_axis_count(1, T).expect("axis event");
    let axis = a.pointer_axes()[0].clone();
    assert_eq!(axis.axis, 0);
    assert_eq!(axis.value, 1.5);

    // Destroying the constraint frees pointer motion (no event required).
    a.destroy_locked_pointer(1).expect("destroy locked pointer");
    wait_constraints(&sess, "0", "0", "lock released on destroy");
    ctl_ok(&sess, "synthetic-pointer-move 30 40");
    a.wait_pointer_motion_count(motion_before + 1, T)
        .expect("motion after lock destroy");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (30.0, 40.0));
    assert_eq!(pointer_position(&sess), (30, 40));
    a.wait_relative_motion_count(1, relative_before + 3, T)
        .expect("relative delta after unlock");
    let event = a
        .relative_motions(1)
        .last()
        .cloned()
        .expect("relative motion record");
    assert_eq!((event.dx, event.dy), (20.0, 30.0));
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn lock_activation_respects_explicit_wl_region_add_and_subtract() {
    let sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    focus_pointer(&sess, &mut a, 10, 10);
    let region = [
        FixtureRegionRect::add(20, 20, 80, 60),
        FixtureRegionRect::subtract(30, 30, 20, 20),
    ];
    a.lock_pointer(manager, 1, Some(&region), true)
        .expect("lock pointer with region");
    pump(&mut a);
    assert!(
        a.locked_pointer_events(1).is_empty(),
        "pointer outside explicit region must not lock"
    );
    wait_constraints(&sess, "1", "0", "lock requested but inactive");

    ctl_ok(&sess, "synthetic-pointer-move 35 35");
    pump(&mut a);
    assert!(
        a.locked_pointer_events(1).is_empty(),
        "subtracted hole must not activate lock"
    );
    wait_constraints(&sess, "1", "0", "still inactive in subtracted hole");

    ctl_ok(&sess, "synthetic-pointer-move 25 25");
    a.wait_locked_pointer_events(1, 1, T)
        .expect("lock activates inside intersection");
    assert_eq!(a.locked_pointer_events(1), vec![true]);
    wait_constraints(&sess, "1", "1", "lock active inside add region");
    a.destroy_locked_pointer(1).expect("destroy locked pointer");
    wait_constraints(&sess, "0", "0", "constraint destroy cleanup");
    drop(sess);
}

#[test]
fn lock_null_region_uses_surface_committed_input_region() {
    let mut sess = start_session();
    let mut a = map_window_region(&sess, COL_A, FixtureRegionRect::add(40, 40, 80, 60));
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");

    // Outside the surface input region there is no pointer focus.
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    pump(&mut a);
    assert!(
        a.pointer_enters().is_empty(),
        "outside surface input region"
    );
    assert_eq!(sess.status()["pointer_focus"], "-");
    a.lock_pointer(manager, 1, None, true)
        .expect("lock pointer with null region");
    pump(&mut a);
    assert!(
        a.locked_pointer_events(1).is_empty(),
        "null region requires pointer inside surface input region"
    );
    wait_constraints(&sess, "1", "0", "null-region lock inactive");

    ctl_ok(&sess, "synthetic-pointer-move 50 50");
    a.wait_pointer_enter_count(1, T).expect("pointer enter");
    a.wait_locked_pointer_events(1, 1, T)
        .expect("lock activates inside surface input region");
    assert_eq!(a.locked_pointer_events(1), vec![true]);
    wait_constraints(&sess, "1", "1", "null-region lock active");
    a.destroy_locked_pointer(1).expect("destroy locked pointer");
    wait_constraints(&sess, "0", "0", "constraint destroy cleanup");
    sess.quit();
}

#[test]
fn locked_pointer_set_region_is_double_buffered() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    focus_pointer(&sess, &mut a, 10, 10);
    let initial = [FixtureRegionRect::add(0, 0, 50, 50)];
    a.lock_pointer(manager, 1, Some(&initial), true)
        .expect("lock pointer with initial region");
    a.wait_locked_pointer_events(1, 1, T)
        .expect("initial lock active");
    wait_constraints(&sess, "1", "1", "lock active");

    let updated = [FixtureRegionRect::add(100, 80, 40, 30)];
    a.set_locked_pointer_region(1, Some(&updated))
        .expect("set pending region");
    pump(&mut a);
    assert_eq!(
        a.locked_pointer_events(1),
        vec![true],
        "pending region must not apply before wl_surface.commit"
    );
    wait_constraints(&sess, "1", "1", "old region still effective");

    a.commit_surface_state().expect("commit pending region");
    a.wait_locked_pointer_events(1, 2, T)
        .expect("unlocked after region commit excludes pointer");
    assert_eq!(a.locked_pointer_events(1), vec![true, false]);
    wait_constraints(&sess, "1", "0", "deactivated by committed region");

    // Persistent constraint reactivates when motion enters the new region.
    ctl_ok(&sess, "synthetic-pointer-move 110 90");
    a.wait_locked_pointer_events(1, 3, T)
        .expect("reactivated after entering new region");
    assert_eq!(a.locked_pointer_events(1), vec![true, false, true]);
    wait_constraints(&sess, "1", "1", "reactivated on new region");

    // Clearing the region to null uses the whole surface input region and
    // keeps the constraint active for the pointer inside the surface.
    a.set_locked_pointer_region(1, None)
        .expect("clear pending region");
    a.commit_surface_state().expect("commit null region");
    pump(&mut a);
    assert_eq!(a.locked_pointer_events(1), vec![true, false, true]);
    wait_constraints(&sess, "1", "1", "null region keeps active");
    a.destroy_locked_pointer(1).expect("destroy locked pointer");
    wait_constraints(&sess, "0", "0", "constraint destroy cleanup");
    sess.quit();
}

#[test]
fn locked_pointer_deactivation_events_and_oneshot_persistent_reactivation() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    focus_pointer(&sess, &mut a, 10, 10);
    a.lock_pointer(manager, 1, None, false)
        .expect("oneshot lock pointer");
    a.wait_locked_pointer_events(1, 1, T)
        .expect("oneshot locked");
    wait_constraints(&sess, "1", "1", "oneshot active");

    // Unmap loses pointer focus and deactivates the lock.
    let leaves = a.pointer_leaves().len();
    let unmap_seq = a.unmap().expect("unmap");
    a.wait_callback(unmap_seq, T).expect("unmap callback");
    a.wait_pointer_leave_count(leaves + 1, T)
        .expect("pointer leaves unmapped surface");
    a.wait_locked_pointer_events(1, 2, T)
        .expect("unlocked on unmap");
    assert_eq!(a.locked_pointer_events(1), vec![true, false]);
    wait_constraints(&sess, "1", "0", "oneshot deactivated");

    // One-shot constraints never reactivate on re-focus.
    a.remap_initial(T).expect("remap initial configure");
    a.commit_solid(COL_B, 160, 120, T).expect("remap buffer");
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|v| v != "-"),
        T,
        "pointer refocused after remap",
    );
    pump(&mut a);
    assert_eq!(
        a.locked_pointer_events(1),
        vec![true, false],
        "oneshot must not reactivate"
    );
    wait_constraints(&sess, "1", "0", "oneshot stays defunct");

    // Persistent constraints reactivate on re-focus.
    a.lock_pointer(manager, 2, None, true)
        .expect("persistent lock pointer");
    a.wait_locked_pointer_events(2, 1, T)
        .expect("persistent locked");
    assert_eq!(a.locked_pointer_events(2), vec![true]);
    wait_constraints(&sess, "2", "1", "persistent active");
    let unmap_seq = a.unmap().expect("second unmap");
    a.wait_callback(unmap_seq, T)
        .expect("second unmap callback");
    a.wait_locked_pointer_events(2, 2, T)
        .expect("persistent unlocked on unmap");
    assert_eq!(a.locked_pointer_events(2), vec![true, false]);
    wait_constraints(&sess, "2", "0", "persistent deactivated");

    a.remap_initial(T).expect("second remap configure");
    a.commit_solid(COL_A, 160, 120, T)
        .expect("second remap buffer");
    ctl_ok(&sess, "synthetic-pointer-move 30 30");
    a.wait_locked_pointer_events(2, 3, T)
        .expect("persistent reactivated on re-focus");
    assert_eq!(a.locked_pointer_events(2), vec![true, false, true]);
    wait_constraints(&sess, "2", "1", "persistent reactivated");

    // Destroying the active surface sends unlocked and removes tracking.
    a.destroy_surface().expect("destroy surface");
    a.wait_locked_pointer_events(2, 4, T)
        .expect("unlocked on surface destroy");
    assert_eq!(a.locked_pointer_events(2), vec![true, false, true, false]);
    wait_constraints(&sess, "0", "0", "surface destroy cleanup");
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn confined_pointer_clamps_motion_and_tracks_raw_relative_deltas() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    let relative_manager = a
        .bind_relative_pointer_manager()
        .expect("bind relative pointer manager");
    a.get_relative_pointer(relative_manager, 1)
        .expect("get relative pointer");
    focus_pointer(&sess, &mut a, 10, 10);

    let region = [FixtureRegionRect::add(20, 20, 100, 80)];
    a.confine_pointer(manager, 1, Some(&region), true)
        .expect("confine pointer");
    pump(&mut a);
    assert!(
        a.confined_pointer_events(1).is_empty(),
        "pointer outside explicit region must not confine"
    );
    wait_constraints(&sess, "1", "0", "confine requested inactive");

    ctl_ok(&sess, "synthetic-pointer-move 30 30");
    a.wait_confined_pointer_events(1, 1, T)
        .expect("confined activation");
    assert_eq!(a.confined_pointer_events(1), vec![true]);
    wait_constraints(&sess, "1", "1", "confine active");
    pump(&mut a);
    let relative_before = a.relative_motions(1).len();
    let motions_before = a.pointer_motions().len();

    // Requested (150,100) clamps to the nearest allowed point (119,99) but
    // relative motion reports the unclipped raw delta (120,70).
    ctl_ok(&sess, "synthetic-pointer-move 150 100");
    a.wait_relative_motion_count(1, relative_before + 1, T)
        .expect("raw relative delta");
    let event = a
        .relative_motions(1)
        .last()
        .cloned()
        .expect("relative motion record");
    assert_eq!((event.dx, event.dy), (120.0, 70.0));
    a.wait_pointer_motion_count(motions_before + 1, T)
        .expect("clamped wl_pointer.motion");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (119.0, 99.0));
    assert_eq!(pointer_position(&sess), (119, 99));

    // Raw absolute tracking continues from the previous raw position.
    ctl_ok(&sess, "synthetic-pointer-move 150 15");
    a.wait_relative_motion_count(1, relative_before + 2, T)
        .expect("raw relative delta second");
    let event = a
        .relative_motions(1)
        .last()
        .cloned()
        .expect("relative motion record");
    assert_eq!((event.dx, event.dy), (0.0, -85.0));
    a.wait_pointer_motion_count(motions_before + 2, T)
        .expect("clamped motion second");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (119.0, 20.0));
    assert_eq!(pointer_position(&sess), (119, 20));

    // Committed region change excluding the pointer deactivates confinement;
    // the persistent constraint reactivates when motion enters the new region.
    let new_region = [FixtureRegionRect::add(140, 100, 10, 10)];
    a.set_confined_pointer_region(1, Some(&new_region))
        .expect("set confined region");
    a.commit_surface_state().expect("commit confined region");
    a.wait_confined_pointer_events(1, 2, T)
        .expect("unconfined after region loss");
    assert_eq!(a.confined_pointer_events(1), vec![true, false]);
    wait_constraints(&sess, "1", "0", "confine deactivated");
    ctl_ok(&sess, "synthetic-pointer-move 145 105");
    a.wait_confined_pointer_events(1, 3, T)
        .expect("confine reactivated in new region");
    assert_eq!(a.confined_pointer_events(1), vec![true, false, true]);
    wait_constraints(&sess, "1", "1", "confine reactivated");

    // Destroying the constraint frees pointer motion.
    a.destroy_confined_pointer(1)
        .expect("destroy confined pointer");
    wait_constraints(&sess, "0", "0", "confine destroy cleanup");
    let motions_before = a.pointer_motions().len();
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    a.wait_pointer_motion_count(motions_before + 1, T)
        .expect("motion after confine destroy");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (10.0, 10.0));
    assert_eq!(pointer_position(&sess), (10, 10));
    assert_eq!(a.confined_pointer_events(1), vec![true, false, true]);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn confined_pointer_oneshot_persistent_region_reactivation_and_destroy() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    focus_pointer(&sess, &mut a, 10, 10);
    a.confine_pointer(manager, 1, None, false)
        .expect("oneshot confine pointer");
    a.wait_confined_pointer_events(1, 1, T)
        .expect("oneshot confined");
    assert_eq!(a.confined_pointer_events(1), vec![true]);
    wait_constraints(&sess, "1", "1", "oneshot confine active");

    let updated = [FixtureRegionRect::add(100, 80, 40, 30)];
    a.set_confined_pointer_region(1, Some(&updated))
        .expect("change region away from pointer");
    a.commit_surface_state().expect("commit region");
    a.wait_confined_pointer_events(1, 2, T)
        .expect("unconfined after region excludes pointer");
    assert_eq!(a.confined_pointer_events(1), vec![true, false]);
    wait_constraints(&sess, "1", "0", "oneshot confine deactivated");

    let motions_before = a.pointer_motions().len();
    ctl_ok(&sess, "synthetic-pointer-move 110 90");
    a.wait_pointer_motion_count(motions_before + 1, T)
        .expect("free motion inside new region");
    pump(&mut a);
    assert_eq!(
        a.confined_pointer_events(1),
        vec![true, false],
        "oneshot must not reactivate"
    );
    wait_constraints(&sess, "1", "0", "oneshot confine defunct");
    a.destroy_confined_pointer(1)
        .expect("destroy oneshot confined pointer");
    wait_constraints(&sess, "0", "0", "oneshot cleanup");

    a.confine_pointer(manager, 2, Some(&updated), true)
        .expect("persistent confine pointer");
    a.wait_confined_pointer_events(2, 1, T)
        .expect("persistent confined");
    assert_eq!(a.confined_pointer_events(2), vec![true]);
    wait_constraints(&sess, "1", "1", "persistent confine active");
    let next_region = [FixtureRegionRect::add(0, 0, 50, 50)];
    a.set_confined_pointer_region(2, Some(&next_region))
        .expect("change persistent region");
    a.commit_surface_state().expect("commit persistent region");
    a.wait_confined_pointer_events(2, 2, T)
        .expect("persistent unconfined");
    assert_eq!(a.confined_pointer_events(2), vec![true, false]);
    wait_constraints(&sess, "1", "0", "persistent confine deactivated");
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    a.wait_confined_pointer_events(2, 3, T)
        .expect("persistent reconfined");
    assert_eq!(a.confined_pointer_events(2), vec![true, false, true]);
    wait_constraints(&sess, "1", "1", "persistent confine reactivated");

    a.destroy_confined_pointer(2)
        .expect("destroy persistent confined pointer");
    wait_constraints(&sess, "0", "0", "persistent cleanup");
    let motions_after = a.pointer_motions().len();
    ctl_ok(&sess, "synthetic-pointer-move 80 80");
    a.wait_pointer_motion_count(motions_after + 1, T)
        .expect("free motion after destroy");
    let motion = a.pointer_motions().last().cloned().expect("motion record");
    assert_eq!((motion.x, motion.y), (80.0, 80.0));
    assert_eq!(a.confined_pointer_events(2), vec![true, false, true]);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn pointer_constraint_duplicate_surface_reports_already_constrained() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    focus_pointer(&sess, &mut a, 10, 10);
    a.lock_pointer(manager, 1, None, true)
        .expect("first lock pointer");
    a.wait_locked_pointer_events(1, 1, T)
        .expect("first lock active");
    wait_constraints(&sess, "1", "1", "first constraint active");

    a.confine_pointer(manager, 2, None, true)
        .expect("send duplicate constraint");
    assert!(
        a.wait_protocol_error(T),
        "duplicate constraint must raise a protocol error"
    );
    let (code, message) = a.protocol_error_detail().expect("protocol error detail");
    assert_eq!(code, 1, "already_constrained manager error code: {message}");
    assert!(
        message.contains("already"),
        "unexpected already_constrained message: {message:?}"
    );
    wait_constraints(&sess, "0", "0", "disconnected client constraint cleaned");

    // The authority remains healthy for another client after the error.
    let mut b = map_window(&sess, COL_B);
    ctl_ok(&sess, "synthetic-pointer-move 20 30");
    b.wait_pointer_enter_count(1, T)
        .expect("second client enters");
    assert!(b.protocol_error_detail().is_none(), "second client healthy");
    sess.quit();
}

#[test]
fn pointer_constraint_cursor_hint_bounded_destroy_and_disconnect_cleanup() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    focus_pointer(&sess, &mut a, 10, 10);
    a.lock_pointer(manager, 1, None, true)
        .expect("lock pointer");
    a.wait_locked_pointer_events(1, 1, T).expect("lock active");

    a.set_cursor_position_hint(1, 100.0, 50.0)
        .expect("valid cursor hint");
    pump(&mut a);
    assert!(a.protocol_error_detail().is_none(), "valid hint accepted");
    wait_constraints(&sess, "1", "1", "hint keeps lock active");

    for (x, y) in [
        (f64::NAN, 1.0),
        (1.0, f64::INFINITY),
        (f64::NEG_INFINITY, 2.0),
        (1.0e12, -1.0e12),
    ] {
        a.set_cursor_position_hint(1, x, y)
            .expect("send bounded/hostile hint");
        pump(&mut a);
        assert!(
            a.protocol_error_detail().is_none(),
            "hostile hint {x},{y} must not post an error"
        );
        wait_constraints(&sess, "1", "1", "hostile hint keeps lock active");
    }
    a.commit_surface_state().expect("commit hint");
    pump(&mut a);
    assert!(a.protocol_error_detail().is_none(), "hint commit safe");

    a.destroy_locked_pointer(1).expect("destroy locked pointer");
    wait_constraints(&sess, "0", "0", "constraint destroy cleanup");

    // Manager destroy is a no-op for an existing constraint.
    a.lock_pointer(manager, 2, None, true)
        .expect("second lock pointer");
    a.wait_locked_pointer_events(2, 1, T)
        .expect("second lock active");
    a.destroy_pointer_constraints_manager(manager)
        .expect("destroy manager");
    pump(&mut a);
    wait_constraints(&sess, "1", "1", "constraint survives manager destroy");
    a.destroy_locked_pointer(2).expect("destroy second lock");
    wait_constraints(&sess, "0", "0", "second constraint cleanup");

    // Client disconnect removes remaining constraints.
    let manager2 = a
        .bind_pointer_constraints_manager()
        .expect("bind second manager");
    a.lock_pointer(manager2, 3, None, true)
        .expect("third lock pointer");
    a.wait_locked_pointer_events(3, 1, T)
        .expect("third lock active");
    wait_constraints(&sess, "1", "1", "third constraint active");
    drop(a);
    wait_constraints(&sess, "0", "0", "client disconnect cleanup");
    sess.quit();
}

#[test]
fn active_pointer_constraint_deactivates_on_session_lock() {
    let mut sess = start_session();
    let mut a = map_window(&sess, COL_A);
    let manager = a
        .bind_pointer_constraints_manager()
        .expect("bind pointer constraints manager");
    focus_pointer(&sess, &mut a, 10, 10);
    a.lock_pointer(manager, 1, None, true)
        .expect("lock pointer");
    a.wait_locked_pointer_events(1, 1, T)
        .expect("lock active before session lock");
    wait_constraints(&sess, "1", "1", "lock active before session lock");

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock");
    lock.lock_and_commit(COL_LOCK, 320, 240, T)
        .expect("session lock and commit");
    a.wait_locked_pointer_events(1, 2, T)
        .expect("unlocked on session lock");
    assert_eq!(a.locked_pointer_events(1), vec![true, false]);
    wait_constraints(&sess, "1", "0", "constraint inactive while locked");
    let status = sess.status();
    assert_eq!(status["locked"], "1");
    sess.quit();
}
