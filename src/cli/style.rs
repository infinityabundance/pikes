//! Terminal/UX policy primitives for the binary-only client presentation CLI.
//!
//! This module is pure and deterministic. It never changes terminal modes,
//! hides the cursor or switches screens; ANSI output is limited to SGR
//! styling sequences. Every function can be unit-tested without a terminal.

use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorChoice {
    Auto,
    Always,
    Never,
}

impl ColorChoice {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub color: bool,
    pub unicode: bool,
    #[allow(dead_code)]
    pub animation: bool,
    pub pretty: bool,
}

impl Style {
    /// Resolve terminal policy from the explicit choice and environment.
    ///
    /// Precedence:
    /// 1. `--color never` disables ANSI always.
    /// 2. `--color always` forces ANSI/Unicode-capable pretty output even when
    ///    piped, `TERM=dumb` or `NO_COLOR` is set (explicit opt-in).
    /// 3. Otherwise a non-empty `NO_COLOR` disables colour.
    /// 4. `TERM=dumb` selects ASCII symbols, disables colour and animation.
    /// 5. Non-TTY auto output defaults to plain, stable key=value lines.
    ///
    /// `--no-animation` always disables animation/spinner output.
    pub fn resolve(
        choice: ColorChoice,
        stdout_is_tty: bool,
        term: Option<&str>,
        no_color: Option<&str>,
        no_animation: bool,
    ) -> Self {
        let dumb = term == Some("dumb");
        let no_color = no_color.is_some_and(|value| !value.is_empty());
        match choice {
            ColorChoice::Always => Self {
                color: true,
                unicode: true,
                animation: !no_animation && !dumb,
                pretty: true,
            },
            ColorChoice::Never => Self {
                color: false,
                unicode: stdout_is_tty && !dumb,
                animation: stdout_is_tty && !dumb && !no_animation,
                pretty: stdout_is_tty,
            },
            ColorChoice::Auto if !stdout_is_tty => Self {
                color: false,
                unicode: false,
                animation: false,
                pretty: false,
            },
            ColorChoice::Auto if dumb => Self {
                color: false,
                unicode: false,
                animation: false,
                pretty: true,
            },
            ColorChoice::Auto => Self {
                color: !no_color,
                unicode: true,
                animation: !no_animation,
                pretty: true,
            },
        }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    pub fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }

    pub fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }

    pub fn red(&self, text: &str) -> String {
        self.paint("31", text)
    }

    pub fn green(&self, text: &str) -> String {
        self.paint("32", text)
    }

    pub fn yellow(&self, text: &str) -> String {
        self.paint("33", text)
    }

    pub fn cyan(&self, text: &str) -> String {
        self.paint("36", text)
    }

    pub fn symbol_ok(&self) -> &'static str {
        if self.unicode {
            "●"
        } else {
            "*"
        }
    }

    #[allow(dead_code)]
    pub fn symbol_check(&self) -> &'static str {
        if self.unicode {
            "✓"
        } else {
            "+"
        }
    }

    pub fn symbol_idle(&self) -> &'static str {
        if self.unicode {
            "○"
        } else {
            "o"
        }
    }
}

/// Sanitize untrusted/descriptive text for terminal display. C0/C1 control
/// characters (including ESC, DEL, CR, LF and TAB) become spaces; the result
/// is bounded to at most `max_bytes` bytes on a UTF-8 character boundary.
pub fn display_text(text: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    if max_bytes == 0 {
        return out;
    }
    for ch in text.chars() {
        let clean = if ch.is_control() { ' ' } else { ch };
        if out.len().saturating_add(clean.len_utf8()) > max_bytes {
            break;
        }
        out.push(clean);
    }
    out
}

/// Maximum accepted duration for the strict duration parser (one hour).
#[allow(dead_code)]
pub const MAX_DURATION_MS: u64 = 3_600_000;

/// Parse a strict decimal integer plus unit `ms|s|m` (no sign, spaces,
/// fractions or other units), bounded to 1ms..=MAX_DURATION_MS.
#[allow(dead_code)]
pub fn parse_duration(input: &str) -> Result<Duration, String> {
    if input.is_empty() {
        return Err("invalid duration: expected non-empty decimal integer with ms|s|m".to_string());
    }
    let shown = display_text(input, 32);
    let (digits, unit_ms) = if let Some(digits) = input.strip_suffix("ms") {
        (digits, 1u64)
    } else if let Some(digits) = input.strip_suffix('s') {
        (digits, 1_000u64)
    } else if let Some(digits) = input.strip_suffix('m') {
        (digits, 60_000u64)
    } else {
        return Err(format!(
            "invalid duration '{shown}': expected decimal integer with ms|s|m"
        ));
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!(
            "invalid duration '{shown}': expected unsigned decimal integer"
        ));
    }
    let value = digits
        .parse::<u64>()
        .map_err(|_| format!("invalid duration '{shown}': overflow"))?;
    let ms = value
        .checked_mul(unit_ms)
        .ok_or_else(|| format!("invalid duration '{shown}': overflow"))?;
    if ms == 0 {
        return Err(format!("invalid duration '{shown}': must be at least 1ms"));
    }
    if ms > MAX_DURATION_MS {
        return Err(format!(
            "invalid duration '{shown}': exceeds maximum {MAX_DURATION_MS}ms"
        ));
    }
    Ok(Duration::from_millis(ms))
}

