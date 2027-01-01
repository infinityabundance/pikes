//! Shared bounded hexadecimal helpers for authority-side protocol parsing and
//! status/label rendering. Pure byte arithmetic, no allocations beyond the
//! caller-requested decoded vector or output string.

use std::fmt::Write as _;

/// Decode one lowercase/uppercase hexadecimal nibble.
pub(crate) fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Decode complete byte pairs; callers validate length/evenness first.
pub(crate) fn decode_pairs(raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(raw.len() / 2);
    for pair in raw.as_chunks::<2>().0 {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Some(out)
}

/// Decode a non-empty, even-length, bounded hexadecimal string.
pub(crate) fn decode_bounded(value: &str, max_bytes: usize) -> Option<Vec<u8>> {
    if value.is_empty()
        || !value.len().is_multiple_of(2)
        || value.len() > max_bytes.saturating_mul(2)
    {
        return None;
    }
    decode_pairs(value.as_bytes())
}

/// Append lowercase hex bytes of `value` to `out`.
pub(crate) fn encode_into(out: &mut String, value: &str) {
    for byte in value.as_bytes() {
        let _ = write!(out, "{byte:02x}");
    }
}

/// Lowercase hex for `value`, or `-` for the empty bounded-field sentinel.
pub(crate) fn encode(value: &str) -> String {
    if value.is_empty() {
        return "-".to_string();
    }
    let mut out = String::with_capacity(value.len() * 2);
    encode_into(&mut out, value);
    out
}
