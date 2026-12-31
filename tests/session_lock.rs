//! M1.4 fail-closed ext-session-lock protocol, input isolation, lock-client
//! loss policy, stale-worker rejection and unlock restoration tests using
//! deterministic real Wayland SHM clients (no real applications).

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use common::{
    expected_output, expected_solid_scene, expected_solid_scene_with_borders, parse_layer_layout,
    parse_usable_area, parse_wm_layout, wait_until, FixtureClient, FixtureLayer,
    LayerFixtureClient, LockFixtureClient, SessionProc, SolidLayer, WmFixtureClient,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const LOCK_COL2: [u8; 4] = [0x65, 0x43, 0x21, 0xFF];
const SECURE_BLANK: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];
const WIN_A: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const WIN_B: [u8; 4] = [0x74, 0x84, 0x94, 0xFF];
const WIN_B2: [u8; 4] = [0x95, 0x85, 0x75, 0xFF];
const PANEL_COL: [u8; 4] = [0x11, 0x22, 0x33, 0xFF];
const PANEL_COL2: [u8; 4] = [0x33, 0x22, 0x11, 0xFF];
const OVERLAY_COL: [u8; 4] = [0x91, 0xA2, 0xB3, 0xFF];

const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_H: u32 = 35;
const MOD_ALT: u32 = 8;
const BTN_LEFT: u32 = 272;

const ANCHOR_TOP: u32 = 1;
const ANCHOR_LEFT: u32 = 4;
const ANCHOR_RIGHT: u32 = 8;
const ANCHOR_TOP_LEFT: u32 = ANCHOR_TOP | ANCHOR_LEFT;
const ANCHOR_TOP_SIDES: u32 = ANCHOR_TOP | ANCHOR_LEFT | ANCHOR_RIGHT;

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

fn wait_lock_phase(sess: &SessionProc, phase: &str, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(|s| s.get("lock_phase").is_some_and(|v| v == phase), T, what)
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    )
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

static NEXT_HOLD: AtomicU64 = AtomicU64::new(1);

fn test_hold_path(label: &str) -> PathBuf {
    let n = NEXT_HOLD.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "pikes-lock-hold-{}-{}-{}",
        label,
        std::process::id(),
        n
    ))
}

fn parse_ctl_nonce(response: &str) -> u64 {
    response
        .lines()
        .find_map(|line| {
            let trimmed = line.trim();
            let start = trimmed.find("nonce=")? + "nonce=".len();
            trimmed[start..]
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u64>().ok())
        })
        .unwrap_or_else(|| panic!("missing ctl nonce in {response:?}"))
}

fn synth_key(sess: &SessionProc, keycode: u32) -> String {
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        press.contains("applied") || press.contains("consumed") || press.contains("no-focus"),
        "key press {keycode} unexpected: {press}"
    );
    assert!(
        release.contains("applied") || release.contains("consumed") || release.contains("no-focus"),
        "key release {keycode} unexpected: {release}"
    );
    press
}

fn assert_lock_focus(sess: &SessionProc, what: &str) {
    sess.wait_status(
        |s| {
            s.get("lock_surface_keys")
                .is_some_and(|keys| !keys.is_empty() && keys != "-")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        what,
    );
}

fn start_session_with_ordinary() -> (SessionProc, FixtureClient) {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut ordinary = FixtureClient::connect(&sess.socket_path).expect("connect ordinary");
    ordinary.commit_frame(1, T).expect("ordinary frame 1");
    sess.wait_output(1, 1, T);
    (sess, ordinary)
}

fn assert_fail_closed_secure_blank(
    sess: &mut SessionProc,
    ordinary: &mut FixtureClient,
    what: &str,
) {
    let st = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_surfaces").is_some_and(|v| v == "0")
                && s.get("lock_content_layers").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
    assert_eq!(st["keyboard_focus"], "-");
    assert_eq!(st["pointer_focus"], "-");
    sess.wait_output_raw(1, &full_scene(SECURE_BLANK), T, what);
    // Ordinary clients stay connected/protocol-valid while hidden, but their
    // committed content never reaches the locked output.
    ordinary.commit_frame(3, T).expect("hidden ordinary commit");
    wait_quiet(sess, "hidden ordinary commit quiet");
    let (_, pixels) = sess.read_output().expect("locked output readable");
    assert_eq!(pixels, full_scene(SECURE_BLANK));
    // Second lock while permanently locked is rejected with finished.
    let mut second =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect second");
    second.request_lock().expect("second lock request");
    second.wait_finished(T).expect("second lock finished");
    assert_eq!(second.lock_locked_count(), 0);
    assert_eq!(second.lock_finished_count(), 1);
    let st = sess.status();
    assert_eq!(st["lock_phase"], "lost");
    assert_eq!(st["locked"], "1");
    assert!(st["lock_rejected_requests"].parse::<u64>().unwrap() >= 1);
    // Input remains isolated: no focus target accepts synthetic input.
    let press = ctl_ok(sess, &format!("synthetic-key {KEY_A} pressed"));
    assert!(
        press.contains("no-focus"),
        "locked input must have no focus: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {KEY_A} released"));
    assert!(
        release.contains("no-focus"),
        "release must not leak: {release}"
    );
    let st = sess.status();
    assert_eq!(st["keys_down"], "0");
    let (_, pixels) = sess.read_output().expect("locked output readable");
    assert_eq!(pixels, full_scene(SECURE_BLANK));
}

fn run_lock_surface_error_case(
    expected_code: u32,
    expected_message: &str,
    setup: impl FnOnce(&mut LockFixtureClient),
) {
    let (mut sess, mut ordinary) = start_session_with_ordinary();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock");
    setup(&mut lock);
    let (code, msg) = lock
        .wait_protocol_error(T)
        .expect("lock protocol error expected");
    assert_eq!(code, expected_code, "message={msg}");
    assert!(
        msg.contains(expected_message),
        "expected {expected_message:?} in {msg:?}"
    );
    assert_eq!(
        lock.lock_locked_count(),
        0,
        "locked must never be sent on protocol error"
    );
    assert_fail_closed_secure_blank(&mut sess, &mut ordinary, "after lock protocol error");
    sess.quit();
}

#[test]
fn session_lock_basic_flow_locked_frame_and_unlock_restores_scene() {
    let (mut sess, mut ordinary) = start_session_with_ordinary();
    let expected_normal = expected_output(1);
    let accepted_before = sess.status()["accepted_connections"].clone();

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock");
    lock.request_lock().expect("request lock");
    lock.get_lock_surface().expect("get lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    assert_ne!(configure.serial, 0);
    assert_eq!((configure.width, configure.height), (320, 240));
    assert_eq!(
        lock.lock_locked_count(),
        0,
        "locked not sent before ack/commit"
    );
    // Presentation is already fail-closed while the lock is engaging: the
    // authority presents its opaque secure blank before any lock content.
    sess.wait_output_raw(
        1,
        &full_scene(SECURE_BLANK),
        T,
        "secure blank while engaging",
    );
    assert_eq!(lock.lock_locked_count(), 0);
    lock.ack_configure(configure.serial).expect("ack configure");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock surface commit");
    lock.wait_locked(T)
        .expect("locked event after secure frame");
    assert_eq!(lock.lock_locked_count(), 1);

    let status = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "lock confirmed",
    );
    assert_eq!(status["accepted_connections"], "2");
    assert_eq!(status["active_connections"], "2");
    assert_eq!(accepted_before, "1");
    assert_eq!(status["lock_surfaces"], "1");
    assert_eq!(status["lock_content_layers"], "1");
    assert_eq!(status["lock_outputs"], "1");
    assert_lock_focus(&sess, "lock surface keyboard focus");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "exact lock frame");

    // Ordinary client commits continue to be accepted/retained (callbacks
    // complete) without being presented while locked.
    ordinary.commit_frame(2, T).expect("ordinary hidden commit");
    let st = wait_quiet(&sess, "hidden ordinary commit quiet");
    assert_eq!(st["hidden_commits"], "1");
    let (_, pixels) = sess.read_output().expect("output while locked");
    assert_eq!(pixels, full_scene(LOCK_COL));

    // Lock-surface updates replace only lock content; locked is not re-sent.
    lock.commit_lock_solid(LOCK_COL2, 320, 240, T)
        .expect("lock surface update");
    sess.wait_output_raw(1, &full_scene(LOCK_COL2), T, "updated lock frame");
    assert_eq!(lock.lock_locked_count(), 1);
    assert_eq!(sess.status()["lock_surface_commits"], "2");

    // A second lock request while locked sends finished and cannot steal it.
    let mut second =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect second");
    second.request_lock().expect("second lock request");
    second.wait_finished(T).expect("second lock finished");
    assert_eq!(second.lock_locked_count(), 0);
    assert_eq!(second.lock_finished_count(), 1);
    let st = sess.status();
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["lock_rejected_requests"], "1");
    lock.request_second_lock()
        .expect("owner second lock request");
    lock.wait_finished(T).expect("owner second lock finished");
    assert!(lock.lock_finished_count() >= 1);
    assert_eq!(sess.status()["lock_rejected_requests"], "2");
    let (_, pixels) = sess.read_output().expect("output while locked");
    assert_eq!(pixels, full_scene(LOCK_COL2));

    lock.unlock_and_destroy().expect("unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked phase");
    sess.wait_status(
        |s| {
            s.get("locked").is_some_and(|v| v == "0")
                && s.get("keyboard_focus").is_some_and(|v| v != "-")
        },
        T,
        "unlock restored focus",
    );
    // The ordinary client's retained latest commit (frame 2) is restored.
    sess.wait_output_raw(1, &expected_output(2), T, "restored ordinary frame 2");
    let (_, restored) = sess.read_output().expect("output after unlock");
    assert_eq!(restored, expected_output(2));
    assert_ne!(restored, expected_normal);
    assert_eq!(sess.status()["active_connections"], "3");
    sess.quit();
}

#[test]
fn session_lock_protocol_error_matrix_fails_closed_without_locked() {
    run_lock_surface_error_case(0, "before first ack_configure", |lock| {
        lock.request_lock().expect("request lock");
        lock.get_lock_surface().expect("get lock surface");
        lock.wait_lock_configure(T).expect("configure");
        lock.begin_lock_solid(LOCK_COL, 320, 240)
            .expect("commit before ack");
    });
    run_lock_surface_error_case(1, "null buffer", |lock| {
        lock.request_lock().expect("request lock");
        lock.get_lock_surface().expect("get lock surface");
        let configure = lock.wait_lock_configure(T).expect("configure");
        lock.ack_configure(configure.serial).expect("ack");
        lock.commit_null_buffer().expect("null buffer commit");
    });
    run_lock_surface_error_case(2, "dimensions do not match", |lock| {
        lock.request_lock().expect("request lock");
        lock.get_lock_surface().expect("get lock surface");
        let configure = lock.wait_lock_configure(T).expect("configure");
        lock.ack_configure(configure.serial).expect("ack");
        lock.begin_lock_solid(LOCK_COL, 319, 240)
            .expect("mismatched dimensions commit");
    });
    run_lock_surface_error_case(3, "invalid configure serial", |lock| {
        lock.request_lock().expect("request lock");
        lock.get_lock_surface().expect("get lock surface");
        lock.wait_lock_configure(T).expect("configure");
        lock.ack_configure(0).expect("zero serial ack");
    });
    run_lock_surface_error_case(3, "output already has a lock surface", |lock| {
        lock.request_lock().expect("request lock");
        lock.get_lock_surface_on_new_surface()
            .expect("first lock surface");
        lock.get_lock_surface()
            .expect("duplicate output lock surface");
    });
    run_lock_surface_error_case(2, "wl_surface already has a role", |lock| {
        lock.request_lock().expect("request lock");
        lock.get_lock_surface().expect("first lock surface");
        lock.get_lock_surface_on_existing_role()
            .expect("second role request");
    });
    run_lock_surface_error_case(4, "buffer attached or committed", |lock| {
        lock.request_lock().expect("request lock");
        lock.get_lock_surface_on_committed_surface()
            .expect("committed surface lock request");
    });
}

