//! D204 ordinary-keycode-pool and multi-phase bounded agent text input court
//! (default suite).
//!
//! Drives the real `pikes input ... text` CLI/control path against a real SHM
//! client under compiled `us`, `de` and `fr` XKB keymaps from the trusted
//! input-source IPC. Verifies ordinary bounded keycodes (XKB <=255, reserved
//! Return/Tab, no structural collisions), multi-phase keymap transactions,
//! client-style keymap/key stream decoding, ordered key delivery, exact human
//! keymap/modifier/held-state restoration, explicit unsupported/oversized/
//! malformed rejection, lock engaging/locked refusal with zero delivery,
//! exclusive layer refusal, no-focus/no-keyboard refusal, worker SIGKILL
//! recovery and redacted diagnostics.

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::Duration;

use common::capture::{array_field, bool_field, str_field, u64_field};
use common::surface::{KeyboardStreamEvent, SurfaceClient};
use common::{FixtureLayer, LayerFixtureClient, LockFixtureClient, SessionProc};
use pikes::core::control::{
    validate_response_envelope, ControlCommand, InspectTarget, JsonValue, MAX_INPUT_TEXT_BYTES,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const MOD_SHIFT: u32 = 1;
const KEY_A: u32 = 30;
const KEY_LEFTSHIFT: u32 = 42;
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const PAYLOAD_A: &str = "yz r@example.com {a}/b-c";
const PAYLOAD_B: &str = "ß ü @ €";
const PAYLOAD_C: &str = "a\"b\\c{}/[]<>@€😀";
const PAYLOAD_MULTILINE: &str = "line1 ß\nline2\tü @ €\nend";
const RESERVED_KEYCODES: [u32; 10] = [14, 15, 28, 29, 42, 54, 56, 58, 97, 100];

fn canonical_exe() -> std::path::PathBuf {
    std::fs::canonicalize(std::env::current_exe().expect("current exe"))
        .expect("canonical test exe")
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

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn window_for_app(sess: &SessionProc, app_id: &str) -> JsonValue {
    array_field(&inspect_workspace(sess), "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .cloned()
        .unwrap_or_else(|| panic!("window {app_id} missing"))
}

fn window_id_for_app(sess: &SessionProc, app_id: &str) -> u64 {
    u64_field(&window_for_app(sess, app_id), "window_id")
}

fn session_and_layout(sess: &SessionProc) -> (String, u64) {
    let workspace = inspect_workspace(sess);
    (
        str_field(&workspace, "authority_session_id").to_string(),
        u64_field(&workspace, "layout_generation"),
    )
}

fn map_toplevel(client: &mut SurfaceClient, app_id: &str, tag: u8) {
    client.create_toplevel(1, app_id).expect("create toplevel");
    client
        .set_window_geometry(1, 0, 0, 120, 90)
        .expect("window geometry");
    client.commit_empty(1).expect("empty commit");
    client.wait_configure(1, 1, T).expect("configure");
    client.ack_latest_configure(1).expect("ack configure");
    client
        .commit_pattern(1, tag, 120, 90)
        .expect("commit pattern");
}

fn compile_keymap(layout: &str) -> Vec<u8> {
    let output = Command::new("xkbcli")
        .args(["compile-keymap", "--no-pretty", "--layout", layout])
        .output()
        .expect("run xkbcli compile-keymap");
    assert!(
        output.status.success(),
        "xkbcli compile-keymap {layout} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut text = output.stdout;
    while text.last() == Some(&0) {
        text.pop();
    }
    assert!(text.len() > 1000, "compiled {layout} keymap too small");
    text
}

fn expected_descriptor(text: &[u8]) -> Vec<u8> {
    let mut bytes = text.to_vec();
    bytes.push(0);
    bytes
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

struct InputBroker {
    stream: UnixStream,
}

impl InputBroker {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.input_socket_path()).expect("connect input.sock");
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        Self { stream }
    }

    fn send(&mut self, line: &str) {
        self.stream
            .write_all(line.as_bytes())
            .and_then(|_| self.stream.write_all(b"\n"))
            .and_then(|_| self.stream.flush())
            .unwrap_or_else(|e| panic!("send input source line {line:?}: {e}"));
    }

    fn hello(&mut self, name: &str) {
        self.send(&format!("hello caps=keyboard,pointer name={name}"));
    }

    fn modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        self.send(&format!("modifiers {depressed} {latched} {locked} {group}"));
    }

    fn key(&mut self, code: u32, pressed: bool) {
        self.send(&format!(
            "key {code} {}",
            if pressed { "pressed" } else { "released" }
        ));
    }

    fn tap(&mut self, code: u32) {
        self.key(code, true);
        self.key(code, false);
    }

    fn keymap(&mut self, text: &[u8]) {
        let hex = hex_bytes(text).replace(' ', "");
        for (index, chunk) in hex.as_bytes().chunks(1800).enumerate() {
            let chunk = std::str::from_utf8(chunk).expect("hex ascii");
            self.send(&format!("keymap {} {} {chunk}", text.len(), index * 900));
        }
    }
}

fn run_cli(sess: &SessionProc, args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args(args)
        .args([
            "--runtime-dir",
            sess.runtime_dir.to_str().expect("runtime dir"),
        ])
        .output()
        .expect("run pikes CLI");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn cli_text(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    text: &str,
    extra: &[&str],
) -> (bool, String, String) {
    let window = window_id.to_string();
    let mut args = vec![
        "input",
        "--window",
        window.as_str(),
        "--session",
        session,
        "--json",
    ];
    args.extend_from_slice(extra);
    args.push("text");
    args.push(text);
    run_cli(sess, &args)
}

fn parse_temp_keymap(bytes: &[u8]) -> BTreeMap<u32, char> {
    let text = String::from_utf8_lossy(bytes);
    assert!(text.contains("xkb_keycodes \"pikes_text\""), "{text}");
    assert!(text.contains("xkb_symbols \"pikes_text\""), "{text}");
    assert!(text.contains("minimum=8;maximum=127;"), "{text}");
    assert!(text.contains("type \"ONE_LEVEL\""), "{text}");
    assert!(text.contains("<RTRN>=36;<TAB>=23;<M>=8;"), "{text}");
    let codes_start = text.find("xkb_keycodes").expect("keycodes section");
    let codes_end = codes_start + text[codes_start..].find("};").expect("keycodes end");
    let mut codes: BTreeMap<String, u32> = BTreeMap::new();
    for part in text[codes_start..codes_end].split(';') {
        let part = part.trim();
        let Some(rest) = part.strip_prefix('<') else {
            continue;
        };
        let Some((name, value)) = rest.split_once(">=") else {
            continue;
        };
        let code: u32 = value.trim().parse().expect("keycode integer");
        assert!(code <= 255, "XKB keycode {code} outside conventional range");
        assert!(codes.insert(name.to_string(), code).is_none());
    }
    let mut map = BTreeMap::new();
    let mut rest = text.as_ref();
    while let Some(at) = rest.find("key <") {
        rest = &rest[at + 5..];
        let Some(close) = rest.find('>') else {
            break;
        };
        let name = &rest[..close];
        let after = &rest[close + 1..];
        let Some(open) = after.find('[') else {
            break;
        };
        let Some(end) = after[open + 1..].find(']') else {
            break;
        };
        let symbol = &after[open + 1..open + 1 + end];
        rest = &after[open + 1 + end..];
        let Some(&xkb) = codes.get(name) else {
            continue;
        };
        let ch = match symbol {
            "Return" => '\n',
            "Tab" => '\t',
            _ if symbol.starts_with('U') => {
                char::from_u32(u32::from_str_radix(&symbol[1..], 16).expect("unicode keysym"))
                    .expect("unicode scalar")
            }
            _ => continue,
        };
        assert!((8..=255).contains(&xkb), "XKB keycode {xkb} out of range");
        let evdev = xkb - 8;
        if ch == '\n' {
            assert_eq!((xkb, evdev), (36, 28), "Return reserved keycode");
        } else if ch == '\t' {
            assert_eq!((xkb, evdev), (23, 15), "Tab reserved keycode");
        } else {
            assert!(
                (2..=247).contains(&evdev) && !RESERVED_KEYCODES.contains(&evdev),
                "ordinary pool keycode {evdev} (xkb {xkb}) collided with structural code"
            );
            assert!(!ch.is_control(), "unsupported control in temporary keymap");
        }
        assert!(map.insert(evdev, ch).is_none(), "duplicate keycode {evdev}");
    }
    assert_eq!(map.get(&28), Some(&'\n'), "Return keycode 28 missing");
    assert_eq!(map.get(&15), Some(&'\t'), "Tab keycode 15 missing");
    map
}

fn inject_ok(
    sess: &SessionProc,
    client: &mut SurfaceClient,
    window_id: u64,
    session: &str,
    text: &str,
    human_keymap: &[u8],
) -> JsonValue {
    client
        .pump(Duration::from_millis(20))
        .expect("pump before text");
    let pre_status = sess.status();
    let keys_before = client.keyboard_keys().len();
    let mods_before = client.keyboard_modifiers().len();
    let keymaps_before = client.keymaps().len();
    let stream_before = client.keyboard_stream().len();
    let pre_modifier = client
        .keyboard_modifiers()
        .last()
        .map(|entry| entry.1)
        .unwrap_or(0);
    let (ok, stdout, stderr) = cli_text(sess, window_id, session, text, &[]);
    assert!(
        ok,
        "CLI text failed for {text:?}: stdout={stdout} stderr={stderr}"
    );
    let reply = validate_response_envelope(stdout.trim()).expect("canonical text response");
    assert!(bool_field(&reply, "ok"), "text failed: {reply:?}");
    assert_eq!(str_field(&reply, "op"), "input");
    assert_eq!(str_field(&reply, "input_action"), "text");
    assert_eq!(str_field(&reply, "status"), "dispatched");
    assert_eq!(str_field(&reply, "delivery"), "dispatched");
    assert_eq!(str_field(&reply, "acceptance"), "unconfirmed");
    assert_eq!(u64_field(&reply, "window_id"), window_id);
    assert_eq!(u64_field(&reply, "text_chars"), text.chars().count() as u64);
    assert!(u64_field(&reply, "dispatched_events") > 0);
    let key_events = 2 * text.chars().count();
    client
        .wait_until(
            |state| {
                state.keymaps.len() >= keymaps_before + 2
                    && state
                        .keymaps
                        .last()
                        .is_some_and(|entry| entry.bytes == human_keymap)
                    && state.keyboard_keys.len() >= keys_before + key_events
                    && state.keyboard_modifiers.len() >= mods_before + 2
            },
            T,
            "text injection events",
        )
        .expect("text injection events");
    let keymaps = &client.keymaps()[keymaps_before..];
    let temp_count = keymaps.len() - 1;
    assert!(temp_count >= 1, "temporary keymap events required");
    assert_eq!(
        keymaps.last().expect("restored keymap").bytes,
        human_keymap,
        "restored focused-client keymap descriptor must exactly match human keymap"
    );
    for keymap in &keymaps[..temp_count] {
        let _ = parse_temp_keymap(&keymap.bytes);
    }
    let keys = &client.keyboard_keys()[keys_before..];
    assert_eq!(keys.len(), key_events, "press/release per character");
    let mods = &client.keyboard_modifiers()[mods_before..];
    assert_eq!(mods.len(), temp_count + 1, "zero state per phase + restore");
    assert!(mods[..temp_count].iter().all(|m| m.1 == 0));
    assert_eq!(mods[temp_count].1, pre_modifier);

    // Client-side decode: follow keymap swaps and key events in wire order.
    let stream = &client.keyboard_stream()[stream_before..];
    let mut current: Option<BTreeMap<u32, char>> = None;
    let mut decoded = String::new();
    let mut pressed: Option<u32> = None;
    let mut restored = false;
    let mut seen_temp = 0usize;
    let mut zero_mods = 0usize;
    for event in stream {
        match event {
            KeyboardStreamEvent::Keymap(bytes) => {
                if bytes == human_keymap {
                    assert!(!restored, "human keymap restored twice");
                    restored = true;
                    current = None;
                } else {
                    assert!(!restored, "temporary keymap after restore");
                    current = Some(parse_temp_keymap(bytes));
                    seen_temp += 1;
                }
            }
            KeyboardStreamEvent::Key { key, pressed: down } => {
                assert!(!restored, "key event after human keymap restore");
                if *down {
                    assert!(pressed.is_none(), "duplicate key press");
                    let map = current
                        .as_ref()
                        .expect("key before active temporary keymap");
                    let ch = *map
                        .get(key)
                        .unwrap_or_else(|| panic!("key {key} unmapped in active keymap"));
                    decoded.push(ch);
                    pressed = Some(*key);
                } else {
                    assert_eq!(pressed, Some(*key), "matching release");
                    pressed = None;
                }
            }
            KeyboardStreamEvent::Modifiers { depressed } => {
                if restored {
                    assert_eq!(*depressed, pre_modifier);
                } else {
                    assert_eq!(*depressed, 0, "injected keys use zero modifiers");
                    zero_mods += 1;
                }
            }
        }
    }
    assert_eq!(
        decoded, text,
        "client-decoded text must match payload exactly"
    );
    assert_eq!(seen_temp, temp_count);
    assert_eq!(zero_mods, temp_count);
    assert!(restored, "human keymap not restored on keyboard stream");
    assert!(pressed.is_none(), "stuck key after text injection");
    let post_status = sess.status();
    assert_eq!(post_status["keys_down"], pre_status["keys_down"]);
    assert_eq!(
        post_status["modifiers_active"],
        pre_status["modifiers_active"]
    );
    assert_eq!(
        post_status["keymap_generation"],
        pre_status["keymap_generation"]
    );
    reply
}

fn cli_error(sess: &SessionProc, window_id: u64, session: &str, code: &str) -> JsonValue {
    let (ok, stdout, stderr) = cli_text(sess, window_id, session, PAYLOAD_B, &[]);
    assert!(!ok, "CLI text must fail with {code}: stdout={stdout}");
    assert!(
        stderr.is_empty(),
        "authority error must be JSON, stderr={stderr}"
    );
    let reply = validate_response_envelope(stdout.trim()).expect("canonical error response");
    assert!(
        !bool_field(&reply, "ok"),
        "expected error {code}: {reply:?}"
    );
    assert_eq!(str_field(&reply, "error"), code);
    reply
}

fn snapshot_client(client: &mut SurfaceClient) -> (usize, usize, usize) {
    client.pump(Duration::from_millis(30)).expect("pump client");
    (
        client.keymaps().len(),
        client.keyboard_keys().len(),
        client.keyboard_modifiers().len(),
    )
}

#[test]
fn layout_independent_text_input_restores_keymap_state_and_rejects_locked_or_unfocused() {
    let pikes_bin =
        std::fs::canonicalize(std::env::var_os("CARGO_BIN_EXE_pikes").expect("pikes bin"))
            .expect("canonical pikes binary");
    let test_exe = canonical_exe();
    let controllers = vec![
        format!("{},input", pikes_bin.display()),
        format!("{},input", test_exe.display()),
    ];
    let mut sess =
        SessionProc::launch_with_input_source_wm_and_controllers(1000, 3000, &controllers);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    map_toplevel(&mut client, "pikes.text.court", 19);
    wait_quiet(&sess, "text target mapped");
    client
        .wait_until(
            |state| {
                !state.keymaps.is_empty()
                    && !state.keyboard_enters.is_empty()
                    && !state.keyboard_modifiers.is_empty()
            },
            T,
            "initial focus/keymap",
        )
        .expect("initial focus/keymap");
    let id = window_id_for_app(&sess, "pikes.text.court");
    let (session, _layout) = session_and_layout(&sess);
    let initial_human = client
        .keymaps()
        .last()
        .expect("initial human keymap")
        .bytes
        .clone();
    let mut broker = InputBroker::connect(&sess);
    broker.hello("text-broker");
    sess.wait_status(
        |s| s.get("input_source_connected").is_some_and(|v| v == "1"),
        T,
        "input source connected",
    );
    let initial_generation = sess
        .status()
        .get("keymap_generation")
        .and_then(|v| v.parse::<u64>().ok())
        .expect("initial keymap generation");
    let layouts = [
        ("us", compile_keymap("us")),
        ("de", compile_keymap("de")),
        ("fr", compile_keymap("fr")),
    ];
    for (index, (name, text)) in layouts.iter().enumerate() {
        let expected = expected_descriptor(text);
        broker.keymap(text);
        let generation = initial_generation + index as u64 + 1;
        sess.wait_status(
            |s| {
                s.get("keymap_generation")
                    .and_then(|v| v.parse::<u64>().ok())
                    == Some(generation)
            },
            T,
            &format!("install {name} keymap"),
        );
        client
            .wait_until(
                |state| {
                    state
                        .keymaps
                        .last()
                        .is_some_and(|entry| entry.bytes == expected)
                },
                T,
                &format!("client received {name} keymap"),
            )
            .expect("client human keymap");
        for payload in [PAYLOAD_A, PAYLOAD_B, PAYLOAD_C, PAYLOAD_MULTILINE] {
            inject_ok(&sess, &mut client, id, &session, payload, &expected);
        }
        // More unique symbols than one ordinary keycode pool phase: multiple
        // phase keymaps inside one atomic transaction still decode exactly.
        let multi_phase: String = (0..130u32)
            .map(|index| char::from_u32(0x0400 + index).expect("cyrillic symbol"))
            .collect();
        inject_ok(&sess, &mut client, id, &session, &multi_phase, &expected);
        let mut interleaved: String = (0..60u32)
            .map(|index| char::from_u32(0x0500 + index).expect("interleaved symbol"))
            .collect();
        interleaved.push(char::from_u32(0x0500).expect("repeat phase 0 symbol"));
        interleaved.push(char::from_u32(0x0501).expect("repeat phase 0 symbol"));
        interleaved.push(char::from_u32(0x0540).expect("phase 1 symbol"));
        interleaved.push(char::from_u32(0x0500).expect("repeat phase 0 symbol"));
        inject_ok(&sess, &mut client, id, &session, &interleaved, &expected);
        // Physical input still reaches the client under the restored layout.
        let keys_before = client.keyboard_keys().len();
        let keymaps_before = client.keymaps().len();
        broker.tap(KEY_A);
        client
            .wait_until(
                |state| state.keyboard_keys.len() >= keys_before + 2,
                T,
                "physical key after text",
            )
            .expect("physical key after text");
        assert_eq!(client.keyboard_keys()[keys_before].1, KEY_A);
        assert_eq!(client.keymaps().len(), keymaps_before);
    }
    let human_fr = client.keymaps().last().expect("fr keymap").bytes.clone();
    assert_ne!(human_fr, initial_human);

    // Held physical modifier is preserved across the atomic transaction.
    broker.key(KEY_LEFTSHIFT, true);
    broker.modifiers(MOD_SHIFT, 0, 0, 0);
    sess.wait_status(
        |s| {
            s.get("keys_down").is_some_and(|v| v == "1")
                && s.get("modifiers_active").is_some_and(|v| v == "1")
        },
        T,
        "held physical shift",
    );
    inject_ok(&sess, &mut client, id, &session, PAYLOAD_B, &human_fr);
    let held = sess.status();
    assert_eq!(
        held["keys_down"], "1",
        "text injection must preserve held keys"
    );
    assert_eq!(
        held["modifiers_active"], "1",
        "text injection must preserve held modifiers"
    );
    assert_eq!(
        client.keyboard_modifiers().last().map(|entry| entry.1),
        Some(MOD_SHIFT)
    );
    broker.key(KEY_LEFTSHIFT, false);
    broker.modifiers(0, 0, 0, 0);
    sess.wait_status(
        |s| {
            s.get("keys_down").is_some_and(|v| v == "0")
                && s.get("modifiers_active").is_some_and(|v| v == "0")
        },
        T,
        "released shift",
    );
    client
        .wait_until(
            |state| {
                state
                    .keyboard_modifiers
                    .last()
                    .is_some_and(|entry| entry.1 == 0)
            },
            T,
            "client modifier restored to zero",
        )
        .expect("client modifier restored");

    // Local CLI validation rejects unsupported/oversized payloads before the socket.
    let (keymaps_before, keys_before, mods_before) = snapshot_client(&mut client);
    let status_before = sess.status();
    for text in ["a\rb", "a\u{7f}b"] {
        let (ok, stdout, stderr) = cli_text(&sess, id, &session, text, &[]);
        assert!(!ok, "control character text must fail locally");
        assert!(stdout.is_empty());
        assert!(stderr.contains("invalid text"), "{stderr}");
    }
    let oversized = "x".repeat(MAX_INPUT_TEXT_BYTES + 1);
    let (ok, _stdout, stderr) = cli_text(&sess, id, &session, &oversized, &[]);
    assert!(!ok);
    assert!(stderr.contains("invalid text"), "{stderr}");
    let too_many_unique: String = (0..433u32)
        .map(|index| char::from_u32(0x00a1 + index).expect("unique symbol"))
        .collect();
    let (ok, _stdout, stderr) = cli_text(&sess, id, &session, &too_many_unique, &[]);
    assert!(!ok, "unique-character overflow must reject locally");
    assert!(stderr.contains("too many distinct characters"), "{stderr}");
    let (ok, stdout, stderr) = cli_text(&sess, id, &session, "a", &["--modifiers", "1"]);
    assert!(!ok, "modifiers not valid for text: {stdout}");
    assert!(stderr.contains("--modifiers"), "{stderr}");
    assert_eq!(
        snapshot_client(&mut client),
        (keymaps_before, keys_before, mods_before)
    );
    assert_eq!(
        sess.status()["keymap_generation"],
        status_before["keymap_generation"]
    );

    // Authority structural validation rejects malformed resolved text actions.
    let malformed = [
        format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"text","keys":"aa","sequence":"AA"}}}}"#
        ),
        format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"text","keys":"a","sequence":"B"}}}}"#
        ),
        format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"text","keys":"a\u0001","sequence":"AA"}}}}"#
        ),
        format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"text","keys":"{}","sequence":"{}"}}}}"#,
            "x".repeat(MAX_INPUT_TEXT_BYTES + 1),
            "A"
        ),
        format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"text","keys":"{}","sequence":"A"}}}}"#,
            too_many_unique
        ),
    ];
    for request in malformed {
        let raw = sess.control(&request);
        let reply = validate_response_envelope(raw.trim()).expect("canonical error json");
        assert!(!bool_field(&reply, "ok"));
        assert_eq!(str_field(&reply, "error"), "invalid_action");
    }
    assert_eq!(
        snapshot_client(&mut client),
        (keymaps_before, keys_before, mods_before)
    );

    // Exclusive top layer owns focus: ordinary target text is refused.
    let target_focus = sess.status()["keyboard_focus"].clone();
    let mut layer = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Top,
        "pikes-text-layer",
        true,
    )
    .expect("connect exclusive layer");
    layer.wait_seat_capabilities(T).expect("layer seat caps");
    layer.set_anchor(5);
    layer.set_size(100, 50);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(1);
    let configure = layer.handshake(T).expect("layer handshake");
    assert_ne!(configure.serial, 0);
    layer
        .commit_solid([0x50, 0x60, 0x70, 0xFF], 100, 50, T)
        .expect("layer solid");
    sess.wait_status(
        |s| {
            s.get("keyboard_focus")
                .is_some_and(|focus| focus != &target_focus)
        },
        T,
        "exclusive layer focus",
    );
    let (keymaps_before, keys_before, mods_before) = snapshot_client(&mut client);
    cli_error(&sess, id, &session, "not_focused");
    assert_eq!(
        snapshot_client(&mut client),
        (keymaps_before, keys_before, mods_before)
    );
    layer.destroy_surface().expect("destroy exclusive layer");
    sess.wait_status(
        |s| {
            s.get("keyboard_focus")
                .is_some_and(|focus| focus == &target_focus)
        },
        T,
        "ordinary focus restored",
    );
    wait_quiet(&sess, "after exclusive layer");
    let human_after_layer = client.keymaps().last().expect("human keymap").bytes.clone();
    inject_ok(
        &sess,
        &mut client,
        id,
        &session,
        PAYLOAD_MULTILINE,
        &human_after_layer,
    );

    // Lock engaging and locked both refuse with zero delivery/state change.
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    let (keymaps_before, keys_before, mods_before) = snapshot_client(&mut client);
    let status_before = sess.status();
    cli_error(&sess, id, &session, "locked");
    assert_eq!(
        snapshot_client(&mut client),
        (keymaps_before, keys_before, mods_before)
    );
    assert_eq!(
        sess.status()["keymap_generation"],
        status_before["keymap_generation"]
    );
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");
    lock.get_lock_surface().expect("create lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("ack configure");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock solid");
    lock.wait_locked(T).expect("locked");
    let (keymaps_before, keys_before, mods_before) = snapshot_client(&mut client);
    let status_before = sess.status();
    cli_error(&sess, id, &session, "locked");
    assert_eq!(
        snapshot_client(&mut client),
        (keymaps_before, keys_before, mods_before)
    );
    assert_eq!(
        sess.status()["keymap_generation"],
        status_before["keymap_generation"]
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
    wait_quiet(&sess, "post unlock");
    sess.wait_status(
        |s| {
            s.get("keyboard_focus")
                .is_some_and(|focus| focus == &target_focus)
        },
        T,
        "focus after unlock",
    );
    let human_after_lock = client.keymaps().last().expect("human keymap").bytes.clone();
    inject_ok(
        &sess,
        &mut client,
        id,
        &session,
        PAYLOAD_C,
        &human_after_lock,
    );

    // Worker SIGKILL recovery preserves keymap state and text injection.
    wait_quiet(&sess, "before worker kill");
    let epoch0 = sess.epoch();
    let keygen_before = sess.status()["keymap_generation"].clone();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    wait_quiet(&sess, "after worker recovery");
    assert_eq!(sess.status()["keymap_generation"], keygen_before);
    assert_eq!(
        client
            .keymaps()
            .last()
            .expect("human keymap after recovery")
            .bytes,
        human_after_lock
    );
    inject_ok(
        &sess,
        &mut client,
        id,
        &session,
        PAYLOAD_B,
        &human_after_lock,
    );

    // No keyboard object on the focused target connection: explicit no_target.
    let mut headless = SurfaceClient::connect(&sess.socket_path, false).expect("connect headless");
    map_toplevel(&mut headless, "pikes.text.nokb", 23);
    wait_quiet(&sess, "headless mapped");
    let headless_id = window_id_for_app(&sess, "pikes.text.nokb");
    let (session2, _) = session_and_layout(&sess);
    let (ok, stdout, stderr) = cli_text(&sess, headless_id, &session2, "a", &[]);
    assert!(!ok, "headless target must reject: {stdout}");
    assert!(stderr.is_empty(), "{stderr}");
    let headless_reply =
        validate_response_envelope(stdout.trim()).expect("canonical headless refusal");
    assert_eq!(str_field(&headless_reply, "error"), "no_target");

    // No raw text leaks into status/diagnose/journal/events.
    for (name, text) in [
        ("status", sess.ctl("status")),
        ("diagnose", sess.ctl("diagnose")),
        ("journal", sess.ctl("journal")),
        (
            "events",
            sess.control(&ControlCommand::Events { since: 0 }.render_request_json()),
        ),
    ] {
        for needle in ["example.com", "ß ü", "😀"] {
            assert!(
                !text.contains(needle),
                "{name} leaked raw text {needle:?}: {text}"
            );
        }
    }
    assert!(client.protocol_error().is_none());
    assert!(headless.protocol_error().is_none());
    sess.quit();
}

