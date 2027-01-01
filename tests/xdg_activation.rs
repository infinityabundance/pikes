//! Bounded default-suite tests for `xdg_activation_v1` (v1): global
//! advertisement/bind, real cross-client token activation of a mapped WM
//! toplevel, workspace handoff, single-use replay refusal, pool/app_id bounds,
//! non-window targets, locked-session refusal and WM-disabled no-op.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::{
    parse_wm_layout, wait_until, FixtureLayer, LayerFixtureClient, LockFixtureClient, SessionProc,
    WmFixtureClient,
};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry;
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;

const T: Duration = Duration::from_secs(10);
const MAX_ACTIVATION_TOKENS: usize = 32;
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_LAYER: [u8; 4] = [0x22, 0x33, 0x44, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const APP_A: &str = "pikes.activation.a";
const APP_B: &str = "pikes.activation.b";

#[derive(Default)]
struct ProbeState;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ProbeState {
    fn event(
        _state: &mut Self,
        _registry: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(ProbeState: ignore xdg_activation_v1::XdgActivationV1);

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn state_field(state: &str, key: &str) -> Option<String> {
    state.lines().find_map(|line| {
        line.strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
            .map(str::to_string)
    })
}

fn focus_key(sess: &SessionProc) -> String {
    let state = sess.ctl("omarchy-state");
    state_field(&state, "focus_key").unwrap_or_else(|| panic!("missing focus_key: {state}"))
}

fn wait_focus(sess: &SessionProc, expected: &str, what: &str) {
    wait_until(|| focus_key(sess) == expected, T, what)
        .unwrap_or_else(|err| panic!("{err}; focus={}", focus_key(sess)));
}

fn window_info(sess: &SessionProc, app_id: &str) -> Option<(String, u64)> {
    let state = sess.ctl("omarchy-state");
    let app_hex = hex(app_id.as_bytes());
    let key = state
        .lines()
        .filter_map(|line| line.strip_prefix("window="))
        .find_map(|rest| {
            let fields: Vec<&str> = rest.split(',').collect();
            (fields.len() >= 10 && fields[8] == app_hex).then(|| fields[0].to_string())
        })?;
    let id = state
        .lines()
        .filter_map(|line| line.strip_prefix("window_meta="))
        .find_map(|rest| {
            let fields: Vec<&str> = rest.split(',').collect();
            (fields.len() == 4 && fields[0] == key)
                .then(|| fields[1].parse::<u64>().ok())
                .flatten()
        })?;
    Some((key, id))
}

fn wait_window_info(sess: &SessionProc, app_id: &str, what: &str) -> (String, u64) {
    let mut found = None;
    wait_until(
        || {
            found = window_info(sess, app_id);
            found.is_some()
        },
        T,
        what,
    )
    .unwrap_or_else(|err| panic!("{err}; window {app_id} not mapped"));
    found.expect("window info")
}

fn wait_layout_count(sess: &SessionProc, count: usize, what: &str) {
    wait_until(
        || {
            let status = sess.status();
            parse_wm_layout(&status).is_ok_and(|layout| layout.len() == count)
        },
        T,
        what,
    )
    .unwrap_or_else(|err| panic!("{err}; status={:?}", sess.status()));
}

fn focus_window(sess: &SessionProc, id: u64) {
    let response = sess.ctl(&format!("omarchy-focus-window {id}"));
    assert!(
        response.starts_with("ok"),
        "focus window failed: {response}"
    );
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(response.starts_with("ok"), "ctl {command:?}: {response}");
    response
}

fn wm_commands(sess: &SessionProc) -> String {
    sess.status()
        .get("wm_commands")
        .cloned()
        .unwrap_or_else(|| panic!("missing wm_commands"))
}

fn locked(sess: &SessionProc) -> bool {
    sess.status()
        .get("lock_phase")
        .is_some_and(|phase| phase != "unlocked")
}

struct Pair {
    sess: SessionProc,
    a: WmFixtureClient,
    b: WmFixtureClient,
    key_a: String,
    id_a: u64,
    key_b: String,
    id_b: u64,
}

fn launch_pair() -> Pair {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.set_app_id(APP_A);
    a.commit_solid(COL_A, 160, 120, T).expect("a frame");
    wait_layout_count(&sess, 1, "a mapped");
    let (key_a, id_a) = wait_window_info(&sess, APP_A, "a window identity");

    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.set_app_id(APP_B);
    b.commit_solid(COL_B, 160, 120, T).expect("b frame");
    wait_layout_count(&sess, 2, "b mapped");
    let (key_b, id_b) = wait_window_info(&sess, APP_B, "b window identity");
    focus_window(&sess, id_b);
    wait_focus(&sess, &key_b, "b focused");

    Pair {
        sess,
        a,
        b,
        key_a,
        id_a,
        key_b,
        id_b,
    }
}

#[test]
fn xdg_activation_global_is_advertised_at_version_one_and_binds() {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let stream =
        std::os::unix::net::UnixStream::connect(&sess.socket_path).expect("connect wayland socket");
    let conn = Connection::from_socket(stream).expect("wayland connection");
    let (globals, mut queue) =
        registry_queue_init::<ProbeState>(&conn).expect("registry queue init");
    let qh = queue.handle();
    let list: Vec<(String, u32)> = globals.contents().with_list(|list| {
        list.iter()
            .map(|global| (global.interface.clone(), global.version))
            .collect()
    });
    let version = list
        .iter()
        .find_map(|(interface, version)| (interface == "xdg_activation_v1").then_some(*version))
        .expect("xdg_activation_v1 global must be advertised");
    assert_eq!(version, 1, "xdg_activation_v1 must advertise version 1");
    assert!(
        list.len() >= 19,
        "expected at least 19 globals after activation advertisement, got {}: {list:?}",
        list.len()
    );
    let _activation: xdg_activation_v1::XdgActivationV1 = globals
        .bind(&qh, 1..=1, ())
        .expect("bind xdg_activation_v1 v1");
    conn.flush().expect("flush bind");
    queue.roundtrip(&mut ProbeState).expect("roundtrip bind");
}

#[test]
fn xdg_activation_focuses_toplevel_switches_workspace_and_is_single_use() {
    let Pair {
        sess,
        mut a,
        mut b,
        key_a,
        id_a,
        key_b,
        id_b,
    } = launch_pair();

    // Unknown tokens are ignored with no WM command or focus change.
    let commands = wm_commands(&sess);
    a.activate("unknown-activation-token")
        .expect("activate unknown");
    a.sync(T).expect("sync unknown");
    assert_eq!(focus_key(&sess), key_b);
    assert_eq!(wm_commands(&sess), commands);

    // Token created by window A's connection activates A's own toplevel.
    let token = a
        .create_activation_token(Some(APP_A), T)
        .expect("token done");
    assert_eq!(token.len(), 32, "unexpected token shape: {token:?}");
    a.activate(&token).expect("activate a");
    wait_focus(&sess, &key_a, "activation focuses a");

    // Single-use: replaying the consumed token after B regains focus is a no-op.
    focus_window(&sess, id_b);
    wait_focus(&sess, &key_b, "b refocused");
    let commands = wm_commands(&sess);
    a.activate(&token).expect("replay token");
    a.sync(T).expect("sync replay");
    assert_eq!(focus_key(&sess), key_b, "replayed token must not focus a");
    assert_eq!(wm_commands(&sess), commands);

    // Tokens are portable across connections: B creates a token, A uses it to
    // activate A's surface (the launcher/XDG_ACTIVATION_TOKEN scenario).
    let cross = b
        .create_activation_token(Some(APP_A), T)
        .expect("cross-client token");
    a.activate(&cross).expect("activate with portable token");
    wait_focus(&sess, &key_a, "portable token focuses a");

    // Activation targets a hidden-workspace window: focus transfers and the
    // WM switches to that workspace atomically.
    ctl_ok(&sess, &format!("omarchy-move-window {id_a} 2 nofollow"));
    wait_until(
        || {
            let status = sess.status();
            parse_wm_layout(&status).is_ok_and(|layout| {
                layout
                    .iter()
                    .any(|entry| entry.key() == key_a && entry.workspace == 2 && !entry.visible)
            })
        },
        T,
        "a hidden on workspace 2",
    )
    .expect("a moved to workspace 2");
    focus_window(&sess, id_b);
    wait_focus(&sess, &key_b, "b focused before workspace activation");
    let workspace_token = b
        .create_activation_token(Some(APP_B), T)
        .expect("workspace token");
    a.activate(&workspace_token)
        .expect("activate hidden-workspace window");
    wait_focus(&sess, &key_a, "activation focuses hidden-workspace a");
    let status = sess.wait_status(
        |s| s.get("workspace").is_some_and(|value| value == "2"),
        T,
        "activation switches to a's workspace",
    );
    assert_eq!(status["workspace"], "2");
    let layout = parse_wm_layout(&status).expect("parse layout");
    assert!(
        layout.iter().any(|entry| entry.key() == key_a
            && entry.workspace == 2
            && entry.visible
            && entry.focused),
        "expected visible focused a on workspace 2: {layout:?}"
    );
}

#[test]
fn xdg_activation_bounds_pool_rejects_oversized_and_non_window_targets() {
    let Pair {
        sess,
        mut a,
        mut b,
        key_a,
        key_b,
        ..
    } = launch_pair();

    // Oversized and non-printable app_id metadata are rejected: done still
    // carries a token string, but it was never inserted and is unusable.
    let oversized = "x".repeat(129);
    for app_id in [oversized.as_str(), "bad\napp"] {
        let token = a
            .create_activation_token(Some(app_id), T)
            .expect("rejected token done");
        assert_eq!(token.len(), 32);
        let commands = wm_commands(&sess);
        a.activate(&token).expect("activate invalid app_id token");
        a.sync(T).expect("sync invalid app_id");
        assert_eq!(focus_key(&sess), key_b);
        assert_eq!(wm_commands(&sess), commands);
    }

    // Pool cap: MAX_ACTIVATION_TOKENS fresh tokens are accepted; the next is
    // rejected and unusable while an accepted token still activates.
    let mut tokens = Vec::new();
    for _ in 0..MAX_ACTIVATION_TOKENS {
        tokens.push(
            b.create_activation_token(Some("pikes.activation.pool"), T)
                .expect("pool token"),
        );
    }
    let overflow = b
        .create_activation_token(Some("pikes.activation.overflow"), T)
        .expect("overflow token done");
    let commands = wm_commands(&sess);
    a.activate(&overflow).expect("activate overflow token");
    a.sync(T).expect("sync overflow");
    assert_eq!(focus_key(&sess), key_b, "overflow token must be unusable");
    assert_eq!(wm_commands(&sess), commands);
    a.activate(&tokens[0]).expect("activate accepted token");
    wait_focus(&sess, &key_a, "accepted pool token focuses a");

    // Non-WM targets are ignored: a mapped layer surface and an unmapped
    // xdg_toplevel must not change focus or issue WM commands.
    focus_window(&sess, window_info(&sess, APP_B).expect("b info").1);
    wait_focus(&sess, &key_b, "b focused for non-window targets");

    let mut layer = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Background,
        "pikes-activation-layer",
        false,
    )
    .expect("connect layer");
    layer.set_size(32, 32);
    layer.handshake(T).expect("layer handshake");
    layer
        .commit_solid(COL_LAYER, 32, 32, T)
        .expect("layer frame");
    let layer_token = layer
        .create_activation_token(Some("pikes.activation.layer"), T)
        .expect("layer token");
    let commands = wm_commands(&sess);
    layer
        .activate(&layer_token)
        .expect("activate layer surface");
    layer.sync(T).expect("sync layer activation");
    assert_eq!(focus_key(&sess), key_b, "layer target must not focus");
    assert_eq!(wm_commands(&sess), commands);

    let mut unmapped =
        WmFixtureClient::connect(&sess.socket_path, false).expect("connect unmapped");
    unmapped.set_app_id("pikes.activation.unmapped");
    let unmapped_token = unmapped
        .create_activation_token(Some("pikes.activation.unmapped"), T)
        .expect("unmapped token");
    let commands = wm_commands(&sess);
    unmapped
        .activate(&unmapped_token)
        .expect("activate unmapped toplevel");
    unmapped.sync(T).expect("sync unmapped activation");
    assert_eq!(focus_key(&sess), key_b, "unmapped target must not focus");
    assert_eq!(wm_commands(&sess), commands);
}

#[test]
fn xdg_activation_refuses_locked_and_wm_disabled_sessions() {
    let Pair {
        sess,
        mut a,
        b: _b,
        key_a,
        key_b,
        id_b,
        ..
    } = launch_pair();

    // Token created while unlocked is consumed but refused once locked; a
    // token created while locked is rejected at creation and never usable.
    let pre_lock = a
        .create_activation_token(Some(APP_B), T)
        .expect("pre-lock token");
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|phase| phase == "locked"),
        T,
        "session locked",
    );
    let locked_token = a
        .create_activation_token(Some(APP_B), T)
        .expect("locked token done");
    let commands = wm_commands(&sess);
    a.activate(&pre_lock)
        .expect("activate pre-lock token while locked");
    a.activate(&locked_token)
        .expect("activate locked-created token");
    a.sync(T).expect("sync locked activation");
    assert!(locked(&sess));
    assert_eq!(wm_commands(&sess), commands);
    assert_ne!(focus_key(&sess), key_a);
    assert_ne!(focus_key(&sess), key_b);

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|phase| phase == "unlocked"),
        T,
        "session unlocked",
    );
    focus_window(&sess, id_b);
    wait_focus(&sess, &key_b, "b focused after unlock");
    let commands = wm_commands(&sess);
    a.activate(&locked_token)
        .expect("activate token rejected at creation");
    a.sync(T).expect("sync locked-created token after unlock");
    assert_eq!(
        focus_key(&sess),
        key_b,
        "token rejected while locked must remain unusable"
    );
    assert_eq!(wm_commands(&sess), commands);

    // A fresh token after unlock activates normally again.
    let fresh = a
        .create_activation_token(Some(APP_A), T)
        .expect("fresh token");
    a.activate(&fresh).expect("activate fresh token");
    wait_focus(&sess, &key_a, "fresh token focuses a after unlock");

    // WM-disabled session: activation does nothing and issues no WM command.
    let nowm = SessionProc::launch(1000, 3000, None);
    nowm.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&nowm.socket_path, false).expect("connect nowm");
    client.set_app_id(APP_A);
    client.commit_solid(COL_A, 160, 120, T).expect("nowm frame");
    let token = client
        .create_activation_token(Some(APP_A), T)
        .expect("nowm token");
    let status_before: BTreeMap<String, String> = nowm.status();
    assert_eq!(
        status_before.get("wm_enabled").map(String::as_str),
        Some("0")
    );
    client.activate(&token).expect("activate with WM disabled");
    client.sync(T).expect("sync nowm activation");
    let status_after = nowm.status();
    assert_eq!(status_after["wm_enabled"], "0");
    assert_eq!(
        status_after.get("wm_commands").map(String::as_str),
        Some("0")
    );
    assert_eq!(focus_key(&nowm), "-");
}