#[test]
fn session_lock_invalid_unlock_and_destroy_while_locked_fail_closed() {
    // unlock_and_destroy before locked => invalid_unlock; connection dies and
    // the session stays locked with the opaque secure blank.
    {
        let (mut sess, mut ordinary) = start_session_with_ordinary();
        let mut lock =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock");
        lock.request_lock().expect("request lock");
        lock.get_lock_surface().expect("get lock surface");
        let configure = lock.wait_lock_configure(T).expect("configure");
        lock.ack_configure(configure.serial).expect("ack");
        lock.unlock_and_destroy().expect("premature unlock");
        let (code, msg) = lock
            .wait_protocol_error(T)
            .expect("invalid_unlock expected");
        assert_eq!(code, 1);
        assert!(msg.contains("unlock requested before locked"), "msg={msg}");
        assert_eq!(lock.lock_locked_count(), 0);
        assert_fail_closed_secure_blank(&mut sess, &mut ordinary, "after premature unlock");
        sess.quit();
    }

    // destroy after locked => invalid_destroy; connection dies and the last
    // secure lock content remains presented (never ordinary content).
    {
        let (mut sess, mut ordinary) = start_session_with_ordinary();
        let mut lock =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock");
        let _ = lock
            .lock_and_commit(LOCK_COL, 320, 240, T)
            .expect("lock and commit");
        lock.wait_locked(T).expect("locked");
        sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "lock content");
        lock.destroy_lock().expect("destroy while locked");
        let (code, msg) = lock
            .wait_protocol_error(T)
            .expect("invalid_destroy expected");
        assert_eq!(code, 0);
        assert!(
            msg.contains("destroy requested while session is locked"),
            "msg={msg}"
        );
        let st = sess.wait_status(
            |s| {
                s.get("lock_phase").is_some_and(|v| v == "lost")
                    && s.get("locked").is_some_and(|v| v == "1")
                    && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
                    && s.get("lock_content_layers").is_some_and(|v| v == "1")
            },
            T,
            "lost with retained lock content",
        );
        assert_eq!(st["keyboard_focus"], "-");
        let (_, pixels) = sess.read_output().expect("retained lock output");
        assert_eq!(pixels, full_scene(LOCK_COL));
        ordinary.commit_frame(4, T).expect("hidden ordinary commit");
        wait_quiet(&sess, "hidden commit while lost");
        let (_, pixels) = sess.read_output().expect("retained lock output");
        assert_eq!(pixels, full_scene(LOCK_COL));
        let mut second =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect second");
        second.request_lock().expect("second lock request");
        second.wait_finished(T).expect("second lock finished");
        assert_eq!(sess.status()["lock_phase"], "lost");
        sess.quit();
    }
}

#[test]
fn session_lock_input_isolation_and_held_release_restore() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut ordinary = FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("ordinary");
    ordinary
        .wait_seat_capabilities(T)
        .expect("ordinary seat caps");
    ordinary.wait_keymap_count(1, T).expect("ordinary keymap");
    ordinary.commit_frame(1, T).expect("ordinary frame 1");
    sess.wait_output(1, 1, T);
    ordinary
        .wait_keyboard_enter_count(1, T)
        .expect("ordinary enter");
    let ordinary_surface = ordinary.surface_id();
    assert_eq!(ordinary.keyboard_enters()[0].surface_id, ordinary_surface);

    // Focused ordinary input works before the lock.
    synth_key(&sess, KEY_A);
    ordinary.wait_key_count(2, T).expect("ordinary key A");
    assert_eq!(
        ordinary
            .key_events()
            .iter()
            .map(|event| (event.key, event.state))
            .collect::<Vec<_>>(),
        vec![(KEY_A, 1), (KEY_A, 0)]
    );
    // Hold KEY_B across the lock transition (D34 physical state).
    let press = ctl_ok(&sess, &format!("synthetic-key {KEY_B} pressed"));
    assert!(press.contains("applied"), "held press: {press}");
    ordinary.wait_key_count(3, T).expect("ordinary held key B");
    assert_eq!(sess.status()["keys_down"], "1");
    ctl_ok(&sess, "synthetic-pointer-move 10 20");
    ordinary
        .wait_pointer_enter_count(1, T)
        .expect("ordinary pointer enter");
    let before_lock = sess.status();
    let ordinary_focus_before = before_lock["keyboard_focus"].clone();
    let ordinary_pointer_focus_before = before_lock["pointer_focus"].clone();
    assert_ne!(ordinary_focus_before, "-");
    assert_ne!(ordinary_pointer_focus_before, "-");

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock with seat");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "lock frame");
    lock.wait_keyboard_enter_count(1, T).expect("lock enter");
    lock.wait_pointer_enter_count(1, T)
        .expect("lock pointer enter");
    assert_eq!(lock.keyboard_enters()[0].surface_id, lock.surface_id());
    assert_eq!(lock.keyboard_enters()[0].keys, vec![KEY_B]);
    ordinary
        .wait_keyboard_leave_count(1, T)
        .expect("ordinary keyboard leave on lock");
    ordinary
        .wait_pointer_leave_count(1, T)
        .expect("ordinary pointer leave on lock");
    assert_lock_focus(&sess, "locked keyboard focus");
    let lock_keys = sess.status()["lock_surface_keys"].clone();
    assert_eq!(sess.status()["pointer_focus"], lock_keys);

    // Release the physically held key while locked: only the lock surface
    // receives the release and no phantom held state remains for unlock.
    let release = ctl_ok(&sess, &format!("synthetic-key {KEY_B} released"));
    assert!(release.contains("applied"), "held release: {release}");
    lock.wait_key_count(1, T).expect("lock held release");
    assert_eq!(
        (lock.key_events()[0].key, lock.key_events()[0].state),
        (KEY_B, 0)
    );
    assert_eq!(sess.status()["keys_down"], "0");

    // Authentication-style input reaches only the lock client.
    synth_key(&sess, KEY_A);
    lock.wait_key_count(3, T).expect("lock key A");
    assert_eq!(
        lock.key_events()
            .iter()
            .map(|event| (event.key, event.state))
            .collect::<Vec<_>>(),
        vec![(KEY_B, 0), (KEY_A, 1), (KEY_A, 0)]
    );
    let mods = ctl_ok(&sess, "synthetic-modifiers 1 0 0 0");
    assert!(mods.contains("applied"), "lock modifiers: {mods}");
    lock.wait_modifier_count(2, T).expect("lock modifiers");
    assert_eq!(lock.modifier_events().last().unwrap().depressed, 1);
    ctl_ok(&sess, "synthetic-modifiers 0 0 0 0");

    let ordinary_motions = ordinary.pointer_motions().len();
    let lock_motions = lock.pointer_motions().len();
    ctl_ok(&sess, "synthetic-pointer-move 100 80");
    lock.wait_pointer_enter_count(1, T)
        .expect("lock pointer enter");
    ctl_ok(&sess, "synthetic-pointer-move 110 90");
    lock.wait_pointer_motion_count(lock_motions + 1, T)
        .expect("lock pointer motion");
    assert_eq!(ordinary.pointer_motions().len(), ordinary_motions);
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    lock.wait_pointer_button_count(2, T)
        .expect("lock pointer button");
    assert_eq!(
        lock.pointer_buttons()
            .iter()
            .map(|event| (event.button, event.state))
            .collect::<Vec<_>>(),
        vec![(BTN_LEFT, 1), (BTN_LEFT, 0)]
    );
    let axis = ctl_ok(&sess, "synthetic-pointer-axis 0 1.5");
    assert!(axis.contains("applied"), "lock axis: {axis}");
    lock.wait_pointer_axis_count(1, T)
        .expect("lock pointer axis");
    assert_eq!(lock.pointer_axes()[0].value, 1.5);

    // Ordinary client received nothing after the lock: no key/button/axis and
    // no new enters/leave beyond the isolation leave.
    ordinary
        .pump(Duration::from_millis(40))
        .expect("ordinary pump");
    assert_eq!(ordinary.key_events().len(), 3, "ordinary keys while locked");
    assert_eq!(ordinary.keyboard_enters().len(), 1);
    assert_eq!(ordinary.pointer_enters().len(), 1);
    assert!(ordinary.pointer_buttons().is_empty());
    assert!(ordinary.pointer_axes().is_empty());
    assert_eq!(ordinary.modifier_events().len(), 1);

    // Unlock restores prior focus with a clean held-key state and pointer.
    lock.unlock_and_destroy().expect("unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked after input lock");
    sess.wait_output_raw(1, &expected_output(1), T, "restored ordinary frame");
    ordinary
        .wait_keyboard_enter_count(2, T)
        .expect("ordinary re-enter after unlock");
    ordinary
        .wait_pointer_enter_count(2, T)
        .expect("ordinary pointer re-enter after unlock");
    assert_eq!(ordinary.keyboard_enters()[1].surface_id, ordinary_surface);
    assert!(
        ordinary.keyboard_enters()[1].keys.is_empty(),
        "held KEY_B release must not leak on unlock: {:?}",
        ordinary.keyboard_enters()[1].keys
    );
    let st = sess.status();
    assert_eq!(st["keys_down"], "0");
    assert_eq!(st["pointer_buttons"], "0");
    assert_eq!(st["keyboard_focus"], ordinary_focus_before);
    assert_eq!(st["pointer_focus"], ordinary_pointer_focus_before);
    lock.wait_keyboard_leave_count(1, T)
        .expect("lock keyboard leave on unlock");
    lock.wait_pointer_leave_count(1, T)
        .expect("lock pointer leave on unlock");

    synth_key(&sess, KEY_A);
    ordinary
        .wait_key_count(5, T)
        .expect("ordinary receives keys after unlock");
    assert_eq!(
        ordinary.key_events()[3..]
            .iter()
            .map(|event| (event.key, event.state))
            .collect::<Vec<_>>(),
        vec![(KEY_A, 1), (KEY_A, 0)]
    );
    let lock_keys_before = lock.key_events().len();
    lock.pump(Duration::from_millis(40)).expect("lock pump");
    assert_eq!(
        lock.key_events().len(),
        lock_keys_before,
        "unlocked keys leaked to former lock client"
    );
    sess.quit();
}

#[allow(clippy::too_many_arguments)]
fn map_layer(
    client: &mut LayerFixtureClient,
    anchor: u32,
    req_w: u32,
    req_h: u32,
    zone: i32,
    keyboard: u32,
    color: [u8; 4],
    buf_w: u32,
    buf_h: u32,
) {
    client.set_anchor(anchor);
    client.set_size(req_w, req_h);
    client.set_exclusive_zone(zone);
    client.set_keyboard_interactivity(keyboard);
    let configure = client.handshake(T).expect("layer handshake");
    let want_w = if req_w == 0 { 320 } else { req_w };
    assert_eq!((configure.width, configure.height), (want_w, req_h));
    client
        .commit_solid(color, buf_w, buf_h, T)
        .expect("layer solid");
}

