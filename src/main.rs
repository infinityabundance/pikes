use std::path::PathBuf;
use std::process::ExitCode;

use pikes::backend::software::BACKGROUND;
use pikes::backend::worker::{run_worker, WorkerOptions};
use pikes::core::theme::{parse_hex_rgb, rgb_to_xrgb_bytes};
use pikes::core::{OutputGeometry, OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::ctl;
use pikes::session::{run_session, PresenterMode, SessionConfig, SnapshotTransport};
#[cfg(feature = "lab-hooks")]
use pikes::session::{OutputFault, OutputFaultStage, TestPresenterFail};

mod cli;
mod control_cli;
#[cfg(feature = "lock-fixture")]
mod lock_fixture;

fn usage() -> ! {
    eprintln!(
        "usage:\n  pikes session [--runtime-dir DIR] [--output-size WxH] [--socket NAME] [--session-bus-address ADDRESS] [--worker-stall-ms N] [--worker-retire-grace-ms N] [--snapshot-budget-bytes N] [--snapshot-transport copy|mapped|arena] [--presenter software|accelerated|auto|guest|nested] [--trusted-locker PATH]... [--trusted-input-source PATH]... [--trusted-data-control PATH]... [--trusted-agent-capture PATH]... [--trusted-controller PATH,caps]... [--input-source] [--bench-in-process-presenter] [--wm]\n  pikes session-supervisor --runtime-root DIR [--freshly-authenticated-startup] [--authority PATH] [--authority-arg ARG]... [--fallback PATH] [--fallback-arg ARG]... [--fallback-ready-file NAME] [--authorized-terminate-unresponsive-ms N] [--isolated-test-env]\n  pikes worker --ipc-fd FD --epoch N --output-fd FD [--output-size WxH] [--import-transport copy|mapped|arena] [--arena-fd FD] [--presenter software|accelerated|guest|nested] [--input-socket PATH]\n  pikes omarchy-adapter --runtime-dir DIR (--once | --watch [--interval-ms N] [--log PATH] | --workspace N | --focus next|prev)\n  pikes ctl [--runtime-dir DIR] <status|diagnose|journal|omarchy-state|omarchy-workspace N|omarchy-focus next|prev|omarchy-move-window ID N|special:NAME [follow|nofollow]|omarchy-toggle-special NAME|lock-takeover-challenge|lock-takeover-authorize NONCE|quit>\n  pikes status [--runtime-dir DIR] [--json] [--color auto|always|never] [--no-animation]\n  pikes diagnose [--runtime-dir DIR] | pikes diagnose --schema\n  pikes capabilities [--runtime-dir DIR] [--json]\n  pikes inspect <workspace|scene|renderer|resources|policies|recovery|metrics|surface KEY> [--runtime-dir DIR] [--explain] [--json]\n  pikes events [--runtime-dir DIR] [--since N] [--json] [--follow] [--jsonl] [--interval-ms N]\n  pikes wait [--runtime-dir DIR] --for CONDITION [CONDITION FLAGS] [--timeout DURATION] [--json] [--color auto|always|never] [--no-animation]\n  pikes watch [--runtime-dir DIR] [--interval-ms N] [--once] [--json] [--color auto|always|never] [--no-animation]\n  pikes validate (move WINDOW_ID --workspace N | ACTION_JSON | --action-json JSON) [--session ID] [--if-layout-gen G] [--runtime-dir DIR] [--json]\n  pikes apply (move WINDOW_ID --workspace N | ACTION_JSON | --action-json JSON) --session ID --if-layout-gen G [--runtime-dir DIR] [--json]\n  pikes rollback TXN --session ID --if-layout-gen G [--runtime-dir DIR] [--json]\n  pikes capture --window WINDOW_ID [--output PATH] [--session ID] [--if-layout-gen G] [--if-hierarchy-gen G] [--runtime-dir DIR] [--json]\n  pikes input --window WINDOW_ID --session ID [--if-geometry-gen G|--if-layout-gen G] [--if-hierarchy-gen G] [--runtime-dir DIR] [--json] (move X Y | click X Y [--button left|right|middle|side|extra|forward|back|task|CODE] | axis X Y vertical|horizontal VALUE | key KEYCODE [tap] [--modifiers MASK] | text STRING)\nRuntime directory selection: explicit --runtime-dir DIR, else PIKES_RUNTIME_DIR, else exactly one unambiguous live private session under $XDG_RUNTIME_DIR/pikes (never guessed). For pikes session, omitting both explicit and PIKES_RUNTIME_DIR creates a new unique private namespace under $XDG_RUNTIME_DIR/pikes (never guessed)."
    );
    #[cfg(feature = "lab-hooks")]
    eprintln!(
        "lab-hooks: pikes session [--worker-fault NAME] [--fault-output-rotate STAGE[:COUNT|always]] [--test-quarantine-hold PATH] [--test-presenter-fail MODE[:KIND][:COUNT]] [--test-presenter-failure-budget MAX[:WINDOW_MS]] [--test-session-exit-after-status N] [--test-session-stall-status-after N]; pikes worker [--fault NAME --fault-marker PATH]; pikes ctl <arm-fault NAME|arm-output-fault STAGE[:COUNT|always]|release-fault>; pikes input-source-probe --socket PATH [--send LINE] [--hold-ms N]"
    );
    std::process::exit(2);
}

fn main() -> ExitCode {
    let mut args = std::env::args();
    let argv0 = args.next().unwrap_or_default();
    let argv0_alias = std::path::Path::new(&argv0)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "pikes-session");
    let command = if argv0_alias {
        "session-supervisor".to_string()
    } else {
        match args.next() {
            Some(command) => command,
            None => usage(),
        }
    };
    let rest: Vec<String> = args.collect();
    if let Some(code) = cli::run_early(&command, &rest) {
        return code;
    }
    match command.as_str() {
        "session-supervisor" => match pikes::supervisor::run_cli(&rest) {
            Ok(code) => ExitCode::from(code),
            Err(e) => {
                eprintln!("session-supervisor failed: {e}");
                ExitCode::from(1)
            }
        },
        "session" => match run_session_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("session failed: {e}");
                ExitCode::from(1)
            }
        },
        "worker" => match run_worker_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("worker failed: {e}");
                ExitCode::from(1)
            }
        },
        "egl-caps" => match run_egl_caps_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("egl-caps failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-probe" => match run_drm_probe_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-probe failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-court-run" => match run_drm_court_run_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-court-run failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-court-worker" => match run_drm_court_worker_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-court-worker failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-smithay-seam" => match run_drm_smithay_seam_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-smithay-seam failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-smithay-seam-worker" => match run_drm_smithay_seam_worker_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-smithay-seam-worker failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-session-court" => match run_drm_session_court_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-session-court failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-session-client" => match run_drm_session_client_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-session-client failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-session-oracle" => match run_drm_session_oracle_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-session-oracle failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-session-keeper" => match run_drm_session_keeper_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-session-keeper failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-wb-crash" => match run_drm_wb_crash_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-wb-crash failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-wb-actor" => match run_drm_wb_actor_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-wb-actor failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-wb-keeper" => match run_drm_wb_keeper_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-wb-keeper failed: {e}");
                ExitCode::from(1)
            }
        },
        "drm-wb-probe" => match run_drm_wb_probe_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("drm-wb-probe failed: {e}");
                ExitCode::from(1)
            }
        },
        "lock-client" => match run_lock_client_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("lock-client failed: {e}");
                ExitCode::from(1)
            }
        },
        "seat-court" => match run_seat_court_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("seat-court failed: {e}");
                ExitCode::from(1)
            }
        },
        "seat-broker" => match run_seat_broker_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("seat-broker failed: {e}");
                ExitCode::from(1)
            }
        },
        "nested-court" => match run_nested_court_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("nested-court failed: {e}");
                ExitCode::from(1)
            }
        },
        "nested-bench" => match run_nested_bench_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("nested-bench failed: {e}");
                ExitCode::from(1)
            }
        },
        "nested-input" => match run_nested_input_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("nested-input failed: {e}");
                ExitCode::from(1)
            }
        },
        "seat-client" => match run_seat_client_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("seat-client failed: {e}");
                ExitCode::from(1)
            }
        },
        "omarchy-adapter" => match pikes::omarchy::run_adapter(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("omarchy-adapter failed: {e}");
                ExitCode::from(1)
            }
        },
        #[cfg(feature = "lab-hooks")]
        "input-source-probe" => match run_input_source_probe_command(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("input-source-probe failed: {e}");
                ExitCode::from(1)
            }
        },
        "diagnose" => match run_diagnose_command(&rest) {
            Ok(response) => {
                print!("{response}");
                if response.starts_with("ok") {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                }
            }
            Err(e) => {
                eprintln!("diagnose failed: {e}");
                ExitCode::from(1)
            }
        },
        "ctl" => match run_ctl_command(&rest) {
            Ok(response) => {
                print!("{response}");
                if response.starts_with("ok") {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                }
            }
            Err(e) => {
                eprintln!("ctl failed: {e}");
                ExitCode::from(1)
            }
        },
        "status" => match cli::run_command(&command, &rest) {
            Ok(output) => {
                print!("{}", output.text);
                ExitCode::from(output.exit_code)
            }
            Err(e) => {
                eprintln!("{command} failed: {e}");
                ExitCode::from(1)
            }
        },
        "wait" | "watch" => match cli::run_command(&command, &rest) {
            Ok(output) => {
                print!("{}", output.text);
                ExitCode::from(output.exit_code)
            }
            Err(e) => {
                eprintln!("{command} failed: {e}");
                ExitCode::from(1)
            }
        },
        "capabilities" | "inspect" | "events" | "validate" | "apply" | "rollback" | "capture"
        | "input" => match control_cli::run_command(&command, &rest) {
            Ok(output) => {
                print!("{}", output.text);
                ExitCode::from(output.exit_code)
            }
            Err(e) => {
                eprintln!("{command} failed: {e}");
                ExitCode::from(1)
            }
        },
        _ => usage(),
    }
}

