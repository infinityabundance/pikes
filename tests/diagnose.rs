//! Default-suite tests for the bounded read-only structured diagnostic
//! control-plane record (`ctl diagnose` / `pikes diagnose`), the canonical
//! machine-readable schema (`pikes diagnose --schema`) and the external
//! POSIX sh+awk lab journal export fixture.
//!
//! Scope: canonical schema/order/kind/redaction/determinism, authority session
//! identity and state-generation progression, distinct committed-vs-verified
//! lock evidence in engaging/locked/recovery/lost states, lock-truth reporting
//! without content, recovery epoch/generation counters, responsiveness under
//! stalled control readers, and offline adapter bounds/injection rejection
//! deriving all field lists from the canonical schema.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use common::{FixtureClient, LockFixtureClient, SessionProc, WmFixtureClient};
use pikes::session::MAX_DIAGNOSE_BYTES;
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

#[derive(Debug)]
struct SchemaField {
    name: String,
    numeric: bool,
    required: bool,
    exported: bool,
}

#[derive(Debug)]
struct CanonicalSchema {
    raw: String,
    max_bytes: usize,
    version_field: String,
    diagnose_version: String,
    fields: Vec<SchemaField>,
}

fn load_schema() -> CanonicalSchema {
    let out = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("diagnose")
        .arg("--schema")
        .output()
        .expect("run pikes diagnose --schema");
    assert!(
        out.status.success(),
        "pikes diagnose --schema failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let raw = String::from_utf8(out.stdout).expect("schema is UTF-8");
    assert!(raw.is_ascii(), "schema must be ASCII");
    assert!(
        raw.len() <= MAX_DIAGNOSE_BYTES,
        "schema exceeds diagnose bound: {} bytes",
        raw.len()
    );
    assert!(raw.starts_with("ok\n"), "schema framing: {raw}");
    assert!(raw.ends_with("end\n"), "schema framing: {raw}");
    let mut max_bytes = None;
    let mut version_field = None;
    let mut diagnose_version = None;
    let mut declared_count = None;
    let mut fields = Vec::new();
    for line in raw.lines() {
        if line == "ok" || line == "end" || line.is_empty() {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .unwrap_or_else(|| panic!("malformed schema line {line:?}"));
        match key {
            "schema_version" => assert_eq!(value, "1"),
            "diagnose_version" => diagnose_version = Some(value.to_string()),
            "max_diagnose_bytes" => {
                max_bytes = Some(value.parse::<usize>().expect("schema max bytes"));
            }
            "version_field" => version_field = Some(value.to_string()),
            "field_count" => {
                declared_count = Some(value.parse::<usize>().expect("schema field count"));
            }
            "field" => {
                let parts: Vec<&str> = value.split(':').collect();
                assert_eq!(
                    parts.len(),
                    4,
                    "malformed schema field descriptor {value:?}"
                );
                let numeric = match parts[1] {
                    "numeric" => true,
                    "label" => false,
                    other => panic!("unknown schema field kind {other:?}"),
                };
                let required = match parts[2] {
                    "1" => true,
                    "0" => false,
                    other => panic!("invalid required flag {other:?}"),
                };
                let exported = match parts[3] {
                    "1" => true,
                    "0" => false,
                    other => panic!("invalid exported flag {other:?}"),
                };
                assert!(!parts[0].is_empty(), "empty schema field name");
                fields.push(SchemaField {
                    name: parts[0].to_string(),
                    numeric,
                    required,
                    exported,
                });
            }
            other => panic!("unknown schema key {other:?}"),
        }
    }
    let max_bytes = max_bytes.expect("schema max_diagnose_bytes");
    assert_eq!(max_bytes, MAX_DIAGNOSE_BYTES);
    let version_field = version_field.expect("schema version_field");
    let diagnose_version = diagnose_version.expect("schema diagnose_version");
    assert_eq!(declared_count, Some(fields.len()));
    assert_eq!(fields.len(), 76, "diagnose schema field count");
    assert_eq!(fields[0].name, version_field);
    let mut names = BTreeSet::new();
    for field in &fields {
        assert!(
            names.insert(field.name.as_str()),
            "duplicate schema field {}",
            field.name
        );
        assert!(
            field.exported || !field.required,
            "required field must be exported: {}",
            field.name
        );
    }
    CanonicalSchema {
        raw,
        max_bytes,
        version_field,
        diagnose_version,
        fields,
    }
}

fn schema() -> &'static CanonicalSchema {
    static SCHEMA: OnceLock<CanonicalSchema> = OnceLock::new();
    SCHEMA.get_or_init(load_schema)
}

fn schema_field(name: &str) -> &'static SchemaField {
    schema()
        .fields
        .iter()
        .find(|field| field.name == name)
        .unwrap_or_else(|| panic!("field {name} missing from canonical schema"))
}

