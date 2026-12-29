//! Default-suite tests for bounded real `hyprland_focus_grab_v1` (v1) authority
//! support: protocol semantics, whitelist bounds, single-active grab, keyboard
//! routing/shortcut gating, pointer outside-click consumption, lock clearing,
//! surface destruction/unmap, manager/grab destroy, two-client isolation,
//! disconnect cleanup, worker replacement and agent target-bound consumption.

mod common;

use std::time::Duration;

use common::capture::{bool_field, str_field, u64_field};
use common::surface::SurfaceClient;
use common::{FixtureLayer, LockFixtureClient, SessionProc};
use pikes::core::control::{
    validate_response_envelope, ControlCommand, InputAction, InspectTarget, JsonValue,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BTN_LEFT: u32 = 272;
const KEY_A: u32 = 30;
const KEY_2: u32 = 3;
const MOD_ALT: u32 = 8;
const ANCHOR_TOP_LEFT: u32 = 1 | 4;
const ANCHOR_TOP_RIGHT: u32 = 1 | 8;
const POPUP_COL: [u8; 4] = [0x20, 0x40, 0xE0, 0xFF];
const BAR_COL: [u8; 4] = [0x1A, 0x2B, 0x3C, 0xFF];
const WIN_COL: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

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

fn wait_quiet(sess: &SessionProc, what: &str) {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("wm_tx_pending").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
}

fn focus_grab_active(sess: &SessionProc) -> bool {
    sess.status().get("focus_grab_active").map(String::as_str) == Some("1")
}

fn wait_focus_grab_active(sess: &SessionProc, active: bool, what: &str) {
    let expected = if active { "1" } else { "0" };
    sess.wait_status(
        |s| s.get("focus_grab_active").map(String::as_str) == Some(expected),
        T,
        what,
    );
}

fn map_layer(
    client: &mut SurfaceClient,
    label: usize,
    layer: FixtureLayer,
    anchor: u32,
    width: u32,
    height: u32,
    color: [u8; 4],
) -> Result<(), String> {
    client.create_layer_surface(label, layer, "pikes.focus.grab")?;
    client.layer_set_anchor(label, anchor)?;
    client.layer_set_size(label, width, height)?;
    client.layer_set_exclusive_zone(label, -1)?;
    client.layer_set_keyboard_interactivity(label, 0)?;
    client.commit_empty(label)?;
    client.wait_layer_configure(label, 1, T)?;
    let serial = client
        .layer_configures(label)
        .last()
        .map(|configure| configure.0)
        .ok_or_else(|| format!("layer {label} missing configure"))?;
    client.ack_layer_configure(label, serial)?;
    client.commit_solid(label, color, width, height)?;
    client.roundtrip()?;
    Ok(())
}

fn map_toplevel(
    client: &mut SurfaceClient,
    label: usize,
    app_id: &str,
    width: u32,
    height: u32,
    color: [u8; 4],
) -> Result<(), String> {
    client.create_toplevel(label, app_id)?;
    client.commit_empty(label)?;
    client.wait_configure(label, 1, T)?;
    client.ack_latest_configure(label)?;
    client.commit_solid(label, color, width, height)?;
    client.roundtrip()?;
    Ok(())
}

fn map_popup_and_bar(client: &mut SurfaceClient) -> Result<(u32, u32), String> {
    map_layer(
        client,
        10,
        FixtureLayer::Overlay,
        ANCHOR_TOP_LEFT,
        100,
        60,
        POPUP_COL,
    )?;
    map_layer(
        client,
        11,
        FixtureLayer::Top,
        ANCHOR_TOP_RIGHT,
        120,
        30,
        BAR_COL,
    )?;
    Ok((client.surface_id(10)?, client.surface_id(11)?))
}

fn wait_keyboard_enter(client: &mut SurfaceClient, surface_id: u32, what: &str) {
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(surface_id),
            T,
            what,
        )
        .unwrap_or_else(|e| panic!("{what}: {e}; enters={:?}", client.keyboard_enters()));
}

fn pointer_move(sess: &SessionProc, x: i32, y: i32) {
    ctl_ok(sess, &format!("synthetic-pointer-move {x} {y}"));
}

fn pointer_press(sess: &SessionProc, button: u32) -> String {
    ctl_ok(sess, &format!("synthetic-pointer-button {button} pressed"))
}

fn pointer_release(sess: &SessionProc, button: u32) {
    ctl_ok(sess, &format!("synthetic-pointer-button {button} released"));
}

fn wait_connections_at_most(sess: &SessionProc, baseline: usize, what: &str) {
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count <= baseline)
        },
        T,
        what,
    );
}