#[cfg(feature = "lock-fixture")]
fn run_lock_client_command(args: &[String]) -> Result<(), String> {
    lock_fixture::run_lock_client(args)
}

#[cfg(not(feature = "lock-fixture"))]
fn run_lock_client_command(_args: &[String]) -> Result<(), String> {
    Err("this binary was built without the lock-fixture feature".to_string())
}

fn take_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn resolve_session_runtime_dir(
    explicit: Option<PathBuf>,
) -> Result<(PathBuf, Option<PathBuf>), String> {
    if let Some(path) = explicit {
        return Ok((path, None));
    }
    if let Some(value) = std::env::var_os("PIKES_RUNTIME_DIR") {
        let path = PathBuf::from(value);
        if path.as_os_str().is_empty() || !path.is_absolute() {
            return Err("invalid PIKES_RUNTIME_DIR: must be a non-empty absolute path".to_string());
        }
        return Ok((path, None));
    }
    let xdg = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_default();
    if xdg.as_os_str().is_empty() || !xdg.is_absolute() {
        return Err(
            "cannot create a session runtime directory: XDG_RUNTIME_DIR must be a non-empty absolute path; pass --runtime-dir DIR or set PIKES_RUNTIME_DIR"
                .to_string(),
        );
    }
    let dir = pikes::supervisor::create_auto_session_runtime_dir(&xdg)?;
    Ok((dir.clone(), Some(dir)))
}