fn parse_diagnose(response: &str) -> BTreeMap<String, String> {
    let schema = schema();
    assert!(
        response.len() <= schema.max_bytes,
        "diagnose response exceeded bound: {} bytes",
        response.len()
    );
    assert!(response.is_ascii(), "diagnose response must be ASCII");
    assert!(
        response.starts_with("ok\n"),
        "diagnose response: {response}"
    );
    assert!(
        response.ends_with("end\n"),
        "diagnose response missing end: {response}"
    );
    let mut map = BTreeMap::new();
    let mut ordered = Vec::new();
    for line in response.lines() {
        if line == "ok" || line == "end" || line.is_empty() {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .unwrap_or_else(|| panic!("malformed diagnose line {line:?}"));
        assert!(
            !key.is_empty() && !value.is_empty(),
            "empty diagnose field: {line:?}"
        );
        assert!(
            value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'),
            "diagnose value has invalid chars: {line:?}"
        );
        assert!(
            map.insert(key.to_string(), value.to_string()).is_none(),
            "duplicate diagnose field {key}"
        );
        ordered.push(key.to_string());
    }
    let expected: Vec<&str> = schema
        .fields
        .iter()
        .map(|field| field.name.as_str())
        .collect();
    let got: Vec<&str> = ordered.iter().map(String::as_str).collect();
    assert_eq!(
        got, expected,
        "diagnose field names/order must match the canonical schema exactly"
    );
    for field in &schema.fields {
        let value = &map[&field.name];
        if field.numeric {
            assert!(
                value.bytes().all(|b| b.is_ascii_digit()),
                "numeric schema field {} has non-numeric value {value:?}",
                field.name
            );
        }
    }
    map
}

fn u64_of(map: &BTreeMap<String, String>, key: &str) -> u64 {
    map.get(key)
        .unwrap_or_else(|| panic!("missing diagnose field {key}"))
        .parse()
        .unwrap_or_else(|_| panic!("non-numeric diagnose field {key}={:?}", map[key]))
}

fn assert_session_id(value: &str) {
    assert_eq!(
        value.len(),
        16,
        "session id must be 16 hex chars: {value:?}"
    );
    assert!(
        value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "session id must be lowercase hex: {value:?}"
    );
}

fn wait_quiet(sess: &SessionProc, what: &str) {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
}

fn export_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("lab")
        .join("journal_export.sh")
}

fn write_schema_file(dir: &Path) -> PathBuf {
    let path = dir.join("diagnose.schema");
    fs::write(&path, &schema().raw).expect("write canonical schema fixture");
    path
}

fn release_from_marker(marker: &Path) {
    let mut path = marker.as_os_str().to_os_string();
    path.push(".release");
    fs::write(PathBuf::from(path), b"go\n").expect("write fault release");
}

