//! Bounded, deterministic parser for the subset of Omarchy `colors.toml`
//! needed by the M1.3 theme integration.
//!
//! The authority reads a pinned theme file directly (no shell evaluation and
//! no arbitrary command execution), extracts `background`, `foreground` and
//! `accent` as `#RRGGBB` values, and falls back to the default background on
//! missing or malformed input. This is not a general TOML parser or theme
//! database: only the three keys, simple `key = "value"` lines, full-line `#`
//! comments and bounded input are handled.
#![deny(unsafe_code)]

/// Maximum theme file size read by the authority.
pub const MAX_THEME_BYTES: usize = 64 * 1024;

/// RGB theme colors parsed from `colors.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeColors {
    pub background: [u8; 3],
    pub foreground: [u8; 3],
    pub accent: [u8; 3],
}

/// Parse an exact `#RRGGBB` color (case-insensitive hex digits).
pub fn parse_hex_rgb(raw: &str) -> Option<[u8; 3]> {
    let bytes = raw.trim().as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return None;
    }
    let hex = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let r = (hex(bytes[1])? << 4) | hex(bytes[2])?;
    let g = (hex(bytes[3])? << 4) | hex(bytes[4])?;
    let b = (hex(bytes[5])? << 4) | hex(bytes[6])?;
    Some([r, g, b])
}

/// Convert `[R, G, B]` to little-endian XRGB8888 bytes `[B, G, R, 0xFF]`.
pub fn rgb_to_xrgb_bytes(rgb: [u8; 3]) -> [u8; 4] {
    [rgb[2], rgb[1], rgb[0], 0xFF]
}

/// Parse the minimal `colors.toml` subset. Returns `None` when the input is
/// oversized, lacks a required key, or has a malformed required value.
pub fn parse_omarchy_colors(text: &str) -> Option<ThemeColors> {
    if text.len() > MAX_THEME_BYTES {
        return None;
    }
    let mut background: Option<[u8; 3]> = None;
    let mut foreground: Option<[u8; 3]> = None;
    let mut accent: Option<[u8; 3]> = None;
    let mut lines = 0usize;
    for raw_line in text.lines() {
        lines += 1;
        if lines > 1024 {
            return None;
        }
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(value);
        match key {
            "background" => {
                background = Some(parse_hex_rgb(value)?);
            }
            "foreground" => {
                foreground = Some(parse_hex_rgb(value)?);
            }
            "accent" => {
                accent = Some(parse_hex_rgb(value)?);
            }
            _ => {}
        }
    }
    Some(ThemeColors {
        background: background?,
        foreground: foreground?,
        accent: accent?,
    })
}

/// Format XRGB8888 bytes as six lowercase RGB hex digits (without `#`).
#[inline(never)]
pub fn xrgb_bytes_to_hex(color: [u8; 4]) -> String {
    format!("{:02x}{:02x}{:02x}", color[2], color[1], color[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"
mode = "dark"

# comment
accent = "#7aa2f7"
background = "#1a1b26"
foreground = "#a9b1d6"
red = "#f7768e"
"##;

    #[test]
    fn parses_required_keys_and_ignores_comments_and_unknown_keys() {
        let colors = parse_omarchy_colors(SAMPLE).expect("theme");
        assert_eq!(colors.background, [0x1a, 0x1b, 0x26]);
        assert_eq!(colors.foreground, [0xa9, 0xb1, 0xd6]);
        assert_eq!(colors.accent, [0x7a, 0xa2, 0xf7]);
        assert_eq!(
            rgb_to_xrgb_bytes(colors.background),
            [0x26, 0x1b, 0x1a, 0xFF]
        );
        assert_eq!(
            xrgb_bytes_to_hex(rgb_to_xrgb_bytes(colors.background)),
            "1a1b26"
        );
    }

    #[test]
    fn rejects_missing_or_malformed_values() {
        assert_eq!(parse_omarchy_colors("background = \"#1a1b26\""), None);
        assert_eq!(
            parse_omarchy_colors(
                "background = \"#zzzzzz\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\n"
            ),
            None
        );
        assert_eq!(parse_hex_rgb("#12345"), None);
        assert_eq!(parse_hex_rgb("123456"), None);
        assert_eq!(parse_hex_rgb("#ABCDEF"), Some([0xAB, 0xCD, 0xEF]));
        let oversized = "x".repeat(MAX_THEME_BYTES + 1);
        assert_eq!(parse_omarchy_colors(&oversized), None);
    }
}
