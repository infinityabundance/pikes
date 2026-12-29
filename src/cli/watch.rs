//! Client-only `pikes watch` polling view.
//!
//! Polls the existing bounded `ctl status` key=value endpoint and renders the
//! same client-derived report as `pikes status`. Continuous mode prints the
//! first frame immediately, then only changed selected reports. There is no
//! authority-side watcher, thread, spinner, screen clear or alternate screen.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::status::{self, StatusReport};
use super::style::ColorChoice;
use super::{resolve_runtime_dir, resolve_style, take_value, CliOutput, CommonFlags};

const WATCH_USAGE: &str = "usage: pikes watch [--runtime-dir DIR] [--interval-ms N] [--once] [--json] [--color auto|always|never] [--no-animation]\n\nPolls the authority status endpoint and prints the client-derived status report.\n--runtime-dir DIR selects a session explicitly; otherwise PIKES_RUNTIME_DIR or exactly one\nunambiguous live session under $XDG_RUNTIME_DIR/pikes is used.\n--once prints one frame and exits; --interval-ms N (50..=5000, default 500) sets the poll interval.\nContinuous mode prints the first frame immediately, then only changed frames.\n--json emits one compact pikes-watch/1 line per frame with no ANSI.\n";

const WATCH_SCHEMA: &str = "pikes-watch/1";
const DEFAULT_INTERVAL_MS: u64 = 500;
const MIN_INTERVAL_MS: u64 = 50;
const MAX_INTERVAL_MS: u64 = 5_000;

#[derive(Clone, Debug, PartialEq, Eq)]
struct WatchOptions {
    runtime_dir: Option<PathBuf>,
    interval_ms: u64,
    once: bool,
    json: bool,
    color: ColorChoice,
    no_animation: bool,
    help: bool,
}

fn parse_watch_options(args: &[String]) -> Result<WatchOptions, String> {
    let mut common = CommonFlags::new();
    let mut interval: Option<u64> = None;
    let mut once = false;
    let mut index = 0usize;
    while index < args.len() {
        if common.try_consume(args, &mut index)? {
            index += 1;
            continue;
        }
        let arg = args[index].as_str();
        match arg {
            "--interval-ms" => {
                if interval.is_some() {
                    return Err("duplicate flag: --interval-ms".to_string());
                }
                let value = take_value(args, &mut index, "--interval-ms")?;
                let parsed = value
                    .parse::<u64>()
                    .map_err(|_| "invalid --interval-ms: expected unsigned integer".to_string())?;
                if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&parsed) {
                    return Err(format!(
                        "invalid --interval-ms: expected {MIN_INTERVAL_MS}..={MAX_INTERVAL_MS}"
                    ));
                }
                interval = Some(parsed);
            }
            "--once" => {
                if once {
                    return Err("duplicate flag: --once".to_string());
                }
                once = true;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown argument: {other}"));
            }
            other => {
                return Err(format!("unexpected positional argument: {other}"));
            }
        }
        index += 1;
    }
    Ok(WatchOptions {
        runtime_dir: common.runtime_dir().map(Path::to_path_buf),
        interval_ms: interval.unwrap_or(DEFAULT_INTERVAL_MS),
        once,
        json: common.json(),
        color: common.color(),
        no_animation: common.no_animation(),
        help: common.help(),
    })
}

fn write_frame(out: &mut impl Write, frame: &str) -> Result<(), String> {
    if frame.ends_with('\n') {
        out.write_all(frame.as_bytes())
            .map_err(|error| format!("write watch stdout failed: {error}"))?;
    } else {
        writeln!(out, "{frame}").map_err(|error| format!("write watch stdout failed: {error}"))?;
    }
    out.flush()
        .map_err(|error| format!("flush watch stdout failed: {error}"))
}

fn run_watch_continuous(runtime_dir: &Path, options: &WatchOptions) -> Result<CliOutput, String> {
    let style = if options.json {
        None
    } else {
        Some(resolve_style(options.color, options.no_animation).0)
    };
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut last: Option<StatusReport> = None;
    loop {
        let raw = pikes::ctl::status(runtime_dir).map_err(|error| error.to_string())?;
        let report = StatusReport::from_status(&raw);
        if last.as_ref() != Some(&report) {
            let frame = if options.json {
                status::render_json_named(&report, "watch", WATCH_SCHEMA)
            } else {
                match style.as_ref() {
                    Some(style) if style.pretty => status::render_pretty(&report, style),
                    _ => status::render_plain_named(&report, "watch"),
                }
            };
            write_frame(&mut out, &frame)?;
            last = Some(report);
        }
        std::thread::sleep(Duration::from_millis(options.interval_ms));
    }
}