/// Run the lab export fixture with an explicit argument list.
fn run_export_args(args: &[String], stdin_data: Option<&str>) -> (bool, String, String) {
    let mut cmd = Command::new("sh");
    cmd.arg(export_script());
    cmd.args(args);
    cmd.stdin(if stdin_data.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn journal export adapter");
    if let Some(data) = stdin_data {
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(data.as_bytes())
            .expect("write adapter stdin");
    }
    let output = child.wait_with_output().expect("wait export adapter");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn run_export(
    schema_path: &Path,
    args: &[&str],
    stdin_data: Option<&str>,
) -> (bool, String, String) {
    let mut full = vec!["--schema".to_string(), schema_path.display().to_string()];
    full.extend(args.iter().map(|arg| (*arg).to_string()));
    run_export_args(&full, stdin_data)
}

fn replace_field_line(diagnose: &str, field: &str, replacement: &str) -> String {
    diagnose
        .lines()
        .map(|line| {
            if line.starts_with(&format!("{field}=")) {
                replacement.to_string()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

#[test]
fn canonical_diagnose_schema_is_machine_readable_and_bounded() {
    let schema = schema();
    assert_eq!(schema.diagnose_version, "1");
    assert_eq!(schema.version_field, "diagnose_version");
    assert!(schema.raw.len() <= MAX_DIAGNOSE_BYTES);
    assert_eq!(schema.fields.len(), 76);
    let required = schema.fields.iter().filter(|f| f.required).count();
    let exported = schema.fields.iter().filter(|f| f.exported).count();
    assert!(required > 0 && exported >= required);
    assert!(schema_field("authority_session_id").required);
    assert!(schema_field("authority_state_generation").numeric);
    assert!(schema_field("lock_outputs_committed").numeric);
    assert!(schema_field("lock_outputs_secure_verified").numeric);
    assert!(!schema
        .fields
        .iter()
        .any(|field| field.name == "lock_outputs_secure"));

    // `--schema` is standalone and rejects combination with runtime arguments
    // or extra positional arguments explicitly.
    let combined = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args(["diagnose", "--schema", "--runtime-dir", "/tmp"])
        .output()
        .expect("run combined diagnose schema");
    assert!(!combined.status.success());
    let extra = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args(["diagnose", "--schema", "extra"])
        .output()
        .expect("run extra diagnose schema");
    assert!(!extra.status.success());
}

#[test]
fn diagnose_schema_bounds_determinism_and_redaction() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("client connect");
    let hostile_title = "LEAKTITLE\u{1b}[31m;touch /tmp/pikes-leak;$(id)`x`";
    let hostile_app_id = "LEAKAPP;rm -rf /tmp/nope";
    client.set_title(hostile_title);
    client.set_app_id(hostile_app_id);
    client
        .commit_solid([0x11, 0x22, 0x33, 0xFF], 320, 216, T)
        .expect("solid commit");
    sess.wait_status(
        |s| s.get("wm_windows").is_some_and(|v| v == "1"),
        T,
        "wm client mapped",
    );
    // Exercise synthetic input with a distinctive keycode; input events must
    // never appear in the diagnostic record.
    let _ = sess.ctl("synthetic-key 917 pressed");
    let _ = sess.ctl("synthetic-key 917 released");
    wait_quiet(&sess, "quiet before diagnose");

    let first = sess.ctl("diagnose");
    let map = parse_diagnose(&first);
    assert_eq!(map["diagnose_version"], "1");
    assert_eq!(map["scope"], "session-authority");
    assert_eq!(map["redaction"], "closed-numeric-labels");
    assert_eq!(map["component_authority"], "pikes-session");
    assert_session_id(&map["authority_session_id"]);
    assert_eq!(map["presentation_mode"], "worker");
    assert_eq!(map["worker_presenter"], "software");
    assert_eq!(map["worker_phase"], "running");
    assert_eq!(map["worker_retired_cap"], "8");
    assert_eq!(map["lock_phase"], "unlocked");
    assert_eq!(map["locked"], "0");
    assert_eq!(map["lock_outputs"], "0");
    assert_eq!(map["lock_outputs_committed"], "0");
    assert_eq!(map["lock_outputs_secure_verified"], "0");
    assert_eq!(map["config_wm"], "1");
    assert_eq!(map["config_snapshot_transport"], "copy");
    assert_eq!(map["config_theme_source"], "default");
    assert_eq!(map["accepted_connections"], "1");
    assert_eq!(map["active_connections"], "1");
    assert!(u64_of(&map, "worker_epoch") >= 1);
    assert!(u64_of(&map, "scene_generation") >= 1);
    assert!(u64_of(&map, "presented_seq") >= 1);
    assert!(u64_of(&map, "journal_total") >= 1);
    assert!(u64_of(&map, "journal_stored") <= u64_of(&map, "journal_capacity"));
    assert_eq!(
        u64_of(&map, "journal_stored") + u64_of(&map, "journal_dropped"),
        u64_of(&map, "journal_total")
    );

    // Session identity and authority state generation agree with `status`.
    let status = sess.status();
    assert_eq!(status["authority_session_id"], map["authority_session_id"]);
    assert_eq!(
        status["authority_state_generation"],
        map["authority_state_generation"]
    );
    assert_eq!(status["lock_outputs_committed"], "0");
    assert_eq!(status["lock_outputs_secure_verified"], "0");
    let generation_before = u64_of(&map, "authority_state_generation");

    // An accepted authoritative change advances authority_state_generation.
    client
        .commit_solid([0x44, 0x55, 0x66, 0xFF], 320, 216, T)
        .expect("second solid commit");
    wait_quiet(&sess, "quiet after second commit");
    let second = sess.ctl("diagnose");
    let second_map = parse_diagnose(&second);
    assert!(
        u64_of(&second_map, "authority_state_generation") > generation_before,
        "authority state generation did not advance: {generation_before} -> {}",
        second_map["authority_state_generation"]
    );
    assert_eq!(
        second_map["authority_session_id"],
        map["authority_session_id"]
    );

    // Deterministic while authoritative state is unchanged.
    let third = sess.ctl("diagnose");
    assert_eq!(second, third, "quiet diagnose record must be deterministic");

    // Strict redaction: no client labels, input commands/keycodes, paths or
    // process ids are present.
    for forbidden in [
        "LEAKTITLE",
        "LEAKAPP",
        "touch",
        "rm -rf",
        "title",
        "app_id",
        "worker_pid",
        "output_path",
        "theme_background",
        "synthetic",
        "keycode",
        "keys_down",
        "pointer_x",
    ] {
        assert!(
            !first.contains(forbidden),
            "diagnose leaked forbidden token {forbidden:?}: {first}"
        );
    }
    let runtime = sess.runtime_dir.to_string_lossy();
    assert!(
        !first.contains(runtime.as_ref()),
        "diagnose must not include runtime paths"
    );
    let raw_pid = status["worker_pid"].clone();
    assert!(
        !first.contains(&format!("worker_pid={raw_pid}")),
        "diagnose must not include raw worker pid fields"
    );

    // Read-only CLI mode returns the same bounded record and rejects unknown
    // arguments explicitly.
    let out = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("diagnose")
        .arg("--runtime-dir")
        .arg(&sess.runtime_dir)
        .output()
        .expect("run pikes diagnose");
    assert!(
        out.status.success(),
        "pikes diagnose failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cli = String::from_utf8_lossy(&out.stdout);
    let cli_map = parse_diagnose(&cli);
    assert_eq!(cli_map["diagnose_version"], "1");
    assert_eq!(cli_map["worker_epoch"], map["worker_epoch"]);
    assert_eq!(cli_map["authority_session_id"], map["authority_session_id"]);
    let bad = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("diagnose")
        .arg("--runtime-dir")
        .arg(&sess.runtime_dir)
        .arg("--bogus")
        .output()
        .expect("run pikes diagnose bad arg");
    assert!(!bad.status.success(), "unknown diagnose arg must fail");
    assert_eq!(
        sess.ctl("diagnose extra").split_whitespace().next(),
        Some("err")
    );
}

#[test]
fn diagnose_works_while_locked_and_reports_lock_truth_without_content() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut ordinary = FixtureClient::connect(&sess.socket_path).expect("connect ordinary");
    ordinary.commit_frame(1, T).expect("ordinary frame");
    sess.wait_output(1, 1, T);
    let generation_before_lock = sess.val_u64("authority_state_generation");

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock");
    lock.request_lock().expect("request lock");
    lock.get_lock_surface().expect("get lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("ack configure");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_committed").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "lock confirmed",
    );

    let response = sess.ctl("diagnose");
    let map = parse_diagnose(&response);
    assert_eq!(map["lock_phase"], "locked");
    assert_eq!(map["locked"], "1");
    assert_eq!(map["lock_owner_present"], "1");
    assert_eq!(map["lock_outputs"], "1");
    assert_eq!(map["lock_outputs_committed"], "1");
    assert_eq!(map["lock_outputs_secure_verified"], "1");
    assert!(
        u64_of(&map, "authority_state_generation") > generation_before_lock,
        "lock transition must advance authority state generation"
    );
    assert!(u64_of(&map, "lock_surfaces") >= 1);
    assert_eq!(map["worker_phase"], "running");
    assert_eq!(map["accepted_connections"], "2");
    assert_eq!(map["active_connections"], "2");
    for forbidden in [
        "title",
        "app_id",
        "theme_background",
        "LOCK",
        "pixel",
        "snapshot_bytes_copied",
    ] {
        assert!(
            !response.contains(forbidden),
            "locked diagnose leaked {forbidden:?}: {response}"
        );
    }
    assert!(response.len() <= MAX_DIAGNOSE_BYTES);

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );
    let unlocked = parse_diagnose(&sess.ctl("diagnose"));
    assert_eq!(unlocked["lock_phase"], "unlocked");
    assert_eq!(unlocked["locked"], "0");
    assert_eq!(unlocked["lock_outputs_committed"], "0");
    assert_eq!(unlocked["lock_outputs_secure_verified"], "0");
    sess.quit();
}

#[test]
fn diagnose_distinguishes_committed_lock_surface_from_verified_secure_presentation() {
    // Worker arms `before_completion_pause`: it composes the lock scene but
    // does not report `Presented`, so the authority has committed lock-surface
    // evidence without verified secure presentation.
    let mut sess = SessionProc::launch(1000, 3000, Some("before_completion_pause"));
    sess.wait_epoch_running(1, T);
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock");
    lock.request_lock().expect("request lock");
    lock.get_lock_surface().expect("get lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("ack configure");
    let (_seq, _released_before) = lock
        .begin_lock_solid(LOCK_COL, 320, 240)
        .expect("begin lock commit");
    let marker = sess.wait_fault_marker(T);
    let engaging = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "engaging")
                && s.get("lock_outputs_committed").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "0")
        },
        T,
        "engaging committed but not verified secure",
    );
    let required: u64 = engaging["lock_required_generation"]
        .parse()
        .expect("required gen");
    let acked: u64 = engaging["scene_acked_generation"]
        .parse()
        .expect("acked gen");
    assert!(
        acked < required,
        "engaging must lack the presentation acknowledgement: acked={acked} required={required}"
    );
    assert_eq!(
        lock.lock_locked_count(),
        0,
        "locked sent before verification"
    );
    let diag = parse_diagnose(&sess.ctl("diagnose"));
    assert_eq!(diag["lock_phase"], "engaging");
    assert_eq!(diag["locked"], "1", "lock is engaged/active while engaging");
    assert_eq!(diag["lock_outputs"], "1");
    assert_eq!(diag["lock_outputs_committed"], "1");
    assert_eq!(diag["lock_outputs_secure_verified"], "0");

    // Releasing the worker completion verifies secure presentation and only
    // then sends `locked`.
    release_from_marker(&marker);
    lock.wait_locked(T)
        .expect("locked after verified presentation");
    let locked = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_committed").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "locked verified secure",
    );
    assert_eq!(locked["lock_outputs"], "1");
    let diag = parse_diagnose(&sess.ctl("diagnose"));
    assert_eq!(diag["lock_phase"], "locked");
    assert_eq!(diag["lock_outputs_committed"], "1");
    assert_eq!(diag["lock_outputs_secure_verified"], "1");

    // Recovery: the replacement worker is paused before restore completion, so
    // the lock phase stays locked and committed stays 1, but verified must be 0
    // until the replacement epoch presents the restored lock scene.
    let epoch = sess.epoch();
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    let recovering = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|p| p != "running")
                && s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("lock_outputs_committed").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "0")
        },
        T,
        "locked recovery not verified secure",
    );
    assert_eq!(recovering["locked"], "1");
    let diag = parse_diagnose(&sess.ctl("diagnose"));
    assert_eq!(diag["lock_phase"], "locked");
    assert_eq!(diag["locked"], "1");
    assert_eq!(diag["lock_outputs_committed"], "1");
    assert_eq!(diag["lock_outputs_secure_verified"], "0");
    release_from_marker(&marker);
    sess.wait_epoch_running(epoch + 1, T);
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("lock_outputs_committed").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "locked verified secure after recovery",
    );
    let diag = parse_diagnose(&sess.ctl("diagnose"));
    assert_eq!(diag["lock_outputs_committed"], "1");
    assert_eq!(diag["lock_outputs_secure_verified"], "1");

    // Lost: lock client loss retains the fail-closed lock but retires the
    // committed lock surface; verified must never be overstated.
    drop(lock);
    let lost = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_surfaces").is_some_and(|v| v == "0")
                && s.get("lock_outputs_committed").is_some_and(|v| v == "0")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "0")
        },
        T,
        "lost lock not verified secure",
    );
    assert_eq!(lost["lock_retain_on_loss"], "1");
    let diag = parse_diagnose(&sess.ctl("diagnose"));
    assert_eq!(diag["lock_phase"], "lost");
    assert_eq!(diag["locked"], "1");
    assert_eq!(diag["lock_outputs_committed"], "0");
    assert_eq!(diag["lock_outputs_secure_verified"], "0");
    sess.quit();
}