fn cleanup_auto_session_runtime_dir(path: &std::path::Path) {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.is_dir() && !meta.file_type().is_symlink() {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

fn run_session_command(args: &[String]) -> Result<(), String> {
    let mut runtime_dir: Option<PathBuf> = None;
    let mut socket_name = "wayland-0".to_string();
    let mut session_bus_address: Option<String> = None;
    let mut stall_ms = 500u64;
    let mut retire_ms = 3000u64;
    #[cfg(feature = "lab-hooks")]
    let mut worker_fault: Option<String> = None;
    let mut snapshot_budget_bytes: Option<u64> = None;
    let mut snapshot_transport = SnapshotTransport::Copy;
    let mut presenter_mode = PresenterMode::Software;
    let mut in_process_presenter = false;
    #[cfg(feature = "lab-hooks")]
    let mut output_fault: Option<OutputFault> = None;
    let mut wm_enabled = false;
    let mut output_size = OutputGeometry::new(OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("default output");
    let mut theme_path: Option<PathBuf> = None;
    let mut trusted_lockers: Vec<PathBuf> = Vec::new();
    let mut trusted_input_sources: Vec<PathBuf> = Vec::new();
    let mut trusted_data_control: Vec<PathBuf> = Vec::new();
    let mut trusted_controllers: Vec<(PathBuf, u8)> = Vec::new();
    #[cfg(feature = "lab-hooks")]
    let mut test_quarantine_hold: Option<PathBuf> = None;
    #[cfg(feature = "lab-hooks")]
    let mut test_presenter_fail: Option<TestPresenterFail> = None;
    #[cfg(feature = "lab-hooks")]
    let mut test_presenter_failure_budget: Option<(u32, u64)> = None;
    let mut input_source_enabled = false;
    #[cfg(feature = "lab-hooks")]
    let mut test_input_epoch_fence = false;
    #[cfg(feature = "lab-hooks")]
    let mut test_session_exit_after_status: Option<u32> = None;
    #[cfg(feature = "lab-hooks")]
    let mut test_session_stall_status_after: Option<u32> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--runtime-dir" => {
                runtime_dir = Some(PathBuf::from(take_value(args, &mut i, "--runtime-dir")?))
            }
            "--socket" => socket_name = take_value(args, &mut i, "--socket")?,
            "--session-bus-address" => {
                session_bus_address = Some(take_value(args, &mut i, "--session-bus-address")?)
            }
            "--worker-stall-ms" => {
                stall_ms = take_value(args, &mut i, "--worker-stall-ms")?
                    .parse()
                    .map_err(|_| "invalid --worker-stall-ms".to_string())?
            }
            "--worker-retire-grace-ms" => {
                retire_ms = take_value(args, &mut i, "--worker-retire-grace-ms")?
                    .parse()
                    .map_err(|_| "invalid --worker-retire-grace-ms".to_string())?
            }
            "--snapshot-budget-bytes" => {
                snapshot_budget_bytes = Some(
                    take_value(args, &mut i, "--snapshot-budget-bytes")?
                        .parse()
                        .map_err(|_| "invalid --snapshot-budget-bytes".to_string())?,
                )
            }
            "--snapshot-transport" => {
                snapshot_transport =
                    match take_value(args, &mut i, "--snapshot-transport")?.as_str() {
                        "copy" => SnapshotTransport::Copy,
                        "mapped" => SnapshotTransport::Mapped,
                        "arena" => SnapshotTransport::Arena,
                        other => return Err(format!("unknown --snapshot-transport: {other}")),
                    }
            }
            "--presenter" => {
                presenter_mode = match take_value(args, &mut i, "--presenter")?.as_str() {
                    "software" => PresenterMode::Software,
                    "accelerated" => PresenterMode::Accelerated,
                    "auto" => {
                        if cfg!(feature = "accelerated-gl") {
                            PresenterMode::Accelerated
                        } else {
                            PresenterMode::Software
                        }
                    }
                    "guest" => PresenterMode::Guest,
                    "nested" => PresenterMode::Nested,
                    other => return Err(format!("unknown --presenter: {other}")),
                }
            }
            #[cfg(feature = "lab-hooks")]
            "--worker-fault" => worker_fault = Some(take_value(args, &mut i, "--worker-fault")?),
            #[cfg(feature = "lab-hooks")]
            "--fault-output-rotate" => {
                output_fault = Some(parse_output_fault(&take_value(
                    args,
                    &mut i,
                    "--fault-output-rotate",
                )?)?)
            }
            "--bench-in-process-presenter" => in_process_presenter = true,
            "--output-size" => {
                output_size = OutputGeometry::parse(&take_value(args, &mut i, "--output-size")?)?
            }
            "--wm" => wm_enabled = true,
            "--theme" => theme_path = Some(PathBuf::from(take_value(args, &mut i, "--theme")?)),
            "--trusted-locker" => {
                trusted_lockers.push(PathBuf::from(take_value(args, &mut i, "--trusted-locker")?))
            }
            "--trusted-input-source" => trusted_input_sources.push(PathBuf::from(take_value(
                args,
                &mut i,
                "--trusted-input-source",
            )?)),
            "--trusted-data-control" => trusted_data_control.push(PathBuf::from(take_value(
                args,
                &mut i,
                "--trusted-data-control",
            )?)),
            "--trusted-agent-capture" => {
                let path = take_value(args, &mut i, "--trusted-agent-capture")?;
                if path.is_empty() {
                    return Err("--trusted-agent-capture requires a path".to_string());
                }
                trusted_controllers.push((PathBuf::from(path), 1));
            }
            "--trusted-controller" => {
                let spec = take_value(args, &mut i, "--trusted-controller")?;
                let Some((path, caps)) = spec.split_once(',') else {
                    return Err(
                        "--trusted-controller requires PATH,caps (capture[,input])".to_string()
                    );
                };
                if path.is_empty() || caps.is_empty() {
                    return Err("--trusted-controller path and capabilities required".to_string());
                }
                let mut mask = 0u8;
                for cap in caps.split(',') {
                    match cap {
                        "capture" => mask |= 1,
                        "input" => mask |= 2,
                        other => {
                            return Err(format!("unknown trusted-controller capability: {other}"))
                        }
                    }
                }
                trusted_controllers.push((PathBuf::from(path), mask));
            }
            #[cfg(feature = "lab-hooks")]
            "--test-quarantine-hold" => {
                test_quarantine_hold = Some(PathBuf::from(take_value(
                    args,
                    &mut i,
                    "--test-quarantine-hold",
                )?))
            }
            #[cfg(feature = "lab-hooks")]
            "--test-presenter-fail" => {
                test_presenter_fail = Some(TestPresenterFail::parse(&take_value(
                    args,
                    &mut i,
                    "--test-presenter-fail",
                )?)?)
            }
            #[cfg(feature = "lab-hooks")]
            "--test-presenter-failure-budget" => {
                let raw = take_value(args, &mut i, "--test-presenter-failure-budget")?;
                let mut parts = raw.split(':');
                let max = parts
                    .next()
                    .and_then(|v| v.parse::<u32>().ok())
                    .filter(|v| *v > 0)
                    .ok_or_else(|| "invalid --test-presenter-failure-budget".to_string())?;
                let window = match parts.next() {
                    None => 60_000u64,
                    Some(v) => v
                        .parse::<u64>()
                        .ok()
                        .filter(|v| *v > 0)
                        .ok_or_else(|| "invalid --test-presenter-failure-budget".to_string())?,
                };
                if parts.next().is_some() {
                    return Err("invalid --test-presenter-failure-budget".to_string());
                }
                test_presenter_failure_budget = Some((max, window));
            }
            "--input-source" => input_source_enabled = true,
            #[cfg(feature = "lab-hooks")]
            "--test-input-epoch-fence" => test_input_epoch_fence = true,
            #[cfg(feature = "lab-hooks")]
            "--test-session-exit-after-status" => {
                let raw = take_value(args, &mut i, "--test-session-exit-after-status")?;
                let count = raw
                    .parse::<u32>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or_else(|| "invalid --test-session-exit-after-status".to_string())?;
                test_session_exit_after_status = Some(count);
            }
            #[cfg(feature = "lab-hooks")]
            "--test-session-stall-status-after" => {
                let raw = take_value(args, &mut i, "--test-session-stall-status-after")?;
                let count = raw
                    .parse::<u32>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or_else(|| "invalid --test-session-stall-status-after".to_string())?;
                test_session_stall_status_after = Some(count);
            }
            other => return Err(format!("unknown session argument: {other}")),
        }
        i += 1;
    }
    let mut config = SessionConfig::new(runtime_dir.clone().unwrap_or_default());
    config.socket_name = socket_name;
    config.session_bus_address = session_bus_address;
    config.worker_stall_ms = stall_ms;
    config.worker_retire_grace_ms = retire_ms;
    config.output_width = output_size.width;
    config.output_height = output_size.height;
    config.snapshot_budget_bytes = snapshot_budget_bytes.unwrap_or_else(|| {
        pikes::core::default_snapshot_budget_for_output(output_size.width, output_size.height)
    });
    config.snapshot_transport = snapshot_transport;
    config.presenter_mode = presenter_mode;
    if presenter_mode == PresenterMode::Accelerated && !cfg!(feature = "accelerated-gl") {
        return Err(
            "accelerated presenter requested but this binary was built without the accelerated-gl feature"
                .to_string(),
        );
    }
    if presenter_mode == PresenterMode::Guest && !cfg!(feature = "drm-session-court") {
        return Err(
            "guest presenter requested but this binary was built without the drm-session-court feature"
                .to_string(),
        );
    }
    if presenter_mode == PresenterMode::Guest && snapshot_transport != SnapshotTransport::Copy {
        return Err("guest presenter supports --snapshot-transport copy only".to_string());
    }
    if presenter_mode == PresenterMode::Nested && !cfg!(feature = "nested-presenter") {
        return Err(
            "nested presenter requested but this binary was built without the nested-presenter feature"
                .to_string(),
        );
    }
    if presenter_mode == PresenterMode::Nested
        && (output_size.width, output_size.height) != (1280, 720)
    {
        return Err(
            "nested presenter requires a fixed --output-size 1280x720 (no runtime resize)"
                .to_string(),
        );
    }
    config.in_process_presenter = in_process_presenter;
    #[cfg(feature = "lab-hooks")]
    {
        config.worker_fault = worker_fault;
        config.output_fault = output_fault;
        config.test_quarantine_hold = test_quarantine_hold;
        config.test_input_epoch_fence = test_input_epoch_fence;
        config.test_presenter_fail = test_presenter_fail;
        config.test_presenter_failure_budget = test_presenter_failure_budget;
        config.test_session_exit_after_status = test_session_exit_after_status;
        config.test_session_stall_status_after = test_session_stall_status_after;
    }
    config.wm_enabled = wm_enabled;
    config.theme_path = theme_path;
    config.trusted_lockers = trusted_lockers;
    config.trusted_input_sources = trusted_input_sources;
    config.trusted_data_control = trusted_data_control;
    config.trusted_controllers = trusted_controllers;
    config.input_source_enabled = input_source_enabled;
    if let Some(dir) = std::env::var_os("PIKES_ADMISSION_GATE_DIR") {
        if !dir.is_empty() {
            config.admission_gate_dir = Some(PathBuf::from(dir));
        }
    }
    let (resolved_runtime_dir, auto_runtime_dir) = resolve_session_runtime_dir(runtime_dir)?;
    config.runtime_dir = resolved_runtime_dir;
    if let Some(dir) = auto_runtime_dir.as_deref() {
        eprintln!("pikes session: runtime_dir={}", dir.display());
    }
    let result = run_session(config);
    if let Some(dir) = auto_runtime_dir {
        cleanup_auto_session_runtime_dir(&dir);
    }
    result
}

