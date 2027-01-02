//! Default-suite tests for the external real-Lua compatibility adapter
//! protocol and the authority's private adapter socket / native binding table.
//! No real Lua or graphical app is required here: the protocol module is tested
//! directly from bounded shim output and the authority socket is exercised with
//! hand-built wire records.

#[cfg(feature = "lab-hooks")]
mod common;

#[path = "../src/compat_adapter/policy.rs"]
mod policy;
#[path = "../src/compat_adapter/protocol.rs"]
mod protocol;
#[path = "../src/compat_adapter/rule_expr.rs"]
mod rule_expr;
#[path = "../src/compat_adapter/rule_match.rs"]
mod rule_match;
#[path = "../src/compat_adapter/state.rs"]
mod state;

#[cfg(feature = "lab-hooks")]
use std::collections::BTreeMap;
#[cfg(feature = "lab-hooks")]
use std::fs::{self, DirBuilder};
#[cfg(feature = "lab-hooks")]
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(feature = "lab-hooks")]
use std::net::Shutdown;
#[cfg(feature = "lab-hooks")]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
#[cfg(feature = "lab-hooks")]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(feature = "lab-hooks")]
use std::path::{Path, PathBuf};
#[cfg(feature = "lab-hooks")]
use std::process::{Child, ChildStdin, Command, Stdio};
#[cfg(feature = "lab-hooks")]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(feature = "lab-hooks")]
use std::sync::Arc;
#[cfg(feature = "lab-hooks")]
use std::thread;
#[cfg(feature = "lab-hooks")]
use std::time::{Duration, Instant};

#[cfg(feature = "lab-hooks")]
use common::{
    expected_solid_scene_with_borders, parse_wm_layout, wait_until, FixtureLayer,
    LayerFixtureClient, LockFixtureClient, SessionProc, SolidLayer, WmFixtureClient, WmLayoutEntry,
};
#[cfg(feature = "lab-hooks")]
use protocol::HELLO_LINE;
use protocol::{
    decode_callback_target, encode_callback_target, encode_install, encode_policy_request,
    encode_policy_request_with, encode_policy_result, parse_chord, parse_eval_request,
    parse_hello_response, parse_install_error, parse_install_response, parse_policy_request,
    parse_policy_result, parse_reload_request, parse_rule_opacity, parse_runtime_action,
    parse_runtime_config_layout, parse_runtime_env, parse_runtime_invoked, parse_runtime_on,
    parse_runtime_timer, parse_runtime_workspace_rule_dwindle, parse_runtime_workspace_rule_layout,
    parse_shim_output, translate, AckOutcome, AliasBook, DispatchLookup, EvalRequest,
    InvokedStatus, NativeAction, PolicyMode, PolicyResult, RawBind, RuleIdleInhibit, RuleOpacity,
    RuleProps, RuntimeAction, ShimEvent, ShimReport, ShimTimer, WindowRule, WireAction,
    WorkspaceMode, KEYCODE_MOUSE_DOWN, KEYCODE_MOUSE_LEFT, KEYCODE_MOUSE_RIGHT, KEYCODE_MOUSE_UP,
    MAX_BINDINGS, MAX_EVAL_REQUEST_BYTES, MAX_EVENT_REGISTRATIONS, MAX_SHIM_OUTPUT_BYTES,
    MOD_CONTROL, MOD_SHIFT, OPTION_LOCKED, OPTION_MOUSE, OPTION_NON_CONSUMING, OPTION_REPEATING,
};
#[cfg(feature = "lab-hooks")]
use rustix::process::{kill_process_group, Pid, Signal};

#[cfg(feature = "lab-hooks")]
const T: Duration = Duration::from_secs(10);
const MOD_SUPER: u32 = 64;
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
        Ok((MOD_CONTROL | MOD_ALT, 111))
    );
    assert_eq!(
        parse_chord("RETURN"),
        Err("chord needs a modifier and a key".to_string())
    );
    assert_eq!(parse_chord("PRINT"), Ok((0, 99)));
    assert_eq!(parse_chord("PrintScreen"), Ok((0, 99)));
    assert_eq!(parse_chord("xf86audioraisevolume"), Ok((0, 115)));
    assert_eq!(parse_chord("XF86MonBrightnessUp"), Ok((0, 225)));
    assert_eq!(parse_chord("PAUSE"), Ok((0, 119)));
    assert_eq!(parse_chord("MENU"), Ok((0, 127)));
    for rejected in ["A", "5", "RETURN", "F5", "SPACE", "code:38", "XF86Bogus"] {
        assert_eq!(
            parse_chord(rejected),
            Err("chord needs a modifier and a key".to_string()),
            "bare {rejected:?}"
        );
    }
    assert_eq!(parse_chord("SUPER + XF86AudioMute"), Ok((MOD_SUPER, 113)));
    assert_eq!(
        parse_chord("SHIFT + XF86MonBrightnessUp"),
        Ok((MOD_SHIFT, 225))
    );
    assert_eq!(
        parse_chord("SUPER + SHIFT + code:201"),
        Ok((MOD_SUPER | MOD_SHIFT, 193))
    );
    assert_eq!(parse_chord("SUPER + code:1031"), Ok((MOD_SUPER, 1023)));
    assert_eq!(
        parse_chord("META + A"),
        Err("unsupported modifier".to_string())
    );
    assert_eq!(
        parse_chord("SUPER + code:7"),
        Err("unsupported key".to_string())
    );
    assert_eq!(
        parse_chord("SUPER + code:1032"),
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
fn wheel_chords_parse_encode_and_reject_reserved_variants() {
    assert_eq!(KEYCODE_MOUSE_DOWN, 0x3fd);
    assert_eq!(KEYCODE_MOUSE_UP, 0x3fe);
    assert_eq!(
        parse_chord("SUPER + mouse_down"),
        Ok((MOD_SUPER, KEYCODE_MOUSE_DOWN))
    );
    assert_eq!(
        parse_chord("SUPER + MOUSE_UP"),
        Ok((MOD_SUPER, KEYCODE_MOUSE_UP))
    );
    assert_eq!(parse_chord("mouse_down"), Ok((0, KEYCODE_MOUSE_DOWN)));
    assert_eq!(parse_chord("MOUSE_UP"), Ok((0, KEYCODE_MOUSE_UP)));
    assert_eq!(
        parse_chord("super+shift+mouse_up"),
        Ok((MOD_SUPER | 1, KEYCODE_MOUSE_UP))
    );
    for (chord, expected) in [
        ("SUPER + MOUSE_LEFT", "unsupported key"),
        ("SUPER + mouse_side", "unsupported key"),
        ("MOUSE_DOWN + A", "unsupported modifier"),
        ("SUPER + MOUSE_DOWN + MOUSE_UP", "unsupported modifier"),
        ("SUPER + code:1029", "unsupported key"),
        ("SUPER + code:1030", "unsupported key"),
    ] {
        assert_eq!(
            parse_chord(chord),
            Err(expected.to_string()),
            "chord {chord:?}"
        );
    }
    let text = shim_text(&[
        "bind\tSUPER + mouse_down\tScroll forward\tnative\tworkspace_rel:1\tdescription",
        "bind\tSUPER + mouse_up\tScroll backward\tnative\tworkspace_rel:-1\tdescription",
        "bind\tmouse_down\tWheel alias\texec\tcmd\tdescription",
    ]);
    let report = parse_shim_output(&text).expect("parse wheel shim");
    let translation = translate(&report, "t1").expect("translate wheel");
    assert_eq!(translation.bindings.len(), 3);
    assert_eq!(translation.native_count, 2);
    assert_eq!(translation.alias_count, 1);
    assert_eq!(
        encode_install(9, &translation),
        "install 9 3\nrec 64 1021 native workspace_rel:1 - 6d6f7573655f646f776e 5363726f6c6c20666f7277617264\nrec 64 1022 native workspace_rel:-1 - 6d6f7573655f7570 5363726f6c6c206261636b77617264\nrec 0 1021 alias t1-2 - 6d6f7573655f646f776e 576865656c20616c696173\nend 9\n"
    );
}

#[test]
fn pointer_button_chords_parse_encode_and_reject_reserved_variants() {
    assert_eq!(KEYCODE_MOUSE_LEFT, 0x3fb);
    assert_eq!(KEYCODE_MOUSE_RIGHT, 0x3fc);
    assert_eq!(
        parse_chord("SUPER + mouse:272"),
        Ok((MOD_SUPER, KEYCODE_MOUSE_LEFT))
    );
    assert_eq!(
        parse_chord("SUPER + mouse:273"),
        Ok((MOD_SUPER, KEYCODE_MOUSE_RIGHT))
    );
    assert_eq!(parse_chord("mouse:272"), Ok((0, KEYCODE_MOUSE_LEFT)));
    assert_eq!(parse_chord("MOUSE:273"), Ok((0, KEYCODE_MOUSE_RIGHT)));
    assert_eq!(
        parse_chord("super+shift+mouse:272"),
        Ok((MOD_SUPER | MOD_SHIFT, KEYCODE_MOUSE_LEFT))
    );
    for (chord, expected) in [
        ("SUPER + mouse:271", "unsupported key"),
        ("SUPER + mouse:274", "unsupported key"),
        ("SUPER + mouse:", "unsupported key"),
        ("SUPER + mouse:0272", "unsupported key"),
        ("SUPER + mouse:-272", "unsupported key"),
        ("SUPER + mouse:272:1", "unsupported key"),
        ("SUPER + code:1027", "unsupported key"),
        ("SUPER + code:1028", "unsupported key"),
        ("SUPER + code:1029", "unsupported key"),
        ("SUPER + code:1030", "unsupported key"),
        ("mouse:272 + A", "unsupported modifier"),
    ] {
        assert_eq!(
            parse_chord(chord),
            Err(expected.to_string()),
            "chord {chord:?}"
        );
    }
}

#[test]
fn mouse_interactive_binds_require_exact_option_and_encode() {
    let text = shim_text(&[
        "bind\tSUPER + mouse:272\tMove window\tnative\twindow_drag\tdescription,mouse=1",
        "bind\tSUPER + mouse:273\tResize window\tnative\twindow_resize\tdescription,mouse=1",
        "bind\tSUPER + mouse:272\tDrag args\tunsupported\twindow_drag\tdescription,mouse=1",
        "bind\tSUPER + SHIFT + mouse:273\tResize args\tunsupported\twindow_resize\tdescription,mouse=1",
        "bind\tSUPER + mouse:272\tMissing option\tnative\twindow_drag\tdescription",
        "bind\tSUPER + mouse:272\tUnknown option\tnative\twindow_drag\tdescription,bogus,mouse=1",
        "bind\tSUPER + mouse:272\tMouse false\tnative\twindow_drag\tdescription,mouse=0",
        "bind\tSUPER + mouse:272\tCombined\tnative\twindow_drag\tdescription,locked=1,mouse=1",
        "bind\tSUPER + A\tWrong key\tnative\twindow_drag\tdescription,mouse=1",
        "bind\tSUPER + mouse:272\tWrong action\tnative\tclose\tdescription,mouse=1",
        "bind\tSUPER + mouse:272\tExec mouse\texec\tcmd\tdescription,mouse=1",
    ]);
    let report = parse_shim_output(&text).expect("parse mouse shim");
    let translation = translate(&report, "t1").expect("translate mouse binds");
    assert_eq!(translation.raw_binds, 11);
    assert_eq!(translation.bindings.len(), 2);
    assert_eq!(translation.native_count, 2);
    assert_eq!(translation.skipped_total, 9);
    let reasons: std::collections::BTreeMap<_, _> =
        translation.skipped_reasons.iter().cloned().collect();
    assert_eq!(reasons.get("window_drag"), Some(&1));
    assert_eq!(reasons.get("window_resize"), Some(&1));
    assert_eq!(reasons.get("option_unsupported"), Some(&7));
    assert!(translation
        .bindings
        .iter()
        .all(|binding| binding.options == OPTION_MOUSE));
    assert_eq!(
        translation.bindings[0].action,
        WireAction::Native(NativeAction::WindowDrag)
    );
    assert_eq!(
        translation.bindings[1].action,
        WireAction::Native(NativeAction::WindowResize)
    );
    assert_eq!(
        encode_install(5, &translation),
        "install 5 2\nrec 64 1019 native window_drag mouse 6d6f7573653a323732 4d6f76652077696e646f77\nrec 64 1020 native window_resize mouse 6d6f7573653a323733 526573697a652077696e646f77\nend 5\n"
    );
}

#[test]
fn shim_translates_bare_non_typing_keys_and_skips_bare_typing() {
    let text = shim_text(&[
        "bind\tPRINT\tScreenshot\texec\tomarchy-capture-screenshot\tdescription",
        "bind\tXF86AudioRaiseVolume\tVolume up\tglobal\tomarchy:audio.raise\tdescription",
        "bind\tXF86MonBrightnessUp\tBrightness up\tnative\tfocus_next\tdescription",
        "bind\tRETURN\tTerminal\texec\tcmd\tdescription",
        "bind\tA\tLetter\texec\tcmd\tdescription",
    ]);
    let report = parse_shim_output(&text).expect("parse bare shim");
    let translation = translate(&report, "t1").expect("translate bare");
    assert_eq!(translation.raw_binds, 5);
    assert_eq!(translation.bindings.len(), 3);
    assert_eq!(translation.alias_count, 1);
    assert_eq!(translation.global_count, 1);
    assert_eq!(translation.native_count, 1);
    assert_eq!(translation.skipped_total, 2);
    let reasons: std::collections::BTreeMap<_, _> =
        translation.skipped_reasons.iter().cloned().collect();
    assert_eq!(reasons.get("keys_unsupported"), Some(&2));
    assert!(translation.bindings.iter().all(|b| b.modifiers == 0));
    assert_eq!(
        encode_install(7, &translation),
        "install 7 3\nrec 0 99 alias t1-0 - 5052494e54 53637265656e73686f74\nrec 0 115 global omarchy:audio.raise - 58463836417564696f5261697365566f6c756d65 566f6c756d65207570\nrec 0 225 native focus_next - 584638364d6f6e4272696768746e6573735570 4272696768746e657373207570\nend 7\n"
    );
}

#[test]
fn native_move_follow_payloads_map_to_distinct_wire_tokens() {
    assert_eq!(
        NativeAction::from_shim_payload("move_focused_to_workspace:3"),
        Some(NativeAction::MoveFocusedToWorkspace(3))
    );
    assert_eq!(
        NativeAction::from_shim_payload("move_focused_to_workspace_follow:3"),
        Some(NativeAction::MoveFocusedToWorkspaceFollow(3))
    );
    assert_eq!(
        NativeAction::MoveFocusedToWorkspace(3).wire_token(),
        "move_workspace:3"
    );
    assert_eq!(
        NativeAction::MoveFocusedToWorkspaceFollow(3).wire_token(),
        "move_workspace_follow:3"
    );
    assert_eq!(
        NativeAction::from_shim_payload("move_focused_to_workspace_follow:10"),
        None
    );
    assert_eq!(
        NativeAction::from_shim_payload("toggle_split"),
        Some(NativeAction::ToggleSplit)
    );
    assert_eq!(NativeAction::ToggleSplit.wire_token(), "toggle_split");
    assert_eq!(
        NativeAction::from_shim_payload("maximized"),
        Some(NativeAction::ToggleMaximized)
    );
    assert_eq!(NativeAction::ToggleMaximized.wire_token(), "maximized");
    assert_eq!(
        NativeAction::from_shim_payload("workspace_rel:1"),
        Some(NativeAction::SwitchWorkspaceRelative(1))
    );
    assert_eq!(
        NativeAction::from_shim_payload("workspace_rel:-1"),
        Some(NativeAction::SwitchWorkspaceRelative(-1))
    );
    assert_eq!(
        NativeAction::from_shim_payload("previous_workspace"),
        Some(NativeAction::SwitchWorkspacePrevious)
    );
    assert_eq!(
        NativeAction::SwitchWorkspaceRelative(-1).wire_token(),
        "workspace_rel:-1"
    );
    assert_eq!(
        NativeAction::SwitchWorkspacePrevious.wire_token(),
        "previous_workspace"
    );
    assert_eq!(
        NativeAction::from_shim_payload("resize:-100:0"),
        Some(NativeAction::Resize { x: -100, y: 0 })
    );
    assert_eq!(
        NativeAction::Resize { x: 0, y: 300 }.wire_token(),
        "resize:0:300"
    );
    for rejected in [
        "resize:",
        "resize:1",
        "resize:0:0",
        "resize:-0:1",
        "resize:01:0",
        "resize:1025:0",
        "resize:0:-1025",
        "resize:+1:0",
        "resize:1.0:0",
        "resize:1:2:3",
    ] {
        assert_eq!(
            NativeAction::from_shim_payload(rejected),
            None,
            "payload {rejected:?}"
        );
    }
}

#[test]
fn native_resize_payloads_translate_all_pinned_records_and_encode() {
    let pinned = [
        ("SUPER + code:20", "resize:-100:0"),
        ("SUPER + code:21", "resize:100:0"),
        ("SUPER + SHIFT + code:20", "resize:0:-100"),
        ("SUPER + SHIFT + code:21", "resize:0:100"),
        ("SUPER + ALT + code:20", "resize:-25:0"),
        ("SUPER + ALT + code:21", "resize:25:0"),
        ("SUPER + SHIFT + ALT + code:20", "resize:0:-25"),
        ("SUPER + SHIFT + ALT + code:21", "resize:0:25"),
        ("SUPER + CTRL + code:20", "resize:-300:0"),
        ("SUPER + CTRL + code:21", "resize:300:0"),
        ("SUPER + CTRL + SHIFT + code:20", "resize:0:-300"),
        ("SUPER + CTRL + SHIFT + code:21", "resize:0:300"),
    ];
    let mut records = Vec::new();
    for (keys, payload) in pinned {
        records.push(format!(
            "bind\t{keys}\tResize\tnative\t{payload}\tdescription"
        ));
    }
    let raw: Vec<&str> = records.iter().map(String::as_str).collect();
    let report = parse_shim_output(&shim_text(&raw)).expect("parse resize shim");
    let translation = translate(&report, "t1").expect("translate resize binds");
    assert_eq!(translation.raw_binds, 12);
    assert_eq!(translation.bindings.len(), 12);
    assert_eq!(translation.native_count, 12);
    assert_eq!(translation.skipped_total, 0);
    let encoded = encode_install(11, &translation);
    assert!(encoded.starts_with("install 11 12\n"));
    for (keys, payload) in pinned {
        let (mods, key) = parse_chord(keys).unwrap();
        let label = keys.rsplit('+').next().unwrap().trim();
        let label_hex: String = label.bytes().map(|b| format!("{b:02x}")).collect();
        assert!(
            encoded.contains(&format!(
                "rec {mods} {key} native {payload} - {label_hex} 526573697a65\n"
            )),
            "missing encoded record for {keys}"
        );
    }
    assert!(encoded.ends_with("end 11\n"));
    let invalid = shim_text(&[
        "bind\tSUPER + code:20\tBad\tnative\tresize:1025:0\tdescription",
        "bind\tSUPER + code:21\tBad\tnative\tresize:0:0\tdescription",
        "bind\tSUPER + ALT + code:20\tBad\tnative\tresize:1:2:3\tdescription",
        "bind\tSUPER + ALT + code:21\tOld\tunsupported\twindow_resize\tdescription",
        // D180 policy: native actions never carry locked/repeating options; an
        // explicitly optioned resize is skipped, never silently dropped.
        "bind\tSUPER + code:20\tRepeat\tnative\tresize:-100:0\tdescription,repeating",
        "bind\tSUPER + code:21\tLocked\tnative\tresize:100:0\tdescription,locked",
    ]);
    let report = parse_shim_output(&invalid).expect("parse invalid resize shim");
    let translation = translate(&report, "t1").expect("translate invalid resize");
    assert_eq!(translation.bindings.len(), 0);
    assert_eq!(translation.skipped_total, 6);
    let reasons: std::collections::BTreeMap<_, _> =
        translation.skipped_reasons.iter().cloned().collect();
    assert_eq!(reasons.get("action_unsupported"), Some(&3));
    assert_eq!(reasons.get("window_resize"), Some(&1));
    assert_eq!(reasons.get("option_unsupported"), Some(&2));
}

#[test]
fn native_special_workspace_payloads_translate_the_four_pinned_records() {
    for (payload, wire) in [
        ("toggle_special:scratchpad", "toggle_special:scratchpad"),
        (
            "move_focused_to_special:scratchpad",
            "move_special:scratchpad",
        ),
        ("toggle_special:qconsole", "toggle_special:qconsole"),
        ("move_focused_to_special:qconsole", "move_special:qconsole"),
        (
            "move_focused_to_special_follow:qconsole",
            "move_special_follow:qconsole",
        ),
    ] {
        let action = NativeAction::from_shim_payload(payload)
            .unwrap_or_else(|| panic!("valid special payload {payload:?}"));
        assert_eq!(action.wire_token(), wire);
    }
    for rejected in [
        "toggle_special:",
        "toggle_special:bad name",
        "toggle_special:special:scratchpad",
        "toggle_special:slash/name",
        "move_focused_to_special:",
        "move_focused_to_special:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ] {
        assert_eq!(
            NativeAction::from_shim_payload(rejected),
            None,
            "payload {rejected:?}"
        );
    }
    assert_eq!(
        NativeAction::from_shim_payload("move_focused_to_special_follow:a-b_c")
            .unwrap()
            .wire_token(),
        "move_special_follow:a-b_c"
    );

    let text = shim_text(&[
        "bind\tSUPER + S\tToggle scratchpad\tnative\ttoggle_special:scratchpad\tdescription",
        "bind\tSUPER + ALT + S\tMove window to scratchpad\tnative\tmove_focused_to_special:scratchpad\tdescription",
        "bind\tSUPER + code:49\tToggle Quake console\tnative\ttoggle_special:qconsole\tdescription",
        "bind\tSUPER + SHIFT + code:49\tMove window to Quake console\tnative\tmove_focused_to_special:qconsole\tdescription",
    ]);
    let report = parse_shim_output(&text).expect("parse special shim");
    let translation = translate(&report, "t1").expect("translate special binds");
    assert_eq!(translation.raw_binds, 4);
    assert_eq!(translation.bindings.len(), 4);
    assert_eq!(translation.native_count, 4);
    assert_eq!(translation.alias_count, 0);
    assert_eq!(translation.global_count, 0);
    assert_eq!(translation.skipped_total, 0);
    assert!(matches!(
        translation.bindings[0].action,
        WireAction::Native(NativeAction::ToggleSpecial(_))
    ));
    assert!(matches!(
        translation.bindings[1].action,
        WireAction::Native(NativeAction::MoveFocusedToSpecial(_))
    ));
    assert!(matches!(
        translation.bindings[2].action,
        WireAction::Native(NativeAction::ToggleSpecial(_))
    ));
    assert!(matches!(
        translation.bindings[3].action,
        WireAction::Native(NativeAction::MoveFocusedToSpecial(_))
    ));
    let (mods, key) = parse_chord("SUPER + S").unwrap();
    let (alt_mods, alt_key) = parse_chord("SUPER + ALT + S").unwrap();
    let (q_mods, q_key) = parse_chord("SUPER + code:49").unwrap();
    let (sq_mods, sq_key) = parse_chord("SUPER + SHIFT + code:49").unwrap();
    assert_eq!(
        encode_install(7, &translation),
        format!(
            "install 7 4\nrec {mods} {key} native toggle_special:scratchpad - 53 546f67676c652073637261746368706164\nrec {alt_mods} {alt_key} native move_special:scratchpad - 53 4d6f76652077696e646f7720746f2073637261746368706164\nrec {q_mods} {q_key} native toggle_special:qconsole - 636f64653a3439 546f67676c65205175616b6520636f6e736f6c65\nrec {sq_mods} {sq_key} native move_special:qconsole - 636f64653a3439 4d6f76652077696e646f7720746f205175616b6520636f6e736f6c65\nend 7\n"
        )
    );
    assert_eq!(NativeAction::from_shim_payload("workspace_rel:0"), None);
    assert_eq!(NativeAction::from_shim_payload("workspace_rel:10"), None);
    assert_eq!(NativeAction::from_shim_payload("workspace_rel:+1"), None);
    // D198 bounded window-group native payloads and wire tokens.
    for (payload, wire) in [
        ("group_toggle", "group_toggle"),
        ("group_next", "group_next"),
        ("group_prev", "group_prev"),
        ("group_move_out", "group_move_out"),
        ("group_active:1", "group_active:1"),
        ("group_active:8", "group_active:8"),
        ("move_into_group:left", "move_into_group:left"),
        ("move_into_group:right", "move_into_group:right"),
        ("move_into_group:up", "move_into_group:up"),
        ("move_into_group:down", "move_into_group:down"),
    ] {
        let action = NativeAction::from_shim_payload(payload)
            .unwrap_or_else(|| panic!("group payload {payload:?} rejected"));
        assert_eq!(action.wire_token(), wire);
    }
    for rejected in [
        "group_active:0",
        "group_active:9",
        "group_active:01",
        "group_active:+1",
        "move_into_group:diagonal",
        "move_into_group:",
    ] {
        assert_eq!(NativeAction::from_shim_payload(rejected), None);
    }
}

#[test]
fn native_monitor_zorder_and_duplicate_stock_chords_translate_in_declaration_order() {
    for (payload, wire) in [
        ("focus_monitor_next", "focus_monitor_next"),
        ("focus_monitor_prev", "focus_monitor_prev"),
        ("move_to_monitor:left", "move_to_monitor:left"),
        ("move_to_monitor:right", "move_to_monitor:right"),
        ("move_to_monitor:up", "move_to_monitor:up"),
        ("move_to_monitor:down", "move_to_monitor:down"),
        ("move_window_to_monitor:left", "move_window_to_monitor:left"),
        (
            "move_window_to_monitor:right",
            "move_window_to_monitor:right",
        ),
        ("move_window_to_monitor:up", "move_window_to_monitor:up"),
        ("move_window_to_monitor:down", "move_window_to_monitor:down"),
        ("alter_zorder_top", "alter_zorder_top"),
        ("alter_zorder_bottom", "alter_zorder_bottom"),
    ] {
        let action = NativeAction::from_shim_payload(payload)
            .unwrap_or_else(|| panic!("monitor/zorder payload {payload:?} rejected"));
        assert_eq!(action.wire_token(), wire);
    }
    for rejected in [
        "move_to_monitor:",
        "move_to_monitor:l",
        "move_to_monitor:left ",
        "move_to_monitor:diagonal",
        "move_window_to_monitor:",
        "move_window_to_monitor:side",
        "move_window_to_monitor:left ",
        "focus_monitor:1",
        "alter_zorder_top:true",
    ] {
        assert_eq!(
            NativeAction::from_shim_payload(rejected),
            None,
            "payload {rejected:?}"
        );
    }

    // Pinned stock declaration order for the two shared chords plus the
    // recovered monitor/focus/zorder records.
    let text = shim_text(&[
        "bind\tALT + SHIFT + TAB\tReveal active window on top\tnative\talter_zorder_bottom\tdescription",
        "bind\tALT + SHIFT + TAB\tFocus on previous window\tnative\tfocus_prev\tdescription",
        "bind\tALT + TAB\tFocus on next window\tnative\tfocus_next\tdescription",
        "bind\tALT + TAB\tReveal active window on top\tnative\talter_zorder_top\tdescription",
        "bind\tCTRL + ALT + TAB\tFocus on next monitor\tnative\tfocus_monitor_next\tdescription",
        "bind\tCTRL + ALT + SHIFT + TAB\tFocus on previous monitor\tnative\tfocus_monitor_prev\tdescription",
        "bind\tSUPER + SHIFT + ALT + LEFT\tMove workspace to left monitor\tnative\tmove_to_monitor:left\tdescription",
        "bind\tSUPER + SHIFT + CTRL + LEFT\tMove window to left monitor\tnative\tmove_window_to_monitor:left\tdescription",
    ]);
    let report = parse_shim_output(&text).expect("parse monitor shim");
    let translation = translate(&report, "t1").expect("translate monitor binds");
    assert_eq!(translation.raw_binds, 8);
    assert_eq!(translation.bindings.len(), 6);
    assert_eq!(translation.native_count, 6);
    assert_eq!(translation.alias_count, 0);
    assert_eq!(translation.global_count, 0);
    assert_eq!(translation.skipped_total, 0);
    assert_eq!(translation.duplicate_shadows, 0);
    assert_eq!(
        translation.bindings[0].action,
        WireAction::NativeSequence(vec![
            NativeAction::AlterZorderBottom,
            NativeAction::FocusPrev,
        ])
    );
    assert_eq!(
        translation.bindings[1].action,
        WireAction::NativeSequence(vec![NativeAction::FocusNext, NativeAction::AlterZorderTop])
    );
    assert_eq!(
        translation.bindings[2].action,
        WireAction::Native(NativeAction::FocusMonitorNext)
    );
    assert_eq!(
        translation.bindings[3].action,
        WireAction::Native(NativeAction::FocusMonitorPrev)
    );
    assert_eq!(
        translation.bindings[4].action,
        WireAction::Native(NativeAction::MoveToMonitor("left"))
    );
    assert_eq!(
        translation.bindings[5].action,
        WireAction::Native(NativeAction::MoveWindowToMonitor("left"))
    );
    let (alt_shift, tab) = parse_chord("ALT + SHIFT + TAB").unwrap();
    let (alt, _) = parse_chord("ALT + TAB").unwrap();
    let wire = encode_install(11, &translation);
    assert!(wire.contains(&format!(
        "rec {alt_shift} {tab} native alter_zorder_bottom+focus_prev - 544142"
    )));
    assert!(wire.contains(&format!(
        "rec {alt} {tab} native focus_next+alter_zorder_top - 544142"
    )));
    assert!(wire.contains("native focus_monitor_next -"));
    assert!(wire.contains("native move_to_monitor:left -"));
    assert!(wire.contains("native move_window_to_monitor:left -"));

    // 2..=4 shared native commands combine; a fifth command fails closed.
    let four = shim_text(&[
        "bind\tALT + TAB\t1\tnative\tfocus_next\tdescription",
        "bind\tALT + TAB\t2\tnative\tfocus_prev\tdescription",
        "bind\tALT + TAB\t3\tnative\tfocus_next\tdescription",
        "bind\tALT + TAB\t4\tnative\tfocus_prev\tdescription",
    ]);
    let report = parse_shim_output(&four).expect("parse four");
    let translation = translate(&report, "t1").expect("translate four");
    assert_eq!(translation.bindings.len(), 1);
    assert_eq!(translation.native_count, 1);
    assert_eq!(translation.duplicate_shadows, 0);
    assert_eq!(
        translation.bindings[0].action,
        WireAction::NativeSequence(vec![
            NativeAction::FocusNext,
            NativeAction::FocusPrev,
            NativeAction::FocusNext,
            NativeAction::FocusPrev,
        ])
    );
    let five = shim_text(&[
        "bind\tALT + TAB\t1\tnative\tfocus_next\tdescription",
        "bind\tALT + TAB\t2\tnative\tfocus_prev\tdescription",
        "bind\tALT + TAB\t3\tnative\tfocus_next\tdescription",
        "bind\tALT + TAB\t4\tnative\tfocus_prev\tdescription",
        "bind\tALT + TAB\t5\tnative\tfocus_next\tdescription",
    ]);
    let report = parse_shim_output(&five).expect("parse five");
    assert_eq!(
        translate(&report, "t1"),
        Err("native_sequence_overflow".to_string())
    );
}

#[test]
fn shim_output_translates_supported_subset_and_counts_explicit_gaps() {
    let text = shim_text(&[
        "bind\tSUPER + LEFT\tFocus left\tnative\tfocus_prev\tdescription",
        "bind\tSUPER + RETURN\tTerminal\texec\tomarchy-launch-terminal\tdescription",
        "bind\tSUPER + RETURN\tTerminal2\texec\tsecond-command\tdescription",
        "bind\tSUPER + W\tClose\tunsupported\tdispatch:window.close\tdescription",
        "bind\tSUPER + XF86AudioMute\tMute\texec\tomarchy-audio-input-mute\tdescription,mystery",
        "bind\tXF86AudioRaise\tVolume\texec\tvolume\tdescription",
        "bind\tSUPER + G\tBad action\tnative\tunknown_action\tdescription",
        "bind\tSUPER + K\tBad cmd\texec\tbad\\ncommand\tdescription",
    ]);
    let report = parse_shim_output(&text).expect("parse shim");
    assert_eq!(report.bind_calls, 8);
    let translation = translate(&report, "t1").expect("translate");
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
        WireAction::Alias("t1-1".to_string())
    );
    assert_eq!(
        translation.aliases,
        vec![("t1-1".to_string(), "second-command".to_string())]
    );
    let wire = encode_install(7, &translation);
    assert_eq!(
        wire,
        "install 7 2\nrec 64 105 native focus_prev - 4c454654 466f637573206c656674\nrec 64 28 alias t1-1 - 52455455524e 5465726d696e616c32\nend 7\n"
    );
    assert_eq!(translate(&report, ""), Err("invalid_alias".to_string()));
    assert_eq!(
        translate(&report, &"a".repeat(60)),
        Err("invalid_alias".to_string())
    );
}

#[test]
fn shim_translates_locked_and_repeating_options_and_rejects_native() {
    let text = shim_text(&[
        "bind\tXF86AudioRaiseVolume\tVolume up\texec\tvolume-up\tdescription,locked=1,repeating=1",
        "bind\tSUPER + M\tMenu\tglobal\tomarchy:menu.root\tdescription,locked=1",
        "bind\tSUPER + G\tPlain\texec\tplain-cmd\tdescription,locked=0,repeating=0",
        "bind\tSUPER + LEFT\tFocus left\tnative\tfocus_prev\tdescription,locked=1",
        "bind\tSUPER + R\tRepeat\texec\trepeat-cmd\tdescription,repeating",
        "bind\tSUPER + U\tUnknown\texec\tunknown-cmd\tdescription,locked=1,mystery",
        "bind\tXF86AudioMute\tMute\texec\tmute-cmd\tdescription,locked",
    ]);
    let report = parse_shim_output(&text).expect("parse option shim");
    let translation = translate(&report, "t1").expect("translate options");
    assert_eq!(translation.raw_binds, 7);
    assert_eq!(translation.bindings.len(), 5);
    assert_eq!(translation.native_count, 0);
    assert_eq!(translation.alias_count, 4);
    assert_eq!(translation.global_count, 1);
    assert_eq!(translation.skipped_total, 2);
    let reasons: std::collections::BTreeMap<_, _> =
        translation.skipped_reasons.iter().cloned().collect();
    assert_eq!(reasons.get("option_unsupported"), Some(&2));
    assert_eq!(reasons.len(), 1);
    assert_eq!(
        translation.bindings[0].options,
        OPTION_LOCKED | OPTION_REPEATING
    );
    assert_eq!(translation.bindings[1].options, OPTION_LOCKED);
    assert_eq!(translation.bindings[2].options, 0);
    assert_eq!(translation.bindings[3].options, OPTION_REPEATING);
    assert_eq!(translation.bindings[4].options, OPTION_LOCKED);
    assert_eq!(
        encode_install(7, &translation),
        "install 7 5\nrec 0 115 alias t1-0 locked,repeating 58463836417564696f5261697365566f6c756d65 566f6c756d65207570\nrec 64 50 global omarchy:menu.root locked 4d 4d656e75\nrec 64 34 alias t1-2 - 47 506c61696e\nrec 64 19 alias t1-3 repeating 52 526570656174\nrec 0 113 alias t1-4 locked 58463836417564696f4d757465 4d757465\nend 7\n"
    );
}

#[test]
fn shim_global_class_translates_valid_targets_and_skips_invalid_or_blocked() {
    let long_target = format!("{}:x", "a".repeat(129));
    let long_line = format!("bind\tSUPER + F\tLong\tglobal\t{long_target}\tdescription");
    let text = shim_text(&[
        "bind\tSUPER + M\tMenu\tglobal\tomarchy:menu.root\tdescription",
        "bind\tSUPER + G\tPanel\tglobal\tomarchy:panelAt.right:1\tdescription",
        "bind\tSUPER + X\tBad target\tglobal\tbadtarget\tdescription",
        "bind\tSUPER + C\tEmpty app\tglobal\t:name\tdescription",
        "bind\tSUPER + D\tBad char\tglobal\tomarchy:bad/name\tdescription",
        "bind\tSUPER + E\tBlocked\tglobal\tomarchy:blocked\tdescription,mouse",
        long_line.as_str(),
    ]);
    let report = parse_shim_output(&text).expect("parse global shim");
    let translation = translate(&report, "t1").expect("translate global");
    assert_eq!(translation.raw_binds, 7);
    assert_eq!(translation.bindings.len(), 2);
    assert_eq!(translation.native_count, 0);
    assert_eq!(translation.alias_count, 0);
    assert_eq!(translation.global_count, 2);
    assert_eq!(translation.skipped_total, 5);
    let reasons: std::collections::BTreeMap<_, _> =
        translation.skipped_reasons.iter().cloned().collect();
    assert_eq!(reasons.get("action_unsupported"), Some(&4));
    assert_eq!(reasons.get("option_unsupported"), Some(&1));
    assert_eq!(translation.skipped_reasons.len(), 2);
    assert_eq!(
        translation.bindings[0].action,
        WireAction::Global("omarchy:menu.root".to_string())
    );
    assert_eq!(
        translation.bindings[1].action,
        WireAction::Global("omarchy:panelAt.right:1".to_string())
    );
    assert_eq!(
        encode_install(9, &translation),
        "install 9 2\nrec 64 50 global omarchy:menu.root - 4d 4d656e75\nrec 64 34 global omarchy:panelAt.right:1 - 47 50616e656c\nend 9\n"
    );
}

#[test]
fn shim_config_values_are_bounded_translated_and_encoded() {
    let text = concat!(
        "shim_version\t1\n",
        "lua_version\tLua 5.5.1  Copyright (C) 1994-2026 Lua.org, PUC-Rio\n",
        "config\t/tmp/hyprland.lua\n",
        "cfgval\tgeneral.layout\tdwindle\n",
        "cfgval\tgeneral.gaps_in\t5\n",
        "cfgval\tgeneral.gaps_out\t10\n",
        "cfgval\tgeneral.border_size\t2\n",
        "cfgval\tgeneral.col.active_border.colors.1\trgba(33ccffee)\n",
        "cfgval\tgeneral.col.inactive_border\trgba(595959aa)\n",
        "status\tok\nrecords\t0\nbind_calls\t0\n"
    );
    let report = parse_shim_output(text).expect("parse shim config");
    assert_eq!(report.config_values.len(), 6);
    assert_eq!(
        report
            .config_values
            .get("general.col.active_border.colors.1")
            .map(String::as_str),
        Some("rgba(33ccffee)")
    );
    let translation = translate(&report, "t1").expect("translate config");
    assert!(translation.bindings.is_empty());
    assert_eq!(
        encode_install(7, &translation),
        "install 7 0\ncfg general.border_size 2\ncfg general.col.active_border.colors.1 rgba(33ccffee)\ncfg general.col.inactive_border rgba(595959aa)\ncfg general.gaps_in 5\ncfg general.gaps_out 10\ncfg general.layout dwindle\nend 7\n"
    );
    let bad = text.replace("dwindle", "dwindle extra");
    assert_eq!(
        parse_shim_output(&bad).err().as_deref(),
        Some("invalid_config")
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
    let modifiers = [
        "SUPER",
        "SUPER + SHIFT",
        "SUPER + ALT",
        "SUPER + CTRL",
        "SUPER + SHIFT + ALT",
        "SUPER + SHIFT + CTRL",
        "SUPER + ALT + CTRL",
        "SHIFT + ALT + CTRL",
        "SUPER + SHIFT + ALT + CTRL",
    ];
    let mut raw_binds = Vec::new();
    'outer: for modifier in &modifiers {
        for key in 1..=127u32 {
            if raw_binds.len() > MAX_BINDINGS {
                break 'outer;
            }
            raw_binds.push(RawBind {
                keys: format!("{} + code:{}", modifier, key + 8),
                description: format!("N{}", raw_binds.len()),
                class: "native".to_string(),
                payload: "focus_next".to_string(),
                options: "description".to_string(),
            });
        }
    }
    assert_eq!(raw_binds.len(), MAX_BINDINGS + 1);
    let report = ShimReport {
        lua_version: "Lua 5.5.1".to_string(),
        config: "/tmp/hyprland.lua".to_string(),
        config_values: std::collections::BTreeMap::new(),
        workspace_layouts: std::collections::BTreeMap::new(),
        raw_binds,
        window_rules: Vec::new(),
        timers: Vec::new(),
        events: Vec::new(),
        envs: std::collections::BTreeMap::new(),
        universal_paste: None,
        bind_calls: MAX_BINDINGS + 1,
        records: MAX_BINDINGS + 1,
        counts: std::collections::BTreeMap::new(),
    };
    assert_eq!(
        translate(&report, "c1-1"),
        Err("too_many_bindings".to_string())
    );
}

#[test]
fn install_response_parser_is_strict() {
    assert_eq!(parse_hello_response("ok hello\n"), Ok(()));
    assert!(parse_hello_response("ok hello extra").is_err());
    let ok = parse_install_response(
        "ok install token=7 gen=3 records=73 native=15 aliases=58 defaults=0\n",
    )
    .expect("parse ok");
    assert_eq!(ok.token, 7);
    assert_eq!(ok.generation, 3);
    assert_eq!(ok.records, 73);
    assert_eq!(ok.native, 15);
    assert_eq!(ok.aliases, 58);
    assert!(!ok.defaults_active);
    assert!(
        parse_install_response("ok install token=7 gen=3 records=73 native=15 aliases=58\n")
            .is_err()
    );
    assert_eq!(
        parse_install_error("err install token=7 reason=duplicate_chord\n"),
        Ok((7, "duplicate_chord".to_string()))
    );
    assert!(parse_install_error("err install token=bad reason=x\n").is_err());
    assert!(parse_install_response("err install token=7 reason=x\n").is_err());
    assert!(
        parse_install_response("ok install gen=1 records=1 native=0 aliases=1 defaults=0\n")
            .is_err()
    );
    assert!(parse_install_response("garbage").is_err());
    assert_eq!(parse_reload_request("reload 1"), Some(1));
    assert_eq!(parse_reload_request("reload 42"), Some(42));
    for bad in [
        "",
        "reload",
        "reload 0",
        "reload -1",
        "reload x",
        "reload 1 extra",
        " reload1",
        "reload 18446744073709551616",
    ] {
        assert_eq!(parse_reload_request(bad), None, "accepted {bad:?}");
    }
    let with_action = parse_install_response(
        "ok install token=7 gen=3 records=73 native=15 aliases=58 defaults=0 action=1\n",
    )
    .expect("parse action ack");
    assert!(with_action.action);
    assert!(parse_install_response(
        "ok install token=7 gen=3 records=73 native=15 aliases=58 defaults=0 action=2\n"
    )
    .is_err());
}

#[test]
fn alias_generation_tokens_never_reuse_and_fail_closed_on_uncertain_ack() {
    let report = parse_shim_output(&shim_text(&[
        "bind\tSUPER + RETURN\tOne\texec\tcmd-one\tdescription",
        "bind\tSUPER + SPACE\tTwo\texec\tcmd-two\tdescription",
    ]))
    .expect("parse shim");
    let mut book = AliasBook::new(0xabc);
    let token1 = book.begin_attempt();
    let prefix1 = book.alias_prefix(token1);
    let tx1 = translate(&report, &prefix1).expect("tx1");
    let (alias1, _) = tx1.aliases[0].clone();
    assert!(alias1.starts_with("cabc-1-"), "alias={alias1}");
    book.mark_sent_with_action(
        token1,
        tx1.bindings.len(),
        tx1.native_count,
        &tx1.aliases,
        None,
    );
    // While the transaction is unacknowledged, external dispatch is disabled
    // with an explicit reason rather than resolving to any command.
    assert_eq!(
        book.lookup(&alias1),
        DispatchLookup::Dropped("uncertain_generation")
    );
    assert_eq!(book.dropped_uncertain, 1);
    assert_eq!(
        book.resolve_ok_with_action(
            token1,
            1,
            tx1.bindings.len(),
            tx1.native_count,
            tx1.aliases.len(),
            false,
        ),
        AckOutcome::Committed { generation: 1 }
    );
    assert!(!book.is_uncertain());
    assert_eq!(
        book.lookup(&alias1),
        DispatchLookup::Ready("cmd-one".to_string())
    );

    // New generation: aliases differ, old alias never maps to the new command.
    let token2 = book.begin_attempt();
    assert!(token2 > token1);
    let tx2 = translate(&report, &book.alias_prefix(token2)).expect("tx2");
    let (alias2, _) = tx2.aliases[0].clone();
    assert_ne!(alias1, alias2);
    book.mark_sent_with_action(
        token2,
        tx2.bindings.len(),
        tx2.native_count,
        &tx2.aliases,
        None,
    );
    // Lost acknowledgement: dispatch stays fail-closed even for a known alias.
    book.timeout(token2);
    assert_eq!(
        book.lookup(&alias1),
        DispatchLookup::Dropped("uncertain_generation")
    );
    assert_eq!(
        book.lookup(&alias2),
        DispatchLookup::Dropped("uncertain_generation")
    );
    // Delayed ack from the old generation and mismatched tokens are ignored.
    assert_eq!(
        book.resolve_ok_with_action(
            token1,
            1,
            tx1.bindings.len(),
            tx1.native_count,
            tx1.aliases.len(),
            false,
        ),
        AckOutcome::Duplicate
    );
    assert_eq!(book.resolve_err(token2 + 10), AckOutcome::Stale);
    assert_eq!(book.stale_acks, 1);
    assert_eq!(book.duplicate_acks, 1);
    assert!(book.is_uncertain());
    // Matching ack resolves the uncertainty and installs the new map only.
    assert_eq!(
        book.resolve_ok_with_action(
            token2,
            2,
            tx2.bindings.len(),
            tx2.native_count,
            tx2.aliases.len(),
            false,
        ),
        AckOutcome::Committed { generation: 2 }
    );
    assert_eq!(
        book.lookup(&alias1),
        DispatchLookup::Dropped("unknown_alias")
    );
    assert_eq!(
        book.lookup(&alias2),
        DispatchLookup::Ready("cmd-one".to_string())
    );
    // Duplicate ack of the committed generation is ignored without state change.
    assert_eq!(
        book.resolve_ok_with_action(
            token2,
            2,
            tx2.bindings.len(),
            tx2.native_count,
            tx2.aliases.len(),
            false,
        ),
        AckOutcome::Duplicate
    );
    assert!(!book.is_uncertain());

    // Ambiguous prior generation: an error for a newer transaction must not
    // clear fail-closed uncertainty (the authority may hold the older table).
    let token3 = book.begin_attempt();
    let tx3 = translate(&report, &book.alias_prefix(token3)).expect("tx3");
    book.mark_sent_with_action(
        token3,
        tx3.bindings.len(),
        tx3.native_count,
        &tx3.aliases,
        None,
    );
    book.timeout(token3);
    let token4 = book.begin_attempt();
    let tx4 = translate(&report, &book.alias_prefix(token4)).expect("tx4");
    book.mark_sent_with_action(
        token4,
        tx4.bindings.len(),
        tx4.native_count,
        &tx4.aliases,
        None,
    );
    assert_eq!(book.resolve_err(token4), AckOutcome::RejectedUncertain);
    assert!(book.is_uncertain());
    assert_eq!(
        book.lookup(&alias2),
        DispatchLookup::Dropped("uncertain_generation")
    );
    // A later matching success recovers consistently.
    let token5 = book.begin_attempt();
    let tx5 = translate(&report, &book.alias_prefix(token5)).expect("tx5");
    book.mark_sent_with_action(
        token5,
        tx5.bindings.len(),
        tx5.native_count,
        &tx5.aliases,
        None,
    );
    assert_eq!(
        book.resolve_ok_with_action(
            token5,
            5,
            tx5.bindings.len(),
            tx5.native_count,
            tx5.aliases.len(),
            false,
        ),
        AckOutcome::Committed { generation: 5 }
    );
    assert!(!book.is_uncertain());
    // Different process nonce never collides with an earlier generation.
    let other = AliasBook::new(0xdef);
    let other_prefix = other.alias_prefix(token1);
    assert_ne!(book.alias_prefix(token1), other_prefix);
    // Inconsistent ack counts do not swap the map.
    let token6 = book.begin_attempt();
    let tx6 = translate(&report, &book.alias_prefix(token6)).expect("tx6");
    book.mark_sent_with_action(
        token6,
        tx6.bindings.len(),
        tx6.native_count,
        &tx6.aliases,
        None,
    );
    assert_eq!(
        book.resolve_ok_with_action(
            token6,
            6,
            tx6.bindings.len() + 1,
            tx6.native_count,
            tx6.aliases.len(),
            false,
        ),
        AckOutcome::Inconsistent
    );
    assert!(book.is_uncertain());
}

#[cfg(feature = "lab-hooks")]
const CHORD_MASKS: [u32; 15] = [1, 4, 5, 8, 9, 12, 13, 64, 65, 68, 69, 72, 73, 76, 77];

#[cfg(feature = "lab-hooks")]
fn unique_chord(index: usize) -> (u32, u32) {
    (CHORD_MASKS[index / 127], (index % 127) as u32 + 1)
}

#[cfg(feature = "lab-hooks")]
fn bulk_binding_lines(count: usize, alias_index: Option<usize>) -> Vec<String> {
    let mut lines = Vec::with_capacity(count);
    for index in 0..count {
        let (mask, keycode) = unique_chord(index);
        if Some(index) == alias_index {
            lines.push(format!("rec {mask} {keycode} alias bulk-{count}"));
        } else {
            lines.push(format!("rec {mask} {keycode} native focus_next"));
        }
    }
    lines
}

#[cfg(feature = "lab-hooks")]
fn send_fragmented(client: &mut AdapterClient, text: &str) {
    let bytes = text.as_bytes();
    let pattern = [7usize, 29, 131, 3, 257];
    let mut offset = 0usize;
    let mut step = 0usize;
    while offset < bytes.len() {
        let size = pattern[step % pattern.len()].min(bytes.len() - offset);
        client
            .stream
            .write_all(&bytes[offset..offset + size])
            .expect("fragmented write");
        offset += size;
        step += 1;
        if step.is_multiple_of(3) {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_bare_media_and_print_bindings_dispatch_and_typing_stays_guarded() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    for (token, record) in [
        (1u64, "rec 0 28 native focus_next"),
        (2, "rec 0 30 native focus_next"),
        (3, "rec 0 63 native focus_next"),
        (4, "rec 0 105 native focus_next"),
    ] {
        assert_eq!(
            install_records(&mut client, token, &[record]),
            format!("err install token={token} reason=invalid_modifiers\n")
        );
    }
    assert_eq!(sess.status()["bindings_installed"], "0");
    let ok = install_records(
        &mut client,
        5,
        &[
            "rec 0 99 alias bare-print",
            "rec 0 116 native workspace:1",
            "rec 0 225 global omarchy:brightness.raise",
        ],
    );
    assert_eq!(
        ok,
        "ok install token=5 gen=1 records=3 native=1 aliases=1 defaults=0\n"
    );
    let status = sess.status();
    assert_eq!(status["bindings_records"], "3");
    assert_eq!(status["bindings_native"], "1");
    assert_eq!(status["bindings_aliases"], "1");
    assert_eq!(status["bindings_globals"], "1");
    let (press, release) = shortcut(&sess, 0, 99);
    assert!(press.contains("consumed") && release.contains("consumed"));
    assert_eq!(client.recv(), "dispatch bare-print\n");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "1");
    let (press, release) = shortcut(&sess, 0, 116);
    assert!(press.contains("consumed") && release.contains("consumed"));
    let status = sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "bare native workspace switch",
    );
    assert_eq!(status["adapter_dispatch_queued"], "1");
    let (press, release) = shortcut(&sess, 0, 225);
    assert!(press.contains("consumed") && release.contains("consumed"));
    let status = sess.wait_status(
        |s| s.get("adapter_dispatch_queued") == Some(&"1".to_string()),
        T,
        "bare global dispatch not forwarded to adapter",
    );
    assert_eq!(status["bindings_generation"], "1");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_locked_option_validates_and_dispatches_while_locked() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    for (token, record) in [
        (1u64, "rec 64 30 native focus_next locked"),
        (2, "rec 0 99 alias x bogus"),
        (3, "rec 0 99 alias x locked extra"),
        (4, "rec 64 30 native focus_next repeating"),
    ] {
        let expected = if token == 3 {
            format!("err install token={token} reason=invalid_record\n")
        } else {
            format!("err install token={token} reason=invalid_options\n")
        };
        assert_eq!(install_records(&mut client, token, &[record]), expected);
    }
    assert_eq!(sess.status()["bindings_installed"], "0");
    let ok = install_records(
        &mut client,
        5,
        &[
            "rec 0 115 alias c-locked locked",
            "rec 0 99 alias c-plain",
            "rec 0 225 global omarchy:brightness.raise locked",
        ],
    );
    assert_eq!(
        ok,
        "ok install token=5 gen=1 records=3 native=0 aliases=2 defaults=0\n"
    );
    let (press, release) = shortcut(&sess, 0, 99);
    assert!(press.contains("consumed") && release.contains("consumed"));
    assert_eq!(client.recv(), "dispatch c-plain\n");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "1");

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture connect");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    let locked = sess.wait_status(
        |s| {
            s.get("locked") == Some(&"1".to_string())
                && s.get("lock_phase") == Some(&"locked".to_string())
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        "session locked",
    );
    let lock_keys = locked["lock_surface_keys"].clone();
    let locked_press = sess.ctl("synthetic-key 115 pressed");
    let locked_release = sess.ctl("synthetic-key 115 released");
    assert!(
        locked_press.contains("consumed") && locked_release.contains("consumed"),
        "locked option binding must consume while locked: {locked_press:?} {locked_release:?}"
    );
    assert_eq!(client.recv(), "dispatch c-locked\n");
    lock.pump(Duration::from_millis(40)).expect("pump locked");
    assert!(
        lock.key_events().is_empty(),
        "locked binding leaked to lock client: {:?}",
        lock.key_events()
    );
    // Unflagged and locked-flagged global records: unflagged key 99 routes to
    // the lock client; global record 225 is consumed without an alias dispatch.
    let plain_press = sess.ctl("synthetic-key 99 pressed");
    let plain_release = sess.ctl("synthetic-key 99 released");
    assert!(
        !plain_press.contains("consumed") && !plain_release.contains("consumed"),
        "unflagged binding must not consume while locked: {plain_press:?} {plain_release:?}"
    );
    lock.wait_key_count(2, T)
        .expect("unflagged key routed to lock client");
    assert_eq!(
        lock.key_events()
            .iter()
            .map(|event| (event.key, event.state))
            .collect::<Vec<_>>(),
        vec![(99, 1), (99, 0)]
    );
    let global_press = sess.ctl("synthetic-key 225 pressed");
    let global_release = sess.ctl("synthetic-key 225 released");
    assert!(
        global_press.contains("consumed") && global_release.contains("consumed"),
        "locked global record must consume while locked: {global_press:?} {global_release:?}"
    );
    let status = sess.status();
    assert_eq!(status["adapter_dispatch_queued"], "2");
    assert_eq!(status["locked"], "1");
    assert_eq!(status["keyboard_focus"], lock_keys);
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "3");
    assert_eq!(status["wm_windows"], "0");
    assert_eq!(status["workspace"], "1");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("locked") == Some(&"0".to_string())
                && s.get("lock_phase") == Some(&"unlocked".to_string())
        },
        T,
        "unlocked",
    );
    let (press, release) = shortcut(&sess, 0, 115);
    assert!(press.contains("consumed") && release.contains("consumed"));
    assert_eq!(client.recv(), "dispatch c-locked\n");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "3");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_repeating_bindings_stop_on_release_lock_and_generation() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let ok = install_records(
        &mut client,
        1,
        &[
            "rec 0 115 alias c-rep locked,repeating",
            "rec 0 113 alias c-plain locked",
        ],
    );
    assert_eq!(
        ok,
        "ok install token=1 gen=1 records=2 native=0 aliases=2 defaults=0\n"
    );
    // A focused real fixture client proves application key events are not
    // duplicated by the repeating-shortcut scheduler, and the bound repeating
    // key is consumed without reaching the app.
    let mut app = WmFixtureClient::connect(&sess.socket_path, true).expect("focused app fixture");
    app.commit_solid([0x20, 0x30, 0x40, 0xff], 320, 240, T)
        .expect("map focused app");
    app.wait_keyboard_enter_count(1, T)
        .expect("app keyboard enter");
    let queued = |sess: &SessionProc| -> u64 {
        sess.status()
            .get("adapter_dispatch_queued")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let wait_repeat = |sess: &SessionProc, target: u64, what: &str| {
        sess.wait_status(
            |s| {
                s.get("adapter_dispatch_queued")
                    .and_then(|value| value.parse::<u64>().ok())
                    .is_some_and(|value| value >= target)
            },
            Duration::from_secs(3),
            what,
        );
    };
    // An unbound held application key is delivered once by the authority; the
    // client owns repeat from repeat_info(40, 250) and the authority neither
    // repeats it nor duplicates it.
    assert!(sess.ctl("synthetic-key 30 pressed").contains("applied"));
    app.wait_key_count(1, T).expect("app key press");
    thread::sleep(Duration::from_millis(330));
    app.pump(Duration::from_millis(40)).expect("pump app key");
    assert_eq!(app.key_count(), 1, "authority duplicated held app key");
    assert!(sess.ctl("synthetic-key 30 released").contains("applied"));
    app.wait_key_count(2, T).expect("app key release");

    // Unlocked repeating starts after the stock 250 ms delay (40 Hz rate),
    // repeats, is consumed without any key event to the app, and stops on
    // release.
    let base = queued(&sess);
    let started = Instant::now();
    assert!(sess.ctl("synthetic-key 115 pressed").contains("consumed"));
    thread::sleep(Duration::from_millis(120));
    assert_eq!(queued(&sess), base + 1, "repeat fired before 250 ms delay");
    wait_repeat(&sess, base + 2, "unlocked repeat dispatches");
    let first_elapsed = started.elapsed();
    assert!(
        first_elapsed >= Duration::from_millis(220) && first_elapsed < Duration::from_millis(500),
        "repeat delay not stock 250 ms: {first_elapsed:?}"
    );
    let rate_start = Instant::now();
    let rate_base = queued(&sess);
    wait_repeat(&sess, rate_base + 8, "unlocked repeat rate");
    let rate_elapsed = rate_start.elapsed();
    assert!(
        rate_elapsed >= Duration::from_millis(100) && rate_elapsed <= Duration::from_millis(300),
        "repeat rate not stock 40 Hz (8 intervals ~200 ms): {rate_elapsed:?}"
    );
    app.pump(Duration::from_millis(20)).expect("pump bound key");
    assert_eq!(app.key_count(), 2, "repeating binding leaked key events");
    assert!(sess.ctl("synthetic-key 115 released").contains("consumed"));
    let stopped = queued(&sess);
    assert!(stopped >= base + 2 && stopped <= base + 60);
    thread::sleep(Duration::from_millis(160));
    assert_eq!(queued(&sess), stopped, "repeat did not stop on release");

    // Locked repeating starts while locked; unlocking while held stops repeat
    // and the later release stays consumed (no stray trigger or key leak).
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture connect");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "session locked",
    );
    let locked_base = queued(&sess);
    assert!(sess.ctl("synthetic-key 115 pressed").contains("consumed"));
    wait_repeat(&sess, locked_base + 2, "locked repeat dispatches");
    lock.unlock_and_destroy().expect("unlock while held");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked while held",
    );
    thread::sleep(Duration::from_millis(80));
    let after_unlock = queued(&sess);
    thread::sleep(Duration::from_millis(160));
    assert_eq!(
        queued(&sess),
        after_unlock,
        "repeat continued across unlock"
    );
    let held_release = sess.ctl("synthetic-key 115 released");
    assert!(
        held_release.contains("consumed"),
        "locked-key release after unlock leaked: {held_release:?}"
    );

    // Plain locked-flagged alias still dispatches once when unlocked.
    let plain_base = queued(&sess);
    let (press, release) = shortcut(&sess, 0, 113);
    assert!(press.contains("consumed") && release.contains("consumed"));
    assert_eq!(queued(&sess), plain_base + 1);

    // Binding generation replacement clears repeat and consumed state; the new
    // table re-resolves the chord on its own dispatch.
    let gen_base = queued(&sess);
    assert!(sess.ctl("synthetic-key 115 pressed").contains("consumed"));
    wait_repeat(&sess, gen_base + 2, "repeat before generation change");
    let mut client2 = AdapterClient::connect(&sess);
    client2.send(HELLO_LINE);
    assert_eq!(client2.recv(), "ok hello\n");
    let ok2 = install_records(&mut client2, 2, &["rec 0 115 alias c-new locked,repeating"]);
    assert_eq!(
        ok2,
        "ok install token=2 gen=2 records=1 native=0 aliases=1 defaults=0\n"
    );
    thread::sleep(Duration::from_millis(80));
    let after_gen = queued(&sess);
    thread::sleep(Duration::from_millis(160));
    assert_eq!(
        queued(&sess),
        after_gen,
        "repeat continued across binding generation change"
    );
    let generation_release = sess.ctl("synthetic-key 115 released");
    assert!(generation_release.starts_with("ok"));
    let new_base = queued(&sess);
    assert!(sess.ctl("synthetic-key 115 pressed").contains("consumed"));
    wait_repeat(&sess, new_base + 2, "new table repeat dispatches");
    assert!(sess.ctl("synthetic-key 115 released").contains("consumed"));
    let final_stop = queued(&sess);
    thread::sleep(Duration::from_millis(160));
    assert_eq!(queued(&sess), final_stop);
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_fragmented_installs_complete_at_127_128_129_251_and_1024_bindings() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let alias_index =
        (CHORD_MASKS.iter().position(|m| *m == MOD_SUPER).unwrap() * 127) + (28usize - 1);
    let counts = [127usize, 128, 129, 251, 1024];
    for (step, count) in counts.into_iter().enumerate() {
        let token = 100 + step as u64;
        let generation = step as u64 + 1;
        let alias_at = (count == 1024).then_some(alias_index);
        let lines = bulk_binding_lines(count, alias_at);
        let mut text = format!("install {token} {count}\n");
        for line in &lines {
            text.push_str(line);
            text.push('\n');
        }
        text.push_str(&format!("end {token}\n"));
        assert!(
            lines.iter().all(|line| line.len() < 512),
            "record line exceeds line cap"
        );
        let started = Instant::now();
        send_fragmented(&mut client, &text);
        let response = client.recv();
        let elapsed_us = started.elapsed().as_micros() as u64;
        let native = count - usize::from(alias_at.is_some());
        let aliases = usize::from(alias_at.is_some());
        assert_eq!(
            response,
            format!(
                "ok install token={token} gen={generation} records={count} native={native} aliases={aliases} defaults=0\n"
            ),
            "count={count} responses"
        );
        let status = sess.wait_status(
            |s| {
                s.get("bindings_records") == Some(&count.to_string())
                    && s.get("bindings_generation") == Some(&generation.to_string())
            },
            T,
            "fragmented install applied",
        );
        assert_eq!(status["adapter_installs_ok"], (step + 1).to_string());
        println!(
            "compat_lua_adapter: fragmented_install count={count} bytes={} elapsed_us={elapsed_us}",
            text.len()
        );
    }
    // 1024-binding table: exact lookup of the alias chord and a native chord.
    let queued = sess.status()["adapter_dispatch_queued"].clone();
    let (press, release) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed") && release.contains("consumed"));
    assert_eq!(client.recv(), "dispatch bulk-1024\n");
    let queued_after_alias = sess.wait_status(
        |s| s.get("adapter_dispatch_queued") != Some(&queued),
        T,
        "1024-binding alias dispatch queued",
    )["adapter_dispatch_queued"]
        .clone();
    let (press, release) = shortcut(&sess, MOD_SUPER, 30);
    assert!(press.contains("consumed") && release.contains("consumed"));
    let after = sess.status();
    assert_eq!(after["adapter_dispatch_queued"], queued_after_alias);
    let mut lookup_us = Vec::new();
    for _ in 0..30 {
        synth_modifiers(&sess, MOD_SUPER);
        let started = Instant::now();
        let press = sess.ctl("synthetic-key 31 pressed");
        let elapsed = started.elapsed().as_micros() as u64;
        let release = sess.ctl("synthetic-key 31 released");
        synth_modifiers(&sess, 0);
        assert!(press.contains("consumed") && release.contains("consumed"));
        lookup_us.push(elapsed);
    }
    lookup_us.sort_unstable();
    let median = lookup_us[lookup_us.len() / 2];
    let max = *lookup_us.last().unwrap();
    println!(
        "compat_lua_adapter: input_dispatch_1024_bindings samples={} median_us={} max_us={}",
        lookup_us.len(),
        median,
        max
    );
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_rejects_malformed_install_transactions_and_keeps_last_known_good() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let good = install_records(
        &mut client,
        1,
        &["rec 64 28 alias c-good-1", "rec 64 3 native workspace:1"],
    );
    assert!(good.starts_with("ok install token=1 gen=1 records=2"));
    let assert_good = |sess: &SessionProc| {
        let status = sess.status();
        assert_eq!(status["bindings_generation"], "1");
        assert_eq!(status["bindings_records"], "2");
        assert_eq!(status["bindings_aliases"], "1");
        assert_eq!(status["bindings_native"], "1");
        assert_eq!(status["bindings_mode"], "configured");
        assert_eq!(status["bindings_defaults_active"], "0");
    };
    let expect = |client: &mut AdapterClient, text: &str, response: &str| {
        client.send(text);
        assert_eq!(client.recv(), response, "request={text:?}");
    };
    expect(
        &mut client,
        "install 20 1\nrec 64 30 native focus_next\ninstall 21 0\nend 21\n",
        "err install token=21 reason=nested_install\n",
    );
    assert_good(&sess);
    expect(
        &mut client,
        "end 20\n",
        "err install token=20 reason=no_install\n",
    );
    expect(
        &mut client,
        "install 22 1\nrec 64 31 native focus_next\nbogus\nend 22\n",
        "err install token=22 reason=unexpected_line\n",
    );
    assert_good(&sess);
    expect(
        &mut client,
        "install 23 0\nend 24\n",
        "err install token=23 reason=install_token_mismatch\n",
    );
    expect(
        &mut client,
        "install 25 0\nend nope\n",
        "err install token=25 reason=invalid_install_end\n",
    );
    expect(
        &mut client,
        "install 26 2\nrec 64 32 native focus_next\nend 26\n",
        "err install token=26 reason=record_count_mismatch\n",
    );
    expect(
        &mut client,
        "install 27 1\nrec 64 33 native focus_next\nrec 64 34 native focus_next\nend 27\n",
        "err install token=27 reason=record_count_mismatch\n",
    );
    expect(
        &mut client,
        "install 28 1\nrec 64 35 native\nend 28\n",
        "err install token=28 reason=invalid_record\n",
    );
    expect(
        &mut client,
        "install 29 1\nrec 64 36 bogus focus_next\nend 29\n",
        "err install token=29 reason=invalid_action\n",
    );
    expect(
        &mut client,
        "install 30 1\nrec 2 37 native focus_next\nend 30\n",
        "err install token=30 reason=invalid_modifiers\n",
    );
    expect(
        &mut client,
        "install 31 1\nrec 64 1024 native focus_next\nend 31\n",
        "err install token=31 reason=invalid_keycode\n",
    );
    expect(
        &mut client,
        "install 32 1\nrec 64 38 alias bad/alias\nend 32\n",
        "err install token=32 reason=invalid_alias\n",
    );
    expect(
        &mut client,
        "install 33 1\nrec 64 39 native workspace:10\nend 33\n",
        "err install token=33 reason=invalid_workspace\n",
    );
    expect(
        &mut client,
        "install 34 1025\nend 34\n",
        "err install token=34 reason=too_many_bindings\n",
    );
    expect(
        &mut client,
        "install 35 2\nrec 64 40 native focus_next\nrec 64 40 native focus_prev\nend 35\n",
        "err install token=35 reason=duplicate_chord\n",
    );
    expect(
        &mut client,
        "install 36 abc\nend 36\n",
        "err install token=36 reason=invalid_install_header\n",
    );
    expect(
        &mut client,
        "install abc 0\nend 0\n",
        "err install token=0 reason=invalid_install_header\n",
    );
    expect(
        &mut client,
        "install 37 1\nend 37\n",
        "err install token=37 reason=record_count_mismatch\n",
    );
    expect(
        &mut client,
        "end 37\n",
        "err install token=37 reason=no_install\n",
    );
    expect(
        &mut client,
        "install 38 2\nrec 64 40 native focus_next\nrec 64 40 native focus_prev\nend 38\n",
        "err install token=38 reason=duplicate_chord\n",
    );
    expect(
        &mut client,
        "rec 64 41 native focus_next\n",
        "err install token=0 reason=no_install\n",
    );
    expect(
        &mut client,
        "env PIKES_WIRE 61\n",
        "err install token=0 reason=no_install\n",
    );
    expect(
        &mut client,
        "install 60 0\nenv bad-name 61\nend 60\n",
        "err install token=60 reason=invalid_env\n",
    );
    expect(
        &mut client,
        "install 61 0\nenv GOOD zz\nend 61\n",
        "err install token=61 reason=invalid_env\n",
    );
    expect(
        &mut client,
        "install 62 0\nenv GOOD 6261640a\nend 62\n",
        "err install token=62 reason=invalid_env\n",
    );
    let many_envs = format!(
        "install 63 0\n{}end 63\n",
        (0..193)
            .map(|index| format!("env V{index} 61\n"))
            .collect::<String>()
    );
    expect(
        &mut client,
        &many_envs,
        "err install token=63 reason=invalid_env\n",
    );
    expect(
        &mut client,
        "end 42\n",
        "err install token=42 reason=no_install\n",
    );
    expect(&mut client, "bogus\n", "err unknown_command\n");
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "2");
    assert_eq!(status["bindings_aliases"], "1");
    assert_eq!(status["bindings_native"], "1");
    // Last-known-good still dispatches after all rejected transactions.
    let (press, release) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed") && release.contains("consumed"));
    assert_eq!(client.recv(), "dispatch c-good-1\n");
    // Truncated transaction followed by connection close keeps last-good.
    client.send("install 50 1\nrec 64 43 native focus_next\n");
    client.stream.shutdown(Shutdown::Both).expect("shutdown");
    let status = sess.wait_status(
        |s| s.get("adapter_connected") == Some(&"0".to_string()),
        T,
        "truncated connection closed",
    );
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "2");
    // Oversized line drops the connection without installing anything.
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let _ = client.stream.write_all(&vec![b'x'; 1200]);
    let _ = client.stream.write_all(b"\n");
    let status = sess.wait_status(
        |s| s.get("adapter_connected") == Some(&"0".to_string()),
        T,
        "oversized line closed connection",
    );
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "2");
    assert_eq!(status["bindings_aliases"], "1");
    assert_eq!(status["adapter_env_entries"], "0");
    assert_eq!(status["session_env_entries"], "0");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_install_env_commits_with_accepted_install_and_reaches_child() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    client.send(&format!(
        "install 1 1\nrec 64 28 alias env-alias\nenv PIKES_WIRE {}\nend 1\n",
        hex_arg("wire-secret-value")
    ));
    let response = client.recv();
    assert!(
        response.starts_with("ok install token=1"),
        "valid env install rejected: {response}"
    );
    let status = sess.wait_status(
        |s| {
            s.get("adapter_env_entries") == Some(&"1".to_string())
                && s.get("session_env_entries") == Some(&"1".to_string())
        },
        T,
        "accepted env committed to session",
    );
    assert_eq!(status["adapter_env_entries"], "1");
    let proof = sess
        .runtime_dir
        .join(format!("d225-wire-{}.txt", std::process::id()));
    let _ = fs::remove_file(&proof);
    let command = format!("printf '%s' \"$PIKES_WIRE\" > {}", shell_quote_path(&proof));
    let launched = sess.ctl(&format!("session-exec {}", hex_arg(&command)));
    assert!(
        launched.starts_with("ok exec pid="),
        "env launch failed: {launched}"
    );
    wait_file_contains(&proof, "wire-secret-value", "wire env reaches child");
    client.send(&format!(
        "install 2 1\nrec 64 29 alias env-alias-2\nenv PIKES_WIRE {}\nend 2\n",
        hex_arg("bad\nvalue")
    ));
    assert_eq!(
        client.recv(),
        "err install token=2 reason=invalid_env\n",
        "invalid env install must be rejected"
    );
    let status = sess.status();
    assert_eq!(status["adapter_env_entries"], "1");
    assert_eq!(status["session_env_entries"], "1");
    let _ = fs::remove_file(&proof);
    sess.quit();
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
    let count = lines.iter().filter(|line| line.starts_with("rec ")).count();
    let mut text = format!("install {token} {count}\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str(&format!("end {token}\n"));
    client.send(&text);
    client.recv()
}

#[cfg(feature = "lab-hooks")]
fn reload_candidate(
    client: &mut AdapterClient,
    token: u64,
    reload_token: u64,
    lines: &[&str],
) -> String {
    let count = lines.iter().filter(|line| line.starts_with("rec ")).count();
    let mut text = format!("install {token} {count} reload {reload_token}\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str(&format!("end {token}\n"));
    client.send(&text);
    client.recv()
}

#[cfg(feature = "lab-hooks")]
fn reload_activate(client: &mut AdapterClient, token: u64) -> String {
    client.send(&format!("activate {token}\n"));
    client.recv()
}

#[cfg(feature = "lab-hooks")]
fn reload_active(client: &mut AdapterClient, token: u64, reload_token: u64) {
    client.send(&format!("active {token} {reload_token}\n"));
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_adapter_socket_validates_records_dispatches_and_keeps_last_good() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let initial = sess.status();
    assert_eq!(initial["adapter_connected"], "0");
    assert_eq!(initial["bindings_installed"], "0");
    assert_eq!(initial["bindings_mode"], "default");
    assert_eq!(initial["bindings_defaults_active"], "1");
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
        ok.starts_with("ok install token=1 gen=1 records=2 native=1 aliases=1"),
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
    assert_eq!(status["bindings_mode"], "configured");
    assert_eq!(status["bindings_defaults_active"], "0");

    // Invalid installations fail closed and retain the previous table.
    let dup = install_records(
        &mut client,
        2,
        &["rec 64 30 native focus_next", "rec 64 30 native focus_prev"],
    );
    assert_eq!(dup, "err install token=2 reason=duplicate_chord\n");
    let bad_key = install_records(&mut client, 3, &["rec 64 9999 native focus_next"]);
    assert_eq!(bad_key, "err install token=3 reason=invalid_keycode\n");
    let bad_alias = install_records(&mut client, 4, &["rec 64 28 alias bad/alias"]);
    assert_eq!(bad_alias, "err install token=4 reason=invalid_alias\n");
    let bad_workspace = install_records(&mut client, 5, &["rec 64 3 native workspace:10"]);
    assert_eq!(
        bad_workspace,
        "err install token=5 reason=invalid_workspace\n"
    );
    let bad_token = {
        client.send("install 6 0\nend 7\n");
        client.recv()
    };
    assert_eq!(
        bad_token,
        "err install token=6 reason=install_token_mismatch\n"
    );
    let count_mismatch = {
        client.send("install 7 1\nend 7\n");
        client.recv()
    };
    assert_eq!(
        count_mismatch,
        "err install token=7 reason=record_count_mismatch\n"
    );
    let over_bound = {
        client.send("install 8 1025\nend 8\n");
        client.recv()
    };
    assert_eq!(over_bound, "err install token=8 reason=too_many_bindings\n");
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

    // With a configured table installed the default Alt table is disabled:
    // an unbound default-style chord is not consumed and does not switch.
    let (press, release) = shortcut(&sess, MOD_ALT, 2);
    assert!(
        !press.contains("consumed"),
        "default chord must not consume: {press}"
    );
    assert!(!release.contains("consumed"));
    let status = sess.status();
    assert_eq!(status["workspace"], "2");
    assert_eq!(status["bindings_mode"], "configured");
    assert_eq!(status["bindings_defaults_active"], "0");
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
    let ok = install_records(&mut client, 9, &["rec 64 28 alias c9-1"]);
    assert!(ok.starts_with("ok install token=9 gen=2 records=1 native=0 aliases=1"));
    let status = sess.status();
    assert_eq!(status["adapter_connected"], "1");
    assert_eq!(status["bindings_generation"], "2");
    assert_eq!(status["bindings_records"], "1");
    assert_eq!(status["bindings_defaults_active"], "0");
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed"));
    assert_eq!(client.recv(), "dispatch c9-1\n");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "2");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_adapter_socket_installs_global_records_and_validates_targets() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let bad = install_records(&mut client, 1, &["rec 64 50 global badtarget"]);
    assert_eq!(bad, "err install token=1 reason=invalid_global\n");
    let bad_char = install_records(&mut client, 2, &["rec 64 50 global omarchy:bad/name"]);
    assert_eq!(bad_char, "err install token=2 reason=invalid_global\n");
    assert_eq!(sess.status()["bindings_installed"], "0");
    let ok = install_records(
        &mut client,
        3,
        &[
            "rec 64 28 alias c1",
            "rec 64 34 native focus_next",
            "rec 64 50 global omarchy:menu.root",
            "rec 64 51 global omarchy:panelAt.right:1",
        ],
    );
    assert_eq!(
        ok,
        "ok install token=3 gen=1 records=4 native=1 aliases=1 defaults=0\n"
    );
    let status = sess.status();
    assert_eq!(status["bindings_records"], "4");
    assert_eq!(status["bindings_native"], "1");
    assert_eq!(status["bindings_aliases"], "1");
    assert_eq!(status["bindings_globals"], "2");
    // Global binding is consumed by the authority and never queued as an
    // adapter alias dispatch; release pairing still consumes the key.
    let (press, release) = shortcut(&sess, MOD_SUPER, 50);
    assert!(press.contains("consumed") && release.contains("consumed"));
    assert_eq!(sess.status()["adapter_dispatch_queued"], "0");
    // Alias behavior is unchanged alongside globals.
    let (press, release) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed") && release.contains("consumed"));
    assert_eq!(client.recv(), "dispatch c1\n");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "1");
    // Invalid global record keeps the last-known-good table.
    let bad_after = install_records(&mut client, 4, &["rec 64 52 global missing_colon"]);
    assert_eq!(bad_after, "err install token=4 reason=invalid_global\n");
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "4");
    assert_eq!(status["bindings_globals"], "2");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_dispatches_shared_native_command_vocabulary_tokens() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid([0x10, 0x20, 0x30, 0xFF], 320, 240, T)
        .expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid([0x40, 0x50, 0x60, 0xFF], 320, 240, T)
        .expect("b commit");
    let status = sess.wait_status(
        |s| s.get("wm_windows") == Some(&"2".to_string()),
        T,
        "two windows mapped",
    );
    let layout = parse_wm_layout(&status).expect("wm layout");
    let a_key = layout[0].key();
    let b_key = layout[1].key();
    assert_eq!(status["wm_focus"], b_key);

    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let ok = install_records(
        &mut client,
        1,
        &[
            "rec 64 105 native focus_left",
            "rec 64 33 native float",
            "rec 64 28 native fullscreen",
            "rec 64 16 native close",
            "rec 64 3 native workspace:9",
            "rec 64 36 native toggle_split",
            "rec 64 15 native workspace_rel:1",
            "rec 65 15 native workspace_rel:-1",
            "rec 68 15 native previous_workspace",
        ],
    );
    assert!(
        ok.starts_with("ok install token=1 gen=1 records=9 native=9 aliases=0"),
        "install shared vocabulary: {ok}"
    );

    // Native directional focus resolves implicit focus at dispatch time.
    let (press, release) = shortcut(&sess, MOD_SUPER, 105);
    assert!(press.contains("consumed") && release.contains("consumed"));
    let status = sess.wait_status(
        |s| s.get("wm_focus") == Some(&a_key),
        T,
        "configured focus_left",
    );
    let layout = parse_wm_layout(&status).unwrap();
    assert_eq!(layout.len(), 2);

    // Toggle float, fullscreen, back to floating, back to tiled.
    let (press, _) = shortcut(&sess, MOD_SUPER, 33);
    assert!(press.contains("consumed"));
    let status = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter()
                    .any(|e| e.key() == a_key && e.x == 53 && e.y == 40 && e.tile_w == 213)
                    && l.iter().any(|e| e.key() == b_key && e.tile_w == 320)
            })
        },
        T,
        "configured float",
    );
    let _ = status;
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.key() == a_key && e.x == 0 && e.y == 0 && e.tile_w == 320 && e.tile_h == 240
                })
            })
        },
        T,
        "configured fullscreen",
    );
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter()
                    .any(|e| e.key() == a_key && e.x == 53 && e.tile_w == 213)
            })
        },
        T,
        "configured fullscreen toggle back to floating",
    );
    let (press, _) = shortcut(&sess, MOD_SUPER, 33);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2
                    && l.iter().any(|e| e.key() == a_key && e.tile_w == 160)
                    && l.iter().any(|e| e.key() == b_key && e.tile_w == 160)
            })
        },
        T,
        "configured float toggle back to tiled",
    );

    // Configured toggle_split flips the focused window's immediate parent
    // split and back without changing focus or workspace order.
    let (press, release) = shortcut(&sess, MOD_SUPER, 36);
    assert!(press.contains("consumed") && release.contains("consumed"));
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2
                    && l.iter().any(|e| {
                        e.key() == b_key
                            && e.x == 0
                            && e.y == 0
                            && e.tile_w == 320
                            && e.tile_h == 120
                    })
                    && l.iter().any(|e| {
                        e.key() == a_key
                            && e.x == 0
                            && e.y == 120
                            && e.tile_w == 320
                            && e.tile_h == 120
                    })
            })
        },
        T,
        "configured toggle_split",
    );
    let (press, _) = shortcut(&sess, MOD_SUPER, 36);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2
                    && l.iter()
                        .any(|e| e.key() == a_key && e.tile_w == 160 && e.tile_h == 240)
                    && l.iter()
                        .any(|e| e.key() == b_key && e.tile_w == 160 && e.tile_h == 240)
            })
        },
        T,
        "configured toggle_split back",
    );

    // Lua native workspace slot 9 targets workspace 10; the configured table
    // replaces defaults, so unbound Alt+1 is delivered instead of switching.
    let (press, _) = shortcut(&sess, MOD_SUPER, 3);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"10".to_string()),
        T,
        "configured workspace 10",
    );
    let (press, release) = shortcut(&sess, MOD_ALT, 2);
    assert!(!press.contains("consumed") && !release.contains("consumed"));
    assert_eq!(sess.status()["workspace"], "10");
    assert_eq!(sess.status()["bindings_mode"], "configured");
    assert_eq!(sess.status()["bindings_defaults_active"], "0");
    assert!(sess.ctl("omarchy-workspace 1").starts_with("ok"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "workspace 1 for close",
    );

    // Configured relative workspace navigation wraps/returns and records the
    // previous workspace for previous_per_monitor.
    let (press, _) = shortcut(&sess, MOD_SUPER, 15);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "configured workspace_rel:+1",
    );
    let (press, _) = shortcut(&sess, MOD_SUPER | 1, 15);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "configured workspace_rel:-1",
    );
    let (press, _) = shortcut(&sess, MOD_SUPER | 4, 15);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "configured previous_workspace",
    );
    assert!(sess.ctl("omarchy-workspace 1").starts_with("ok"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "workspace 1 restored for close",
    );

    // Configured close requests xdg_toplevel.close on the focused window.
    let (press, _) = shortcut(&sess, MOD_SUPER, 16);
    assert!(press.contains("consumed"));
    a.wait_close(T).expect("configured close delivered");
    assert_eq!(a.close_count(), 1);
    assert_eq!(sess.status()["wm_windows"], "2");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "0");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn adapter_config_installs_dwindle_gaps_borders_atomically_and_exact_pixels() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let ok = install_records(
        &mut client,
        1,
        &[
            "cfg general.layout dwindle",
            "cfg general.gaps_in 5",
            "cfg general.gaps_out 10",
            "cfg general.border_size 2",
            "cfg general.col.active_border.colors.1 rgba(33ccffee)",
            "cfg general.col.inactive_border rgba(595959aa)",
            "cfg general.resize_on_border true",
            "cfg general.extend_border_grab_area 8",
            "cfg binds.drag_threshold 4",
            "rec 64 105 native focus_left",
            "rec 64 28 native fullscreen",
            "rec 72 33 native maximized",
        ],
    );
    assert!(
        ok.starts_with("ok install token=1 gen=1 records=3 native=3 aliases=0"),
        "install config: {ok}"
    );
    let status = sess.status();
    assert_eq!(status["wm_layout_policy"], "dwindle");
    assert_eq!(status["wm_gaps_in"], "5");
    assert_eq!(status["wm_gaps_out"], "10");
    assert_eq!(status["wm_border_size"], "2");
    assert_eq!(status["wm_col_active_border"], "33ccff");
    assert_eq!(status["wm_col_inactive_border"], "595959");
    let bad_layout = install_records(
        &mut client,
        2,
        &["rec 64 30 native focus_next", "cfg general.layout master"],
    );
    assert_eq!(
        bad_layout,
        "err install token=2 reason=unsupported_layout\n"
    );
    let bad_num = install_records(&mut client, 3, &["cfg general.gaps_in 101"]);
    assert_eq!(bad_num, "err install token=3 reason=invalid_config\n");
    for (token, line) in [
        (4, "cfg general.resize_on_border 1"),
        (5, "cfg general.extend_border_grab_area 101"),
        (6, "cfg binds.drag_threshold 1025"),
        (7, "cfg general.unknown_pointer_key true"),
    ] {
        assert_eq!(
            install_records(&mut client, token, &[line]),
            format!("err install token={token} reason=invalid_config\n")
        );
    }
    let hex_ok = install_records(
        &mut client,
        8,
        &[
            "cfg general.layout dwindle",
            "cfg general.gaps_in 5",
            "cfg general.gaps_out 10",
            "cfg general.border_size 2",
            "cfg general.col.active_border #33ccff",
            "cfg general.col.inactive_border #595959ff",
            "cfg general.resize_on_border true",
            "cfg general.extend_border_grab_area 8",
            "cfg binds.drag_threshold 4",
            "rec 64 105 native focus_left",
            "rec 64 28 native fullscreen",
            "rec 72 33 native maximized",
        ],
    );
    assert!(
        hex_ok.starts_with("ok install token=8 gen=2 records=3 native=3"),
        "install hex border colors: {hex_ok}"
    );
    assert_eq!(sess.status()["wm_col_active_border"], "33ccff");
    assert_eq!(sess.status()["wm_col_inactive_border"], "595959");
    for (token, line) in [
        (9, "cfg general.col.active_border #7aa2f"),
        (10, "cfg general.col.active_border #7aa2f7zz"),
        (11, "cfg general.col.active_border #1234"),
        (12, "cfg general.col.active_border #123456789"),
        (13, "cfg general.col.active_border #ggg"),
    ] {
        assert_eq!(
            install_records(&mut client, token, &[line]),
            format!("err install token={token} reason=invalid_config\n")
        );
    }
    let after_bad = sess.status();
    assert_eq!(after_bad["bindings_generation"], "2");
    assert_eq!(after_bad["bindings_records"], "3");
    assert_eq!(after_bad["wm_gaps_out"], "10");
    assert_eq!(after_bad["wm_border_size"], "2");
    let short_ok = install_records(
        &mut client,
        14,
        &[
            "cfg general.layout dwindle",
            "cfg general.gaps_in 5",
            "cfg general.gaps_out 10",
            "cfg general.border_size 2",
            "cfg general.col.active_border #3cf",
            "cfg general.col.inactive_border #595959",
            "cfg general.resize_on_border true",
            "cfg general.extend_border_grab_area 8",
            "cfg binds.drag_threshold 4",
            "rec 64 105 native focus_left",
            "rec 64 28 native fullscreen",
            "rec 72 33 native maximized",
        ],
    );
    assert!(
        short_ok.starts_with("ok install token=14 gen=3 records=3 native=3"),
        "install 3-digit hex border colors: {short_ok}"
    );
    assert_eq!(sess.status()["wm_col_active_border"], "33ccff");
    assert_eq!(sess.status()["wm_col_inactive_border"], "595959");

    let col_a = [0x10, 0x20, 0x30, 0xFF];
    let col_b = [0x40, 0x50, 0x60, 0xFF];
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.commit_solid(col_a, 320, 240, T).expect("a frame");
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 1
                    && l[0].visible
                    && l[0].x == 12
                    && l[0].y == 12
                    && l[0].tile_w == 296
                    && l[0].tile_h == 216
                    && l[0].configured_w == 296
                    && l[0].configured_h == 216
            })
        },
        T,
        "pinned Omarchy single-window geometry",
    );
    a.wait_toplevel_configure(296, 216, true, T)
        .expect("pinned single window configure");
    assert_eq!(
        a.toplevel_configures().last().unwrap().states,
        vec![5, 6, 7, 8, 4]
    );
    let a_key = parse_wm_layout(&sess.status()).unwrap()[0].key();

    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    b.commit_solid(col_b, 320, 240, T).expect("b frame");
    let st = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2
                    && l[0].key() == a_key
                    && l[0].x == 12
                    && l[0].y == 12
                    && l[0].tile_w == 141
                    && l[0].tile_h == 216
                    && l[1].x == 167
                    && l[1].y == 12
                    && l[1].tile_w == 141
                    && l[1].tile_h == 216
                    && l[1].focused
                    && l[0].configured_w == 141
                    && l[1].configured_w == 141
            })
        },
        T,
        "pinned Omarchy two-window dwindle geometry",
    );
    let b_key = parse_wm_layout(&st).unwrap()[1].key();
    assert_ne!(b_key, a_key);
    b.wait_toplevel_configure(141, 216, true, T)
        .expect("second window active configure");
    assert_eq!(
        b.toplevel_configures().last().unwrap().states,
        vec![5, 6, 7, 8, 4]
    );
    a.wait_toplevel_configure_states(141, 216, &[5, 6, 7, 8], T)
        .expect("first window inactive tiled edge states");
    let layer_a = |x: i32| SolidLayer {
        x,
        y: 12,
        tile_w: 141,
        tile_h: 216,
        src_w: 320,
        src_h: 240,
        color: col_a,
    };
    let layer_b = SolidLayer {
        x: 167,
        y: 12,
        tile_w: 141,
        tile_h: 216,
        src_w: 320,
        src_h: 240,
        color: col_b,
    };
    let expected_b_active = expected_solid_scene_with_borders(&[
        (layer_a(12), Some((2, 0x595959))),
        (layer_b, Some((2, 0x33ccff))),
    ]);
    sess.wait_output_raw(1, &expected_b_active, T, "bordered two-window scene");

    let (press, release) = shortcut(&sess, MOD_SUPER, 105);
    assert!(press.contains("consumed") && release.contains("consumed"));
    sess.wait_status(
        |s| s.get("wm_focus") == Some(&a_key),
        T,
        "configured focus_left",
    );
    let expected_a_active = expected_solid_scene_with_borders(&[
        (layer_a(12), Some((2, 0x33ccff))),
        (layer_b, Some((2, 0x595959))),
    ]);
    sess.wait_output_raw(1, &expected_a_active, T, "focus border color swap scene");

    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| {
            s.get("wm_focus") == Some(&a_key)
                && parse_wm_layout(s).is_ok_and(|l| {
                    l.iter().any(|e| {
                        e.key() == a_key
                            && e.x == 0
                            && e.y == 0
                            && e.tile_w == 320
                            && e.tile_h == 240
                    })
                })
        },
        T,
        "fullscreen suppresses gaps and border",
    );
    a.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("fullscreen configure clears tiled edges");
    let full_a = SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: col_a,
    };
    let expected_full =
        expected_solid_scene_with_borders(&[(layer_b, Some((2, 0x595959))), (full_a, None)]);
    sess.wait_output_raw(1, &expected_full, T, "fullscreen output without border");
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2
                    && l.iter()
                        .any(|e| e.key() == a_key && e.tile_w == 141 && e.focused)
            })
        },
        T,
        "unfullscreen restores bordered dwindle",
    );
    a.wait_toplevel_configure_states(141, 216, &[5, 6, 7, 8, 4], T)
        .expect("unfullscreen restores tiled edge states");
    sess.wait_output_raw(1, &expected_a_active, T, "restored bordered scene");

    let (press, _) = shortcut(&sess, MOD_SUPER | MOD_ALT, 33);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| {
            s.get("wm_focus") == Some(&a_key)
                && parse_wm_layout(s).is_ok_and(|l| {
                    l.iter().any(|e| {
                        e.key() == a_key
                            && e.x == 10
                            && e.y == 10
                            && e.tile_w == 300
                            && e.tile_h == 220
                    })
                })
        },
        T,
        "maximized fills work area without border",
    );
    a.wait_toplevel_configure_states(300, 220, &[1, 4], T)
        .expect("maximized configure sends maximized state");
    let maximized_a = SolidLayer {
        x: 10,
        y: 10,
        tile_w: 300,
        tile_h: 220,
        src_w: 320,
        src_h: 240,
        color: col_a,
    };
    let expected_maximized =
        expected_solid_scene_with_borders(&[(layer_b, Some((2, 0x595959))), (maximized_a, None)]);
    sess.wait_output_raw(1, &expected_maximized, T, "maximized output at work area");
    let (press, _) = shortcut(&sess, MOD_SUPER | MOD_ALT, 33);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2
                    && l.iter()
                        .any(|e| e.key() == a_key && e.tile_w == 141 && e.focused)
            })
        },
        T,
        "unmaximized restores bordered dwindle",
    );
    a.wait_toplevel_configure_states(141, 216, &[5, 6, 7, 8, 4], T)
        .expect("unmaximized restores tiled edge states");
    sess.wait_output_raw(1, &expected_a_active, T, "restored scene after maximize");

    // Client-requested xdg_toplevel.set_maximized/unset_maximized reuse the
    // same reducer and send the maximized xdg state.
    a.set_maximized_request();
    sess.wait_status(
        |s| {
            s.get("wm_focus") == Some(&a_key)
                && parse_wm_layout(s).is_ok_and(|l| {
                    l.iter().any(|e| {
                        e.key() == a_key
                            && e.x == 10
                            && e.y == 10
                            && e.tile_w == 300
                            && e.tile_h == 220
                    })
                })
        },
        T,
        "client set_maximized fills work area",
    );
    a.wait_toplevel_configure_states(300, 220, &[1, 4], T)
        .expect("client set_maximized configure state");
    sess.wait_output_raw(1, &expected_maximized, T, "client set_maximized pixels");
    a.unset_maximized_request();
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2
                    && l.iter()
                        .any(|e| e.key() == a_key && e.tile_w == 141 && e.focused)
            })
        },
        T,
        "client unset_maximized restores tiled geometry",
    );
    a.wait_toplevel_configure_states(141, 216, &[5, 6, 7, 8, 4], T)
        .expect("client unset_maximized configure state");
    sess.wait_output_raw(1, &expected_a_active, T, "client unset_maximized pixels");

    let pre = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        T,
        "pre-kill quiescent",
    );
    let epoch: u64 = pre["epoch"].parse().expect("epoch");
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        T,
        "worker recovery with style",
    );
    assert_eq!(recovered["wm_gaps_in"], "5");
    assert_eq!(recovered["wm_border_size"], "2");
    assert_eq!(recovered["wm_focus"], a_key);
    sess.wait_output_raw(
        epoch + 1,
        &expected_a_active,
        T,
        "recovered bordered pixels",
    );
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn scrolling_config_workspace_layouts_controls_and_reset_are_truthful() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let ok = install_records(
        &mut client,
        1,
        &[
            "cfg general.layout scrolling",
            "cfg scrolling.column_width 0.49",
            "cfg general.gaps_in 5",
            "cfg general.gaps_out 10",
            "cfg general.border_size 2",
            "wl 1 dwindle",
            "rec 64 105 native focus_left",
        ],
    );
    assert!(
        ok.starts_with("ok install token=1 gen=1 records=1 native=1"),
        "install scrolling config: {ok}"
    );
    let status = sess.status();
    assert_eq!(status["wm_default_layout"], "scrolling");
    assert_eq!(status["wm_layout_policy"], "dwindle");
    assert_eq!(status["wm_scrolling_column_width"], "4900");
    let state = sess.ctl("omarchy-state");
    assert!(state.contains("workspace_entry=1,1,0,dwindle\n"), "{state}");
    assert!(
        state.contains("workspace_entry=2,0,0,scrolling\n"),
        "{state}"
    );
    assert_eq!(
        sess.ctl("omarchy-workspace-layout 1 scrolling"),
        "ok wm-workspace-layout 1 scrolling\n"
    );
    let status = sess.status();
    assert_eq!(status["wm_layout_policy"], "scrolling");
    assert_eq!(status["wm_default_layout"], "scrolling");
    let state = sess.ctl("omarchy-state");
    assert!(
        state.contains("workspace_entry=1,1,0,scrolling\n"),
        "{state}"
    );
    assert_eq!(
        sess.ctl("omarchy-default-layout dwindle"),
        "ok wm-default-layout dwindle\n"
    );
    let status = sess.status();
    assert_eq!(status["wm_default_layout"], "dwindle");
    assert_eq!(status["wm_layout_policy"], "scrolling");
    let state = sess.ctl("omarchy-state");
    assert!(
        state.contains("workspace_entry=1,1,0,scrolling\n"),
        "{state}"
    );
    assert!(state.contains("workspace_entry=2,0,0,dwindle\n"), "{state}");
    for bad in [
        (
            "omarchy-workspace-layout 0 scrolling",
            "err workspace out of range\n",
        ),
        (
            "omarchy-workspace-layout 11 scrolling",
            "err workspace out of range\n",
        ),
        ("omarchy-workspace-layout 1 master", "err invalid layout\n"),
        (
            "omarchy-workspace-layout 1",
            "err usage: omarchy-workspace-layout N dwindle|scrolling\n",
        ),
        ("omarchy-default-layout floating", "err invalid layout\n"),
        (
            "omarchy-default-layout",
            "err usage: omarchy-default-layout dwindle|scrolling\n",
        ),
    ] {
        assert_eq!(sess.ctl(bad.0), bad.1, "{}", bad.0);
    }
    let ok2 = install_records(
        &mut client,
        2,
        &[
            "cfg general.layout dwindle",
            "cfg scrolling.column_width 0.5",
            "rec 64 105 native focus_left",
        ],
    );
    assert!(ok2.starts_with("ok install token=2"), "{ok2}");
    let status = sess.status();
    assert_eq!(status["wm_default_layout"], "dwindle");
    assert_eq!(status["wm_layout_policy"], "dwindle");
    assert_eq!(status["wm_scrolling_column_width"], "5000");
    let state = sess.ctl("omarchy-state");
    assert!(state.contains("workspace_entry=1,1,0,dwindle\n"), "{state}");
    for (token, lines, reason) in [
        (3, vec!["cfg scrolling.column_width 0.05"], "invalid_config"),
        (4, vec!["cfg scrolling.column_width 1.01"], "invalid_config"),
        (
            5,
            vec!["cfg scrolling.column_width 0.50000"],
            "invalid_config",
        ),
        (6, vec!["cfg scrolling.column_width abc"], "invalid_config"),
        (7, vec!["wl 0 scrolling"], "invalid_config"),
        (8, vec!["wl 11 scrolling"], "invalid_config"),
        (9, vec!["wl 1 floating"], "unsupported_layout"),
        (10, vec!["wl 1 scrolling", "wl 1 dwindle"], "invalid_config"),
        (
            11,
            vec!["cfg general.layout floating"],
            "unsupported_layout",
        ),
    ] {
        assert_eq!(
            install_records(&mut client, token, &lines),
            format!("err install token={token} reason={reason}\n")
        );
    }
}

#[test]
fn scrolling_layout_protocol_roundtrip_and_closed_parsers() {
    assert_eq!(
        parse_runtime_workspace_rule_layout("workspace_rule_dwindle 1"),
        Ok((1, "dwindle"))
    );
    assert_eq!(
        parse_runtime_workspace_rule_layout("workspace_rule_scrolling 10"),
        Ok((10, "scrolling"))
    );
    for bad in [
        "workspace_rule_scrolling 0",
        "workspace_rule_scrolling 11",
        "workspace_rule_scrolling 01",
        "workspace_rule_scrolling 1 extra",
        "workspace_rule_master 1",
        "",
    ] {
        assert!(parse_runtime_workspace_rule_layout(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        parse_runtime_config_layout("config_layout scrolling"),
        Ok("scrolling")
    );
    assert_eq!(
        parse_runtime_config_layout("config_layout dwindle"),
        Ok("dwindle")
    );
    for bad in [
        "config_layout floating",
        "config_layout scrolling extra",
        "config_layout",
        "runtime_config_ignored",
    ] {
        assert!(parse_runtime_config_layout(bad).is_err(), "{bad:?}");
    }
    let shim = "shim_version\t1\nlua_version\tLua 5.5.1\nconfig\t/tmp/hyprland.lua\nstatus\tok\nworkspace_layout\t1\tscrolling\n";
    let parsed = parse_shim_output(shim).expect("parse workspace layout report");
    assert_eq!(
        parsed.workspace_layouts.get(&1).map(String::as_str),
        Some("scrolling")
    );
    let mut config_values = std::collections::BTreeMap::new();
    config_values.insert("general.layout".to_string(), "scrolling".to_string());
    config_values.insert("scrolling.column_width".to_string(), "0.49".to_string());
    let report = ShimReport {
        lua_version: "Lua 5.5.1".to_string(),
        config: "/tmp/hyprland.lua".to_string(),
        config_values,
        workspace_layouts: parsed.workspace_layouts,
        raw_binds: Vec::new(),
        window_rules: Vec::new(),
        timers: Vec::new(),
        events: Vec::new(),
        envs: std::collections::BTreeMap::new(),
        universal_paste: None,
        bind_calls: 0,
        records: 0,
        counts: std::collections::BTreeMap::new(),
    };
    let translation = translate(&report, "c1-1").expect("translate scrolling layouts");
    let encoded = encode_install(1, &translation);
    for expected in [
        "cfg general.layout scrolling\n",
        "cfg scrolling.column_width 0.49\n",
        "wl 1 scrolling\n",
        "end 1\n",
    ] {
        assert!(
            encoded.contains(expected),
            "missing {expected:?} in {encoded}"
        );
    }
}

#[cfg(feature = "lab-hooks")]
#[test]
fn omarchy_float_relative_move_uses_content_rect_clamps_and_fails_closed() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(
        &mut adapter,
        1,
        &[
            "cfg general.layout dwindle",
            "cfg general.gaps_in 5",
            "cfg general.gaps_out 10",
            "cfg general.border_size 2",
            "rec 64 105 native focus_left",
        ],
    );
    assert!(ok.starts_with("ok install token=1"), "install: {ok}");
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("connect client");
    client
        .commit_solid([0x10, 0x20, 0x30, 0xFF], 320, 240, T)
        .expect("commit client");
    let status = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|layout| {
                layout.len() == 1
                    && layout[0].visible
                    && layout[0].x == 12
                    && layout[0].y == 12
                    && layout[0].tile_w == 296
                    && layout[0].tile_h == 216
            })
        },
        T,
        "bordered initial tile",
    );
    let key = parse_wm_layout(&status).unwrap()[0].key();
    let id = state_window_id(&sess.ctl("omarchy-state"), &key);
    let toggle = sess.ctl(&format!("omarchy-toggle-float {id}"));
    assert!(toggle.starts_with("ok"), "float toggle: {toggle}");
    assert_eq!(
        sess.ctl(&format!("omarchy-float-resize {id} 200 120"))
            .trim_end(),
        format!("ok wm-float-resize {id} 200 120")
    );
    assert_eq!(
        sess.ctl(&format!("omarchy-float-center {id}")).trim_end(),
        format!("ok wm-float-center {id}")
    );
    let geometry = |sess: &SessionProc| -> (i32, i32, u32, u32) {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse layout");
        let entry = layout
            .iter()
            .find(|entry| entry.key() == key)
            .expect("window layout entry");
        (entry.x, entry.y, entry.tile_w, entry.tile_h)
    };
    assert_eq!(geometry(&sess), (60, 60, 200, 120));
    // Content center is 60,60; relative moves use the canonical content rect.
    assert_eq!(
        sess.ctl(&format!("omarchy-float-move-rel {id} 36 36"))
            .trim_end(),
        format!("ok wm-float-move-rel {id} 36 36")
    );
    assert_eq!(geometry(&sess), (96, 96, 200, 120));
    assert_eq!(
        sess.ctl(&format!("omarchy-float-move-rel {id} -10 20"))
            .trim_end(),
        format!("ok wm-float-move-rel {id} -10 20")
    );
    assert_eq!(geometry(&sess), (86, 116, 200, 120));
    let before = sess.ctl("omarchy-state");
    assert_eq!(
        sess.ctl(&format!("omarchy-float-move-rel {id} 0 0"))
            .trim_end(),
        format!("ok wm-float-move-rel {id} 0 0")
    );
    assert_eq!(sess.ctl("omarchy-state"), before);
    assert!(sess
        .ctl(&format!("omarchy-float-move-rel {id} 1024 1024"))
        .starts_with("ok"));
    assert_eq!(geometry(&sess), (120, 120, 200, 120));
    assert!(sess
        .ctl(&format!("omarchy-float-move-rel {id} -1024 -1024"))
        .starts_with("ok"));
    assert_eq!(geometry(&sess), (0, 0, 200, 120));
    let usage = "err usage: omarchy-float-move-rel WINDOW_ID DX DY";
    for (command, expected) in [
        ("omarchy-float-move-rel".to_string(), usage),
        (format!("omarchy-float-move-rel {id} 10"), usage),
        (format!("omarchy-float-move-rel {id} 10 20 extra"), usage),
        (
            "omarchy-float-move-rel abc 1 1".to_string(),
            "err invalid window id",
        ),
        (
            format!("omarchy-float-move-rel {id} abc 1"),
            "err invalid move delta",
        ),
        (
            format!("omarchy-float-move-rel {id} 1025 0"),
            "err invalid move delta",
        ),
        (
            format!("omarchy-float-move-rel {id} 0 -1025"),
            "err invalid move delta",
        ),
        (
            "omarchy-float-move-rel 999999 1 1".to_string(),
            "err unknown window",
        ),
    ] {
        assert_eq!(sess.ctl(&command).trim_end(), expected, "{command}");
    }
    assert_eq!(
        sess.ctl(&format!("omarchy-float-move-rel {id} 1 1"))
            .trim_end(),
        format!("ok wm-float-move-rel {id} 1 1")
    );
    assert!(sess
        .ctl(&format!("omarchy-toggle-float {id}"))
        .starts_with("ok"));
    assert_eq!(
        sess.ctl(&format!("omarchy-float-move-rel {id} 1 1"))
            .trim_end(),
        "err window not floating"
    );
    assert!(sess
        .ctl(&format!("omarchy-toggle-float {id}"))
        .starts_with("ok"));
    assert!(sess
        .ctl(&format!("omarchy-set-fullscreen {id} fullscreen"))
        .starts_with("ok"));
    assert_eq!(
        sess.ctl(&format!("omarchy-float-move-rel {id} 1 1"))
            .trim_end(),
        "err window fullscreen"
    );
    assert!(sess
        .ctl(&format!("omarchy-set-fullscreen {id} none"))
        .starts_with("ok"));
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_accepts_mouse_interactive_records_and_rejects_wrong_options() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let ok = install_records(
        &mut client,
        1,
        &[
            "rec 64 1019 native window_drag mouse",
            "rec 64 1020 native window_resize mouse",
        ],
    );
    assert!(
        ok.starts_with("ok install token=1 gen=1 records=2 native=2 aliases=0"),
        "mouse install: {ok}"
    );
    let status = sess.status();
    assert_eq!(status["bindings_records"], "2");
    assert_eq!(status["bindings_native"], "2");
    assert_eq!(status["bindings_aliases"], "0");
    for (token, record, reason) in [
        (2, "rec 64 1019 native window_drag", "invalid_options"),
        (3, "rec 64 1019 native close mouse", "invalid_options"),
        (4, "rec 64 30 native window_drag mouse", "invalid_options"),
        (5, "rec 64 1019 alias mouse-alias mouse", "invalid_options"),
        (
            6,
            "rec 64 1019 native window_drag mystery",
            "invalid_options",
        ),
    ] {
        assert_eq!(
            install_records(&mut client, token, &[record]),
            format!("err install token={token} reason={reason}\n"),
            "record {record:?}"
        );
    }
    assert_eq!(sess.status()["bindings_records"], "2");
    assert_eq!(sess.status()["bindings_generation"], "1");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_pointer_drag_threshold_border_resize_and_consumed_buttons() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(
        &mut adapter,
        1,
        &[
            "cfg general.border_size 2",
            "cfg general.resize_on_border true",
            "cfg general.extend_border_grab_area 8",
            "cfg binds.drag_threshold 8",
            "rec 64 1019 native window_drag mouse",
            "rec 64 1020 native window_resize mouse",
        ],
    );
    assert!(ok.starts_with("ok install token=1"), "install: {ok}");
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("connect client");
    client
        .commit_solid([0x10, 0x20, 0x30, 0xFF], 320, 240, T)
        .expect("commit client");
    let status = sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|layout| layout.len() == 1 && layout[0].visible && layout[0].tile_w > 0)
        },
        T,
        "initial tile",
    );
    let key = parse_wm_layout(&status).unwrap()[0].key();
    let id = state_window_id(&sess.ctl("omarchy-state"), &key);
    assert!(sess
        .ctl(&format!("omarchy-toggle-float {id}"))
        .starts_with("ok"));
    assert!(sess
        .ctl(&format!("omarchy-float-resize {id} 200 120"))
        .starts_with("ok"));
    assert!(sess
        .ctl(&format!("omarchy-float-center {id}"))
        .starts_with("ok"));
    let geometry = |sess: &SessionProc| -> (i32, i32, u32, u32) {
        let layout = parse_wm_layout(&sess.status()).expect("parse layout");
        let entry = layout
            .iter()
            .find(|entry| entry.key() == key)
            .expect("window layout entry");
        (entry.x, entry.y, entry.tile_w, entry.tile_h)
    };
    assert_eq!(geometry(&sess), (60, 60, 200, 120));
    let pointer = |sess: &SessionProc, line: &str| {
        let out = sess.ctl(line);
        assert!(out.starts_with("ok"), "{line}: {out}");
    };
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, "synthetic-pointer-move 160 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    assert_eq!(sess.status()["pointer_buttons"], "1");
    // Below binds:drag_threshold (8): distance 5 is ignored.
    pointer(&sess, "synthetic-pointer-move 165 120");
    assert_eq!(geometry(&sess), (60, 60, 200, 120));
    // Crossing the threshold resets the drag origin at the crossing point.
    pointer(&sess, "synthetic-pointer-move 170 124");
    assert_eq!(geometry(&sess), (60, 60, 200, 120));
    pointer(&sess, "synthetic-pointer-move 180 134");
    assert_eq!(geometry(&sess), (70, 70, 200, 120));
    pointer(&sess, "synthetic-pointer-button 272 released");
    synth_modifiers(&sess, 0);
    assert_eq!(sess.status()["pointer_buttons"], "0");
    // Border-only resize in the 2px border + 8px extended grab area: content is
    // 70,70,200x120 and outer 68,68,204x124; press at 273,130 (1px outside
    // outer, inside extended) and drag +10,+10 grows the bottom-right content
    // corner without moving its origin.
    pointer(&sess, "synthetic-pointer-move 273 130");
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    // drag_threshold applies to resize too: crossing resets the origin.
    pointer(&sess, "synthetic-pointer-move 283 140");
    assert_eq!(geometry(&sess), (70, 70, 200, 120));
    pointer(&sess, "synthetic-pointer-move 293 150");
    assert_eq!(geometry(&sess), (70, 70, 210, 130));
    pointer(&sess, "synthetic-pointer-button 273 released");
    assert_eq!(sess.status()["pointer_buttons"], "0");
    // Inside the window outer rect a right-button press does not resize.
    pointer(&sess, "synthetic-pointer-move 150 130");
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(&sess, "synthetic-pointer-move 170 150");
    pointer(&sess, "synthetic-pointer-button 273 released");
    assert_eq!(geometry(&sess), (70, 70, 210, 130));
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_pointer_interaction_cancel_ends_drag_and_resize() {
    const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(
        &mut adapter,
        1,
        &[
            "cfg general.gaps_in 0",
            "cfg general.gaps_out 0",
            "cfg general.border_size 0",
            "cfg binds.drag_threshold 8",
            "rec 64 1019 native window_drag mouse",
            "rec 64 1020 native window_resize mouse",
        ],
    );
    assert!(ok.starts_with("ok install token=1"), "install: {ok}");
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    a.commit_solid(COL_A, 320, 240, T).expect("a frame");
    b.commit_solid(COL_B, 320, 240, T).expect("b frame");
    let status = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2 && l.iter().all(|e| e.visible && e.tile_w > 0 && e.tile_h > 0)
            })
        },
        T,
        "two tiled clients",
    );
    let mut sorted = parse_wm_layout(&status).expect("initial layout");
    sorted.sort_by_key(|e| (e.x, e.y));
    let left_key = sorted[0].key();
    let (lx, ly) = (
        sorted[0].x + sorted[0].tile_w as i32 / 2,
        sorted[0].y + sorted[0].tile_h as i32 / 2,
    );
    let (rx, ry) = (
        sorted[1].x + sorted[1].tile_w as i32 / 2,
        sorted[1].y + sorted[1].tile_h as i32 / 2,
    );
    let geom = |sess: &SessionProc| -> BTreeMap<String, (i32, i32, u32, u32)> {
        parse_wm_layout(&sess.status())
            .expect("parse layout")
            .into_iter()
            .filter(|e| e.visible)
            .map(|e| (e.key(), (e.x, e.y, e.tile_w, e.tile_h)))
            .collect()
    };
    let focus = |sess: &SessionProc| -> (String, String, String) {
        let s = sess.status();
        (
            s["pointer_focus"].clone(),
            s["keyboard_focus"].clone(),
            s["wm_focus"].clone(),
        )
    };
    let pointer = |sess: &SessionProc, line: &str| {
        let out = sess.ctl(line);
        assert!(out.starts_with("ok"), "{line}: {out}");
    };
    let cancel = |sess: &SessionProc| {
        assert_eq!(
            sess.ctl("omarchy-end-interaction").trim_end(),
            "ok wm-end-interaction"
        );
    };
    let initial = geom(&sess);
    synth_modifiers(&sess, MOD_SUPER);

    // Tiled drag: threshold reached while crossing to the other tile; the
    // cancel ends the interaction so motion and release cannot drop/reorder.
    pointer(&sess, &format!("synthetic-pointer-move {lx} {ly}"));
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", lx + 10, ly + 10),
    );
    pointer(&sess, &format!("synthetic-pointer-move {rx} {ry}"));
    let tiled_drag_focus = focus(&sess);
    cancel(&sess);
    assert_eq!(geom(&sess), initial, "tiled drag cancel geometry");
    assert_eq!(focus(&sess), tiled_drag_focus, "tiled drag cancel focus");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", rx + 5, ry + 5),
    );
    assert_eq!(geom(&sess), initial, "tiled drag post-cancel motion");
    assert_eq!(focus(&sess), tiled_drag_focus, "tiled drag motion focus");
    pointer(&sess, &format!("synthetic-pointer-move {lx} {ly}"));
    pointer(&sess, "synthetic-pointer-button 272 released");
    assert_eq!(sess.status()["pointer_buttons"], "0");
    assert_eq!(
        geom(&sess),
        initial,
        "cancelled tiled drag release must not drop or reorder"
    );
    assert_eq!(focus(&sess), tiled_drag_focus, "tiled drag release focus");

    // Cancel while resting over the other tile and release there: a completed
    // interaction must not drop/reorder (the uncancelled target drop is
    // established by the existing tiled reorder test).
    pointer(&sess, &format!("synthetic-pointer-move {lx} {ly}"));
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", lx + 10, ly + 10),
    );
    pointer(&sess, &format!("synthetic-pointer-move {rx} {ry}"));
    cancel(&sess);
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", rx + 5, ry + 5),
    );
    assert_eq!(
        geom(&sess),
        initial,
        "tiled drag cancel over target post-cancel motion"
    );
    pointer(&sess, "synthetic-pointer-button 272 released");
    assert_eq!(sess.status()["pointer_buttons"], "0");
    assert_eq!(
        geom(&sess),
        initial,
        "cancelled tiled drag release over target must not drop or reorder"
    );

    // Tiled resize: threshold crossing then growth; cancel freezes geometry and
    // the following motion/release cannot resize further.
    pointer(&sess, &format!("synthetic-pointer-move {lx} {ly}"));
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", lx + 10, ly + 10),
    );
    assert_eq!(geom(&sess), initial, "tiled resize below/at threshold");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", lx + 30, ly + 10),
    );
    let resized = geom(&sess);
    assert_ne!(resized, initial, "tiled resize changed split geometry");
    let tiled_resize_focus = focus(&sess);
    cancel(&sess);
    assert_eq!(geom(&sess), resized, "tiled resize cancel geometry");
    assert_eq!(
        focus(&sess),
        tiled_resize_focus,
        "tiled resize cancel focus"
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", lx + 50, ly + 10),
    );
    assert_eq!(geom(&sess), resized, "tiled resize post-cancel motion");
    pointer(&sess, "synthetic-pointer-button 273 released");
    assert_eq!(sess.status()["pointer_buttons"], "0");
    assert_eq!(geom(&sess), resized, "cancelled tiled resize release");
    assert_eq!(
        focus(&sess),
        tiled_resize_focus,
        "tiled resize release focus"
    );
    synth_modifiers(&sess, 0);

    // Floating drag resize: geometry changes during motion; cancel freezes it.
    let id = state_window_id(&sess.ctl("omarchy-state"), &left_key);
    assert!(sess
        .ctl(&format!("omarchy-toggle-float {id}"))
        .starts_with("ok"));
    assert!(sess
        .ctl(&format!("omarchy-float-resize {id} 200 120"))
        .starts_with("ok"));
    assert!(sess
        .ctl(&format!("omarchy-float-center {id}"))
        .starts_with("ok"));
    let floating = geom(&sess);
    let (fx, fy, fw, fh) = floating[&left_key];
    let (cx, cy) = (fx + fw as i32 / 2, fy + fh as i32 / 2);
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, &format!("synthetic-pointer-move {cx} {cy}"));
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", cx + 10, cy + 10),
    );
    assert_eq!(geom(&sess), floating, "floating drag threshold crossing");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", cx + 25, cy + 25),
    );
    let moved = geom(&sess);
    assert_ne!(moved, floating, "floating drag moved geometry");
    let float_drag_focus = focus(&sess);
    cancel(&sess);
    assert_eq!(geom(&sess), moved, "floating drag cancel geometry");
    assert_eq!(focus(&sess), float_drag_focus, "floating drag cancel focus");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", cx + 45, cy + 45),
    );
    assert_eq!(geom(&sess), moved, "floating drag post-cancel motion");
    pointer(&sess, "synthetic-pointer-button 272 released");
    assert_eq!(sess.status()["pointer_buttons"], "0");
    assert_eq!(geom(&sess), moved, "cancelled floating drag release");
    assert_eq!(
        focus(&sess),
        float_drag_focus,
        "floating drag release focus"
    );

    // Floating resize: cancel freezes the interactive edge resize.
    let (mx, my, mw, mh) = moved[&left_key];
    let (px, py) = (mx + mw as i32 - 20, my + mh as i32 - 20);
    pointer(&sess, &format!("synthetic-pointer-move {px} {py}"));
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", px + 10, py + 10),
    );
    assert_eq!(geom(&sess), moved, "floating resize threshold crossing");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", px + 25, py + 25),
    );
    let grown = geom(&sess);
    assert_ne!(grown, moved, "floating resize grew geometry");
    let float_resize_focus = focus(&sess);
    cancel(&sess);
    assert_eq!(geom(&sess), grown, "floating resize cancel geometry");
    assert_eq!(
        focus(&sess),
        float_resize_focus,
        "floating resize cancel focus"
    );
    let (gx, gy, gw, gh) = grown[&left_key];
    pointer(
        &sess,
        &format!(
            "synthetic-pointer-move {} {}",
            gx + gw as i32 / 2,
            gy + gh as i32 / 2
        ),
    );
    assert_eq!(geom(&sess), grown, "floating resize post-cancel motion");
    pointer(&sess, "synthetic-pointer-button 273 released");
    assert_eq!(sess.status()["pointer_buttons"], "0");
    assert_eq!(geom(&sess), grown, "cancelled floating resize release");
    assert_eq!(
        focus(&sess),
        float_resize_focus,
        "floating resize release focus"
    );
    synth_modifiers(&sess, 0);
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_pointer_tiled_reorder_split_resize_border_lock_and_worker_recovery() {
    const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(
        &mut adapter,
        1,
        &[
            "cfg general.gaps_in 5",
            "cfg general.gaps_out 10",
            "cfg general.border_size 2",
            "cfg general.col.active_border.colors.1 rgba(33ccffee)",
            "cfg general.col.inactive_border rgba(595959aa)",
            "cfg general.resize_on_border true",
            "cfg general.extend_border_grab_area 8",
            "cfg binds.drag_threshold 8",
            "rec 64 1019 native window_drag mouse",
            "rec 64 1020 native window_resize mouse",
        ],
    );
    assert!(ok.starts_with("ok install token=1"), "install: {ok}");
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    a.commit_solid(COL_A, 320, 240, T).expect("a frame");
    b.commit_solid(COL_B, 320, 240, T).expect("b frame");
    let st = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2
                    && l.iter().all(|e| e.visible)
                    && l.iter()
                        .any(|e| e.x == 12 && e.y == 12 && e.tile_w == 141 && e.tile_h == 216)
                    && l.iter()
                        .any(|e| e.x == 167 && e.y == 12 && e.tile_w == 141 && e.tile_h == 216)
            })
        },
        T,
        "two tiled pinned-geometry clients",
    );
    let layout = parse_wm_layout(&st).expect("initial layout");
    let a_key = layout.iter().find(|e| e.x == 12).expect("left key").key();
    let b_key = layout.iter().find(|e| e.x == 167).expect("right key").key();
    let geom = |layout: &[WmLayoutEntry]| -> Vec<(String, i32, i32, u32, u32)> {
        layout
            .iter()
            .filter(|e| e.visible)
            .map(|e| (e.key(), e.x, e.y, e.tile_w, e.tile_h))
            .collect()
    };
    let frame = |layout: &[WmLayoutEntry]| -> Vec<u8> {
        let layers: Vec<(SolidLayer, Option<(u32, u32)>)> = layout
            .iter()
            .filter(|e| e.visible)
            .map(|e| {
                let color = if e.key() == a_key { COL_A } else { COL_B };
                let border = if e.focused { 0x33ccff } else { 0x595959 };
                (
                    SolidLayer {
                        x: e.x,
                        y: e.y,
                        tile_w: e.tile_w,
                        tile_h: e.tile_h,
                        src_w: 320,
                        src_h: 240,
                        color,
                    },
                    Some((2, border)),
                )
            })
            .collect();
        expected_solid_scene_with_borders(&layers)
    };
    let pointer = |sess: &SessionProc, line: &str| {
        let out = sess.ctl(line);
        assert!(out.starts_with("ok"), "{line}: {out}");
    };
    let wait_layout =
        |sess: &SessionProc, expected: Vec<(String, i32, i32, u32, u32)>, what: &str| {
            sess.wait_status(
                move |s| parse_wm_layout(s).is_ok_and(|l| geom(&l) == expected),
                T,
                what,
            )
        };
    sess.wait_output_raw(1, &frame(&layout), T, "initial bordered two-tile scene");
    let initial_geom = geom(&layout);
    // Malformed/no-target drags: within the source tile and outside any tile
    // consume the chord and change no geometry or client state.
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, "synthetic-pointer-move 80 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 85 125");
    pointer(&sess, "synthetic-pointer-move 95 130");
    pointer(&sess, "synthetic-pointer-button 272 released");
    assert_eq!(sess.status()["pointer_buttons"], "0");
    assert_eq!(
        geom(&parse_wm_layout(&sess.status()).unwrap()),
        initial_geom
    );
    pointer(&sess, "synthetic-pointer-move 80 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 0 0");
    pointer(&sess, "synthetic-pointer-button 272 released");
    assert_eq!(
        geom(&parse_wm_layout(&sess.status()).unwrap()),
        initial_geom
    );
    // Tiled drag left -> right splits the target (equal two-window split),
    // keeps focus on the dragged window, leaves tiled xdg states and produces
    // the exact scene.
    pointer(&sess, "synthetic-pointer-move 80 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 220 120");
    pointer(&sess, "synthetic-pointer-button 272 released");
    synth_modifiers(&sess, 0);
    let swapped = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter()
                    .any(|e| e.key() == a_key && e.x == 167 && e.tile_w == 141)
                    && l.iter()
                        .any(|e| e.key() == b_key && e.x == 12 && e.tile_w == 141)
                    && l.iter()
                        .all(|e| e.configured_w == 141 && e.configured_h == 216)
                    && l.iter().any(|e| e.key() == a_key && e.focused)
            })
        },
        T,
        "tiled drag swaps tree leaves",
    );
    let swapped_layout = parse_wm_layout(&swapped).unwrap();
    sess.wait_output_raw(
        1,
        &frame(&swapped_layout),
        T,
        "swapped tiled border/pixel scene",
    );
    for client in [&a, &b] {
        let last = client.toplevel_configures().last().expect("configure");
        for state in [5u32, 6, 7, 8] {
            assert!(
                last.states.contains(&state),
                "tiled xdg state {state} lost: {:?}",
                last.states
            );
        }
    }
    // Swap back.
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, "synthetic-pointer-move 220 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 80 120");
    pointer(&sess, "synthetic-pointer-button 272 released");
    let restored = wait_layout(&sess, initial_geom.clone(), "tiled swap restored");
    sess.wait_output_raw(
        1,
        &frame(&parse_wm_layout(&restored).unwrap()),
        T,
        "restored tiled pixel scene",
    );
    // Tiled split resize via the resize binding: threshold resets origin, then
    // +30 px adjusts the horizontal split ratio exactly; -30 restores it.
    pointer(&sess, "synthetic-pointer-move 220 120");
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(&sess, "synthetic-pointer-move 225 120");
    pointer(&sess, "synthetic-pointer-move 230 120");
    assert_eq!(
        geom(&parse_wm_layout(&sess.status()).unwrap()),
        initial_geom
    );
    pointer(&sess, "synthetic-pointer-move 260 120");
    let resized = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter()
                    .any(|e| e.key() == a_key && e.x == 12 && e.tile_w == 171)
                    && l.iter()
                        .any(|e| e.key() == b_key && e.x == 197 && e.tile_w == 111)
                    && l.iter().any(|e| e.key() == b_key && e.focused)
            })
        },
        T,
        "tiled pointer split resize",
    );
    sess.wait_output_raw(
        1,
        &frame(&parse_wm_layout(&resized).unwrap()),
        T,
        "resized tiled pixel scene",
    );
    pointer(&sess, "synthetic-pointer-button 273 released");
    pointer(&sess, "synthetic-pointer-move 260 120");
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(&sess, "synthetic-pointer-move 255 120");
    pointer(&sess, "synthetic-pointer-move 251 120");
    pointer(&sess, "synthetic-pointer-move 221 120");
    pointer(&sess, "synthetic-pointer-button 273 released");
    wait_layout(&sess, initial_geom.clone(), "tiled split resize restored");
    // Border-only tiled resize (no matching binding): press 5 px outside the
    // left tile's outer box inside the 2+8 extended grab area, drag +30.
    synth_modifiers(&sess, 0);
    pointer(&sess, "synthetic-pointer-move 5 120");
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(&sess, "synthetic-pointer-move 8 120");
    pointer(&sess, "synthetic-pointer-move 14 120");
    pointer(&sess, "synthetic-pointer-move 44 120");
    let border_resized = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter()
                    .any(|e| e.key() == a_key && e.x == 12 && e.tile_w == 171)
                    && l.iter()
                        .any(|e| e.key() == b_key && e.x == 197 && e.tile_w == 111)
            })
        },
        T,
        "border-only tiled resize",
    );
    sess.wait_output_raw(
        1,
        &frame(&parse_wm_layout(&border_resized).unwrap()),
        T,
        "border-resized tiled pixel scene",
    );
    pointer(&sess, "synthetic-pointer-button 273 released");
    pointer(&sess, "synthetic-pointer-move 313 120");
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(&sess, "synthetic-pointer-move 308 120");
    pointer(&sess, "synthetic-pointer-move 304 120");
    pointer(&sess, "synthetic-pointer-move 274 120");
    pointer(&sess, "synthetic-pointer-button 273 released");
    wait_layout(
        &sess,
        initial_geom.clone(),
        "border-only tiled resize restored",
    );
    // Fullscreen no-regression: the drag chord is consumed and geometry is
    // unchanged (no swap, no float approximation).
    let b_id = state_window_id(&sess.ctl("omarchy-state"), &b_key);
    assert!(sess
        .ctl(&format!("omarchy-toggle-fullscreen {b_id}"))
        .starts_with("ok"));
    let full = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.key() == b_key && e.x == 0 && e.y == 0 && e.tile_w == 320 && e.tile_h == 240
                })
            })
        },
        T,
        "right fullscreen",
    );
    let full_geom = geom(&parse_wm_layout(&full).unwrap());
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, "synthetic-pointer-move 160 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 200 130");
    pointer(&sess, "synthetic-pointer-button 272 released");
    synth_modifiers(&sess, 0);
    assert_eq!(geom(&parse_wm_layout(&sess.status()).unwrap()), full_geom);
    assert_eq!(sess.status()["pointer_buttons"], "0");
    assert!(sess
        .ctl(&format!("omarchy-toggle-fullscreen {b_id}"))
        .starts_with("ok"));
    wait_layout(&sess, initial_geom.clone(), "fullscreen off restores tiles");
    // Floating no-regression: a tiled drag released over a floating window
    // has no valid tiled target and changes neither window.
    assert!(sess
        .ctl(&format!("omarchy-toggle-float {b_id}"))
        .starts_with("ok"));
    let floating = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.key() == b_key && e.x == 53 && e.y == 40 && e.tile_w == 213 && e.tile_h == 160
                }) && l.iter().any(|e| {
                    e.key() == a_key && e.x == 12 && e.y == 12 && e.tile_w == 296 && e.tile_h == 216
                })
            })
        },
        T,
        "right floating over full-width tile",
    );
    let floating_geom = geom(&parse_wm_layout(&floating).unwrap());
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, "synthetic-pointer-move 20 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 160 120");
    pointer(&sess, "synthetic-pointer-button 272 released");
    synth_modifiers(&sess, 0);
    assert_eq!(
        geom(&parse_wm_layout(&sess.status()).unwrap()),
        floating_geom
    );
    assert!(sess
        .ctl(&format!("omarchy-toggle-float {b_id}"))
        .starts_with("ok"));
    wait_layout(&sess, initial_geom.clone(), "float off restores tiles");
    // Lock during an active tiled drag cancels the interaction: release neither
    // swaps nor leaks a held button; unlock restores normal input.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock");
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, "synthetic-pointer-move 80 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 220 120");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "locked mid tiled drag",
    );
    pointer(&sess, "synthetic-pointer-move 230 120");
    pointer(&sess, "synthetic-pointer-button 272 released");
    synth_modifiers(&sess, 0);
    sess.wait_status(
        |s| s.get("pointer_buttons").is_some_and(|v| v == "0"),
        T,
        "lock cancelled tiled drag button",
    );
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after tiled drag",
    );
    assert_eq!(
        geom(&parse_wm_layout(&sess.status()).unwrap()),
        initial_geom
    );
    // Worker SIGKILL during an active tiled drag preserves interaction state,
    // applies no swap early, then release swaps after recovery with exact pixels.
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, "synthetic-pointer-move 80 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 220 120");
    let pre_kill = sess.wait_status(
        |s| {
            s.get("pointer_buttons").is_some_and(|v| v == "1")
                && parse_wm_layout(s).is_ok_and(|l| {
                    l.iter()
                        .any(|e| e.key() == a_key && e.x == 12 && e.tile_w == 141)
                })
        },
        T,
        "pre-kill tiled drag state",
    );
    let epoch = pre_kill["epoch"].parse::<u64>().expect("epoch");
    let pid = pre_kill["worker_pid"].clone();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_epoch_running(epoch + 1, T);
    assert_ne!(recovered["worker_pid"], pid);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("pointer_buttons").is_some_and(|v| v == "1")
        },
        T,
        "worker recovered during tiled drag",
    );
    assert_eq!(
        geom(&parse_wm_layout(&sess.status()).unwrap()),
        initial_geom
    );
    pointer(&sess, "synthetic-pointer-button 272 released");
    synth_modifiers(&sess, 0);
    let recovered_swap = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter()
                    .any(|e| e.key() == a_key && e.x == 167 && e.tile_w == 141)
                    && l.iter()
                        .any(|e| e.key() == b_key && e.x == 12 && e.tile_w == 141)
                    && s.get("pointer_buttons").is_some_and(|v| v == "0")
            })
        },
        T,
        "tiled swap applied after worker recovery",
    );
    sess.wait_output_raw(
        epoch + 1,
        &frame(&parse_wm_layout(&recovered_swap).unwrap()),
        T,
        "post-recovery swapped tiled scene",
    );
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_pointer_nested_dwindle_resize_is_axis_bounded_and_recovers() {
    const COL_A: [u8; 4] = [0x11, 0x22, 0x33, 0xFF];
    const COL_B: [u8; 4] = [0x44, 0x55, 0x66, 0xFF];
    const COL_C: [u8; 4] = [0x77, 0x88, 0x99, 0xFF];
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(
        &mut adapter,
        1,
        &[
            "cfg general.gaps_in 5",
            "cfg general.gaps_out 10",
            "cfg general.border_size 2",
            "cfg general.resize_on_border true",
            "cfg general.extend_border_grab_area 8",
            "cfg binds.drag_threshold 8",
            "rec 64 1019 native window_drag mouse",
            "rec 64 1020 native window_resize mouse",
        ],
    );
    assert!(ok.starts_with("ok install token=1"), "install: {ok}");
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    let mut c = WmFixtureClient::connect(&sess.socket_path, false).expect("connect c");
    a.commit_solid(COL_A, 320, 240, T).expect("a frame");
    b.commit_solid(COL_B, 320, 240, T).expect("b frame");
    c.commit_solid(COL_C, 320, 240, T).expect("c frame");
    let geom_map = |status: &BTreeMap<String, String>| -> BTreeMap<String, (i32, i32, u32, u32)> {
        parse_wm_layout(status)
            .expect("parse nested layout")
            .into_iter()
            .filter(|e| e.visible)
            .map(|e| (e.key(), (e.x, e.y, e.tile_w, e.tile_h)))
            .collect()
    };
    let initial_status = sess.wait_status(
        |s| parse_wm_layout(s).is_ok_and(|l| l.len() == 3 && l.iter().all(|e| e.visible)),
        T,
        "three tiled nested clients",
    );
    let initial_geom = geom_map(&initial_status);
    let layout = parse_wm_layout(&initial_status).expect("initial layout");
    let mut visible: Vec<WmLayoutEntry> = layout.into_iter().filter(|e| e.visible).collect();
    visible.sort_by_key(|e| (e.x, e.y));
    let left = visible[0].clone();
    let mut right: Vec<WmLayoutEntry> = visible
        .iter()
        .filter(|e| e.key() != left.key())
        .cloned()
        .collect();
    right.sort_by_key(|e| e.y);
    let top = right[0].clone();
    let bottom = right[1].clone();
    assert!(left.tile_h > top.tile_h && left.tile_h > bottom.tile_h);
    assert_eq!(top.x, bottom.x);
    assert!(top.y + (top.tile_h as i32) < bottom.y);
    let a_key = left.key();
    let b_key = top.key();
    let c_key = bottom.key();
    let (ax, ay, aw, ah) = initial_geom[&a_key];
    let (bx, by, bw, bh) = initial_geom[&b_key];
    let (cx, cy, cw, ch) = initial_geom[&c_key];
    let pointer = |sess: &SessionProc, line: &str| {
        let out = sess.ctl(line);
        assert!(out.starts_with("ok"), "{line}: {out}");
    };
    let wait_geom =
        |sess: &SessionProc, expected: &BTreeMap<String, (i32, i32, u32, u32)>, what: &str| {
            let expected = expected.clone();
            sess.wait_status(move |s| geom_map(s) == expected, T, what);
        };

    // Horizontal binding drag over the left tile: dominant-x latches the root
    // horizontal split only; the nested vertical split heights stay exact.
    synth_modifiers(&sess, MOD_SUPER);
    let hx = ax + aw as i32 / 2;
    let hy = ay + ah as i32 / 2;
    pointer(&sess, &format!("synthetic-pointer-move {hx} {hy}"));
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", hx + 5, hy + 2),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", hx + 15, hy + 4),
    );
    assert_eq!(geom_map(&sess.status()), initial_geom);
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", hx + 35, hy + 6),
    );
    let h_resized = sess.wait_status(
        |s| {
            let g = geom_map(s);
            g.get(&a_key)
                .is_some_and(|v| v.0 == ax && v.1 == ay && v.2 > aw && v.3 == ah)
                && g.get(&b_key)
                    .is_some_and(|v| v.0 > bx && v.1 == by && v.2 < bw && v.3 == bh)
                && g.get(&c_key)
                    .is_some_and(|v| v.0 > cx && v.1 == cy && v.2 < cw && v.3 == ch)
        },
        T,
        "horizontal nested binding resize adjusts only horizontal split",
    );
    pointer(&sess, "synthetic-pointer-button 273 released");
    let h_geom = geom_map(&h_resized);
    let (rax, ray, raw, rah) = h_geom[&a_key];
    let rx = rax + raw as i32 / 2;
    let ry = ray + rah as i32 / 2;
    pointer(&sess, &format!("synthetic-pointer-move {rx} {ry}"));
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", rx - 5, ry - 2),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", rx - 15, ry - 4),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", rx - 35, ry - 6),
    );
    pointer(&sess, "synthetic-pointer-button 273 released");
    wait_geom(&sess, &initial_geom, "horizontal nested resize restored");

    // Vertical binding drag over the bottom-right tile: dominant-y adjusts only
    // the nested vertical split; the left tile geometry is unchanged.
    let vx = cx + cw as i32 / 2;
    let vy = cy + ch as i32 / 2;
    pointer(&sess, &format!("synthetic-pointer-move {vx} {vy}"));
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 2, vy + 5),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 3, vy + 15),
    );
    assert_eq!(geom_map(&sess.status()), initial_geom);
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 4, vy + 35),
    );
    let v_resized = sess.wait_status(
        |s| {
            let g = geom_map(s);
            g.get(&a_key).is_some_and(|v| *v == (ax, ay, aw, ah))
                && g.get(&b_key)
                    .is_some_and(|v| v.0 == bx && v.1 == by && v.2 == bw && v.3 > bh)
                && g.get(&c_key)
                    .is_some_and(|v| v.0 == cx && v.1 > cy && v.2 == cw && v.3 < ch)
        },
        T,
        "vertical nested binding resize adjusts only vertical split",
    );
    pointer(&sess, "synthetic-pointer-button 273 released");
    let v_geom = geom_map(&v_resized);
    let (_, rcy, rcw, rch) = v_geom[&c_key];
    let rvx = cx + rcw as i32 / 2;
    let rvy = rcy + rch as i32 / 2;
    pointer(&sess, &format!("synthetic-pointer-move {rvx} {rvy}"));
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", rvx + 2, rvy - 5),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", rvx + 3, rvy - 15),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", rvx + 4, rvy - 35),
    );
    pointer(&sess, "synthetic-pointer-button 273 released");
    wait_geom(&sess, &initial_geom, "vertical nested resize restored");

    // Border-only left edge of the left tile: actual outside-left edge latches
    // horizontal only; vertical jitter cannot touch the nested vertical split.
    synth_modifiers(&sess, 0);
    let press_x = ax - 2 - 3;
    let press_y = ay + ah as i32 / 2;
    pointer(
        &sess,
        &format!("synthetic-pointer-move {press_x} {press_y}"),
    );
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", press_x + 5, press_y + 4),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", press_x + 15, press_y + 5),
    );
    assert_eq!(geom_map(&sess.status()), initial_geom);
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", press_x + 35, press_y + 6),
    );
    sess.wait_status(
        |s| {
            let g = geom_map(s);
            g.get(&a_key)
                .is_some_and(|v| v.0 == ax && v.1 == ay && v.2 > aw && v.3 == ah)
                && g.get(&b_key)
                    .is_some_and(|v| v.0 > bx && v.1 == by && v.2 < bw && v.3 == bh)
                && g.get(&c_key)
                    .is_some_and(|v| v.0 > cx && v.1 == cy && v.2 < cw && v.3 == ch)
        },
        T,
        "border horizontal nested resize changes only horizontal split",
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", press_x + 15, press_y + 5),
    );
    wait_geom(
        &sess,
        &initial_geom,
        "border horizontal nested resize restored",
    );
    pointer(&sess, "synthetic-pointer-button 273 released");

    // Border-only bottom edge of the bottom-right tile: actual outside-bottom
    // edge latches vertical only; horizontal jitter cannot touch the root split.
    let press_x = cx + cw as i32 / 2;
    let press_y = cy + ch as i32 + 2 + 3;
    pointer(
        &sess,
        &format!("synthetic-pointer-move {press_x} {press_y}"),
    );
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", press_x + 3, press_y - 5),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", press_x + 4, press_y - 15),
    );
    assert_eq!(geom_map(&sess.status()), initial_geom);
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", press_x + 5, press_y - 35),
    );
    sess.wait_status(
        |s| {
            let g = geom_map(s);
            g.get(&a_key).is_some_and(|v| *v == (ax, ay, aw, ah))
                && g.get(&b_key)
                    .is_some_and(|v| v.0 == bx && v.1 == by && v.2 == bw && v.3 < bh)
                && g.get(&c_key)
                    .is_some_and(|v| v.0 == cx && v.1 < cy && v.2 == cw && v.3 > ch)
        },
        T,
        "border vertical nested resize changes only vertical split",
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", press_x + 4, press_y - 15),
    );
    wait_geom(
        &sess,
        &initial_geom,
        "border vertical nested resize restored",
    );
    pointer(&sess, "synthetic-pointer-button 273 released");

    // Lock during a nested vertical resize cancels further motion at the last
    // committed geometry and never leaks a held button; unlock restores input.
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, &format!("synthetic-pointer-move {vx} {vy}"));
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 2, vy + 5),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 3, vy + 15),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 4, vy + 35),
    );
    let locked_mid = sess.wait_status(
        |s| geom_map(s) != initial_geom,
        T,
        "nested vertical resize before lock",
    );
    let locked_mid_geom = geom_map(&locked_mid);
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "locked during nested resize",
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 4, vy + 60),
    );
    pointer(&sess, "synthetic-pointer-button 273 released");
    synth_modifiers(&sess, 0);
    sess.wait_status(
        |s| s.get("pointer_buttons").is_some_and(|v| v == "0"),
        T,
        "lock cancelled nested resize button",
    );
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after nested resize",
    );
    wait_geom(
        &sess,
        &locked_mid_geom,
        "nested resize preserved across lock",
    );
    synth_modifiers(&sess, MOD_SUPER);
    let (_, lcy, lcw, lch) = locked_mid_geom[&c_key];
    let lvx = cx + lcw as i32 / 2;
    let lvy = lcy + lch as i32 / 2;
    pointer(&sess, &format!("synthetic-pointer-move {lvx} {lvy}"));
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", lvx + 2, lvy - 5),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", lvx + 3, lvy - 15),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", lvx + 4, lvy - 35),
    );
    pointer(&sess, "synthetic-pointer-button 273 released");
    wait_geom(&sess, &initial_geom, "nested resize restored after lock");

    // Worker SIGKILL during a nested vertical resize preserves committed
    // geometry and the active interaction, which keeps resizing after recovery.
    pointer(&sess, &format!("synthetic-pointer-move {vx} {vy}"));
    pointer(&sess, "synthetic-pointer-button 273 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 2, vy + 5),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 3, vy + 15),
    );
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 4, vy + 35),
    );
    let pre_kill = sess.wait_status(
        |s| geom_map(s) != initial_geom,
        T,
        "nested resize before worker kill",
    );
    let pre_kill_geom = geom_map(&pre_kill);
    let epoch = pre_kill["epoch"].parse::<u64>().expect("epoch");
    let pid = pre_kill["worker_pid"].clone();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_epoch_running(epoch + 1, T);
    assert_ne!(recovered["worker_pid"], pid);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("pointer_buttons").is_some_and(|v| v == "1")
        },
        T,
        "worker recovered during nested resize",
    );
    assert_eq!(geom_map(&sess.status()), pre_kill_geom);
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", vx + 5, vy + 50),
    );
    let continued = sess.wait_status(
        |s| s.get("pointer_buttons").is_some_and(|v| v == "1") && geom_map(s) != pre_kill_geom,
        T,
        "nested resize continues after worker recovery",
    );
    let continued_geom = geom_map(&continued);
    pointer(&sess, "synthetic-pointer-button 273 released");
    synth_modifiers(&sess, 0);
    sess.wait_status(
        |s| s.get("pointer_buttons").is_some_and(|v| v == "0"),
        T,
        "nested resize release after recovery",
    );
    assert_eq!(geom_map(&sess.status()), continued_geom);

    // Topmost drop-target enforcement: tiled A dragged onto floating C that
    // overlaps tiled B must not see through C to split with B; an exposed
    // tiled B remains a valid target.
    synth_modifiers(&sess, 0);
    let c_id = state_window_id(&sess.ctl("omarchy-state"), &c_key);
    assert!(sess
        .ctl(&format!("omarchy-toggle-float {c_id}"))
        .starts_with("ok"));
    let float_status = sess.wait_status(
        |s| {
            let g = geom_map(s);
            g.get(&c_key)
                .is_some_and(|v| v.0 == 53 && v.1 == 40 && v.2 == 213 && v.3 == 160)
                && g.get(&b_key)
                    .is_some_and(|v| v.0 == 167 && v.1 == 12 && v.2 == 141 && v.3 == 216)
        },
        T,
        "C floating over tiled B",
    );
    let float_geom = geom_map(&float_status);
    let a_rect = float_geom[&a_key];
    let b_rect = float_geom[&b_key];
    let c_rect = float_geom[&c_key];
    let contains = |rect: (i32, i32, u32, u32), p: (i32, i32)| {
        p.0 >= rect.0
            && p.1 >= rect.1
            && p.0 < rect.0 + rect.2 as i32
            && p.1 < rect.1 + rect.3 as i32
    };
    let start = (a_rect.0 + 8, a_rect.1 + a_rect.3 as i32 / 2);
    let overlap = (200, 80);
    let exposed_b = (285, 40);
    assert!(contains(a_rect, start) && !contains(c_rect, start));
    assert!(contains(b_rect, overlap) && contains(c_rect, overlap));
    assert!(contains(b_rect, exposed_b) && !contains(c_rect, exposed_b));
    synth_modifiers(&sess, MOD_SUPER);
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", start.0, start.1),
    );
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", overlap.0, overlap.1),
    );
    pointer(&sess, "synthetic-pointer-button 272 released");
    sess.wait_status(
        |s| s.get("pointer_buttons").is_some_and(|v| v == "0"),
        T,
        "floating drop target release clears button",
    );
    assert_eq!(geom_map(&sess.status()), float_geom);
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", start.0, start.1),
    );
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(
        &sess,
        &format!("synthetic-pointer-move {} {}", exposed_b.0, exposed_b.1),
    );
    pointer(&sess, "synthetic-pointer-button 272 released");
    synth_modifiers(&sess, 0);
    let mut expected_swap = float_geom.clone();
    expected_swap.insert(a_key.clone(), b_rect);
    expected_swap.insert(b_key.clone(), a_rect);
    let swapped = sess.wait_status(
        |s| s.get("pointer_buttons").is_some_and(|v| v == "0") && geom_map(s) == expected_swap,
        T,
        "tiled B drop splits A after B while floating C stays",
    );
    assert_eq!(geom_map(&swapped), expected_swap);

    // Three-window split drop: unfloat C so all three tiles are in the tree
    // (B left, A top-right, C bottom-right, focus A), then drag B onto the
    // right half of A. The pinned Hyprland-compatible drop splits A's target
    // box instead of swapping: A/B become top-left/top-right, C spans the
    // bottom row, order becomes A,B,C and focus follows dragged B.
    assert!(sess
        .ctl(&format!("omarchy-toggle-float {c_id}"))
        .starts_with("ok"));
    sess.wait_status(
        |s| {
            let g = geom_map(s);
            g.get(&b_key).is_some_and(|v| *v == (12, 12, 141, 216))
                && g.get(&a_key).is_some_and(|v| *v == (167, 12, 141, 101))
                && g.get(&c_key).is_some_and(|v| *v == (167, 127, 141, 101))
        },
        T,
        "three tiled windows before split drop",
    );
    synth_modifiers(&sess, MOD_SUPER);
    pointer(&sess, "synthetic-pointer-move 80 120");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 280 60");
    pointer(&sess, "synthetic-pointer-button 272 released");
    let split_h = sess.wait_status(
        |s| {
            let g = geom_map(s);
            g.get(&a_key).is_some_and(|v| *v == (12, 12, 141, 101))
                && g.get(&b_key).is_some_and(|v| *v == (167, 12, 141, 101))
                && g.get(&c_key).is_some_and(|v| *v == (12, 127, 296, 101))
                && parse_wm_layout(s).is_ok_and(|l| l.iter().any(|e| e.key() == b_key && e.focused))
        },
        T,
        "horizontal split drop of three tiled windows",
    );
    assert_eq!(split_h["pointer_buttons"], "0");
    // Drag C onto the top half of A: after removing C the target A box is
    // taller than wide, so the drop creates a vertical split in the left
    // column (C top, A bottom) with B spanning the right column.
    pointer(&sess, "synthetic-pointer-move 160 180");
    pointer(&sess, "synthetic-pointer-button 272 pressed");
    pointer(&sess, "synthetic-pointer-move 80 50");
    pointer(&sess, "synthetic-pointer-button 272 released");
    synth_modifiers(&sess, 0);
    let split_v = sess.wait_status(
        |s| {
            let g = geom_map(s);
            g.get(&c_key).is_some_and(|v| *v == (12, 12, 141, 101))
                && g.get(&a_key).is_some_and(|v| *v == (12, 127, 141, 101))
                && g.get(&b_key).is_some_and(|v| *v == (167, 12, 141, 216))
                && parse_wm_layout(s).is_ok_and(|l| l.iter().any(|e| e.key() == c_key && e.focused))
        },
        T,
        "vertical split drop of three tiled windows",
    );
    assert_eq!(split_v["pointer_buttons"], "0");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn adapter_config_install_rejected_deferred_under_backpressure_then_commits_atomically() {
    let mut sess = SessionProc::launch_wm(10000, 3000, Some("recv_pause"));
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    let color = [0x10, 0x20, 0x30, 0xFF];
    for _ in 0..64 {
        a.begin_solid(color, 320, 240).expect("backpressure commit");
    }
    let full = sess.wait_status(
        |s| s.get("in_flight").is_some_and(|v| v == "64"),
        T,
        "in-flight budget full",
    );
    assert_eq!(full["pending_callbacks"], "64");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "recv_pause marker missing");
    let lines = [
        "cfg general.layout dwindle",
        "cfg general.gaps_in 5",
        "cfg general.gaps_out 10",
        "cfg general.border_size 2",
        "cfg general.col.active_border.colors.1 rgba(33ccffee)",
        "cfg general.col.inactive_border rgba(595959aa)",
        "rec 64 28 native focus_next",
    ];
    assert_eq!(
        install_records(&mut client, 1, &lines),
        "err install token=1 reason=deferred\n"
    );
    let st = sess.status();
    assert_eq!(st["bindings_installed"], "0");
    assert_eq!(st["bindings_generation"], "0");
    assert_eq!(st["bindings_records"], "0");
    assert_eq!(st["adapter_installs_ok"], "0");
    assert_eq!(st["adapter_installs_rejected"], "1");
    assert_eq!(st["wm_gaps_in"], "0");
    assert_eq!(st["wm_border_size"], "0");
    assert_eq!(st["wm_tx_pending"], "0");
    assert_eq!(st["in_flight"], "64");

    sess.release_fault();
    let drained = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "backpressure drained",
    );
    assert_eq!(drained["bindings_installed"], "0");
    assert_eq!(drained["wm_gaps_in"], "0");
    assert_eq!(drained["wm_border_size"], "0");
    let layout = parse_wm_layout(&drained).expect("drained layout");
    assert_eq!(layout.len(), 1);
    assert_eq!(
        (layout[0].x, layout[0].y, layout[0].tile_w, layout[0].tile_h),
        (0, 0, 320, 240)
    );
    let unbordered = expected_solid_scene_with_borders(&[(
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color,
        },
        None,
    )]);
    sess.wait_output_raw(1, &unbordered, T, "drained unbordered frame");

    assert_eq!(
        install_records(&mut client, 2, &lines),
        "ok install token=2 gen=1 records=1 native=1 aliases=0 defaults=0\n"
    );
    let applied = sess.wait_status(
        |s| {
            s.get("wm_gaps_in").is_some_and(|v| v == "5")
                && s.get("bindings_installed").is_some_and(|v| v == "1")
                && parse_wm_layout(s).is_ok_and(|l| {
                    l.len() == 1
                        && l[0].x == 12
                        && l[0].y == 12
                        && l[0].tile_w == 296
                        && l[0].tile_h == 216
                })
        },
        T,
        "atomic config and binding commit after drain",
    );
    assert_eq!(applied["wm_gaps_out"], "10");
    assert_eq!(applied["wm_border_size"], "2");
    assert_eq!(applied["bindings_generation"], "1");
    assert_eq!(applied["bindings_records"], "1");
    assert_eq!(applied["bindings_native"], "1");
    assert_eq!(applied["bindings_aliases"], "0");
    assert_eq!(applied["adapter_installs_ok"], "1");
    assert_eq!(applied["adapter_installs_rejected"], "1");
    let bordered = expected_solid_scene_with_borders(&[(
        SolidLayer {
            x: 12,
            y: 12,
            tile_w: 296,
            tile_h: 216,
            src_w: 320,
            src_h: 240,
            color,
        },
        Some((2, 0x33ccff)),
    )]);
    sess.wait_output_raw(1, &bordered, T, "post-drain bordered pixels");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
static NEXT_TMP: AtomicU64 = AtomicU64::new(1);

#[cfg(feature = "lab-hooks")]
fn wait_file_contains(path: &std::path::Path, needle: &str, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let text = fs::read_to_string(path).unwrap_or_default();
        if text.contains(needle) {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for {what}; log={text:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(feature = "lab-hooks")]
fn test_socket_read_line(reader: &mut BufReader<UnixStream>) -> String {
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("socket read: {e}"))
        .expect("read adapter line");
    line
}

#[cfg(feature = "lab-hooks")]
fn wait_install_request(reader: &mut BufReader<UnixStream>, token: u64) -> String {
    let header = test_socket_read_line(reader);
    let fields: Vec<&str> = header.split_whitespace().collect();
    assert_eq!(
        fields.first().copied(),
        Some("install"),
        "header={header:?}"
    );
    assert_eq!(fields.get(1).and_then(|v| v.parse().ok()), Some(token));
    let count: usize = fields[2].parse().expect("install count");
    let mut alias = String::new();
    for _ in 0..count {
        let line = test_socket_read_line(reader);
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.get(3).copied() == Some("alias") {
            alias = parts[4].to_string();
        }
    }
    assert_eq!(test_socket_read_line(reader).trim(), format!("end {token}"));
    assert!(!alias.is_empty(), "adapter install had no alias");
    alias
}

#[cfg(feature = "lab-hooks")]
#[test]
fn real_adapter_fails_closed_on_lost_delayed_and_mismatched_install_acks() {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!(
        "pikes-adapter-ack-{}-{}",
        std::process::id(),
        NEXT_TMP.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .expect("temp dir");
    let socket_path = dir.join("adapter.sock");
    let listener = UnixListener::bind(&socket_path).expect("bind fake authority");
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    // The adapter forwards launches to the session authority; this fake
    // authority exposes the minimal generic session-exec/session-env control
    // socket so dispatch behavior can be tested without a full session.
    let ctl_listener = UnixListener::bind(dir.join("ctl.sock")).expect("bind fake ctl");
    ctl_listener
        .set_nonblocking(true)
        .expect("nonblocking fake ctl");
    let stop_fake_ctl = Arc::new(AtomicBool::new(false));
    let stop_flag = stop_fake_ctl.clone();
    let fake_ctl = thread::spawn(move || {
        let mut seq = 1u32;
        while !stop_flag.load(Ordering::Relaxed) {
            match ctl_listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 1024];
                    loop {
                        match stream.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&chunk[..n]);
                                if buf.contains(&b'\n') {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let line = String::from_utf8_lossy(&buf);
                    let line = line.trim();
                    let response = if let Some(rest) = line.strip_prefix("session-exec ") {
                        let hex = rest.split_whitespace().next().unwrap_or("");
                        let bytes: Vec<u8> = (0..hex.len() / 2)
                            .filter_map(|index| {
                                u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()
                            })
                            .collect();
                        if let Ok(command) = String::from_utf8(bytes) {
                            let _ = Command::new("sh").arg("-c").arg(command).status();
                            let reply = format!("ok exec pid={seq}\n");
                            seq += 1;
                            reply
                        } else {
                            "err exec invalid\n".to_string()
                        }
                    } else if line.starts_with("session-env ") {
                        "ok env\n".to_string()
                    } else {
                        "err unknown\n".to_string()
                    };
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(1));
                }
                Err(_) => break,
            }
        }
    });
    let config_path = dir.join("hyprland.lua");
    let proof_path = dir.join("proof.txt");
    let proof = proof_path.to_string_lossy().replace('\'', "'\\''");
    let cmd_a = format!("echo A >> '{proof}'");
    let cmd_b = format!("echo B >> '{proof}'");
    let cmd_c = format!("echo C >> '{proof}'");
    fs::write(&config_path, &cmd_a).expect("config A");
    let fake_lua = dir.join("fake-lua.sh");
    let fake_lua_text = "#!/bin/sh\n\
cfg=$(cat \"$2\")\n\
printf 'shim_version\\t1\\nlua_version\\tLua 5.5.1 fake\\nconfig\\t%s\\nstatus\\tok\\nrecords\\t2\\nbind_calls\\t2\\nbind\\tSUPER + RETURN\\tRun\\texec\\t%s\\tdescription\\nbind\\tSUPER + LEFT\\tFocus\\tnative\\tfocus_prev\\tdescription\\n' \"$2\" \"$cfg\" > \"$3\"\n";
    fs::write(&fake_lua, fake_lua_text).expect("fake lua");
    fs::set_permissions(&fake_lua, fs::Permissions::from_mode(0o755)).expect("fake lua chmod");
    let log_path = dir.join("adapter.log");
    let work_dir = dir.join("work");
    let mut child: Child = Command::new(env!("CARGO_BIN_EXE_pikes-compat-lua"))
        .arg("--runtime-dir")
        .arg(&dir)
        .arg("--config")
        .arg(&config_path)
        .arg("--home")
        .arg(&dir)
        .arg("--lua")
        .arg(&fake_lua)
        .arg("--log")
        .arg(&log_path)
        .arg("--work-dir")
        .arg(&work_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn adapter");
    let deadline = Instant::now() + Duration::from_secs(5);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            Err(e) => panic!("accept adapter: {e}"),
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("write timeout");
    let mut writer = stream.try_clone().expect("clone socket");
    let mut reader = BufReader::new(stream);
    assert_eq!(test_socket_read_line(&mut reader), "hello 5\n");
    writer.write_all(b"ok hello\n").expect("hello ack");
    let alias1 = wait_install_request(&mut reader, 1);
    // Lost ack: dispatch must fail closed with an explicit reason and never
    // execute the old command.
    writer
        .write_all(format!("dispatch {alias1}\n").as_bytes())
        .expect("dispatch uncertain");
    wait_file_contains(
        &log_path,
        "event dispatch_dropped reason=uncertain_generation",
        "uncertain dispatch drop",
    );
    assert!(!proof_path.exists(), "lost-ack dispatch must not execute");
    // Mismatched token ack is ignored while uncertainty remains.
    writer
        .write_all(b"ok install token=999 gen=1 records=2 native=1 aliases=1 defaults=0\n")
        .expect("mismatched ack");
    wait_file_contains(
        &log_path,
        "event install_response_stale token=999 expected=1",
        "mismatched ack ignored",
    );
    writer
        .write_all(format!("dispatch {alias1}\n").as_bytes())
        .expect("dispatch uncertain 2");
    thread::sleep(Duration::from_millis(50));
    assert!(!proof_path.exists(), "mismatched ack must not install");
    // Matching ack commits generation 1; external dispatch now works.
    writer
        .write_all(b"ok install token=1 gen=1 records=2 native=1 aliases=1 defaults=0\n")
        .expect("matching ack");
    wait_file_contains(
        &log_path,
        "event install_ok reload=0 gen=1 records=2 native=1 aliases=1 skipped=0 duplicate_shadows=0 globals=0 token=1",
        "initial ack commit",
    );
    writer
        .write_all(format!("dispatch {alias1}\n").as_bytes())
        .expect("dispatch A");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !fs::read_to_string(&proof_path)
        .unwrap_or_default()
        .contains('A')
    {
        assert!(Instant::now() < deadline, "command A did not run");
        thread::sleep(Duration::from_millis(5));
    }
    // Reload: new generation aliases differ and are withheld ack (lost ack).
    fs::write(&config_path, &cmd_b).expect("config B");
    let mut stdin = child.stdin.take().expect("adapter stdin");
    stdin.write_all(b"reload\n").expect("reload command");
    stdin.flush().expect("flush reload");
    let alias2 = wait_install_request(&mut reader, 2);
    assert_ne!(alias1, alias2, "aliases must never be reused");
    writer
        .write_all(b"ok stage token=2 records=2 native=1 aliases=1 defaults=0\n")
        .expect("stage reload");
    assert_eq!(test_socket_read_line(&mut reader), "activate 2\n");
    // Old and new aliases both fail closed while generation 2 is uncertain.
    writer
        .write_all(format!("dispatch {alias1}\ndispatch {alias2}\n").as_bytes())
        .expect("dispatch during lost reload ack");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        fs::read_to_string(&proof_path)
            .unwrap_or_default()
            .matches('B')
            .count(),
        0,
        "uncertain reload must not execute B"
    );
    assert_eq!(
        fs::read_to_string(&proof_path)
            .unwrap_or_default()
            .matches('A')
            .count(),
        1,
        "old alias must not re-execute during uncertainty"
    );
    // Delayed ack from the old generation is ignored; still fail closed.
    writer
        .write_all(b"ok install token=1 gen=1 records=2 native=1 aliases=1 defaults=0\n")
        .expect("delayed old ack");
    wait_file_contains(
        &log_path,
        "event install_response_duplicate token=1",
        "delayed old ack ignored",
    );
    writer
        .write_all(format!("dispatch {alias1}\n").as_bytes())
        .expect("dispatch old while uncertain");
    thread::sleep(Duration::from_millis(50));
    assert_eq!(
        fs::read_to_string(&proof_path)
            .unwrap_or_default()
            .matches('A')
            .count(),
        1,
        "old alias still disabled while uncertain"
    );
    // Matching generation-2 ack commits; old alias is unknown, new alias runs B.
    writer
        .write_all(b"ok install token=2 gen=2 records=2 native=1 aliases=1 defaults=0\n")
        .expect("gen2 ack");
    wait_file_contains(
        &log_path,
        "event install_ok reload=1 gen=2 records=2 native=1 aliases=1 skipped=0 duplicate_shadows=0 globals=0 token=2",
        "gen2 commit",
    );
    assert_eq!(test_socket_read_line(&mut reader), "active 2 0\n");
    writer
        .write_all(format!("dispatch {alias1}\ndispatch {alias2}\n").as_bytes())
        .expect("dispatch old and new after gen2");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let text = fs::read_to_string(&proof_path).unwrap_or_default();
        if text.matches('B').count() >= 1 {
            break;
        }
        assert!(Instant::now() < deadline, "command B did not run: {text}");
        thread::sleep(Duration::from_millis(5));
    }
    wait_file_contains(
        &log_path,
        "event dispatch_dropped reason=unknown_alias",
        "old alias unknown after reload",
    );
    assert_eq!(
        fs::read_to_string(&proof_path)
            .unwrap_or_default()
            .matches('A')
            .count(),
        1,
        "old alias must never resolve to a reloaded command"
    );
    // Interrupted/rejected third reload: matching error retains gen-2 map.
    fs::write(&config_path, &cmd_c).expect("config C");
    stdin.write_all(b"reload\n").expect("reload 3");
    stdin.flush().expect("flush reload 3");
    let alias3 = wait_install_request(&mut reader, 3);
    assert_ne!(alias2, alias3);
    writer
        .write_all(b"ok stage token=3 records=2 native=1 aliases=1 defaults=0\n")
        .expect("stage third reload");
    assert_eq!(test_socket_read_line(&mut reader), "activate 3\n");
    writer
        .write_all(b"err install token=3 reason=invalid_alias\n")
        .expect("reject third reload");
    wait_file_contains(
        &log_path,
        "event install_rejected token=3 reason=invalid_alias uncertain=0",
        "third reload rejected",
    );
    wait_file_contains(
        &log_path,
        "event reload_error reason=invalid_alias",
        "third reload error",
    );
    writer
        .write_all(format!("dispatch {alias2}\n").as_bytes())
        .expect("dispatch gen2 after rejection");
    let deadline = Instant::now() + Duration::from_secs(5);
    while fs::read_to_string(&proof_path)
        .unwrap_or_default()
        .matches('B')
        .count()
        < 2
    {
        assert!(
            Instant::now() < deadline,
            "retained gen2 alias did not run B"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        fs::read_to_string(&proof_path)
            .unwrap_or_default()
            .matches('C')
            .count(),
        0
    );
    // Duplicate ack of committed gen 2 is ignored and does not disturb state.
    writer
        .write_all(b"ok install token=2 gen=2 records=2 native=1 aliases=1 defaults=0\n")
        .expect("duplicate ack");
    wait_file_contains(
        &log_path,
        "event install_response_duplicate token=2",
        "duplicate committed ack ignored",
    );
    stdin.write_all(b"quit\n").expect("quit adapter");
    stdin.flush().expect("flush quit");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("adapter did not exit on quit");
            }
        }
    }
    stop_fake_ctl.store(true, Ordering::Relaxed);
    let _ = fake_ctl.join();
    let _ = fs::remove_dir_all(&dir);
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
        &["rec 64 28 alias c1-1", "rec 64 3 native workspace:1"],
    );
    assert!(ok.starts_with("ok install token=1 gen=1"));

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
    assert_eq!(client.recv(), "dispatch c1-1\n");
    let status = sess.wait_status(
        |s| s.get("adapter_dispatch_queued") == Some(&"1".to_string()),
        T,
        "alias dispatch after unlock",
    );
    assert_eq!(status["bindings_installed"], "1");
    assert_eq!(status["bindings_generation"], "1");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn configured_binding_table_replaces_defaults_atomically_and_unbound_chords_pass_through() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client
        .commit_solid([0x10, 0x20, 0x30, 0xFF], 320, 240, T)
        .expect("client commit");
    sess.wait_status(
        |s| s.get("wm_windows") == Some(&"1".to_string()),
        T,
        "client mapped",
    );
    let initial = sess.status();
    assert_eq!(initial["bindings_installed"], "0");
    assert_eq!(initial["bindings_mode"], "default");
    assert_eq!(initial["bindings_defaults_active"], "1");

    // Without a configured table the default Alt table is active.
    let (press, release) = shortcut(&sess, MOD_ALT, 3);
    assert!(press.contains("consumed") && release.contains("consumed"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "default Alt+2 switched workspace",
    );
    let (press, release) = shortcut(&sess, MOD_ALT, 2);
    assert!(press.contains("consumed") && release.contains("consumed"));
    let status = sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "default Alt+1 returned workspace",
    );
    assert_eq!(status["bindings_defaults_active"], "1");

    // Installing a validated configured table atomically disables defaults.
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(
        &mut adapter,
        1,
        &[
            "rec 64 2 native workspace:0",
            "rec 64 3 native workspace:1",
            "rec 64 28 alias c-replace-1",
        ],
    );
    assert!(
        ok.starts_with("ok install token=1 gen=1 records=3 native=2 aliases=1 defaults=0"),
        "configured install: {ok}"
    );
    let status = sess.wait_status(
        |s| s.get("bindings_generation") == Some(&"1".to_string()),
        T,
        "configured table installed",
    );
    assert_eq!(status["bindings_mode"], "configured");
    assert_eq!(status["bindings_defaults_active"], "0");

    // An unbound default-style chord reaches the focused client instead of
    // being intercepted by the replaced default table.
    let before = client.key_events().len();
    let (press, release) = shortcut(&sess, MOD_ALT, 3);
    assert!(
        !press.contains("consumed"),
        "unbound chord consumed: {press}"
    );
    assert!(
        press.contains("applied") || press.contains("no-focus"),
        "unbound chord not delivered: {press}"
    );
    assert!(!release.contains("consumed"));
    client
        .wait_key_count(before + 2, T)
        .expect("focused client receives unbound default-style chord");
    assert_eq!(sess.status()["workspace"], "1");

    // Configured native chords execute directly in Rust.
    let (press, release) = shortcut(&sess, MOD_SUPER, 3);
    assert!(press.contains("consumed") && release.contains("consumed"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "configured SUPER+2 switched workspace",
    );
    let (press, _) = shortcut(&sess, MOD_SUPER, 2);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "configured SUPER+1 returned workspace",
    );

    // A failed/rejected transaction retains the previous configured table and
    // does not re-enable defaults.
    let bad = install_records(
        &mut adapter,
        2,
        &["rec 64 30 native focus_next", "rec 64 30 native focus_prev"],
    );
    assert_eq!(bad, "err install token=2 reason=duplicate_chord\n");
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "3");
    assert_eq!(status["bindings_mode"], "configured");
    assert_eq!(status["bindings_defaults_active"], "0");
    let before = client.key_events().len();
    let (press, _) = shortcut(&sess, MOD_ALT, 3);
    assert!(!press.contains("consumed"));
    client
        .wait_key_count(before + 2, T)
        .expect("unbound chord still delivered after rejected install");
    assert_eq!(sess.status()["workspace"], "1");

    // A second valid install atomically replaces the whole table: old chords
    // become unbound/pass-through and only the new chord is intercepted.
    let ok = install_records(&mut adapter, 3, &["rec 64 3 native workspace:1"]);
    assert!(
        ok.starts_with("ok install token=3 gen=2 records=1 native=1 aliases=0 defaults=0"),
        "replacement install: {ok}"
    );
    let status = sess.wait_status(
        |s| s.get("bindings_generation") == Some(&"2".to_string()),
        T,
        "replacement table installed",
    );
    assert_eq!(status["bindings_records"], "1");
    assert_eq!(status["bindings_mode"], "configured");
    assert_eq!(status["bindings_defaults_active"], "0");
    let before = client.key_events().len();
    let (press, _) = shortcut(&sess, MOD_SUPER, 2);
    assert!(!press.contains("consumed"));
    client
        .wait_key_count(before + 2, T)
        .expect("removed configured chord passes through");
    assert_eq!(sess.status()["workspace"], "1");
    let (press, _) = shortcut(&sess, MOD_SUPER, 3);
    assert!(press.contains("consumed"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"2".to_string()),
        T,
        "new configured chord works",
    );
    assert!(sess.ctl("omarchy-workspace 1").starts_with("ok"));
    sess.wait_status(
        |s| s.get("workspace") == Some(&"1".to_string()),
        T,
        "back to workspace 1",
    );

    // Adapter loss keeps the last-known-good configured table and defaults
    // stay disabled.
    adapter.stream.shutdown(Shutdown::Both).expect("shutdown");
    let status = sess.wait_status(
        |s| s.get("adapter_connected") == Some(&"0".to_string()),
        T,
        "adapter disconnected",
    );
    assert_eq!(status["bindings_generation"], "2");
    assert_eq!(status["bindings_records"], "1");
    assert_eq!(status["bindings_mode"], "configured");
    assert_eq!(status["bindings_defaults_active"], "0");
    let before = client.key_events().len();
    let (press, _) = shortcut(&sess, MOD_ALT, 3);
    assert!(!press.contains("consumed"));
    client
        .wait_key_count(before + 2, T)
        .expect("unbound chord delivered after adapter loss");
    assert_eq!(sess.status()["workspace"], "1");
    assert!(sess.ctl("journal").contains("kind=binding_table"));
    sess.quit();
}

#[test]
fn rule_matcher_accepts_pinned_subsets_and_rejects_unsupported_syntax() {
    use rule_match::{full_match, Matcher};
    let terminal = r"(Alacritty|kitty|com\.mitchellh\.ghostty|foot|org\.codeberg\.dnkl\.foot|wezterm|org\.omarchy\..*|TUI\..*)";
    for accepted in [
        "Alacritty",
        "kitty",
        "com.mitchellh.ghostty",
        "foot",
        "org.codeberg.dnkl.foot",
        "wezterm",
        "org.omarchy.btop",
        "org.omarchy.terminal",
        "TUI.float",
    ] {
        assert_eq!(
            full_match(terminal, accepted),
            Ok(true),
            "accept {accepted:?}"
        );
    }
    for rejected in ["footx", "xfoot", "Foot", "", "orgxomarchyfoo", "TUIxfloat"] {
        assert_eq!(
            full_match(terminal, rejected),
            Ok(false),
            "reject {rejected:?}"
        );
    }
    assert_eq!(full_match(r"^foo[0-9]+bar$", "foo123bar"), Ok(true));
    assert_eq!(full_match(r"^foo[0-9]+bar$", "foo123barx"), Ok(false));
    assert_eq!(full_match(r"(?:ab|cd)?e", "e"), Ok(true));
    assert_eq!(full_match(r"(?:ab|cd)?e", "cde"), Ok(true));
    assert_eq!(full_match(r"(?:ab|cd)?e", "ae"), Ok(false));
    assert_eq!(full_match(r"\d+\.\d+", "12.34"), Ok(true));
    assert_eq!(full_match(r"\d+\.\d+", "12.34x"), Ok(false));
    assert_eq!(full_match(r"[^a-c]+", "xyz"), Ok(true));
    assert_eq!(full_match(r"[^a-c]+", "ax"), Ok(false));
    assert_eq!(full_match(r"a\.b", "a.b"), Ok(true));
    assert_eq!(full_match(r"a\.b", "axb"), Ok(false));
    assert_eq!(full_match(r"a*b+c?d", "aaabbccd"), Ok(false));
    assert_eq!(full_match(r"a*b+c?d", "aaabbbcd"), Ok(true));
    assert_eq!(Matcher::compile("a{2}"), Err("unsupported_repeat"));
    assert_eq!(Matcher::compile("(?=a)"), Err("unsupported_group"));
    assert_eq!(Matcher::compile("[a"), Err("unclosed_class"));
    assert_eq!(Matcher::compile(r"\w"), Err("unsupported_escape"));
    assert_eq!(Matcher::compile("("), Err("unclosed_group"));
    assert_eq!(Matcher::compile("a)"), Err("trailing_pattern"));
    assert_eq!(Matcher::compile(&"a".repeat(1025)), Err("pattern_too_long"));
    assert_eq!(
        Matcher::compile(&"a".repeat(513)),
        Err("pattern_too_complex")
    );
    // Bounded work: repeated match output limits and the fixed step budget
    // both stop pathological patterns instead of running unbounded.
    let long = "a".repeat(5000);
    assert_eq!(full_match("a*", &long), Err("match_limit"));
    let branches = format!("{}|a", vec!["b"; 69].join("|"));
    let expensive = format!("({branches})*");
    assert_eq!(full_match(&expensive, &"a".repeat(120)), Err("step_budget"));
    assert_eq!(
        encode_callback_target(7),
        "\u{1}cb:7",
        "callback target marker"
    );
    assert_eq!(decode_callback_target("\u{1}cb:7"), Some(7));
    assert_eq!(decode_callback_target("echo hello"), None);
}

#[test]
fn shim_callback_rules_timers_and_runtime_lines_parse_bounded() {
    let mut text = shim_text(&[
        "bind\tSUPER + A\tselect all\tcallback\t7\t",
        "bind\tSUPER + V\tpaste\tcallback\t8\tnon_consuming",
    ]);
    text.push_str("rule\tfoot\t\t\t+\t+terminal\n");
    text.push_str("rule\t\tfoo.*\t\t\t-tagged\n");
    text.push_str("timer\t9\t50\toneshot\n");
    text.push_str("timer\t10\t60000\trepeat\n");
    let report = parse_shim_output(&text).expect("parse callback shim report");
    assert_eq!(report.raw_binds.len(), 2);
    assert_eq!(report.raw_binds[0].class, "callback");
    assert_eq!(report.raw_binds[0].payload, "7");
    assert_eq!(report.raw_binds[1].options, "non_consuming");
    assert_eq!(
        report.window_rules,
        vec![
            WindowRule {
                name: String::new(),
                enabled: true,
                match_class: "foot".to_string(),
                match_title: String::new(),
                match_initial_title: String::new(),
                match_tag: "+".to_string(),
                match_workspace: String::new(),
                match_modal: None,
                tag: "+terminal".to_string(),
                props: RuleProps::default(),
            },
            WindowRule {
                name: String::new(),
                enabled: true,
                match_class: String::new(),
                match_title: "foo.*".to_string(),
                match_initial_title: String::new(),
                match_tag: String::new(),
                match_workspace: String::new(),
                match_modal: None,
                tag: "-tagged".to_string(),
                props: RuleProps::default(),
            },
        ]
    );
    assert_eq!(
        report.timers,
        vec![
            ShimTimer {
                callback_id: 9,
                timeout_ms: 50,
                repeat: false,
            },
            ShimTimer {
                callback_id: 10,
                timeout_ms: 60000,
                repeat: true,
            },
        ]
    );
    let translation = translate(&report, "cb").expect("translate callbacks");
    assert_eq!(translation.alias_count, 2);
    assert_eq!(translation.native_count, 0);
    assert_eq!(translation.skipped_total, 0);
    assert_eq!(translation.bindings[0].options, 0);
    assert_eq!(translation.bindings[1].options, OPTION_NON_CONSUMING);
    for (index, expected_id) in [(0usize, 7u32), (1, 8)] {
        let WireAction::Alias(alias) = &translation.bindings[index].action else {
            panic!("callback bind did not translate to an alias");
        };
        let command = translation
            .aliases
            .iter()
            .find(|(name, _)| name == alias)
            .map(|(_, command)| command.as_str())
            .expect("callback alias command");
        assert_eq!(decode_callback_target(command), Some(expected_id));
    }

    for (raw, expected) in [
        (
            "bind\tSUPER + V\tpaste\tcallback\t0\t",
            "action_unsupported",
        ),
        (
            "bind\tSUPER + V\tpaste\tcallback\t129\t",
            "action_unsupported",
        ),
        (
            "bind\tSUPER + V\tpaste\tcallback\tabc\t",
            "action_unsupported",
        ),
    ] {
        let report = parse_shim_output(&shim_text(&[raw])).expect("parse bad callback id");
        let translation = translate(&report, "cb").expect("translate skips bad callback id");
        assert_eq!(translation.skipped_total, 1, "{raw}");
        assert_eq!(
            translation.skipped_reasons,
            vec![(expected.to_string(), 1)],
            "{raw}"
        );
    }
    for bad_rule in [
        "rule\tfoot\n",
        "rule\ta\tb\tc\td\n",
        "rule\tfoo\x01\t\t\t\t+tag\n",
    ] {
        let mut malformed = shim_text(&[]);
        malformed.push_str(bad_rule);
        assert!(parse_shim_output(&malformed).is_err(), "{bad_rule:?}");
    }
    for bad_timer in [
        "timer\t0\t50\toneshot\n",
        "timer\t129\t50\toneshot\n",
        "timer\t9\t0\toneshot\n",
        "timer\t9\t60001\toneshot\n",
        "timer\t9\t50\tbogus\n",
        "timer\t9\t50\n",
    ] {
        let mut malformed = shim_text(&[]);
        malformed.push_str(bad_timer);
        assert!(parse_shim_output(&malformed).is_err(), "{bad_timer:?}");
    }
    assert_eq!(
        parse_runtime_action("action key_state 1 4 47 down"),
        Ok(RuntimeAction::KeyState {
            token: 1,
            mods: 4,
            keycode: 47,
            down: true,
        })
    );
    assert_eq!(
        parse_runtime_action("action key_state 12 5 47 up"),
        Ok(RuntimeAction::KeyState {
            token: 12,
            mods: 5,
            keycode: 47,
            down: false,
        })
    );
    assert_eq!(
        parse_runtime_action("action key_state 3 64 30 down"),
        Ok(RuntimeAction::KeyState {
            token: 3,
            mods: 64,
            keycode: 30,
            down: true,
        })
    );
    for bad in [
        "action key_state 0 4 47 down",
        "action key_state 1 0 47 down",
        "action key_state 1 2 47 down",
        "action key_state 1 32 47 down",
        "action key_state 1 4 48 down",
        "action key_state 1 4 47 press",
        "action key_state 1 4 47 down extra",
        "action key_state 1 4",
        "action other 1 4 47 down",
        "key_state 1 4 47 down",
    ] {
        assert!(parse_runtime_action(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        parse_runtime_timer("timer 9 50 oneshot"),
        Ok(ShimTimer {
            callback_id: 9,
            timeout_ms: 50,
            repeat: false,
        })
    );
    assert_eq!(
        parse_runtime_timer("timer 10 250 repeat"),
        Ok(ShimTimer {
            callback_id: 10,
            timeout_ms: 250,
            repeat: true,
        })
    );
    for bad in [
        "timer 0 50 oneshot",
        "timer 129 50 oneshot",
        "timer 9 0 oneshot",
        "timer 9 60001 repeat",
        "timer 9 50 bogus",
        "timer 9 50",
    ] {
        assert!(parse_runtime_timer(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn shim_symbol_translates_closed_universal_paste_action() {
    let text = shim_text(&[
        "bind\tSUPER + A\tSelect all\tcallback\t7\t",
        "symbol\tuniversal_paste\t7",
    ]);
    let report = parse_shim_output(&text).expect("parse symbol shim");
    assert_eq!(report.universal_paste, Some(7));
    let translation = translate(&report, "t1").expect("translate symbol action");
    assert_eq!(translation.aliases.len(), 1);
    assert_eq!(translation.alias_count, 1);
    let action = translation.action.clone().expect("action present");
    assert_eq!(action.alias, "t1-u");
    assert_eq!(action.command, encode_callback_target(7));
    assert_eq!(
        encode_install(7, &translation),
        "install 7 1\nrec 64 30 alias t1-0 - 41 53656c65637420616c6c\naction universal_paste t1-u\nend 7\n"
    );
    let absent = parse_shim_output(&shim_text(&[])).expect("parse no symbol");
    assert!(absent.universal_paste.is_none());
    let translation = translate(&absent, "t1").expect("translate no symbol");
    assert!(translation.action.is_none());
    assert_eq!(encode_install(1, &translation), "install 1 0\nend 1\n");
    let mut bad_report = parse_shim_output(&shim_text(&[])).expect("parse base");
    bad_report.universal_paste = Some(0);
    assert_eq!(
        translate(&bad_report, "t1"),
        Err("invalid_symbol".to_string())
    );
    for (bad, expected) in [
        (
            "symbol\tuniversal_paste\t0\n",
            "symbol callback id out of range",
        ),
        (
            "symbol\tuniversal_paste\t129\n",
            "symbol callback id out of range",
        ),
        (
            "symbol\tuniversal_paste\tabc\n",
            "invalid symbol callback id",
        ),
        (
            "symbol\tuniversal_paste\t7\textra\n",
            "malformed shim symbol record",
        ),
        ("symbol\tuniversal_paste\n", "malformed shim symbol record"),
        ("symbol\tother\t7\n", "unsupported shim symbol"),
        (
            "symbol\tuniversal_paste\t7\nsymbol\tuniversal_paste\t8\n",
            "duplicate shim symbol",
        ),
    ] {
        let mut malformed = shim_text(&[]);
        malformed.push_str(bad);
        assert_eq!(
            parse_shim_output(&malformed).unwrap_err(),
            expected,
            "{bad:?}"
        );
    }
    let oversized = format!("symbol\t{}\t7\n", "a".repeat(600));
    let mut malformed = shim_text(&[]);
    malformed.push_str(&oversized);
    assert_eq!(
        parse_shim_output(&malformed).unwrap_err(),
        "unsupported shim symbol"
    );
}

#[test]
fn alias_book_swaps_and_clears_closed_action_alias_on_matching_ack() {
    let with_action = parse_shim_output(&format!(
        "{}symbol\tuniversal_paste\t9\n",
        shim_text(&["bind\tSUPER + RETURN\tOne\texec\tcmd-one\tdescription"])
    ))
    .expect("parse action shim");
    let without_action = parse_shim_output(&shim_text(&[
        "bind\tSUPER + LEFT\tFocus\tnative\tfocus_prev\tdescription",
    ]))
    .expect("parse no action shim");
    let mut book = AliasBook::new(0xabc);
    let token1 = book.begin_attempt();
    let tx1 = translate(&with_action, &book.alias_prefix(token1)).expect("tx1");
    let action = tx1.action.clone().expect("tx1 action");
    book.mark_sent_with_action(
        token1,
        tx1.bindings.len(),
        tx1.native_count,
        &tx1.aliases,
        tx1.action.clone(),
    );
    assert_eq!(
        book.lookup(&action.alias),
        DispatchLookup::Dropped("uncertain_generation")
    );
    // An ack that omits the action is inconsistent and leaves uncertainty.
    assert_eq!(
        book.resolve_ok_with_action(
            token1,
            1,
            tx1.bindings.len(),
            tx1.native_count,
            tx1.aliases.len(),
            false,
        ),
        AckOutcome::Inconsistent
    );
    assert!(book.is_uncertain());
    assert_eq!(
        book.resolve_ok_with_action(
            token1,
            1,
            tx1.bindings.len(),
            tx1.native_count,
            tx1.aliases.len(),
            true,
        ),
        AckOutcome::Committed { generation: 1 }
    );
    assert_eq!(
        book.lookup(&action.alias),
        DispatchLookup::Ready(action.command.clone())
    );
    // A rejected replacement keeps the last-known-good action mapping.
    let token2 = book.begin_attempt();
    let tx2 = translate(&without_action, &book.alias_prefix(token2)).expect("tx2");
    assert!(tx2.action.is_none());
    book.mark_sent_with_action(
        token2,
        tx2.bindings.len(),
        tx2.native_count,
        &tx2.aliases,
        tx2.action.clone(),
    );
    assert_eq!(book.resolve_err(token2), AckOutcome::Rejected);
    assert_eq!(
        book.lookup(&action.alias),
        DispatchLookup::Ready(action.command.clone())
    );
    assert_eq!(
        book.lookup(&tx1.aliases[0].0),
        DispatchLookup::Ready("cmd-one".to_string())
    );
    // An accepted replacement without the symbol clears the old action.
    let token3 = book.begin_attempt();
    let tx3 = translate(&without_action, &book.alias_prefix(token3)).expect("tx3");
    book.mark_sent_with_action(
        token3,
        tx3.bindings.len(),
        tx3.native_count,
        &tx3.aliases,
        tx3.action.clone(),
    );
    assert_eq!(
        book.resolve_ok_with_action(
            token3,
            3,
            tx3.bindings.len(),
            tx3.native_count,
            tx3.aliases.len(),
            false,
        ),
        AckOutcome::Committed { generation: 3 }
    );
    assert_eq!(
        book.lookup(&action.alias),
        DispatchLookup::Dropped("unknown_alias")
    );
    // Lost acknowledgement keeps both aliases fail-closed, including action.
    let token4 = book.begin_attempt();
    let tx4 = translate(&with_action, &book.alias_prefix(token4)).expect("tx4");
    let action4 = tx4.action.clone().expect("tx4 action");
    book.mark_sent_with_action(
        token4,
        tx4.bindings.len(),
        tx4.native_count,
        &tx4.aliases,
        tx4.action.clone(),
    );
    book.timeout(token4);
    assert_eq!(
        book.lookup(&action4.alias),
        DispatchLookup::Dropped("uncertain_generation")
    );
    let token5 = book.begin_attempt();
    let tx5 = translate(&with_action, &book.alias_prefix(token5)).expect("tx5");
    book.mark_sent_with_action(
        token5,
        tx5.bindings.len(),
        tx5.native_count,
        &tx5.aliases,
        tx5.action.clone(),
    );
    assert_eq!(book.resolve_err(token5), AckOutcome::RejectedUncertain);
    assert!(book.is_uncertain());
    assert_eq!(
        book.lookup(&action4.alias),
        DispatchLookup::Dropped("uncertain_generation")
    );
}

#[cfg(feature = "lab-hooks")]
fn status_num(status: &std::collections::BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("missing numeric status {key}"))
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_adapter_key_state_validates_tracks_and_auto_releases() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid([0x10, 0x20, 0x30, 0xFF], 320, 240, T)
        .expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid([0x40, 0x50, 0x60, 0xFF], 320, 240, T)
        .expect("b commit");
    let status = sess.wait_status(
        |s| s.get("wm_windows") == Some(&"2".to_string()),
        T,
        "two windows mapped",
    );
    assert_eq!(status["adapter_key_queued"], "0");
    assert_eq!(status["adapter_key_dropped"], "0");
    assert_eq!(status["adapter_key_rejected"], "0");
    assert_eq!(status["adapter_key_pending"], "0");
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");

    // Malformed key lines are rejected without queuing or delaying installs.
    adapter.send(
        "key 0 4 47 down\n\
         key 1 0 47 down\n\
         key 1 2 47 down\n\
         key 1 4 0 down\n\
         key 1 4 1024 down\n\
         key 1 4 1021 down\n\
         key 1 4 47 bogus\n\
         key 1 4 47\n\
         key 1 4 47 down extra\n",
    );
    let status = sess.wait_status(
        |s| s.get("adapter_key_rejected") == Some(&"9".to_string()),
        T,
        "malformed key lines rejected",
    );
    assert_eq!(status["adapter_key_queued"], "0");
    assert_eq!(status["adapter_key_pending"], "0");
    assert_eq!(b.key_events().len(), 0);

    // Key lines are refused while an install transaction is open and do not
    // poison the pending installation.
    adapter.send(
        "install 1 1\n\
         key 2 4 47 down\n\
         rec 64 105 native focus_left\n\
         end 1\n",
    );
    let installed = adapter.recv();
    assert!(
        installed.starts_with("ok install token=1 gen=1 records=1 native=1 aliases=0"),
        "install with concurrent key line failed: {installed}"
    );
    let status = sess.status();
    assert_eq!(status["adapter_key_queued"], "0");
    assert_eq!(status["adapter_key_rejected"], "10");
    assert_eq!(status["adapter_key_pending"], "0");

    // A valid down is delivered with explicit temporary modifiers, tracked as
    // pending and never mutates physical key/modifier state.
    let b_before = b.key_events().len();
    adapter.send("key 10 4 47 down\n");
    let status = sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"1".to_string()),
        T,
        "synthetic key down pending",
    );
    assert_eq!(status["adapter_key_queued"], "1");
    assert_eq!(status["adapter_key_rejected"], "10");
    b.wait_key_count(b_before + 1, T)
        .expect("synthetic key press delivered");
    assert_eq!(
        (
            b.key_events().last().unwrap().key,
            b.key_events().last().unwrap().state
        ),
        (47, 1)
    );
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");

    // Duplicate token, duplicate held keycode, mismatched modifiers/keycode and
    // unmatched up are rejected while the held entry stays pending.
    let rejected_before = status_num(&sess.status(), "adapter_key_rejected");
    adapter.send(
        "key 10 4 47 down\n\
         key 11 4 47 down\n\
         key 10 5 47 up\n\
         key 10 4 46 up\n\
         key 99 4 47 up\n",
    );
    let status = sess.wait_status(
        |s| status_num(s, "adapter_key_rejected") >= rejected_before + 5,
        T,
        "duplicate and mismatched key requests rejected",
    );
    assert_eq!(status["adapter_key_pending"], "1");
    assert_eq!(b.key_events().len(), b_before + 1);

    // The matching up releases the held key and restores physical modifiers.
    adapter.send("key 10 4 47 up\n");
    let status = sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"0".to_string()),
        T,
        "synthetic key up released",
    );
    b.wait_key_count(b_before + 2, T)
        .expect("synthetic key release delivered");
    assert_eq!(
        (
            b.key_events().last().unwrap().key,
            b.key_events().last().unwrap().state
        ),
        (47, 0)
    );
    assert_eq!(status["keys_down"], "0");
    assert_eq!(status["modifiers_active"], "0");
    let stale_before = status_num(&sess.status(), "adapter_key_rejected");
    adapter.send("key 10 4 47 up\n");
    sess.wait_status(
        |s| status_num(s, "adapter_key_rejected") > stale_before,
        T,
        "stale up rejected",
    );

    // Deadline auto-release: a down without up is released within the bounded
    // lifetime and does not leave synthetic modifiers active.
    let started = Instant::now();
    let b_before = b.key_events().len();
    adapter.send("key 20 8 47 down\n");
    sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"1".to_string()),
        T,
        "deadline key down pending",
    );
    b.wait_key_count(b_before + 1, T)
        .expect("deadline key down delivered");
    let status = sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"0".to_string()),
        Duration::from_secs(4),
        "deadline auto release",
    );
    assert!(
        started.elapsed() >= Duration::from_millis(500),
        "synthetic key released before its deadline: {:?}",
        started.elapsed()
    );
    b.wait_key_count(b_before + 2, T)
        .expect("deadline key release delivered");
    assert_eq!(
        (
            b.key_events().last().unwrap().key,
            b.key_events().last().unwrap().state
        ),
        (47, 0)
    );
    assert_eq!(status["modifiers_active"], "0");

    // Focus change auto-release: SUPER+LEFT switches focus to a; the held key
    // aimed at b is released.
    let focus_before = sess.status()["wm_focus"].clone();
    let other_focus = parse_wm_layout(&sess.status())
        .expect("wm layout")
        .iter()
        .map(|entry| entry.key())
        .find(|key| *key != focus_before)
        .expect("second window key");
    let b_before = b.key_events().len();
    adapter.send("key 30 4 47 down\n");
    sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"1".to_string()),
        T,
        "focus change key down pending",
    );
    b.wait_key_count(b_before + 1, T)
        .expect("focus change key down delivered");
    let (press, release) = shortcut(&sess, MOD_SUPER, 105);
    assert!(
        press.contains("consumed") && release.contains("consumed"),
        "focus_left binding did not execute: {press} {release}"
    );
    let status = sess.wait_status(
        |s| {
            s.get("adapter_key_pending") == Some(&"0".to_string())
                && s.get("wm_focus") == Some(&other_focus)
        },
        T,
        "focus change auto release",
    );
    assert_eq!(status["modifiers_active"], "0");
    b.wait_key_count(b_before + 2, T)
        .expect("focus change key release delivered");
    assert_eq!(
        (
            b.key_events().last().unwrap().key,
            b.key_events().last().unwrap().state
        ),
        (47, 0)
    );

    // Lock engagement auto-releases the held synthetic key.
    let a_before = a.key_events().len();
    adapter.send("key 40 4 47 down\n");
    sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"1".to_string()),
        T,
        "lock key down pending",
    );
    a.wait_key_count(a_before + 1, T)
        .expect("lock key down delivered to focused a");
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture connect");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    let status = sess.wait_status(
        |s| {
            s.get("locked") == Some(&"1".to_string())
                && s.get("adapter_key_pending") == Some(&"0".to_string())
        },
        T,
        "lock auto release",
    );
    assert_eq!(status["modifiers_active"], "0");
    a.wait_key_count(a_before + 2, T)
        .expect("lock key release delivered");
    assert_eq!(
        (
            a.key_events().last().unwrap().key,
            a.key_events().last().unwrap().state
        ),
        (47, 0)
    );
    lock.pump(Duration::from_millis(40)).expect("pump lock");
    assert!(
        lock.key_events().is_empty(),
        "synthetic key leaked to lock client: {:?}",
        lock.key_events()
    );
    lock.unlock_and_destroy().expect("unlock");
    let status = sess.wait_status(
        |s| s.get("lock_phase") == Some(&"unlocked".to_string()),
        T,
        "unlocked",
    );
    assert_eq!(status["adapter_key_pending"], "0");

    // Adapter disconnect while a key is held releases it and restores state.
    let a_before = a.key_events().len();
    adapter.send("key 50 4 47 down\n");
    sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"1".to_string()),
        T,
        "adapter loss key down pending",
    );
    a.wait_key_count(a_before + 1, T)
        .expect("adapter loss key down delivered");
    drop(adapter);
    let status = sess.wait_status(
        |s| {
            s.get("adapter_connected") == Some(&"0".to_string())
                && s.get("adapter_key_pending") == Some(&"0".to_string())
        },
        T,
        "adapter loss auto release",
    );
    assert_eq!(status["modifiers_active"], "0");
    a.wait_key_count(a_before + 2, T)
        .expect("adapter loss key release delivered");
    assert_eq!(
        (
            a.key_events().last().unwrap().key,
            a.key_events().last().unwrap().state
        ),
        (47, 0)
    );

    // Focused client disconnect while a key is held is also bounded: the
    // authority drops the pending entry without panicking.
    let mut adapter2 = AdapterClient::connect(&sess);
    adapter2.send(HELLO_LINE);
    assert_eq!(adapter2.recv(), "ok hello\n");
    let a_before = a.key_events().len();
    adapter2.send("key 60 4 47 down\n");
    sess.wait_status(
        |s| s.get("adapter_key_pending") == Some(&"1".to_string()),
        T,
        "client loss key down pending",
    );
    a.wait_key_count(a_before + 1, T)
        .expect("client loss key down delivered");
    drop(a);
    let status = sess.wait_status(
        |s| {
            s.get("adapter_key_pending") == Some(&"0".to_string())
                && s.get("wm_windows") == Some(&"1".to_string())
        },
        T,
        "client disconnect clears pending key",
    );
    assert_eq!(status["keys_down"], "0");
    assert_eq!(status["modifiers_active"], "0");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_adapter_action_installs_swaps_clears_and_survives_worker_recovery() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    assert_eq!(sess.status()["adapter_action_installed"], "0");
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter disconnected"
    );
    for (command, expected) in [
        (
            "omarchy-adapter-action",
            "err usage: omarchy-adapter-action universal_paste",
        ),
        (
            "omarchy-adapter-action universal_paste extra",
            "err usage: omarchy-adapter-action universal_paste",
        ),
        ("omarchy-adapter-action other", "err invalid adapter action"),
        (
            "omarchy-adapter-action UNIVERSAL_PASTE",
            "err invalid adapter action",
        ),
    ] {
        assert_eq!(sess.ctl(command).trim_end(), expected, "ctl {command:?}");
    }
    let mut client = AdapterClient::connect(&sess);
    client.send("hello 3\n");
    assert_eq!(client.recv(), "err unsupported_protocol\n");
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter action unavailable"
    );
    for (wire, expected) in [
        (
            "install 1 0\naction other c1-u\nend 1\n",
            "err install token=1 reason=invalid_action\n",
        ),
        (
            "install 2 0\naction universal_paste bad/alias\nend 2\n",
            "err install token=2 reason=invalid_alias\n",
        ),
        (
            "install 3 0\naction universal_paste c3-u\naction universal_paste c3-v\nend 3\n",
            "err install token=3 reason=duplicate_action\n",
        ),
        (
            "install 4 0\naction universal_paste\nend 4\n",
            "err install token=4 reason=invalid_action\n",
        ),
        (
            "install 5 0\naction universal_paste c5-u extra\nend 5\n",
            "err install token=5 reason=invalid_action\n",
        ),
    ] {
        client.send(wire);
        assert_eq!(client.recv(), expected, "wire {wire:?}");
    }
    client.send("action universal_paste c0-u\n");
    assert_eq!(client.recv(), "err install token=0 reason=no_install\n");
    let ok = install_records(
        &mut client,
        6,
        &[
            "rec 64 105 native focus_left",
            "rec 64 106 alias c6-0",
            "action universal_paste c6-u",
        ],
    );
    assert!(
        ok.starts_with("ok install token=6 gen=1 records=2 native=1 aliases=1 defaults=0 action=1"),
        "action install: {ok}"
    );
    assert_eq!(sess.status()["adapter_action_installed"], "1");
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste"),
        "ok adapter-action universal_paste\n"
    );
    assert_eq!(client.recv(), "dispatch c6-u\n");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "1");
    // A rejected replacement preserves the last-known-good action alias.
    client.send(
        "install 7 2\nrec 64 105 native focus_left\nrec 64 105 native focus_left\n\
         action universal_paste c7-u\nend 7\n",
    );
    assert_eq!(
        client.recv(),
        "err install token=7 reason=duplicate_chord\n"
    );
    assert_eq!(sess.status()["adapter_action_installed"], "1");
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste"),
        "ok adapter-action universal_paste\n"
    );
    assert_eq!(client.recv(), "dispatch c6-u\n");
    assert_eq!(sess.status()["adapter_dispatch_queued"], "2");
    // An accepted replacement without the symbol clears the installed action.
    client.send("install 8 1\nrec 64 107 native focus_right\nend 8\n");
    let ok = client.recv();
    assert!(
        ok.starts_with("ok install token=8 gen=2 records=1 native=1 aliases=0 defaults=0"),
        "replacement without action: {ok}"
    );
    assert!(!ok.contains("action=1"));
    assert_eq!(sess.status()["adapter_action_installed"], "0");
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter action unavailable"
    );
    // Reinstall an action and verify worker SIGKILL recovery preserves it and
    // the authority/adapter connection.
    client.send("install 9 0\naction universal_paste c9-u\nend 9\n");
    let ok = client.recv();
    assert!(
        ok.starts_with("ok install token=9 gen=3 records=0 native=0 aliases=0 defaults=0 action=1"),
        "action reinstall: {ok}"
    );
    let before = sess.wait_status(
        |s| {
            s.get("adapter_action_installed") == Some(&"1".to_string())
                && s.get("bindings_generation") == Some(&"3".to_string())
        },
        T,
        "action installed before worker kill",
    );
    let pre_epoch: u64 = before["epoch"].parse().expect("epoch");
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
        },
        T,
        "worker recovered with installed action",
    );
    assert_eq!(recovered["adapter_connected"], "1");
    assert_eq!(recovered["adapter_action_installed"], "1");
    assert_eq!(recovered["bindings_generation"], "3");
    assert_eq!(
        recovered["accepted_connections"],
        before["accepted_connections"]
    );
    assert_eq!(
        recovered["active_connection_ids"],
        before["active_connection_ids"]
    );
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste"),
        "ok adapter-action universal_paste\n"
    );
    assert_eq!(client.recv(), "dispatch c9-u\n");
    // Disconnect clears the action; a fresh connection must install before
    // dispatch, and replacing a live connection clears its installed action.
    client.stream.shutdown(Shutdown::Both).expect("shutdown");
    let status = sess.wait_status(
        |s| s.get("adapter_connected") == Some(&"0".to_string()),
        T,
        "adapter disconnect clears action",
    );
    assert_eq!(status["adapter_action_installed"], "0");
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter disconnected"
    );
    let mut client2 = AdapterClient::connect(&sess);
    client2.send(HELLO_LINE);
    assert_eq!(client2.recv(), "ok hello\n");
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter action unavailable"
    );
    client2.send("install 10 0\naction universal_paste c10-u\nend 10\n");
    let ok = client2.recv();
    assert!(
        ok.starts_with("ok install token=10 gen=4"),
        "reconnect install: {ok}"
    );
    assert_eq!(sess.status()["adapter_action_installed"], "1");
    let mut client3 = AdapterClient::connect(&sess);
    let status = sess.wait_status(
        |s| s.get("adapter_action_installed") == Some(&"0".to_string()),
        T,
        "replacement connection clears action",
    );
    assert_eq!(status["adapter_connected"], "1");
    client3.send(HELLO_LINE);
    assert_eq!(client3.recv(), "ok hello\n");
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter action unavailable"
    );
    client3.send("install 11 0\naction universal_paste c11-u\nend 11\n");
    let ok = client3.recv();
    assert!(
        ok.starts_with("ok install token=11 gen=5"),
        "third install: {ok}"
    );
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste"),
        "ok adapter-action universal_paste\n"
    );
    assert_eq!(client3.recv(), "dispatch c11-u\n");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_reload_transaction_bounded_single_flight_and_truthful_errors() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    assert_eq!(
        sess.ctl("omarchy-reload").trim_end(),
        "err reload adapter_unavailable"
    );
    let ok = install_records(
        &mut adapter,
        1,
        &["cfg general.gaps_in 5", "rec 64 105 native focus_left"],
    );
    assert!(ok.starts_with("ok install token=1 gen=1"), "{ok}");
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=-\nend\n"
    );
    assert_eq!(
        sess.ctl("omarchy-reload extra").trim_end(),
        "err usage: omarchy-reload"
    );
    assert_eq!(
        sess.ctl("omarchy-configerrors extra").trim_end(),
        "err usage: omarchy-configerrors"
    );
    let runtime = sess.runtime_dir.clone();
    // Accepted reload: one request in flight, duplicate busy, atomic install.
    let reload = {
        let runtime = runtime.clone();
        thread::spawn(move || pikes::ctl::ctl_request(&runtime, "omarchy-reload"))
    };
    assert_eq!(adapter.recv(), "reload 1\n");
    assert_eq!(sess.ctl("omarchy-reload").trim_end(), "err reload busy");
    let stage = reload_candidate(
        &mut adapter,
        2,
        1,
        &["cfg general.gaps_in 7", "rec 64 105 native focus_left"],
    );
    assert_eq!(
        stage,
        "ok stage token=2 records=1 native=1 aliases=0 defaults=0\n"
    );
    let staged = sess.status();
    assert_eq!(staged["adapter_reload_phase"], "staged");
    assert_eq!(staged["bindings_generation"], "1");
    assert_eq!(staged["adapter_reloads_staged"], "1");
    assert_eq!(staged["adapter_reloads_committed"], "0");
    let ack = reload_activate(&mut adapter, 2);
    assert_eq!(
        ack,
        "ok install token=2 gen=2 records=1 native=1 aliases=0 defaults=0\n"
    );
    let committed = sess.status();
    assert_eq!(committed["adapter_reload_phase"], "committed");
    assert_eq!(committed["adapter_reloads_committed"], "1");
    assert_eq!(committed["adapter_reloads_activated"], "0");
    reload_active(&mut adapter, 2, 1);
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "ok reload activated gen=2\n"
    );
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "2");
    assert_eq!(status["adapter_reloads_ok"], "1");
    assert_eq!(status["adapter_reloads_activated"], "1");
    assert_eq!(status["adapter_reload_phase"], "idle");
    assert_eq!(status["adapter_reload_partial"], "0");
    assert_eq!(status["adapter_reload_pending"], "0");
    assert_eq!(status["adapter_config_error"], "-");
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=-\nend\n"
    );
    // Rejected install keeps last-known-good and reports a closed reason.
    let reload = {
        let runtime = runtime.clone();
        thread::spawn(move || pikes::ctl::ctl_request(&runtime, "omarchy-reload"))
    };
    assert_eq!(adapter.recv(), "reload 2\n");
    let ack = reload_candidate(
        &mut adapter,
        3,
        2,
        &[
            "rec 64 105 native focus_left",
            "rec 64 105 native focus_left",
        ],
    );
    assert_eq!(ack, "err install token=3 reason=duplicate_chord\n");
    adapter.send("reload_error 2 duplicate_chord\n");
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload duplicate_chord\n"
    );
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "2");
    assert_eq!(status["wm_gaps_in"], "7");
    assert_eq!(status["adapter_config_error"], "duplicate_chord");
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=duplicate_chord\nend\n"
    );
    // Malformed outcome lines are ignored and never resolve the transaction.
    let reload = {
        let runtime = runtime.clone();
        thread::spawn(move || pikes::ctl::ctl_request(&runtime, "omarchy-reload"))
    };
    assert_eq!(adapter.recv(), "reload 3\n");
    adapter.send("reload_error 3 Bad Reason\n");
    adapter.send("reload_ok 3 extra\n");
    sess.wait_status(
        |s| s.get("adapter_reload_malformed").map(String::as_str) == Some("2"),
        T,
        "malformed reload outcomes counted",
    );
    adapter.send("reload_error 3 lua_error\n");
    assert_eq!(reload.join().unwrap().unwrap(), "err reload lua_error\n");
    assert_eq!(sess.status()["adapter_config_error"], "lua_error");
    // A clean accepted reload clears configerrors again. Stale outcomes from
    // unknown tokens are ignored without retiring current state.
    let reload = {
        let runtime = runtime.clone();
        thread::spawn(move || pikes::ctl::ctl_request(&runtime, "omarchy-reload"))
    };
    assert_eq!(adapter.recv(), "reload 4\n");
    let stage = reload_candidate(
        &mut adapter,
        4,
        4,
        &["cfg general.gaps_in 9", "rec 64 105 native focus_left"],
    );
    assert_eq!(
        stage,
        "ok stage token=4 records=1 native=1 aliases=0 defaults=0\n"
    );
    let ack = reload_activate(&mut adapter, 4);
    assert!(ack.starts_with("ok install token=4 gen=3"), "{ack}");
    reload_active(&mut adapter, 4, 4);
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "ok reload activated gen=3\n"
    );
    adapter.send("active 99 0\n");
    let status = sess.wait_status(
        |s| s.get("adapter_reload_stale").map(String::as_str) == Some("1"),
        T,
        "stale reload outcome ignored",
    );
    assert_eq!(status["bindings_generation"], "3");
    assert_eq!(status["adapter_config_error"], "-");
    // Stalled adapter: bounded deadline resolves with reload_timeout; the
    // late outcome cannot commit and only clears the cancellation fence.
    let reload = {
        let runtime = runtime.clone();
        thread::spawn(move || pikes::ctl::ctl_request(&runtime, "omarchy-reload"))
    };
    assert_eq!(adapter.recv(), "reload 5\n");
    let started = Instant::now();
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload reload_timeout\n"
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(3) && elapsed < Duration::from_secs(6),
        "reload deadline not bounded: {elapsed:?}"
    );
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "3");
    assert_eq!(status["adapter_reload_cancelled"], "1");
    assert_eq!(status["adapter_config_error"], "reload_timeout");
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=reload_timeout\nend\n"
    );
    adapter.send("reload_error 5 lua_timeout\n");
    let status = sess.wait_status(
        |s| s.get("adapter_reload_cancelled").map(String::as_str) == Some("0"),
        T,
        "late outcome clears cancellation fence",
    );
    assert_eq!(status["adapter_config_error"], "lua_timeout");
    // Locked reload is rejected before any adapter request is sent; lock state
    // and last-known-good bindings remain untouched.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    let before = sess.status();
    assert_eq!(sess.ctl("omarchy-reload").trim_end(), "err reload locked");
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=locked\nend\n"
    );
    let locked = sess.status();
    assert_eq!(locked["bindings_generation"], before["bindings_generation"]);
    assert_eq!(locked["bindings_records"], before["bindings_records"]);
    assert_eq!(locked["locked"], "1");
    assert_eq!(locked["adapter_reload_pending"], "0");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").map(String::as_str) == Some("unlocked"),
        T,
        "unlocked after reload rejection",
    );
    // Worker recovery cancels a pending reload; a late install from that
    // cancelled transaction is rejected and cannot mutate bindings.
    let reload = {
        let runtime = runtime.clone();
        thread::spawn(move || pikes::ctl::ctl_request(&runtime, "omarchy-reload"))
    };
    assert_eq!(adapter.recv(), "reload 6\n");
    let pre_epoch: u64 = sess.status()["epoch"].parse().expect("epoch");
    sess.kill_worker(Signal::KILL);
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload worker_recovering\n"
    );
    let cancelled = sess.wait_status(
        |s| s.get("adapter_reload_cancelled").map(String::as_str) == Some("1"),
        T,
        "worker recovery cancels reload",
    );
    assert_eq!(cancelled["adapter_config_error"], "worker_recovering");
    adapter.send("install 5 1\nrec 64 106 native focus_right\nend 5\n");
    assert_eq!(
        adapter.recv(),
        "err install token=5 reason=reload_cancelled\n"
    );
    adapter.send("reload_error 6 reload_cancelled\n");
    let status = sess.wait_status(
        |s| {
            s.get("adapter_reload_cancelled").map(String::as_str) == Some("0")
                && s.get("adapter_config_error").map(String::as_str) == Some("worker_recovering")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
        },
        T,
        "worker recovered after cancelled reload",
    );
    assert_eq!(status["bindings_generation"], "3");
    assert_eq!(status["bindings_records"], "1");
    // Adapter disconnect cancels a pending reload with a bounded error.
    let reload = {
        let runtime = runtime.clone();
        thread::spawn(move || pikes::ctl::ctl_request(&runtime, "omarchy-reload"))
    };
    assert_eq!(adapter.recv(), "reload 7\n");
    adapter
        .stream
        .shutdown(Shutdown::Both)
        .expect("adapter shutdown");
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload adapter_disconnected\n"
    );
    let status = sess.wait_status(
        |s| s.get("adapter_connected").map(String::as_str) == Some("0"),
        T,
        "adapter disconnected status",
    );
    assert_eq!(status["adapter_reload_pending"], "0");
    assert_eq!(status["bindings_generation"], "3");
    assert_eq!(status["adapter_config_error"], "adapter_disconnected");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_reload_stage_commit_activation_fault_matrix() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let initial = install_records(
        &mut adapter,
        1,
        &["cfg general.gaps_in 1", "rec 64 105 native focus_left"],
    );
    assert!(initial.starts_with("ok install token=1 gen=1"), "{initial}");
    let runtime = sess.runtime_dir.clone();
    let spawn_reload = |runtime: std::path::PathBuf| {
        thread::spawn(move || pikes::ctl::ctl_request(&runtime, "omarchy-reload"))
    };

    // Boundary 1: failure before staging completes rejects with last-known-good.
    let reload = spawn_reload(runtime.clone());
    assert_eq!(adapter.recv(), "reload 1\n");
    let ack = reload_candidate(
        &mut adapter,
        2,
        1,
        &[
            "rec 64 105 native focus_left",
            "rec 64 105 native focus_left",
        ],
    );
    assert_eq!(ack, "err install token=2 reason=duplicate_chord\n");
    adapter.send("reload_error 1 duplicate_chord\n");
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload duplicate_chord\n"
    );
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["wm_gaps_in"], "1");
    assert_eq!(status["adapter_reload_phase"], "idle");
    assert_eq!(status["adapter_reload_partial"], "0");
    assert_eq!(status["adapter_config_error"], "duplicate_chord");

    // Boundary 2: staged then worker SIGKILL rolls back pre-commit state.
    let reload = spawn_reload(runtime.clone());
    assert_eq!(adapter.recv(), "reload 2\n");
    let stage = reload_candidate(
        &mut adapter,
        3,
        2,
        &["cfg general.gaps_in 7", "rec 64 105 native focus_left"],
    );
    assert_eq!(
        stage,
        "ok stage token=3 records=1 native=1 aliases=0 defaults=0\n"
    );
    let staged = sess.status();
    assert_eq!(staged["adapter_reload_phase"], "staged");
    assert_eq!(staged["bindings_generation"], "1");
    assert_eq!(staged["wm_gaps_in"], "1");
    let pre_epoch: u64 = staged["epoch"].parse().expect("epoch");
    sess.kill_worker(Signal::KILL);
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload worker_recovering\n"
    );
    sess.wait_status(
        |s| {
            s.get("adapter_reload_phase").map(String::as_str) == Some("idle")
                && s.get("adapter_config_error").map(String::as_str) == Some("worker_recovering")
                && s.get("bindings_generation").map(String::as_str) == Some("1")
                && s.get("wm_gaps_in").map(String::as_str) == Some("1")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
        },
        T,
        "staged worker recovery rollback",
    );
    assert_eq!(
        reload_activate(&mut adapter, 3),
        "err install token=3 reason=reload_cancelled\n"
    );
    adapter.send("reload_error 2 reload_cancelled\n");
    sess.wait_status(
        |s| {
            s.get("adapter_reload_cancelled").map(String::as_str) == Some("0")
                && s.get("adapter_config_error").map(String::as_str) == Some("worker_recovering")
        },
        T,
        "cancelled staged fence cleared",
    );

    // Boundary 3: adapter requests activation while locked -> pre-commit reject.
    let reload = spawn_reload(runtime.clone());
    assert_eq!(adapter.recv(), "reload 3\n");
    let stage = reload_candidate(
        &mut adapter,
        4,
        3,
        &["cfg general.gaps_in 8", "rec 64 105 native focus_left"],
    );
    assert!(stage.starts_with("ok stage token=4"), "{stage}");
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    assert_eq!(
        reload_activate(&mut adapter, 4),
        "err install token=4 reason=locked\n"
    );
    adapter.send("reload_error 3 locked\n");
    assert_eq!(reload.join().unwrap().unwrap(), "err reload locked\n");
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["wm_gaps_in"], "1");
    assert_eq!(status["adapter_config_error"], "locked");
    assert_eq!(status["adapter_reload_phase"], "idle");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").map(String::as_str) == Some("unlocked"),
        T,
        "unlocked after staged rejection",
    );

    // Boundary 4: staged then adapter disconnect rolls back pre-commit state.
    let reload = spawn_reload(runtime.clone());
    assert_eq!(adapter.recv(), "reload 4\n");
    let stage = reload_candidate(
        &mut adapter,
        5,
        4,
        &["cfg general.gaps_in 9", "rec 64 105 native focus_left"],
    );
    assert!(stage.starts_with("ok stage token=5"), "{stage}");
    adapter
        .stream
        .shutdown(Shutdown::Both)
        .expect("adapter shutdown");
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload adapter_disconnected\n"
    );
    let status = sess.wait_status(
        |s| s.get("adapter_connected").map(String::as_str) == Some("0"),
        T,
        "adapter disconnected after stage",
    );
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["wm_gaps_in"], "1");
    assert_eq!(status["adapter_config_error"], "adapter_disconnected");
    assert_eq!(status["adapter_reload_phase"], "idle");

    // Fresh connection recovers and local reload (token 0) handshake succeeds.
    let mut adapter2 = AdapterClient::connect(&sess);
    adapter2.send(HELLO_LINE);
    assert_eq!(adapter2.recv(), "ok hello\n");
    let ok = install_records(
        &mut adapter2,
        6,
        &["cfg general.gaps_in 10", "rec 64 105 native focus_left"],
    );
    assert!(ok.starts_with("ok install token=6 gen=2"), "{ok}");
    let status = sess.status();
    assert_eq!(status["adapter_reload_partial"], "0");
    assert_eq!(status["adapter_config_error"], "-");
    let stage = reload_candidate(
        &mut adapter2,
        7,
        0,
        &["cfg general.gaps_in 11", "rec 64 105 native focus_left"],
    );
    assert_eq!(
        stage,
        "ok stage token=7 records=1 native=1 aliases=0 defaults=0\n"
    );
    let ack = reload_activate(&mut adapter2, 7);
    assert!(ack.starts_with("ok install token=7 gen=3"), "{ack}");
    assert_eq!(sess.status()["adapter_reload_phase"], "committed");
    reload_active(&mut adapter2, 7, 0);
    let status = sess.wait_status(
        |s| s.get("adapter_reload_phase").map(String::as_str) == Some("idle"),
        T,
        "local activation settles",
    );
    assert_eq!(status["bindings_generation"], "3");
    assert_eq!(status["wm_gaps_in"], "11");
    assert_eq!(status["adapter_reloads_ok"], "0");
    // Local staged candidate aborted by the adapter clears staging without commit.
    let stage = reload_candidate(
        &mut adapter2,
        8,
        0,
        &["cfg general.gaps_in 12", "rec 64 105 native focus_left"],
    );
    assert!(stage.starts_with("ok stage token=8"), "{stage}");
    adapter2.send("reload_error 0 lua_error\n");
    let status = sess.wait_status(
        |s| {
            s.get("adapter_reload_phase").map(String::as_str) == Some("idle")
                && s.get("adapter_config_error").map(String::as_str) == Some("lua_error")
        },
        T,
        "local staged abort",
    );
    assert_eq!(status["bindings_generation"], "3");
    assert_eq!(status["wm_gaps_in"], "11");

    // Boundary 5: authority committed, activation acknowledgement times out.
    let reload = spawn_reload(runtime.clone());
    assert_eq!(adapter2.recv(), "reload 5\n");
    let stage = reload_candidate(
        &mut adapter2,
        9,
        5,
        &["cfg general.gaps_in 13", "rec 64 105 native focus_left"],
    );
    assert!(stage.starts_with("ok stage token=9"), "{stage}");
    let ack = reload_activate(&mut adapter2, 9);
    assert!(ack.starts_with("ok install token=9 gen=4"), "{ack}");
    assert_eq!(sess.status()["adapter_reload_phase"], "committed");
    let started = Instant::now();
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload committed_activation_failed\n"
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(3) && elapsed < Duration::from_secs(6),
        "committed activation deadline not bounded: {elapsed:?}"
    );
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "4");
    assert_eq!(status["wm_gaps_in"], "13");
    assert_eq!(status["adapter_reload_phase"], "idle");
    assert_eq!(status["adapter_reload_partial"], "1");
    assert_eq!(status["adapter_reload_partial_cause"], "reload_timeout");
    assert_eq!(status["adapter_reloads_partial"], "1");
    assert_eq!(status["adapter_reloads_committed"], "2");
    assert_eq!(status["adapter_reloads_activated"], "1");
    assert_eq!(
        status["adapter_config_error"],
        "committed_activation_failed"
    );
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=committed_activation_failed\nend\n"
    );
    adapter2.send("active 9 5\n");
    let status = sess.wait_status(
        |s| s.get("adapter_reload_stale").map(String::as_str) == Some("1"),
        T,
        "late active after explicit partial ignored",
    );
    assert_eq!(status["bindings_generation"], "4");
    assert_eq!(status["adapter_reload_partial"], "1");

    // Boundary 6: authority committed, adapter disconnects before activation ack.
    let reload = spawn_reload(runtime.clone());
    assert_eq!(adapter2.recv(), "reload 6\n");
    let stage = reload_candidate(
        &mut adapter2,
        10,
        6,
        &["cfg general.gaps_in 14", "rec 64 105 native focus_left"],
    );
    assert!(stage.starts_with("ok stage token=10"), "{stage}");
    let ack = reload_activate(&mut adapter2, 10);
    assert!(ack.starts_with("ok install token=10 gen=5"), "{ack}");
    adapter2
        .stream
        .shutdown(Shutdown::Both)
        .expect("adapter shutdown committed");
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload committed_activation_failed\n"
    );
    let status = sess.wait_status(
        |s| {
            s.get("adapter_connected").map(String::as_str) == Some("0")
                && s.get("adapter_reload_partial").map(String::as_str) == Some("1")
        },
        T,
        "committed adapter disconnect explicit partial",
    );
    assert_eq!(status["bindings_generation"], "5");
    assert_eq!(
        status["adapter_reload_partial_cause"],
        "adapter_disconnected"
    );
    assert_eq!(status["adapter_reloads_partial"], "2");
    assert_eq!(
        status["adapter_config_error"],
        "committed_activation_failed"
    );
    // Reconnect convergence: a fresh adapter reinstall clears the partial flag.
    let mut adapter3 = AdapterClient::connect(&sess);
    adapter3.send(HELLO_LINE);
    assert_eq!(adapter3.recv(), "ok hello\n");
    let ok = install_records(
        &mut adapter3,
        11,
        &["cfg general.gaps_in 15", "rec 64 105 native focus_left"],
    );
    assert!(ok.starts_with("ok install token=11 gen=6"), "{ok}");
    let status = sess.status();
    assert_eq!(status["adapter_reload_partial"], "0");
    assert_eq!(status["adapter_config_error"], "-");
    assert_eq!(status["bindings_generation"], "6");

    // Boundary 7: adapter reports rejection after authority commit -> explicit partial.
    let reload = spawn_reload(runtime.clone());
    assert_eq!(adapter3.recv(), "reload 7\n");
    let stage = reload_candidate(
        &mut adapter3,
        12,
        7,
        &["cfg general.gaps_in 16", "rec 64 105 native focus_left"],
    );
    assert!(stage.starts_with("ok stage token=12"), "{stage}");
    let ack = reload_activate(&mut adapter3, 12);
    assert!(ack.starts_with("ok install token=12 gen=7"), "{ack}");
    adapter3.send("reload_error 7 lua_error\n");
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload committed_activation_failed\n"
    );
    let status = sess.status();
    assert_eq!(status["bindings_generation"], "7");
    assert_eq!(status["adapter_reload_partial"], "1");
    assert_eq!(status["adapter_reload_partial_cause"], "lua_error");
    assert_eq!(
        status["adapter_config_error"],
        "committed_activation_failed"
    );

    // Boundary 8: worker SIGKILL during committed does not cancel; activation completes.
    let reload = spawn_reload(runtime.clone());
    assert_eq!(adapter3.recv(), "reload 8\n");
    let stage = reload_candidate(
        &mut adapter3,
        13,
        8,
        &["cfg general.gaps_in 17", "rec 64 105 native focus_left"],
    );
    assert!(stage.starts_with("ok stage token=13"), "{stage}");
    let ack = reload_activate(&mut adapter3, 13);
    assert!(ack.starts_with("ok install token=13 gen=8"), "{ack}");
    let pre_epoch: u64 = sess.status()["epoch"].parse().expect("epoch");
    sess.kill_worker(Signal::KILL);
    reload_active(&mut adapter3, 13, 8);
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "ok reload activated gen=8\n"
    );
    let status = sess.wait_status(
        |s| {
            s.get("adapter_reload_partial").map(String::as_str) == Some("0")
                && s.get("adapter_reloads_ok").map(String::as_str) == Some("1")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
        },
        T,
        "committed worker recovery preserves activation",
    );
    assert_eq!(status["bindings_generation"], "8");
    assert_eq!(status["adapter_config_error"], "-");

    // Boundary 9: staged then reload deadline expires before activate/commit.
    let rolled_back_before: u64 = sess.status()["adapter_reloads_rolled_back"]
        .parse()
        .expect("rolled back before");
    let reload = spawn_reload(runtime.clone());
    assert_eq!(adapter3.recv(), "reload 9\n");
    let stage = reload_candidate(
        &mut adapter3,
        14,
        9,
        &["cfg general.gaps_in 18", "rec 64 105 native focus_left"],
    );
    assert!(stage.starts_with("ok stage token=14"), "{stage}");
    assert_eq!(sess.status()["adapter_reload_phase"], "staged");
    let started = Instant::now();
    assert_eq!(
        reload.join().unwrap().unwrap(),
        "err reload reload_timeout\n"
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(3) && elapsed < Duration::from_secs(6),
        "staged reload deadline not bounded: {elapsed:?}"
    );
    let status = sess.status();
    assert_eq!(status["adapter_reload_phase"], "idle");
    assert_eq!(status["bindings_generation"], "8");
    assert_eq!(status["bindings_records"], "1");
    assert_eq!(status["wm_gaps_in"], "17");
    assert_eq!(status["adapter_reload_partial"], "0");
    assert_eq!(status["adapter_reload_cancelled"], "1");
    assert_eq!(status["adapter_config_error"], "reload_timeout");
    assert_eq!(
        status["adapter_reloads_rolled_back"]
            .parse::<u64>()
            .expect("rolled back"),
        rolled_back_before + 1
    );
    assert_eq!(
        reload_activate(&mut adapter3, 14),
        "err install token=14 reason=reload_cancelled\n"
    );
    adapter3.send("reload_error 9 reload_cancelled\n");
    sess.wait_status(
        |s| {
            s.get("adapter_reload_cancelled").map(String::as_str) == Some("0")
                && s.get("adapter_config_error").map(String::as_str) == Some("reload_timeout")
                && s.get("bindings_generation").map(String::as_str) == Some("8")
                && s.get("wm_gaps_in").map(String::as_str) == Some("17")
        },
        T,
        "staged deadline rollback settled",
    );
    sess.quit();
}

#[test]
fn shim_rule_properties_and_policy_wire_are_closed_and_bounded() {
    let mut text = shim_text(&[]);
    text.push_str("rule\torg.omarchy.about\t\t\t\t\t1\t1\t920x480\t10x20\t\t\t0\t\t\t3\n");
    text.push_str("rule\tfoot\t\t\tterminal\t+terminal\t0\t\t\t\t\t\t\t\t0\t0\n");
    let report = parse_shim_output(&text).expect("parse property rule shim");
    assert_eq!(report.window_rules.len(), 2);
    let about = &report.window_rules[0];
    assert_eq!(about.match_class, "org.omarchy.about");
    assert_eq!(about.props.float, Some(true));
    assert_eq!(about.props.center, Some(true));
    assert_eq!(about.props.size, Some((920, 480)));
    assert_eq!(about.props.move_to, Some((10, 20)));
    assert_eq!(about.props.border_size, Some(0));
    assert_eq!(about.props.unsupported, 3);
    let foot = &report.window_rules[1];
    assert_eq!(foot.props.float, Some(false));
    assert!(!foot.props.tile);
    assert_eq!(foot.props.unsupported, 0);

    for bad in [
        "rule\ta\t\t\t\t\t2\t\t\t\t\t\t\t\t\t0\n",
        "rule\ta\t\t\t\t\t\t\t0x10\t\t\t\t\t\t\t0\n",
        "rule\ta\t\t\t\t\t\t\t99999x10\t\t\t\t\t\t\t0\n",
        "rule\ta\t\t\t\t\t\t\t\t20000x0\t\t\t\t\t\t0\n",
        "rule\ta\t\t\t\t\t\t\t\t\t\t\t21\t\t\t0\n",
        "rule\ta\t\t\t\t\t\t\t\t\t\t\t\t\t\t99999\n",
        "rule\ta\t\t\t\t\t\t\t\t\t\t\t\t\t\t-1\n",
    ] {
        let mut malformed = shim_text(&[]);
        malformed.push_str(bad);
        assert!(parse_shim_output(&malformed).is_err(), "accepted {bad:?}");
    }
    let request = encode_policy_request(7, 2, 3, "org.omarchy.about", "About 1", 320, 240).unwrap();
    let parsed = parse_policy_request(&request).unwrap();
    assert_eq!(parsed.token, 7);
    assert_eq!(parsed.generation, 2);
    assert_eq!(parsed.workspace, 3);
    assert_eq!(parsed.class, "org.omarchy.about");
    assert_eq!(parsed.title, "About 1");
    assert_eq!(parsed.monitor, Some((320, 240)));
    assert!(parse_policy_request(&request.replace("policy?", "policy")).is_err());
    assert!(parse_policy_request(&request.replace(" 7 ", " 0 ")).is_err());
    assert!(parse_policy_request(&request.replace(" 3 ", " 33 ")).is_err());
    assert!(encode_policy_request(1, 1, 0, "a", "b", 320, 240).is_err());
    assert!(encode_policy_request(1, 1, 1, "a\u{1}", "b", 320, 240).is_err());
    assert!(encode_policy_request(1, 1, 1, "a", "b", 0, 240).is_err());
    assert!(encode_policy_request(1, 1, 1, "a", "b", 320, 16385).is_err());
    let result = PolicyResult {
        tags: vec!["floating-window*".to_string(), "terminal*".to_string()],
        floating: true,
        center: true,
        size: Some((875, 600)),
        move_to: Some((-40, 20)),
        mode: PolicyMode::Maximized,
        border_size: Some(0),
        no_initial_focus: false,
        opacity: None,
        pinned: true,
        unsupported: 2,
        deferred: false,
        ..PolicyResult::default()
    };
    let line = encode_policy_result(9, 4, &result).unwrap();
    assert_eq!(parse_policy_result(&line).unwrap(), (9, 4, result.clone()));
    for bad in [
        line.replace("policy 9", "policy 0"),
        line.replace(" 4 ", " 0 "),
        line.replace(" 1 1 875x600", " 2 1 875x600"),
        line.replace("-40x20", "0x0x0"),
        line.replace("-40x20 1 0 0 2", "-40x20 9 0 0 2"),
        line.replace(" 1 0 0 2", " 1 0 0 99999"),
    ] {
        assert!(parse_policy_result(&bad).is_err(), "accepted {bad:?}");
    }
    let too_many = PolicyResult {
        tags: (0..9).map(|i| format!("tag{i}*")).collect(),
        ..PolicyResult::default()
    };
    assert!(encode_policy_result(1, 1, &too_many).is_err());
    let oversized = PolicyResult {
        size: Some((5000, 10)),
        ..PolicyResult::default()
    };
    assert!(encode_policy_result(1, 1, &oversized).is_err());
}

#[test]
fn ordered_rule_policy_matches_pinned_semantics_and_counts_unsupported() {
    let rule = |class: &str, match_tag: &str, tag: &str, props: RuleProps| WindowRule {
        name: String::new(),
        enabled: true,
        match_class: class.to_string(),
        match_title: String::new(),
        match_initial_title: String::new(),
        match_tag: match_tag.to_string(),
        match_workspace: String::new(),
        match_modal: None,
        tag: tag.to_string(),
        props,
    };
    let float_props = RuleProps {
        float: Some(true),
        center: Some(true),
        size: Some((875, 600)),
        ..RuleProps::default()
    };
    let override_props = RuleProps {
        tile: true,
        border_size: Some(0),
        no_initial_focus: Some(true),
        ..RuleProps::default()
    };
    let invalidate = RuleProps {
        float: Some(false),
        ..RuleProps::default()
    };
    let mode_props = RuleProps {
        fullscreen: Some(true),
        unsupported: 2,
        ..RuleProps::default()
    };
    let rules = [
        rule("org.omarchy.about", "", "+floating-window", float_props),
        rule("", "floating-window", "-floating-window", override_props),
        rule("org.omarchy.about", "", "+about", invalidate),
        rule("org.omarchy.about", "", "+dup", RuleProps::default()),
        rule("org.omarchy.about", "", "+dup", RuleProps::default()),
        rule("org.omarchy.about", "", "-about", RuleProps::default()),
        rule("org.omarchy.about", "", "+about", mode_props),
    ];
    let (compiled, rejected) = policy::compile_rules(&rules);
    assert_eq!((compiled.len(), rejected), (7, 0));
    let result = policy::evaluate(&compiled, "org.omarchy.about", "About", (320, 240));
    assert_eq!(result.tags, vec!["dup*".to_string(), "about*".to_string()]);
    assert!(!result.floating, "tile=true and later float=false win");
    assert!(result.center);
    assert_eq!(result.size, Some((875, 600)));
    assert_eq!(result.border_size, Some(0));
    assert!(result.no_initial_focus);
    assert_eq!(result.mode, PolicyMode::Fullscreen);
    assert_eq!(result.unsupported, 2);
    let bad = RuleProps {
        size: Some((100, 100)),
        ..RuleProps::default()
    };
    let (compiled, rejected) = policy::compile_rules(&[rule("x", "", "bad", bad)]);
    assert_eq!((compiled.len(), rejected), (0, 1));
    let (compiled, rejected) = policy::compile_rules(&[rule("x", "", "+ok", RuleProps::default())]);
    assert_eq!(rejected, 0);
    let result = policy::evaluate(&compiled, "other", "", (320, 240));
    assert!(result.tags.is_empty());
}

#[test]
fn opacity_rule_parsing_override_precedence_and_tag_seeded_eval_are_bounded() {
    assert_eq!(parse_rule_opacity("").unwrap(), None);
    assert_eq!(
        parse_rule_opacity("0.985 0.96").unwrap(),
        Some(RuleOpacity {
            active_milli: 985,
            inactive_milli: 960,
            active_override: false,
            inactive_override: false,
        })
    );
    assert_eq!(
        parse_rule_opacity("1 1").unwrap().unwrap().active_milli,
        1000
    );
    assert_eq!(
        parse_rule_opacity("0.75 0.75")
            .unwrap()
            .unwrap()
            .inactive_milli,
        750
    );
    assert_eq!(
        parse_rule_opacity("1.0 override 1.0 override").unwrap(),
        Some(RuleOpacity {
            active_milli: 1000,
            inactive_milli: 1000,
            active_override: true,
            inactive_override: true,
        })
    );
    assert!(parse_rule_opacity("0.5 override 1 1").is_err());
    for bad in [
        "1",
        "1 2",
        "-1 1",
        "0.1234 1",
        "1.0 override",
        "override 1 1",
        "1 override override 1",
        ".5 1",
        "1. 1",
        "1 1 extra",
    ] {
        assert!(parse_rule_opacity(bad).is_err(), "accepted opacity {bad:?}");
    }

    let rule_line = |unsupported: &str, opacity: &str| {
        [
            "rule",
            "terminal",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "0",
            unsupported,
            opacity,
        ]
        .join("\t")
    };
    let mut text = shim_text(&[]);
    text.push_str(&rule_line("0", "0.985 0.96"));
    text.push('\n');
    let report = parse_shim_output(&text).expect("17-field opacity rule");
    assert_eq!(report.window_rules.len(), 1);
    assert_eq!(
        report.window_rules[0].props.opacity.unwrap().active_milli,
        985
    );
    let mut bad = shim_text(&[]);
    bad.push_str(&rule_line("0", "2 1"));
    bad.push('\n');
    assert!(parse_shim_output(&bad).is_err());

    let rule = |class: &str, match_tag: &str, tag: &str, props: RuleProps| WindowRule {
        name: String::new(),
        enabled: true,
        match_class: class.to_string(),
        match_title: String::new(),
        match_initial_title: String::new(),
        match_tag: match_tag.to_string(),
        match_workspace: String::new(),
        match_modal: None,
        tag: tag.to_string(),
        props,
    };
    let opacity_props = |active, inactive, override_both| RuleProps {
        opacity: Some(RuleOpacity {
            active_milli: active,
            inactive_milli: inactive,
            active_override: override_both,
            inactive_override: override_both,
        }),
        ..RuleProps::default()
    };
    let rules = [
        rule("foot", "", "+terminal", opacity_props(985, 960, false)),
        rule("foot", "", "+transparent-window", RuleProps::default()),
        rule(
            "",
            "transparent",
            "+transparent-window",
            opacity_props(750, 750, false),
        ),
        rule(
            "",
            "transparent-window",
            "",
            opacity_props(1000, 1000, true),
        ),
        rule("foot", "", "", opacity_props(500, 500, false)),
    ];
    let (compiled, rejected) = policy::compile_rules(&rules);
    assert_eq!((compiled.len(), rejected), (5, 0));
    let first = policy::evaluate(&compiled, "foot", "", (320, 240));
    assert_eq!(first.opacity, Some((1000, 1000)));
    assert_eq!(
        first.tags,
        vec!["terminal*".to_string(), "transparent-window*".to_string()]
    );
    let reeval = policy::evaluate_with_tags(
        &compiled,
        "foot",
        "",
        &["transparent".to_string()],
        (320, 240),
    );
    assert_eq!(reeval.opacity, Some((1000, 1000)));
    assert!(reeval.tags.contains(&"transparent".to_string()));
    assert!(reeval.tags.contains(&"transparent-window*".to_string()));
    // Override opacity wins over later non-override rules; no rule opacity => None.
    let (compiled, _) = policy::compile_rules(&[
        rule("x", "", "", opacity_props(750, 750, false)),
        rule("x", "", "", opacity_props(1000, 1000, true)),
        rule("x", "", "", opacity_props(500, 500, false)),
    ]);
    assert_eq!(
        policy::evaluate(&compiled, "x", "", (320, 240)).opacity,
        Some((1000, 1000))
    );
    let (compiled, _) = policy::compile_rules(&[rule("x", "", "+t", RuleProps::default())]);
    assert_eq!(
        policy::evaluate(&compiled, "x", "", (320, 240)).opacity,
        None
    );

    let request = encode_policy_request_with(
        7,
        2,
        3,
        "foot",
        "term",
        Some(&["transparent".to_string()]),
        320,
        240,
        None,
    )
    .unwrap();
    assert!(request.starts_with("policy? 7 2 3 "));
    let parsed = parse_policy_request(&request).unwrap();
    assert_eq!(parsed.tags, vec!["transparent".to_string()]);
    assert_eq!(parsed.monitor, Some((320, 240)));
    assert!(parse_policy_request(&request.replace(" 7 ", " 0 ")).is_err());
    let result = PolicyResult {
        opacity: Some((985, 960)),
        ..PolicyResult::default()
    };
    let line = encode_policy_result(9, 4, &result).unwrap();
    assert_eq!(parse_policy_result(&line).unwrap(), (9, 4, result));
    assert!(parse_policy_result(&line.replace(" 985 960", " 985 1001")).is_err());
    assert!(encode_policy_result(
        1,
        1,
        &PolicyResult {
            opacity: Some((1001, 1000)),
            ..PolicyResult::default()
        }
    )
    .is_err());
}

#[test]
fn rule_expression_grammar_limits_rounding_and_pinned_values_are_bounded() {
    let vars = rule_expr::ExprVars::new(320.0, 240.0, 600.0, 338.0);
    let eval = |text: &str| rule_expr::evaluate_expression(text, &vars);
    assert_eq!(eval("1 + 2 * 3").unwrap(), 7.0);
    assert_eq!(eval("(1+2)*3").unwrap(), 9.0);
    assert_eq!(eval("10-4-3").unwrap(), 3.0);
    assert_eq!(eval("24/4/2").unwrap(), 3.0);
    assert_eq!(eval("-2*-3").unwrap(), 6.0);
    assert_eq!(eval("--2").unwrap(), 2.0);
    assert_eq!(eval("+4").unwrap(), 4.0);
    assert_eq!(eval("-(-2)").unwrap(), 2.0);
    assert_eq!(eval("2.50").unwrap(), 2.5);
    assert_eq!(eval("max(1, min(3, monitor_h / 100))").unwrap(), 2.4);
    assert!((eval("min(1100,monitor_w*0.64)").unwrap() - 204.8).abs() < 1e-9);
    assert_eq!(eval("window_w - window_h").unwrap(), 262.0);
    assert_eq!(eval("monitor_w").unwrap(), 320.0);
    let unknown = rule_expr::ExprVars::unknown_window(320.0, 240.0);
    for expr in [
        "window_w",
        "window_h",
        "window_w / 2",
        "window_h * 2",
        "(monitor_w-window_w)/2",
        "min(window_w, 100)",
    ] {
        assert_eq!(
            rule_expr::evaluate_expression(expr, &unknown),
            Err(rule_expr::WINDOW_SIZE_UNKNOWN.to_string()),
            "unknown window expression {expr:?}"
        );
    }
    assert_eq!(
        rule_expr::evaluate_expression("monitor_w / 2", &unknown),
        Ok(160.0)
    );
    let known = rule_expr::ExprVars::new(320.0, 240.0, 300.0, 220.0);
    assert_eq!(
        rule_expr::evaluate_expression("(monitor_w-window_w)/2", &known),
        Ok(10.0)
    );
    assert_eq!(
        rule_expr::evaluate_size_pair(
            &("window_w/2".to_string(), "window_h/2".to_string()),
            &unknown
        ),
        Err(rule_expr::WINDOW_SIZE_UNKNOWN.to_string())
    );
    assert_eq!(
        rule_expr::evaluate_move_pair(
            &("(monitor_w-window_w)/2".to_string(), "0".to_string()),
            &unknown
        ),
        Err(rule_expr::WINDOW_SIZE_UNKNOWN.to_string())
    );

    for bad in [
        "",
        " ",
        "1/0",
        "1/(2-2)",
        "0/0",
        "foo",
        "monitor_x",
        "min(1)",
        "min(1,2,3)",
        "min(1,)",
        "max()",
        "1e3",
        "1.",
        ".5",
        "1..2",
        "1+",
        "(1",
        "1)",
        "1 2",
        "monitor_w;",
        "$",
        "\t1",
        "1\n",
        "monitor_w*",
    ] {
        assert!(eval(bad).is_err(), "accepted expression {bad:?}");
    }
    let too_long = format!("{}1", "1+".repeat(32));
    assert!(too_long.len() > 64);
    assert!(eval(&too_long).is_err());
    let deep = format!("{}1{}", "(".repeat(20), ")".repeat(20));
    assert!(eval(&deep).is_err());
    let digits = "9".repeat(10);
    assert!(eval(&digits).is_err());

    assert_eq!(rule_expr::round_half_away(0.5), 1.0);
    assert_eq!(rule_expr::round_half_away(-0.5), -1.0);
    assert_eq!(rule_expr::round_half_away(1.5), 2.0);
    assert_eq!(rule_expr::round_half_away(-1.5), -2.0);
    assert_eq!(rule_expr::round_half_away(38.4), 38.0);
    assert_eq!(rule_expr::round_half_away(-38.4), -38.0);

    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    let monitor = rule_expr::ExprVars::new(320.0, 240.0, 0.0, 0.0);
    assert_eq!(
        rule_expr::evaluate_size_pair(&pair("(monitor_h*4/25)", "(monitor_h*9/50)"), &monitor),
        Ok((38, 43))
    );
    assert_eq!(
        rule_expr::evaluate_move_pair(
            &pair(
                "(monitor_w-monitor_h*4/25-40)",
                "(monitor_h-monitor_h*9/50-40)"
            ),
            &monitor
        ),
        Ok((242, 157))
    );
    assert_eq!(
        rule_expr::evaluate_size_pair(&pair("(monitor_h*2/9)", "(monitor_h/4)"), &monitor),
        Ok((53, 60))
    );
    assert_eq!(
        rule_expr::evaluate_size_pair(&pair("(monitor_h*3/10)", "(monitor_h*27/80)"), &monitor),
        Ok((72, 81))
    );
    let pip = rule_expr::ExprVars::new(320.0, 240.0, 600.0, 338.0);
    assert_eq!(
        rule_expr::evaluate_move_pair(&pair("(monitor_w-window_w-40)", "(monitor_h*0.04)"), &pip),
        Ok((-320, 10))
    );
    assert_eq!(
        rule_expr::evaluate_move_pair(
            &pair("(monitor_w-window_w-40)", "(monitor_h-window_h-40)"),
            &pip
        ),
        Ok((-320, -138))
    );
    let modes = rule_expr::ExprVars::new(320.0, 240.0, 205.0, 163.0);
    assert_eq!(
        rule_expr::evaluate_size_pair(
            &pair("min(1100,monitor_w*0.64)", "min(760,monitor_h*0.68)"),
            &monitor
        ),
        Ok((205, 163))
    );
    assert_eq!(
        rule_expr::evaluate_move_pair(
            &pair(
                "(monitor_w-min(1100,monitor_w*0.64))/2+(0)",
                "(monitor_h-min(760,monitor_h*0.68))/2+(0)"
            ),
            &modes
        ),
        Ok((58, 38))
    );

    assert_eq!(
        rule_expr::evaluate_size_pair(&pair("1", "4096"), &monitor),
        Ok((1, 4096))
    );
    assert!(rule_expr::evaluate_size_pair(&pair("0", "1"), &monitor).is_err());
    assert!(rule_expr::evaluate_size_pair(&pair("4097", "1"), &monitor).is_err());
    assert!(rule_expr::evaluate_size_pair(&pair("999999999*999999999", "1"), &monitor).is_err());
    assert_eq!(
        rule_expr::evaluate_move_pair(&pair("-16384", "16384"), &monitor),
        Ok((-16384, 16384))
    );
    assert!(rule_expr::evaluate_move_pair(&pair("16385", "0"), &monitor).is_err());
    assert!(rule_expr::evaluate_move_pair(&pair("-16385", "0"), &monitor).is_err());
}

#[test]
fn rule_lines_19_and_20_fields_parse_expressions_and_pin_bounded() {
    let rule_text = |size_expr: &str, move_expr: &str, pin: Option<&str>| {
        let mut fields: Vec<String> = vec![
            "rule".to_string(),
            "WebcamOverlay-small".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            "0".to_string(),
            "".to_string(),
            size_expr.to_string(),
            move_expr.to_string(),
        ];
        if let Some(pin) = pin {
            fields.push(pin.to_string());
        }
        fields.join("\t")
    };
    let parse = |line: &str| {
        let mut text = shim_text(&[]);
        text.push_str(line);
        text.push('\n');
        parse_shim_output(&text)
    };
    let size_expr = "(monitor_h*4/25)|(monitor_h*9/50)";
    let move_expr = "(monitor_w-window_w-40)|(monitor_h*0.04)";
    let report = parse(&rule_text(size_expr, move_expr, Some("1"))).expect("20-field rule");
    let props = &report.window_rules[0].props;
    assert_eq!(
        props.size_expr,
        Some((
            "(monitor_h*4/25)".to_string(),
            "(monitor_h*9/50)".to_string()
        ))
    );
    assert_eq!(
        props.move_expr,
        Some((
            "(monitor_w-window_w-40)".to_string(),
            "(monitor_h*0.04)".to_string()
        ))
    );
    assert_eq!(props.pin, Some(true));
    let report = parse(&rule_text("", "", Some("0"))).expect("20-field empty exprs");
    assert_eq!(report.window_rules[0].props.size_expr, None);
    assert_eq!(report.window_rules[0].props.move_expr, None);
    assert_eq!(report.window_rules[0].props.pin, Some(false));
    let report = parse(&rule_text(size_expr, move_expr, None)).expect("19-field rule");
    assert_eq!(report.window_rules[0].props.pin, None);
    assert!(report.window_rules[0].props.size_expr.is_some());

    let long = "1".repeat(65);
    for bad in [
        rule_text("1|2|3", move_expr, Some("1")),
        rule_text("|1", move_expr, Some("1")),
        rule_text("1|", move_expr, Some("1")),
        rule_text("a$b|1", move_expr, Some("1")),
        rule_text("a\tb|1", move_expr, Some("1")),
        rule_text(&format!("{long}|1"), move_expr, Some("1")),
        rule_text(size_expr, move_expr, Some("2")),
        rule_text(size_expr, move_expr, Some("1\textra")),
    ] {
        assert!(parse(&bad).is_err(), "accepted rule line {bad:?}");
    }
    let fields: Vec<String> = rule_text(size_expr, move_expr, Some("1"))
        .split('\t')
        .map(str::to_string)
        .collect();
    let eighteen = fields[..18].to_vec();
    assert!(
        parse(&eighteen.join("\t")).is_err(),
        "18-field rule accepted"
    );
    let mut twenty_one = fields.clone();
    twenty_one.push("extra".to_string());
    assert!(
        parse(&twenty_one.join("\t")).is_err(),
        "21-field rule accepted"
    );
}

#[test]
fn ordered_policy_evaluates_size_move_expressions_pin_and_window_size() {
    let rule = |class: &str, props: RuleProps| WindowRule {
        name: String::new(),
        enabled: true,
        match_class: class.to_string(),
        match_title: String::new(),
        match_initial_title: String::new(),
        match_tag: String::new(),
        match_workspace: String::new(),
        match_modal: None,
        tag: String::new(),
        props,
    };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    let webcam = [
        rule(
            "WebcamOverlay-small",
            RuleProps {
                size_expr: Some(pair("(monitor_h*4/25)", "(monitor_h*9/50)")),
                move_expr: Some(pair(
                    "(monitor_w-monitor_h*4/25-40)",
                    "(monitor_h-monitor_h*9/50-40)",
                )),
                ..RuleProps::default()
            },
        ),
        rule(
            "WebcamOverlay-small",
            RuleProps {
                float: Some(true),
                pin: Some(true),
                no_initial_focus: Some(true),
                ..RuleProps::default()
            },
        ),
    ];
    let (compiled, rejected) = policy::compile_rules(&webcam);
    assert_eq!((compiled.len(), rejected), (2, 0));
    let result = policy::evaluate(
        &compiled,
        "WebcamOverlay-small",
        "WebcamOverlay",
        (320, 240),
    );
    assert!(result.floating);
    assert!(result.pinned);
    assert!(result.no_initial_focus);
    assert_eq!(result.size, Some((38, 43)));
    assert_eq!(result.move_to, Some((242, 157)));
    assert_eq!(result.unsupported, 0);

    let pip = [
        rule(
            "pip",
            RuleProps {
                size: Some((600, 338)),
                move_expr: Some(pair("(monitor_w-window_w-40)", "(monitor_h-window_h-40)")),
                ..RuleProps::default()
            },
        ),
        rule(
            "pip",
            RuleProps {
                center: Some(true),
                pin: Some(true),
                ..RuleProps::default()
            },
        ),
    ];
    let (compiled, _) = policy::compile_rules(&pip);
    let result = policy::evaluate(&compiled, "pip", "", (320, 240));
    assert_eq!(result.size, Some((600, 338)));
    assert_eq!(result.move_to, Some((-320, -138)));
    assert!(result.pinned);
    assert!(result.center);

    let last_wins = [
        rule(
            "x",
            RuleProps {
                size: Some((100, 200)),
                move_to: Some((1, 2)),
                pin: Some(true),
                ..RuleProps::default()
            },
        ),
        rule(
            "x",
            RuleProps {
                size_expr: Some(pair("monitor_w/2", "monitor_h/2")),
                move_expr: Some(pair("monitor_w-window_w-40", "monitor_h*0.04")),
                pin: Some(false),
                ..RuleProps::default()
            },
        ),
    ];
    let (compiled, _) = policy::compile_rules(&last_wins);
    let result = policy::evaluate(&compiled, "x", "", (320, 240));
    assert_eq!(result.size, Some((160, 120)));
    assert_eq!(result.move_to, Some((120, 10)));
    assert!(!result.pinned);

    let no_size = rule(
        "x",
        RuleProps {
            move_expr: Some(pair("(monitor_w-window_w-40)", "(monitor_h-window_h-40)")),
            ..RuleProps::default()
        },
    );
    let (compiled, _) = policy::compile_rules(&[no_size]);
    let result = policy::evaluate(&compiled, "x", "", (320, 240));
    assert_eq!(result.size, None);
    assert_eq!(
        result.move_to, None,
        "unknown window dimensions must not silently substitute zero"
    );
    assert!(result.deferred);
    assert_eq!(result.unsupported, 0);
    let resolved =
        policy::evaluate_with_tags_window(&compiled, "x", "", &[], (320, 240), Some((300, 220)));
    assert_eq!(resolved.size, None);
    assert_eq!(resolved.move_to, Some((-20, -20)));
    assert!(!resolved.deferred);
    let centered = rule(
        "x",
        RuleProps {
            move_expr: Some(pair("(monitor_w-window_w)/2", "(monitor_h-window_h)/2")),
            ..RuleProps::default()
        },
    );
    let (compiled, _) = policy::compile_rules(&[centered]);
    assert!(policy::evaluate(&compiled, "x", "", (320, 240)).deferred);
    let resolved =
        policy::evaluate_with_tags_window(&compiled, "x", "", &[], (320, 240), Some((300, 220)));
    assert_eq!(resolved.move_to, Some((10, 10)));
    assert!(!resolved.deferred);

    let invalid = rule(
        "bad",
        RuleProps {
            size_expr: Some(pair("1+", "2")),
            move_expr: Some(pair("1/0", "1")),
            unsupported: 1,
            ..RuleProps::default()
        },
    );
    let (compiled, rejected) = policy::compile_rules(&[invalid]);
    assert_eq!((compiled.len(), rejected), (1, 0));
    let result = policy::evaluate(&compiled, "bad", "", (320, 240));
    assert_eq!(result.size, None);
    assert_eq!(result.move_to, None);
    assert_eq!(result.unsupported, 3);

    let out_of_range = rule(
        "bad",
        RuleProps {
            size_expr: Some(pair("5000", "100")),
            move_expr: Some(pair("16385", "0")),
            ..RuleProps::default()
        },
    );
    let (compiled, _) = policy::compile_rules(&[out_of_range]);
    let result = policy::evaluate(&compiled, "bad", "", (320, 240));
    assert_eq!(result.size, None);
    assert_eq!(result.move_to, None);
    assert_eq!(result.unsupported, 2);
    assert!(!result.deferred);
    let size_defaults = rule(
        "x",
        RuleProps {
            size: Some((600, 338)),
            move_expr: Some(pair("(monitor_w-window_w-40)", "(monitor_h-window_h-40)")),
            ..RuleProps::default()
        },
    );
    let (compiled, _) = policy::compile_rules(&[size_defaults]);
    let result = policy::evaluate(&compiled, "x", "", (320, 240));
    assert_eq!(result.size, Some((600, 338)));
    assert_eq!(result.move_to, Some((-320, -138)));
    assert!(!result.deferred);
}

#[test]
fn policy_request_monitor_dimensions_and_legacy_fail_closed_are_bounded() {
    let request = encode_policy_request(7, 2, 3, "foot", "term", 320, 240).unwrap();
    assert_eq!(request.split_whitespace().count(), 8);
    let parsed = parse_policy_request(&request).unwrap();
    assert_eq!(parsed.monitor, Some((320, 240)));
    assert!(parsed.tags.is_empty());
    assert_eq!(parsed.window, None);
    let with_window = encode_policy_request_with(
        7,
        2,
        3,
        "foot",
        "term",
        None,
        320,
        240,
        Some(Some((300, 220))),
    )
    .unwrap();
    assert_eq!(with_window.split_whitespace().count(), 10);
    let parsed = parse_policy_request(&with_window).unwrap();
    assert_eq!(parsed.window, Some((300, 220)));
    let unknown_window =
        encode_policy_request_with(7, 2, 3, "foot", "term", None, 320, 240, Some(None)).unwrap();
    assert!(unknown_window.ends_with(" - -"));
    assert_eq!(parse_policy_request(&unknown_window).unwrap().window, None);
    let tagged_window = encode_policy_request_with(
        7,
        2,
        3,
        "foot",
        "term",
        Some(&["keep".to_string()]),
        320,
        240,
        Some(Some((296, 216))),
    )
    .unwrap();
    assert_eq!(tagged_window.split_whitespace().count(), 11);
    let parsed = parse_policy_request(&tagged_window).unwrap();
    assert_eq!(parsed.tags, vec!["keep".to_string()]);
    assert_eq!(parsed.window, Some((296, 216)));
    assert!(
        encode_policy_request_with(1, 1, 1, "a", "b", None, 320, 240, Some(Some((0, 10)))).is_err()
    );
    assert!(
        encode_policy_request_with(1, 1, 1, "a", "b", None, 320, 240, Some(Some((10, 16385))))
            .is_err()
    );
    let request = encode_policy_request_with(
        7,
        2,
        3,
        "foot",
        "term",
        Some(&["transparent".to_string()]),
        320,
        240,
        None,
    )
    .unwrap();
    assert_eq!(request.split_whitespace().count(), 9);
    let parsed = parse_policy_request(&request).unwrap();
    assert_eq!(parsed.monitor, Some((320, 240)));
    assert_eq!(parsed.tags, vec!["transparent".to_string()]);

    for legacy in ["policy? 7 2 3 - -", "policy? 7 2 3 - - -"] {
        let parsed = parse_policy_request(legacy).unwrap();
        assert_eq!(parsed.monitor, None);
        assert!(parsed.tags.is_empty());
        assert_eq!(parsed.window, None);
        let rule = WindowRule {
            name: String::new(),
            enabled: true,
            match_class: String::new(),
            match_title: String::new(),
            match_initial_title: String::new(),
            match_tag: String::new(),
            match_workspace: String::new(),
            match_modal: None,
            tag: String::new(),
            props: RuleProps {
                size_expr: Some(("100".to_string(), "200".to_string())),
                ..RuleProps::default()
            },
        };
        let (compiled, _) = policy::compile_rules(&[rule]);
        assert_eq!(
            policy::evaluate_request(&compiled, &parsed),
            Err("missing_monitor")
        );
    }
    let valid = parse_policy_request("policy? 7 2 3 - - 320 240").unwrap();
    let rule = WindowRule {
        name: String::new(),
        enabled: true,
        match_class: String::new(),
        match_title: String::new(),
        match_initial_title: String::new(),
        match_tag: String::new(),
        match_workspace: String::new(),
        match_modal: None,
        tag: String::new(),
        props: RuleProps {
            size_expr: Some(("monitor_w/2".to_string(), "monitor_h/2".to_string())),
            ..RuleProps::default()
        },
    };
    let (compiled, _) = policy::compile_rules(&[rule]);
    let result = policy::evaluate_request(&compiled, &valid).unwrap();
    assert_eq!(result.size, Some((160, 120)));

    for bad in [
        "policy? 7 2 3 - - 0 240",
        "policy? 7 2 3 - - 320 16385",
        "policy? 7 2 3 - - 0320 240",
        "policy? 7 2 3 - - 320",
        "policy? 7 2 3 - - 320 240 9",
        "policy? 7 2 3 - - zz 320 240",
        "policy? 7 2 3 - - - 0",
        "policy? 7 2 3 - - 320 240 x",
        "policy? 7 2 3 - - 320 240 - 10",
        "policy? 7 2 3 - - 320 240 0 10",
        "policy? 7 2 3 - - 320 240 10 16385",
        "policy? 7 2 3 - - 320 240 10 10 x",
    ] {
        assert!(
            parse_policy_request(bad).is_err(),
            "accepted malformed policy request {bad:?}"
        );
    }

    let result = PolicyResult {
        opacity: Some((985, 960)),
        pinned: true,
        ..PolicyResult::default()
    };
    let line = encode_policy_result(9, 4, &result).unwrap();
    let parts: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(parts.len(), 15);
    assert_eq!(parse_policy_result(&line).unwrap(), (9, 4, result.clone()));
    let legacy_14 = parts[..14].join(" ");
    let parsed = parse_policy_result(&legacy_14).unwrap();
    assert_eq!(parsed.2.opacity, Some((985, 960)));
    assert!(!parsed.2.pinned);
    let legacy_12 = parts[..12].join(" ");
    let parsed = parse_policy_result(&legacy_12).unwrap();
    assert_eq!(parsed.2.opacity, None);
    assert!(!parsed.2.pinned);
    assert!(!parsed.2.deferred);
    let bad_pin = format!("{} 2", parts[..14].join(" "));
    assert!(parse_policy_result(&bad_pin).is_err());
    let bad_count = format!("{} extra", line);
    assert!(parse_policy_result(&bad_count).is_err());
    let deferred_result = PolicyResult {
        move_to: Some((10, 10)),
        deferred: true,
        ..PolicyResult::default()
    };
    let deferred_line = encode_policy_result(9, 4, &deferred_result).unwrap();
    assert_eq!(deferred_line.split_whitespace().count(), 16);
    assert_eq!(
        parse_policy_result(&deferred_line).unwrap(),
        (9, 4, deferred_result)
    );
    assert!(!parse_policy_result(&line).unwrap().2.deferred);
}

#[cfg(feature = "lab-hooks")]
#[test]
fn unrelated_pending_map_policy_keeps_other_window_snapshot_incremental() {
    const W: u32 = 40;
    const H: u32 = 30;
    const PATCH: (u32, u32, u32, u32) = (4, 4, 8, 8);
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(&mut adapter, 1, &["cfg window.rules 1"]);
    assert_eq!(
        ok,
        "ok install token=1 gen=1 records=0 native=0 aliases=0 defaults=0\n"
    );
    sess.wait_status(
        |s| s.get("adapter_rules") == Some(&"1".to_string()),
        T,
        "rules active",
    );
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.set_app_id("pikes.alpha");
    a.set_title("Alpha");
    let (seq_a, rel_a) = a
        .begin_solid([0x20, 0x40, 0x60, 0xFF], W, H)
        .expect("begin a");
    let req_a = parse_policy_request(adapter.recv().trim()).expect("policy request a");
    let reply_a =
        encode_policy_result(req_a.token, req_a.generation, &PolicyResult::default()).unwrap();
    adapter.send(&format!("{reply_a}\n"));
    a.wait_callback(seq_a, T).expect("a callback");
    a.wait_released(rel_a + 1, T).expect("a release");
    sess.wait_status(
        |s| {
            s.get("adapter_policy_pending") == Some(&"0".to_string())
                && s.get("in_flight") == Some(&"0".to_string())
                && s.get("pending_callbacks") == Some(&"0".to_string())
        },
        T,
        "a mapped quiet",
    );
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    b.set_app_id("pikes.beta");
    b.set_title("Beta");
    let (seq_b, rel_b) = b
        .begin_solid([0x90, 0x30, 0x50, 0xFF], W, H)
        .expect("begin b");
    let req_b = parse_policy_request(adapter.recv().trim()).expect("policy request b");
    sess.wait_status(
        |s| s.get("adapter_policy_pending") == Some(&"1".to_string()),
        T,
        "b policy pending",
    );
    let full_before = sess.val_u64("snapshot_full_copies");
    let created_before = sess.val_u64("snapshots_created");
    let copied_before = sess.val_u64("snapshot_bytes_copied");
    let incremental_before = sess.val_u64("snapshot_incremental_updates");
    a.commit_solid_region([0xC0, 0x40, 0x30, 0xFF], W, H, PATCH, T)
        .expect("a partial while b policy pending");
    let st = sess.wait_status(
        |s| {
            s.get("in_flight") == Some(&"0".to_string())
                && s.get("pending_callbacks") == Some(&"0".to_string())
        },
        T,
        "a update quiet while b pending",
    );
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - copied_before,
        u64::from(PATCH.2 * PATCH.3 * 4),
        "unrelated pending map must not force a full copy of window a"
    );
    assert_eq!(sess.val_u64("snapshot_full_copies"), full_before);
    assert_eq!(sess.val_u64("snapshots_created"), created_before);
    assert_eq!(
        sess.val_u64("snapshot_incremental_updates"),
        incremental_before + 1
    );
    assert_eq!(st["adapter_policy_pending"], "1");
    let reply_b =
        encode_policy_result(req_b.token, req_b.generation, &PolicyResult::default()).unwrap();
    adapter.send(&format!("{reply_b}\n"));
    b.wait_callback(seq_b, T).expect("b callback");
    b.wait_released(rel_b + 1, T).expect("b release");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_pre_map_policy_applies_and_falls_back_bounded() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(&mut adapter, 1, &["cfg window.rules 1"]);
    assert_eq!(
        ok,
        "ok install token=1 gen=1 records=0 native=0 aliases=0 defaults=0\n"
    );
    let status = sess.wait_status(
        |s| s.get("adapter_rules") == Some(&"1".to_string()),
        T,
        "rule capability accepted",
    );
    assert_eq!(status["adapter_policy_pending"], "0");

    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.set_app_id("org.omarchy.about");
    a.set_title("About");
    let (seq_a, released_a) = a.begin_solid([0x10, 0x20, 0x30, 0xFF], 160, 120).unwrap();
    let request = parse_policy_request(adapter.recv().trim()).expect("policy request a");
    assert_eq!(request.class, "org.omarchy.about");
    assert_eq!(request.title, "About");
    assert_eq!(request.generation, 1);
    assert_eq!(request.workspace, 1);
    assert_eq!(sess.status()["adapter_policy_pending"], "1");
    let result = PolicyResult {
        tags: vec!["floating-window*".to_string(), "terminal*".to_string()],
        floating: true,
        center: true,
        size: Some((200, 100)),
        move_to: Some((10, 20)),
        mode: PolicyMode::None,
        border_size: Some(0),
        no_initial_focus: false,
        opacity: None,
        pinned: false,
        unsupported: 2,
        deferred: false,
        ..PolicyResult::default()
    };
    let reply = encode_policy_result(request.token, request.generation, &result).unwrap();
    adapter.send(&format!("{reply}\n"));
    a.wait_callback(seq_a, T).expect("a frame callback");
    a.wait_released(released_a + 1, T).expect("a release");
    let status = sess.wait_status(
        |s| {
            s.get("adapter_policy_ok") == Some(&"1".to_string())
                && parse_wm_layout(s).is_ok_and(|l| {
                    l.len() == 1
                        && l[0].visible
                        && l[0].x == 10
                        && l[0].y == 20
                        && l[0].tile_w == 200
                        && l[0].tile_h == 100
                        && l[0].configured_w == 200
                        && l[0].configured_h == 100
                })
        },
        T,
        "policy geometry applied",
    );
    assert_eq!(status["adapter_policy_unsupported"], "2");
    assert_eq!(status["adapter_policy_pending"], "0");
    let lay = parse_wm_layout(&status).unwrap();
    let key_a = lay[0].key();
    let state = sess.ctl("omarchy-state");
    assert!(
        state.contains(&format!("window_tags={key_a},floating-window*,terminal*\n")),
        "state missing authority tags: {state}"
    );
    // Malformed reply for the matching token falls back to default tiled.
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    b.set_app_id("pikes.beta");
    b.set_title("Beta");
    let (seq_b, released_b) = b.begin_solid([0x40, 0x50, 0x60, 0xFF], 160, 120).unwrap();
    let request_b = parse_policy_request(adapter.recv().trim()).expect("policy request b");
    adapter.send(&format!("policy {} 1broken\n", request_b.token));
    b.wait_callback(seq_b, T).expect("b fallback callback");
    b.wait_released(released_b + 1, T)
        .expect("b fallback release");
    let status = sess.wait_status(
        |s| s.get("adapter_policy_fallback_malformed") == Some(&"1".to_string()),
        T,
        "malformed fallback",
    );
    assert!(parse_wm_layout(&status).is_ok_and(|l| l.len() == 2 && !l[1].x.eq(&200)));

    // Stale generation reply falls back to default tiled.
    let mut c = WmFixtureClient::connect(&sess.socket_path, false).expect("connect c");
    c.set_app_id("pikes.gamma");
    c.set_title("Gamma");
    let (seq_c, released_c) = c.begin_solid([0x70, 0x80, 0x90, 0xFF], 160, 120).unwrap();
    let request_c = parse_policy_request(adapter.recv().trim()).expect("policy request c");
    let stale = encode_policy_result(request_c.token, 99, &PolicyResult::default()).unwrap();
    adapter.send(&format!("{stale}\n"));
    c.wait_callback(seq_c, T).expect("c stale callback");
    c.wait_released(released_c + 1, T).expect("c stale release");
    sess.wait_status(
        |s| s.get("adapter_policy_fallback_stale") == Some(&"1".to_string()),
        T,
        "stale fallback",
    );

    // Missing reply expires at the bounded deadline and maps default tiled.
    let mut d = WmFixtureClient::connect(&sess.socket_path, false).expect("connect d");
    d.set_app_id("pikes.delta");
    d.set_title("Delta");
    let (seq_d, released_d) = d.begin_solid([0xA0, 0xB0, 0xC0, 0xFF], 160, 120).unwrap();
    let _request_d = parse_policy_request(adapter.recv().trim()).expect("policy request d");
    d.wait_callback(seq_d, T).expect("d timeout callback");
    d.wait_released(released_d + 1, T)
        .expect("d timeout release");
    sess.wait_status(
        |s| s.get("adapter_policy_fallback_timeout") == Some(&"1".to_string()),
        T,
        "timeout fallback",
    );

    // Adapter disconnect while pending maps default immediately.
    let mut e = WmFixtureClient::connect(&sess.socket_path, false).expect("connect e");
    e.set_app_id("pikes.epsilon");
    e.set_title("Epsilon");
    let (seq_e, released_e) = e.begin_solid([0xD0, 0xE0, 0xF0, 0xFF], 160, 120).unwrap();
    let _request_e = parse_policy_request(adapter.recv().trim()).expect("policy request e");
    adapter
        .stream
        .shutdown(Shutdown::Both)
        .expect("shutdown adapter");
    e.wait_callback(seq_e, T)
        .expect("e disconnect fallback callback");
    e.wait_released(released_e + 1, T)
        .expect("e disconnect fallback release");
    let status = sess.wait_status(
        |s| s.get("adapter_policy_fallback_disconnected") == Some(&"1".to_string()),
        T,
        "disconnect fallback",
    );
    let layout = parse_wm_layout(&status).unwrap();
    assert_eq!(layout.len(), 5);
    assert!(layout.iter().all(|entry| entry.visible));
    assert_eq!(
        layout.iter().filter(|entry| entry.focused).count(),
        1,
        "exactly one focused window"
    );
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_policy_border_fullscreen_maximize_worker_and_lock() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(
        &mut adapter,
        1,
        &[
            "cfg window.rules 1",
            "cfg general.layout dwindle",
            "cfg general.gaps_in 5",
            "cfg general.gaps_out 10",
            "cfg general.border_size 2",
        ],
    );
    assert!(ok.starts_with("ok install token=1 gen=1 records=0"), "{ok}");

    // Border override 0 on a tiled window: content reaches the work-area edge
    // and no border ring is drawn (pixel oracle).
    let col_a = [0x10, 0x20, 0x30, 0xFF];
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.set_app_id("pikes.border-zero");
    a.set_title("A");
    let (seq_a, released_a) = a.begin_solid(col_a, 160, 120).unwrap();
    let req_a = parse_policy_request(adapter.recv().trim()).expect("policy a");
    let res_a = PolicyResult {
        tags: vec!["border-zero*".to_string()],
        border_size: Some(0),
        ..PolicyResult::default()
    };
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(req_a.token, req_a.generation, &res_a).unwrap()
    ));
    a.wait_callback(seq_a, T).expect("a callback");
    a.wait_released(released_a + 1, T).expect("a release");
    let status = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 1
                    && l[0].x == 10
                    && l[0].y == 10
                    && l[0].tile_w == 300
                    && l[0].tile_h == 220
                    && l[0].configured_w == 300
                    && l[0].configured_h == 220
            })
        },
        T,
        "border override geometry",
    );
    let key_a = parse_wm_layout(&status).unwrap()[0].key();
    a.wait_toplevel_configure_states(300, 220, &[5, 6, 7, 8, 4], T)
        .expect("initial configure exact geometry");
    let expected_a = expected_solid_scene_with_borders(&[(
        SolidLayer {
            x: 10,
            y: 10,
            tile_w: 300,
            tile_h: 220,
            src_w: 160,
            src_h: 120,
            color: col_a,
        },
        None,
    )]);
    sess.wait_output_raw(1, &expected_a, T, "border_size=0 pixel oracle");
    assert!(sess
        .ctl("omarchy-state")
        .contains(&format!("window_tags={key_a},border-zero*\n")));

    // Worker SIGKILL preserves authority-owned tags and exact geometry/pixels.
    let pre_epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        T,
        "worker recovery after policy map",
    );
    assert_eq!(parse_wm_layout(&recovered).unwrap()[0].key(), key_a);
    assert_eq!(parse_wm_layout(&recovered).unwrap()[0].tile_w, 300);
    assert!(sess
        .ctl("omarchy-state")
        .contains(&format!("window_tags={key_a},border-zero*\n")));
    let new_epoch = sess.epoch();
    sess.wait_output_raw(new_epoch, &expected_a, T, "recovered exact frame");

    // Initial fullscreen and maximized policy modes with exact configures.
    let col_b = [0x40, 0x50, 0x60, 0xFF];
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    b.set_app_id("pikes.full");
    b.set_title("B");
    let (seq_b, released_b) = b.begin_solid(col_b, 160, 120).unwrap();
    let req_b = parse_policy_request(adapter.recv().trim()).expect("policy b");
    let res_b = PolicyResult {
        mode: PolicyMode::Fullscreen,
        ..PolicyResult::default()
    };
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(req_b.token, req_b.generation, &res_b).unwrap()
    ));
    b.wait_callback(seq_b, T).expect("b callback");
    b.wait_released(released_b + 1, T).expect("b release");
    b.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("fullscreen initial configure");
    let status = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.key() != key_a
                        && e.visible
                        && e.x == 0
                        && e.y == 0
                        && e.tile_w == 320
                        && e.tile_h == 240
                }) && s.get("wm_focus").is_some_and(|k| k != key_a.as_str())
            })
        },
        T,
        "fullscreen policy geometry",
    );
    let key_b = status["wm_focus"].clone();
    assert!(sess
        .ctl("omarchy-state")
        .contains(&format!("window_meta={key_b},")));

    let mut c = WmFixtureClient::connect(&sess.socket_path, false).expect("connect c");
    c.set_app_id("pikes.max");
    c.set_title("C");
    let (seq_c, released_c) = c.begin_solid([0x70, 0x80, 0x90, 0xFF], 160, 120).unwrap();
    let req_c = parse_policy_request(adapter.recv().trim()).expect("policy c");
    let res_c = PolicyResult {
        mode: PolicyMode::Maximized,
        ..PolicyResult::default()
    };
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(req_c.token, req_c.generation, &res_c).unwrap()
    ));
    c.wait_callback(seq_c, T).expect("c callback");
    c.wait_released(released_c + 1, T).expect("c release");
    c.wait_toplevel_configure_states(300, 220, &[1, 4], T)
        .expect("maximized initial configure");
    let status = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|e| {
                    e.visible
                        && e.focused
                        && e.x == 10
                        && e.y == 10
                        && e.tile_w == 300
                        && e.tile_h == 220
                })
            })
        },
        T,
        "maximize policy geometry",
    );
    assert_eq!(status["adapter_policy_ok"], "3");

    // Lock engagement cancels a pending policy without mapping; lock frame is
    // exact and afterwards no stale policy maps the window.
    let mut d = WmFixtureClient::connect(&sess.socket_path, false).expect("connect d");
    d.set_app_id("pikes.pending-lock");
    d.set_title("D");
    let (_seq_d, _released_d) = d.begin_solid([0xA0, 0xB0, 0xC0, 0xFF], 160, 120).unwrap();
    let _req_d = parse_policy_request(adapter.recv().trim()).expect("policy d");
    assert_eq!(sess.status()["adapter_policy_pending"], "1");
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    let locked = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("adapter_policy_pending") == Some(&"0".to_string())
                && s.get("adapter_policy_fallback_locked") == Some(&"1".to_string())
        },
        T,
        "lock cancels pending policy",
    );
    let locked_layout = parse_wm_layout(&locked).unwrap();
    assert_eq!(locked_layout.len(), 3, "pending window must not map");
    let lock_color = [0x12, 0x34, 0x56, 0xFF];
    let expected_lock = expected_solid_scene_with_borders(&[(
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: lock_color,
        },
        None,
    )]);
    sess.wait_output_raw(sess.epoch(), &expected_lock, T, "lock frame exact");
    drop(d);
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );
    assert_eq!(parse_wm_layout(&sess.status()).unwrap().len(), 3);
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_deferred_policy_uses_real_dimensions_and_is_lock_worker_safe() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(&mut adapter, 1, &["cfg window.rules 1"]);
    assert!(ok.starts_with("ok install token=1"), "install: {ok}");
    sess.wait_status(
        |s| s.get("adapter_rules") == Some(&"1".to_string()),
        T,
        "deferred rule capability accepted",
    );

    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.set_app_id("pikes.deferred-a");
    a.set_title("Deferred A");
    let col_a = [0x10, 0x20, 0x30, 0xFF];
    let (seq_a, released_a) = a.begin_solid(col_a, 160, 120).unwrap();
    let req_a = parse_policy_request(adapter.recv().trim()).expect("pre-map request a");
    assert_eq!(req_a.class, "pikes.deferred-a");
    assert_eq!(req_a.monitor, Some((320, 240)));
    assert_eq!(
        req_a.window, None,
        "pre-map window dimensions are explicitly unknown"
    );
    let deferred = PolicyResult {
        floating: true,
        deferred: true,
        ..PolicyResult::default()
    };
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(req_a.token, req_a.generation, &deferred).unwrap()
    ));
    a.wait_callback(seq_a, T).expect("a callback");
    a.wait_released(released_a + 1, T).expect("a release");
    let pre = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 1
                    && l[0].x == 53
                    && l[0].y == 40
                    && l[0].tile_w == 213
                    && l[0].tile_h == 160
            })
        },
        T,
        "deferred map default floating geometry",
    );
    let key_a = parse_wm_layout(&pre).unwrap()[0].key();
    let eval_a = parse_policy_request(adapter.recv().trim()).expect("post-map eval a");
    assert_eq!(eval_a.class, "pikes.deferred-a");
    assert_ne!(eval_a.token, req_a.token);
    assert_eq!(
        eval_a.window,
        Some((213, 160)),
        "deferred request carries real logical dimensions"
    );
    let resolved = PolicyResult {
        move_to: Some((10, 20)),
        ..PolicyResult::default()
    };
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(eval_a.token, eval_a.generation, &resolved).unwrap()
    ));
    let status = sess.wait_status(
        |s| {
            s.get("adapter_policy_eval_ok") == Some(&"1".to_string())
                && parse_wm_layout(s).is_ok_and(|l| {
                    l.len() == 1
                        && l[0].key() == key_a
                        && l[0].x == 10
                        && l[0].y == 20
                        && l[0].tile_w == 213
                        && l[0].tile_h == 160
                        && l[0].configured_w == 213
                        && l[0].configured_h == 160
                })
        },
        T,
        "deferred placement applied with real dimensions",
    );
    assert_eq!(status["adapter_policy_unsupported"], "0");

    // Worker SIGKILL preserves the authority-owned deferred placement.
    let pre_epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && parse_wm_layout(s).is_ok_and(|l| {
                    l.len() == 1
                        && l[0].key() == key_a
                        && l[0].x == 10
                        && l[0].y == 20
                        && l[0].tile_w == 213
                        && l[0].tile_h == 160
                })
        },
        T,
        "worker recovery with deferred placement",
    );
    assert_eq!(recovered["adapter_policy_unsupported"], "0");

    // A deferred eval cancelled by lock never applies a stale placement.
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    b.set_app_id("pikes.deferred-b");
    b.set_title("Deferred B");
    let (seq_b, released_b) = b.begin_solid([0x40, 0x50, 0x60, 0xFF], 160, 120).unwrap();
    let req_b = parse_policy_request(adapter.recv().trim()).expect("pre-map request b");
    assert_eq!(req_b.window, None);
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(req_b.token, req_b.generation, &deferred).unwrap()
    ));
    b.wait_callback(seq_b, T).expect("b callback");
    b.wait_released(released_b + 1, T).expect("b release");
    let eval_b = parse_policy_request(adapter.recv().trim()).expect("post-map eval b");
    assert_eq!(eval_b.window, Some((213, 160)));
    let pre_lock = parse_wm_layout(&sess.status()).expect("pre-lock layout");
    let key_b = pre_lock
        .iter()
        .find(|entry| entry.key() != key_a)
        .expect("b entry")
        .key();
    let b_geom = pre_lock
        .iter()
        .find(|entry| entry.key() == key_b)
        .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h))
        .expect("b geometry");
    assert_ne!(b_geom, (10, 20, 213, 160));
    let unsupported_before = sess.status()["adapter_policy_unsupported"]
        .parse::<u64>()
        .expect("unsupported count");
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("deferred lock fixture");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("deferred lock commit");
    lock.wait_locked(T).expect("deferred locked");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("adapter_policy_eval_pending") == Some(&"0".to_string())
                && s.get("adapter_policy_fallback_locked") == Some(&"1".to_string())
        },
        T,
        "lock cancels pending deferred eval",
    );
    let hidden = parse_wm_layout(&sess.status()).expect("locked layout");
    assert_eq!(hidden.len(), 2);
    let stale_reply = encode_policy_result(eval_b.token, eval_b.generation, &resolved).unwrap();
    adapter.send(&format!("{stale_reply}\n"));
    thread::sleep(Duration::from_millis(80));
    lock.unlock_and_destroy().expect("deferred unlock");
    let unlocked = sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "deferred unlocked",
    );
    assert_eq!(
        unlocked["adapter_policy_unsupported"]
            .parse::<u64>()
            .unwrap(),
        unsupported_before + 1,
        "cancelled deferred placement counted explicitly"
    );
    let after = parse_wm_layout(&sess.status()).expect("post-lock layout");
    assert_eq!(
        after
            .iter()
            .find(|entry| entry.key() == key_b)
            .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h)),
        Some(b_geom),
        "stale deferred reply must not apply after lock cancellation"
    );

    // Move-away safety: a deferred reply for a window that changed workspace
    // before resolution is not applied to its new placement.
    let mut c = WmFixtureClient::connect(&sess.socket_path, false).expect("connect c");
    c.set_app_id("pikes.deferred-c");
    c.set_title("Deferred C");
    let (seq_c, released_c) = c.begin_solid([0x70, 0x80, 0x90, 0xFF], 160, 120).unwrap();
    let req_c = parse_policy_request(adapter.recv().trim()).expect("pre-map request c");
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(req_c.token, req_c.generation, &deferred).unwrap()
    ));
    c.wait_callback(seq_c, T).expect("c callback");
    c.wait_released(released_c + 1, T).expect("c release");
    let eval_c = parse_policy_request(adapter.recv().trim()).expect("post-map eval c");
    assert_eq!(eval_c.window, Some((213, 160)));
    let state = sess.ctl("omarchy-state");
    let layout = parse_wm_layout(&sess.status()).expect("layout before c move");
    let key_c = layout
        .iter()
        .map(|entry| entry.key())
        .find(|key| *key != key_a.as_str() && *key != key_b.as_str())
        .expect("c key");
    let id_c = state_window_id(&state, &key_c);
    assert!(
        sess.ctl(&format!("omarchy-move-window {id_c} 2 nofollow"))
            .starts_with("ok"),
        "move deferred window c away"
    );
    let moved = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter()
                    .any(|entry| entry.key() == key_c && entry.workspace == 2)
            })
        },
        T,
        "deferred window c moved to workspace 2",
    );
    let c_geom = parse_wm_layout(&moved)
        .unwrap()
        .iter()
        .find(|entry| entry.key() == key_c)
        .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h))
        .expect("c moved geometry");
    let unsupported_before_c = moved["adapter_policy_unsupported"]
        .parse::<u64>()
        .expect("unsupported before c");
    let reply_c = encode_policy_result(eval_c.token, eval_c.generation, &resolved).unwrap();
    adapter.send(&format!("{reply_c}\n"));
    let after_c = sess.wait_status(
        |s| {
            s.get("adapter_policy_unsupported")
                .and_then(|v| v.parse::<u64>().ok())
                == Some(unsupported_before_c + 1)
        },
        T,
        "moved deferred reply counted unsupported",
    );
    assert_eq!(
        parse_wm_layout(&after_c)
            .unwrap()
            .iter()
            .find(|entry| entry.key() == key_c)
            .map(|entry| (entry.x, entry.y, entry.tile_w, entry.tile_h)),
        Some(c_geom),
        "moved deferred reply must not apply to workspace 2"
    );
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_policy_reload_disconnect_full_capacity_and_client_cancel() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(&mut adapter, 1, &["cfg window.rules 1"]);
    assert!(ok.starts_with("ok install token=1 gen=1 records=0"), "{ok}");
    let mut clients = Vec::new();
    let mut seqs = Vec::new();
    for _ in 0..4 {
        let mut client =
            WmFixtureClient::connect(&sess.socket_path, false).expect("pending client");
        client.set_app_id("pikes.pending");
        client.set_title("Pending");
        seqs.push(
            client
                .begin_solid([0x11, 0x22, 0x33, 0xFF], 160, 120)
                .unwrap(),
        );
        clients.push(client);
    }
    for _ in 0..4 {
        let _ = parse_policy_request(adapter.recv().trim()).expect("policy request");
    }
    assert_eq!(sess.status()["adapter_policy_pending"], "4");
    let mut fifth = WmFixtureClient::connect(&sess.socket_path, false).expect("fifth client");
    fifth.set_app_id("pikes.overflow");
    fifth.set_title("Fifth");
    let (seq_f, released_f) = fifth
        .begin_solid([0x22, 0x33, 0x44, 0xFF], 160, 120)
        .unwrap();
    fifth
        .wait_callback(seq_f, T)
        .expect("overflow default map callback");
    fifth
        .wait_released(released_f + 1, T)
        .expect("overflow release");
    let status = sess.wait_status(
        |s| s.get("adapter_policy_fallback_full") == Some(&"1".to_string()),
        T,
        "pending capacity fallback",
    );
    assert_eq!(parse_wm_layout(&status).unwrap().len(), 1);

    // Accepted adapter reload cancels all pending maps to default tiled.
    let reload = install_records(&mut adapter, 2, &["cfg window.rules 1"]);
    assert!(
        reload.starts_with("ok install token=2 gen=2 records=0"),
        "{reload}"
    );
    for (index, client) in clients.iter_mut().enumerate() {
        let (seq, released) = seqs[index];
        client
            .wait_callback(seq, T)
            .expect("reload fallback callback");
        client
            .wait_released(released + 1, T)
            .expect("reload fallback release");
    }
    let status = sess.wait_status(
        |s| {
            s.get("adapter_policy_fallback_reload") == Some(&"4".to_string())
                && parse_wm_layout(s).is_ok_and(|l| l.len() == 5)
        },
        T,
        "reload fallback maps pending windows",
    );
    assert_eq!(status["adapter_policy_pending"], "0");

    // Adapter disconnect maps a pending window default immediately.
    let mut sixth = WmFixtureClient::connect(&sess.socket_path, false).expect("sixth client");
    sixth.set_app_id("pikes.disconnect");
    sixth.set_title("Sixth");
    let (seq_s, released_s) = sixth
        .begin_solid([0x33, 0x44, 0x55, 0xFF], 160, 120)
        .unwrap();
    let _ = parse_policy_request(adapter.recv().trim()).expect("policy request");
    adapter.stream.shutdown(Shutdown::Both).expect("shutdown");
    sixth
        .wait_callback(seq_s, T)
        .expect("disconnect fallback callback");
    sixth
        .wait_released(released_s + 1, T)
        .expect("disconnect fallback release");
    sess.wait_status(
        |s| {
            s.get("adapter_policy_fallback_disconnected") == Some(&"1".to_string())
                && parse_wm_layout(s).is_ok_and(|l| l.len() == 6)
        },
        T,
        "disconnect fallback",
    );

    // Client disconnect cancels its pending policy and releases the snapshot.
    let mut adapter2 = AdapterClient::connect(&sess);
    adapter2.send(HELLO_LINE);
    assert_eq!(adapter2.recv(), "ok hello\n");
    let ok2 = install_records(&mut adapter2, 3, &["cfg window.rules 1"]);
    assert!(
        ok2.starts_with("ok install token=3 gen=3 records=0"),
        "{ok2}"
    );
    let mut seventh = WmFixtureClient::connect(&sess.socket_path, false).expect("seventh client");
    seventh.set_app_id("pikes.client-cancel");
    seventh.set_title("Seventh");
    let _ = seventh
        .begin_solid([0x44, 0x55, 0x66, 0xFF], 160, 120)
        .unwrap();
    let _ = parse_policy_request(adapter2.recv().trim()).expect("policy request");
    let snapshot_before: u64 = sess.status()["snapshots"].parse().unwrap();
    drop(seventh);
    let status = sess.wait_status(
        |s| {
            s.get("adapter_policy_fallback_client") == Some(&"1".to_string())
                && s.get("adapter_policy_pending") == Some(&"0".to_string())
        },
        T,
        "client disconnect cancels pending",
    );
    assert!(status["snapshots"].parse::<u64>().unwrap() < snapshot_before);
    assert_eq!(parse_wm_layout(&status).unwrap().len(), 6);
    sess.quit();
}

#[allow(clippy::too_many_arguments)]
fn test_window(
    id: u64,
    key: &str,
    workspace: u32,
    app_id: &str,
    title: &str,
    floating: bool,
    fullscreen: bool,
    pinned: bool,
    tags: &[&str],
) -> state::WindowEntry {
    state::WindowEntry {
        key: key.to_string(),
        id,
        workspace,
        x: 12,
        y: 12,
        width: 296,
        height: 216,
        focused: false,
        visible: true,
        app_id: app_id.to_string(),
        title: title.to_string(),
        floating,
        fullscreen: if fullscreen { 2 } else { 0 },
        fullscreen_client: if fullscreen { 2 } else { 0 },
        pinned,
        pid: 0,
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
        opacity_active_milli: 1000,
        opacity_inactive_milli: 1000,
        opaque: false,
    }
}

fn test_snapshot(
    active: u32,
    focus: Option<&str>,
    windows: Vec<state::WindowEntry>,
) -> state::Snapshot {
    let workspaces = (1..=10u32)
        .map(|id| state::WorkspaceEntry {
            id,
            active: id == active,
            windows: windows.iter().filter(|w| w.workspace == id).count() as u32,
            layout: "dwindle",
        })
        .collect();
    let total = windows.len() as u32;
    state::Snapshot {
        generation: 0,
        session_id: "s1".to_string(),
        pid: 1000,
        wl_socket: "wayland-0".to_string(),
        session_time: 1_700_000_000,
        output_name: "HEADLESS-1".to_string(),
        output_width: 320,
        output_height: 240,
        output_scale: 1,
        wm: true,
        workspace: active,
        workspace_count: 10,
        workspaces,
        specials: Vec::new(),
        focus: focus.map(str::to_string),
        pointer_x: 0,
        pointer_y: 0,
        locked: false,
        lock_phase: "unlocked".to_string(),
        dpms_status: true,
        backend: "error".to_string(),
        wm_layout: "dwindle".to_string(),
        wm_gaps_in: 0,
        wm_gaps_out: 0,
        wm_border_size: 0,
        decoration_rounding: 0,
        animations_enabled: false,
        decoration_blur: false,
        decoration_shadow: false,
        misc_disable_autoreload: true,
        debug_suppress_errors: false,
        keymap_layout: Some("us".to_string()),
        keymap_variant: Some(String::new()),
        usable_area: (0, 0, 320, 240),
        layers: Vec::new(),
        windows,
        windows_total: total,
        truncated: false,
    }
}

#[test]
fn runtime_exec_cmd_and_env_lines_parse_closed_and_bounded() {
    assert_eq!(
        parse_runtime_action("action exec_cmd 6563686f206869"),
        Ok(RuntimeAction::ExecCmd {
            command: "echo hi".to_string(),
            placement: None,
        })
    );
    assert_eq!(
        parse_runtime_action(
            "action exec_cmd 6563686f206869 float=1,nofocus=1,size=1280x800,ws=special:71636f6e736f6c65:1"
        ),
        Ok(RuntimeAction::ExecCmd {
            command: "echo hi".to_string(),
            placement: Some(
                "float=1,nofocus=1,size=1280x800,ws=special:71636f6e736f6c65:1".to_string()
            ),
        })
    );
    for bad in [
        "action exec_cmd ",
        "action exec_cmd zz",
        "action exec_cmd 610a62",
        "action exec_cmd 20",
        "action exec_cmd 6563686f206869 extra",
        &format!("action exec_cmd {}", "61".repeat(1025)),
        "action exec_cmd ff",
        "action exec_cmd 6563686f206869 opacity=1",
        "action exec_cmd 6563686f206869 float=1 float=0",
        "action exec_cmd 6563686f206869 ws=slot:0:0",
        "action exec_cmd 6563686f206869 ws=special:zz:0",
    ] {
        assert!(parse_runtime_action(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        parse_runtime_env("env\tPIKES_D215_ENV\t76616c7565"),
        Ok(("PIKES_D215_ENV".to_string(), "value".to_string()))
    );
    assert_eq!(
        parse_runtime_env("env\tEMPTY_VALUE\t"),
        Ok(("EMPTY_VALUE".to_string(), String::new()))
    );
    for bad in [
        "env\tbad-name\t61",
        "env\t1BAD\t61",
        "env\tGOOD\tzz",
        "env\tGOOD\t610a62",
        "env\tGOOD\t61\textra",
        "env\tGOOD",
        &format!("env\tGOOD\t{}", "61".repeat(513)),
    ] {
        assert!(parse_runtime_env(bad).is_err(), "{bad:?}");
    }
    let mut text = shim_text(&[]);
    text.push_str("env\tXCURSOR_SIZE\t3234\n");
    text.push_str("env\tPATH\t2f62696e3a2f7573722f62696e\n");
    text.push_str("env\tDUP\t61\nenv\tDUP\t62\n");
    text.push_str("env\tEMPTY\t\n");
    let report = parse_shim_output(&text).expect("parse env shim");
    assert_eq!(
        report.envs.get("XCURSOR_SIZE").map(String::as_str),
        Some("24")
    );
    assert_eq!(
        report.envs.get("PATH").map(String::as_str),
        Some("/bin:/usr/bin")
    );
    assert_eq!(report.envs.get("DUP").map(String::as_str), Some("b"));
    assert_eq!(report.envs.get("EMPTY").map(String::as_str), Some(""));
    for bad in [
        "env\tbad-name\t61\n",
        "env\tGOOD\tzz\n",
        "env\tGOOD\t610a62\n",
        "env\tGOOD\n",
    ] {
        let mut malformed = shim_text(&[]);
        malformed.push_str(bad);
        assert!(parse_shim_output(&malformed).is_err(), "{bad:?}");
    }
    let mut too_many = shim_text(&[]);
    for index in 0..193 {
        too_many.push_str(&format!("env\tVAR_{index}\t61\n"));
    }
    assert!(parse_shim_output(&too_many).is_err());
    let mut too_large = shim_text(&[]);
    for index in 0..32 {
        too_large.push_str(&format!("env\tVAR_{index}\t{}\n", "61".repeat(512)));
    }
    assert!(parse_shim_output(&too_large).is_err());
}

#[test]
fn shim_event_registrations_parse_closed_allowlist_and_bounds() {
    let mut text = shim_text(&[]);
    text.push_str("on\twindow.open\t7\n");
    text.push_str("on\twindow.open\t8\n");
    text.push_str("on\tconfig.reloaded\t9\n");
    let report = parse_shim_output(&text).expect("parse event registrations");
    assert_eq!(
        report.events,
        vec![
            ShimEvent {
                event: "window.open".to_string(),
                callback_id: 7,
            },
            ShimEvent {
                event: "window.open".to_string(),
                callback_id: 8,
            },
            ShimEvent {
                event: "config.reloaded".to_string(),
                callback_id: 9,
            },
        ]
    );
    for event in [
        "hyprland.start",
        "layer.opened",
        "layer.closed",
        "monitor.added",
        "monitor.removed",
        "monitor.layout_changed",
        "monitor.focused",
        "workspace.move_to_monitor",
    ] {
        let mut extra = shim_text(&[]);
        extra.push_str(&format!("on\t{event}\t7\n"));
        let report = parse_shim_output(&extra).expect("parse extended event");
        assert_eq!(report.events[0].event, event);
    }
    for bad in [
        "on\twindow.open\n",
        "on\tunknown.event\t7\n",
        "on\twindow.open\t0\n",
        "on\twindow.open\t129\n",
        "on\twindow.open\tabc\n",
        "on\twindow.open\t7\textra\n",
    ] {
        let mut malformed = shim_text(&[]);
        malformed.push_str(bad);
        assert!(parse_shim_output(&malformed).is_err(), "{bad:?}");
    }
    let mut duplicate = shim_text(&[]);
    duplicate.push_str("on\twindow.open\t7\n");
    duplicate.push_str("on\twindow.open\t7\n");
    assert!(parse_shim_output(&duplicate).is_err());

    let names = [
        "window.open",
        "window.destroy",
        "window.move_to_workspace",
        "window.update_rules",
        "window.active",
        "window.fullscreen",
        "workspace.special_active",
        "workspace.created",
        "workspace.move_to_monitor",
        "config.reloaded",
        "hyprland.start",
        "layer.opened",
        "layer.closed",
        "monitor.added",
        "monitor.removed",
        "monitor.layout_changed",
        "monitor.focused",
    ];
    let mut limit = shim_text(&[]);
    for index in 0..MAX_EVENT_REGISTRATIONS {
        let event = names[index % names.len()];
        let id = 1 + index / names.len();
        limit.push_str(&format!("on\t{event}\t{id}\n"));
    }
    assert_eq!(
        parse_shim_output(&limit).unwrap().events.len(),
        MAX_EVENT_REGISTRATIONS
    );
    let event = names[MAX_EVENT_REGISTRATIONS % names.len()];
    let id = 1 + MAX_EVENT_REGISTRATIONS / names.len();
    limit.push_str(&format!("on\t{event}\t{id}\n"));
    assert!(parse_shim_output(&limit).is_err());
}

#[test]
fn state_diff_emits_ordered_bounded_lua_events() {
    let empty = test_snapshot(1, None, Vec::new());
    let opened = test_snapshot(
        1,
        Some("1:1"),
        vec![test_window(
            0x1a,
            "1:1",
            1,
            "foot",
            "term",
            false,
            false,
            false,
            &[],
        )],
    );
    let events = state::diff_state_events(&empty, &opened);
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["window.open", "window.active"]
    );
    assert_eq!(events[0].payload(), "win=26");
    assert_eq!(events[1].payload(), "win=26");

    let moved = test_snapshot(
        1,
        Some("1:1"),
        vec![test_window(
            0x1a,
            "1:1",
            2,
            "foot",
            "term",
            false,
            false,
            false,
            &[],
        )],
    );
    let events = state::diff_state_events(&opened, &moved);
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["workspace.created", "window.move_to_workspace"]
    );
    assert_eq!(events[0].payload(), "ws=2");
    assert_eq!(events[1].payload(), "win=26 ws=2");

    let updated = test_snapshot(
        1,
        Some("1:1"),
        vec![test_window(
            0x1a,
            "1:1",
            1,
            "foot",
            "term",
            true,
            true,
            true,
            &["keep"],
        )],
    );
    let events = state::diff_state_events(&opened, &updated);
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["window.update_rules", "window.fullscreen"]
    );
    assert_eq!(events[0].payload(), "win=26");
    assert_eq!(events[1].payload(), "win=26");

    let unfocused = test_snapshot(
        1,
        None,
        vec![test_window(
            0x1a,
            "1:1",
            1,
            "foot",
            "term",
            false,
            false,
            false,
            &[],
        )],
    );
    let events = state::diff_state_events(&opened, &unfocused);
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["window.active"]
    );
    assert_eq!(events[0].payload(), "win=-");

    let events = state::diff_state_events(&opened, &empty);
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["window.destroy", "window.active"]
    );
    assert_eq!(events[0].payload(), "win=26");
    assert_eq!(events[1].payload(), "win=-");

    let mut special = opened.clone();
    special.specials = vec![state::SpecialWorkspace {
        workspace: 11,
        id: -1,
        name: "special:qconsole".to_string(),
        windows: 0,
        active: true,
    }];
    let events = state::diff_state_events(&opened, &special);
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["workspace.created", "workspace.special_active"]
    );
    assert_eq!(events[0].payload(), "ws=-1");
    assert_eq!(events[1].payload(), "ws=-1 mon=1");
    let hidden = test_snapshot(
        1,
        Some("1:1"),
        vec![test_window(
            0x1a,
            "1:1",
            1,
            "foot",
            "term",
            false,
            false,
            false,
            &[],
        )],
    );
    let mut hidden = hidden;
    hidden.specials = vec![state::SpecialWorkspace {
        workspace: 11,
        id: -1,
        name: "special:qconsole".to_string(),
        windows: 0,
        active: false,
    }];
    let events = state::diff_state_events(&special, &hidden);
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["workspace.special_active"]
    );
    assert_eq!(events[0].payload(), "ws=- mon=1");

    let mut restarted = opened.clone();
    restarted.session_id = "s2".to_string();
    restarted.focus = None;
    restarted.windows.clear();
    let events = state::diff_state_events(&opened, &restarted);
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["window.destroy", "config.reloaded"]
    );

    let mut layered = test_snapshot(1, None, Vec::new());
    layered.layers = vec![state::LayerEntry {
        key: "1:2".to_string(),
        namespace: "selection".to_string(),
        layer: 1,
        x: 0,
        y: 0,
        width: 320,
        height: 240,
        mapped: true,
        onscreen: true,
        order: 7,
        pid: 0,
    }];
    layered.usable_area = (0, 24, 320, 216);
    let opened_events = state::diff_state_events(&empty, &layered);
    assert_eq!(
        opened_events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["monitor.layout_changed", "config.reloaded", "layer.opened"]
    );
    assert_eq!(
        opened_events[2].payload(),
        "ns=73656c656374696f6e key=313a32"
    );
    let closed_events = state::diff_state_events(&layered, &empty);
    assert_eq!(
        closed_events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["monitor.layout_changed", "config.reloaded", "layer.closed"]
    );
    assert_eq!(
        closed_events[2].payload(),
        "ns=73656c656374696f6e key=313a32"
    );
    let mut renamed = layered.clone();
    renamed.output_name = "HEADLESS-2".to_string();
    let renamed_events = state::diff_state_events(&layered, &renamed);
    assert_eq!(
        renamed_events
            .iter()
            .map(|event| event.kind.name())
            .collect::<Vec<_>>(),
        vec!["monitor.removed", "monitor.added", "config.reloaded"]
    );
    assert!(renamed_events[0]
        .payload()
        .starts_with("name=484541444c455353"));
}

#[test]
fn runtime_window_actions_parse_closed_set_and_bounds() {
    assert_eq!(
        parse_runtime_action("action window tag address:0x1A +keep").unwrap(),
        RuntimeAction::WindowTag {
            window: Some("address:0x1a".to_string()),
            add: true,
            tag: "keep".to_string(),
        }
    );
    assert_eq!(
        parse_runtime_action("action window center -").unwrap(),
        RuntimeAction::WindowCenter { window: None }
    );
    assert_eq!(
        parse_runtime_action("action window move_workspace address:0x1a special:qconsole nofollow")
            .unwrap(),
        RuntimeAction::WindowMoveWorkspace {
            window: Some("address:0x1a".to_string()),
            workspace: "special:qconsole".to_string(),
            follow: false,
        }
    );
    assert_eq!(
        parse_runtime_action("action window move_xy address:0x1 -10 20").unwrap(),
        RuntimeAction::WindowMoveFloat {
            window: Some("address:0x1".to_string()),
            x: -10,
            y: 20,
        }
    );
    assert_eq!(
        parse_runtime_action("action window move_rel address:0x1 36 -36").unwrap(),
        RuntimeAction::WindowMoveRelative {
            window: Some("address:0x1".to_string()),
            x: 36,
            y: -36,
        }
    );
    assert_eq!(
        parse_runtime_action("action window move_rel - 0 0").unwrap(),
        RuntimeAction::WindowMoveRelative {
            window: None,
            x: 0,
            y: 0,
        }
    );
    assert_eq!(
        parse_runtime_action("action window resize_rel - -80 0").unwrap(),
        RuntimeAction::WindowResizeRelative {
            window: None,
            x: -80,
            y: 0,
        }
    );
    assert_eq!(
        parse_runtime_action("action window resize_abs address:0x1 200 120").unwrap(),
        RuntimeAction::WindowResizeFloat {
            window: Some("address:0x1".to_string()),
            width: 200,
            height: 120,
        }
    );
    assert_eq!(
        parse_runtime_action("action window float address:0x1 on").unwrap(),
        RuntimeAction::WindowFloat {
            window: Some("address:0x1".to_string()),
            action: "on",
        }
    );
    assert_eq!(
        parse_runtime_action("action window fullscreen address:0x1 maximized set").unwrap(),
        RuntimeAction::WindowFullscreen {
            window: Some("address:0x1".to_string()),
            mode: "maximized",
            action: "set",
        }
    );
    assert_eq!(
        parse_runtime_action("action focus_window address:0x1b").unwrap(),
        RuntimeAction::FocusWindow {
            window: "address:0x1b".to_string(),
        }
    );
    assert_eq!(
        parse_runtime_action("action focus_workspace 3").unwrap(),
        RuntimeAction::FocusWorkspace { workspace: 3 }
    );
    for bad in [
        "action window tag address:0x0 +keep",
        "action window tag 0x1a +keep",
        "action window tag address:0x1a +",
        "action window tag address:0x1a *keep",
        "action window center address:0x1 extra",
        "action window move_workspace address:0x1a 0 follow",
        "action window move_workspace address:0x1a 11 follow",
        "action window move_workspace address:0x1a special:bad_name! follow",
        "action window move_workspace address:0x1a 2 maybe",
        "action window move_xy address:0x1 16385 0",
        "action window move_rel address:0x1 1025 0",
        "action window move_rel address:0x1 -1025 0",
        "action window move_rel address:0x1 36",
        "action window move_rel address:0x0 1 1",
        "action window resize_rel address:0x1 0 0",
        "action window resize_rel address:0x1 1025 0",
        "action window resize_abs address:0x1 0 10",
        "action window resize_abs address:0x1 16385 10",
        "action window float address:0x1 set",
        "action window fullscreen address:0x1 maximized toggle",
        "action window fullscreen address:0x1 fullscreen bogus",
        "action focus_window -",
        "action focus_workspace 0",
        "action focus_workspace 11",
        "action window bogus address:0x1",
        "action window center address:0x1\u{1}",
    ] {
        assert!(parse_runtime_action(bad).is_err(), "{bad:?}");
    }
    let long = format!("action window center {}", "a".repeat(300));
    assert!(parse_runtime_action(&long).is_err());
}

#[test]
fn eval_invoke_on_and_dwindle_rule_lines_parse_closed_set_and_bounds() {
    for (workspace, mode) in [
        (1, WorkspaceMode::Dwindle),
        (10, WorkspaceMode::Floating),
        (3, WorkspaceMode::Scrolling),
    ] {
        assert_eq!(
            parse_eval_request(&format!("workspace_mode {workspace} {}", mode.as_str())),
            Ok(EvalRequest::WorkspaceMode { workspace, mode })
        );
    }
    for bad in [
        "",
        "workspace_mode 1",
        "workspace_mode 1 floating extra",
        "workspace_mode  1 floating",
        " workspace_mode 1 floating",
        "workspace_mode 1 floating ",
        "workspace_mode 0 floating",
        "workspace_mode 11 floating",
        "workspace_mode 01 floating",
        "workspace_mode 1 tile",
        "workspace_mode 1 FLOATING",
        "workspace_mode\t1 floating",
        "workspace_mode 1 floating\r",
        "other 1 floating",
    ] {
        assert_eq!(parse_eval_request(bad), Err("malformed"), "{bad:?}");
    }
    assert_eq!(
        parse_eval_request(&format!("workspace_mode 1 {}", "a".repeat(120))),
        Err("malformed")
    );
    assert_eq!(
        parse_runtime_invoked("invoked 7 ok"),
        Ok((7, InvokedStatus::Ok))
    );
    assert_eq!(
        parse_runtime_invoked("invoked 7 error"),
        Ok((7, InvokedStatus::Error))
    );
    assert_eq!(
        parse_runtime_invoked("invoked 7 unavailable"),
        Ok((7, InvokedStatus::Unavailable))
    );
    for bad in [
        "invoked 0 ok",
        "invoked 07 ok",
        "invoked 7 maybe",
        "invoked 7",
        "invoked 7 ok extra",
        "invoked 7 ok\n",
    ] {
        assert!(parse_runtime_invoked(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        parse_runtime_on("on window.open 4"),
        Ok(("window.open".to_string(), 4))
    );
    assert_eq!(
        parse_runtime_on("on window.fullscreen 128"),
        Ok(("window.fullscreen".to_string(), 128))
    );
    for bad in [
        "on window.open 0",
        "on window.open 129",
        "on window.open 04",
        "on unknown.event 1",
        "on window.open",
        "on window.open 1 extra",
        "on window.open 1\u{1}",
    ] {
        assert!(parse_runtime_on(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        parse_runtime_workspace_rule_dwindle("workspace_rule_dwindle 1"),
        Ok(1)
    );
    assert_eq!(
        parse_runtime_workspace_rule_dwindle("workspace_rule_dwindle 10"),
        Ok(10)
    );
    for bad in [
        "workspace_rule_dwindle 0",
        "workspace_rule_dwindle 11",
        "workspace_rule_dwindle 01",
        "workspace_rule_dwindle 1 extra",
        "workspace_rule_dwindle",
        "workspace_rule_dwindle 1\t",
    ] {
        assert!(
            parse_runtime_workspace_rule_dwindle(bad).is_err(),
            "{bad:?}"
        );
    }
}

#[test]
fn eval_dispatch_fn_and_alter_zorder_lines_parse_closed_set_and_bounds() {
    const SOURCE: &str = "function()\n  local w = hl.get_window(\"address:0x1a\")\n  if w and w.floating then\n    hl.dispatch(hl.dsp.window.alter_zorder({ mode = \"top\", window = w }))\n  end\nend";
    let hex = |text: &str| -> String { text.bytes().map(|byte| format!("{byte:02x}")).collect() };
    assert_eq!(
        parse_eval_request(&format!("dispatch_fn {}", hex(SOURCE))),
        Ok(EvalRequest::DispatchFunction {
            source: SOURCE.to_string()
        })
    );
    assert_eq!(
        parse_eval_request(&format!(
            "dispatch_fn {}",
            hex("  function() end \n").to_uppercase()
        )),
        Ok(EvalRequest::DispatchFunction {
            source: "function() end".to_string()
        })
    );
    let oversized = format!("function() {} end", "a".repeat(520));
    for bad in [
        "dispatch_fn".to_string(),
        "dispatch_fn ".to_string(),
        "dispatch_fn -".to_string(),
        "dispatch_fn zz".to_string(),
        "dispatch_fn 0".to_string(),
        format!("dispatch_fn {}", hex(SOURCE) + " 00"),
        format!("dispatch_fn {} extra", hex(SOURCE)),
        format!("dispatch_fn {}", hex("return 1")),
        format!("dispatch_fn {}", hex("function()\u{7}end")),
        format!("dispatch_fn {}", hex("function() return 1 end\r")),
        format!("dispatch_fn {}", hex("function() \u{e9} end")),
        format!("dispatch_fn {}", hex(&oversized)),
        format!("dispatch_fn {}", "a".repeat(1100)),
        "dispatch_fn \u{1}".to_string(),
        format!("dispatch_fn {}\t", hex(SOURCE)),
    ] {
        assert_eq!(parse_eval_request(&bad), Err("malformed"), "{bad:?}");
    }
}

#[test]
fn eval_lua_request_and_anonymous_runtime_rule_identity_parse_bounded() {
    let hex = |text: &str| -> String { text.bytes().map(|byte| format!("{byte:02x}")).collect() };
    let about = "if omarchy_about_size_rule then omarchy_about_size_rule:set_enabled(false) end; omarchy_about_size_rule = nil; omarchy_about_size_rule = hl.window_rule({ match = { class = \"org.omarchy.about\" }, size = { 320, 240 } })";
    let remote = "omarchy_closed_capture_owners = omarchy_closed_capture_owners or {}; if omarchy_closed_capture_owners[\"owner\"] then hl.window_rule({ name = \"omarchy-remote-screen-share\", match = { class = \".*\" }, no_screen_share = false, enabled = true }); end";
    let multiline = "hl.config({ general = { layout = \"dwindle\" } })\n\thl.window_rule({ match = { class = \"foot\" } })";
    for source in [about, remote, multiline] {
        let trimmed = source.trim_matches([' ', '\n', '\t']);
        assert_eq!(
            parse_eval_request(&format!("lua {}", hex(source).to_uppercase())),
            Ok(EvalRequest::Lua {
                source: trimmed.to_string()
            })
        );
    }
    let oversized = "a".repeat(2049);
    for bad in [
        "lua".to_string(),
        "lua ".to_string(),
        "lua -".to_string(),
        "lua zz".to_string(),
        "lua 0".to_string(),
        format!("lua {} 00", hex(about)),
        format!("lua {} extra", hex(about)),
        format!("lua {}", hex("   \t\n")),
        format!("lua {}", hex("hl.config({})\r")),
        format!("lua {}", hex("hl.config({})\0")),
        format!("lua {}", hex("hl.config({})\u{7}")),
        format!("lua {}", hex("hl.config(\u{e9})")),
        format!("lua {}", hex(&oversized)),
        "lua \u{1}".to_string(),
    ] {
        assert_eq!(parse_eval_request(&bad), Err("malformed"), "{bad:?}");
    }
    let anon = protocol::parse_runtime_rule(
        &rule_line_fields("foot", "", "", "@anon:1", "1", "", "").join("\t"),
    )
    .expect("anonymous runtime rule");
    assert_eq!(anon.name, "@anon:1");
    let mut disabled = anon.clone();
    disabled.enabled = false;
    assert!(protocol::parse_runtime_rule(
        &rule_line_fields("foot", "", "", "@anon:1", "0", "", "").join("\t")
    )
    .is_ok());
    let mut compiled = Vec::new();
    assert_eq!(
        policy::update_named_rule(&mut compiled, &anon, 4),
        Ok(policy::RuleUpdate::Added)
    );
    assert_eq!(
        policy::update_named_rule(&mut compiled, &disabled, 4),
        Ok(policy::RuleUpdate::Disabled)
    );
    assert!(compiled.is_empty());
    for bad_name in [
        "@anon:",
        "@anon:0",
        "@anon:01",
        "@anon:12345678901",
        "@anon:x",
        "@anon:1:2",
        "@ANON:1",
    ] {
        assert!(
            protocol::parse_runtime_rule(
                &rule_line_fields("foot", "", "", bad_name, "1", "", "").join("\t")
            )
            .is_err(),
            "accepted anonymous identity {bad_name:?}"
        );
    }
    assert_eq!(
        parse_runtime_action("action window alter_zorder address:0x1a top").unwrap(),
        RuntimeAction::WindowAlterZorder {
            window: Some("address:0x1a".to_string()),
            top: true,
        }
    );
    assert_eq!(
        parse_runtime_action("action window alter_zorder - bottom").unwrap(),
        RuntimeAction::WindowAlterZorder {
            window: None,
            top: false,
        }
    );
    assert_eq!(
        parse_runtime_action("action window alter_zorder address:0x1A top").unwrap(),
        RuntimeAction::WindowAlterZorder {
            window: Some("address:0x1a".to_string()),
            top: true,
        }
    );
    let long = format!(
        "action window alter_zorder address:0x{} top",
        "a".repeat(300)
    );
    for bad in [
        "action window alter_zorder".to_string(),
        "action window alter_zorder address:0x1a".to_string(),
        "action window alter_zorder address:0x1a top extra".to_string(),
        "action window alter_zorder address:0x1a side".to_string(),
        "action window alter_zorder address:0x1a TOP".to_string(),
        "action window alter_zorder address:0x0 top".to_string(),
        "action window alter_zorder - up".to_string(),
        long,
    ] {
        assert!(parse_runtime_action(&bad).is_err(), "{bad:?}");
    }
}

#[cfg(feature = "lab-hooks")]
fn shell_quote_path(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_logs_startup_complete_without_callbacks() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = EvalAdapter::spawn(&sess, "d257nostart", "-- no event callbacks\n");
    adapter.wait_log_contains(
        "event startup_complete ok=0 error=0",
        "zero-callback startup marker",
    );
    assert_eq!(adapter.log_count("event startup_complete"), 1);
    assert_eq!(adapter.log_count("event runtime_ended"), 0);
    adapter.kill();
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_logs_startup_complete_after_startup_callbacks() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess
        .runtime_dir
        .join(format!("d257-start-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create D257 startup dir");
    let start = base.join("start.txt");
    let config = format!(
        "hl.on(\"hyprland.start\", function()\n\
           hl.exec_cmd(\"printf 'started\\\\n' >> {start}\")\n\
         end)\n\
         hl.on(\"monitor.added\", function(mon)\n\
           assert(mon and mon.name == \"HEADLESS-1\")\n\
           hl.exec_cmd(\"printf 'mon-HEADLESS-1\\\\n' >> {start}\")\n\
         end)\n",
        start = shell_quote_path(&start)
    );
    let mut adapter = EvalAdapter::spawn(&sess, "d257start", &config);
    adapter.wait_log_contains(
        "event startup_complete ok=2 error=0",
        "startup callbacks marker",
    );
    wait_file_contains(&start, "started", "hyprland.start callback");
    wait_file_contains(&start, "mon-HEADLESS-1", "monitor.added callback");
    assert_eq!(adapter.log_count("event startup_complete"), 1);
    adapter.kill();
    sess.quit();
    let _ = fs::remove_dir_all(&base);
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_env_startup_hook_reload_and_alias_apply() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess
        .runtime_dir
        .join(format!("d215-env-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create D215 env dir");
    let start = base.join("start.txt");
    let alias = base.join("alias.txt");
    let reload = base.join("reload.txt");
    let config = format!(
        "hl.env(\"PIKES_D215_ENV\", \"d215-secret-value\")\n\
         hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"printf '%s' \\\"$PIKES_D215_ENV\\\" > {alias}\"))\n\
         hl.on(\"hyprland.start\", function()\n\
           hl.exec_cmd(\"printf 'start-%s\\\\n' \\\"$PIKES_D215_ENV\\\" >> {start}\")\n\
         end)\n\
         hl.on(\"config.reloaded\", function()\n\
           hl.env(\"PIKES_D215_RUNTIME\", \"runtime-secret-value\")\n\
           hl.dispatch(hl.dsp.exec_cmd(\"printf '%s:%s' \\\"$PIKES_D215_ENV\\\" \\\"$PIKES_D215_RUNTIME\\\" > {reload}\"))\n\
         end)\n",
        alias = shell_quote_path(&alias),
        start = shell_quote_path(&start),
        reload = shell_quote_path(&reload)
    );
    let mut adapter = EvalAdapter::spawn(&sess, "d215env", &config);
    adapter.wait_log_contains("envs=1 env_rejected=0", "loaded applied env count");
    wait_file_contains(
        &start,
        "start-d215-secret-value",
        "startup hook env applied",
    );
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(
        press.contains("consumed"),
        "configured alias chord: {press}"
    );
    wait_file_contains(&alias, "d215-secret-value", "alias env applied");
    assert!(!adapter.log_text().contains("d215-secret-value"));
    assert!(!adapter.log_text().contains("d215-second-value"));

    let config2 = config.replace("d215-secret-value", "d215-second-value");
    adapter.reload("d215env2", &config2);
    wait_file_contains(
        &reload,
        "d215-second-value:runtime-secret-value",
        "reloaded and runtime env applied",
    );
    thread::sleep(Duration::from_millis(150));
    let start_text = fs::read_to_string(&start).expect("read start proof");
    assert_eq!(
        start_text.matches("start-").count(),
        1,
        "hyprland.start must not fire again on reload: {start_text:?}"
    );

    let config_path = adapter.base.join("home/.config/lua-eval-contract.lua");
    let errors = adapter.log_count("event reload_error");
    fs::write(
        &config_path,
        "hl.env(\"PIKES_D215_ENV\", \"rejected-value\")\nerror('boom')\n",
    )
    .expect("write rejected env config");
    adapter.send_stdin("reload");
    adapter.wait_log_count("event reload_error", errors + 1, "rejected reload");
    fs::remove_file(&alias).expect("remove alias proof");
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(
        press.contains("consumed"),
        "alias chord after reject: {press}"
    );
    wait_file_contains(&alias, "d215-second-value", "last-known-good env retained");
    assert!(!adapter.log_text().contains("rejected-value"));
    assert!(!adapter.log_text().contains("runtime-secret-value"));

    // A staged candidate rejected before activation must not update session env.
    let staged_config = config.replace("d215-secret-value", "staged-secret-value");
    fs::write(&config_path, &staged_config).expect("write staged env config");
    fs::write(sess.runtime_dir.join("lab-reload-fault"), "staged\n")
        .expect("arm staged reload fault");
    let errors = adapter.log_count("event reload_error");
    adapter.send_stdin("reload");
    adapter.wait_log_count("event reload_error", errors + 1, "staged reload rejected");
    fs::remove_file(&alias).expect("remove alias proof for staged check");
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(
        press.contains("consumed"),
        "alias chord after staged reject: {press}"
    );
    wait_file_contains(&alias, "d215-second-value", "staged env not applied");
    assert!(!adapter.log_text().contains("staged-secret-value"));
    sess.quit();
    let _ = fs::remove_dir_all(&base);
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_config_env_survives_accepted_reload_and_rejected_reload() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess
        .runtime_dir
        .join(format!("d258-env-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create env reload dir");
    let alias = base.join("alias.txt");
    let config = format!(
        "hl.env(\"PIKES_D258_ENV\", \"d258-secret-value\")\n\
         hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"printf '%s' \\\"$PIKES_D258_ENV\\\" > {alias}\"))\n",
        alias = shell_quote_path(&alias)
    );
    let mut adapter = EvalAdapter::spawn(&sess, "d258env", &config);
    adapter.wait_log_contains("envs=1 env_rejected=0", "loaded config env");
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(
        press.contains("consumed"),
        "initial configured alias chord: {press}"
    );
    wait_file_contains(&alias, "d258-secret-value", "initial config env applied");
    assert!(!adapter.log_text().contains("d258-secret-value"));

    // Accepted reload no longer declares hl.env; the previously configured
    // value must remain visible to children launched after the reload.
    let envless = format!(
        "hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"printf '%s' \\\"$PIKES_D258_ENV\\\" > {alias}\"))\n",
        alias = shell_quote_path(&alias)
    );
    adapter.reload("d258env2", &envless);
    fs::remove_file(&alias).expect("remove alias proof before reload check");
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(
        press.contains("consumed"),
        "configured alias chord after accepted reload: {press}"
    );
    wait_file_contains(
        &alias,
        "d258-secret-value",
        "config env preserved across accepted reload",
    );

    // A rejected reload must keep the last-known-good env atomically.
    let config_path = adapter.base.join("home/.config/lua-eval-contract.lua");
    let errors = adapter.log_count("event reload_error");
    fs::write(
        &config_path,
        "hl.env(\"PIKES_D258_ENV\", \"d258-rejected-value\")\nerror('boom')\n",
    )
    .expect("write rejected env config");
    adapter.send_stdin("reload");
    adapter.wait_log_count("event reload_error", errors + 1, "rejected reload");
    fs::remove_file(&alias).expect("remove alias proof before rejected reload check");
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(
        press.contains("consumed"),
        "configured alias chord after rejected reload: {press}"
    );
    wait_file_contains(
        &alias,
        "d258-secret-value",
        "config env retained after rejected reload",
    );
    assert!(!adapter.log_text().contains("d258-rejected-value"));
    sess.quit();
    let _ = fs::remove_dir_all(&base);
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_runtime_exec_rejects_invalid_and_locked_without_spawning() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let invalid_config = r#"
hl.on("hyprland.start", function()
  hl.exec_cmd(string.rep("x", 1025))
  hl.exec_cmd("bad\ncmd")
  hl.exec_cmd("echo hi", { workspace = "2" })
  hl.exec_cmd("echo hi", { opacity = "1 1" })
  hl.dispatch(hl.dsp.exec_cmd(string.rep("y", 1025)))
end)
"#;
    let adapter = EvalAdapter::spawn(&sess, "d215invalid", invalid_config);
    adapter.wait_log_contains(
        "event callback_actions id=1 accepted=1 rejected=4 uncertain=0 status=ok",
        "bounded invalid exec rejections",
    );
    assert_eq!(adapter.log_count("event exec_cmd result=spawned"), 1);
    assert!(adapter
        .log_text()
        .contains("event action_rejected reason=exec_cmd_invalid"));
    assert!(adapter
        .log_text()
        .contains("event action_rejected reason=exec_cmd_options"));
    sess.quit();

    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let locked_path = sess.runtime_dir.join("d215-locked-proof.txt");
    let locked_config = format!(
        "hl.timer(function() hl.exec_cmd(\"printf x > {}\") end, {{ timeout = 1200, type = \"oneshot\" }})\n",
        shell_quote_path(&locked_path)
    );
    let adapter = EvalAdapter::spawn(&sess, "d215locked", &locked_config);
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("d215 lock");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked event");
    adapter.wait_log_contains(
        "event exec_cmd result=rejected reason=locked",
        "locked runtime exec refused",
    );
    assert!(!locked_path.exists(), "locked exec must not run");
    let direct_path = sess.runtime_dir.join("d225-direct-locked.txt");
    let direct = sess.ctl(&format!(
        "session-exec {}",
        hex_arg(&format!("touch {}", shell_quote_path(&direct_path)))
    ));
    assert_eq!(direct.trim(), "err exec locked");
    assert!(
        !direct_path.exists(),
        "locked authority launch must not run"
    );
    lock.unlock_and_destroy().expect("unlock");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
fn status_u64(status: &BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0)
}

#[cfg(feature = "lab-hooks")]
fn hex_arg(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(feature = "lab-hooks")]
fn proc_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(feature = "lab-hooks")]
fn wait_proc_gone(pid: u32, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while proc_alive(pid) {
        assert!(
            Instant::now() < deadline,
            "timeout waiting for {what} (pid {pid})"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(feature = "lab-hooks")]
fn wait_file_count(path: &Path, needle: &str, count: usize, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let text = fs::read_to_string(path).unwrap_or_default();
        if text.matches(needle).count() >= count {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for {what}; file={text:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(feature = "lab-hooks")]
fn wait_pid_file(path: &Path, what: &str) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = fs::read_to_string(path) {
            if let Ok(pid) = text.trim().parse::<u32>() {
                return pid;
            }
        }
        assert!(Instant::now() < deadline, "timeout waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_session_owned_exec_survives_adapter_restart_and_shuts_down() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess
        .runtime_dir
        .join(format!("d225-exec-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create D225 exec dir");
    let start = base.join("start.txt");
    let pid_file = base.join("child.pid");
    let tick = base.join("tick.txt");
    let config_for = |start: &Path, pid: &Path, tick: &Path| {
        format!(
            "hl.env(\"PIKES_D225_ENV\", \"d225-secret-value\")\n\
             hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"printf '%s\\\\n' \\\"$PIKES_D225_ENV\\\" >> {tick}\"))\n\
             hl.on(\"hyprland.start\", function()\n\
               hl.exec_cmd(\"printf 'start-%s\\\\n' \\\"$PIKES_D225_ENV\\\" >> {start}\")\n\
               hl.exec_cmd(\"echo $$ > {pid}; exec sleep 30\")\n\
             end)\n",
            tick = shell_quote_path(tick),
            start = shell_quote_path(start),
            pid = shell_quote_path(pid)
        )
    };
    let config = config_for(&start, &pid_file, &tick);
    let mut adapter = EvalAdapter::spawn(&sess, "d225exec", &config);
    wait_file_contains(
        &start,
        "start-d225-secret-value",
        "startup env reaches session child",
    );
    let pid = wait_pid_file(&pid_file, "startup child pid");
    assert!(proc_alive(pid), "startup child must be alive");
    sess.wait_status(
        |s| {
            status_u64(s, "session_exec_spawned") >= 2
                && status_u64(s, "session_exec_live") >= 1
                && status_u64(s, "session_env_entries") >= 1
        },
        T,
        "session-owned startup launch",
    );
    let spawned_before = sess.val_u64("session_exec_spawned");
    assert!(!adapter.log_text().contains("d225-secret-value"));
    assert!(!adapter.log_text().contains("exec sleep 30"));

    // Killing the adapter must not kill applications or replay startup.
    adapter.kill();
    sess.wait_status(
        |s| s.get("adapter_connected") == Some(&"0".to_string()),
        T,
        "adapter disconnected",
    );
    assert!(proc_alive(pid), "child must survive adapter SIGKILL");
    assert_eq!(sess.val_u64("session_exec_spawned"), spawned_before);
    let start_before = fs::read_to_string(&start).expect("read start proof");
    let pid_before = fs::read_to_string(&pid_file).expect("read pid proof");

    let mut adapter2 = EvalAdapter::spawn(&sess, "d225exec2", &config);
    adapter2.wait_log_count(
        "event exec_cmd result=skipped reason=startup",
        2,
        "startup launches skipped after adapter restart",
    );
    assert!(proc_alive(pid), "child must survive adapter replacement");
    assert_eq!(sess.val_u64("session_exec_spawned"), spawned_before);
    assert_eq!(
        fs::read_to_string(&start).expect("read start proof after restart"),
        start_before,
        "startup program must run exactly once"
    );
    assert_eq!(
        fs::read_to_string(&pid_file).expect("read pid proof after restart"),
        pid_before,
        "replacement adapter must not launch a second startup child"
    );

    // Runtime exec remains repeatable and still sees the applied env.
    shortcut(&sess, MOD_SUPER, 28);
    wait_file_count(&tick, "d225-secret-value", 1, "first runtime exec");
    shortcut(&sess, MOD_SUPER, 28);
    wait_file_count(&tick, "d225-secret-value", 2, "repeat runtime exec");
    assert_eq!(
        fs::read_to_string(&tick)
            .expect("read tick proof")
            .lines()
            .filter(|line| *line == "d225-secret-value")
            .count(),
        2,
        "runtime exec must repeat"
    );
    assert!(!adapter2.log_text().contains("d225-secret-value"));

    adapter2.quit_graceful();
    assert!(
        proc_alive(pid),
        "child must survive graceful adapter termination"
    );
    sess.quit();
    wait_proc_gone(pid, "session child reaped on clean authority shutdown");

    // A new authority session starts its own lifecycle and runs startup again.
    let mut sess2 = SessionProc::launch_wm(1000, 3000, None);
    sess2.wait_epoch_running(1, T);
    let start2 = base.join("start2.txt");
    let pid2_file = base.join("child2.pid");
    let tick2 = base.join("tick2.txt");
    let config2 = config_for(&start2, &pid2_file, &tick2);
    let mut adapter3 = EvalAdapter::spawn(&sess2, "d225exec3", &config2);
    wait_file_contains(
        &start2,
        "start-d225-secret-value",
        "new authority session startup",
    );
    let pid2 = wait_pid_file(&pid2_file, "new session startup child pid");
    assert!(proc_alive(pid2), "new session startup child must be alive");
    sess2.wait_status(
        |s| status_u64(s, "session_exec_spawned") >= 2 && status_u64(s, "session_exec_live") >= 1,
        T,
        "new authority session owns startup",
    );
    adapter3.kill();
    sess2.quit();
    wait_proc_gone(pid2, "new session child reaped on shutdown");
    let _ = fs::remove_dir_all(&base);
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_marks_exact_shell_launcher_as_locker_launcher_role() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess
        .runtime_dir
        .join(format!("d226-role-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let stub_dir = base.join("bin");
    fs::create_dir_all(&stub_dir).expect("create launcher stub dir");
    let stub = stub_dir.join("omarchy-launch-shell");
    fs::write(&stub, "#!/bin/sh\nexec sleep 30\n").expect("write launcher stub");
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod stub");
    let path = format!(
        "{}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        stub_dir.display()
    );
    assert!(sess.session_env("PATH", &path).starts_with("ok env"));
    let config = "hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"omarchy-launch-shell\"))\n\
                  hl.on(\"hyprland.start\", function()\n\
                    hl.exec_cmd(\"omarchy-launch-shell\")\n\
                  end)\n";
    let mut adapter = EvalAdapter::spawn(&sess, "d226role", config);
    let locker_group = |status: &BTreeMap<String, String>| -> Option<u32> {
        status
            .get("session_locker_group")
            .and_then(|value| value.parse::<u32>().ok())
    };
    let status = sess.wait_status(
        |s| locker_group(s).is_some() && status_u64(s, "session_exec_live") >= 1,
        T,
        "startup exact shell launcher marked as locker-launcher",
    );
    let group1 = locker_group(&status).expect("startup marked group");
    assert_eq!(
        sess.session_exec("sleep 5", None, true).trim(),
        "err exec role_busy",
        "only one live marked locker-launcher group is admitted"
    );
    kill_process_group(Pid::from_raw(group1 as i32).expect("group1"), Signal::KILL)
        .expect("kill marked group1");
    sess.wait_status(
        |s| locker_group(s).is_none() && status_u64(s, "session_exec_live") == 0,
        T,
        "dead startup marked group cleared",
    );
    let (press, _) = shortcut(&sess, MOD_SUPER, 28);
    assert!(press.contains("consumed"), "alias shortcut: {press}");
    let status = sess.wait_status(
        |s| {
            locker_group(s).is_some_and(|group| group != group1)
                && status_u64(s, "session_exec_live") >= 1
        },
        T,
        "runtime dispatched exact shell launcher marked as locker-launcher",
    );
    let group2 = locker_group(&status).expect("runtime marked group");
    adapter.wait_log_contains("event dispatch alias=", "runtime dispatched launcher alias");
    assert_ne!(group1, group2);
    kill_process_group(Pid::from_raw(group2 as i32).expect("group2"), Signal::KILL)
        .expect("kill marked group2");
    sess.wait_status(
        |s| locker_group(s).is_none(),
        T,
        "runtime marked group cleared",
    );
    adapter.kill();
    sess.quit();
    let _ = fs::remove_dir_all(&base);
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_session_exec_admits_more_than_sixteen_and_caps_high() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess
        .runtime_dir
        .join(format!("d225-cap-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create D225 cap dir");
    let lines = base.join("lines.txt");
    let config = format!(
        "hl.on(\"hyprland.start\", function()\n\
           for i = 1, 24 do\n\
             hl.exec_cmd(\"echo line-\" .. i .. \" >> {lines}\")\n\
           end\n\
         end)\n\
         hl.on(\"config.reloaded\", function()\n\
           hl.exec_cmd(\"echo SECRET_D225_MARKER >> {lines}\")\n\
         end)\n",
        lines = shell_quote_path(&lines)
    );
    let mut adapter = EvalAdapter::spawn(&sess, "d225cap", &config);
    wait_file_count(&lines, "line-", 24, "twenty-four startup launches");
    adapter.wait_log_count(
        "event exec_cmd result=spawned",
        24,
        "more than sixteen legitimate launches",
    );
    assert_eq!(adapter.log_count("event exec_cmd result=full"), 0);
    sess.wait_status(
        |s| status_u64(s, "session_exec_live") == 0,
        T,
        "short-lived startup commands reaped",
    );

    let cap_dir = base.join("cap");
    fs::create_dir_all(&cap_dir).expect("create capacity dir");
    let mut pids = Vec::new();
    for index in 0..128 {
        let command = format!(
            "echo $$ > '{}/cap-{index}'; exec sleep 30",
            cap_dir.display()
        );
        let response = sess.ctl(&format!("session-exec {}", hex_arg(&command)));
        let response = response.trim();
        assert!(
            response.starts_with("ok exec pid="),
            "launch {index} rejected: {response}"
        );
        pids.push(
            response
                .strip_prefix("ok exec pid=")
                .and_then(|value| value.parse::<u32>().ok())
                .expect("launch pid"),
        );
    }
    sess.wait_status(
        |s| status_u64(s, "session_exec_live") == 128,
        T,
        "high-capacity live children",
    );
    let full_command = format!("echo FULL_SHOULD_NOT_RUN >> {}", shell_quote_path(&lines));
    let full = sess.ctl(&format!("session-exec {}", hex_arg(&full_command)));
    assert_eq!(full.trim(), "err exec full");

    adapter.reload("d225cap2", &config);
    adapter.wait_log_contains(
        "event exec_cmd result=full bytes=",
        "adapter observes explicit full rejection",
    );
    assert_eq!(adapter.log_count("event exec_cmd result=full"), 1);
    assert!(!adapter.log_text().contains("SECRET_D225_MARKER"));
    assert!(!adapter.log_text().contains("FULL_SHOULD_NOT_RUN"));
    assert!(!fs::read_to_string(&lines)
        .expect("read launch proof")
        .contains("SECRET_D225_MARKER"));
    assert!(!fs::read_to_string(&lines)
        .expect("read launch proof")
        .contains("FULL_SHOULD_NOT_RUN"));

    adapter.kill();
    sess.quit();
    for pid in pids {
        wait_proc_gone(pid, "capacity child reaped on shutdown");
    }
    let _ = fs::remove_dir_all(&base);
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_monitor_and_layer_events_are_truthful() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess
        .runtime_dir
        .join(format!("d215-events-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create D215 event dir");
    let mon = base.join("mon.txt");
    let opened = base.join("opened.txt");
    let closed = base.join("closed.txt");
    let layout = base.join("layout.txt");
    let config = format!(
        "hl.on(\"monitor.added\", function(mon)\n\
           assert(mon and mon.name == \"HEADLESS-1\" and mon.width == 320 and mon.height == 240)\n\
           hl.exec_cmd(\"printf mon > {mon}\")\n\
         end)\n\
         hl.on(\"layer.opened\", function(layer)\n\
           assert(layer and layer.namespace == \"selection\" and layer.key ~= \"\")\n\
           hl.exec_cmd(\"printf open > {opened}\")\n\
         end)\n\
         hl.on(\"layer.closed\", function(layer)\n\
           assert(layer and layer.namespace == \"selection\")\n\
           hl.exec_cmd(\"printf close > {closed}\")\n\
         end)\n\
         hl.on(\"monitor.layout_changed\", function(arg)\n\
           assert(arg == nil)\n\
           hl.exec_cmd(\"printf layout >> {layout}\")\n\
         end)\n",
        mon = shell_quote_path(&mon),
        opened = shell_quote_path(&opened),
        closed = shell_quote_path(&closed),
        layout = shell_quote_path(&layout)
    );
    let adapter = EvalAdapter::spawn(&sess, "d215events", &config);
    wait_file_contains(&mon, "mon", "initial monitor.added callback");
    let mut layer =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Overlay, "selection", false)
            .expect("connect selection layer");
    layer.set_anchor(1 | 4 | 8);
    layer.set_size(0, 40);
    layer.set_exclusive_zone(40);
    let _ = layer.handshake(T).expect("selection layer handshake");
    layer
        .commit_solid([0x33, 0x44, 0x55, 0xFF], 320, 40, T)
        .expect("selection layer commit");
    wait_file_contains(&opened, "open", "layer.opened callback");
    wait_file_contains(&layout, "layout", "monitor.layout_changed callback");
    drop(layer);
    wait_file_contains(&closed, "close", "layer.closed callback");
    assert_eq!(adapter.log_count("event callback_error"), 0);
    sess.quit();
    let _ = fs::remove_dir_all(&base);
}

#[cfg(feature = "lab-hooks")]
struct EvalAdapter {
    child: Child,
    stdin: Option<ChildStdin>,
    log: PathBuf,
    socket: PathBuf,
    base: PathBuf,
}

#[cfg(feature = "lab-hooks")]
impl EvalAdapter {
    fn spawn(sess: &SessionProc, tag: &str, config: &str) -> Self {
        let base = sess.runtime_dir.join(format!("eval-adapter-{tag}"));
        let home = base.join("home");
        for dir in [
            home.join(".config"),
            home.join(".local/state"),
            home.join(".local/share"),
            home.join(".cache"),
        ] {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)
                .expect("create eval adapter home dir");
        }
        let config_path = home.join(".config/lua-eval-contract.lua");
        fs::write(&config_path, config).expect("write eval adapter config");
        let log = base.join("adapter.log");
        let display = sess
            .socket_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("wayland-0")
            .to_string();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes-compat-lua"));
        cmd.arg("--runtime-dir")
            .arg(&sess.runtime_dir)
            .arg("--config")
            .arg(&config_path)
            .arg("--home")
            .arg(&home)
            .arg("--omarchy-path")
            .arg("/usr/share/omarchy")
            .arg("--log")
            .arg(&log)
            .arg("--lua-timeout-ms")
            .arg("3000")
            .arg("--config-mode")
            .arg("trusted")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.env_clear()
            .env(
                "PATH",
                "/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            )
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
            .env("WAYLAND_DISPLAY", display)
            .env("XDG_CURRENT_DESKTOP", "Hyprland")
            .env("OMARCHY_PATH", "/usr/share/omarchy")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp");
        let mut child = cmd.spawn().expect("spawn pikes-compat-lua eval fixture");
        let stdin = child.stdin.take();
        let socket = sess.runtime_dir.join("lua-eval.sock");
        let adapter = Self {
            child,
            stdin,
            log,
            socket,
            base,
        };
        adapter.wait_log_contains("event ready", "eval adapter ready");
        adapter
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn quit_graceful(&mut self) {
        self.send_stdin("quit");
        let deadline = Instant::now() + T;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(5));
                }
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    return;
                }
            }
        }
    }

    fn wait_log_contains(&self, needle: &str, what: &str) {
        let deadline = Instant::now() + T;
        loop {
            if self.log_text().contains(needle) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for eval adapter log {what} ({needle:?}); log={}",
                self.log_text()
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn log_count(&self, needle: &str) -> usize {
        self.log_text().matches(needle).count()
    }

    fn wait_log_count(&self, needle: &str, count: usize, what: &str) {
        let deadline = Instant::now() + T;
        while self.log_count(needle) < count {
            assert!(
                Instant::now() < deadline,
                "timeout waiting for eval adapter log count {what} ({needle:?}); log={}",
                self.log_text()
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn send_stdin(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("eval adapter stdin");
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .expect("write eval adapter stdin");
        stdin.flush().expect("flush eval adapter stdin");
    }

    fn reload(&mut self, tag: &str, config: &str) {
        let home = self.base.join("home");
        let config_path = home.join(".config/lua-eval-contract.lua");
        fs::write(&config_path, config).expect("rewrite eval adapter config");
        let before = self.log_count("event install_ok reload=1");
        self.send_stdin("reload");
        self.wait_log_count(
            "event install_ok reload=1",
            before + 1,
            &format!("eval adapter reload {tag}"),
        );
    }

    fn eval(&self, request: &str) -> String {
        eval_line(&self.socket, request, Some(Duration::from_secs(5)))
    }
}

#[cfg(feature = "lab-hooks")]
impl Drop for EvalAdapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.base);
    }
}

#[cfg(feature = "lab-hooks")]
fn eval_line(socket: &Path, request: &str, timeout: Option<Duration>) -> String {
    let mut stream = UnixStream::connect(socket).expect("connect eval socket");
    if let Some(timeout) = timeout {
        stream
            .set_read_timeout(Some(timeout))
            .expect("eval read timeout");
        stream
            .set_write_timeout(Some(timeout))
            .expect("eval write timeout");
    }
    stream
        .write_all(format!("{request}\n").as_bytes())
        .expect("write eval request");
    let _ = stream.shutdown(Shutdown::Write);
    let mut out = String::new();
    stream.read_to_string(&mut out).expect("read eval response");
    out.trim_end_matches('\n').to_string()
}

#[cfg(feature = "lab-hooks")]
fn eval_raw_response(socket: &Path, payload: &[u8], end_write: bool) -> String {
    let mut stream = UnixStream::connect(socket).expect("connect eval socket raw");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("raw eval read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .expect("raw eval write timeout");
    stream.write_all(payload).expect("write raw eval payload");
    if end_write {
        let _ = stream.shutdown(Shutdown::Write);
    }
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    out.trim_end_matches('\n').to_string()
}

#[cfg(feature = "lab-hooks")]
fn shim_hex(value: &str) -> String {
    value.bytes().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(feature = "lab-hooks")]
fn shim_state_line(locked: u8, pinned: u8) -> String {
    let monitor = format!(
        "{},{},{},{},{},{},{},{},{}",
        shim_hex("HEADLESS-1"),
        320,
        240,
        1,
        0,
        0,
        320,
        240,
        2
    );
    let workspaces = "1,0,0,0;2,1,1,1";
    let specials = format!("11,-1,{},0,0,0", shim_hex("special:qconsole"));
    let windows = format!(
        "1,0x1,{},{},2,{},12,12,296,216,0,0,{},{},1",
        shim_hex("foot"),
        shim_hex("term"),
        shim_hex("2"),
        pinned,
        shim_hex("keep")
    );
    format!("state 2\t1\t{locked}\t1\t{monitor}\t{workspaces}\t{specials}\t{windows}\n")
}

#[cfg(feature = "lab-hooks")]
fn run_shim(config_text: &str, input: &str) -> String {
    let base = std::env::temp_dir().join(format!(
        "pikes-shim-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    DirBuilder::new()
        .recursive(true)
        .create(&base)
        .expect("create shim test dir");
    let config = base.join("config.lua");
    let out = base.join("out.txt");
    fs::write(&config, config_text).expect("write shim test config");
    let shim =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/compat_adapter/hl_shim.lua");
    let mut child = Command::new("lua")
        .arg(&shim)
        .arg(&config)
        .arg(&out)
        .arg("--serve")
        .env("PIKES_LUA_WORK_DIR", &base)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lua shim");
    {
        let mut stdin = child.stdin.take().expect("shim stdin");
        stdin.write_all(input.as_bytes()).expect("write shim input");
    }
    let output = child.wait_with_output().expect("wait lua shim");
    let report = fs::read_to_string(&out).unwrap_or_default();
    let _ = fs::remove_dir_all(&base);
    assert!(
        output.status.success(),
        "lua shim failed: {} stderr={:?} report={:?}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
        report
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

#[cfg(feature = "lab-hooks")]
fn run_shim_report(config_text: &str) -> String {
    let base = std::env::temp_dir().join(format!(
        "pikes-shim-report-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    DirBuilder::new()
        .recursive(true)
        .create(&base)
        .expect("create shim report dir");
    let config = base.join("config.lua");
    let out = base.join("out.txt");
    fs::write(&config, config_text).expect("write shim report config");
    let shim =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/compat_adapter/hl_shim.lua");
    let output = Command::new("lua")
        .arg(&shim)
        .arg(&config)
        .arg(&out)
        .env("PIKES_LUA_WORK_DIR", &base)
        .output()
        .expect("run lua shim report");
    let report = fs::read_to_string(&out).unwrap_or_default();
    let _ = fs::remove_dir_all(&base);
    assert!(
        output.status.success(),
        "lua shim report failed: {} stderr={:?} report={:?}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
        report
    );
    report
}

#[cfg(feature = "lab-hooks")]
#[test]
fn shim_real_workspace_monitor_focus_and_zorder_forms_emit_native_payloads() {
    let config = r#"
o = o or { bind_expressions = {} }
local function action(expr)
  local fn = function() end
  o.bind_expressions[fn] = expr
  return fn
end
hl.bind("SUPER + SHIFT + ALT + LEFT", action('o.workspaces.move_to_monitor("l")'), { description = "Move workspace to left monitor" })
hl.bind("SUPER + SHIFT + ALT + RIGHT", action('o.workspaces.move_to_monitor("r")'), { description = "Move workspace to right monitor" })
hl.bind("SUPER + SHIFT + ALT + UP", action('o.workspaces.move_to_monitor("u")'), { description = "Move workspace to up monitor" })
hl.bind("SUPER + SHIFT + ALT + DOWN", action('o.workspaces.move_to_monitor("d")'), { description = "Move workspace to down monitor" })
hl.bind("SUPER + SHIFT + CTRL + LEFT", action('o.workspaces.move_window_to_monitor("l")'), { description = "Move window to left monitor" })
hl.bind("SUPER + SHIFT + CTRL + RIGHT", action('o.workspaces.move_window_to_monitor("r")'), { description = "Move window to right monitor" })
hl.bind("SUPER + SHIFT + CTRL + UP", action('o.workspaces.move_window_to_monitor("u")'), { description = "Move window to up monitor" })
hl.bind("SUPER + SHIFT + CTRL + DOWN", action('o.workspaces.move_window_to_monitor("d")'), { description = "Move window to down monitor" })
hl.bind("CTRL + ALT + TAB", hl.dsp.focus({ monitor = "+1" }), { description = "Focus on next monitor" })
hl.bind("CTRL + ALT + SHIFT + TAB", hl.dsp.focus({ monitor = "-1" }), { description = "Focus on previous monitor" })
hl.bind("ALT + SHIFT + TAB", hl.dsp.window.alter_zorder({ mode = "bottom" }), { description = "Reveal active window on top" })
hl.bind("ALT + TAB", hl.dsp.window.cycle_next(), { description = "Focus on next window" })
hl.bind("ALT + SHIFT + TAB", hl.dsp.window.cycle_next({ next = false }), { description = "Focus on previous window" })
hl.bind("ALT + TAB", hl.dsp.window.bring_to_top(), { description = "Reveal active window on top" })
"#;
    let text = run_shim_report(config);
    for expected in [
        "bind\tSUPER + SHIFT + ALT + LEFT\tMove workspace to left monitor\tnative\tmove_to_monitor:left\t",
        "bind\tSUPER + SHIFT + ALT + RIGHT\tMove workspace to right monitor\tnative\tmove_to_monitor:right\t",
        "bind\tSUPER + SHIFT + ALT + UP\tMove workspace to up monitor\tnative\tmove_to_monitor:up\t",
        "bind\tSUPER + SHIFT + ALT + DOWN\tMove workspace to down monitor\tnative\tmove_to_monitor:down\t",
        "bind\tSUPER + SHIFT + CTRL + LEFT\tMove window to left monitor\tnative\tmove_window_to_monitor:left\t",
        "bind\tSUPER + SHIFT + CTRL + RIGHT\tMove window to right monitor\tnative\tmove_window_to_monitor:right\t",
        "bind\tSUPER + SHIFT + CTRL + UP\tMove window to up monitor\tnative\tmove_window_to_monitor:up\t",
        "bind\tSUPER + SHIFT + CTRL + DOWN\tMove window to down monitor\tnative\tmove_window_to_monitor:down\t",
        "bind\tCTRL + ALT + TAB\tFocus on next monitor\tnative\tfocus_monitor_next\t",
        "bind\tCTRL + ALT + SHIFT + TAB\tFocus on previous monitor\tnative\tfocus_monitor_prev\t",
        "bind\tALT + SHIFT + TAB\tReveal active window on top\tnative\talter_zorder_bottom\t",
        "bind\tALT + SHIFT + TAB\tFocus on previous window\tnative\tfocus_prev\t",
        "bind\tALT + TAB\tFocus on next window\tnative\tfocus_next\t",
        "bind\tALT + TAB\tReveal active window on top\tnative\talter_zorder_top\t",
    ] {
        assert!(
            text.lines().any(|line| line.starts_with(expected)),
            "missing {expected}: {text}"
        );
    }
    let report = parse_shim_output(&text).expect("parse recovered stock shim");
    assert_eq!(report.bind_calls, 14);
    let translation = translate(&report, "t1").expect("translate recovered stock");
    assert_eq!(translation.bindings.len(), 12);
    assert_eq!(translation.native_count, 12);
    assert_eq!(translation.alias_count, 0);
    assert_eq!(translation.skipped_total, 0);
    assert_eq!(translation.duplicate_shadows, 0);
    let action = |keys: &str| {
        let (mods, keycode) = parse_chord(keys).unwrap();
        translation
            .bindings
            .iter()
            .find(|b| b.modifiers == mods && b.keycode == keycode)
            .map(|b| b.action.clone())
            .unwrap()
    };
    assert_eq!(
        action("ALT + SHIFT + TAB"),
        WireAction::NativeSequence(vec![
            NativeAction::AlterZorderBottom,
            NativeAction::FocusPrev,
        ])
    );
    assert_eq!(
        action("ALT + TAB"),
        WireAction::NativeSequence(vec![NativeAction::FocusNext, NativeAction::AlterZorderTop])
    );
    assert_eq!(
        action("CTRL + ALT + TAB"),
        WireAction::Native(NativeAction::FocusMonitorNext)
    );
    assert_eq!(
        action("CTRL + ALT + SHIFT + TAB"),
        WireAction::Native(NativeAction::FocusMonitorPrev)
    );
    assert_eq!(
        action("SUPER + SHIFT + ALT + LEFT"),
        WireAction::Native(NativeAction::MoveToMonitor("left"))
    );
    assert_eq!(
        action("SUPER + SHIFT + CTRL + LEFT"),
        WireAction::Native(NativeAction::MoveWindowToMonitor("left"))
    );

    let other = r#"
o = o or { bind_expressions = {} }
local function action(expr)
  local fn = function() end
  o.bind_expressions[fn] = expr
  return fn
end
hl.bind("SUPER + F1", hl.dsp.window.alter_zorder({ mode = "top" }), { description = "Raise" })
hl.bind("SUPER + F2", hl.dsp.focus({ monitor = "+2" }), { description = "Bad monitor" })
hl.bind("SUPER + F3", hl.dsp.focus({ monitor = "+1", other = true }), { description = "Extra field" })
hl.bind("SUPER + F4", hl.dsp.window.alter_zorder({ mode = "side" }), { description = "Bad mode" })
hl.bind("SUPER + F5", hl.dsp.window.alter_zorder({ mode = "top", window = "x" }), { description = "Bad window" })
hl.bind("SUPER + F6", hl.dsp.window.bring_to_top("x"), { description = "Bad bring args" })
hl.bind("SUPER + F7", hl.dsp.focus({ monitor = "+1" }, "x"), { description = "Bad monitor arg" })
hl.bind("SUPER + F8", action('o.workspaces.move_to_monitor("x")'), { description = "Bad expr dir" })
hl.bind("SUPER + F9", action('o.workspaces.move_window_to_monitor("left")'), { description = "Bad window expr" })
"#;
    let other_text = run_shim_report(other);
    for expected in [
        "bind\tSUPER + F1\tRaise\tnative\talter_zorder_top\t",
        "bind\tSUPER + F2\tBad monitor\tunsupported\tfocus_monitor\t",
        "bind\tSUPER + F3\tExtra field\tunsupported\tfocus_monitor\t",
        "bind\tSUPER + F4\tBad mode\tunsupported\talter_zorder\t",
        "bind\tSUPER + F5\tBad window\tunsupported\talter_zorder\t",
        "bind\tSUPER + F6\tBad bring args\tunsupported\tbring_to_top\t",
        "bind\tSUPER + F7\tBad monitor arg\tunsupported\tfocus_monitor\t",
        "bind\tSUPER + F8\tBad expr dir\tunsupported\tcallback_expression:o.workspaces.move_to_monitor(\"x\")\t",
        "bind\tSUPER + F9\tBad window expr\tunsupported\tcallback_expression:o.workspaces.move_window_to_monitor(\"left\")\t",
    ] {
        assert!(
            other_text.lines().any(|line| line.starts_with(expected)),
            "missing {expected}: {other_text}"
        );
    }
}

#[cfg(feature = "lab-hooks")]
#[test]
fn shim_real_mouse_drag_resize_options_are_exact_and_never_leak_expressions() {
    let config = r#"
hl.config({ general = { resize_on_border = true, extend_border_grab_area = 8 }, binds = { drag_threshold = 4 } })
local secret = "RAWLUA_SECRET"
hl.bind("SUPER + mouse:272", hl.dsp.window.drag(), { mouse = true })
hl.bind("SUPER + mouse:273", hl.dsp.window.resize(), { mouse = true })
hl.bind("SUPER + mouse:272", hl.dsp.window.drag(secret), { mouse = true })
hl.bind("SUPER + SHIFT + mouse:273", hl.dsp.window.resize(secret), { mouse = true })
hl.bind("SUPER + mouse:273", hl.dsp.window.resize(), { mouse = false })
hl.bind("SUPER + mouse:272", hl.dsp.window.drag(), { mouse = true, bogus = secret })
hl.bind("SUPER + A", hl.dsp.window.drag(), { mouse = true })
hl.bind("SUPER + mouse:272", hl.dsp.window.close(), { mouse = true })
"#;
    let text = run_shim_report(config);
    for expected in [
        "bind\tSUPER + mouse:272\t\tnative\twindow_drag\tmouse=1",
        "bind\tSUPER + mouse:273\t\tnative\twindow_resize\tmouse=1",
    ] {
        assert!(text.lines().any(|line| line == expected), "{text}");
    }
    let report = parse_shim_output(&text).expect("parse real mouse shim report");
    assert_eq!(
        report
            .config_values
            .get("general.resize_on_border")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        report
            .config_values
            .get("general.extend_border_grab_area")
            .map(String::as_str),
        Some("8")
    );
    assert_eq!(
        report
            .config_values
            .get("binds.drag_threshold")
            .map(String::as_str),
        Some("4")
    );
    let translation = translate(&report, "t1").expect("translate real mouse shim");
    assert_eq!(translation.raw_binds, 8);
    assert_eq!(translation.bindings.len(), 2);
    assert_eq!(translation.native_count, 2);
    assert_eq!(translation.skipped_total, 6);
    let reasons: std::collections::BTreeMap<_, _> =
        translation.skipped_reasons.iter().cloned().collect();
    assert_eq!(reasons.get("options"), Some(&1));
    assert_eq!(reasons.get("window_drag"), Some(&1));
    assert_eq!(reasons.get("window_resize"), Some(&1));
    assert_eq!(reasons.get("option_unsupported"), Some(&3));
    let encoded = encode_install(13, &translation);
    assert!(encoded.contains("rec 64 1019 native window_drag mouse 6d6f7573653a323732 -\n"));
    assert!(encoded.contains("rec 64 1020 native window_resize mouse 6d6f7573653a323733 -\n"));
    assert!(encoded.contains("cfg binds.drag_threshold 4\n"));
    assert!(encoded.contains("cfg general.extend_border_grab_area 8\n"));
    assert!(encoded.contains("cfg general.resize_on_border true\n"));
    assert!(
        !text.contains("RAWLUA_SECRET") && !encoded.contains("RAWLUA_SECRET"),
        "raw Lua expression leaked into shim/wire"
    );
    for forbidden in ["bogus", "mouse=false", "mouse=0", "RAWLUA"] {
        assert!(
            !encoded.contains(forbidden),
            "raw option {forbidden:?} leaked into wire"
        );
    }
}

#[cfg(feature = "lab-hooks")]
#[test]
fn shim_event_callbacks_marshal_live_queries_and_closed_actions() {
    let config = r#"
hl.config({ general = { gaps_in = 5 } })
hl.on("window.open", function(w)
  assert(w and w.id == 1 and w.class == "foot" and w.title == "term" and w.address == "0x1")
  assert(w.workspace and w.workspace.id == 2 and w.workspace.name == "2" and w.workspace.visible)
  assert(w.at.x == 12 and w.at.y == 12 and w.size.x == 296 and w.size.y == 216)
  assert(w.floating == false and w.fullscreen == 0 and w.pinned == true and w.tags[1] == "keep")
  assert(w.monitor and w.monitor.id == 0 and w.monitor.name == "HEADLESS-1")
  local active = hl.get_active_window()
  assert(active and active.id == 1)
  assert(hl.get_window("address:0x1") and hl.get_window(1))
  local tagged = hl.get_windows({ tag = "keep" })
  assert(#tagged == 1 and tagged[1].id == 1)
  local by_class = hl.get_windows({ class = "foot" })
  assert(#by_class == 1)
  local by_title = hl.get_windows({ title = "term" })
  assert(#by_title == 1)
  assert(#hl.get_windows({ nope = true }) == 0)
  assert(#hl.get_windows() == 1)
  local ws = hl.get_workspace(2)
  assert(ws and ws.id == 2 and ws.name == "2" and ws.visible and ws.active and ws.windows == 1)
  local special = hl.get_workspace("special:qconsole")
  assert(special and special.id == -1 and special.name == "special:qconsole")
  assert(special.is_empty and special.empty and special.special)
  assert(hl.get_workspace(99) == nil)
  assert(hl.get_workspace("special:absent") == nil)
  local wswins = hl.get_workspace_windows(2)
  assert(#wswins == 1 and wswins[1].id == 1)
  assert(#hl.get_workspace_windows("special:qconsole") == 0)
  assert(#hl.get_workspace_windows("missing") == 0)
  local workspaces = hl.get_workspaces()
  assert(#workspaces == 1 and workspaces[1].id == 2)
  local mon = hl.get_active_monitor()
  assert(mon and mon.name == "HEADLESS-1" and mon.width == 320 and mon.height == 240 and mon.scale == 1)
  assert(mon.reserved.top == 0 and mon.reserved.right == 0)
  assert(hl.get_monitor("HEADLESS-1") == mon and hl.get_monitor("HEADLESS-2") == nil)
  local mons = hl.get_monitors()
  assert(#mons == 1 and mons[1] == mon)
  assert(mon.active_workspace and mon.active_workspace.id == 2)
  assert(hl.get_active_workspace() == mon.active_workspace)
  assert(hl.get_config("general.gaps_in") == 5)
  hl.dispatch(hl.dsp.window.tag({ tag = "+seen", window = w }))
  hl.dispatch(hl.dsp.window.center({ window = "address:" .. w.address }))
  hl.dispatch(hl.dsp.window.move({ workspace = "special:qconsole", follow = false, window = w }))
  hl.dispatch(hl.dsp.window.resize({ x = 200, y = 120, window = w }))
  hl.dispatch(hl.dsp.window.resize({ x = -10, y = 0, relative = true, window = w }))
  hl.dispatch(hl.dsp.window.float({ action = "on", window = w }))
  hl.dispatch(hl.dsp.window.fullscreen({ mode = "maximized", action = "set", window = w }))
  hl.dispatch(hl.dsp.focus({ workspace = 3 }))
  hl.dispatch(hl.dsp.focus({ window = w }))
  hl.config({ general = { layout = "scrolling" } })
  hl.config({ general = { gaps_in = 0 } })
  hl.exec_cmd("touch /tmp/pikes-shim-never")
  hl.workspace_rule({ workspace = "1", layout = "scrolling" })
  hl.workspace_rule({ workspace = "1", layout = "dwindle" })
  hl.animation({ leaf = "global", enabled = true })
  hl.timer(function() hl.dispatch(hl.dsp.window.tag({ tag = "+timer", window = w })) end,
    { timeout = 10, type = "oneshot" })
end)
"#;
    let input = format!(
        "{}call window.open 1 win=1\ncall 2\nquit\n",
        shim_state_line(0, 1)
    );
    let stdout = run_shim(config, &input);
    let lines: Vec<&str> = stdout.lines().collect();
    for expected in [
        "action window tag address:0x1 +seen",
        "action window center address:0x1",
        "action window move_workspace address:0x1 special:qconsole nofollow",
        "action window resize_abs address:0x1 200 120",
        "action window resize_rel address:0x1 -10 0",
        "action window float address:0x1 on",
        "action window fullscreen address:0x1 maximized set",
        "action focus_workspace 3",
        "action focus_window address:0x1",
        "config_layout scrolling",
        "runtime_config_ignored",
        "action exec_cmd 746f756368202f746d702f70696b65732d7368696d2d6e65766572",
        "workspace_rule_scrolling 1",
        "workspace_rule_dwindle 1",
        "runtime_ignored kind=animation",
        "timer 2 10 oneshot",
        "done 1 ok",
        "done 2 ok",
        "action window tag address:0x1 +timer",
    ] {
        assert!(
            lines.contains(&expected),
            "missing {expected:?} in {stdout:?}"
        );
    }
    let index = |needle: &str| lines.iter().position(|line| *line == needle).unwrap();
    assert!(
        index("action window tag address:0x1 +seen") < index("action window center address:0x1")
    );
    assert!(
        index("action window fullscreen address:0x1 maximized set")
            < index("action focus_workspace 3")
    );
    assert!(!stdout.contains("done 1 error"));
}

#[cfg(feature = "lab-hooks")]
#[test]
fn shim_startup_layer_monitor_env_and_runtime_exec_actions_are_truthful() {
    let config = r#"
hl.env("PIKES_D215_ENV", "value")
hl.env("bad-name", "x")
hl.env("CTRL_VALUE", "bad\nvalue")
hl.env("NIL_VALUE")
hl.env("NUMBER_VALUE", 5)
hl.on("hyprland.start", function(a, b)
  assert(a == nil and b == nil)
  hl.env("RUNTIME_VAR", "on")
  hl.exec_cmd("echo hi")
end)
hl.on("layer.opened", function(layer)
  assert(layer and layer.namespace == "selection" and layer.key == "1:2")
end)
hl.on("layer.closed", function(layer)
  assert(layer and layer.namespace == "selection" and layer.key == "1:2")
end)
hl.on("monitor.added", function(mon)
  assert(mon and mon.name == "HEADLESS-1" and mon.width == 320 and mon.height == 240)
  assert(mon.scale == 1 and mon.x == 0 and mon.y == 0 and mon.refresh_rate == 60)
  assert(mon.active_workspace and mon.active_workspace.id == 2)
  assert(mon.reserved and mon.reserved.top == 0 and mon.reserved.right == 0)
end)
hl.on("monitor.layout_changed", function(arg)
  assert(arg == nil)
end)
hl.on("monitor.focused", function(mon)
  assert(mon and mon.name == "HEADLESS-1")
end)
hl.on("monitor.removed", function(mon)
  assert(mon and mon.name == "HEADLESS-1")
end)
hl.on("workspace.move_to_monitor", function(ws, mon)
  assert(ws and ws.id == 2 and mon and mon.name == "HEADLESS-1")
end)
hl.on("window.open", function(w)
  assert(w and w.id == 1)
  hl.exec_cmd("bad\ncmd")
  hl.exec_cmd("echo hi", { workspace = "special:qconsole" })
  hl.exec_cmd("echo hi", { floating = true, no_initial_focus = true, size = { 1280, 800 } })
  hl.exec_cmd("echo hi", { size = "1920 1080", workspace = "2 silent" })
  hl.exec_cmd("echo hi", { float = false })
  hl.exec_cmd("echo hi", {})
  hl.exec_cmd("echo no", { opacity = "1 1" })
  hl.exec_cmd("echo no", { floating = true, float = false })
  hl.exec_cmd("echo no", { size = { 0, 10 } })
  hl.exec_cmd("echo no", { size = "1920" })
  hl.exec_cmd("echo no", { workspace = "special:bad name" })
  hl.exec_cmd("echo no", { float = 1 })
  hl.exec_cmd("echo no", "options")
  hl.dispatch(hl.dsp.exec_cmd("echo dispatch"))
  hl.exec_cmd("\1")
  hl.on("layer.opened", function() end)
end)
"#;
    let hex_layer = format!("ns={} key={}", shim_hex("selection"), shim_hex("1:2"));
    let input = format!(
        "{}call hyprland.start 1\ncall layer.opened 2 {hex_layer}\ncall layer.closed 3 {hex_layer}\ncall monitor.added 4 mon=1\ncall monitor.layout_changed 5 -\ncall monitor.focused 6 mon=1\ncall monitor.removed 7 name={}\ncall workspace.move_to_monitor 8 ws=2 mon=1\ncall window.open 9 win=1\nquit\n",
        shim_state_line(0, 0),
        shim_hex("HEADLESS-1")
    );
    let stdout = run_shim(config, &input);
    let lines: Vec<&str> = stdout.lines().collect();
    for expected in [
        "env\tRUNTIME_VAR\t6f6e",
        "action exec_cmd 6563686f206869",
        "action exec_cmd 6563686f206869 ws=special:71636f6e736f6c65:0",
        "action exec_cmd 6563686f206869 float=1,nofocus=1,size=1280x800",
        "action exec_cmd 6563686f206869 size=1920x1080,ws=slot:2:1",
        "action exec_cmd 6563686f206869 float=0",
        "action exec_cmd 6563686f206469737061746368",
        "action_rejected reason=exec_cmd_invalid",
        "action_rejected reason=exec_cmd_options",
        "on layer.opened 10",
        "done 1 ok",
        "done 2 ok",
        "done 3 ok",
        "done 4 ok",
        "done 5 ok",
        "done 6 ok",
        "done 7 ok",
        "done 8 ok",
        "done 9 ok",
    ] {
        assert!(
            lines.contains(&expected),
            "missing {expected:?} in {stdout:?}"
        );
    }
    assert!(!stdout.contains("done 1 error"));
    assert!(!stdout.contains("done 9 error"));
    assert!(
        lines
            .iter()
            .filter(|line| **line == "action_rejected reason=exec_cmd_options")
            .count()
            >= 7,
        "every malformed option table must reject explicitly: {stdout:?}"
    );
}

#[cfg(feature = "lab-hooks")]
#[test]
fn shim_locked_queries_are_empty_and_hostile_errors_redacted() {
    let config = r#"
hl.on("window.open", function(w)
  assert(w == nil)
  assert(hl.get_active_window() == nil)
  assert(#hl.get_windows() == 0)
  assert(hl.get_workspace(2) == nil)
  assert(#hl.get_workspaces() == 0)
  assert(hl.get_active_monitor() == nil)
  assert(#hl.get_monitors() == 0)
  assert(hl.get_active_workspace() == nil)
  assert(hl.get_monitor("HEADLESS-1") == nil)
end)
hl.on("window.destroy", function(w) error("hostile-secret-boom") end)
"#;
    let input = format!(
        "{}call window.open 1 win=1\ncall window.destroy 2 win=1\nquit\n",
        shim_state_line(1, 0)
    );
    let stdout = run_shim(config, &input);
    assert!(stdout.lines().any(|line| line == "done 1 ok"), "{stdout:?}");
    assert!(
        stdout.lines().any(|line| line == "done 2 error"),
        "{stdout:?}"
    );
    assert!(!stdout.contains("hostile-secret-boom"));
}

#[cfg(feature = "lab-hooks")]
#[test]
fn shim_action_count_is_bounded_per_callback() {
    let config = r#"
hl.on("window.open", function(w)
  for i = 1, 70 do
    hl.dispatch(hl.dsp.window.tag({ tag = "+n" .. i, window = w }))
  end
end)
"#;
    let input = format!("{}call window.open 1 win=1\nquit\n", shim_state_line(0, 0));
    let stdout = run_shim(config, &input);
    let actions = stdout
        .lines()
        .filter(|line| line.starts_with("action window tag "))
        .count();
    let rejected = stdout
        .lines()
        .filter(|line| *line == "action_rejected reason=limit")
        .count();
    assert_eq!(actions, 64, "{stdout:?}");
    assert_eq!(rejected, 6, "{stdout:?}");
    assert!(stdout.lines().any(|line| line == "done 1 ok"));
}

#[cfg(feature = "lab-hooks")]
#[test]
fn shim_workspace_mode_invoke_runs_closed_primitives_and_runtime_events() {
    let config = r#"
o = {}
function o.workspace_mode(spec)
  assert(spec.workspace == "1" and spec.mode == "floating")
  local w = hl.get_active_window()
  assert(w and w.id == 1 and w.floating == false)
  hl.workspace_rule({ workspace = "1", layout = "dwindle" })
  hl.workspace_rule({ workspace = "1", gaps_in = 0 })
  hl.dispatch(hl.dsp.window.tag({ tag = "+omarchy-floating-workspace", window = w }))
  hl.dispatch(hl.dsp.window.tag({ tag = "+omarchy-mode-floated", window = w }))
  hl.dispatch(hl.dsp.window.float({ action = "on", window = w }))
  hl.dispatch(hl.dsp.window.resize({ x = 204, y = 163, relative = false, window = w }))
  hl.dispatch(hl.dsp.window.center({ window = w }))
  hl.dispatch(hl.dsp.window.resize({ x = 112, y = 176, relative = false, window = w }))
  hl.dispatch(hl.dsp.window.move({ x = 22, y = 22, relative = false, window = w }))
  hl.dispatch(hl.dsp.window.move({ x = 36, y = 36, relative = true, window = w }))
  hl.dispatch(hl.dsp.window.move({ x = 0, y = 0, relative = true, window = w }))
  hl.dispatch(hl.dsp.window.fullscreen({ mode = "maximized", action = "unset", window = w }))
  hl.on("window.open", function(win)
    if win then
      hl.dispatch(hl.dsp.window.tag({ tag = "+opened", window = win }))
    end
    hl.on("window.destroy", function() end)
  end)
  hl.on("window.fullscreen", function() end)
end
"#;
    let input = format!(
        "{}invoke 7 workspace_mode 1 floating\ninvoke 8 workspace_mode 1 master\ninvoke 9 workspace_mode 1 bogus\ncall window.open 1 win=1\nquit\n",
        shim_state_line(0, 0)
    );
    let stdout = run_shim(config, &input);
    let lines: Vec<&str> = stdout.lines().collect();
    for expected in [
        "workspace_rule_dwindle 1",
        "runtime_ignored kind=workspace_rule",
        "action window tag address:0x1 +omarchy-floating-workspace",
        "action window tag address:0x1 +omarchy-mode-floated",
        "action window float address:0x1 on",
        "action window resize_abs address:0x1 204 163",
        "action window center address:0x1",
        "action window resize_abs address:0x1 112 176",
        "action window move_xy address:0x1 22 22",
        "action window move_rel address:0x1 36 36",
        "action window fullscreen address:0x1 maximized unset",
        "on window.open 1",
        "on window.fullscreen 2",
        "invoked 7 ok",
        "action window tag address:0x1 +opened",
        "on window.destroy 3",
        "done 1 ok",
    ] {
        assert!(
            lines.contains(&expected),
            "missing {expected:?} in {stdout:?}"
        );
    }
    assert!(
        !stdout.contains("move_rel address:0x1 0 0"),
        "zero relative move must be skipped: {stdout:?}"
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| **line == "protocol_error")
            .count(),
        2,
        "malformed invoke lines must be rejected: {stdout:?}"
    );
    let unavailable = run_shim(
        "hl.config({ general = { gaps_in = 5 } })",
        &format!(
            "{}invoke 1 workspace_mode 1 floating\nquit\n",
            shim_state_line(0, 0)
        ),
    );
    assert!(
        unavailable
            .lines()
            .any(|line| line == "invoked 1 unavailable"),
        "{unavailable:?}"
    );
    let failed = run_shim(
        "o = {}\nfunction o.workspace_mode() error('hostile-secret-boom') end\n",
        &format!(
            "{}invoke 5 workspace_mode 1 floating\nquit\n",
            shim_state_line(0, 0)
        ),
    );
    assert!(
        failed.lines().any(|line| line == "invoked 5 error"),
        "{failed:?}"
    );
    assert!(!failed.contains("hostile-secret-boom"), "{failed:?}");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn shim_dispatch_fn_invoke_loads_only_restricted_hl_functions() {
    let monitor = format!(
        "{},{},{},{},{},{},{},{},{}",
        shim_hex("HEADLESS-1"),
        320,
        240,
        1,
        0,
        0,
        320,
        240,
        2
    );
    let windows = format!(
        "10,0xa,{},{},1,{},40,40,200,120,1,0,0,{},1;20,0x14,{},{},1,{},40,40,296,216,0,0,0,{},1",
        shim_hex("foot"),
        shim_hex("float"),
        shim_hex("1"),
        shim_hex("keep"),
        shim_hex("foot"),
        shim_hex("tile"),
        shim_hex("1"),
        shim_hex("keep"),
    );
    let state = format!("state 2\t1\t0\t1\t{monitor}\t1,0,0,0;2,1,1,1\t-\t{windows}\n");
    let dock = |address: &str| {
        format!(
            "function()\n      local window = hl.get_window(\"address:{address}\")\n      if window and window.floating then\n        hl.dispatch(hl.dsp.window.alter_zorder({{ mode = \"top\", window = window }}))\n      end\n    end"
        )
    };
    let pwn = "/tmp/pikes-shim-dispatch-fn-pwn";
    let _ = fs::remove_file(pwn);
    let input = format!(
        "{state}invoke 3 dispatch_fn {}\ninvoke 4 dispatch_fn {}\ninvoke 5 dispatch_fn {}\ninvoke 6 dispatch_fn {}\ninvoke 0 dispatch_fn {}\ninvoke 7 dispatch_fn 7a7a\nquit\n",
        shim_hex(&dock("0xa")),
        shim_hex(&dock("0x14")),
        shim_hex(&format!("function() os.execute(\"touch {pwn}\") end")),
        shim_hex(&format!("function() return _G.os.execute(\"touch {pwn}\") end")),
        shim_hex(&dock("0xa")),
    );
    let stdout = run_shim("-- no config\n", &input);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines.contains(&"action window alter_zorder address:0xa top"),
        "{stdout:?}"
    );
    assert!(
        !stdout.contains("alter_zorder address:0x14"),
        "tiled window must not raise: {stdout:?}"
    );
    for expected in [
        "invoked 3 ok",
        "invoked 4 ok",
        "invoked 5 error",
        "invoked 6 error",
    ] {
        assert!(
            lines.contains(&expected),
            "missing {expected:?} in {stdout:?}"
        );
    }
    assert_eq!(
        lines
            .iter()
            .filter(|line| **line == "protocol_error")
            .count(),
        2,
        "zero seq and malformed hex must fail: {stdout:?}"
    );
    assert!(
        !Path::new(pwn).exists(),
        "restricted environment must not reach os.execute"
    );
    assert!(!stdout.contains("pikes-shim-dispatch-fn-pwn"), "{stdout:?}");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn shim_eval_lua_general_sources_handles_and_stateful_globals() {
    let source = |seq: u32, text: &str| format!("invoke {seq} eval {}\n", shim_hex(text));
    let config = "o = {}\n";
    let mut input = format!("{}", shim_state_line(0, 0));
    input.push_str(&source(1, "about = hl.window_rule({ match = { class = \"org.omarchy.about\" }, size = { 320, 240 } }); assert(about and about:is_enabled())"));
    input.push_str(&source(2, "if about then about:set_enabled(false); assert(about:is_enabled() == false) end; about = nil; about = hl.window_rule({ match = { class = \"org.omarchy.about\" }, size = { 320, 240 } }); assert(about:is_enabled())"));
    input.push_str(&source(3, "owners = owners or {}; owners[\"pkgs\"] = true; if owners[\"pkgs\"] then holder = hl.window_rule({ name = \"omarchy-remote-screen-share\", match = { class = \".*\" }, no_screen_share = false, enabled = true }); end; assert(holder:is_enabled())"));
    input.push_str(&source(4, "assert(owners[\"pkgs\"]); holder:set_enabled(nil); assert(holder:is_enabled()); holder.set_enabled(holder, false); assert(not holder:is_enabled()); holder.set_enabled(true); assert(holder.is_enabled(holder)); holder.set_enabled(false); assert(not holder:is_enabled())"));
    input.push_str(&source(5, "hl.config({ cursor = { invisible = false } })"));
    input.push_str(&source(
        6,
        "hl.monitor({ output = \"HEADLESS-1\", mode = \"preferred\" })",
    ));
    input.push_str(&source(
        7,
        "hl.device({ name = \"pikes-seat0\", enabled = false })",
    ));
    input.push_str(&source(8, "hl.config({ cursor = { invisible = false } }); hl.window_rule({ name = \"mixed-rule\", match = { class = \"x\" } })"));
    input.push_str(&source(9, "local x ="));
    input.push_str(&source(
        10,
        "hl.dispatch(hl.dsp.window.center({ window = \"address:0x1\" }))",
    ));
    input.push_str(&source(
        11,
        "hl.workspace_rule({ workspace = \"1\", layout = \"dwindle\" })",
    ));
    input.push_str(&source(
        12,
        "hl.config({ general = { layout = \"dwindle\" } })",
    ));
    input.push_str(&source(13, "  hl.config({})\r"));
    input.push_str("invoke 14 eval zz\nquit\n");
    let stdout = run_shim(config, &input);
    let lines: Vec<&str> = stdout.lines().collect();
    for expected in [
        "invoked 1 ok",
        "invoked 2 ok",
        "invoked 3 ok",
        "invoked 4 ok",
        "invoked 5 error",
        "invoked 6 error",
        "invoked 7 error",
        "invoked 8 error",
        "invoked 9 error",
        "invoked 10 ok",
        "invoked 11 ok",
        "invoked 12 ok",
        "runtime_config_ignored",
        "action window center address:0x1",
        "workspace_rule_dwindle 1",
        "config_layout dwindle",
    ] {
        assert!(
            lines
                .iter()
                .any(|line| line == &expected || line.contains(expected)),
            "missing {expected:?} in {stdout:?}"
        );
    }
    assert!(lines.contains(&"protocol_error"), "{stdout:?}");
    let rules: Vec<Vec<&str>> = lines
        .iter()
        .filter(|line| line.starts_with("rule\t"))
        .map(|line| line.split('\t').collect())
        .collect();
    let has_rule = |name: &str, disabled: bool| {
        rules.iter().any(|fields| {
            fields.get(20) == Some(&name) && (fields.get(21) == Some(&"0")) == disabled
        })
    };
    assert!(has_rule("@anon:1", false), "{stdout:?}");
    assert!(has_rule("@anon:1", true), "{stdout:?}");
    assert!(has_rule("@anon:2", false), "{stdout:?}");
    assert!(has_rule("omarchy-remote-screen-share", false), "{stdout:?}");
    assert!(has_rule("omarchy-remote-screen-share", true), "{stdout:?}");
    assert!(has_rule("mixed-rule", false), "{stdout:?}");
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_workspace_mode_results_are_truthful() {
    const OK_CONFIG: &str = "o = {}\nfunction o.workspace_mode(spec) end\n";
    const INVALID_CONFIG: &str = "o = {}\nfunction o.workspace_mode(spec)\n  hl.dispatch(hl.dsp.window.tag({ tag = \"+bad\", window = \"address:0xdeadbeef\" }))\nend\n";
    const PARTIAL_CONFIG: &str = "o = {}\nfunction o.workspace_mode(spec)\n  hl.dispatch(hl.dsp.focus({ workspace = 1 }))\n  hl.dispatch(hl.dsp.window.tag({ tag = \"+bad\", window = \"address:0xdeadbeef\" }))\nend\n";
    const LUA_ERROR_CONFIG: &str =
        "o = {}\nfunction o.workspace_mode(spec) error('hostile-secret-boom') end\n";
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = EvalAdapter::spawn(&sess, "truthful", OK_CONFIG);
    assert_eq!(
        adapter.eval("workspace_mode 1 floating"),
        "ok",
        "no-op Lua completion is truthful ok"
    );

    adapter.reload("invalid", INVALID_CONFIG);
    assert_eq!(
        adapter.eval("workspace_mode 1 floating"),
        "err rejected",
        "rejected action must not report ok"
    );
    adapter.wait_log_contains(
        "event workspace_mode result=rejected workspace=1 mode=floating accepted=0 rejected=1 uncertain=0",
        "rejected invoke summary",
    );
    assert!(adapter
        .log_text()
        .contains("event window_action result=rejected reason=unknown_window"));

    adapter.reload("partial", PARTIAL_CONFIG);
    sess.ctl("omarchy-workspace 2");
    sess.wait_status(
        |s| s.get("workspace").map(String::as_str) == Some("2"),
        T,
        "workspace 2 before partial eval",
    );
    assert_eq!(
        adapter.eval("workspace_mode 1 floating"),
        "err partial",
        "mixed accepted/rejected outcome must be partial"
    );
    sess.wait_status(
        |s| s.get("workspace").map(String::as_str) == Some("1"),
        T,
        "partial invoke applied valid workspace focus",
    );
    adapter.wait_log_contains(
        "event workspace_mode result=partial workspace=1 mode=floating accepted=1 rejected=1 uncertain=0",
        "partial invoke summary",
    );
    assert!(adapter
        .log_text()
        .contains("event window_action op=focus_workspace result=ok"));

    adapter.reload("lua_error", LUA_ERROR_CONFIG);
    assert_eq!(
        adapter.eval("workspace_mode 1 floating"),
        "err lua_error",
        "Lua error without accepted operations is lua_error"
    );
    adapter.wait_log_contains(
        "event workspace_mode result=lua_error workspace=1 mode=floating accepted=0 rejected=0 uncertain=0",
        "lua_error invoke summary",
    );
    assert!(!adapter.log_text().contains("hostile-secret-boom"));

    // Lock precheck still refuses before the runtime is invoked.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("eval lock");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked event");
    assert_eq!(adapter.eval("workspace_mode 1 floating"), "err locked");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "eval unlocked",
    );
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_dispatch_fn_raises_floating_window_through_real_lua() {
    let dock_source = |address: &str| {
        format!(
            "function()\n      local window = hl.get_window(\"address:{address}\")\n      if window and window.floating then\n        hl.dispatch(hl.dsp.window.alter_zorder({{ mode = \"top\", window = window }}))\n      end\n    end"
        )
    };
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.commit_solid([0x10, 0x20, 0x30, 0xFF], 320, 240, T)
        .expect("commit a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    b.commit_solid([0x40, 0x50, 0x60, 0xFF], 320, 240, T)
        .expect("commit b");
    let status = sess.wait_status(
        |s| parse_wm_layout(s).is_ok_and(|layout| layout.len() == 2),
        T,
        "two mapped windows",
    );
    let layout = parse_wm_layout(&status).expect("parse layout");
    let state = sess.ctl("omarchy-state");
    let id_a = state_window_id(&state, &layout[0].key());
    let id_b = state_window_id(&state, &layout[1].key());
    assert!(
        sess.ctl(&format!("omarchy-toggle-float {id_a}"))
            .starts_with("ok"),
        "float window a"
    );
    let key_a = layout[0].key();
    let adapter = EvalAdapter::spawn(&sess, "dockfn", "-- no config\n");
    let order = |sess: &SessionProc| -> Vec<String> {
        parse_wm_layout(&sess.status())
            .expect("parse layout")
            .iter()
            .map(|entry| entry.key())
            .collect()
    };
    let before = order(&sess);
    assert!(
        before.last() != Some(&key_a),
        "floating window must start below: {before:?}"
    );
    let floating = format!("0x{id_a:x}");
    let tiled = format!("0x{id_b:x}");
    assert_eq!(
        adapter.eval(&format!(
            "dispatch_fn {}",
            shim_hex(&dock_source(&floating))
        )),
        "ok",
        "pinned Dock function on the floating window"
    );
    adapter.wait_log_contains(
        "event window_action op=alter_zorder result=ok",
        "floating window raised through the authority",
    );
    adapter.wait_log_contains(
        "event dispatch_fn result=ok accepted=1 rejected=0 uncertain=0",
        "floating invoke summary",
    );
    sess.wait_status(
        |s| parse_wm_layout(s).is_ok_and(|layout| layout.len() == 2 && layout[1].key() == key_a),
        T,
        "floating window at the top of the z-order",
    );
    let noop_line = "event dispatch_fn result=ok accepted=0 rejected=0 uncertain=0";
    let noops = adapter.log_count(noop_line);
    assert_eq!(
        adapter.eval(&format!("dispatch_fn {}", shim_hex(&dock_source(&tiled)))),
        "ok",
        "pinned Dock function on the tiled window"
    );
    adapter.wait_log_count(noop_line, noops + 1, "tiled invoke no-op");
    assert_eq!(
        adapter.eval(&format!(
            "dispatch_fn {}",
            shim_hex(&dock_source("0xdeadbeef"))
        )),
        "ok",
        "pinned Dock function on a missing window"
    );
    adapter.wait_log_count(noop_line, noops + 2, "missing window invoke no-op");
    assert_eq!(
        adapter.log_count("event window_action op=alter_zorder result=ok"),
        1,
        "only the floating window may raise"
    );
    let pwn = std::env::temp_dir().join(format!("pikes-dispatch-fn-pwn-{}", std::process::id()));
    let _ = fs::remove_file(&pwn);
    let hostile = format!("function() os.execute(\"touch {}\") end", pwn.display());
    assert_eq!(
        adapter.eval(&format!("dispatch_fn {}", shim_hex(&hostile))),
        "err lua_error",
        "hostile function must not report ok"
    );
    adapter.wait_log_contains(
        "event dispatch_fn result=lua_error accepted=0 rejected=0 uncertain=0",
        "hostile function outcome",
    );
    assert!(
        !pwn.exists(),
        "restricted function environment must not run host commands"
    );
    let started = adapter.log_count("event dispatch_fn result=started");
    let oversized = format!("function() {} end", "a".repeat(520));
    for bad in [
        "dispatch_fn zz".to_string(),
        "dispatch_fn ".to_string(),
        format!("dispatch_fn {}", shim_hex("return 1")),
        format!("dispatch_fn {}", shim_hex("function()\u{7}end")),
        format!("dispatch_fn {}", shim_hex(&oversized)),
    ] {
        assert_eq!(adapter.eval(&bad), "err malformed", "{bad:?}");
    }
    assert_eq!(
        eval_raw_response(&adapter.socket, b"dispatch_fn \x01\n", true),
        "err malformed"
    );
    assert_eq!(
        adapter.log_count("event dispatch_fn result=started"),
        started,
        "malformed requests must not start an invoke"
    );
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("eval lock");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked event");
    assert_eq!(
        adapter.eval(&format!(
            "dispatch_fn {}",
            shim_hex(&dock_source(&floating))
        )),
        "err locked"
    );
    adapter.wait_log_contains(
        "event dispatch_fn result=rejected reason=locked",
        "locked dispatch_fn precheck",
    );
    lock.unlock_and_destroy().expect("unlock");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_eval_lua_window_rule_handles_stateful_globals_and_truthful_results() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let adapter = EvalAdapter::spawn(&sess, "eval-lua", "-- no config\n");
    let mut about = WmFixtureClient::connect(&sess.socket_path, false).expect("connect about");
    about.set_app_id("org.omarchy.about");
    about.set_title("About");
    about
        .commit_solid([0x10, 0x20, 0x30, 0xFF], 320, 240, T)
        .expect("commit about");
    sess.wait_status(
        |s| parse_wm_layout(s).is_ok_and(|layout| layout.len() == 1),
        T,
        "about window mapped",
    );
    let eval = |source: &str| adapter.eval(&format!("lua {}", shim_hex(source)));
    let requests_before = sess.val_u64("adapter_policy_eval_requests");
    assert_eq!(
        eval("g_rule = hl.window_rule({ match = { class = \"org.omarchy.about\" }, size = { 200, 100 } }); assert(g_rule and g_rule:is_enabled())"),
        "ok"
    );
    adapter.wait_log_contains(
        "event window_rule runtime=1 result=ok op=added name=@anon:1 rules=1",
        "anonymous runtime rule added",
    );
    adapter.wait_log_contains(
        "event eval_fn result=ok accepted=0 rejected=0 uncertain=0",
        "eval ok summary",
    );
    wait_until(
        || sess.val_u64("adapter_policy_eval_requests") > requests_before,
        T,
        "rules_changed triggers authority policy re-evaluation",
    )
    .expect("rules_changed propagation");
    assert_eq!(
        eval("assert(g_rule:is_enabled()); assert(g_rule:set_enabled(nil) == nil); assert(g_rule:is_enabled()); g_rule:set_enabled(false); assert(g_rule:is_enabled() == false)"),
        "ok"
    );
    adapter.wait_log_contains(
        "event window_rule runtime=1 result=ok op=disabled name=@anon:1 rules=0",
        "anonymous runtime rule disabled",
    );
    assert_eq!(
        eval("if g_rule then g_rule:set_enabled(false) end; g_rule = nil; g_rule = hl.window_rule({ match = { class = \"org.omarchy.about\" }, size = { 220, 120 } }); assert(g_rule:is_enabled())"),
        "ok"
    );
    adapter.wait_log_contains(
        "event window_rule runtime=1 result=ok op=added name=@anon:2 rules=1",
        "anonymous runtime rule replaced after nil",
    );
    assert_eq!(
        eval("omarchy_closed_capture_owners = omarchy_closed_capture_owners or {}; omarchy_closed_capture_owners[\"owner\"] = true; if omarchy_closed_capture_owners[\"owner\"] then hl.window_rule({ name = \"omarchy-remote-screen-share\", match = { class = \".*\" }, no_screen_share = false, enabled = true }); end"),
        "ok"
    );
    adapter.wait_log_contains(
        "event window_rule runtime=1 result=ok op=added name=omarchy-remote-screen-share rules=2",
        "named runtime rule added",
    );
    assert_eq!(
        eval("omarchy_closed_capture_owners[\"owner\"] = false; if not omarchy_closed_capture_owners[\"owner\"] then hl.window_rule({ name = \"omarchy-remote-screen-share\", match = { class = \".*\" }, no_screen_share = false, enabled = false }); end"),
        "ok"
    );
    adapter.wait_log_contains(
        "event window_rule runtime=1 result=ok op=disabled name=omarchy-remote-screen-share rules=1",
        "named runtime rule disabled",
    );
    assert_eq!(
        eval("forms_h = hl.window_rule({ name = \"forms-rule\", match = { class = \"forms\" } }); assert(forms_h:is_enabled()); forms_h.set_enabled(forms_h, false); assert(not forms_h:is_enabled()); forms_h.set_enabled(true); assert(forms_h.is_enabled(forms_h)); forms_h:set_enabled(\"bad\"); assert(forms_h.is_enabled())"),
        "ok"
    );
    adapter.wait_log_contains(
        "event window_rule runtime=1 result=ok op=added name=forms-rule rules=2",
        "dot and colon handle forms",
    );
    assert_eq!(
        eval("hl.config({ cursor = { invisible = false } })"),
        "err lua_error"
    );
    adapter.wait_log_contains("event runtime_config_ignored", "unsupported config ignored");
    assert_eq!(
        eval("hl.monitor({ output = \"HEADLESS-1\", mode = \"preferred\" })"),
        "err lua_error"
    );
    assert_eq!(
        eval("hl.device({ name = \"pikes-seat0\", enabled = false })"),
        "err lua_error"
    );
    assert_eq!(eval("local x ="), "err lua_error");
    for bad in [
        "lua zz".to_string(),
        format!("lua {}", shim_hex("   \n\t")),
        format!("lua {}", shim_hex("hl.config({})\r")),
        format!("lua {}", shim_hex(&"a".repeat(2049))),
    ] {
        assert_eq!(adapter.eval(&bad), "err malformed", "{bad:?}");
    }
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("eval lua lock");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked event");
    assert_eq!(
        eval("hl.window_rule({ name = \"locked-rule\", match = { class = \"x\" } })"),
        "err locked"
    );
    adapter.wait_log_contains(
        "event eval_fn result=rejected reason=locked",
        "locked eval rejected before runtime",
    );
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "eval lua unlocked",
    );
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_workspace_mode_timeout_and_reload_cancel_are_truthful() {
    const STALL_CONFIG: &str = "o = {}\nfunction o.workspace_mode(spec) while true do end end\n";
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = EvalAdapter::spawn(&sess, "stall", STALL_CONFIG);
    let started = Instant::now();
    assert_eq!(
        adapter.eval("workspace_mode 1 floating"),
        "err timeout_uncertain",
        "invoke deadline must report bounded uncertainty"
    );
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "invoke timeout not bounded: {:?}",
        started.elapsed()
    );
    adapter.wait_log_contains(
        "event workspace_mode result=timeout_uncertain workspace=1 mode=floating accepted=0 rejected=0 uncertain=1",
        "timeout_uncertain summary",
    );

    adapter.reload("stall2", STALL_CONFIG);
    let started_before = adapter.log_count("event workspace_mode result=started");
    let mut stream =
        UnixStream::connect(&adapter.socket).expect("connect reload-cancel eval client");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("reload-cancel read timeout");
    stream
        .write_all(b"workspace_mode 1 floating\n")
        .expect("write reload-cancel request");
    adapter.wait_log_count(
        "event workspace_mode result=started",
        started_before + 1,
        "invoke started before reload",
    );
    adapter.send_stdin("reload");
    adapter.wait_log_contains(
        "event workspace_mode result=cancelled reason=reload workspace=1 mode=floating",
        "reload cancellation summary",
    );
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("read reload-cancel response");
    assert_eq!(response.trim_end(), "err cancelled");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn external_adapter_eval_socket_receive_deadline_and_idle_behavior() {
    const OK_CONFIG: &str = "o = {}\nfunction o.workspace_mode(spec) end\n";
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let adapter = EvalAdapter::spawn(&sess, "deadline", OK_CONFIG);
    let socket = adapter.socket.clone();

    // Stalled client (connect, send nothing) gets bounded err timeout, then a
    // legitimate request is accepted.
    let started = Instant::now();
    let mut stalled = UnixStream::connect(&socket).expect("connect stalled eval client");
    stalled
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("stalled read timeout");
    let mut out = String::new();
    stalled
        .read_to_string(&mut out)
        .expect("read stalled eval response");
    assert_eq!(out.trim_end(), "err timeout");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(200) && elapsed < Duration::from_secs(2),
        "stalled receive deadline not bounded: {elapsed:?}"
    );
    adapter.wait_log_contains(
        "event eval_request_rejected reason=receive_timeout",
        "stalled receive timeout log",
    );
    assert_eq!(
        adapter.eval("workspace_mode 1 floating"),
        "ok",
        "legitimate request after stalled client"
    );

    // Bounded env eval updates the runtime env overlay and reaches launched apps.
    let env_marker = sess.runtime_dir.join("d242-eval-env.txt");
    let _ = fs::remove_file(&env_marker);
    let env_request = format!(
        "env {} {}\n",
        shim_hex("PIKES_EVAL_ENV"),
        shim_hex("value with space")
    );
    assert_eq!(
        eval_raw_response(&socket, env_request.as_bytes(), true),
        "ok"
    );
    let command = format!("printf '%s' \"$PIKES_EVAL_ENV\" > {}", env_marker.display());
    let launched = sess.ctl(&format!("session-exec {}", hex_arg(&command)));
    assert!(launched.starts_with("ok exec"), "env exec: {launched:?}");
    wait_until(
        || fs::read_to_string(&env_marker).is_ok_and(|text| text == "value with space"),
        T,
        "eval env reaches launched child",
    )
    .expect("eval env marker");
    let _ = fs::remove_file(&env_marker);

    // Partial request without newline has the same bounded receive deadline.
    let started = Instant::now();
    let mut partial = UnixStream::connect(&socket).expect("connect partial eval client");
    partial
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("partial read timeout");
    partial
        .write_all(b"workspace_mode 1 ")
        .expect("write partial eval request");
    let mut out = String::new();
    partial
        .read_to_string(&mut out)
        .expect("read partial eval response");
    assert_eq!(out.trim_end(), "err timeout");
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(
        adapter.eval("workspace_mode 1 floating"),
        "ok",
        "legitimate request after partial client"
    );

    // Disconnect mid-request clears cleanly and a later request succeeds.
    let mut dropped = UnixStream::connect(&socket).expect("connect dropping eval client");
    dropped
        .write_all(b"workspace_mode 1 ")
        .expect("write dropping eval request");
    drop(dropped);
    adapter.wait_log_contains(
        "event eval_request_rejected reason=disconnect",
        "disconnect cleanup log",
    );
    assert_eq!(
        adapter.eval("workspace_mode 1 floating"),
        "ok",
        "legitimate request after mid-request disconnect"
    );

    // Malformed/oversize/trailing inputs remain bounded malformed errors.
    assert_eq!(
        eval_raw_response(&socket, b"workspace_mode 1 bogus\n", true),
        "err malformed"
    );
    assert_eq!(
        eval_raw_response(&socket, b"workspace_mode 1 floating\nextra\n", true),
        "err malformed"
    );
    assert_eq!(
        eval_raw_response(&socket, &vec![b'a'; MAX_EVAL_REQUEST_BYTES + 8], true),
        "err malformed"
    );
    assert_eq!(
        eval_raw_response(&socket, b"env 1bad -\n", true),
        "err malformed"
    );

    // With no eval client the adapter stays poll-idle (no busy spin).
    thread::sleep(Duration::from_millis(120));
    let stat = |pid: u32| -> u64 {
        let text = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let fields: Vec<&str> = text
            .rsplit(')')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        let utime = fields
            .get(11)
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let stime = fields
            .get(12)
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        utime + stime
    };
    let pid = adapter.child.id();
    let cpu_before = stat(pid);
    thread::sleep(Duration::from_millis(400));
    let cpu_after = stat(pid);
    assert!(
        cpu_after.saturating_sub(cpu_before) <= 5,
        "idle eval adapter spin: {} ticks",
        cpu_after.saturating_sub(cpu_before)
    );
    assert_eq!(adapter.eval("workspace_mode 1 floating"), "ok");
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
fn opacity_frame(left: ([u8; 4], u16), right: ([u8; 4], u16)) -> Vec<u8> {
    fn blend(src: [u8; 4], milli: u16) -> [u8; 4] {
        let bg = pikes::backend::software::BACKGROUND;
        let m = u32::from(milli);
        let inv = 1000 - m;
        let channel = |s: u8, d: u8| ((u32::from(s) * m + u32::from(d) * inv + 500) / 1000) as u8;
        [
            channel(src[0], bg[0]),
            channel(src[1], bg[1]),
            channel(src[2], bg[2]),
            0xFF,
        ]
    }
    let l = blend(left.0, left.1);
    let r = blend(right.0, right.1);
    let mut out = Vec::with_capacity(320 * 240 * 4);
    for _y in 0..240 {
        for x in 0..320 {
            out.extend_from_slice(if x < 160 { &l } else { &r });
        }
    }
    out
}

#[cfg(feature = "lab-hooks")]
fn state_window_id(state: &str, key: &str) -> u64 {
    state
        .lines()
        .find_map(|line| {
            let rest = line.strip_prefix(&format!("window_meta={key},"))?;
            rest.split(',').next()?.parse::<u64>().ok()
        })
        .unwrap_or_else(|| panic!("missing window_meta id for {key}: {state:?}"))
}

#[cfg(feature = "lab-hooks")]
fn state_window_opacity(state: &str, key: &str) -> Option<(u16, u16, bool)> {
    state.lines().find_map(|line| {
        let rest = line.strip_prefix(&format!("window_opacity={key},"))?;
        let mut parts = rest.split(',');
        let active = parts.next()?.parse::<u16>().ok()?;
        let inactive = parts.next()?.parse::<u16>().ok()?;
        let opaque = parts.next()? == "1";
        (parts.next().is_none()).then_some((active, inactive, opaque))
    })
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_window_opacity_rules_tag_reeval_opaque_pixels_and_recovery() {
    const COL_L: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_R: [u8; 4] = [0x60, 0x50, 0x40, 0xFF];
    const LOCK: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut adapter = AdapterClient::connect(&sess);
    adapter.send(HELLO_LINE);
    assert_eq!(adapter.recv(), "ok hello\n");
    let ok = install_records(&mut adapter, 1, &["cfg window.rules 1"]);
    assert!(ok.starts_with("ok install"), "install: {ok}");
    sess.wait_status(
        |s| s.get("adapter_rules") == Some(&"1".to_string()),
        T,
        "rule capability accepted",
    );
    let rule = |opacity: Option<(u16, u16)>, tags: Vec<String>| PolicyResult {
        tags,
        opacity,
        ..PolicyResult::default()
    };
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.set_app_id("opacity.a");
    a.set_title("Alpha");
    let (seq_a, released_a) = a.begin_solid(COL_L, 320, 240).unwrap();
    let req_a = parse_policy_request(adapter.recv().trim()).expect("policy request a");
    assert_eq!(req_a.class, "opacity.a");
    assert!(req_a.tags.is_empty());
    let res_a = rule(Some((500, 250)), vec!["transparent-window*".to_string()]);
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(req_a.token, req_a.generation, &res_a).unwrap()
    ));
    a.wait_callback(seq_a, T).expect("a callback");
    a.wait_released(released_a + 1, T).expect("a release");
    wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|l| {
                l.len() == 1 && l[0].visible && l[0].tile_w == 320 && l[0].tile_h == 240
            })
        },
        T,
        "a tiled full width",
    )
    .expect("a tiled");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    b.set_app_id("opacity.b");
    b.set_title("Beta");
    let (seq_b, released_b) = b.begin_solid(COL_R, 320, 240).unwrap();
    let req_b = parse_policy_request(adapter.recv().trim()).expect("policy request b");
    assert_eq!(req_b.class, "opacity.b");
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(
            req_b.token,
            req_b.generation,
            &rule(Some((500, 250)), vec!["transparent-window*".to_string()])
        )
        .unwrap()
    ));
    b.wait_callback(seq_b, T).expect("b callback");
    b.wait_released(released_b + 1, T).expect("b release");
    let key_b = wait_until(
        || {
            parse_wm_layout(&sess.status()).is_ok_and(|l| {
                l.len() == 2
                    && l.iter()
                        .all(|e| e.visible && e.tile_w == 160 && e.tile_h == 240)
                    && l.iter().any(|e| e.focused && e.x == 160)
            })
        },
        T,
        "two tiled opacity windows",
    )
    .map(|()| {
        parse_wm_layout(&sess.status())
            .unwrap()
            .into_iter()
            .find(|e| e.x == 160)
            .unwrap()
            .key()
    })
    .expect("two tiled");
    let layout = parse_wm_layout(&sess.status()).unwrap();
    let key_a = layout.iter().find(|e| e.key() != key_b).unwrap().key();
    let state = sess.ctl("omarchy-state");
    assert_eq!(
        state_window_opacity(&state, &key_a),
        Some((500, 250, false)),
        "{state}"
    );
    assert_eq!(
        state_window_opacity(&state, &key_b),
        Some((500, 250, false)),
        "{state}"
    );
    let id_a = state_window_id(&state, &key_a);
    let id_b = state_window_id(&state, &key_b);
    // B focused -> active 500 on right, inactive 250 on left.
    sess.wait_output_raw(
        1,
        &opacity_frame((COL_L, 250), (COL_R, 500)),
        T,
        "active/inactive opacity",
    );
    assert_eq!(
        sess.ctl(&format!("omarchy-focus-window {id_a}")).trim_end(),
        format!("ok wm-focus-window {id_a}")
    );
    wait_until(
        || {
            parse_wm_layout(&sess.status())
                .is_ok_and(|l| l.iter().any(|e| e.key() == key_a && e.focused))
        },
        T,
        "focus a",
    )
    .expect("focus a");
    sess.wait_output_raw(
        1,
        &opacity_frame((COL_L, 500), (COL_R, 250)),
        T,
        "focus active opacity",
    );
    assert_eq!(
        sess.ctl(&format!("omarchy-focus-window {id_b}")).trim_end(),
        format!("ok wm-focus-window {id_b}")
    );
    wait_until(
        || {
            parse_wm_layout(&sess.status())
                .is_ok_and(|l| l.iter().any(|e| e.key() == key_b && e.focused))
        },
        T,
        "focus b",
    )
    .expect("focus b");
    // Runtime tag change requests bounded adapter re-evaluation with dynamic tags.
    assert_eq!(
        sess.ctl(&format!("omarchy-tag-window {id_b} +transparent"))
            .trim_end(),
        format!("ok wm-tag-window {id_b} +transparent")
    );
    let eval = parse_policy_request(adapter.recv().trim()).expect("policy eval request");
    assert_eq!(eval.class, "opacity.b");
    assert_eq!(eval.tags, vec!["transparent".to_string()]);
    let eval_result = rule(
        Some((985, 960)),
        vec!["transparent".to_string(), "transparent-window*".to_string()],
    );
    adapter.send(&format!(
        "{}\n",
        encode_policy_result(eval.token, eval.generation, &eval_result).unwrap()
    ));
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            state_window_opacity(&state, &key_b) == Some((985, 960, false))
                && state.contains(&format!(
                    "window_tags={key_b},transparent-window*,transparent"
                ))
        },
        T,
        "tag rule opacity applied",
    )
    .expect("tag rule opacity");
    sess.wait_output_raw(
        1,
        &opacity_frame((COL_L, 250), (COL_R, 985)),
        T,
        "rule opacity pixels",
    );
    // Malformed re-eval reply is rejected bounded and leaves opacity unchanged.
    assert_eq!(
        sess.ctl(&format!("omarchy-tag-window {id_b} +other"))
            .trim_end(),
        format!("ok wm-tag-window {id_b} +other")
    );
    let bad_eval = parse_policy_request(adapter.recv().trim()).expect("policy eval 2");
    assert_eq!(
        bad_eval.tags,
        vec!["transparent".to_string(), "other".to_string()]
    );
    adapter.send(&format!("policy {} 1broken\n", bad_eval.token));
    sess.wait_status(
        |s| s.get("adapter_policy_fallback_malformed") == Some(&"1".to_string()),
        T,
        "malformed eval fallback",
    );
    let state = sess.ctl("omarchy-state");
    assert_eq!(
        state_window_opacity(&state, &key_b),
        Some((985, 960, false))
    );
    // Opaque override forces 1/1 pixels; toggle back restores rule opacity.
    assert_eq!(
        sess.ctl(&format!("omarchy-set-window-opaque {id_b} true"))
            .trim_end(),
        format!("ok wm-set-window-opaque {id_b} true")
    );
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            state_window_opacity(&state, &key_b) == Some((1000, 1000, true))
        },
        T,
        "opaque true",
    )
    .expect("opaque true");
    sess.wait_output_raw(
        1,
        &opacity_frame((COL_L, 250), (COL_R, 1000)),
        T,
        "opaque pixels",
    );
    assert_eq!(
        sess.ctl(&format!("omarchy-set-window-opaque {id_b} toggle"))
            .trim_end(),
        format!("ok wm-set-window-opaque {id_b} false")
    );
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            state_window_opacity(&state, &key_b) == Some((985, 960, false))
        },
        T,
        "opaque toggled off",
    )
    .expect("opaque off");
    sess.wait_output_raw(
        1,
        &opacity_frame((COL_L, 250), (COL_R, 985)),
        T,
        "opaque off pixels",
    );
    // Worker SIGKILL recovery preserves opacity/opaque/tags and exact frame on
    // the same connection.
    let old_worker = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    assert_ne!(sess.worker_pid(), old_worker);
    sess.wait_output_raw(
        2,
        &opacity_frame((COL_L, 250), (COL_R, 985)),
        T,
        "recovered opacity frame",
    );
    let state = sess.ctl("omarchy-state");
    assert_eq!(
        state_window_opacity(&state, &key_b),
        Some((985, 960, false))
    );
    assert!(state.contains(&format!(
        "window_tags={key_b},transparent-window*,transparent,other"
    )));
    b.commit_solid([0x11, 0x22, 0x33, 0xFF], 320, 240, T)
        .expect("post-recovery frame");
    sess.wait_output_raw(
        2,
        &opacity_frame((COL_L, 250), ([0x11, 0x22, 0x33, 0xFF], 985)),
        T,
        "post-recovery next frame",
    );
    // Lock hides ordinary windows entirely; unlock restores opacity pixels.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    let lock_expected: Vec<u8> = (0..320 * 240)
        .flat_map(|_| [LOCK[0], LOCK[1], LOCK[2], 0xFF])
        .collect();
    sess.wait_output_raw(2, &lock_expected, T, "lock frame opacity independent");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_output_raw(
        2,
        &opacity_frame((COL_L, 250), ([0x11, 0x22, 0x33, 0xFF], 985)),
        T,
        "unlock restored opacity",
    );
}

fn rule_line_fields(
    class: &str,
    workspace: &str,
    modal: &str,
    name: &str,
    enabled: &str,
    size_raw: &str,
    move_raw: &str,
) -> Vec<String> {
    vec![
        "rule".to_string(),
        class.to_string(),
        String::new(),
        String::new(),
        String::new(),
        "+omarchy-mode-opened".to_string(),
        "1".to_string(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        "0".to_string(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        name.to_string(),
        enabled.to_string(),
        workspace.to_string(),
        modal.to_string(),
        size_raw.to_string(),
        move_raw.to_string(),
    ]
}

fn policy_request_result(
    rules: &[WindowRule],
    workspace: u32,
    class: &str,
    title: &str,
    monitor: (u32, u32),
) -> PolicyResult {
    let request = parse_policy_request(
        &encode_policy_request(11, 3, workspace, class, title, monitor.0, monitor.1)
            .expect("encode policy request"),
    )
    .expect("parse policy request");
    let (compiled, rejected) = policy::compile_rules(rules);
    assert_eq!(rejected, 0, "unexpected rejected rules");
    policy::evaluate_request(&compiled, &request).expect("policy result")
}

#[test]
fn rule_match_negative_and_workspace_modal_are_bounded() {
    use rule_match::{rule_full_match, RuleMatcher};
    assert_eq!(
        rule_full_match("negative:(?:foot|kitty)", "foot"),
        Ok(false)
    );
    assert_eq!(
        rule_full_match("negative:(?:foot|kitty)", "kitty"),
        Ok(false)
    );
    assert_eq!(
        rule_full_match("negative:(?:foot|kitty)", "alacritty"),
        Ok(true)
    );
    assert_eq!(
        rule_full_match("negative:(?:foot|kitty)|(?:wezterm)", "foot"),
        Ok(false)
    );
    assert_eq!(
        rule_full_match("negative:(?:foot|kitty)|(?:wezterm)", "wezterm"),
        Ok(false)
    );
    assert_eq!(
        rule_full_match("negative:(?:foot|kitty)|(?:wezterm)", "alacritty"),
        Ok(true)
    );
    assert_eq!(rule_full_match("negative:abc", "abc"), Ok(false));
    assert_eq!(rule_full_match("negative:abc", "xabc"), Ok(true));
    assert_eq!(RuleMatcher::compile("negative:"), Err("empty_negative"));
    assert_eq!(
        RuleMatcher::compile("negative:negative:a"),
        Err("nested_negative")
    );
    assert_eq!(RuleMatcher::compile("negative:("), Err("unclosed_group"));
    assert_eq!(
        RuleMatcher::compile("negative:a{2}"),
        Err("unsupported_repeat")
    );
    let branches = format!("{}|a", vec!["b"; 69].join("|"));
    let expensive = format!("negative:({branches})*");
    assert_eq!(
        rule_full_match(&expensive, &"a".repeat(120)),
        Err("step_budget")
    );
    assert_eq!(
        rule_match::Matcher::compile("(?:ab)"),
        rule_match::Matcher::compile("(?:ab)")
    );
}

#[test]
fn rule_protocol_26_fields_named_open_rule_and_bounds() {
    let open_size = "min(1100,monitor_w*0.64) min(760,monitor_h*0.68)";
    let open_move =
        "(monitor_w-min(1100,monitor_w*0.64))/2+(0) (monitor_h-min(760,monitor_h*0.68))/2+(0)";
    let fields = rule_line_fields(
        "",
        "r[1-1]",
        "0",
        "omarchy-floating-open-1",
        "1",
        open_size,
        open_move,
    );
    let mut text = shim_text(&[]);
    text.push_str(&fields.join("\t"));
    text.push('\n');
    let report = parse_shim_output(&text).expect("parse 26-field named open rule");
    assert_eq!(report.window_rules.len(), 1);
    let rule = &report.window_rules[0];
    assert_eq!(rule.name, "omarchy-floating-open-1");
    assert!(rule.enabled);
    assert_eq!(rule.match_workspace, "r[1-1]");
    assert_eq!(rule.match_modal, Some(false));
    assert_eq!(
        rule.props.size_expr,
        Some((
            "min(1100,monitor_w*0.64)".to_string(),
            "min(760,monitor_h*0.68)".to_string()
        ))
    );
    assert_eq!(
        rule.props.move_expr,
        Some((
            "(monitor_w-min(1100,monitor_w*0.64))/2+(0)".to_string(),
            "(monitor_h-min(760,monitor_h*0.68))/2+(0)".to_string()
        ))
    );
    assert_eq!(rule.props.float, Some(true));
    assert_eq!(rule.tag, "+omarchy-mode-opened");
    assert_eq!(rule.props.unsupported, 0);
    assert_eq!(
        protocol::parse_runtime_rule(&fields.join("\t"))
            .expect("runtime parse")
            .name,
        "omarchy-floating-open-1"
    );
    let disabled = rule_line_fields("", "", "", "omarchy-floating-open-1", "0", "", "");
    let mut text = shim_text(&[]);
    text.push_str(&disabled.join("\t"));
    text.push('\n');
    let report = parse_shim_output(&text).expect("parse disabled named rule");
    assert!(!report.window_rules[0].enabled);
    assert_eq!(report.window_rules[0].name, "omarchy-floating-open-1");
    assert!(
        !protocol::parse_runtime_rule(&disabled.join("\t"))
            .expect("runtime disable")
            .enabled
    );
    for (mut bad, why) in [
        (vec!["rule".to_string(); 25], "short"),
        (vec!["rule".to_string(); 27], "long"),
        (
            {
                let mut f = rule_line_fields("foot", "1", "", "", "1", "", "");
                f[20] = "bad name".to_string();
                f
            },
            "name",
        ),
        (
            {
                let mut f = rule_line_fields("foot", "1", "", "", "2", "", "");
                f[21] = "2".to_string();
                f
            },
            "enabled",
        ),
        (
            rule_line_fields("foot", "special:foo", "", "", "1", "", ""),
            "workspace special",
        ),
        (
            rule_line_fields("foot", "r[1-2147483647]", "", "", "1", "", ""),
            "workspace huge",
        ),
        (
            rule_line_fields("foot", "r[5-2]", "", "", "1", "", ""),
            "workspace order",
        ),
        (rule_line_fields("foot", "1", "2", "", "1", "", ""), "modal"),
        (
            rule_line_fields("foot", "1", "", "", "1", "1 2 3", ""),
            "size shape",
        ),
        (
            rule_line_fields("foot", "1", "", "", "1", &"1 ".repeat(70), ""),
            "size long",
        ),
    ] {
        if why == "short" || why == "long" {
            bad.truncate(if why == "short" { 25 } else { 27 });
        }
        let mut text = shim_text(&[]);
        text.push_str(&bad.join("\t"));
        text.push('\n');
        assert!(
            parse_shim_output(&text).is_err(),
            "accepted malformed rule {why}: {bad:?}"
        );
    }
    let mut empty_name = rule_line_fields("foot", "1", "", "", "1", "", "");
    empty_name[20] = String::new();
    assert!(protocol::parse_runtime_rule(&empty_name.join("\t")).is_err());
    let mut legacy20 = rule_line_fields("foot", "1", "", "", "1", "", "");
    legacy20.truncate(20);
    assert!(protocol::parse_runtime_rule(&legacy20.join("\t")).is_err());
}

#[test]
fn expression_pair_parses_open_rules_and_evaluates_geometry() {
    let size_text = "min(1100,monitor_w*0.64) min(760,monitor_h*0.68)";
    let move_text =
        "(monitor_w-min(1100,monitor_w*0.64))/2+(0) (monitor_h-min(760,monitor_h*0.68))/2+(0)";
    let size = rule_expr::parse_expression_pair(size_text).expect("size pair");
    let move_pair = rule_expr::parse_expression_pair(move_text).expect("move pair");
    let vars = rule_expr::ExprVars::unknown_window(320.0, 240.0);
    assert_eq!(rule_expr::evaluate_size_pair(&size, &vars), Ok((205, 163)));
    assert_eq!(
        rule_expr::evaluate_move_pair(&move_pair, &vars),
        Ok((58, 38))
    );
    let cascade_one =
        "(monitor_w-min(1100,monitor_w*0.64))/2+(36) (monitor_h-min(760,monitor_h*0.68))/2+(36)";
    let move_one = rule_expr::parse_expression_pair(cascade_one).expect("cascade 1 pair");
    assert_eq!(
        rule_expr::evaluate_move_pair(&move_one, &vars),
        Ok((94, 74))
    );
    for bad in ["", "1", "1 2 3", "1 \u{1}", "1 (2", "1 2+", "1\t2"] {
        assert!(
            rule_expr::parse_expression_pair(bad).is_err(),
            "accepted pair {bad:?}"
        );
    }
    let long = format!("{} 1", "1+".repeat(40));
    assert!(rule_expr::parse_expression_pair(&long).is_err());
    let big = format!("{} {}", "1".repeat(65), "1".repeat(65));
    assert!(rule_expr::parse_expression_pair(&big).is_err());
}

#[test]
fn policy_matches_workspace_ranges_negative_and_modal() {
    let make =
        |name: &str, class: &str, workspace: &str, modal: Option<bool>, tag: &str| WindowRule {
            name: name.to_string(),
            enabled: true,
            match_class: class.to_string(),
            match_title: String::new(),
            match_initial_title: String::new(),
            match_tag: String::new(),
            match_workspace: workspace.to_string(),
            match_modal: modal,
            tag: tag.to_string(),
            props: RuleProps {
                float: Some(true),
                size_expr: Some((
                    "min(1100,monitor_w*0.64)".to_string(),
                    "min(760,monitor_h*0.68)".to_string(),
                )),
                move_expr: Some((
                    "(monitor_w-min(1100,monitor_w*0.64))/2+(0)".to_string(),
                    "(monitor_h-min(760,monitor_h*0.68))/2+(0)".to_string(),
                )),
                ..RuleProps::default()
            },
        };
    let rules = [
        make(
            "open",
            "negative:(?:foot|kitty)",
            "r[1-2]",
            Some(false),
            "+omarchy-mode-opened",
        ),
        make("exact", "exact", "1", None, "+exact"),
        make("ws3", "foot", "3", None, "+ws3"),
        make("modal", "foot", "r[1-2]", Some(true), "+modal"),
    ];
    let result = policy_request_result(&rules, 1, "alacritty", "term", (320, 240));
    assert!(result.floating);
    assert_eq!(result.tags, vec!["omarchy-mode-opened*".to_string()]);
    assert_eq!(result.size, Some((205, 163)));
    assert_eq!(result.move_to, Some((58, 38)));
    assert!(!result.deferred);
    let foot = policy_request_result(&rules, 1, "foot", "term", (320, 240));
    assert!(foot.tags.is_empty());
    let exact = policy_request_result(&rules, 1, "exact", "", (320, 240));
    assert!(exact.tags.contains(&"exact*".to_string()));
    let ws3 = policy_request_result(&rules, 3, "foot", "", (320, 240));
    assert!(ws3.tags.contains(&"ws3*".to_string()));
    assert!(!ws3.tags.contains(&"omarchy-mode-opened*".to_string()));
    let ws2 = policy_request_result(&rules, 2, "alacritty", "", (320, 240));
    assert!(ws2.tags.contains(&"omarchy-mode-opened*".to_string()));
    let modal = policy_request_result(&rules, 1, "foot", "", (320, 240));
    assert!(!modal.floating);
    assert!(modal.tags.is_empty());
    let (compiled, rejected) =
        policy::compile_rules(&[make("badws", "x", "r[1-11]", None, "+bad")]);
    assert_eq!((compiled.len(), rejected), (0, 1));
}

#[test]
fn named_rule_runtime_replace_disable_and_overflow_are_bounded() {
    let rule = |name: &str, class: &str, tag: &str, size: Option<(u32, u32)>| WindowRule {
        name: name.to_string(),
        enabled: true,
        match_class: class.to_string(),
        match_title: String::new(),
        match_initial_title: String::new(),
        match_tag: String::new(),
        match_workspace: "r[1-1]".to_string(),
        match_modal: Some(false),
        tag: tag.to_string(),
        props: RuleProps {
            float: Some(true),
            size,
            ..RuleProps::default()
        },
    };
    let initial = [
        rule("omarchy-floating-open-1", "", "+one", Some((10, 10))),
        rule("named-b", "foot", "+two", Some((20, 20))),
        rule("omarchy-floating-open-1", "", "+replaced", Some((30, 30))),
    ];
    let (mut compiled, rejected) = policy::compile_rules(&initial);
    assert_eq!(rejected, 0);
    assert_eq!(compiled.len(), 2);
    let mut built = rule("omarchy-floating-open-1", "", "+new", Some((40, 40)));
    let updated = policy::update_named_rule(&mut compiled, &built, 4).expect("replace");
    assert_eq!(updated, policy::RuleUpdate::Replaced);
    assert_eq!(compiled.len(), 2);
    let request =
        parse_policy_request(&encode_policy_request(1, 1, 1, "", "", 320, 240).unwrap()).unwrap();
    let result = policy::evaluate_request(&compiled, &request).unwrap();
    assert_eq!(result.tags, vec!["new*".to_string()]);
    assert_eq!(result.size, Some((40, 40)));
    assert_eq!(
        policy::update_named_rule(&mut compiled, &rule("named-c", "", "+c", None), 2),
        Err("limit")
    );
    assert_eq!(compiled.len(), 2);
    built.enabled = false;
    built.name = "omarchy-floating-open-1".to_string();
    let disabled = policy::update_named_rule(&mut compiled, &built, 2).expect("disable");
    assert_eq!(disabled, policy::RuleUpdate::Disabled);
    assert_eq!(compiled.len(), 1);
    built.name = "absent".to_string();
    assert_eq!(
        policy::update_named_rule(&mut compiled, &built, 2),
        Ok(policy::RuleUpdate::Missing)
    );
    let mut bad = rule("bad name", "", "+x", None);
    assert_eq!(
        policy::update_named_rule(&mut compiled, &bad, 2),
        Err("invalid_name")
    );
    bad.name = "ok".to_string();
    bad.enabled = false;
    assert_eq!(
        policy::update_named_rule(&mut compiled, &bad, 2),
        Ok(policy::RuleUpdate::Missing)
    );
    let (mut loaded, rejected) = policy::compile_rules(&[rule("open", "", "+open", None), {
        let mut off = rule("open", "", "", None);
        off.enabled = false;
        off
    }]);
    assert_eq!(rejected, 0);
    assert!(loaded.is_empty());
    loaded.push(
        policy::compile_rules(&[rule("a", "", "+a", None)])
            .0
            .remove(0),
    );
    assert_eq!(loaded.len(), 1);
}

#[test]
fn d234_closed_rule_properties_parse_evaluate_and_wire_roundtrip() {
    let mut fields = rule_line_fields("foot", "", "0", "", "1", "", "");
    fields.extend(["1", "1", "always", "1", "1"].map(str::to_string));
    let mut text = shim_text(&[]);
    text.push_str(&fields.join("\t"));
    text.push('\n');
    let report = parse_shim_output(&text).expect("31-field shim rule");
    let props = &report.window_rules[0].props;
    assert_eq!(props.no_follow_mouse, Some(true));
    assert_eq!(props.no_dim, Some(true));
    assert_eq!(props.idle_inhibit, Some(RuleIdleInhibit::Always));
    assert_eq!(props.keep_aspect_ratio, Some(true));
    assert_eq!(props.no_screen_share, Some(true));
    assert_eq!(props.unsupported, 0);

    let legacy = rule_line_fields("foot", "", "0", "", "1", "", "");
    let mut text = shim_text(&[]);
    text.push_str(&legacy.join("\t"));
    text.push('\n');
    let report = parse_shim_output(&text).expect("legacy 26-field shim rule");
    let props = &report.window_rules[0].props;
    assert_eq!(props.no_follow_mouse, None);
    assert_eq!(props.no_dim, None);
    assert_eq!(props.idle_inhibit, None);
    assert_eq!(props.keep_aspect_ratio, None);
    assert_eq!(props.no_screen_share, None);

    for (raw, expected) in [
        ("none", Some(RuleIdleInhibit::None)),
        ("focus", Some(RuleIdleInhibit::Focus)),
        ("fullscreen", Some(RuleIdleInhibit::Fullscreen)),
    ] {
        let mut mutated = fields.clone();
        mutated[28] = raw.to_string();
        let mut text = shim_text(&[]);
        text.push_str(&mutated.join("\t"));
        text.push('\n');
        let report = parse_shim_output(&text).expect("extended idle mode");
        assert_eq!(report.window_rules[0].props.idle_inhibit, expected);
    }
    let mut mutated = fields.clone();
    mutated[26] = "0".to_string();
    let mut text = shim_text(&[]);
    text.push_str(&mutated.join("\t"));
    text.push('\n');
    let report = parse_shim_output(&text).expect("extended bool false");
    assert_eq!(report.window_rules[0].props.no_follow_mouse, Some(false));
    for index in [26, 27, 28, 29, 30] {
        let bad_value = if index == 28 { "bogus" } else { "2" };
        let mut mutated = fields.clone();
        mutated[index] = bad_value.to_string();
        let mut text = shim_text(&[]);
        text.push_str(&mutated.join("\t"));
        text.push('\n');
        assert!(
            parse_shim_output(&text).is_err(),
            "accepted bad extended field {index}={bad_value}"
        );
    }

    let rule = |class: &str, props: RuleProps| WindowRule {
        name: String::new(),
        enabled: true,
        match_class: class.to_string(),
        match_title: String::new(),
        match_initial_title: String::new(),
        match_tag: String::new(),
        match_workspace: String::new(),
        match_modal: None,
        tag: String::new(),
        props,
    };
    let rules = [
        rule(
            "x",
            RuleProps {
                no_follow_mouse: Some(true),
                no_dim: Some(true),
                idle_inhibit: Some(RuleIdleInhibit::Always),
                keep_aspect_ratio: Some(true),
                no_screen_share: Some(true),
                ..RuleProps::default()
            },
        ),
        rule(
            "x",
            RuleProps {
                no_follow_mouse: Some(false),
                idle_inhibit: Some(RuleIdleInhibit::None),
                no_screen_share: Some(false),
                ..RuleProps::default()
            },
        ),
        rule(
            "x",
            RuleProps {
                idle_inhibit: Some(RuleIdleInhibit::Fullscreen),
                ..RuleProps::default()
            },
        ),
    ];
    let (compiled, rejected) = policy::compile_rules(&rules);
    assert_eq!(rejected, 0);
    let result = policy::evaluate(&compiled, "x", "", (320, 240));
    assert_eq!(result.no_follow_mouse, Some(false));
    assert_eq!(result.no_dim, Some(true));
    assert_eq!(result.idle_inhibit, Some(RuleIdleInhibit::Fullscreen));
    assert_eq!(result.keep_aspect_ratio, Some(true));
    assert_eq!(result.no_screen_share, Some(false));
    assert_eq!(result.unsupported, 0);
    let unmatched = policy::evaluate(&compiled, "y", "", (320, 240));
    assert_eq!(unmatched.no_follow_mouse, None);
    assert_eq!(unmatched.no_dim, None);
    assert_eq!(unmatched.idle_inhibit, None);
    assert_eq!(unmatched.keep_aspect_ratio, None);
    assert_eq!(unmatched.no_screen_share, None);

    let extended = PolicyResult {
        opacity: Some((985, 960)),
        pinned: true,
        deferred: true,
        no_follow_mouse: Some(true),
        no_dim: Some(false),
        idle_inhibit: Some(RuleIdleInhibit::Focus),
        keep_aspect_ratio: Some(true),
        no_screen_share: Some(false),
        ..PolicyResult::default()
    };
    let line = encode_policy_result(9, 4, &extended).unwrap();
    let parts: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(parts.len(), 21);
    assert_eq!(parse_policy_result(&line).unwrap(), (9, 4, extended));
    for bad in [
        line.replace(" 1 1 0 focus 1 0", " 2 1 0 focus 1 0"),
        line.replace("focus", "bogus"),
        line.replace(" 1 0 focus", " 1 2 focus"),
    ] {
        assert!(parse_policy_result(&bad).is_err(), "accepted {bad:?}");
    }
    let legacy15 = PolicyResult {
        opacity: Some((985, 960)),
        pinned: true,
        ..PolicyResult::default()
    };
    let line15 = encode_policy_result(9, 4, &legacy15).unwrap();
    assert_eq!(line15.split_whitespace().count(), 15);
    assert_eq!(parse_policy_result(&line15).unwrap().2.no_dim, None);
    let legacy16 = PolicyResult {
        deferred: true,
        ..PolicyResult::default()
    };
    let line16 = encode_policy_result(9, 4, &legacy16).unwrap();
    assert_eq!(line16.split_whitespace().count(), 16);
    assert!(parse_policy_result(&line16).unwrap().2.deferred);
}

#[test]
fn load_report_open_rule_compiles_and_evaluates_from_26_fields() {
    let class = "";
    let workspace = "r[1-1]";
    let modal = "0";
    let name = "omarchy-floating-open-1";
    let enabled = "1";
    let size_raw = "min(1100,monitor_w*0.64) min(760,monitor_h*0.68)";
    let move_raw =
        "(monitor_w-min(1100,monitor_w*0.64))/2+(0) (monitor_h-min(760,monitor_h*0.68))/2+(0)";
    let fields = rule_line_fields(class, workspace, modal, name, enabled, size_raw, move_raw);
    let mut text = shim_text(&[]);
    text.push_str(&fields.join("\t"));
    text.push('\n');
    let report = parse_shim_output(&text).expect("parse load report");
    let (compiled, rejected) = policy::compile_rules(&report.window_rules);
    assert_eq!((compiled.len(), rejected), (1, 0));
    let result = policy_request_result(&report.window_rules, 1, "foot", "term", (320, 240));
    assert!(result.floating);
    assert_eq!(result.size, Some((205, 163)));
    assert_eq!(result.move_to, Some((58, 38)));
    assert_eq!(result.tags, vec!["omarchy-mode-opened*".to_string()]);
}

#[test]
fn shim_bind_metadata_translates_to_8_token_rec_and_drops_invalid_description() {
    let text = shim_text(&[
        "bind\tSUPER + W\tClose window\texec\tomarchy-close\tdescription",
        "bind\tSUPER + code:20\tResize left\tnative\tresize:-100:0\tdescription",
        "bind\tSUPER + T\tBad\\nDesc\texec\tcmd\tdescription",
    ]);
    let report = parse_shim_output(&text).expect("parse metadata shim");
    let translation = translate(&report, "t1").expect("translate metadata");
    assert_eq!(translation.bindings.len(), 3);
    assert_eq!(translation.bindings[0].key_label, "W");
    assert_eq!(translation.bindings[0].description, "Close window");
    assert_eq!(translation.bindings[1].key_label, "code:20");
    assert_eq!(translation.bindings[1].description, "Resize left");
    assert_eq!(translation.bindings[2].description, "");
    assert_eq!(
        encode_install(3, &translation),
        "install 3 3\nrec 64 17 alias t1-0 - 57 436c6f73652077696e646f77\nrec 64 12 native resize:-100:0 - 636f64653a3230 526573697a65206c656674\nrec 64 20 alias t1-2 - 54 -\nend 3\n"
    );
}

#[cfg(feature = "lab-hooks")]
#[test]
fn authority_bind_metadata_is_exposed_atomically_and_keeps_last_good_labels() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = AdapterClient::connect(&sess);
    client.send(HELLO_LINE);
    assert_eq!(client.recv(), "ok hello\n");
    assert_eq!(sess.ctl("omarchy-binds"), "ok\nend 0 0\n");
    let generation = sess.status()["authority_state_generation"].clone();
    assert_eq!(
        sess.ctl("omarchy-binds extra"),
        "err usage: omarchy-binds\n"
    );
    let ok = install_records(
        &mut client,
        1,
        &[
            "rec 64 28 alias c1-0 - 52455455524e 5465726d696e616c",
            "rec 64 105 native focus_left - 4c454654 466f637573206c656674",
        ],
    );
    assert!(
        ok.starts_with("ok install token=1 gen=1 records=2 native=1 aliases=1 defaults=0"),
        "labeled install: {ok}"
    );
    let expected = "ok\nbind 64 28 0 52455455524e 5465726d696e616c\nbind 64 105 0 4c454654 466f637573206c656674\nend 2 2\n";
    assert_eq!(sess.ctl("omarchy-binds"), expected);
    assert_eq!(sess.status()["authority_state_generation"], generation);
    let long_key = "61".repeat(65);
    let long_desc = "61".repeat(257);
    for (token, record) in [
        (2u64, "rec 64 30 native focus_next - 20 4e6577".to_string()),
        (3, "rec 64 30 native focus_next - 4e 0a".to_string()),
        (4, "rec 64 30 native focus_next - 4 4e6577".to_string()),
        (
            5,
            format!("rec 64 30 native focus_next - {long_key} 4e6577"),
        ),
        (6, format!("rec 64 30 native focus_next - 4e {long_desc}")),
    ] {
        let reply = install_records(&mut client, token, &[record.as_str()]);
        assert_eq!(
            reply,
            format!("err install token={token} reason=invalid_record\n"),
            "record {record}"
        );
        assert_eq!(sess.ctl("omarchy-binds"), expected);
    }
    let rejected = install_records(
        &mut client,
        7,
        &[
            "rec 64 28 alias c7-0 - 4e 4e6577",
            "rec 64 28 alias c7-1 - 4f 4f6c64",
        ],
    );
    assert_eq!(rejected, "err install token=7 reason=duplicate_chord\n");
    assert_eq!(sess.ctl("omarchy-binds"), expected);
    let ok = install_records(
        &mut client,
        8,
        &["rec 0 99 alias c8-0 - 5052494e54 53637265656e73686f74"],
    );
    assert!(ok.starts_with("ok install token=8 gen=2 records=1"));
    assert_eq!(
        sess.ctl("omarchy-binds"),
        "ok\nbind 0 99 0 5052494e54 53637265656e73686f74\nend 1 1\n"
    );
    assert_eq!(sess.status()["authority_state_generation"], generation);
    sess.quit();
}