#[test]
fn focus_grab_basic_pointer_whitelist_motion_and_outside_click() {
    let mut sess = start_wm();
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    assert_eq!(
        client.advertised_global_version("hyprland_focus_grab_manager_v1"),
        Some(1)
    );
    map_toplevel(&mut client, 1, "pikes.focus.win", 200, 120, WIN_COL).expect("map toplevel");
    let (popup_id, _bar_id) = map_popup_and_bar(&mut client).expect("map layers");
    wait_quiet(&sess, "popup/bar mapped");
    let toplevel_id = client.surface_id(1).expect("toplevel id");

    let manager = client.bind_focus_grab_manager().expect("bind manager");
    client.create_focus_grab(manager, 100).expect("create grab");
    client.focus_grab_add_surface(100, 10).expect("add popup");
    client.focus_grab_add_surface(100, 11).expect("add bar");
    client.focus_grab_commit(100).expect("commit grab");
    client.roundtrip().expect("grab active roundtrip");
    wait_focus_grab_active(&sess, true, "focus grab active");
    assert_eq!(sess.status()["focus_grab_grabs"], "1");

    // Highest-stacking whitelisted surface (Overlay popup) receives keyboard
    // focus even with keyboard_interactivity None.
    wait_keyboard_enter(&mut client, popup_id, "popup keyboard focus");

    // Synthetic key is delivered to the whitelisted popup client.
    let keys_before = client.keyboard_keys().len();
    let press = ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    assert!(
        !press.contains("consumed"),
        "focus-grab key must reach the client, not WM: {press}"
    );
    client
        .wait_until(
            |s| s.keyboard_keys.len() >= keys_before + 2,
            T,
            "focus grab key delivery",
        )
        .expect("key delivery");
    assert_eq!(client.keyboard_enters().last().copied(), Some(popup_id));

    // Click inside the whitelisted popup is delivered normally and does not
    // clear the grab.
    pointer_move(&sess, 30, 30);
    let buttons_before = client.pointer_buttons().len();
    let inside_press = pointer_press(&sess, BTN_LEFT);
    pointer_release(&sess, BTN_LEFT);
    assert!(
        !inside_press.contains("consumed"),
        "inside-whitelist click must deliver: {inside_press}"
    );
    client
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before + 2,
            T,
            "inside whitelist click delivery",
        )
        .expect("inside click");
    assert_eq!(client.focus_grab_cleared(100), 0);
    assert!(focus_grab_active(&sess));

    // Pointer motion outside the whitelist does not clear the grab.
    let buttons_before_move = client.pointer_buttons().len();
    for _ in 0..3 {
        pointer_move(&sess, 160, 180);
    }
    client.pump(Duration::from_millis(30)).expect("pump motion");
    assert_eq!(client.focus_grab_cleared(100), 0);
    assert!(focus_grab_active(&sess));
    assert_eq!(client.pointer_buttons().len(), buttons_before_move);

    // Outside click clears the active grab, emits `cleared`, consumes the
    // press (no button delivered to the underlying toplevel) and restores
    // keyboard focus to the toplevel.
    let outside = pointer_press(&sess, BTN_LEFT);
    assert!(
        outside.contains("consumed"),
        "outside click must be consumed: {outside}"
    );
    pointer_release(&sess, BTN_LEFT);
    client
        .wait_focus_grab_cleared(100, 1, T)
        .expect("cleared on outside click");
    client
        .pump(Duration::from_millis(30))
        .expect("pump outside click");
    assert_eq!(client.pointer_buttons().len(), buttons_before_move);
    wait_focus_grab_active(&sess, false, "grab cleared by outside click");
    wait_keyboard_enter(
        &mut client,
        toplevel_id,
        "keyboard focus restored to toplevel",
    );
    assert_eq!(client.focus_grab_cleared(100), 1);
    sess.quit();
}