#[cfg(feature = "lab-hooks")]
fn run_input_source_probe_command(args: &[String]) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;
    let mut socket: Option<PathBuf> = None;
    let mut send: Option<String> = None;
    let mut hold_ms = 0u64;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => socket = Some(PathBuf::from(take_value(args, &mut i, "--socket")?)),
            "--send" => send = Some(take_value(args, &mut i, "--send")?),
            "--hold-ms" => {
                hold_ms = take_value(args, &mut i, "--hold-ms")?
                    .parse()
                    .map_err(|_| "invalid --hold-ms".to_string())?;
            }
            other => return Err(format!("unknown input-source-probe argument: {other}")),
        }
        i += 1;
    }
    let socket = socket.ok_or_else(|| "--socket required".to_string())?;
    let mut stream =
        UnixStream::connect(&socket).map_err(|e| format!("connect input.sock: {e}"))?;
    if let Some(line) = send {
        stream
            .write_all(line.as_bytes())
            .and_then(|_| stream.write_all(b"\n"))
            .and_then(|_| stream.flush())
            .map_err(|e| format!("write input line: {e}"))?;
    }
    if hold_ms > 0 {
        std::thread::sleep(Duration::from_millis(hold_ms.min(10_000)));
    }
    Ok(())
}

#[cfg(feature = "lab-hooks")]
fn parse_output_fault(spec: &str) -> Result<OutputFault, String> {
    let mut parts = spec.splitn(2, ':');
    let stage = match parts.next() {
        Some("create") => OutputFaultStage::Create,
        Some("invalidate") => OutputFaultStage::Invalidate,
        Some("publish") => OutputFaultStage::Publish,
        _ => return Err(format!("unknown output fault stage: {spec}")),
    };
    let remaining = match parts.next() {
        None => 1,
        Some("always") => 0,
        Some(raw) => {
            let count: u32 = raw
                .parse()
                .map_err(|_| format!("invalid output fault count: {raw}"))?;
            if count == 0 {
                return Err("output fault count must be positive (use 'always')".to_string());
            }
            count
        }
    };
    Ok(OutputFault { stage, remaining })
}