fn wait_layout<F: FnMut(&[common::WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (BTreeMap<String, String>, Vec<common::WmLayoutEntry>) {
    let deadline = std::time::Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if pred(&layout) {
            return (status, layout);
        }
        if std::time::Instant::now() >= deadline {
            panic!("timeout waiting for wm layout: {what}; status={status:?}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wm_layer_scene(a: [u8; 4], b: [u8; 4], panel: [u8; 4]) -> Vec<u8> {
    expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 24,
            tile_w: 160,
            tile_h: 216,
            src_w: 160,
            src_h: 216,
            color: a,
        },
        SolidLayer {
            x: 160,
            y: 24,
            tile_w: 160,
            tile_h: 216,
            src_w: 160,
            src_h: 216,
            color: b,
        },
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 24,
            src_w: 320,
            src_h: 24,
            color: panel,
        },
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 100,
            tile_h: 50,
            src_w: 100,
            src_h: 50,
            color: OVERLAY_COL,
        },
    ])
}

#[test]
fn session_lock_precedence_retains_layer_and_tiled_wm_scene_and_focus() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let mut panel =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "panel", false)
            .expect("panel layer");
    map_layer(
        &mut panel,
        ANCHOR_TOP_SIDES,
        0,
        24,
        24,
        0,
        PANEL_COL,
        320,
        24,
    );
    let mut overlay =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Overlay, "overlay", false)
            .expect("overlay layer");
    map_layer(
        &mut overlay,
        ANCHOR_TOP_LEFT,
        100,
        50,
        0,
        0,
        OVERLAY_COL,
        100,
        50,
    );

    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("window a");
    a.commit_solid(WIN_A, 160, 216, T).expect("a frame");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("window b");
    b.commit_solid(WIN_B, 160, 216, T).expect("b frame");
    let (pre_status, pre_layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter()
                    .all(|entry| entry.visible && entry.y == 24 && entry.tile_h == 216)
                && l.iter().any(|entry| entry.x == 0 && entry.tile_w == 160)
                && l.iter().any(|entry| entry.x == 160 && entry.tile_w == 160)
                && l.iter().any(|entry| entry.focused)
        },
        "two windows tiled below panel",
    );
    assert_eq!(parse_usable_area(&pre_status).unwrap(), (0, 24, 320, 216));
    let layer_pre = parse_layer_layout(&pre_status).unwrap();
    assert_eq!(layer_pre.len(), 2);
    assert!(layer_pre.iter().all(|entry| entry.mapped));
    wait_quiet(&sess, "pre-lock quiet");
    sess.wait_output_raw(
        1,
        &wm_layer_scene(WIN_A, WIN_B, PANEL_COL),
        T,
        "pre-lock scene",
    );

    b.wait_keyboard_enter_count(1, T)
        .expect("b focused/entered");
    let b_enters_before = b.keyboard_enters().len();
    let b_keys_before = b.key_count();
    let a_keys_before = a.key_count();
    synth_key(&sess, KEY_A);
    b.wait_key_count(b_keys_before + 2, T)
        .expect("b receives pre-lock keys");
    a.pump(Duration::from_millis(40)).expect("a pump");
    assert_eq!(a.key_count(), a_keys_before);
    let pre_focus = sess.status();
    let focus_before = pre_focus["keyboard_focus"].clone();
    let wm_focus_before = pre_focus["wm_focus"].clone();
    assert_eq!(focus_before, wm_focus_before);
    let focused_entry = pre_layout
        .iter()
        .find(|entry| entry.focused)
        .expect("focused layout entry");
    assert_eq!(
        format!("{}:{}", focused_entry.connection, focused_entry.surface),
        focus_before
    );

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(
        1,
        &full_scene(LOCK_COL),
        T,
        "lock covers layers and windows",
    );
    let st = sess.status();
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["lock_content_layers"], "1");
    // Layout/workspace/panel state is retained while invisible.
    assert_eq!(parse_layer_layout(&st).unwrap().len(), 2);
    assert_eq!(parse_wm_layout(&st).unwrap().len(), 2);
    assert_eq!(parse_usable_area(&st).unwrap(), (0, 24, 320, 216));
    assert_eq!(st["workspace"], "1");
    assert_lock_focus(&sess, "lock focus above layer");

    // WM shortcuts are not consumed while locked (input isolation).
    let wm_commands_before = st["wm_commands"].clone();
    ctl_ok(&sess, &format!("synthetic-modifiers {MOD_ALT} 0 0 0"));
    let alt_h = ctl_ok(&sess, &format!("synthetic-key {KEY_H} pressed"));
    assert!(
        !alt_h.contains("consumed"),
        "WM shortcut consumed while locked: {alt_h}"
    );
    ctl_ok(&sess, &format!("synthetic-key {KEY_H} released"));
    ctl_ok(&sess, "synthetic-modifiers 0 0 0 0");
    assert_eq!(sess.status()["wm_commands"], wm_commands_before);

    // Ordinary window and layer commits are retained silently, callbacks and
    // releases complete, and the output stays on the lock frame.
    b.commit_solid(WIN_B2, 160, 216, T)
        .expect("b hidden commit");
    panel
        .commit_solid(PANEL_COL2, 320, 24, T)
        .expect("panel hidden commit");
    let st = wait_quiet(&sess, "hidden window and layer commits");
    assert!(st["hidden_commits"].parse::<u64>().unwrap() >= 2);
    let (_, pixels) = sess.read_output().expect("locked output");
    assert_eq!(pixels, full_scene(LOCK_COL));

    lock.unlock_and_destroy().expect("unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked after wm lock");
    sess.wait_output_raw(
        1,
        &wm_layer_scene(WIN_A, WIN_B2, PANEL_COL2),
        T,
        "restored wm + layer scene",
    );
    let st = wait_quiet(&sess, "post-unlock quiet");
    assert_eq!(st["lock_surfaces"], "0");
    assert_eq!(st["lock_content_layers"], "0");
    assert_eq!(st["lock_outputs_secure_verified"], "0");
    assert_eq!(parse_layer_layout(&st).unwrap().len(), 2);
    assert_eq!(parse_wm_layout(&st).unwrap().len(), 2);
    assert_eq!(st["keyboard_focus"], focus_before);
    assert_eq!(st["wm_focus"], wm_focus_before);
    b.wait_keyboard_enter_count(b_enters_before + 1, T)
        .expect("b re-enter after unlock");
    let b_keys_before = b.key_count();
    let a_keys_before = a.key_count();
    synth_key(&sess, KEY_A);
    b.wait_key_count(b_keys_before + 2, T)
        .expect("b receives keys after unlock");
    a.pump(Duration::from_millis(40)).expect("a pump");
    assert_eq!(a.key_count(), a_keys_before);
    sess.quit();
}

#[test]
fn session_lock_worker_fence_and_stale_completion_never_leak_unlocked() {
    let (mut sess, mut ordinary) = start_session_with_ordinary();
    let ids_before = sess.status()["active_connection_ids"].clone();

    // Restart into `after_import_pause` so an ordinary unlocked frame is
    // accepted but stuck in the old worker epoch.
    let epoch0 = sess.epoch();
    sess.arm_fault("after_import_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 1, T);
    let seq2 = ordinary.begin_frame(2).expect("ordinary frame 2 begin");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "after_import_pause marker missing");
    sess.wait_status(
        |s| {
            s.get("in_flight").is_some_and(|v| v == "1")
                && s.get("pending_callbacks").is_some_and(|v| v == "1")
        },
        T,
        "old epoch frame 2 in flight",
    );

    // Lock request fences the old paused epoch before any unlocked frame can
    // be published; the replacement epoch starts on the secure blank.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.request_lock().expect("request lock");
    let fenced = sess.wait_status(
        |s| {
            s.get("epoch")
                .is_some_and(|v| v.parse::<u64>().unwrap_or(0) >= epoch0 + 2)
                && s.get("lock_phase").is_some_and(|v| v == "engaging")
        },
        T,
        "fenced lock acquisition",
    );
    assert_eq!(fenced["lock_surfaces"], "0");
    assert_eq!(fenced["lock_content_layers"], "0");
    sess.wait_output_raw(
        epoch0 + 2,
        &full_scene(SECURE_BLANK),
        T,
        "secure blank after fence",
    );
    lock.get_lock_surface().expect("get lock surface");
    let configure = lock.wait_lock_configure(T).expect("configure");
    lock.ack_configure(configure.serial).expect("ack");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked after fence");
    sess.wait_output_raw(
        epoch0 + 2,
        &full_scene(LOCK_COL),
        T,
        "lock frame after fence",
    );
    // The hidden unlocked frame 2 never became presented; its callback and
    // release complete legally after the replacement epoch's restoration.
    ordinary.wait_callback(seq2, T).expect("frame 2 callback");
    ordinary
        .wait_released(seq2 + 1, T)
        .expect("frame 2 release");
    wait_quiet(&sess, "post-fence quiet");
    let (hdr, pixels) = sess.read_output().expect("locked output");
    assert_eq!(hdr.epoch, epoch0 + 2);
    assert_eq!(pixels, full_scene(LOCK_COL));
    assert_ne!(pixels, expected_output(2));

    // Stale-epoch completion injection while locked: the valid completion
    // presents the new lock frame; the stale epoch is rejected and can never
    // alter the locked scene.
    let epoch1 = sess.epoch();
    sess.arm_fault("before_completion_stale_epoch");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch1 + 1, T);
    sess.wait_output_raw(epoch1 + 1, &full_scene(LOCK_COL), T, "restored lock frame");
    let stale_before = sess.val_u64("stale_rejected");
    let (seq, released_before) = lock
        .begin_lock_solid(LOCK_COL2, 320, 240)
        .expect("lock color 2 begin");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "stale_epoch marker missing");
    let (_, paused_pixels) = sess.read_output().expect("paused lock output");
    assert_eq!(paused_pixels, full_scene(LOCK_COL2));
    let release_path = {
        let mut path = marker.as_os_str().to_os_string();
        path.push(".release");
        std::path::PathBuf::from(path)
    };
    fs::write(release_path, b"go\n").expect("release stale fault");
    lock.wait_callback_and_release(seq, released_before, T)
        .expect("lock color 2 completion");
    sess.wait_status(
        |s| {
            s.get("stale_rejected")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|v| v > stale_before)
        },
        T,
        "stale epoch rejected",
    );
    sess.wait_output_raw(epoch1 + 1, &full_scene(LOCK_COL2), T, "lock color 2");
    let st = wait_quiet(&sess, "post-stale quiet");
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["locked"], "1");
    assert_eq!(lock.lock_locked_count(), 1);
    assert_eq!(st["active_connections"], "2");
    assert_eq!(st["accepted_connections"], "2");
    assert_ne!(st["active_connection_ids"], ids_before);
    assert_eq!(st["active_connection_ids"], "1,2");

    // Unlock restores the retained ordinary frame 2 exactly.
    lock.unlock_and_destroy().expect("unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked after stale faults");
    sess.wait_output_raw(epoch1 + 1, &expected_output(2), T, "restored frame 2");
    let st = wait_quiet(&sess, "final quiet");
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connection_ids"], "1,2");
    sess.quit();
}