#[test]
fn focus_grab_pending_commit_duplicates_surface_destroy_and_grab_destroy() {
    let mut sess = start_wm();
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    map_toplevel(&mut client, 1, "pikes.focus.win2", 200, 120, WIN_COL).expect("map toplevel");
    let (popup_id, bar_id) = map_popup_and_bar(&mut client).expect("map layers");
    wait_quiet(&sess, "layers mapped");
    let toplevel_id = client.surface_id(1).expect("toplevel id");

    let manager = client.bind_focus_grab_manager().expect("bind manager");
    client.create_focus_grab(manager, 100).expect("create grab");
    client.focus_grab_add_surface(100, 10).expect("add popup");
    client.focus_grab_add_surface(100, 11).expect("add bar");
    client.focus_grab_commit(100).expect("commit");
    client.roundtrip().expect("roundtrip");
    wait_focus_grab_active(&sess, true, "grab active");
    wait_keyboard_enter(&mut client, popup_id, "popup focus");

    // Duplicate additions and duplicate stable commits do not churn.
    let enters_before = client.keyboard_enters().len();
    client.focus_grab_add_surface(100, 10).expect("dup popup");
    client.focus_grab_add_surface(100, 11).expect("dup bar");
    client.focus_grab_commit(100).expect("stable commit");
    client.roundtrip().expect("roundtrip stable commit");
    client.pump(Duration::from_millis(30)).expect("pump stable");
    assert_eq!(client.keyboard_enters().len(), enters_before);
    assert_eq!(client.focus_grab_cleared(100), 0);

    // Remove before commit is staged: active/committed state does not change
    // until commit, then keyboard switches to the remaining whitelisted surface.
    client
        .focus_grab_remove_surface(100, 10)
        .expect("remove popup pending");
    client.roundtrip().expect("roundtrip pending remove");
    assert!(focus_grab_active(&sess));
    assert_eq!(client.keyboard_enters().last().copied(), Some(popup_id));
    client
        .focus_grab_add_surface(100, 11)
        .expect("dup bar pending");
    client.focus_grab_commit(100).expect("commit popup removal");
    client.roundtrip().expect("roundtrip remove commit");
    wait_keyboard_enter(
        &mut client,
        bar_id,
        "bar keyboard focus after popup removed",
    );
    assert_eq!(client.focus_grab_cleared(100), 0);

    // Remove last surface pending without commit: still active; commit empty
    // deactivates and emits cleared.
    client
        .focus_grab_remove_surface(100, 11)
        .expect("remove bar pending");
    client.roundtrip().expect("roundtrip pending bar remove");
    assert!(focus_grab_active(&sess));
    client.focus_grab_commit(100).expect("commit empty");
    client
        .wait_focus_grab_cleared(100, 1, T)
        .expect("cleared on commit empty");
    wait_focus_grab_active(&sess, false, "grab inert after commit empty");
    wait_keyboard_enter(&mut client, toplevel_id, "toplevel focus after empty");

    // Re-add both and commit active again; clear count stays at 1.
    client
        .focus_grab_add_surface(100, 10)
        .expect("re-add popup");
    client.focus_grab_add_surface(100, 11).expect("re-add bar");
    client.focus_grab_commit(100).expect("re-activate");
    client.roundtrip().expect("roundtrip re-activate");
    wait_focus_grab_active(&sess, true, "grab re-activated");
    wait_keyboard_enter(&mut client, popup_id, "popup focus re-activated");
    assert_eq!(client.focus_grab_cleared(100), 1);

    // Unmapping a whitelisted layer surface removes it from committed; the
    // active grab switches keyboard focus to the remaining mapped surface.
    client.commit_null(10).expect("unmap popup");
    client.roundtrip().expect("roundtrip popup unmap");
    wait_keyboard_enter(&mut client, bar_id, "bar focus after popup unmap");
    assert_eq!(client.focus_grab_cleared(100), 1);
    assert!(focus_grab_active(&sess));

    // Destroying the last layer surface unmaps/removes it: active grab clears.
    client
        .destroy_layer_surface_object(11)
        .expect("destroy bar layer object");
    client.roundtrip().expect("roundtrip bar destroy");
    client
        .wait_focus_grab_cleared(100, 2, T)
        .expect("cleared on surface unmap empty");
    wait_focus_grab_active(&sess, false, "grab inert after surface unmap");
    wait_keyboard_enter(&mut client, toplevel_id, "toplevel focus after unmap");

    // Surface destruction also removes it from committed and clears.
    map_layer(
        &mut client,
        12,
        FixtureLayer::Overlay,
        ANCHOR_TOP_LEFT,
        60,
        40,
        WIN_COL,
    )
    .expect("map third layer");
    let third_id = client.surface_id(12).expect("third id");
    client
        .create_focus_grab(manager, 101)
        .expect("create grab 101");
    client.focus_grab_add_surface(101, 12).expect("add third");
    client.focus_grab_commit(101).expect("commit third");
    client.roundtrip().expect("roundtrip third");
    wait_focus_grab_active(&sess, true, "grab 101 active");
    wait_keyboard_enter(&mut client, third_id, "third layer focus");
    client.destroy_wl_surface(12).expect("destroy wl_surface");
    client
        .wait_focus_grab_cleared(101, 1, T)
        .expect("cleared after wl_surface destroy");
    wait_focus_grab_active(&sess, false, "grab 101 inert after destroy");

    // Re-activate grab 101 with the surviving popup? popup was unmapped; map a
    // fresh layer surface, then destroy the grab object: deactivates without
    // emitting cleared to the destroyed object.
    map_layer(
        &mut client,
        13,
        FixtureLayer::Overlay,
        ANCHOR_TOP_LEFT,
        50,
        30,
        BAR_COL,
    )
    .expect("map fourth");
    let fourth_id = client.surface_id(13).expect("fourth id");
    client
        .focus_grab_add_surface(101, 13)
        .expect("add fourth pending");
    client.focus_grab_commit(101).expect("commit fourth");
    client.roundtrip().expect("roundtrip fourth");
    wait_focus_grab_active(&sess, true, "grab 101 active again");
    wait_keyboard_enter(&mut client, fourth_id, "fourth layer focus");
    client.destroy_focus_grab(101).expect("destroy grab object");
    client.roundtrip().expect("roundtrip destroy grab");
    wait_focus_grab_active(&sess, false, "grab destroyed deactivates");
    wait_keyboard_enter(
        &mut client,
        toplevel_id,
        "toplevel focus after grab destroy",
    );
    assert_eq!(client.focus_grab_cleared(101), 1);
    sess.quit();
}