fn run_worker_command(args: &[String]) -> Result<(), String> {
    let mut ipc_fd: Option<i32> = None;
    let mut epoch: Option<u64> = None;
    let mut output_fd: Option<i32> = None;
    let mut import_mapped = false;
    let mut arena_fd: Option<i32> = None;
    let mut presenter = "software".to_string();
    let mut input_socket: Option<PathBuf> = None;
    let mut input_token: Option<String> = None;
    let mut output_size = OutputGeometry::new(OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("default output");
    #[allow(unused_mut)]
    let mut fault: Option<String> = None;
    #[allow(unused_mut)]
    let mut fault_marker: Option<PathBuf> = None;
    let mut background = BACKGROUND;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--ipc-fd" => {
                ipc_fd = Some(
                    take_value(args, &mut i, "--ipc-fd")?
                        .parse()
                        .map_err(|_| "invalid --ipc-fd".to_string())?,
                )
            }
            "--epoch" => {
                epoch = Some(
                    take_value(args, &mut i, "--epoch")?
                        .parse()
                        .map_err(|_| "invalid --epoch".to_string())?,
                )
            }
            "--output-fd" => {
                output_fd = Some(
                    take_value(args, &mut i, "--output-fd")?
                        .parse()
                        .map_err(|_| "invalid --output-fd".to_string())?,
                )
            }
            "--import-transport" => {
                import_mapped = match take_value(args, &mut i, "--import-transport")?.as_str() {
                    "copy" | "arena" => false,
                    "mapped" => true,
                    other => return Err(format!("unknown --import-transport: {other}")),
                }
            }
            "--arena-fd" => {
                arena_fd = Some(
                    take_value(args, &mut i, "--arena-fd")?
                        .parse()
                        .map_err(|_| "invalid --arena-fd".to_string())?,
                )
            }
            "--presenter" => presenter = take_value(args, &mut i, "--presenter")?,
            "--input-socket" => {
                input_socket = Some(PathBuf::from(take_value(args, &mut i, "--input-socket")?))
            }
            "--input-token" => input_token = Some(take_value(args, &mut i, "--input-token")?),
            "--output-size" => {
                output_size = OutputGeometry::parse(&take_value(args, &mut i, "--output-size")?)?
            }
            #[cfg(feature = "lab-hooks")]
            "--fault" => fault = Some(take_value(args, &mut i, "--fault")?),
            #[cfg(feature = "lab-hooks")]
            "--fault-marker" => {
                fault_marker = Some(PathBuf::from(take_value(args, &mut i, "--fault-marker")?))
            }
            "--background" => {
                let raw = take_value(args, &mut i, "--background")?;
                let normalized = if raw.starts_with('#') {
                    raw.clone()
                } else {
                    format!("#{raw}")
                };
                let rgb = parse_hex_rgb(&normalized)
                    .ok_or_else(|| format!("invalid --background (expected RRGGBB): {raw}"))?;
                background = rgb_to_xrgb_bytes(rgb);
            }
            other => return Err(format!("unknown worker argument: {other}")),
        }
        i += 1;
    }
    let options = WorkerOptions {
        ipc_fd: ipc_fd.ok_or_else(|| "--ipc-fd required".to_string())?,
        epoch: epoch.ok_or_else(|| "--epoch required".to_string())?,
        output_fd: output_fd.ok_or_else(|| "--output-fd required".to_string())?,
        import_mapped,
        arena_fd,
        fault,
        fault_marker,
        background,
        width: output_size.width,
        height: output_size.height,
    };
    match presenter.as_str() {
        "software" => run_worker(options),
        "accelerated" => run_accelerated_worker(options),
        "guest" => run_guest_worker(options),
        "nested" => run_nested_worker(options, input_socket, input_token),
        other => Err(format!("unknown --presenter: {other}")),
    }
}