#[test]
fn session_lock_client_loss_never_unlocks_and_recovers_secure_scene() {
    let (mut sess, mut ordinary) = start_session_with_ordinary();
    let ids_before = sess.status()["active_connection_ids"].clone();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "locked frame");
    assert_eq!(sess.status()["active_connections"], "2");

    // Lock client disconnect without unlock: permanent fail-closed lock with
    // retained secure lock content.
    drop(lock);
    let st = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_owner").is_some_and(|v| v == "-")
                && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
        },
        T,
        "lock lost after client disconnect",
    );
    assert_eq!(st["lock_surfaces"], "0");
    assert_eq!(st["lock_content_layers"], "1");
    assert_eq!(st["keyboard_focus"], "-");
    assert_eq!(st["pointer_focus"], "-");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "retained lock frame");
    // Never unlocks; second lock rejected.
    let mut second = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("second");
    second.request_lock().expect("second lock request");
    second.wait_finished(T).expect("second lock finished");
    assert_eq!(second.lock_locked_count(), 0);
    assert_eq!(sess.status()["lock_phase"], "lost");
    drop(second);
    sess.wait_status(
        |s| {
            s.get("active_connections").is_some_and(|v| v == "1")
                && s.get("accepted_connections").is_some_and(|v| v == "3")
        },
        T,
        "second lock connection closed; original connection retained",
    );
    // Ordinary hidden commit completes but never reaches output; input blocked.
    ordinary
        .commit_frame(5, T)
        .expect("hidden commit after loss");
    wait_quiet(&sess, "hidden commit after loss");
    let (_, pixels) = sess.read_output().expect("lost output");
    assert_eq!(pixels, full_scene(LOCK_COL));
    let press = ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    assert!(press.contains("no-focus"), "input after loss: {press}");
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    let (_, pixels) = sess.read_output().expect("lost output");
    assert_eq!(pixels, full_scene(LOCK_COL));

    // Worker SIGKILL during client-loss restores the retained lock scene on a
    // replacement epoch, with no replacement client connections.
    let epoch0 = sess.epoch();
    let pid0 = sess.worker_pid();
    let fd_before = sess.fd_count();
    let rss_before = sess.rss_kib();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output_raw(epoch0 + 1, &full_scene(LOCK_COL), T, "restored lost lock");
    let st = wait_quiet(&sess, "recovered lost lock quiet");
    assert_ne!(st["worker_pid"], pid0.to_string());
    assert_eq!(st["lock_phase"], "lost");
    assert_eq!(st["locked"], "1");
    assert_eq!(st["active_connections"], "1");
    assert_eq!(st["accepted_connections"], "3");
    assert_eq!(st["active_connection_ids"], "1");
    assert_eq!(st["stale_rejected"], "0");
    assert_eq!(st["duplicates_ignored"], "0");
    let (_, pixels) = sess.read_output().expect("recovered lost output");
    assert_eq!(pixels, full_scene(LOCK_COL));
    assert!(
        sess.fd_count() <= fd_before + 16,
        "fd growth {} -> {}",
        fd_before,
        sess.fd_count()
    );
    assert!(
        sess.rss_kib().saturating_sub(rss_before) <= 32 * 1024,
        "rss growth {} -> {} KiB",
        rss_before,
        sess.rss_kib()
    );
    assert_eq!(ids_before, "1");
    // Original connection id survived with no reconnect.
    sess.wait_status(
        |s| s.get("active_connection_ids").is_some_and(|v| v == "1"),
        T,
        "only original connection remains",
    );
    sess.quit();
}

#[test]
fn session_lock_client_loss_during_acquisition_fails_closed_to_blank() {
    let (mut sess, mut ordinary) = start_session_with_ordinary();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.request_lock().expect("request lock");
    lock.get_lock_surface().expect("get lock surface");
    let configure = lock.wait_lock_configure(T).expect("configure");
    lock.ack_configure(configure.serial).expect("ack");
    assert_eq!(lock.lock_locked_count(), 0);
    drop(lock);
    let st = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_surfaces").is_some_and(|v| v == "0")
                && s.get("lock_content_layers").is_some_and(|v| v == "0")
        },
        T,
        "lost before locked",
    );
    assert_eq!(st["lock_retain_on_loss"], "1");
    assert_eq!(st["keyboard_focus"], "-");
    sess.wait_output_raw(1, &full_scene(SECURE_BLANK), T, "secure blank after loss");
    ordinary.commit_frame(6, T).expect("hidden ordinary commit");
    wait_quiet(&sess, "hidden commit after acquisition loss");
    let (_, pixels) = sess.read_output().expect("blank output");
    assert_eq!(pixels, full_scene(SECURE_BLANK));
    let mut second = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("second");
    second.request_lock().expect("second lock request");
    second.wait_finished(T).expect("second lock finished");
    assert_eq!(second.lock_locked_count(), 0);
    assert_eq!(sess.status()["lock_phase"], "lost");
    sess.quit();
}

#[test]
fn session_lock_surface_destroy_falls_back_to_secure_blank_and_still_unlocks() {
    let (mut sess, _ordinary) = start_session_with_ordinary();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "lock frame");
    lock.destroy_lock_surface().expect("destroy lock surface");
    // Spec: destroying the active lock surface falls back to a solid color
    // while the session stays locked and the owning lock may still unlock.
    sess.wait_output_raw(1, &full_scene(SECURE_BLANK), T, "secure blank fallback");
    let st = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_surfaces").is_some_and(|v| v == "0")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "0")
        },
        T,
        "locked with solid fallback",
    );
    assert_eq!(st["lock_content_layers"], "0");
    assert_eq!(st["keyboard_focus"], "-");
    let mut second = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("second");
    second.request_lock().expect("second lock request");
    second.wait_finished(T).expect("second lock finished");
    assert_eq!(second.lock_locked_count(), 0);
    lock.unlock_and_destroy()
        .expect("unlock after surface destroy");
    wait_lock_phase(&sess, "unlocked", "unlocked after fallback");
    sess.wait_output_raw(
        1,
        &expected_output(1),
        T,
        "ordinary restored after fallback",
    );
    sess.quit();
}

#[test]
fn session_lock_trusted_locker_policy_rejects_untrusted_without_state_change() {
    let untrusted_allowlist = vec![PathBuf::from("/nonexistent/pikes-not-trusted")];
    // (a) No trusted-locker policy configured: default fail-closed rejects all.
    {
        let mut sess = SessionProc::launch_no_trusted_lockers(1000, 3000);
        sess.wait_epoch_running(1, T);
        let mut ordinary =
            FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("ordinary seat client");
        ordinary.wait_seat_capabilities(T).expect("seat caps");
        ordinary.wait_keymap_count(1, T).expect("keymap");
        ordinary.commit_frame(1, T).expect("frame 1");
        sess.wait_output(1, 1, T);
        ordinary
            .wait_keyboard_enter_count(1, T)
            .expect("ordinary enter");
        let expected = expected_output(1);
        let before = sess.status();
        let mut client =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock channel");
        client.request_lock().expect("request lock");
        client.wait_finished(T).expect("finished");
        assert_eq!(client.lock_locked_count(), 0);
        let st = sess.status();
        assert_eq!(st["lock_phase"], "unlocked");
        assert_eq!(st["locked"], "0");
        assert_eq!(st["lock_owner"], "-");
        assert_eq!(st["trusted_locker_policy"], "none");
        assert!(st["lock_rejected_unauthorized"].parse::<u64>().unwrap() >= 1);
        assert_eq!(st["lock_surfaces"], "0");
        assert_eq!(st["lock_content_layers"], "0");
        assert_eq!(st["keyboard_focus"], before["keyboard_focus"]);
        assert_eq!(st["pointer_focus"], before["pointer_focus"]);
        let (_, pixels) = sess.read_output().expect("output readable");
        assert_eq!(pixels, expected);
        synth_key(&sess, KEY_A);
        ordinary
            .wait_key_count(2, T)
            .expect("ordinary input after rejected lock");
        drop(client);
        sess.quit();
    }
    // (b) Allowlist configured but fixture executable is not listed.
    {
        let mut sess = SessionProc::launch_with_trusted_lockers(1000, 3000, &untrusted_allowlist);
        sess.wait_epoch_running(1, T);
        let mut client =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock channel");
        client.request_lock().expect("request lock");
        client.wait_finished(T).expect("finished");
        let st = sess.status();
        assert_eq!(st["lock_phase"], "unlocked");
        assert_eq!(st["trusted_locker_policy"], "configured");
        assert_eq!(st["trusted_lockers"], "1");
        assert!(st["lock_rejected_unauthorized"].parse::<u64>().unwrap() >= 1);
        drop(client);
        sess.quit();
    }
    // (c) Trusted executable allowlist but ordinary (non-trusted) socket.
    {
        let mut sess = SessionProc::launch(1000, 3000, None);
        sess.wait_epoch_running(1, T);
        let mut ordinary = FixtureClient::connect(&sess.socket_path).expect("ordinary");
        ordinary.commit_frame(1, T).expect("frame 1");
        sess.wait_output(1, 1, T);
        let expected = expected_output(1);
        let mut client = LockFixtureClient::connect(&sess.socket_path, false)
            .expect("ordinary channel lock request");
        client.request_lock().expect("request lock");
        client.wait_finished(T).expect("finished");
        let st = sess.status();
        assert_eq!(st["lock_phase"], "unlocked");
        assert!(st["lock_rejected_unauthorized"].parse::<u64>().unwrap() >= 1);
        let (_, pixels) = sess.read_output().expect("output readable");
        assert_eq!(pixels, expected);
        drop(client);
        sess.quit();
    }
}

