use std::path::PathBuf;
use std::process::ExitCode;

use pikes::backend::software::BACKGROUND;
use pikes::backend::worker::{run_worker, WorkerOptions};
use pikes::core::theme::{parse_hex_rgb, rgb_to_xrgb_bytes};
use pikes::ctl;
use pikes::session::{
    run_session, OutputFault, OutputFaultStage, PresenterMode, SessionConfig, SnapshotTransport,
    TestPresenterFail,
};

#[cfg(feature = "lock-fixture")]
mod lock_fixture;

fn usage() -> ! {
    eprintln!(
        "usage:\n  pikes session --runtime-dir DIR [--socket NAME] [--worker-stall-ms N] [--worker-retire-grace-ms N] [--snapshot-budget-bytes N] [--snapshot-transport copy|mapped|arena] [--presenter software|accelerated|auto|guest] [--worker-fault NAME] [--fault-output-rotate STAGE[:COUNT|always]] [--trusted-locker PATH]... [--test-quarantine-hold PATH] [--test-presenter-fail MODE[:KIND][:COUNT]] [--input-source] [--bench-in-process-presenter] [--wm]\n  pikes worker --ipc-fd FD --epoch N --output-fd FD [--import-transport copy|mapped|arena] [--arena-fd FD] [--presenter software|accelerated|guest] [--fault NAME --fault-marker PATH]\n  pikes egl-caps (requires the accelerated-gl feature)\n  pikes drm-probe (requires the drm-court feature; reads /mnt/runtime/court-config in the guest)\n  pikes drm-court-run [--seed N --count N --max-seconds N] (requires the drm-court feature)\n  pikes drm-court-worker --sock-fd FD --epoch N [--task present|atomic|syncobj|fence|stale] (internal guest worker)\n  pikes drm-smithay-seam (requires the drm-smithay-seam feature; guest Smithay DRM seam probe)\n  pikes drm-smithay-seam-worker --sock-fd FD --epoch N --frame N (internal guest seam worker)\n  pikes drm-session-court [--seed N --count N --max-seconds N --fault-matrix] [--keeper-pending] (requires the drm-session-court feature)\n  pikes drm-session-client --socket PATH (internal guest client fixture)\n  pikes drm-session-oracle --socket PATH --width W --height H (internal guest writeback oracle)\n  pikes drm-session-keeper --socket PATH --ready PATH --release PATH --status PATH --width W --height H --slots N (internal guest source-fb keeper)\n  pikes drm-wb-crash [--case-id ID --point P --action A --source-owner O --wb-owner O --wb-target T --holder-fd 0|1 --max-seconds N] (requires the drm-session-court feature)\n  pikes drm-wb-actor --point P --action A ... (internal guest writeback-crash actor)\n  pikes drm-wb-keeper --ready PATH --release PATH ... (internal guest writeback-crash resource keeper)\n  pikes drm-wb-probe (internal guest writeback-crash replacement probe)\n  pikes lock-client --socket PATH --color #RRGGBB [--width W --height H] [--status PATH] [--input-proof PATH] [--unlock-file PATH] (requires the lock-fixture feature)
        pikes seat-court [--seed N --count N --max-seconds N] (requires the seat-court feature; guest only)
        pikes seat-broker --input-socket PATH [--name NAME] [--width W --height H] [--ready PATH] [--stats PATH] (internal guest seat broker)
        pikes seat-client --socket PATH [--proof PATH] (internal guest client fixture)\n  pikes omarchy-adapter --runtime-dir DIR (--once | --watch [--interval-ms N] [--log PATH] | --workspace N | --focus next|prev)
        pikes ctl --runtime-dir DIR <status|arm-fault NAME|arm-output-fault STAGE[:COUNT|always]|release-fault|quit>"
    );
    std::process::exit(2);
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(command) = args.next() else {
        usage();
    };
    let rest: Vec<String> = args.collect();
    match command.as_str() {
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
        "-h" | "--help" | "help" => {
            eprintln!("pikes M0 development slice");
            usage();
        }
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

fn run_session_command(args: &[String]) -> Result<(), String> {
    let mut runtime_dir: Option<PathBuf> = None;
    let mut socket_name = "wayland-0".to_string();
    let mut stall_ms = 500u64;
    let mut retire_ms = 3000u64;
    let mut worker_fault: Option<String> = None;
    let mut snapshot_budget_bytes: Option<u64> = None;
    let mut snapshot_transport = SnapshotTransport::Copy;
    let mut presenter_mode = PresenterMode::Software;
    let mut in_process_presenter = false;
    let mut output_fault: Option<OutputFault> = None;
    let mut wm_enabled = false;
    let mut theme_path: Option<PathBuf> = None;
    let mut trusted_lockers: Vec<PathBuf> = Vec::new();
    let mut test_quarantine_hold: Option<PathBuf> = None;
    let mut test_presenter_fail: Option<TestPresenterFail> = None;
    let mut input_source_enabled = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--runtime-dir" => {
                runtime_dir = Some(PathBuf::from(take_value(args, &mut i, "--runtime-dir")?))
            }
            "--socket" => socket_name = take_value(args, &mut i, "--socket")?,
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
                    other => return Err(format!("unknown --presenter: {other}")),
                }
            }
            "--worker-fault" => worker_fault = Some(take_value(args, &mut i, "--worker-fault")?),
            "--fault-output-rotate" => {
                output_fault = Some(parse_output_fault(&take_value(
                    args,
                    &mut i,
                    "--fault-output-rotate",
                )?)?)
            }
            "--bench-in-process-presenter" => in_process_presenter = true,
            "--wm" => wm_enabled = true,
            "--theme" => theme_path = Some(PathBuf::from(take_value(args, &mut i, "--theme")?)),
            "--trusted-locker" => {
                trusted_lockers.push(PathBuf::from(take_value(args, &mut i, "--trusted-locker")?))
            }
            "--test-quarantine-hold" => {
                test_quarantine_hold = Some(PathBuf::from(take_value(
                    args,
                    &mut i,
                    "--test-quarantine-hold",
                )?))
            }
            "--test-presenter-fail" => {
                test_presenter_fail = Some(TestPresenterFail::parse(&take_value(
                    args,
                    &mut i,
                    "--test-presenter-fail",
                )?)?)
            }
            "--input-source" => input_source_enabled = true,
            other => return Err(format!("unknown session argument: {other}")),
        }
        i += 1;
    }
    let runtime_dir = runtime_dir.ok_or_else(|| "--runtime-dir required".to_string())?;
    let mut config = SessionConfig::new(runtime_dir);
    config.socket_name = socket_name;
    config.worker_stall_ms = stall_ms;
    config.worker_retire_grace_ms = retire_ms;
    if let Some(budget) = snapshot_budget_bytes {
        config.snapshot_budget_bytes = budget;
    }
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
    config.in_process_presenter = in_process_presenter;
    config.worker_fault = worker_fault;
    config.output_fault = output_fault;
    config.wm_enabled = wm_enabled;
    config.theme_path = theme_path;
    config.trusted_lockers = trusted_lockers;
    config.test_quarantine_hold = test_quarantine_hold;
    config.test_presenter_fail = test_presenter_fail;
    config.input_source_enabled = input_source_enabled;
    run_session(config)
}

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
    let mut fault: Option<String> = None;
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
            "--fault" => fault = Some(take_value(args, &mut i, "--fault")?),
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
    };
    match presenter.as_str() {
        "software" => run_worker(options),
        "accelerated" => run_accelerated_worker(options),
        "guest" => run_guest_worker(options),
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
    let runtime_dir = runtime_dir.ok_or_else(|| "--runtime-dir required".to_string())?;
    if command_parts.is_empty() {
        return Err("ctl command required".to_string());
    }
    ctl::ctl_request(&runtime_dir, &command_parts.join(" ")).map_err(|e| e.to_string())
}