#[test]
fn focus_grab_keyboard_wm_shortcuts_and_lock_clearing() {
    let mut sess = start_wm();
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    map_toplevel(&mut client, 1, "pikes.focus.shortcut", 200, 120, WIN_COL).expect("map toplevel");
    let (popup_id, _bar_id) = map_popup_and_bar(&mut client).expect("map layers");
    wait_quiet(&sess, "mapped");

    let manager = client.bind_focus_grab_manager().expect("bind manager");
    client.create_focus_grab(manager, 100).expect("create grab");
    client.focus_grab_add_surface(100, 10).expect("add popup");
    client.focus_grab_add_surface(100, 11).expect("add bar");
    client.focus_grab_commit(100).expect("commit grab");
    client.roundtrip().expect("roundtrip");
    wait_focus_grab_active(&sess, true, "grab active");
    wait_keyboard_enter(&mut client, popup_id, "popup focus");

    // Alt+2 WM shortcut is not consumed while the focus grab is active; the
    // key reaches the whitelisted client and the workspace does not change.
    let keys_before = client.keyboard_keys().len();
    ctl_ok(&sess, &format!("synthetic-modifiers {MOD_ALT} 0 0 0"));
    let press = ctl_ok(&sess, &format!("synthetic-key {KEY_2} pressed"));
    assert!(
        !press.contains("consumed"),
        "WM shortcut must not steal focus-grab keys: {press}"
    );
    ctl_ok(&sess, &format!("synthetic-key {KEY_2} released"));
    ctl_ok(&sess, "synthetic-modifiers 0 0 0 0");
    client
        .wait_until(
            |s| s.keyboard_keys.len() >= keys_before + 2,
            T,
            "shortcut key delivered to grab client",
        )
        .expect("shortcut key delivery");
    assert_eq!(sess.status()["workspace"], "1");

    // Locking clears the active grab (`cleared` emitted) and suppresses
    // activation while locked.
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "lock phase locked",
    );
    client
        .wait_focus_grab_cleared(100, 1, T)
        .expect("lock clears active focus grab");
    wait_focus_grab_active(&sess, false, "grab cleared by lock");
    client
        .focus_grab_add_surface(100, 10)
        .expect("add while locked");
    client
        .focus_grab_add_surface(100, 11)
        .expect("add bar while locked");
    client.focus_grab_commit(100).expect("commit while locked");
    client.roundtrip().expect("roundtrip locked commit");
    client.pump(Duration::from_millis(30)).expect("pump locked");
    assert!(
        !focus_grab_active(&sess),
        "focus grab must not activate while locked"
    );
    assert_eq!(client.focus_grab_cleared(100), 1);

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "lock phase unlocked",
    );
    wait_quiet(&sess, "unlocked quiet");
    assert!(!focus_grab_active(&sess));
    // The client can create/commit a fresh grab after unlock.
    client
        .create_focus_grab(manager, 102)
        .expect("create fresh grab");
    client
        .focus_grab_add_surface(102, 10)
        .expect("add popup fresh");
    client
        .focus_grab_add_surface(102, 11)
        .expect("add bar fresh");
    client.focus_grab_commit(102).expect("commit fresh");
    client.roundtrip().expect("roundtrip fresh");
    wait_focus_grab_active(&sess, true, "fresh grab active after unlock");
    wait_keyboard_enter(&mut client, popup_id, "popup focus fresh grab");
    pointer_move(&sess, 160, 180);
    let outside = pointer_press(&sess, BTN_LEFT);
    assert!(outside.contains("consumed"), "outside consumed: {outside}");
    pointer_release(&sess, BTN_LEFT);
    client
        .wait_focus_grab_cleared(102, 1, T)
        .expect("fresh grab cleared outside");
    wait_focus_grab_active(&sess, false, "fresh grab cleared");
    sess.quit();
}

