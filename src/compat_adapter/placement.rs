//! Closed launch-placement option wire spec shared by the external
//! compatibility adapters. Canonical text is comma-separated `key=value` items
//! (<=192 bytes, unique keys, any order):
//! `float=0|1`, `nofocus=0|1`, `size=<W>x<H>` (1..=16384) and
//! `ws=slot:<1..=10>:<0|1>` or `ws=special:<lowercase-name-hex>:<0|1>`.
//! The authority independently validates every field; this module keeps both
//! adapters on one canonical encoder/validator.

use std::fmt::Write as _;

pub const MAX_PLACEMENT_SPEC_BYTES: usize = 192;
const MAX_SIZE: u32 = 16384;
const MAX_WORKSPACE_SLOTS: u32 = 10;
const MAX_SPECIAL_NAME_BYTES: usize = 32;

fn parse_decimal(value: &str, max: u32) -> Option<u32> {
    if value.is_empty()
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let parsed: u32 = value.parse().ok()?;
    (1..=max).contains(&parsed).then_some(parsed)
}

fn valid_special_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SPECIAL_NAME_BYTES
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn decode_special_hex(hex: &str) -> Option<String> {
    if hex.is_empty()
        || !hex.len().is_multiple_of(2)
        || hex.len() > MAX_SPECIAL_NAME_BYTES * 2
        || !hex
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for pair in hex.as_bytes().as_chunks::<2>().0 {
        let nibble = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        bytes.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    let name = String::from_utf8(bytes).ok()?;
    valid_special_name(&name).then_some(name)
}

fn valid_workspace_value(value: &str) -> bool {
    let mut parts = value.split(':');
    let (Some(kind), Some(raw), Some(flag), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    if !matches!(flag, "0" | "1") {
        return false;
    }
    match kind {
        "slot" => parse_decimal(raw, MAX_WORKSPACE_SLOTS).is_some(),
        "special" => decode_special_hex(raw).is_some(),
        _ => false,
    }
}

/// Validate one canonical placement spec string independently on either side
/// of the adapter boundary.
pub fn validate_spec(spec: &str) -> Result<(), &'static str> {
    if spec.is_empty() || spec.len() > MAX_PLACEMENT_SPEC_BYTES {
        return Err("invalid placement spec");
    }
    let mut seen = [false; 4];
    for item in spec.split(',') {
        let (key, value) = item.split_once('=').ok_or("invalid placement spec")?;
        let slot = match key {
            "float" => 0,
            "nofocus" => 1,
            "size" => 2,
            "ws" => 3,
            _ => return Err("invalid placement spec"),
        };
        if seen[slot] {
            return Err("invalid placement spec");
        }
        seen[slot] = true;
        let valid = match key {
            "float" | "nofocus" => matches!(value, "0" | "1"),
            "size" => value.split_once('x').is_some_and(|(width, height)| {
                parse_decimal(width, MAX_SIZE).is_some()
                    && parse_decimal(height, MAX_SIZE).is_some()
            }),
            _ => valid_workspace_value(value),
        };
        if !valid {
            return Err("invalid placement spec");
        }
    }
    Ok(())
}

/// Parse a Hyprland exec_cmd `workspace` string (`"N"`, `"special:<name>"` or
/// either followed by the exact `" silent"` suffix) into the canonical `ws=`
/// spec item. Returns `None` for anything outside the closed placement subset.
pub fn workspace_item(text: &str) -> Option<String> {
    let (base, silent) = match text.strip_suffix(" silent") {
        Some(base) => (base, 1),
        None => (text, 0),
    };
    if let Some(name) = base.strip_prefix("special:") {
        if !valid_special_name(name) {
            return None;
        }
        let mut hex = String::with_capacity(name.len() * 2);
        for byte in name.bytes() {
            let _ = write!(hex, "{byte:02x}");
        }
        return Some(format!("ws=special:{hex}:{silent}"));
    }
    let slot = parse_decimal(base, MAX_WORKSPACE_SLOTS)?;
    Some(format!("ws=slot:{slot}:{silent}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_item_and_spec_validation_are_bounded() {
        assert_eq!(workspace_item("2").as_deref(), Some("ws=slot:2:0"));
        assert_eq!(workspace_item("10 silent").as_deref(), Some("ws=slot:10:1"));
        assert_eq!(
            workspace_item("special:qconsole").as_deref(),
            Some("ws=special:71636f6e736f6c65:0")
        );
        assert_eq!(
            workspace_item("special:A-b_1 silent").as_deref(),
            Some("ws=special:412d625f31:1")
        );
        for bad in [
            "0",
            "11",
            "02",
            "2 ",
            "2 silent extra",
            "special:",
            "special:bad name",
            "special:slash/name",
        ] {
            assert_eq!(workspace_item(bad), None, "{bad:?}");
        }
        for good in [
            "float=1",
            "nofocus=0",
            "size=1280x800",
            "size=1x16384",
            "ws=slot:1:0",
            "ws=slot:10:1",
            "ws=special:71636f6e736f6c65:0",
            "ws=slot:2:1,float=0,nofocus=1,size=10x20",
        ] {
            assert_eq!(validate_spec(good), Ok(()), "{good:?}");
        }
        let too_long = format!("float=1,{}", "x".repeat(200));
        for bad in [
            "",
            "float=1,float=0",
            "float=2",
            "nofocus=true",
            "size=0x10",
            "size=16385x10",
            "size=01x10",
            "opacity=1",
            "ws=slot:0:0",
            "ws=slot:11:0",
            "ws=slot:01:0",
            "ws=slot:1:2",
            "ws=special:zz:0",
            "ws=special:2f:0",
            "ws=special:41:0,",
            "float=1,",
            &too_long,
        ] {
            assert!(validate_spec(bad).is_err(), "{bad:?}");
        }
    }
}