#[cfg(feature = "accelerated-gl")]
fn run_accelerated_worker(options: WorkerOptions) -> Result<(), String> {
    pikes::backend::gles_worker::run_gles_worker(options)
}

#[cfg(not(feature = "accelerated-gl"))]
fn run_accelerated_worker(_options: WorkerOptions) -> Result<(), String> {
    Err("accelerated presenter requested but this binary was built without the accelerated-gl feature"
        .to_string())
}

#[cfg(feature = "drm-session-court")]
fn run_guest_worker(options: WorkerOptions) -> Result<(), String> {
    pikes::backend::drm_session_worker::run_guest_worker(options)
}

#[cfg(not(feature = "drm-session-court"))]
fn run_guest_worker(_options: WorkerOptions) -> Result<(), String> {
    Err(
        "guest presenter requested but this binary was built without the drm-session-court feature"
            .to_string(),
    )
}

#[cfg(feature = "nested-presenter")]
fn run_nested_worker(
    options: WorkerOptions,
    input_socket: Option<PathBuf>,
    input_token: Option<String>,
) -> Result<(), String> {
    pikes::backend::nested_worker::run_nested_worker(options, input_socket, input_token)
}

#[cfg(not(feature = "nested-presenter"))]
fn run_nested_worker(
    _options: WorkerOptions,
    _input_socket: Option<PathBuf>,
    _input_token: Option<String>,
) -> Result<(), String> {
    Err(
        "nested presenter requested but this binary was built without the nested-presenter feature"
            .to_string(),
    )
}

