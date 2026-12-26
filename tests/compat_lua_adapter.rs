//! Default-suite tests for the external real-Lua compatibility adapter
//! protocol and the authority's private adapter socket / native binding table.
//! No real Lua or graphical app is required here: the protocol module is tested
//! directly from bounded shim output and the authority socket is exercised with
//! hand-built wire records.

#[cfg(feature = "lab-hooks")]
mod common;

#[path = "../src/compat_adapter/protocol.rs"]
mod protocol;

#[cfg(feature = "lab-hooks")]
use std::io::{BufRead, BufReader, Write};
#[cfg(feature = "lab-hooks")]
use std::net::Shutdown;
#[cfg(feature = "lab-hooks")]
use std::os::unix::net::UnixStream;
#[cfg(feature = "lab-hooks")]
use std::time::{Duration, Instant};

#[cfg(feature = "lab-hooks")]
use common::{LockFixtureClient, SessionProc};
#[cfg(feature = "lab-hooks")]
use protocol::HELLO_LINE;
use protocol::{
    encode_install, parse_chord, parse_hello_response, parse_install_response, parse_shim_output,
    translate, NativeAction, WireAction, MAX_BINDINGS, MAX_SHIM_OUTPUT_BYTES,
};

#[cfg(feature = "lab-hooks")]
const T: Duration = Duration::from_secs(10);
const MOD_SUPER: u32 = 64;
#[cfg(feature = "lab-hooks")]
const MOD_ALT: u32 = 8;

fn shim_text(binds: &[&str]) -> String {
    let mut out = String::new();
    out.push_str("shim_version\t1\n");
    out.push_str("lua_version\tLua 5.5.1  Copyright (C) 1994-2026 Lua.org, PUC-Rio\n");
    out.push_str("config\t/tmp/hyprland.lua\n");
    out.push_str("status\tok\n");
    out.push_str("records\t10\n");
    out.push_str(&format!("bind_calls\t{}\n", binds.len()));
    for bind in binds {
        out.push_str(bind);
        out.push('\n');
    }
    out
}

#[test]
fn chord_parser_matches_supported_keymap_names_and_code_syntax() {
    assert_eq!(parse_chord("SUPER + RETURN"), Ok((MOD_SUPER, 28)));
    assert_eq!(
        parse_chord("super + shift + code:10"),
        Ok((MOD_SUPER | 1, 2))
    );
    assert_eq!(parse_chord("SUPER + LEFT"), Ok((MOD_SUPER, 105)));
    assert_eq!(
        parse_chord("SUPER + SHIFT + RIGHT"),
        Ok((MOD_SUPER | 1, 106))
    );
    assert_eq!(parse_chord("SUPER + comma"), Ok((MOD_SUPER, 51)));
    assert_eq!(
        parse_chord("CTRL + ALT + DELETE"),
        Err("unsupported key".to_string())
    );
    assert_eq!(
        parse_chord("RETURN"),
        Err("chord needs a modifier and a key".to_string())
    );
    assert_eq!(
        parse_chord("SUPER + XF86AudioMute"),
        Err("unsupported key".to_string())
    );
    assert_eq!(
        parse_chord("META + A"),
        Err("unsupported modifier".to_string())
    );
    assert_eq!(
        parse_chord("SUPER + code:7"),
        Err("unsupported key".to_string())
    );
    assert_eq!(
        parse_chord("SUPER + code:"),
        Err("unsupported key".to_string())
    );
    assert_eq!(
        parse_chord("SUPER + A +"),
        Err("chord needs a modifier and a key".to_string())
    );
}

