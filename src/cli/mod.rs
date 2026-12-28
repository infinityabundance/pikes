//! Binary-only client presentation layer for `pikes`.
//!
//! This module owns shared CLI options, terminal/UX policy and client-side
//! derived presentation (currently `pikes status`). It is included by
//! `src/main.rs`, not by the authority library, so the session authority never
//! links it; its source is measured separately from trusted authority SLOC.

mod status;
mod style;

use std::io::IsTerminal;
use std::path::PathBuf;

use style::{ColorChoice, Style};

pub struct CliOutput {
    pub text: String,
    pub exit_code: u8,
}

const STATUS_USAGE: &str = "usage: pikes status [--runtime-dir DIR] [--json] [--color auto|always|never] [--no-animation]\n\nQueries the authority status endpoint and prints a client-derived report.\n--runtime-dir DIR is currently required (no session discovery yet).\n--color auto|always|never (default auto); --no-animation disables animation.\n";

#[derive(Clone, Debug, PartialEq, Eq)]
struct CliOptions {
    runtime_dir: Option<PathBuf>,
    json: bool,
    color: ColorChoice,
    no_animation: bool,
    help: bool,
}

fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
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
    let runtime_dir = options
        .runtime_dir
        .as_deref()
        .ok_or_else(|| "--runtime-dir DIR required".to_string())?;
    let raw_status = pikes::ctl::status(runtime_dir).map_err(|error| error.to_string())?;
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
        other => Err(format!("unknown CLI command: {other}")),
    }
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