struct AdapterBroker {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

impl AdapterBroker {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.runtime_dir.join("adapter.sock"))
            .expect("connect adapter.sock");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("adapter read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .expect("adapter write timeout");
        let reader = BufReader::new(stream.try_clone().expect("clone adapter socket"));
        Self { stream, reader }
    }

    fn send(&mut self, line: &str) {
        self.stream
            .write_all(line.as_bytes())
            .expect("write adapter line");
    }

    fn recv(&mut self) -> String {
        let mut line = String::new();
        self.reader.read_line(&mut line).expect("read adapter line");
        line
    }
}

#[test]
fn agent_text_bypasses_configured_bare_binding_on_pool_keycode() {
    let pikes_bin = std::fs::canonicalize(std::env::var_os("CARGO_BIN_EXE_pikes").expect("pikes"))
        .expect("canonical pikes");
    let test_exe = canonical_exe();
    let controllers = vec![
        format!("{},input", pikes_bin.display()),
        format!("{},input", test_exe.display()),
    ];
    let mut sess =
        SessionProc::launch_with_input_source_wm_and_controllers(1000, 3000, &controllers);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    map_toplevel(&mut client, "pikes.text.bypass", 29);
    wait_quiet(&sess, "bypass target mapped");
    client
        .wait_until(
            |state| {
                !state.keymaps.is_empty()
                    && !state.keyboard_enters.is_empty()
                    && !state.keyboard_modifiers.is_empty()
            },
            T,
            "initial bypass focus/keymap",
        )
        .expect("initial bypass focus");
    let id = window_id_for_app(&sess, "pikes.text.bypass");
    let (session, _) = session_and_layout(&sess);
    let human = client.keymaps().last().expect("human keymap").bytes.clone();
    let mut broker = InputBroker::connect(&sess);
    broker.hello("text-bypass-broker");
    sess.wait_status(
        |s| s.get("input_source_connected").is_some_and(|v| v == "1"),
        T,
        "bypass input source connected",
    );
    let mut adapter = AdapterBroker::connect(&sess);
    adapter.send("hello 5\n");
    assert_eq!(adapter.recv(), "ok hello\n");
    // A configured bare binding on non-typing keycode 99 and a binding pseudo
    // keycode, plus a Shift+pool-keycode binding that would match a physical
    // Shift held during injection if text events went through shortcut dispatch.
    adapter.send(
        "install 1 3\nrec 0 99 alias bare-pool\nrec 0 1021 alias wheel-pool\nrec 1 30 alias shifted-pool\nend 1\n",
    );
    assert_eq!(
        adapter.recv(),
        "ok install token=1 gen=1 records=3 native=0 aliases=3 defaults=0\n"
    );

    // The configured bare binding is live for a physical non-typing keycode.
    let keys_before = client.keyboard_keys().len();
    broker.tap(99);
    let status = sess.wait_status(
        |s| {
            s.get("adapter_dispatch_queued").is_some_and(|v| v == "1")
                && s.get("bindings_mode").is_some_and(|v| v == "configured")
        },
        T,
        "physical bare binding dispatch",
    );
    assert_eq!(status["workspace"], "1");
    assert_eq!(adapter.recv(), "dispatch bare-pool\n");
    client
        .pump(Duration::from_millis(20))
        .expect("pump consumed");
    assert_eq!(client.keyboard_keys().len(), keys_before);

    // Hold physical Shift: a 89-symbol multi-phase payload uses pool keycode
    // 30 (slot 24) for one symbol. Direct injected text must reach the app
    // with zero modifiers and must not trigger Shift+30 or any bare binding.
    broker.key(42, true);
    broker.modifiers(1, 0, 0, 0);
    sess.wait_status(
        |s| {
            s.get("keys_down").is_some_and(|v| v == "1")
                && s.get("modifiers_active").is_some_and(|v| v == "1")
        },
        T,
        "held physical shift for text bypass",
    );
    let payload: String = (0..89u32)
        .map(|index| char::from_u32(0x0100 + index).expect("symbol"))
        .collect();
    let reply = inject_ok(&sess, &mut client, id, &session, &payload, &human);
    assert_eq!(u64_field(&reply, "text_chars"), 89);
    let keys = &client.keyboard_keys()[keys_before..];
    assert!(
        keys.iter().any(|entry| entry.1 == 30 && entry.2),
        "expected pool keycode 30 press in {keys:?}"
    );
    let status = sess.status();
    assert_eq!(status["adapter_dispatch_queued"], "1");
    assert_eq!(status["workspace"], "1");
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["keys_down"], "1");
    assert_eq!(status["modifiers_active"], "1");
    broker.key(42, false);
    broker.modifiers(0, 0, 0, 0);
    sess.wait_status(
        |s| {
            s.get("keys_down").is_some_and(|v| v == "0")
                && s.get("modifiers_active").is_some_and(|v| v == "0")
        },
        T,
        "released shift after text bypass",
    );
    client.pump(Duration::from_millis(20)).expect("pump text");
    assert!(client.protocol_error().is_none());
    sess.quit();
}