fn sh_quote(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

const D226_LOCK_HELPER: &str = "d226_lock_client_process_helper";

fn lock_client_status(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn wait_lock_client_status(path: &Path, needle: &str, what: &str) {
    wait_until(
        || lock_client_status(path).lines().any(|line| line == needle),
        T,
        what,
    )
    .unwrap_or_else(|e| panic!("{e}: status={:?}", lock_client_status(path)));
}

fn d226_record_status(path: &Path, line: &str) {
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }
}

/// Internal lock-client process used by the D226 ordinary-socket provenance
/// test. It runs as a separate process (so `/proc/<pid>/exe` and process-group
/// admission are real) using the default-suite Wayland fixture client, without
/// depending on the non-default `lock-fixture` binary feature.
#[test]
#[ignore = "internal D226 lock-client helper; spawned as a subprocess with PIKES_D226_LOCK_SOCKET set"]
fn d226_lock_client_process_helper() {
    let Ok(socket) = std::env::var("PIKES_D226_LOCK_SOCKET") else {
        return;
    };
    let color = std::env::var("PIKES_D226_LOCK_COLOR").expect("helper color");
    let rgb = pikes::core::theme::parse_hex_rgb(&color).expect("helper hex color");
    let color = pikes::core::theme::rgb_to_xrgb_bytes(rgb);
    let status_path =
        PathBuf::from(std::env::var("PIKES_D226_LOCK_STATUS").expect("helper status"));
    let unlock = std::env::var("PIKES_D226_LOCK_UNLOCK")
        .ok()
        .map(PathBuf::from);
    let mut client = LockFixtureClient::connect(Path::new(&socket), false).expect("helper connect");
    client.request_lock().expect("helper request_lock");
    d226_record_status(&status_path, "requested");
    // A denied lock request receives `finished` immediately; wait briefly so
    // the helper never creates a surface for an already-finished lock.
    let reject_deadline = Instant::now() + Duration::from_millis(150);
    while client.lock_finished_count() == 0 && Instant::now() < reject_deadline {
        let _ = client.pump(Duration::from_millis(10));
    }
    if client.lock_finished_count() > 0 {
        d226_record_status(&status_path, "rejected");
        return;
    }
    client.get_lock_surface().expect("helper get_lock_surface");
    let deadline = Instant::now() + T;
    loop {
        if client.lock_finished_count() > 0 {
            d226_record_status(&status_path, "rejected");
            return;
        }
        if client.last_configure().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            d226_record_status(&status_path, "configure_timeout");
            return;
        }
        let _ = client.pump(Duration::from_millis(10));
    }
    let configure = client.last_configure().expect("helper configure");
    client
        .ack_configure(configure.serial)
        .expect("helper ack_configure");
    client
        .commit_lock_solid(color, 320, 240, T)
        .expect("helper commit_lock_solid");
    d226_record_status(&status_path, "committed");
    let deadline = Instant::now() + T;
    while client.lock_locked_count() == 0 && Instant::now() < deadline {
        let _ = client.pump(Duration::from_millis(10));
    }
    if client.lock_locked_count() == 0 {
        d226_record_status(&status_path, "locked_timeout");
        return;
    }
    d226_record_status(&status_path, "locked");
    let exit_deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(path) = &unlock {
            if fs::read_to_string(path).is_ok_and(|text| text.contains("unlock")) {
                client
                    .unlock_and_destroy()
                    .expect("helper unlock_and_destroy");
                let _ = client.pump(Duration::from_millis(50));
                d226_record_status(&status_path, "unlocked");
                return;
            }
        }
        if Instant::now() >= exit_deadline {
            d226_record_status(&status_path, "helper_expired");
            return;
        }
        if client.pump(Duration::from_millis(10)).is_err() {
            d226_record_status(&status_path, "connection_closed");
            return;
        }
    }
}

fn lock_client_session_command(
    exe: &Path,
    socket: &Path,
    color: &str,
    status: &Path,
    unlock: Option<&Path>,
) -> String {
    let mut command = format!(
        "exec env PIKES_D226_LOCK_SOCKET={} PIKES_D226_LOCK_COLOR={} PIKES_D226_LOCK_STATUS={}",
        sh_quote(socket),
        sh_quote(Path::new(color)),
        sh_quote(status)
    );
    if let Some(unlock) = unlock {
        command.push_str(&format!(" PIKES_D226_LOCK_UNLOCK={}", sh_quote(unlock)));
    }
    command.push_str(&format!(
        " {} --ignored --exact {D226_LOCK_HELPER} --nocapture",
        sh_quote(exe)
    ));
    command
}

fn lock_client_direct_command(
    exe: &Path,
    socket: &Path,
    color: &str,
    status: &Path,
    unlock: Option<&Path>,
) -> Command {
    let mut command = Command::new(exe);
    command
        .arg("--ignored")
        .arg("--exact")
        .arg(D226_LOCK_HELPER)
        .arg("--nocapture")
        .env("PIKES_D226_LOCK_SOCKET", socket)
        .env("PIKES_D226_LOCK_COLOR", color)
        .env("PIKES_D226_LOCK_STATUS", status)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(unlock) = unlock {
        command.env("PIKES_D226_LOCK_UNLOCK", unlock);
    }
    command
}

fn start_wm_session_with_ordinary(trusted_lockers: &[PathBuf]) -> (SessionProc, FixtureClient) {
    let sess = SessionProc::launch_wm_with_trusted_lockers(1000, 3000, trusted_lockers);
    sess.wait_epoch_running(1, T);
    let mut ordinary =
        FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("ordinary seat client");
    ordinary.wait_seat_capabilities(T).expect("seat caps");
    ordinary.wait_keymap_count(1, T).expect("keymap");
    ordinary.commit_frame(1, T).expect("ordinary frame 1");
    sess.wait_output(1, 1, T);
    ordinary
        .wait_keyboard_enter_count(1, T)
        .expect("ordinary enter");
    (sess, ordinary)
}

#[test]
fn session_lock_ordinary_socket_requires_marked_session_group_and_trusted_executable() {
    let test_exe = fs::canonicalize(std::env::current_exe().expect("current exe"))
        .expect("canonical test exe");
    let expected_ordinary = expected_output(1);

    // (a) Default empty trusted-locker allowlist: even a marked session-exec
    // child running an allowlisted-by-nothing executable is rejected.
    {
        let (mut sess, mut ordinary) = start_wm_session_with_ordinary(&[]);
        let before = sess.status();
        let keys_before = ordinary.key_events().len();
        let status = sess.runtime_dir.join("d226-empty-status.txt");
        let command =
            lock_client_session_command(&test_exe, &sess.socket_path, "#563412", &status, None);
        let response = sess.session_exec(&command, None, true);
        assert!(response.starts_with("ok exec pid="), "{response}");
        wait_lock_client_status(&status, "rejected", "empty allowlist rejected");
        let st = sess.wait_status(
            |s| s.get("session_locker_group").is_some_and(|v| v == "-"),
            T,
            "rejected marked helper reaped (empty allowlist)",
        );
        assert_eq!(st["lock_phase"], "unlocked");
        assert!(
            st["lock_rejected_unauthorized"].parse::<u64>().unwrap()
                > before["lock_rejected_unauthorized"].parse::<u64>().unwrap()
        );
        assert_eq!(sess.read_output().expect("output").1, expected_ordinary);
        synth_key(&sess, KEY_A);
        ordinary
            .wait_key_count(keys_before + 2, T)
            .expect("ordinary input after rejected marked lock");
        sess.quit();
    }

    // (b) Marked session group but non-allowlisted executable: rejected.
    {
        let (mut sess, _ordinary) =
            start_wm_session_with_ordinary(&[PathBuf::from("/nonexistent/pikes-not-trusted")]);
        let status = sess.runtime_dir.join("d226-unlisted-status.txt");
        let command =
            lock_client_session_command(&test_exe, &sess.socket_path, "#563412", &status, None);
        let response = sess.session_exec(&command, None, true);
        assert!(response.starts_with("ok exec pid="), "{response}");
        wait_lock_client_status(&status, "rejected", "non-allowlisted marked rejected");
        let st = sess.wait_status(
            |s| s.get("session_locker_group").is_some_and(|v| v == "-"),
            T,
            "rejected marked helper reaped (non-allowlisted)",
        );
        assert_eq!(st["lock_phase"], "unlocked");
        assert!(st["lock_rejected_unauthorized"].parse::<u64>().unwrap() >= 1);
        assert_eq!(sess.read_output().expect("output").1, expected_ordinary);
        sess.quit();
    }

    // (c) Explicit allowlist [test exe]: trusted executable is still rejected on
    // the ordinary socket outside the marked session group; accepted inside a
    // live marked session child group; private lock channel remains accepted.
    {
        let (mut sess, mut ordinary) =
            start_wm_session_with_ordinary(std::slice::from_ref(&test_exe));
        let rejected_before = sess.status()["lock_rejected_unauthorized"]
            .parse::<u64>()
            .unwrap();
        let direct_status = sess.runtime_dir.join("d226-direct-status.txt");
        let direct = lock_client_direct_command(
            &test_exe,
            &sess.socket_path,
            "#563412",
            &direct_status,
            None,
        )
        .output()
        .expect("direct allowlisted ordinary lock-client");
        assert!(direct.status.success(), "{direct:?}");
        wait_lock_client_status(
            &direct_status,
            "rejected",
            "trusted exe outside marked group",
        );
        let st = sess.status();
        assert_eq!(st["lock_phase"], "unlocked");
        assert_eq!(st["session_locker_group"], "-");
        assert!(st["lock_rejected_unauthorized"].parse::<u64>().unwrap() > rejected_before);
        assert_eq!(sess.read_output().expect("output").1, expected_ordinary);

        let status = sess.runtime_dir.join("d226-marked-status.txt");
        let unlock = sess.runtime_dir.join("d226-marked-unlock.txt");
        let command = lock_client_session_command(
            &test_exe,
            &sess.socket_path,
            "#563412",
            &status,
            Some(&unlock),
        );
        let response = sess.session_exec(&command, None, true);
        assert!(response.starts_with("ok exec pid="), "{response}");
        let group = response
            .trim()
            .strip_prefix("ok exec pid=")
            .expect("pid")
            .to_string();
        wait_lock_client_status(&status, "locked", "marked trusted locker locked");
        let locked = sess.wait_status(
            |s| {
                s.get("lock_phase").is_some_and(|v| v == "locked")
                    && s.get("lock_outputs_secure_verified")
                        .is_some_and(|v| v == "1")
                    && s.get("keyboard_focus") == s.get("lock_surface_keys")
            },
            T,
            "marked trusted ordinary lock confirmed",
        );
        assert_eq!(locked["session_locker_group"], group);
        sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "marked lock frame");
        fs::write(&unlock, b"unlock\n").expect("write marked unlock");
        wait_lock_client_status(&status, "unlocked", "marked trusted locker unlocked");
        wait_lock_phase(&sess, "unlocked", "unlocked after marked locker");
        let reaped = sess.wait_status(
            |s| s.get("session_locker_group").is_some_and(|v| v == "-"),
            T,
            "marked group reaped",
        );
        assert_eq!(reaped["lock_phase"], "unlocked");
        sess.wait_output_raw(
            1,
            &expected_ordinary,
            T,
            "ordinary restored after marked lock",
        );

        // Stale/dead marked group never authorizes a later ordinary request.
        let stale_status = sess.runtime_dir.join("d226-stale-status.txt");
        let stale = lock_client_direct_command(
            &test_exe,
            &sess.socket_path,
            "#563412",
            &stale_status,
            None,
        )
        .output()
        .expect("stale group direct ordinary lock-client");
        assert!(stale.status.success(), "{stale:?}");
        wait_lock_client_status(&stale_status, "rejected", "stale marked group rejected");
        assert_eq!(sess.status()["lock_phase"], "unlocked");

        // Private lock channel + trusted executable remains accepted without
        // any session-group provenance.
        let private_status = sess.runtime_dir.join("d226-private-status.txt");
        let private_unlock = sess.runtime_dir.join("d226-private-unlock.txt");
        let mut private = lock_client_direct_command(
            &test_exe,
            &sess.lock_socket_path,
            "#563412",
            &private_status,
            Some(&private_unlock),
        )
        .spawn()
        .expect("private trusted lock-client");
        wait_lock_client_status(&private_status, "locked", "private trusted locker locked");
        wait_lock_phase(&sess, "locked", "private channel locked");
        assert_eq!(sess.status()["session_locker_group"], "-");
        fs::write(&private_unlock, b"unlock\n").expect("write private unlock");
        wait_lock_client_status(
            &private_status,
            "unlocked",
            "private trusted locker unlocked",
        );
        wait_lock_phase(&sess, "unlocked", "private channel unlocked");
        let deadline = Instant::now() + T;
        loop {
            if private.try_wait().expect("wait private").is_some() {
                break;
            }
            assert!(Instant::now() < deadline, "private lock-client exit");
            std::thread::sleep(Duration::from_millis(5));
        }
        sess.wait_output_raw(
            1,
            &expected_ordinary,
            T,
            "ordinary restored after private lock",
        );
        let keys_before = ordinary.key_events().len();
        synth_key(&sess, KEY_A);
        ordinary
            .wait_key_count(keys_before + 2, T)
            .expect("ordinary input after private unlock");
        sess.quit();
    }
}