#[test]
fn focus_grab_two_clients_disconnect_and_single_active() {
    let mut sess = start_wm();
    let mut a = SurfaceClient::connect(&sess.socket_path, false).expect("connect A");
    let mut b = SurfaceClient::connect(&sess.socket_path, false).expect("connect B");
    map_layer(
        &mut a,
        10,
        FixtureLayer::Overlay,
        ANCHOR_TOP_LEFT,
        80,
        50,
        POPUP_COL,
    )
    .expect("A layer");
    map_layer(
        &mut b,
        10,
        FixtureLayer::Overlay,
        ANCHOR_TOP_LEFT,
        80,
        50,
        BAR_COL,
    )
    .expect("B layer");
    wait_quiet(&sess, "two clients mapped");

    let ma = a.bind_focus_grab_manager().expect("A manager");
    let mb = b.bind_focus_grab_manager().expect("B manager");
    a.create_focus_grab(ma, 100).expect("A grab");
    a.focus_grab_add_surface(100, 10).expect("A add");
    a.focus_grab_commit(100).expect("A commit");
    a.roundtrip().expect("A roundtrip");
    wait_focus_grab_active(&sess, true, "A active");

    // Single active focus grab globally: B activating clears A.
    b.create_focus_grab(mb, 200).expect("B grab");
    b.focus_grab_add_surface(200, 10).expect("B add");
    b.focus_grab_commit(200).expect("B commit");
    b.roundtrip().expect("B roundtrip");
    a.wait_focus_grab_cleared(100, 1, T)
        .expect("A cleared by B activation");
    assert!(focus_grab_active(&sess));
    assert_eq!(sess.status()["focus_grab_grabs"], "2");

    // B outside click clears B only.
    pointer_move(&sess, 200, 200);
    let outside = pointer_press(&sess, BTN_LEFT);
    assert!(
        outside.contains("consumed"),
        "B outside consumed: {outside}"
    );
    pointer_release(&sess, BTN_LEFT);
    b.wait_focus_grab_cleared(200, 1, T)
        .expect("B cleared outside");
    wait_focus_grab_active(&sess, false, "no active grab after B clear");
    assert_eq!(a.focus_grab_cleared(100), 1);

    // A can re-commit its still-live grab and becomes active again.
    a.focus_grab_add_surface(100, 10).expect("A re-add");
    a.focus_grab_commit(100).expect("A re-commit");
    a.roundtrip().expect("A re-commit roundtrip");
    wait_focus_grab_active(&sess, true, "A active again");

    // Disconnecting B drops its grab; A's active grab remains intact and its
    // cleared count does not change.
    drop(b);
    sess.wait_status(
        |s| s.get("focus_grab_grabs").map(String::as_str) == Some("1"),
        T,
        "B disconnect removes B grab",
    );
    assert!(focus_grab_active(&sess));
    assert_eq!(a.focus_grab_cleared(100), 1);

    // Disconnecting the active grab's owner deactivates cleanly.
    drop(a);
    sess.wait_status(
        |s| {
            s.get("focus_grab_active").map(String::as_str) == Some("0")
                && s.get("focus_grab_grabs").map(String::as_str) == Some("0")
        },
        T,
        "A disconnect clears active grab",
    );
    wait_connections_at_most(&sess, 0, "both clients disconnected");
    sess.quit();
}

#[test]
fn focus_grab_worker_recovery_preserves_active_grab() {
    let mut sess = start_wm();
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    map_toplevel(&mut client, 1, "pikes.focus.worker", 200, 120, WIN_COL).expect("map toplevel");
    let (popup_id, _) = map_popup_and_bar(&mut client).expect("map layers");
    wait_quiet(&sess, "mapped");
    let toplevel_id = client.surface_id(1).expect("toplevel id");

    let manager = client.bind_focus_grab_manager().expect("bind manager");
    client.create_focus_grab(manager, 100).expect("create grab");
    client.focus_grab_add_surface(100, 10).expect("add popup");
    client.focus_grab_add_surface(100, 11).expect("add bar");
    client.focus_grab_commit(100).expect("commit");
    client.roundtrip().expect("roundtrip");
    wait_focus_grab_active(&sess, true, "grab active pre-kill");
    wait_keyboard_enter(&mut client, popup_id, "popup focus pre-kill");

    let epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    let recovered = sess.status();
    assert_eq!(recovered["focus_grab_active"], "1");
    assert_eq!(recovered["focus_grab_grabs"], "1");
    client
        .pump(Duration::from_millis(30))
        .expect("pump recovered");
    assert_eq!(client.focus_grab_cleared(100), 0);
    // Pointer motion does not clear; outside click still clears the
    // authority-owned grab and emits cleared on the original connection.
    pointer_move(&sess, 160, 180);
    client.pump(Duration::from_millis(30)).expect("pump motion");
    assert_eq!(client.focus_grab_cleared(100), 0);
    let outside = pointer_press(&sess, BTN_LEFT);
    assert!(outside.contains("consumed"), "outside consumed: {outside}");
    pointer_release(&sess, BTN_LEFT);
    client
        .wait_focus_grab_cleared(100, 1, T)
        .expect("cleared after worker recovery");
    wait_focus_grab_active(&sess, false, "grab cleared after recovery");
    wait_keyboard_enter(
        &mut client,
        toplevel_id,
        "toplevel focus after recovery clear",
    );
    sess.quit();
}

