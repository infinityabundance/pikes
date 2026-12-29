//! Binary-only client presentation layer for `pikes`.
//!
//! This module owns shared CLI options, terminal/UX policy and client-side
//! derived presentation (`pikes status`, `wait`, `events --follow/--jsonl` and
//! `watch`). It is included by `src/main.rs`, not by the authority library, so
//! the session authority never links it; its source is measured separately from
//! trusted authority SLOC.

mod completions;
mod events;
mod help;
mod session;
mod status;
mod style;
mod wait;
mod watch;

pub use help::run_early;
pub(crate) use session::resolve_runtime_dir;

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use pikes::core::control::{validate_response_envelope, ControlCommand, JsonValue};

use style::{display_text, ColorChoice, Style};

pub struct CliOutput {
    pub text: String,
    pub exit_code: u8,
}

const STATUS_USAGE: &str = "usage: pikes status [--runtime-dir DIR] [--json] [--color auto|always|never] [--no-animation]\n\nQueries the authority status endpoint and prints a client-derived report.\n--runtime-dir DIR selects a session explicitly; otherwise PIKES_RUNTIME_DIR or exactly one\nunambiguous live session under $XDG_RUNTIME_DIR/pikes is used.\n--color auto|always|never (default auto); --no-animation disables animation.\n";

#[derive(Clone, Debug, PartialEq, Eq)]
struct CliOptions {
    runtime_dir: Option<PathBuf>,
    json: bool,
    color: ColorChoice,
    no_animation: bool,
    help: bool,
}

pub(super) fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

pub(super) fn parse_u64_value(flag: &str, value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .map_err(|_| format!("invalid {flag}: expected unsigned integer"))
}

/// Shared option accumulator for commands that accept the common client
/// presentation flags. Each command parses its own extra flags and rejects
/// duplicates, unknown flags and positional arguments explicitly.
pub(super) struct CommonFlags {
    runtime_dir: Option<PathBuf>,
    json: bool,
    color: Option<ColorChoice>,
    no_animation: bool,
    help: bool,
}

impl CommonFlags {
    pub(super) fn new() -> Self {
        Self {
            runtime_dir: None,
            json: false,
            color: None,
            no_animation: false,
            help: false,
        }
    }