#[test]
fn diagnose_matches_authority_epoch_generation_and_recovery_counters() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let generation_before_recovery = sess.val_u64("authority_state_generation");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    wait_quiet(&sess, "recovered quiet");

    let response = sess.ctl("diagnose");
    let map = parse_diagnose(&response);
    let status = sess.status();
    assert_eq!(map["worker_epoch"], status["epoch"]);
    assert_eq!(map["worker_phase"], status["phase"]);
    assert_eq!(map["authority_session_id"], status["authority_session_id"]);
    assert_eq!(
        map["authority_state_generation"],
        status["authority_state_generation"]
    );
    assert!(
        u64_of(&map, "authority_state_generation") > generation_before_recovery,
        "worker failure/replacement must advance authority state generation"
    );
    assert_eq!(map["scene_generation"], status["scene_generation"]);
    assert_eq!(
        map["scene_acked_generation"],
        status["scene_acked_generation"]
    );
    assert_eq!(map["presented_seq"], status["presented_seq"]);
    assert_eq!(map["outstanding_in_flight"], status["in_flight"]);
    assert_eq!(
        map["outstanding_pending_callbacks"],
        status["pending_callbacks"]
    );
    assert_eq!(map["outstanding_snapshots"], status["snapshots"]);
    assert_eq!(map["retiring_arena_slots"], status["arena_retiring_slots"]);
    assert_eq!(map["worker_retired"], status["retired_workers"]);
    assert_eq!(map["lock_phase"], status["lock_phase"]);
    assert_eq!(
        map["lock_outputs_committed"],
        status["lock_outputs_committed"]
    );
    assert_eq!(
        map["lock_outputs_secure_verified"],
        status["lock_outputs_secure_verified"]
    );
    assert_eq!(map["commits"], status["commits"]);
    assert_eq!(map["rejected_commits"], status["rejected_commits"]);
    assert_eq!(map["stale_rejected"], status["stale_rejected"]);
    assert_eq!(map["duplicates_ignored"], status["duplicates_ignored"]);
    assert_eq!(map["journal_total"], status["journal_total"]);
    assert_eq!(map["journal_stored"], status["journal_stored"]);
    assert_eq!(map["journal_dropped"], status["journal_dropped"]);
    assert_eq!(map["recovery_last_detect_us"], status["last_detect_us"]);
    assert_eq!(map["recovery_last_recover_us"], status["last_recover_us"]);
    assert!(u64_of(&map, "worker_epoch") >= 2);
    assert!(u64_of(&map, "recovery_last_event_seq") >= 1);
    assert!(
        u64_of(&map, "recovery_last_event_epoch") >= 2,
        "latest recovery event should belong to the replacement epoch"
    );
    assert!(
        [
            "worker_spawn_scheduled",
            "worker_spawned",
            "worker_ready",
            "worker_failed",
            "worker_retired",
            "epoch_advanced",
            "restoration_started",
            "restoration_completed",
            "presenter_fallback",
        ]
        .contains(&map["recovery_last_event"].as_str()),
        "unexpected recovery event {}",
        map["recovery_last_event"]
    );
    sess.quit();
}