#[test]
fn focus_grab_manager_destroy_keeps_grab_and_bounds_fail_closed() {
    let mut sess = start_wm();
    let baseline: usize = sess.status()["active_connections"]
        .parse()
        .expect("baseline connections");

    // Manager destroy keeps the grab object alive and active.
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    map_layer(
        &mut client,
        10,
        FixtureLayer::Overlay,
        ANCHOR_TOP_LEFT,
        80,
        50,
        POPUP_COL,
    )
    .expect("map layer");
    wait_quiet(&sess, "layer mapped");
    let manager = client.bind_focus_grab_manager().expect("bind manager");
    client.create_focus_grab(manager, 100).expect("create grab");
    client.focus_grab_add_surface(100, 10).expect("add surface");
    client.focus_grab_commit(100).expect("commit");
    client.roundtrip().expect("roundtrip");
    wait_focus_grab_active(&sess, true, "grab active");
    client
        .destroy_focus_grab_manager(manager)
        .expect("destroy manager");
    client.roundtrip().expect("roundtrip manager destroy");
    assert!(
        focus_grab_active(&sess),
        "manager destroy must keep grab valid"
    );
    // Grab still emits cleared on outside click after manager destroy.
    pointer_move(&sess, 200, 200);
    let outside = pointer_press(&sess, BTN_LEFT);
    assert!(outside.contains("consumed"), "outside consumed: {outside}");
    pointer_release(&sess, BTN_LEFT);
    client
        .wait_focus_grab_cleared(100, 1, T)
        .expect("cleared after manager destroy");
    wait_focus_grab_active(&sess, false, "grab cleared after manager destroy");
    // The per-connection manager slot was freed by destroy.
    let replacement = client
        .bind_focus_grab_manager()
        .expect("rebind manager after destroy");
    client.roundtrip().expect("roundtrip replacement manager");
    client
        .create_focus_grab(replacement, 101)
        .expect("create grab 101");
    client
        .focus_grab_add_surface(101, 10)
        .expect("add surface 101");
    client.focus_grab_commit(101).expect("commit 101");
    client.roundtrip().expect("roundtrip 101");
    wait_focus_grab_active(&sess, true, "grab 101 active");
    drop(client);
    wait_connections_at_most(&sess, baseline, "manager test client cleanup");

    // Per-manager grab bound is 4; 5th create_grab fails closed.
    let mut per_manager = SurfaceClient::connect(&sess.socket_path, false).expect("connect pm");
    let m = per_manager
        .bind_focus_grab_manager()
        .expect("bind pm manager");
    for label in 0..4 {
        per_manager
            .create_focus_grab(m, label)
            .expect("create within manager bound");
    }
    per_manager.roundtrip().expect("4 grabs roundtrip");
    per_manager
        .create_focus_grab(m, 4)
        .expect("5th grab request");
    assert!(
        per_manager.wait_protocol_error(T).is_some(),
        "5th per-manager grab must fail closed with protocol error"
    );
    drop(per_manager);
    wait_connections_at_most(&sess, baseline, "per-manager overflow cleanup");

    // Per-connection grab bound is 8 (2 managers x 4 grabs); 9th fails closed.
    let mut per_conn = SurfaceClient::connect(&sess.socket_path, false).expect("connect pc");
    let m0 = per_conn.bind_focus_grab_manager().expect("bind m0");
    let m1 = per_conn.bind_focus_grab_manager().expect("bind m1");
    for label in 0..4 {
        per_conn
            .create_focus_grab(m0, label)
            .expect("create m0 grab");
    }
    for label in 4..8 {
        per_conn
            .create_focus_grab(m1, label)
            .expect("create m1 grab");
    }
    per_conn.roundtrip().expect("8 grabs roundtrip");
    per_conn.create_focus_grab(m1, 8).expect("9th grab request");
    assert!(
        per_conn.wait_protocol_error(T).is_some(),
        "9th per-connection grab must fail closed with protocol error"
    );
    drop(per_conn);
    wait_connections_at_most(&sess, baseline, "per-connection overflow cleanup");

    // Surface whitelist bound is 32; 33rd distinct surface fails closed.
    let mut surfaces = SurfaceClient::connect(&sess.socket_path, false).expect("connect s");
    let ms = surfaces.bind_focus_grab_manager().expect("bind s manager");
    surfaces.create_focus_grab(ms, 0).expect("create s grab");
    for label in 1000..1032 {
        surfaces.create_plain_surface(label).expect("plain surface");
        surfaces
            .focus_grab_add_surface(0, label)
            .expect("add surface within bound");
    }
    surfaces.roundtrip().expect("32 surfaces roundtrip");
    surfaces
        .create_plain_surface(1032)
        .expect("33rd plain surface");
    surfaces
        .focus_grab_add_surface(0, 1032)
        .expect("33rd surface request");
    assert!(
        surfaces.wait_protocol_error(T).is_some(),
        "33rd whitelist surface must fail closed with protocol error"
    );
    drop(surfaces);
    wait_connections_at_most(&sess, baseline, "surface overflow cleanup");

    // Per-connection manager bound is 4; 5th manager bind fails closed.
    let mut managers = SurfaceClient::connect(&sess.socket_path, false).expect("connect m");
    for _ in 0..4 {
        managers
            .bind_focus_grab_manager()
            .expect("bind within bound");
    }
    managers
        .bind_focus_grab_manager()
        .expect("5th manager request");
    assert!(
        managers.wait_protocol_error(T).is_some(),
        "5th per-connection manager must fail closed with protocol error"
    );
    drop(managers);
    wait_connections_at_most(&sess, baseline, "manager overflow cleanup");

    // Global manager bound is 16 (4 connections x 4 managers); 17th fails.
    let mut global_clients = Vec::new();
    for _ in 0..4 {
        let mut c = SurfaceClient::connect(&sess.socket_path, false).expect("connect global");
        for _ in 0..4 {
            c.bind_focus_grab_manager().expect("global manager bind");
        }
        c.roundtrip().expect("global managers roundtrip");
        global_clients.push(c);
    }
    let mut over = SurfaceClient::connect(&sess.socket_path, false).expect("connect over");
    over.bind_focus_grab_manager()
        .expect("17th manager request");
    assert!(
        over.wait_protocol_error(T).is_some(),
        "17th global manager must fail closed with protocol error"
    );
    drop(over);
    drop(global_clients);
    wait_connections_at_most(&sess, baseline, "global manager cleanup");

    // Global grab bound is 32 (4 clients x 2 managers x 4 grabs); next fails.
    let mut grab_clients = Vec::new();
    for _ in 0..4 {
        let mut c = SurfaceClient::connect(&sess.socket_path, false).expect("connect global grab");
        let m0 = c.bind_focus_grab_manager().expect("global grab m0");
        let m1 = c.bind_focus_grab_manager().expect("global grab m1");
        for label in 0..4 {
            c.create_focus_grab(m0, label)
                .expect("global grab m0 create");
        }
        for label in 4..8 {
            c.create_focus_grab(m1, label)
                .expect("global grab m1 create");
        }
        c.roundtrip().expect("32 grabs roundtrip");
        grab_clients.push(c);
    }
    let mut grab_over =
        SurfaceClient::connect(&sess.socket_path, false).expect("connect grab over");
    let mo = grab_over
        .bind_focus_grab_manager()
        .expect("bind over manager");
    grab_over
        .create_focus_grab(mo, 0)
        .expect("33rd grab request");
    assert!(
        grab_over.wait_protocol_error(T).is_some(),
        "33rd global grab must fail closed with protocol error"
    );
    drop(grab_over);
    drop(grab_clients);
    wait_connections_at_most(&sess, baseline, "global grab cleanup");
    assert_eq!(sess.status()["phase"], "running");
    sess.quit();
}