#[test]
fn session_lock_takeover_requires_trusted_authenticated_handshake_and_restores() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut ordinary =
        FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("ordinary seat client");
    ordinary.wait_seat_capabilities(T).expect("seat caps");
    ordinary.wait_keymap_count(1, T).expect("keymap");
    ordinary.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    ordinary
        .wait_keyboard_enter_count(1, T)
        .expect("ordinary enter");
    synth_key(&sess, KEY_A);
    ordinary.wait_key_count(2, T).expect("ordinary key A");

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("trusted lock client");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("initial lock");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "initial lock frame");

    // Trusted lock client dies without unlocking: Lost, secure retained state.
    drop(lock);
    let lost = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("lock_content_layers").is_some_and(|v| v == "1")
                && s.get("lock_owner").is_some_and(|v| v == "-")
        },
        T,
        "lost after trusted client drop",
    );
    assert_eq!(lost["keyboard_focus"], "-");
    assert_eq!(lost["pointer_focus"], "-");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "retained lock frame");

    // Untrusted client (ordinary socket) cannot take over or unlock.
    let mut untrusted =
        LockFixtureClient::connect(&sess.socket_path, false).expect("untrusted lock attempt");
    untrusted.request_lock().expect("untrusted lock request");
    untrusted.wait_finished(T).expect("untrusted finished");
    assert_eq!(untrusted.lock_locked_count(), 0);
    drop(untrusted);

    // Trusted connection without authenticated takeover is rejected.
    let mut no_auth =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("trusted no-auth");
    no_auth
        .request_lock()
        .expect("unauthenticated lock request");
    no_auth.wait_finished(T).expect("unauthenticated finished");
    assert_eq!(no_auth.lock_locked_count(), 0);
    drop(no_auth);
    let st = sess.status();
    assert_eq!(st["lock_phase"], "lost");
    assert!(st["lock_rejected_unauthorized"].parse::<u64>().unwrap() >= 1);
    assert!(st["lock_takeover_rejected_auth"].parse::<u64>().unwrap() >= 1);

    // Wrong nonce is rejected and consumes the one-shot challenge.
    let challenge = ctl_ok(&sess, "lock-takeover-challenge");
    let nonce = parse_ctl_nonce(&challenge);
    let wrong = sess.ctl("lock-takeover-authorize 0");
    assert!(!wrong.starts_with("ok"), "wrong nonce accepted: {wrong}");
    let replay = sess.ctl(&format!("lock-takeover-authorize {nonce}"));
    assert!(
        !replay.starts_with("ok"),
        "consumed challenge replay accepted: {replay}"
    );
    assert_eq!(sess.status()["lock_phase"], "lost");

    // Valid challenge -> authorize -> new trusted locker takeover request.
    let challenge = ctl_ok(&sess, "lock-takeover-challenge");
    let nonce = parse_ctl_nonce(&challenge);
    let authorized = ctl_ok(&sess, &format!("lock-takeover-authorize {nonce}"));
    assert!(authorized.starts_with("ok"), "authorize: {authorized}");
    let mut new_lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("new trusted locker");
    new_lock.request_lock().expect("takeover lock request");
    let engaging = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "engaging")
                && s.get("lock_content_layers").is_some_and(|v| v == "0")
        },
        T,
        "takeover engaging",
    );
    assert_eq!(engaging["lock_takeovers"], "1");
    let epoch = sess.epoch();
    sess.wait_output_raw(epoch, &full_scene(SECURE_BLANK), T, "takeover secure blank");

    // Worker killed during takeover acquisition keeps the session fail-closed.
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    sess.wait_output_raw(
        epoch + 1,
        &full_scene(SECURE_BLANK),
        T,
        "takeover blank after worker kill",
    );
    new_lock.get_lock_surface().expect("takeover lock surface");
    let configure = new_lock.wait_lock_configure(T).expect("configure");
    new_lock.ack_configure(configure.serial).expect("ack");
    new_lock
        .commit_lock_solid(LOCK_COL2, 320, 240, T)
        .expect("takeover commit");
    new_lock.wait_locked(T).expect("takeover locked");
    sess.wait_output_raw(epoch + 1, &full_scene(LOCK_COL2), T, "takeover lock frame");
    let st = wait_quiet(&sess, "takeover locked quiet");
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["lock_takeovers"], "1");
    assert_eq!(st["lock_takeover_authorized"], "1");
    assert_eq!(st["lock_unlocks"], "0");
    let (_, pixels) = sess.read_output().expect("locked output");
    assert_eq!(pixels, full_scene(LOCK_COL2));

    // Second lock while locked is rejected with finished.
    let mut second =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("second lock");
    second.request_lock().expect("second lock request");
    second.wait_finished(T).expect("second lock finished");
    assert_eq!(second.lock_locked_count(), 0);
    drop(second);

    // New lock owner can unlock; ordinary scene and input restore exactly.
    new_lock.unlock_and_destroy().expect("takeover unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked after takeover");
    sess.wait_output_raw(
        epoch + 1,
        &expected_output(1),
        T,
        "ordinary restored after takeover unlock",
    );
    let restored = wait_quiet(&sess, "takeover unlock quiet");
    assert_eq!(restored["lock_surfaces"], "0");
    assert_eq!(restored["lock_content_layers"], "0");
    assert!(restored["lock_unlocks"].parse::<u64>().unwrap() >= 1);
    assert!(restored["active_connection_ids"]
        .split(',')
        .any(|id| id == "1"));
    synth_key(&sess, KEY_A);
    ordinary
        .wait_key_count(4, T)
        .expect("ordinary input restored after takeover unlock");
    sess.quit();
}

#[test]
fn session_lock_nonblocking_fence_quarantines_unreaped_worker_and_reclaims() {
    let hold = test_hold_path("fence");
    let mut sess = SessionProc::launch_arena_quarantine_hold(1000, 3000, &hold);
    sess.wait_epoch_running(1, T);
    let mut ordinary = FixtureClient::connect(&sess.socket_path).expect("ordinary");
    ordinary.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let epoch0 = sess.epoch();
    sess.arm_fault("after_import_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 1, T);
    let seq2 = ordinary.begin_frame(2).expect("frame 2 begin");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "after_import_pause marker missing");
    sess.wait_status(
        |s| {
            s.get("in_flight").is_some_and(|v| v == "1")
                && s.get("pending_callbacks").is_some_and(|v| v == "1")
        },
        T,
        "old epoch frame 2 in flight",
    );
    // Simulate an unreapable (D-state) fenced child only from this point on.
    fs::write(&hold, b"").expect("create quarantine hold");

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("trusted lock client");
    let deadline = Instant::now() + T;
    let mut max_status_latency = Duration::ZERO;
    lock.request_lock().expect("request lock");
    loop {
        let started = Instant::now();
        let st = sess.status();
        max_status_latency = max_status_latency.max(started.elapsed());
        if st["epoch"].parse::<u64>().unwrap_or(0) >= epoch0 + 2 && st["lock_phase"] == "engaging" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for fence: {st:?}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        max_status_latency < Duration::from_millis(500),
        "authority status latency during fence was {max_status_latency:?}"
    );
    let fenced = sess.wait_status(
        |s| {
            s.get("epoch")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|v| v >= epoch0 + 2)
                && s.get("lock_phase").is_some_and(|v| v == "engaging")
                && s.get("retired_workers").is_some_and(|v| v == "1")
                && s.get("quarantine_hold").is_some_and(|v| v == "1")
        },
        T,
        "fenced epoch quarantined unreaped",
    );
    assert_eq!(fenced["retired_quarantine_cap"], "8");
    assert!(
        fenced["arena_retiring_slots"].parse::<u64>().unwrap_or(0) >= 1,
        "old epoch arena slot must remain quarantined: {fenced:?}"
    );
    let free_quarantined = fenced["arena_free_bytes"]
        .parse::<u64>()
        .expect("arena free bytes");
    assert_eq!(fenced["arena_quarantine_reclaims"], "0");
    sess.wait_output_raw(
        epoch0 + 2,
        &full_scene(SECURE_BLANK),
        T,
        "secure blank after fence",
    );
    assert_ne!(
        sess.read_output().expect("output").1,
        expected_output(2),
        "old unlocked frame leaked"
    );

    // Authority input path stays responsive while the old worker is quarantined.
    let input_started = Instant::now();
    let press = ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    assert!(
        press.contains("applied") || press.contains("no-focus") || press.contains("ignored"),
        "synthetic key during quarantine: {press}"
    );
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    assert!(
        input_started.elapsed() < Duration::from_millis(500),
        "input latency during quarantine: {:?}",
        input_started.elapsed()
    );

    lock.get_lock_surface().expect("lock surface");
    let configure = lock.wait_lock_configure(T).expect("configure");
    lock.ack_configure(configure.serial).expect("ack");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(
        epoch0 + 2,
        &full_scene(LOCK_COL),
        T,
        "locked after fenced quarantine",
    );
    ordinary.wait_callback(seq2, T).expect("frame 2 callback");
    ordinary
        .wait_released(seq2 + 1, T)
        .expect("frame 2 release");
    wait_quiet(&sess, "locked with quarantined worker quiet");
    let pinned = sess.status();
    assert_eq!(pinned["retired_workers"], "1");
    assert_eq!(pinned["quarantine_spawn_waiting"], "0");
    assert!(
        pinned["arena_retiring_slots"].parse::<u64>().unwrap_or(0) >= 1,
        "quarantined arena slot reclaimed while unreaped: {pinned:?}"
    );
    assert_eq!(
        pinned["arena_quarantine_reclaims"], "0",
        "arena slot reclaimed while retired epoch unreaped: {pinned:?}"
    );
    let free_pinned = pinned["arena_free_bytes"].parse::<u64>().unwrap();
    assert!(
        free_pinned <= free_quarantined,
        "arena slot reused while retired epoch unreaped"
    );
    let (_, pixels) = sess.read_output().expect("locked output");
    assert_eq!(pixels, full_scene(LOCK_COL));
    assert_ne!(pixels, expected_output(2));

    // Release the simulated unreapable child: epoch reaped and slot reclaimed.
    fs::remove_file(&hold).expect("release quarantine hold");
    let reaped = sess.wait_status(
        |s| {
            s.get("retired_workers").is_some_and(|v| v == "0")
                && s.get("arena_retiring_slots").is_some_and(|v| v == "0")
        },
        T,
        "quarantined worker reaped after hold release",
    );
    assert!(
        reaped["arena_free_bytes"].parse::<u64>().unwrap() > free_pinned,
        "arena slot not reclaimed after reaping: {reaped:?}"
    );
    assert!(reaped["arena_quarantine_reclaims"].parse::<u64>().unwrap() >= 1);
    let (_, pixels) = sess.read_output().expect("locked output after reap");
    assert_eq!(pixels, full_scene(LOCK_COL));

    lock.unlock_and_destroy().expect("unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked after quarantine reap");
    sess.wait_output_raw(
        epoch0 + 2,
        &expected_output(2),
        T,
        "restored frame 2 after quarantine reap",
    );
    let _ = fs::remove_file(&hold);
    sess.quit();
}