#[test]
fn shim_output_translates_supported_subset_and_counts_explicit_gaps() {
    let text = shim_text(&[
        "bind\tSUPER + LEFT\tFocus left\tnative\tfocus_prev\tdescription",
        "bind\tSUPER + RETURN\tTerminal\texec\tomarchy-launch-terminal\tdescription",
        "bind\tSUPER + RETURN\tTerminal2\texec\tsecond-command\tdescription",
        "bind\tSUPER + W\tClose\tunsupported\tdispatch:window.close\tdescription",
        "bind\tSUPER + XF86AudioMute\tMute\texec\tomarchy-audio-input-mute\tdescription,repeating",
        "bind\tXF86AudioRaise\tVolume\texec\tvolume\tdescription",
        "bind\tSUPER + G\tBad action\tnative\tunknown_action\tdescription",
        "bind\tSUPER + K\tBad cmd\texec\tbad\\ncommand\tdescription",
    ]);
    let report = parse_shim_output(&text).expect("parse shim");
    assert_eq!(report.bind_calls, 8);
    let translation = translate(&report).expect("translate");
    assert_eq!(translation.raw_binds, 8);
    assert_eq!(translation.bindings.len(), 2);
    assert_eq!(translation.native_count, 1);
    assert_eq!(translation.alias_count, 1);
    assert_eq!(translation.duplicate_shadows, 1);
    assert_eq!(translation.skipped_total, 5);
    let reasons: std::collections::BTreeMap<_, _> =
        translation.skipped_reasons.iter().cloned().collect();
    assert_eq!(reasons.get("dispatch"), Some(&1));
    assert_eq!(reasons.get("option_unsupported"), Some(&1));
    assert_eq!(reasons.get("keys_unsupported"), Some(&1));
    assert_eq!(reasons.get("action_unsupported"), Some(&1));
    assert_eq!(reasons.get("command_invalid"), Some(&1));
    assert_eq!(
        translation.bindings[0].action,
        WireAction::Native(NativeAction::FocusPrev)
    );
    // The later Super+Return binding shadows the earlier one; the alias is
    // derived from the final record index and holds only the last command.
    assert_eq!(
        translation.bindings[1].action,
        WireAction::Alias("c1".to_string())
    );
    assert_eq!(
        translation.aliases,
        vec![("c1".to_string(), "second-command".to_string())]
    );
    let wire = encode_install(7, &translation);
    assert_eq!(
        wire,
        "install 7 2\nrec 64 105 native focus_prev\nrec 64 28 alias c1\nend 7\n"
    );
}

#[test]
fn shim_parser_fails_closed_on_error_overflow_version_and_bounds() {
    let err = shim_text(&[]).replace("status\tok", "status\terror\n");
    assert!(parse_shim_output(&format!("{err}error\tboom\n")).is_err());
    let overflow = format!("{}overflow\t1\n", shim_text(&[]));
    assert_eq!(
        parse_shim_output(&overflow),
        Err("shim record overflow".to_string())
    );
    let wrong_lua = shim_text(&[]).replace("Lua 5.5.1", "Lua 5.4.6");
    assert!(parse_shim_output(&wrong_lua)
        .unwrap_err()
        .contains("unsupported Lua runtime"));
    let unknown = format!("{}mystery\t1\n", shim_text(&[]));
    assert!(parse_shim_output(&unknown)
        .unwrap_err()
        .contains("unknown shim line tag"));
    let oversized = format!("{}x", "a".repeat(MAX_SHIM_OUTPUT_BYTES));
    assert_eq!(
        parse_shim_output(&oversized),
        Err("shim output too large".to_string())
    );
    let malformed_bind = shim_text(&["bind\tSUPER + LEFT\tonly-three-fields"]);
    assert!(parse_shim_output(&malformed_bind).is_err());
}

#[test]
fn translation_rejects_more_than_max_bindings() {
    let mut binds = Vec::new();
    let modifiers = ["SUPER", "SUPER + SHIFT", "SUPER + ALT", "SUPER + CTRL"];
    let mut count = 0usize;
    let keys: Vec<u32> = (9..=62).chain([64, 65, 66]).collect();
    for modifier in &modifiers {
        for key in &keys {
            if count > MAX_BINDINGS {
                break;
            }
            binds.push(format!(
                "bind\t{} + code:{}\tN{count}\tnative\tfocus_next\tdescription",
                modifier, key
            ));
            count += 1;
        }
    }
    assert_eq!(count, MAX_BINDINGS + 1);
    let text = shim_text(&binds.iter().map(String::as_str).collect::<Vec<_>>());
    let report = parse_shim_output(&text).expect("parse shim");
    assert_eq!(translate(&report), Err("too_many_bindings".to_string()));
}

#[test]
fn install_response_parser_is_strict() {
    assert_eq!(parse_hello_response("ok hello\n"), Ok(()));
    assert!(parse_hello_response("ok hello extra").is_err());
    let ok = parse_install_response("ok install gen=3 records=73 native=15 aliases=58\n")
        .expect("parse ok");
    assert_eq!(ok.generation, 3);
    assert_eq!(ok.records, 73);
    assert_eq!(ok.native, 15);
    assert_eq!(ok.aliases, 58);
    assert_eq!(
        parse_install_response("err duplicate_chord\n"),
        Err("duplicate_chord".to_string())
    );
    assert!(parse_install_response("ok install gen=1 records=1\n").is_err());
    assert!(parse_install_response("garbage").is_err());
}