    pub(super) fn try_consume(
        &mut self,
        args: &[String],
        index: &mut usize,
    ) -> Result<bool, String> {
        match args[*index].as_str() {
            "-h" | "--help" => {
                if self.help {
                    return Err("duplicate flag: --help".to_string());
                }
                self.help = true;
            }
            "--json" => {
                if self.json {
                    return Err("duplicate flag: --json".to_string());
                }
                self.json = true;
            }
            "--no-animation" => {
                if self.no_animation {
                    return Err("duplicate flag: --no-animation".to_string());
                }
                self.no_animation = true;
            }
            "--runtime-dir" => {
                if self.runtime_dir.is_some() {
                    return Err("duplicate flag: --runtime-dir".to_string());
                }
                let value = take_value(args, index, "--runtime-dir")?;
                if value.is_empty() {
                    return Err("invalid --runtime-dir: empty path".to_string());
                }
                self.runtime_dir = Some(PathBuf::from(value));
            }
            "--color" => {
                if self.color.is_some() {
                    return Err("duplicate flag: --color".to_string());
                }
                let value = take_value(args, index, "--color")?;
                self.color =
                    Some(ColorChoice::parse(&value).ok_or_else(|| {
                        "invalid --color: expected auto|always|never".to_string()
                    })?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(super) fn runtime_dir(&self) -> Option<&Path> {
        self.runtime_dir.as_deref()
    }

    pub(super) fn json(&self) -> bool {
        self.json
    }

    pub(super) fn color(&self) -> ColorChoice {
        self.color.unwrap_or(ColorChoice::Auto)
    }

    pub(super) fn no_animation(&self) -> bool {
        self.no_animation
    }

    pub(super) fn help(&self) -> bool {
        self.help
    }
}

pub(super) fn resolve_style(color: ColorChoice, no_animation: bool) -> (Style, bool) {
    let is_tty = std::io::stdout().is_terminal();
    let style = Style::resolve(
        color,
        is_tty,
        std::env::var("TERM").ok().as_deref(),
        std::env::var("NO_COLOR").ok().as_deref(),
        no_animation,
    );
    (style, is_tty)
}

/// Send one canonical control request, validate the bounded envelope and
/// reject an explicit error response.
pub(super) fn control_value(
    runtime_dir: &Path,
    command: &ControlCommand,
) -> Result<JsonValue, String> {
    let request = command.render_request_json();
    let raw = pikes::ctl::control_request(runtime_dir, &request)
        .map_err(|error| format!("control {} request failed: {error}", command.op_label()))?;
    let value = validate_response_envelope(&raw)
        .map_err(|error| format!("invalid control {} response: {error}", command.op_label()))?;
    if value.field("ok").and_then(JsonValue::as_bool) != Some(true) {
        let code = value
            .field("error")
            .and_then(JsonValue::as_str)
            .unwrap_or("unknown");
        return Err(format!(
            "control {} rejected: {}",
            command.op_label(),
            display_text(code, 64)
        ));
    }
    Ok(value)
}

fn parse_options(args: &[String]) -> Result<CliOptions, String> {
    let mut runtime_dir: Option<PathBuf> = None;
    let mut json = false;
    let mut color: Option<ColorChoice> = None;
    let mut no_animation = false;
    let mut help = false;
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "-h" | "--help" => {
                if help {
                    return Err("duplicate flag: --help".to_string());
                }
                help = true;
            }
            "--json" => {
                if json {
                    return Err("duplicate flag: --json".to_string());
                }
                json = true;
            }
            "--no-animation" => {
                if no_animation {
                    return Err("duplicate flag: --no-animation".to_string());
                }
                no_animation = true;
            }
            "--runtime-dir" => {
                if runtime_dir.is_some() {
                    return Err("duplicate flag: --runtime-dir".to_string());
                }
                let value = take_value(args, &mut index, "--runtime-dir")?;
                if value.is_empty() {
                    return Err("invalid --runtime-dir: empty path".to_string());
                }
                runtime_dir = Some(PathBuf::from(value));
            }
            "--color" => {
                if color.is_some() {
                    return Err("duplicate flag: --color".to_string());
                }
                let value = take_value(args, &mut index, "--color")?;
                color =
                    Some(ColorChoice::parse(&value).ok_or_else(|| {
                        "invalid --color: expected auto|always|never".to_string()
                    })?);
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
    Ok(CliOptions {
        runtime_dir,
        json,
        color: color.unwrap_or(ColorChoice::Auto),
        no_animation,
        help,
    })
}

fn run_status(args: &[String]) -> Result<CliOutput, String> {
    let options = parse_options(args)?;
    if options.help {
        return Ok(CliOutput {
            text: STATUS_USAGE.to_string(),
            exit_code: 0,
        });
    }
    let runtime_dir = resolve_runtime_dir(options.runtime_dir.as_deref())?;
    let raw_status = pikes::ctl::status(&runtime_dir).map_err(|error| error.to_string())?;
    let report = status::StatusReport::from_status(&raw_status);
    let text = if options.json {
        status::render_json(&report)
    } else {
        let style = Style::resolve(
            options.color,
            std::io::stdout().is_terminal(),
            std::env::var("TERM").ok().as_deref(),
            std::env::var("NO_COLOR").ok().as_deref(),
            options.no_animation,
        );
        if style.pretty {
            status::render_pretty(&report, &style)
        } else {
            status::render_plain(&report)
        }
    };
    Ok(CliOutput { text, exit_code: 0 })
}

pub fn run_command(name: &str, args: &[String]) -> Result<CliOutput, String> {
    match name {
        "status" => run_status(args),
        "wait" => wait::run_wait(args),
        "watch" => watch::run_watch(args),
        other => Err(format!("unknown CLI command: {other}")),
    }
}

pub fn run_events_command(args: &[String]) -> Result<CliOutput, String> {
    events::run_events_command(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn options_parse_shared_flags_in_separate_value_form() {
        let parsed = parse_options(&args(&[
            "--runtime-dir",
            "/tmp/pikes-run",
            "--json",
            "--color",
            "always",
            "--no-animation",
        ]))
        .expect("valid options");
        assert_eq!(parsed.runtime_dir, Some(PathBuf::from("/tmp/pikes-run")));
        assert!(parsed.json);
        assert_eq!(parsed.color, ColorChoice::Always);
        assert!(parsed.no_animation);
        assert!(!parsed.help);

        let defaults = parse_options(&[]).expect("defaults");
        assert_eq!(defaults.runtime_dir, None);
        assert!(!defaults.json);
        assert_eq!(defaults.color, ColorChoice::Auto);
        assert!(!defaults.no_animation);
        assert!(!defaults.help);

        let help = parse_options(&args(&["-h"])).expect("short help");
        assert!(help.help);
        let long_help = parse_options(&args(&["--help"])).expect("long help");
        assert!(long_help.help);
    }

    #[test]
    fn common_flags_are_shared_and_reject_duplicates() {
        let mut common = CommonFlags::new();
        let input = args(&[
            "--runtime-dir",
            "/tmp/pikes-run",
            "--json",
            "--color",
            "never",
            "--no-animation",
        ]);
        let mut index = 0usize;
        while index < input.len() {
            assert!(common.try_consume(&input, &mut index).expect("consume"));
            index += 1;
        }
        assert_eq!(common.runtime_dir(), Some(Path::new("/tmp/pikes-run")));
        assert!(common.json());
        assert_eq!(common.color(), ColorChoice::Never);
        assert!(common.no_animation());
        assert!(!common.help());

        for (values, needle) in [
            (&["--json", "--json"][..], "duplicate flag: --json"),
            (
                &["--color", "auto", "--color", "always"][..],
                "duplicate flag: --color",
            ),
            (
                &["--runtime-dir", "a", "--runtime-dir", "b"][..],
                "duplicate flag: --runtime-dir",
            ),
            (
                &["--no-animation", "--no-animation"][..],
                "duplicate flag: --no-animation",
            ),
            (&["--help", "-h"][..], "duplicate flag: --help"),
            (&["--color", "sometimes"][..], "invalid --color"),
        ] {
            let input = args(values);
            let mut common = CommonFlags::new();
            let mut index = 0usize;
            let mut error = String::new();
            while index < input.len() {
                match common.try_consume(&input, &mut index) {
                    Ok(true) => {}
                    Ok(false) => error = format!("unconsumed: {}", input[index]),
                    Err(message) => {
                        error = message;
                        break;
                    }
                }
                index += 1;
            }
            assert!(
                error.contains(needle),
                "input {values:?}: error {error:?} missing {needle:?}"
            );
        }
        let mut common = CommonFlags::new();
        let input = args(&["--bogus"]);
        let mut index = 0usize;
        assert!(!common
            .try_consume(&input, &mut index)
            .expect("not consumed"));
        assert_eq!(index, 0);
    }

    #[test]
    fn options_reject_unknown_duplicate_positional_and_bad_values() {
        for (input, needle) in [
            (&["--bogus"][..], "unknown argument: --bogus"),
            (&["extra"][..], "unexpected positional argument: extra"),
            (&["--runtime-dir"][..], "missing value for --runtime-dir"),
            (&["--runtime-dir", ""][..], "invalid --runtime-dir"),
            (&["--color"][..], "missing value for --color"),
            (&["--color", "sometimes"][..], "invalid --color"),
            (&["--color=x"][..], "unknown argument: --color=x"),
            (&["--json", "--json"][..], "duplicate flag: --json"),
            (
                &["--color", "auto", "--color", "never"][..],
                "duplicate flag: --color",
            ),
            (
                &["--runtime-dir", "a", "--runtime-dir", "b"][..],
                "duplicate flag: --runtime-dir",
            ),
            (
                &["--no-animation", "--no-animation"][..],
                "duplicate flag: --no-animation",
            ),
            (&["--help", "-h"][..], "duplicate flag: --help"),
        ] {
            let error = parse_options(&args(input)).expect_err(input.join(" ").as_str());
            assert!(
                error.contains(needle),
                "input {input:?}: error {error:?} missing {needle:?}"
            );
        }
    }
}