#[test]
fn diagnose_serves_and_presentation_progresses_under_stalled_ctl_readers() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);

    let mut stalled = Vec::new();
    for _ in 0..6 {
        let mut stream =
            UnixStream::connect(sess.runtime_dir.join("ctl.sock")).expect("connect stalled ctl");
        stream.write_all(b"sta").expect("partial command");
        stream.flush().ok();
        stalled.push(stream);
    }
    std::thread::sleep(Duration::from_millis(50));

    let started = Instant::now();
    let response = sess.ctl("diagnose");
    let elapsed = started.elapsed();
    assert!(
        response.starts_with("ok") && response.ends_with("end\n"),
        "diagnose under stalled readers failed: {response}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "diagnose took {elapsed:?} under stalled control readers"
    );
    let map = parse_diagnose(&response);
    assert_eq!(map["worker_phase"], "running");

    // Presentation and input remain responsive while stalled control readers
    // occupy most of the bounded pending slots.
    client
        .commit_frame(2, T)
        .expect("frame 2 while ctl stalled");
    sess.wait_output(1, 2, T);
    let press = sess.ctl("synthetic-key 30 pressed");
    assert!(press.starts_with("ok"), "synthetic key failed: {press}");
    let release = sess.ctl("synthetic-key 30 released");
    assert!(
        release.starts_with("ok"),
        "synthetic release failed: {release}"
    );
    drop(stalled);
    sess.quit();
}