/// Spinner appears only after a short delay, then advances at ~8 Hz.
#[allow(dead_code)]
pub const SPINNER_START_DELAY: Duration = Duration::from_millis(120);
#[allow(dead_code)]
pub const SPINNER_INTERVAL: Duration = Duration::from_millis(125);
#[allow(dead_code)]
pub const SPINNER_FRAMES: [&str; 4] = ["|", "/", "-", "\\"];

#[allow(dead_code)]
pub fn spinner_frame_index(elapsed: Duration) -> Option<usize> {
    if elapsed < SPINNER_START_DELAY {
        return None;
    }
    let ticks = (elapsed - SPINNER_START_DELAY).as_millis() / SPINNER_INTERVAL.as_millis();
    Some((ticks % SPINNER_FRAMES.len() as u128) as usize)
}

#[allow(dead_code)]
pub fn spinner_frame(elapsed: Duration) -> Option<&'static str> {
    spinner_frame_index(elapsed).map(|index| SPINNER_FRAMES[index])
}

/// Pure spinner state: only a frame selector for elapsed time. There is no
/// percentage, no implicit timer and completion stops output immediately.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Spinner {
    enabled: bool,
    active: bool,
}

#[allow(dead_code)]
impl Spinner {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            active: false,
        }
    }

    pub fn start(&mut self) {
        self.active = self.enabled;
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    pub fn frame(&self, elapsed: Duration) -> Option<&'static str> {
        if self.enabled && self.active {
            spinner_frame(elapsed)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_parser_accepts_strict_bounded_units() {
        assert_eq!(parse_duration("1ms"), Ok(Duration::from_millis(1)));
        assert_eq!(parse_duration("500ms"), Ok(Duration::from_millis(500)));
        assert_eq!(parse_duration("2s"), Ok(Duration::from_millis(2_000)));
        assert_eq!(parse_duration("1m"), Ok(Duration::from_millis(60_000)));
        assert_eq!(parse_duration("60m"), Ok(Duration::from_millis(3_600_000)));
        assert_eq!(
            parse_duration("3600s"),
            Ok(Duration::from_millis(3_600_000))
        );
        assert_eq!(
            parse_duration("3600000ms"),
            Ok(Duration::from_millis(3_600_000))
        );
    }

    #[test]
    fn duration_parser_rejects_invalid_input() {
        for invalid in [
            "",
            "0ms",
            "0s",
            "0m",
            " 1s",
            "1s ",
            "1 s",
            "+1s",
            "-1s",
            "1.5s",
            "1MS",
            "1S",
            "1M",
            "1h",
            "1d",
            "ms",
            "s",
            "m",
            "abc",
            "3600001ms",
            "3601s",
            "61m",
            "999999999999999999999999999999s",
        ] {
            assert!(parse_duration(invalid).is_err(), "accepted {invalid:?}");
        }
    }

    #[test]
    fn display_text_replaces_control_bytes_and_bounds_utf8() {
        assert_eq!(display_text("ok", 8), "ok");
        assert_eq!(display_text("a\x1b[31mb\nc\td\re", 32), "a [31mb c d e");
        assert_eq!(display_text("a\u{0}b\u{7f}c\u{85}d", 32), "a b c d");
        assert_eq!(display_text("abc", 0), "");
        assert_eq!(display_text("abcdef", 3), "abc");
        let bounded = display_text("a😀b", 4);
        assert!(bounded.len() <= 4);
        assert!(bounded.is_char_boundary(bounded.len()));
        assert_eq!(bounded, "a");
        let emoji = display_text("😀😀😀", 8);
        assert_eq!(emoji, "😀😀");
        assert!(emoji.len() <= 8);
    }

    #[test]
    fn style_auto_non_tty_is_plain_and_stable() {
        let style = Style::resolve(
            ColorChoice::Auto,
            false,
            Some("xterm-256color"),
            None,
            false,
        );
        assert!(!style.color);
        assert!(!style.unicode);
        assert!(!style.animation);
        assert!(!style.pretty);
        assert_eq!(style.bold("x"), "x");
        assert_eq!(style.red("x"), "x");
        assert_eq!(style.symbol_ok(), "*");
        assert_eq!(style.symbol_idle(), "o");
    }

    #[test]
    fn style_auto_tty_uses_colour_symbols_and_animation() {
        let style = Style::resolve(ColorChoice::Auto, true, Some("xterm-256color"), None, false);
        assert!(style.color);
        assert!(style.unicode);
        assert!(style.animation);
        assert!(style.pretty);
        assert_eq!(style.bold("x"), "\x1b[1mx\x1b[0m");
        assert_eq!(style.dim("x"), "\x1b[2mx\x1b[0m");
        assert_eq!(style.red("x"), "\x1b[31mx\x1b[0m");
        assert_eq!(style.green("x"), "\x1b[32mx\x1b[0m");
        assert_eq!(style.yellow("x"), "\x1b[33mx\x1b[0m");
        assert_eq!(style.cyan("x"), "\x1b[36mx\x1b[0m");
        assert_eq!(style.symbol_ok(), "●");
        assert_eq!(style.symbol_check(), "✓");
        assert_eq!(style.symbol_idle(), "○");
        let rendered = format!(
            "{}{}{}",
            style.green(style.symbol_ok()),
            style.bold("x"),
            style.dim("y")
        );
        assert!(!rendered.contains("\x1b[?25"));
        assert!(!rendered.contains("\x1b[?1049"));
    }

    #[test]
    fn style_respects_no_color_and_dumb_environment() {
        let no_color = Style::resolve(
            ColorChoice::Auto,
            true,
            Some("xterm-256color"),
            Some("1"),
            false,
        );
        assert!(!no_color.color);
        assert!(no_color.unicode);
        assert!(no_color.pretty);
        assert!(no_color.animation);
        assert_eq!(no_color.bold("x"), "x");

        let empty_no_color = Style::resolve(
            ColorChoice::Auto,
            true,
            Some("xterm-256color"),
            Some(""),
            false,
        );
        assert!(empty_no_color.color);

        let dumb = Style::resolve(ColorChoice::Auto, true, Some("dumb"), None, false);
        assert!(!dumb.color);
        assert!(!dumb.unicode);
        assert!(!dumb.animation);
        assert!(dumb.pretty);
        assert_eq!(dumb.symbol_ok(), "*");
        assert_eq!(dumb.symbol_check(), "+");
        assert_eq!(dumb.symbol_idle(), "o");
    }

    #[test]
    fn style_never_always_and_no_animation_precedence() {
        let never_tty = Style::resolve(
            ColorChoice::Never,
            true,
            Some("xterm-256color"),
            Some("1"),
            false,
        );
        assert!(!never_tty.color);
        assert!(never_tty.unicode);
        assert!(never_tty.pretty);
        assert!(never_tty.animation);
        assert_eq!(never_tty.bold("x"), "x");

        let never_pipe = Style::resolve(ColorChoice::Never, false, None, None, false);
        assert!(!never_pipe.pretty);
        assert!(!never_pipe.color);

        let always_pipe_dumb_no_color =
            Style::resolve(ColorChoice::Always, false, Some("dumb"), Some("1"), false);
        assert!(always_pipe_dumb_no_color.color);
        assert!(always_pipe_dumb_no_color.unicode);
        assert!(always_pipe_dumb_no_color.pretty);
        assert!(!always_pipe_dumb_no_color.animation);

        let always_no_animation = Style::resolve(
            ColorChoice::Always,
            false,
            Some("xterm-256color"),
            Some("1"),
            true,
        );
        assert!(always_no_animation.color);
        assert!(!always_no_animation.animation);

        let auto_no_animation =
            Style::resolve(ColorChoice::Auto, true, Some("xterm-256color"), None, true);
        assert!(auto_no_animation.color);
        assert!(!auto_no_animation.animation);
    }

    #[test]
    fn spinner_delays_then_advances_and_stops_immediately() {
        assert_eq!(spinner_frame_index(Duration::from_millis(0)), None);
        assert_eq!(spinner_frame_index(Duration::from_millis(119)), None);
        assert_eq!(spinner_frame_index(Duration::from_millis(120)), Some(0));
        assert_eq!(spinner_frame(Duration::from_millis(120)), Some("|"));
        assert_eq!(spinner_frame(Duration::from_millis(244)), Some("|"));
        assert_eq!(spinner_frame(Duration::from_millis(245)), Some("/"));
        assert_eq!(spinner_frame(Duration::from_millis(370)), Some("-"));
        assert_eq!(spinner_frame(Duration::from_millis(495)), Some("\\"));
        assert_eq!(spinner_frame(Duration::from_millis(620)), Some("|"));

        let mut spinner = Spinner::new(true);
        assert_eq!(spinner.frame(Duration::from_millis(200)), None);
        spinner.start();
        assert_eq!(spinner.frame(Duration::from_millis(50)), None);
        assert_eq!(spinner.frame(Duration::from_millis(120)), Some("|"));
        spinner.stop();
        assert_eq!(spinner.frame(Duration::from_millis(120)), None);

        let mut disabled = Spinner::new(false);
        disabled.start();
        assert_eq!(disabled.frame(Duration::from_millis(120)), None);
    }
}