#[test]
fn focus_grab_wrong_client_surface_add_is_rejected_and_isolated() {
    let mut sess = start_wm();
    let mut b = SurfaceClient::connect(&sess.socket_path, false).expect("connect B");
    let mut a = SurfaceClient::connect(&sess.socket_path, false).expect("connect A");
    map_layer(
        &mut a,
        10,
        FixtureLayer::Overlay,
        ANCHOR_TOP_LEFT,
        80,
        50,
        POPUP_COL,
    )
    .expect("A layer");
    wait_quiet(&sess, "wrong-client mapped");
    let ma = a.bind_focus_grab_manager().expect("A manager");
    a.create_focus_grab(ma, 100).expect("A grab");
    a.focus_grab_add_surface(100, 10).expect("A add");
    a.focus_grab_commit(100).expect("A commit");
    a.roundtrip().expect("A roundtrip");
    wait_focus_grab_active(&sess, true, "A active");

    // B has no surfaces, so A's surface protocol id is not in B's object map;
    // injecting a raw add_surface naming it must fail closed on B's connection
    // without affecting A's active grab.
    let mb = b.bind_focus_grab_manager().expect("B manager");
    b.create_focus_grab(mb, 200).expect("B grab");
    b.roundtrip().expect("B grab roundtrip");
    let foreign_surface = a.surface_id(10).expect("A surface protocol id");
    b.send_foreign_add_surface_raw(200, foreign_surface)
        .expect("send raw foreign add_surface");
    let rejected =
        b.wait_protocol_error(Duration::from_millis(300)).is_some() || b.roundtrip().is_err();
    assert!(rejected, "wrong-client surface id must be rejected");
    drop(b);
    sess.wait_status(
        |s| s.get("focus_grab_grabs").map(String::as_str) == Some("1"),
        T,
        "wrong-client connection removed",
    );
    assert!(focus_grab_active(&sess));
    assert_eq!(a.focus_grab_cleared(100), 0);
    // A's active grab still clears on outside click.
    pointer_move(&sess, 200, 200);
    let outside = pointer_press(&sess, BTN_LEFT);
    assert!(outside.contains("consumed"), "outside consumed: {outside}");
    pointer_release(&sess, BTN_LEFT);
    a.wait_focus_grab_cleared(100, 1, T)
        .expect("A cleared after wrong-client rejection");
    wait_focus_grab_active(&sess, false, "A cleared");
    sess.quit();
}

