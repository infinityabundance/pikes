//! Static shell completion generation for `pikes completions`.
//!
//! Scripts are rendered deterministically from the closed help registry. They
//! contain no environment/user data, no timestamps, no ANSI and no external
//! command calls; only shell quoting of closed metadata is performed.

use std::fmt::Write as _;

use super::help::COMMANDS;
use super::style::display_text;

const COMMON_HELP_FLAGS: &[&str] = &["--help", "-h"];

fn quote_posix(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn quote_fish(value: &str) -> String {
    let mut out = String::from("'");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

fn value_candidates(
    spec: &super::help::CommandSpec,
    flag: &str,
) -> Option<&'static [&'static str]> {
    spec.value_flags
        .iter()
        .find(|(name, _)| *name == flag)
        .map(|(_, values)| *values)
}

fn positional_values(spec: &super::help::CommandSpec) -> Vec<&'static str> {
    if spec.name == "help" {
        return COMMANDS.iter().map(|command| command.name).collect();
    }
    spec.positionals
        .first()
        .map(|values| values.to_vec())
        .unwrap_or_default()
}

pub(super) fn render_command(args: &[String]) -> Result<String, String> {
    if args.is_empty() {
        return Err("completions shell required (bash|zsh|fish)".to_string());
    }
    if args.len() > 1 {
        return Err("completions accepts exactly one shell argument (bash|zsh|fish)".to_string());
    }
    render_shell(&args[0]).ok_or_else(|| {
        format!(
            "invalid completions shell: {} (expected bash|zsh|fish)",
            display_text(&args[0], 32)
        )
    })
}

pub(super) fn render_shell(shell: &str) -> Option<String> {
    match shell {
        "bash" => Some(render_bash()),
        "zsh" => Some(render_zsh()),
        "fish" => Some(render_fish()),
        _ => None,
    }
}

fn render_bash() -> String {
    let mut out = String::from("# pikes bash completion (static)\n_pikes() {\n");
    out.push_str("    local cur prev\n");
    out.push_str("    cur=\"${COMP_WORDS[COMP_CWORD]}\"\n");
    out.push_str("    prev=\"${COMP_WORDS[COMP_CWORD-1]}\"\n");
    out.push_str("    if [ \"$COMP_CWORD\" -eq 1 ]; then\n");
    let mut top: Vec<&str> = COMMANDS.iter().map(|spec| spec.name).collect();
    top.extend_from_slice(COMMON_HELP_FLAGS);
    let _ = writeln!(
        &mut out,
        "        COMPREPLY=( $(compgen -W {} -- \"$cur\") )",
        quote_posix(&top.join(" "))
    );
    out.push_str("        return 0\n    fi\n");
    out.push_str("    case \"${COMP_WORDS[1]}\" in\n");
    for spec in COMMANDS {
        let _ = writeln!(&mut out, "        {})", quote_posix(spec.name));
        if !spec.value_flags.is_empty() {
            out.push_str("            case \"$prev\" in\n");
            for (flag, values) in spec.value_flags {
                if values.is_empty() {
                    let _ = writeln!(
                        &mut out,
                        "                {}) COMPREPLY=(); return 0 ;;",
                        quote_posix(flag)
                    );
                } else {
                    let _ = writeln!(
                        &mut out,
                        "                {}) COMPREPLY=( $(compgen -W {} -- \"$cur\") ); return 0 ;;",
                        quote_posix(flag),
                        quote_posix(&values.join(" "))
                    );
                }
            }
            out.push_str("            esac\n");
        }
        let positionals = positional_values(spec);
        if !positionals.is_empty() {
            out.push_str("            if [ \"${cur#-}\" = \"$cur\" ]; then\n");
            let _ = writeln!(
                &mut out,
                "                COMPREPLY=( $(compgen -W {} -- \"$cur\") )",
                quote_posix(&positionals.join(" "))
            );
            out.push_str("                return 0\n            fi\n");
        }
        let mut flags: Vec<&str> = spec.flags.to_vec();
        flags.extend_from_slice(COMMON_HELP_FLAGS);
        let _ = writeln!(
            &mut out,
            "            COMPREPLY=( $(compgen -W {} -- \"$cur\") )",
            quote_posix(&flags.join(" "))
        );
        out.push_str("            ;;\n");
    }
    out.push_str("    esac\n}\ncomplete -F _pikes pikes\n");
    out
}

fn zsh_flag_spec(spec: &super::help::CommandSpec, flag: &str) -> String {
    if let Some(values) = value_candidates(spec, flag) {
        if values.is_empty() {
            format!("{flag}[{flag}]:VALUE:")
        } else {
            format!("{flag}[{flag}]:VALUE:({})", values.join(" "))
        }
    } else {
        format!("{flag}[{flag}]")
    }
}