#[cfg(feature = "lab-hooks")]
struct AdapterClient {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

#[cfg(feature = "lab-hooks")]
impl AdapterClient {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.runtime_dir.join("adapter.sock"))
            .expect("connect adapter socket");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .expect("write timeout");
        let clone = stream.try_clone().expect("clone socket");
        Self {
            stream,
            reader: BufReader::new(clone),
        }
    }

    fn send(&mut self, text: &str) {
        self.stream
            .write_all(text.as_bytes())
            .expect("write adapter socket");
    }

    fn recv(&mut self) -> String {
        let mut line = String::new();
        self.reader.read_line(&mut line).expect("read adapter line");
        line
    }
}

#[cfg(feature = "lab-hooks")]
fn synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = sess.ctl(&format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(response.starts_with("ok"), "modifiers failed: {response}");
}

#[cfg(feature = "lab-hooks")]
fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) -> (String, String) {
    synth_modifiers(sess, depressed);
    let press = sess.ctl(&format!("synthetic-key {keycode} pressed"));
    let release = sess.ctl(&format!("synthetic-key {keycode} released"));
    synth_modifiers(sess, 0);
    (press, release)
}

#[cfg(feature = "lab-hooks")]
fn install_records(client: &mut AdapterClient, token: u64, lines: &[&str]) -> String {
    let mut text = format!("install {token} {}\n", lines.len());
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str(&format!("end {token}\n"));
    client.send(&text);
    client.recv()
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_adapter_socket_validates_records_dispatches_and_keeps_last_good() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let initial = sess.status();
    assert_eq!(initial["adapter_connected"], "0");
    assert_eq!(initial["bindings_installed"], "0");
    assert_eq!(initial["adapter_socket"], "present");

    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");

    let ok = install_records(
        &mut client,
        1,
        &["rec 64 28 alias c0", "rec 64 3 native workspace:1"],
    );
    assert!(
        ok.starts_with("ok install gen=1 records=2 native=1 aliases=1"),
        "unexpected install: {ok}"
    );
    let status = sess.status();
    assert_eq!(status["adapter_connected"], "1");
    assert_eq!(status["adapter_installs_ok"], "1");
    assert_eq!(status["bindings_installed"], "1");
    assert_eq!(status["bindings_records"], "2");
    assert_eq!(status["bindings_native"], "1");
    assert_eq!(status["bindings_aliases"], "1");
    assert_eq!(status["bindings_generation"], "1");

    // Invalid installations fail closed and retain the previous table.
    let dup = install_records(
        &mut client,
        2,
        &["rec 64 30 native focus_next", "rec 64 30 native focus_prev"],
    );
    assert_eq!(dup, "err duplicate_chord\n");
    let bad_key = install_records(&mut client, 3, &["rec 64 9999 native focus_next"]);
    assert_eq!(bad_key, "err invalid_keycode\n");
    let bad_alias = install_records(&mut client, 4, &["rec 64 28 alias bad/alias"]);
    assert_eq!(bad_alias, "err invalid_alias\n");
    let bad_workspace = install_records(&mut client, 5, &["rec 64 3 native workspace:3"]);
    assert_eq!(bad_workspace, "err invalid_workspace\n");
    let bad_token = {
        client.send("install 6 0\nend 7\n");
        client.recv()
    };
    assert_eq!(bad_token, "err install_token_mismatch\n");
    let count_mismatch = {
        client.send("install 7 1\nend 7\n");
        client.recv()
    };
    assert_eq!(count_mismatch, "err record_count_mismatch\n");
    let over_bound = {
        client.send("install 8 129\nend 8\n");
        client.recv()
    };
    assert_eq!(over_bound, "err too_many_bindings\n");
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "2");
    assert_eq!(status["bindings_rejected"], "2");
    assert_eq!(status["bindings_last_error"], "invalid_keycode");
    assert_eq!(status["adapter_installs_rejected"], "7");

    // Alias dispatch is asynchronous and bounded; native configured layout
    // actions run directly without an adapter round trip.
    let (press, release) = shortcut(&sess, MOD_SUPER, 28);
    assert!(
        press.contains("consumed"),
        "alias press not consumed: {press}"
    );
    assert!(release.contains("consumed"));
    assert_eq!(client.recv(), "dispatch c0\n");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "1");

    let (press, release) = shortcut(&sess, MOD_SUPER, 3);
    assert!(press.contains("consumed"));
    assert!(release.contains("consumed"));
    let status = sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "configured native workspace switch",
    );
    assert_eq!(status["adapter_dispatch_queued"], "1");
    assert_eq!(status["bindings_generation"], "1");

    // Hardcoded default Alt shortcuts remain the fallback for unchained chords.
    let (press, _) = shortcut(&sess, MOD_ALT, 2);
    assert!(press.contains("consumed"));
    let status = sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "default fallback workspace switch",
    );
    assert_eq!(status["bindings_generation"], "1");

    // Adapter loss keeps installed bindings; alias dispatch drops explicitly
    // and native shortcuts continue.
    client.stream.shutdown(Shutdown::Both).expect("shutdown");
    let status = sess.wait_status(
        |s| s.get("adapter_connected") == Some(&"0".to_string()),
        T,
        "adapter disconnect",
    );
    assert_eq!(status["bindings_installed"], "1");
    assert_eq!(status["bindings_records"], "2");
    assert!(status["adapter_disconnects"].parse::<u64>().unwrap() >= 1);
    let started = Instant::now();
    let (press, release) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed"));
    assert!(release.contains("consumed"));
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "alias dispatch with dead adapter blocked input"
    );
    let status = sess.status();
    assert_eq!(status["adapter_dispatch_queued"], "1");
    assert_eq!(status["adapter_dispatch_dropped"], "1");
    let (press, _) = shortcut(&sess, MOD_SUPER, 3);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "native switch with adapter dead",
    );

    // A restarted adapter reconnects and replaces the table atomically.
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let ok = install_records(&mut client, 9, &["rec 64 28 alias c0"]);
    assert!(ok.starts_with("ok install gen=2 records=1 native=0 aliases=1"));
    let status = sess.status();
    assert_eq!(status["adapter_connected"], "1");
    assert_eq!(status["bindings_generation"], "2");
    assert_eq!(status["bindings_records"], "1");
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed"));
    assert_eq!(client.recv(), "dispatch c0\n");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "2");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn locked_session_blocks_configured_bindings_and_alias_dispatch() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let ok = install_records(
        &mut client,
        1,
        &["rec 64 28 alias c0", "rec 64 3 native workspace:1"],
    );
    assert!(ok.starts_with("ok install gen=1"));

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture connect");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    let locked = sess.wait_status(
        |s| {
            s.get("locked") == Some(&"1".to_string())
                && s.get("lock_phase") == Some(&"locked".to_string())
        },
        T,
        "session locked",
    );
    assert_eq!(locked["bindings_installed"], "1");

    synth_modifiers(&sess, MOD_SUPER);
    let press = sess.ctl("synthetic-key 28 pressed");
    let release = sess.ctl("synthetic-key 28 released");
    let switch = sess.ctl("synthetic-key 3 pressed");
    let switch_release = sess.ctl("synthetic-key 3 released");
    synth_modifiers(&sess, 0);
    assert!(
        !press.contains("consumed") && !switch.contains("consumed"),
        "configured bindings must not be consumed by the WM while locked: {press:?} {switch:?}"
    );
    assert!(release.starts_with("ok"));
    assert!(switch_release.starts_with("ok"));
    lock.wait_key_count(1, T)
        .expect("lock surface keeps keyboard routing");
    let status = sess.status();
    assert_eq!(status["locked"], "1");
    assert_eq!(status["adapter_dispatch_queued"], "0");
    assert_eq!(status["wm_windows"], "0");
    assert_eq!(status["workspace"], "1");
    assert_eq!(status["bindings_generation"], "1");

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("locked") == Some(&"0".to_string()),
        T,
        "session unlocked",
    );
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed"));
    assert_eq!(client.recv(), "dispatch c0\n");
    let status = sess.wait_status(
        |s| s.get("adapter_dispatch_queued") == Some(&"1".to_string()),
        T,
        "alias dispatch after unlock",
    );
    assert_eq!(status["bindings_installed"], "1");
    assert_eq!(status["bindings_generation"], "1");
}