fn canonical_input(sess: &SessionProc, request_json: &str) -> (String, JsonValue) {
    let raw = sess.control(request_json);
    let value = validate_response_envelope(raw.trim())
        .unwrap_or_else(|e| panic!("non-canonical input response {raw:?}: {e}"));
    (raw, value)
}

fn window_id_for_app(sess: &SessionProc, app_id: &str) -> u64 {
    let workspace = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    });
    let windows = common::capture::array_field(&workspace, "windows");
    windows
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .and_then(|window| window.field("window_id").and_then(JsonValue::as_u64))
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"))
}

fn session_id(sess: &SessionProc) -> String {
    let workspace = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    });
    str_field(&workspace, "authority_session_id").to_string()
}

#[test]
fn focus_grab_agent_target_bound_input_consumes_outside_click() {
    let exe = std::fs::canonicalize(std::env::current_exe().expect("current test exe"))
        .expect("canonical test exe");
    let spec = format!("{},input", exe.display());
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    sess.wait_epoch_running(1, T);

    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    map_toplevel(&mut client, 1, "pikes.focus.agent", 200, 120, WIN_COL).expect("map target");
    let (popup_id, _) = map_popup_and_bar(&mut client).expect("map layers");
    wait_quiet(&sess, "agent focus mapped");
    let manager = client.bind_focus_grab_manager().expect("bind manager");
    client.create_focus_grab(manager, 100).expect("create grab");
    client.focus_grab_add_surface(100, 10).expect("add popup");
    client.focus_grab_add_surface(100, 11).expect("add bar");
    client.focus_grab_commit(100).expect("commit");
    client.roundtrip().expect("roundtrip");
    wait_focus_grab_active(&sess, true, "grab active");
    wait_keyboard_enter(&mut client, popup_id, "popup focus");

    let win_id = window_id_for_app(&sess, "pikes.focus.agent");
    let session = session_id(&sess);
    let buttons_before = client.pointer_buttons().len();
    let command = ControlCommand::Input {
        window_id: win_id,
        expected_layout_generation: None,
        expected_hierarchy_generation: None,
        expected_session_id: session,
        action: InputAction::PointerClick {
            x: 150,
            y: 100,
            button: BTN_LEFT,
        },
    };
    let (_, reply) = canonical_input(&sess, &command.render_request_json());
    assert!(bool_field(&reply, "ok"), "agent input failed: {reply:?}");
    assert_eq!(str_field(&reply, "status"), "consumed");
    client
        .wait_focus_grab_cleared(100, 1, T)
        .expect("agent outside click clears grab");
    client
        .pump(Duration::from_millis(30))
        .expect("pump agent click");
    assert_eq!(
        client.pointer_buttons().len(),
        buttons_before,
        "consumed agent outside click must not deliver a button"
    );
    wait_focus_grab_active(&sess, false, "grab cleared by agent click");
    let _ = u64_field(&reply, "dispatched_events");
    sess.quit();
}