#[test]
fn journal_export_adapter_is_bounded_redacted_and_injection_safe() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "quiet for export");
    let diagnose = sess.ctl("diagnose");
    let map = parse_diagnose(&diagnose);
    let schema_path = write_schema_file(&sess.runtime_dir);

    // Stdin mode emits one bounded compact JSON record with allowlisted fields
    // derived from the canonical schema.
    let (ok, stdout, stderr) = run_export(&schema_path, &[], Some(&diagnose));
    assert!(ok, "export adapter failed: {stderr}");
    assert!(stdout.is_ascii());
    assert!(
        stdout.starts_with("{\"type\":\"pikes.diagnose\""),
        "{stdout}"
    );
    assert!(stdout.ends_with("\n"), "{stdout}");
    assert!(
        stdout.len() <= 4096,
        "export output too large: {}",
        stdout.len()
    );
    assert!(stdout.contains("\"diagnose_version\":1"));
    assert!(stdout.contains("\"worker_epoch\":"));
    assert!(stdout.contains("\"lock_phase\":\"unlocked\""));
    assert!(stdout.contains("\"config_theme_source\":\"default\""));
    assert!(stdout.contains(&format!(
        "\"authority_session_id\":\"{}\"",
        map["authority_session_id"]
    )));
    assert!(stdout.contains(&format!(
        "\"authority_state_generation\":{}",
        map["authority_state_generation"]
    )));
    // Every schema-required field (which the canonical schema marks exported)
    // is present in the exported projection.
    for field in schema().fields.iter().filter(|field| field.required) {
        assert!(
            stdout.contains(&format!("\"{}\":", field.name)),
            "required field {} missing from export: {stdout}",
            field.name
        );
    }
    for forbidden in [
        "title",
        "app_id",
        "worker_pid",
        "output_path",
        "theme_background",
    ] {
        assert!(
            !stdout.contains(forbidden),
            "export leaked {forbidden}: {stdout}"
        );
    }

    // File mode with configured input/output paths writes the same bounded
    // record.
    let diag_path = sess.runtime_dir.join("diagnose.txt");
    let out_path = sess.runtime_dir.join("export.json");
    fs::write(&diag_path, &diagnose).expect("write diagnose fixture");
    let out = Command::new("sh")
        .arg(export_script())
        .arg("--schema")
        .arg(&schema_path)
        .arg("--input")
        .arg(&diag_path)
        .arg("--output")
        .arg(&out_path)
        .output()
        .expect("run export adapter file mode");
    assert!(
        out.status.success(),
        "file mode failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        fs::read_to_string(&out_path).expect("read exported file"),
        stdout
    );

    // The exporter has no hardcoded fallback field list: schema is required.
    let (ok, stdout, _) = run_export_args(&[], Some(&diagnose));
    assert!(!ok, "export without canonical schema must fail");
    assert!(stdout.is_empty());
    let (ok, stdout, _) = run_export(&schema_path, &["--max-input-bytes", "64"], Some(&diagnose));
    assert!(!ok, "oversized input must be rejected");
    assert!(stdout.is_empty());
    let (ok, stdout, _) = run_export(&schema_path, &["--max-output-bytes", "64"], Some(&diagnose));
    assert!(!ok, "oversized output must be rejected");
    assert!(stdout.is_empty());

    // Schema-derived validation: missing required field, non-numeric numeric
    // field and malformed schema are all rejected without a record.
    let required_diag = schema()
        .fields
        .iter()
        .find(|field| field.required && field.name != schema().version_field)
        .expect("required field");
    let missing = diagnose
        .lines()
        .filter(|line| !line.starts_with(&format!("{}=", required_diag.name)))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let (ok, stdout, _) = run_export(&schema_path, &[], Some(&missing));
    assert!(!ok, "missing required field must be rejected");
    assert!(stdout.is_empty());
    let numeric_diag = schema()
        .fields
        .iter()
        .find(|field| field.numeric && field.name != schema().version_field)
        .expect("numeric field");
    let non_numeric = replace_field_line(
        &diagnose,
        &numeric_diag.name,
        &format!("{}=not-a-number", numeric_diag.name),
    );
    let (ok, stdout, _) = run_export(&schema_path, &[], Some(&non_numeric));
    assert!(!ok, "non-numeric numeric field must be rejected");
    assert!(stdout.is_empty());
    let broken_schema = sess.runtime_dir.join("broken.schema");
    let broken = schema().raw.replace("field_count=76", "field_count=1");
    assert_ne!(broken, schema().raw);
    fs::write(&broken_schema, broken).expect("write broken schema");
    let (ok, stdout, _) = run_export(&broken_schema, &[], Some(&diagnose));
    assert!(!ok, "schema field-count mismatch must be rejected");
    assert!(stdout.is_empty());

    // Hostile values are treated as data and rejected: no shell evaluation,
    // no marker file and no emitted record.
    let marker = sess.runtime_dir.join("pikes-export-pwned");
    let hostile = replace_field_line(
        &diagnose,
        "worker_presenter",
        &format!("worker_presenter=$(touch {})", marker.display()),
    );
    let (ok, stdout, stderr) = run_export(&schema_path, &[], Some(&hostile));
    assert!(!ok, "hostile value must be rejected");
    assert!(stdout.is_empty(), "hostile value produced output: {stdout}");
    assert!(
        stderr.len() < 256,
        "adapter error must be bounded: {stderr}"
    );
    assert!(!marker.exists(), "adapter evaluated untrusted input");
    let unknown = format!("{}\ntitle=LEAK$(touch {})\n", diagnose, marker.display());
    let (ok, stdout, _) = run_export(&schema_path, &[], Some(&unknown));
    assert!(!ok, "unknown hostile field must be rejected");
    assert!(stdout.is_empty());
    assert!(!marker.exists());
    sess.quit();
}