#[test]
fn session_lock_quarantine_bound_refuses_spawn_and_lock_then_recovers() {
    const MAX_RETIRED: usize = 8;
    let hold = test_hold_path("bound");
    fs::write(&hold, b"").expect("create quarantine hold");
    let mut sess = SessionProc::launch_quarantine_hold(300, 3000, &hold);
    sess.wait_epoch_running(1, T);
    let mut ordinary = FixtureClient::connect(&sess.socket_path).expect("ordinary");
    ordinary.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let expected = expected_output(1);
    let mut epoch = sess.epoch();
    for n in 1..=MAX_RETIRED {
        sess.kill_worker(Signal::KILL);
        epoch += 1;
        if n < MAX_RETIRED {
            let st = sess.wait_status(
                |s| {
                    s.get("epoch").is_some_and(|v| v == &epoch.to_string())
                        && s.get("phase").is_some_and(|v| v == "running")
                        && s.get("retired_workers")
                            .is_some_and(|v| v == &n.to_string())
                },
                T,
                "recovered worker while quarantine fills",
            );
            assert_eq!(st["retired_workers"], n.to_string());
        } else {
            let st = sess.wait_status(
                |s| {
                    s.get("epoch").is_some_and(|v| v == &epoch.to_string())
                        && s.get("retired_workers")
                            .is_some_and(|v| v == &MAX_RETIRED.to_string())
                        && s.get("worker_pid").is_some_and(|v| v == "0")
                },
                T,
                "quarantine full spawn refused",
            );
            assert_eq!(st["quarantine_spawn_waiting"], epoch.to_string());
            assert!(st["quarantine_full_refusals"].parse::<u64>().unwrap() >= 1);
            assert_eq!(st["quarantine_hold"], "1");
        }
    }
    let full = sess.status();
    assert_eq!(full["retired_workers"], MAX_RETIRED.to_string());
    assert_eq!(full["phase"], "recovering");
    assert_eq!(full["lock_phase"], "unlocked");
    let output_before = fs::read(&sess.output_path).expect("output before lock reject");
    let focus_before = full["keyboard_focus"].clone();
    let pointer_before = full["pointer_focus"].clone();

    // Lock engagement fails closed while quarantine is at bound.
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("trusted lock client");
    lock.request_lock().expect("lock request");
    lock.wait_finished(T).expect("finished due quarantine");
    assert_eq!(lock.lock_locked_count(), 0);
    let rejected = sess.status();
    assert_eq!(rejected["lock_phase"], "unlocked");
    assert_eq!(rejected["locked"], "0");
    assert!(rejected["lock_rejected_quarantine"].parse::<u64>().unwrap() >= 1);
    assert_eq!(rejected["retired_workers"], MAX_RETIRED.to_string());
    assert_eq!(rejected["keyboard_focus"], focus_before);
    assert_eq!(rejected["pointer_focus"], pointer_before);
    let output_after = fs::read(&sess.output_path).expect("output after lock reject");
    assert_eq!(output_after, output_before, "rejected lock changed output");
    drop(lock);
    // Repeated hostile lock attempts stay bounded and do not grow quarantine.
    for _ in 0..3 {
        let mut hostile =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("hostile lock");
        hostile.request_lock().expect("hostile request");
        hostile.wait_finished(T).expect("hostile finished");
        assert_eq!(hostile.lock_locked_count(), 0);
        drop(hostile);
    }
    let bounded = sess.status();
    assert_eq!(bounded["retired_workers"], MAX_RETIRED.to_string());
    assert_eq!(bounded["lock_phase"], "unlocked");

    // Release the simulated unreapable children: quarantine drains, spawn is
    // retried and the ordinary scene recovers; locking works again.
    fs::remove_file(&hold).expect("release quarantine hold");
    let recovered = sess.wait_status(
        |s| {
            s.get("retired_workers").is_some_and(|v| v == "0")
                && s.get("phase").is_some_and(|v| v == "running")
                && s.get("worker_pid").is_some_and(|v| v != "0")
        },
        T,
        "quarantine drained and worker respawned",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("recovered epoch");
    assert_eq!(recovered_epoch, epoch);
    assert_eq!(recovered["quarantine_spawn_waiting"], "0");
    sess.wait_output_raw(
        recovered_epoch,
        &expected,
        T,
        "ordinary scene restored after quarantine drain",
    );
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("trusted lock client");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock after recovery");
    lock.wait_locked(T).expect("locked after recovery");
    sess.wait_output_raw(
        recovered_epoch,
        &full_scene(LOCK_COL),
        T,
        "lock frame after quarantine recovery",
    );
    lock.unlock_and_destroy().expect("unlock after recovery");
    wait_lock_phase(&sess, "unlocked", "unlocked after recovery");
    sess.wait_output_raw(
        recovered_epoch,
        &expected,
        T,
        "ordinary restored after quarantine unlock",
    );
    let _ = fs::remove_file(&hold);
    sess.quit();
}

struct AdapterWire {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

impl AdapterWire {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.runtime_dir.join("adapter.sock"))
            .expect("connect adapter.sock");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("adapter read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("adapter write timeout");
        let clone = stream.try_clone().expect("clone adapter socket");
        Self {
            stream,
            reader: BufReader::new(clone),
        }
    }

    fn send(&mut self, text: &str) {
        self.stream
            .write_all(text.as_bytes())
            .expect("write adapter line");
    }

    fn recv(&mut self) -> String {
        let mut line = String::new();
        self.reader.read_line(&mut line).expect("read adapter line");
        line
    }

    fn hello(&mut self) {
        self.send("hello 5\n");
        assert_eq!(self.recv(), "ok hello\n");
    }
}

fn adapter_install(wire: &mut AdapterWire, token: u64, lines: &[&str]) -> String {
    let count = lines.iter().filter(|line| line.starts_with("rec ")).count();
    let mut text = format!("install {token} {count}\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str(&format!("end {token}\n"));
    wire.send(&text);
    wire.recv()
}

const STYLE_INSTALL: [&str; 7] = [
    "cfg general.layout dwindle",
    "cfg general.gaps_in 5",
    "cfg general.gaps_out 10",
    "cfg general.border_size 2",
    "cfg general.col.active_border.colors.1 rgba(33ccffee)",
    "cfg general.col.inactive_border rgba(595959aa)",
    "rec 64 28 native focus_next",
];

fn lock_recovering_status(s: &BTreeMap<String, String>) -> bool {
    s.get("phase").is_some_and(|v| v == "recovering")
        && s.get("lock_phase").is_some_and(|v| v == "locked")
        && s.get("restoring").is_some_and(|v| v == "1")
        && s.get("lock_outputs_secure_verified")
            .is_some_and(|v| v == "0")
}

#[test]
fn session_lock_rejects_adapter_config_reload_while_engaging_and_locked() {
    let mut sess = SessionProc::launch_wm(5000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut win = WmFixtureClient::connect(&sess.socket_path, false).expect("wm client");
    win.commit_solid(WIN_A, 320, 240, T).expect("win frame");
    sess.wait_output_raw(1, &full_scene(WIN_A), T, "ordinary prelock");
    sess.wait_status(
        |s| parse_wm_layout(s).is_ok_and(|l| l.len() == 1 && l[0].tile_w == 320),
        T,
        "prelock layout",
    );
    let mut adapter = AdapterWire::connect(&sess);
    adapter.hello();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
    lock.request_lock().expect("request lock");
    lock.get_lock_surface().expect("lock surface");
    let configure = lock.wait_lock_configure(T).expect("configure");
    sess.wait_output_raw(1, &full_scene(SECURE_BLANK), T, "engaging blank");
    let st = sess.status();
    assert_eq!(st["lock_phase"], "engaging");
    assert_eq!(st["locked"], "1");
    assert_eq!(st["lock_content_layers"], "0");

    assert_eq!(
        adapter_install(&mut adapter, 1, &STYLE_INSTALL),
        "err install token=1 reason=locked\n"
    );
    let st = sess.status();
    assert_eq!(st["lock_phase"], "engaging");
    assert_eq!(st["wm_gaps_in"], "0");
    assert_eq!(st["wm_border_size"], "0");
    assert_eq!(st["bindings_installed"], "0");
    assert_eq!(st["bindings_generation"], "0");
    assert_eq!(st["adapter_installs_rejected"], "1");
    assert_eq!(st["adapter_installs_ok"], "0");
    assert_eq!(st["wm_tx_pending"], "0");
    let (_, pixels) = sess.read_output().expect("engaging output");
    assert_eq!(pixels, full_scene(SECURE_BLANK));
    assert_eq!(st["lock_surfaces"], "1");

    lock.ack_configure(configure.serial).expect("ack");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "locked frame");
    assert_eq!(
        adapter_install(&mut adapter, 2, &STYLE_INSTALL),
        "err install token=2 reason=locked\n"
    );
    let st = sess.status();
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["lock_content_layers"], "1");
    assert_eq!(st["wm_gaps_in"], "0");
    assert_eq!(st["bindings_installed"], "0");
    assert_eq!(st["adapter_installs_rejected"], "2");
    let (_, pixels) = sess.read_output().expect("locked output");
    assert_eq!(pixels, full_scene(LOCK_COL));

    win.commit_solid(WIN_B, 320, 240, T)
        .expect("hidden ordinary commit while locked");
    wait_quiet(&sess, "hidden commit quiet");
    let (_, pixels) = sess.read_output().expect("locked output after commit");
    assert_eq!(pixels, full_scene(LOCK_COL));
    assert_eq!(sess.status()["wm_gaps_in"], "0");

    lock.unlock_and_destroy().expect("unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked");
    sess.wait_output_raw(1, &full_scene(WIN_B), T, "restored hidden frame");
    assert_eq!(
        adapter_install(&mut adapter, 3, &STYLE_INSTALL),
        "ok install token=3 gen=1 records=1 native=1 aliases=0 defaults=0\n"
    );
    let st = sess.wait_status(
        |s| {
            s.get("wm_gaps_in").is_some_and(|v| v == "5")
                && s.get("bindings_installed").is_some_and(|v| v == "1")
        },
        T,
        "post-unlock style and bindings",
    );
    assert_eq!(st["wm_gaps_out"], "10");
    assert_eq!(st["wm_border_size"], "2");
    assert_eq!(st["bindings_generation"], "1");
    assert_eq!(st["adapter_installs_ok"], "1");
    assert_eq!(st["adapter_installs_rejected"], "2");
    assert_eq!(st["wm_tx_pending"], "0");
    let expected = expected_solid_scene_with_borders(&[(
        SolidLayer {
            x: 12,
            y: 12,
            tile_w: 296,
            tile_h: 216,
            src_w: 320,
            src_h: 240,
            color: WIN_B,
        },
        Some((2, 0x33ccff)),
    )]);
    sess.wait_output_raw(1, &expected, T, "post-unlock configured pixels");
    sess.quit();
}

#[test]
fn session_lock_lost_owner_rejects_adapter_config_reload_and_keeps_lock_frame() {
    let mut sess = SessionProc::launch_wm(5000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut win = WmFixtureClient::connect(&sess.socket_path, false).expect("wm client");
    win.commit_solid(WIN_A, 320, 240, T).expect("win frame");
    sess.wait_output_raw(1, &full_scene(WIN_A), T, "ordinary prelock");
    let mut adapter = AdapterWire::connect(&sess);
    adapter.hello();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "locked frame");
    drop(lock);
    let st = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
        },
        T,
        "lost lock retained",
    );
    assert_eq!(st["lock_content_layers"], "1");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "retained lock frame");

    assert_eq!(
        adapter_install(&mut adapter, 1, &STYLE_INSTALL),
        "err install token=1 reason=locked\n"
    );
    let st = sess.status();
    assert_eq!(st["lock_phase"], "lost");
    assert_eq!(st["wm_gaps_in"], "0");
    assert_eq!(st["wm_border_size"], "0");
    assert_eq!(st["bindings_installed"], "0");
    assert_eq!(st["bindings_generation"], "0");
    assert_eq!(st["adapter_installs_rejected"], "1");
    assert_eq!(st["wm_tx_pending"], "0");
    let (_, pixels) = sess.read_output().expect("lost output");
    assert_eq!(pixels, full_scene(LOCK_COL));

    win.commit_solid(WIN_B, 320, 240, T)
        .expect("hidden commit in lost lock");
    wait_quiet(&sess, "lost hidden commit quiet");
    let st = sess.status();
    assert_eq!(st["wm_gaps_in"], "0");
    assert_eq!(st["bindings_installed"], "0");
    let (_, pixels) = sess.read_output().expect("lost output after commit");
    assert_eq!(pixels, full_scene(LOCK_COL));
    sess.quit();
}