fn render_zsh() -> String {
    let mut out = String::from("#compdef pikes\n_pikes() {\n");
    out.push_str("    if (( CURRENT == 2 )); then\n");
    let mut top: Vec<&str> = COMMANDS.iter().map(|spec| spec.name).collect();
    top.extend_from_slice(COMMON_HELP_FLAGS);
    let quoted: Vec<String> = top.iter().map(|name| quote_posix(name)).collect();
    let _ = writeln!(&mut out, "        compadd -- {}", quoted.join(" "));
    out.push_str("        return\n    fi\n");
    out.push_str("    case \"$words[2]\" in\n");
    for spec in COMMANDS {
        let _ = writeln!(&mut out, "        {})", quote_posix(spec.name));
        let mut specs: Vec<String> = spec
            .flags
            .iter()
            .map(|flag| zsh_flag_spec(spec, flag))
            .collect();
        for flag in COMMON_HELP_FLAGS {
            specs.push(format!("{flag}[Show help]"));
        }
        let positionals = positional_values(spec);
        if !positionals.is_empty() {
            specs.push(format!("1:VALUE:({})", positionals.join(" ")));
        }
        out.push_str("            _arguments \\\n");
        for (index, item) in specs.iter().enumerate() {
            let suffix = if index + 1 == specs.len() { "" } else { " \\" };
            let _ = writeln!(&mut out, "                {}{}", quote_posix(item), suffix);
        }
        out.push_str("            ;;\n");
    }
    out.push_str("    esac\n}\n_pikes \"$@\"\n");
    out
}

fn render_fish() -> String {
    let mut out = String::from("# pikes fish completion (static)\n");
    for spec in COMMANDS {
        let _ = writeln!(
            &mut out,
            "complete -c pikes -f -n {} -a {} -d {}",
            quote_fish("__fish_use_subcommand"),
            quote_fish(spec.name),
            quote_fish(spec.summary)
        );
    }
    let _ = writeln!(
        &mut out,
        "complete -c pikes -f -n {} -a '-h --help' -d 'Show help'",
        quote_fish("__fish_use_subcommand")
    );
    for spec in COMMANDS {
        let condition = quote_fish(&format!("__fish_seen_subcommand_from {}", spec.name));
        let positionals = positional_values(spec);
        if !positionals.is_empty() {
            let _ = writeln!(
                &mut out,
                "complete -c pikes -f -n {} -a {} -d 'argument'",
                condition,
                quote_fish(&positionals.join(" "))
            );
        }
        for flag in spec.flags {
            let long = flag.strip_prefix("--").unwrap_or(flag);
            let mut line = format!("complete -c pikes -f -n {condition} -l {long}");
            if let Some(values) = value_candidates(spec, flag) {
                if values.is_empty() {
                    line.push_str(" -r");
                } else {
                    let _ = write!(line, " -xa {}", quote_fish(&values.join(" ")));
                }
            }
            let _ = writeln!(&mut out, "{line}");
        }
        let _ = writeln!(
            &mut out,
            "complete -c pikes -f -n {condition} -s h -l help -d 'Show help'"
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_scripts_are_static_deterministic_and_bounded() {
        let bash = render_shell("bash").expect("bash script");
        let zsh = render_shell("zsh").expect("zsh script");
        let fish = render_shell("fish").expect("fish script");
        assert_eq!(bash, render_shell("bash").expect("bash repeat"));
        assert_eq!(zsh, render_shell("zsh").expect("zsh repeat"));
        assert_eq!(fish, render_shell("fish").expect("fish repeat"));
        assert!(bash.contains("_pikes()"));
        assert!(bash.contains("complete -F _pikes pikes"));
        assert!(zsh.starts_with("#compdef pikes"));
        assert!(zsh.contains("_arguments"));
        assert!(zsh.contains("compadd"));
        assert!(fish.contains("complete -c pikes"));
        assert!(fish.contains("__fish_use_subcommand"));
        for script in [&bash, &zsh, &fish] {
            assert!(!script.contains('\x1b'));
            assert!(script.len() < 64 * 1024);
            for spec in COMMANDS {
                assert!(
                    script.contains(spec.name),
                    "script missing command {}",
                    spec.name
                );
            }
            assert!(script.contains("worker-confirmed"));
            assert!(script.contains("renderer-running"));
            assert!(script.contains("surface"));
            assert!(script.contains("auto always never"));
        }
        assert!(bash.contains("--color"));
        assert!(zsh.contains("--color"));
        assert!(fish.contains("-l color"));
    }

    #[test]
    fn quoting_helpers_escape_quotes_and_backslashes() {
        assert_eq!(quote_posix("plain"), "'plain'");
        assert_eq!(quote_posix("a'b"), "'a'\\''b'");
        assert_eq!(quote_posix("a b"), "'a b'");
        assert_eq!(quote_fish("plain"), "'plain'");
        assert_eq!(quote_fish("a'b"), "'a\\'b'");
        assert_eq!(quote_fish("a\\b"), "'a\\\\b'");
        assert_eq!(quote_fish("a b"), "'a b'");
    }

    #[test]
    fn command_validation_rejects_missing_unknown_and_extra_arguments() {
        let missing = render_command(&[]).expect_err("missing shell");
        assert!(missing.contains("bash|zsh|fish"));
        let unknown = render_command(&["powershell".to_string()]).expect_err("unknown shell");
        assert!(unknown.contains("invalid completions shell"));
        assert!(unknown.contains("powershell"));
        let extra =
            render_command(&["bash".to_string(), "extra".to_string()]).expect_err("extra argument");
        assert!(extra.contains("exactly one shell"));
        for shell in ["bash", "zsh", "fish"] {
            assert!(render_command(&[shell.to_string()]).is_ok());
        }
    }

    #[test]
    fn invalid_shell_error_sanitizes_and_bounds_input() {
        let raw = format!("bad\x1b[31m{}\n", "x".repeat(120));
        let error = render_command(&[raw]).expect_err("invalid shell");
        assert!(error.starts_with("invalid completions shell: "));
        assert!(!error.contains('\x1b'));
        assert!(!error.contains('\n'));
        assert!(error.len() < 120);
    }
}