#[cfg(feature = "nested-court")]
fn run_nested_court_command(args: &[String]) -> Result<(), String> {
    pikes::backend::nested_court::run_court_cli(args)
}

#[cfg(not(feature = "nested-court"))]
fn run_nested_court_command(_args: &[String]) -> Result<(), String> {
    Err("nested-court requires the nested-court feature".to_string())
}

#[cfg(feature = "nested-court")]
fn run_nested_input_command(args: &[String]) -> Result<(), String> {
    pikes::backend::nested_input::run_cli(args)
}

#[cfg(not(feature = "nested-court"))]
fn run_nested_input_command(_args: &[String]) -> Result<(), String> {
    Err("nested-input requires the nested-court feature".to_string())
}

#[cfg(feature = "nested-court")]
fn run_nested_bench_command(args: &[String]) -> Result<(), String> {
    pikes::backend::nested_bench::run_bench_cli(args)
}

#[cfg(not(feature = "nested-court"))]
fn run_nested_bench_command(_args: &[String]) -> Result<(), String> {
    Err("nested-bench requires the nested-court feature".to_string())
}

fn run_egl_caps_command(args: &[String]) -> Result<(), String> {
    if let Some(extra) = args.first() {
        return Err(format!("unknown egl-caps argument: {extra}"));
    }
    #[cfg(feature = "accelerated-gl")]
    {
        pikes::backend::egl_probe::run_egl_caps_probe()
    }
    #[cfg(not(feature = "accelerated-gl"))]
    {
        Err("egl-caps requires the accelerated-gl feature".to_string())
    }
}

fn run_drm_probe_command(args: &[String]) -> Result<(), String> {
    if let Some(extra) = args.first() {
        return Err(format!("unknown drm-probe argument: {extra}"));
    }
    #[cfg(feature = "drm-court")]
    {
        // The immutable guest init always invokes `pikes drm-probe`; a staged
        // `mode=seat-court` selects the guest seat/virtual-input court.
        #[cfg(feature = "seat-court")]
        if pikes::backend::seat_court::run_staged_if_selected(std::path::Path::new(
            "/mnt/runtime/court-config",
        ))? {
            return Ok(());
        }
        // `mode=smith-seam` selects the guest Smithay seam experiment.
        #[cfg(feature = "drm-smithay-seam")]
        if pikes::backend::drm_smithay_seam::run_staged_if_selected(std::path::Path::new(
            "/mnt/runtime/court-config",
        ))? {
            return Ok(());
        }
        #[cfg(feature = "drm-session-court")]
        if pikes::backend::drm_session_court::run_staged_if_selected(std::path::Path::new(
            "/mnt/runtime/court-config",
        ))? {
            return Ok(());
        }
        // In the guest the staged runtime share can select qualification only
        // (`mode=probe`), the recovery court only (`mode=court`) or both.
        let staged = pikes::backend::drm_court::load_staged_config(std::path::Path::new(
            "/mnt/runtime/court-config",
        ))?;
        match staged {
            None => pikes::backend::drm_probe::run_drm_probe(),
            Some(cfg) => {
                let mut first_err: Option<String> = None;
                if cfg.run_probe {
                    if let Err(e) = pikes::backend::drm_probe::run_drm_probe() {
                        first_err = Some(e);
                    }
                }
                if cfg.run_court {
                    if let Err(e) = pikes::backend::drm_court::run_court(cfg.court) {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
                match first_err {
                    Some(e) => Err(e),
                    None => Ok(()),
                }
            }
        }
    }
    #[cfg(not(feature = "drm-court"))]
    {
        Err("drm-probe requires the drm-court feature".to_string())
    }
}

fn run_drm_court_run_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-court")]
    {
        pikes::backend::drm_court::run_court_cli(args)
    }
    #[cfg(not(feature = "drm-court"))]
    {
        let _ = args;
        Err("drm-court-run requires the drm-court feature".to_string())
    }
}

fn run_drm_court_worker_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-court")]
    {
        pikes::backend::drm_court::run_worker_cli(args)
    }
    #[cfg(not(feature = "drm-court"))]
    {
        let _ = args;
        Err("drm-court-worker requires the drm-court feature".to_string())
    }
}

fn run_drm_smithay_seam_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-smithay-seam")]
    {
        pikes::backend::drm_smithay_seam::run_seam_cli(args)
    }
    #[cfg(not(feature = "drm-smithay-seam"))]
    {
        let _ = args;
        Err("drm-smithay-seam requires the drm-smithay-seam feature".to_string())
    }
}