#[test]
fn session_lock_recovering_worker_rejects_adapter_config_reload_until_unlock() {
    let mut sess = SessionProc::launch_wm(10000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut win = WmFixtureClient::connect(&sess.socket_path, false).expect("wm client");
    win.commit_solid(WIN_A, 320, 240, T).expect("win frame");
    sess.wait_output_raw(1, &full_scene(WIN_A), T, "ordinary prelock");
    let mut adapter = AdapterWire::connect(&sess);
    adapter.hello();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(1, &full_scene(LOCK_COL), T, "locked frame");
    wait_quiet(&sess, "pre-kill locked quiet");

    let epoch = sess.epoch();
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    let recovering = sess.wait_status(lock_recovering_status, T, "locked recovering worker");
    assert_eq!(recovering["locked"], "1");
    assert_eq!(recovering["lock_content_layers"], "1");
    sess.wait_output_raw(
        epoch + 1,
        &full_scene(LOCK_COL),
        T,
        "paused recovering lock frame",
    );

    assert_eq!(
        adapter_install(&mut adapter, 1, &STYLE_INSTALL),
        "err install token=1 reason=locked\n"
    );
    let st = sess.status();
    assert_eq!(st["lock_phase"], "locked");
    assert_eq!(st["wm_gaps_in"], "0");
    assert_eq!(st["wm_border_size"], "0");
    assert_eq!(st["bindings_installed"], "0");
    assert_eq!(st["adapter_installs_rejected"], "1");
    assert_eq!(st["wm_tx_pending"], "0");
    let (_, pixels) = sess.read_output().expect("recovering output");
    assert_eq!(pixels, full_scene(LOCK_COL));

    let mut release = marker.as_os_str().to_os_string();
    release.push(".release");
    fs::write(PathBuf::from(release), b"go\n").expect("release restore_pause");
    sess.wait_epoch_running(epoch + 1, T);
    sess.wait_output_raw(epoch + 1, &full_scene(LOCK_COL), T, "recovered lock frame");
    wait_quiet(&sess, "post-recovery locked quiet");
    assert_eq!(
        adapter_install(&mut adapter, 2, &STYLE_INSTALL),
        "err install token=2 reason=locked\n"
    );
    assert_eq!(sess.status()["wm_gaps_in"], "0");

    lock.unlock_and_destroy().expect("unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked");
    sess.wait_output_raw(
        epoch + 1,
        &full_scene(WIN_A),
        T,
        "ordinary restored after recovering unlock",
    );
    assert_eq!(
        adapter_install(&mut adapter, 3, &STYLE_INSTALL),
        "ok install token=3 gen=1 records=1 native=1 aliases=0 defaults=0\n"
    );
    let st = sess.wait_status(
        |s| {
            s.get("wm_gaps_in").is_some_and(|v| v == "5")
                && s.get("bindings_installed").is_some_and(|v| v == "1")
        },
        T,
        "post-recovering-unlock style and bindings",
    );
    assert_eq!(st["wm_border_size"], "2");
    assert_eq!(st["bindings_generation"], "1");
    assert_eq!(st["adapter_installs_ok"], "1");
    assert_eq!(st["adapter_installs_rejected"], "2");
    let expected = expected_solid_scene_with_borders(&[(
        SolidLayer {
            x: 12,
            y: 12,
            tile_w: 296,
            tile_h: 216,
            src_w: 320,
            src_h: 240,
            color: WIN_A,
        },
        Some((2, 0x33ccff)),
    )]);
    sess.wait_output_raw(
        epoch + 1,
        &expected,
        T,
        "post-recovering-unlock configured pixels",
    );
    sess.quit();
}

#[test]
fn session_lock_rejects_client_state_requests_and_keeps_configure_ack() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    a.commit_solid(WIN_A, 320, 240, T).expect("a map");
    b.commit_solid(WIN_B, 320, 240, T).expect("b map");
    sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|l| l.len() == 2 && l.iter().all(|e| e.visible && e.tile_w == 160))
        },
        T,
        "two tiled windows before lock",
    );

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");

    // Synchronise on the authority's committed tiled configures instead of
    // counting whatever events happen to be pending. A is unfocused (tiled
    // edge states only) and B retains WM focus (tiled edges plus activated).
    // Waiting for these exact protocol states dispatches the mapping
    // configures deterministically without a fixed sleep.
    a.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8], T)
        .expect("a locked tiled configure baseline");
    b.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("b locked focused tiled configure baseline");
    a.dispatch_all_pending().expect("drain a pending events");
    b.dispatch_all_pending().expect("drain b pending events");
    let before = a.toplevel_configures().len();
    let a_serial_before = *a
        .configure_serials()
        .last()
        .expect("a configure serial baseline");
    let b_before = b.toplevel_configures().len();
    let b_serial_before = *b
        .configure_serials()
        .last()
        .expect("b configure serial baseline");
    assert_eq!(a.configure_serials().len(), before);
    assert_eq!(b.configure_serials().len(), b_before);
    assert_eq!(
        b.toplevel_configures().last().unwrap().states,
        vec![5, 6, 7, 8, 4]
    );

    // A state request while locked is acknowledged with exactly one configure
    // describing the retained tiled state but must not mutate retained WM state.
    a.set_maximized_request();
    a.wait_toplevel_configure_count(before + 1, T)
        .expect("locked state request configure ack");
    let last = a.toplevel_configures().last().expect("configure record");
    assert_eq!((last.width, last.height), (160, 240));
    assert_eq!(last.states, vec![5, 6, 7, 8]);
    assert_eq!(
        a.toplevel_configures().len(),
        before + 1,
        "a rejected locked state request must emit exactly its protocol ack"
    );
    assert_eq!(a.configure_serials().len(), before + 1);
    let ack_serial = *a
        .configure_serials()
        .last()
        .expect("a ack configure serial");
    assert_eq!(
        ack_serial,
        a_serial_before + 1,
        "the protocol ack advances the configure serial by exactly one"
    );
    assert!(
        a.configure_serials()
            .windows(2)
            .all(|pair| pair[1] > pair[0]),
        "configure serials must progress monotonically: {:?}",
        a.configure_serials()
    );
    // A's rejected request neither mutates retained layout nor emits anything
    // for B; B keeps its focused tiled configure and serial.
    b.dispatch_all_pending().expect("drain b after a ack");
    assert_eq!(b.toplevel_configures().len(), b_before);
    assert_eq!(b.configure_serials().last().copied(), Some(b_serial_before));
    assert_eq!(
        b.toplevel_configures().last().unwrap().states,
        vec![5, 6, 7, 8, 4]
    );
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && parse_wm_layout(s)
                    .is_ok_and(|l| l.len() == 2 && l.iter().all(|e| !e.visible && e.tile_w == 160))
        },
        T,
        "locked retained layout hidden from composed scene",
    );

    lock.unlock_and_destroy().expect("unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked phase");
    sess.wait_status(
        |s| {
            s.get("locked").is_some_and(|v| v == "0")
                && parse_wm_layout(s)
                    .is_ok_and(|l| l.len() == 2 && l.iter().all(|e| e.visible && e.tile_w == 160))
        },
        T,
        "unlocked layout preserves rejected state",
    );
    a.dispatch_all_pending().expect("drain a after unlock");
    b.dispatch_all_pending().expect("drain b after unlock");
    assert_eq!(
        a.toplevel_configures().len(),
        before + 1,
        "unlock must not emit an extra configure for the rejected locked request"
    );
    assert_eq!(a.configure_serials().last().copied(), Some(ack_serial));
    assert_eq!(
        b.toplevel_configures().len(),
        b_before,
        "B retains its configure state across lock and unlock"
    );
    assert_eq!(b.configure_serials().last().copied(), Some(b_serial_before));
    assert_eq!(
        b.toplevel_configures().last().unwrap().states,
        vec![5, 6, 7, 8, 4]
    );
    sess.quit();
}

#[test]
fn lock_snapshots_and_secure_blank_allow_output_sized_surfaces_within_output_frame_limit() {
    const W: u32 = 2560;
    const H: u32 = 1440;
    let frame_bytes = pikes::core::output_frame_bytes(W, H).expect("frame bytes") as u64;
    assert!(pikes::core::SnapshotClass::Output.fits(W, H));
    assert!(frame_bytes <= pikes::core::MAX_OUTPUT_FRAME_BYTES as u64);
    let mut sess = SessionProc::launch_wm_with_output_size(W, H);
    sess.wait_epoch_running(1, T);
    let st = sess.status();
    assert_eq!(st["output_size"], format!("{W}x{H}"));
    assert_eq!(
        std::fs::metadata(&sess.output_path)
            .expect("output metadata")
            .len(),
        pikes::core::output_file_bytes(W, H).expect("output file bytes") as u64
    );
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.lock_and_commit(LOCK_COL, W, H, T)
        .expect("output-sized lock snapshot accepted");
    lock.wait_locked(T).expect("locked");
    let st = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "locked at output resolution",
    );
    assert_eq!(st["client_live_snapshot_bytes"], "0");
    assert_eq!(
        st["output_live_snapshot_bytes"],
        (2 * frame_bytes).to_string(),
        "secure blank plus committed lock surface are accounted in the output class"
    );
    assert_eq!(
        st["output_snapshot_budget_bytes"],
        pikes::core::MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES.to_string()
    );
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            if header.width == W && header.height == H && pixels.len() as u64 == frame_bytes {
                assert_eq!(header.width, W);
                assert_eq!(header.height, H);
                assert_eq!(&pixels[0..4], &LOCK_COL);
                let last = pixels.len() - 4;
                assert_eq!(&pixels[last..last + 4], &LOCK_COL);
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for output-sized lock frame"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    lock.unlock_and_destroy().expect("unlock");
    wait_lock_phase(&sess, "unlocked", "unlocked at output resolution");
    sess.wait_status(
        |s| {
            s.get("output_live_snapshot_bytes")
                .and_then(|v| v.parse::<u64>().ok())
                == Some(0)
                && s.get("client_live_snapshot_bytes")
                    .and_then(|v| v.parse::<u64>().ok())
                    == Some(0)
        },
        T,
        "unlock releases output-sized secure-blank and lock snapshots",
    );
    sess.quit();
}