pub(super) fn run_watch(args: &[String]) -> Result<CliOutput, String> {
    let options = parse_watch_options(args)?;
    if options.help {
        return Ok(CliOutput {
            text: WATCH_USAGE.to_string(),
            exit_code: 0,
        });
    }
    let runtime_dir = resolve_runtime_dir(options.runtime_dir.as_deref())?;
    if options.once {
        let raw = pikes::ctl::status(&runtime_dir).map_err(|error| error.to_string())?;
        let report = StatusReport::from_status(&raw);
        let text = if options.json {
            status::render_json_named(&report, "watch", WATCH_SCHEMA)
        } else {
            let (style, _) = resolve_style(options.color, options.no_animation);
            if style.pretty {
                status::render_pretty(&report, &style)
            } else {
                status::render_plain_named(&report, "status")
            }
        };
        return Ok(CliOutput { text, exit_code: 0 });
    }
    run_watch_continuous(&runtime_dir, &options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn options_parse_interval_and_reject_invalid_arguments() {
        let parsed = parse_watch_options(&args(&[
            "--runtime-dir",
            "/tmp/run",
            "--interval-ms",
            "50",
            "--once",
            "--json",
            "--color",
            "always",
            "--no-animation",
        ]))
        .expect("valid options");
        assert_eq!(parsed.runtime_dir, Some(PathBuf::from("/tmp/run")));
        assert_eq!(parsed.interval_ms, 50);
        assert!(parsed.once);
        assert!(parsed.json);
        assert_eq!(parsed.color, ColorChoice::Always);
        assert!(parsed.no_animation);

        let defaults =
            parse_watch_options(&args(&["--runtime-dir", "/tmp/run"])).expect("defaults");
        assert_eq!(defaults.interval_ms, 500);
        assert!(!defaults.once);
        assert!(!defaults.json);

        for (input, needle) in [
            (
                &["--runtime-dir", "/tmp/run", "--interval-ms", "49"][..],
                "invalid --interval-ms",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--interval-ms", "5001"][..],
                "invalid --interval-ms",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--interval-ms", "x"][..],
                "invalid --interval-ms",
            ),
            (
                &[
                    "--runtime-dir",
                    "/tmp/run",
                    "--interval-ms",
                    "50",
                    "--interval-ms",
                    "60",
                ][..],
                "duplicate flag: --interval-ms",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--once", "--once"][..],
                "duplicate flag: --once",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--bogus"][..],
                "unknown argument: --bogus",
            ),
            (
                &["--runtime-dir", "/tmp/run", "extra"][..],
                "unexpected positional argument: extra",
            ),
        ] {
            let error = parse_watch_options(&args(input))
                .expect_err(input.join(" ").as_str())
                .to_string();
            assert!(
                error.contains(needle),
                "input {input:?}: error {error:?} missing {needle:?}"
            );
        }
    }

    #[test]
    fn watch_render_reuses_status_projection_with_watch_schema() {
        let mut status = BTreeMap::new();
        status.insert("phase".to_string(), "running".to_string());
        status.insert("lock_phase".to_string(), "unlocked".to_string());
        status.insert("locked".to_string(), "0".to_string());
        status.insert("workspace".to_string(), "2".to_string());
        status.insert("epoch".to_string(), "3".to_string());
        let report = StatusReport::from_status(&status);
        let json = status::render_json_named(&report, "watch", WATCH_SCHEMA);
        assert!(json.ends_with('\n'));
        assert!(!json.contains('\x1b'));
        let parsed = pikes::core::control::parse_json(json.trim_end(), 4096).expect("watch JSON");
        assert_eq!(
            parsed
                .field("op")
                .and_then(pikes::core::control::JsonValue::as_str),
            Some("watch")
        );
        assert_eq!(
            parsed
                .field("schema")
                .and_then(pikes::core::control::JsonValue::as_str),
            Some("pikes-watch/1")
        );
        assert_eq!(
            parsed
                .field("workspace")
                .and_then(pikes::core::control::JsonValue::as_u64),
            Some(2)
        );
        assert_eq!(
            parsed
                .field("health")
                .and_then(pikes::core::control::JsonValue::as_str),
            Some("operational")
        );
        let plain = status::render_plain_named(&report, "watch");
        assert!(plain.starts_with("watch ok=true "));
        assert!(plain.contains(" workspace=2 "));
        assert!(!plain.contains('\x1b'));
    }
}