fn run_drm_smithay_seam_worker_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-smithay-seam")]
    {
        pikes::backend::drm_smithay_seam::run_worker_cli(args)
    }
    #[cfg(not(feature = "drm-smithay-seam"))]
    {
        let _ = args;
        Err("drm-smithay-seam-worker requires the drm-smithay-seam feature".to_string())
    }
}

fn run_drm_session_court_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-session-court")]
    {
        pikes::backend::drm_session_court::run_court_cli(args)
    }
    #[cfg(not(feature = "drm-session-court"))]
    {
        let _ = args;
        Err("drm-session-court requires the drm-session-court feature".to_string())
    }
}

fn run_drm_session_client_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-session-court")]
    {
        pikes::backend::drm_session_client::run_client_cli(args)
    }
    #[cfg(not(feature = "drm-session-court"))]
    {
        let _ = args;
        Err("drm-session-client requires the drm-session-court feature".to_string())
    }
}

fn run_drm_session_oracle_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-session-court")]
    {
        pikes::backend::drm_session_oracle::run_oracle_cli(args)
    }
    #[cfg(not(feature = "drm-session-court"))]
    {
        let _ = args;
        Err("drm-session-oracle requires the drm-session-court feature".to_string())
    }
}

fn run_seat_court_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "seat-court")]
    {
        pikes::backend::seat_court::run_court_cli(args)
    }
    #[cfg(not(feature = "seat-court"))]
    {
        let _ = args;
        Err("seat-court requires the seat-court feature".to_string())
    }
}

fn run_seat_broker_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "seat-court")]
    {
        pikes::backend::seat_broker::run_broker_cli(args)
    }
    #[cfg(not(feature = "seat-court"))]
    {
        let _ = args;
        Err("seat-broker requires the seat-court feature".to_string())
    }
}

fn run_seat_client_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "seat-court")]
    {
        pikes::backend::seat_client::run_client_cli(args)
    }
    #[cfg(not(feature = "seat-court"))]
    {
        let _ = args;
        Err("seat-client requires the seat-court feature".to_string())
    }
}

fn run_drm_session_keeper_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-session-court")]
    {
        pikes::backend::drm_session_keeper::run_keeper_cli(args)
    }
    #[cfg(not(feature = "drm-session-court"))]
    {
        let _ = args;
        Err("drm-session-keeper requires the drm-session-court feature".to_string())
    }
}

fn run_drm_wb_crash_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-session-court")]
    {
        pikes::backend::drm_wb_crash::run_wb_crash_cli(args)
    }
    #[cfg(not(feature = "drm-session-court"))]
    {
        let _ = args;
        Err("drm-wb-crash requires the drm-session-court feature".to_string())
    }
}

fn run_drm_wb_actor_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-session-court")]
    {
        pikes::backend::drm_wb_crash::run_actor_cli(args)
    }
    #[cfg(not(feature = "drm-session-court"))]
    {
        let _ = args;
        Err("drm-wb-actor requires the drm-session-court feature".to_string())
    }
}

fn run_drm_wb_keeper_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-session-court")]
    {
        pikes::backend::drm_wb_crash::run_keeper_cli(args)
    }
    #[cfg(not(feature = "drm-session-court"))]
    {
        let _ = args;
        Err("drm-wb-keeper requires the drm-session-court feature".to_string())
    }
}

fn run_drm_wb_probe_command(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "drm-session-court")]
    {
        pikes::backend::drm_wb_crash::run_probe_cli(args)
    }
    #[cfg(not(feature = "drm-session-court"))]
    {
        let _ = args;
        Err("drm-wb-probe requires the drm-session-court feature".to_string())
    }
}

fn run_diagnose_command(args: &[String]) -> Result<String, String> {
    if args.len() == 1 && args[0] == "--schema" {
        return Ok(pikes::core::diagnose::render_schema());
    }
    let mut runtime_dir: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--runtime-dir" {
            runtime_dir = Some(PathBuf::from(take_value(args, &mut i, "--runtime-dir")?));
        } else if args[i] == "--schema" {
            return Err("--schema cannot be combined with --runtime-dir".to_string());
        } else {
            return Err(format!("unknown diagnose argument: {}", args[i]));
        }
        i += 1;
    }
    let runtime_dir = cli::resolve_runtime_dir(runtime_dir.as_deref())?;
    ctl::diagnose(&runtime_dir).map_err(|e| e.to_string())
}

fn run_ctl_command(args: &[String]) -> Result<String, String> {
    let mut runtime_dir: Option<PathBuf> = None;
    let mut command_parts = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--runtime-dir" {
            runtime_dir = Some(PathBuf::from(take_value(args, &mut i, "--runtime-dir")?));
        } else {
            command_parts.push(args[i].clone());
        }
        i += 1;
    }
    let runtime_dir = cli::resolve_runtime_dir(runtime_dir.as_deref())?;
    if command_parts.is_empty() {
        return Err("ctl command required".to_string());
    }
    ctl::ctl_request(&runtime_dir, &command_parts.join(" ")).map_err(|e| e.to_string())
}
