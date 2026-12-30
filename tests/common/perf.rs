//! Pure helpers for the Performance Atlas deployment baseline court (D217).
//!
//! These parsers/aggregators are syscall-free so they can be exercised by the
//! default test suite without a session, container or privileged /proc access.
//! Process sampling and bounded harnesses live in `tests/perf_baseline.rs`.
#![allow(dead_code)]

use std::collections::BTreeMap;

/// Byte count of the headless output publication header (see `src/output.rs`).
pub const OUTPUT_HEADER_BYTES: u64 = 64;

/// Resident-memory accounting from `/proc/<pid>/smaps_rollup` in KiB.
///
/// `pss_kib` is proportional set size, `rss_kib` resident set size and
/// `uss_kib` unique set size (`Private_Clean + Private_Dirty`). Shared and
/// private components are reported separately so totals are auditable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SmapsRollup {
    pub pss_kib: u64,
    pub rss_kib: u64,
    pub uss_kib: u64,
    pub shared_kib: u64,
    pub private_kib: u64,
}

/// Parse the bounded fields consumed from `/proc/<pid>/smaps_rollup`.
///
/// Missing or non-numeric required fields are errors rather than zero: a
/// measurement court must never silently substitute invented memory values.
pub fn parse_smaps_rollup(text: &str) -> Result<SmapsRollup, String> {
    let mut fields: BTreeMap<&str, u64> = BTreeMap::new();
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if !matches!(
            name,
            "Pss" | "Rss" | "Shared_Clean" | "Shared_Dirty" | "Private_Clean" | "Private_Dirty"
        ) {
            continue;
        }
        let value = rest
            .split_whitespace()
            .next()
            .ok_or_else(|| format!("missing smaps_rollup value for {name}"))?;
        let kib = value
            .parse::<u64>()
            .map_err(|_| format!("invalid smaps_rollup {name} value {value:?}"))?;
        fields.insert(name, kib);
    }
    let get = |key: &str| -> Result<u64, String> {
        fields
            .get(key)
            .copied()
            .ok_or_else(|| format!("missing smaps_rollup field {key}"))
    };
    let rss_kib = get("Rss")?;
    let pss_kib = get("Pss")?;
    let shared_kib = get("Shared_Clean")?.saturating_add(get("Shared_Dirty")?);
    let private_kib = get("Private_Clean")?.saturating_add(get("Private_Dirty")?);
    Ok(SmapsRollup {
        pss_kib,
        rss_kib,
        uss_kib: private_kib,
        shared_kib,
        private_kib,
    })
}

/// Sum rollup accounting across processes/roles without overflow.
pub fn total_smaps(rollups: &[SmapsRollup]) -> SmapsRollup {
    let mut total = SmapsRollup::default();
    for rollup in rollups {
        total.pss_kib = total.pss_kib.saturating_add(rollup.pss_kib);
        total.rss_kib = total.rss_kib.saturating_add(rollup.rss_kib);
        total.uss_kib = total.uss_kib.saturating_add(rollup.uss_kib);
        total.shared_kib = total.shared_kib.saturating_add(rollup.shared_kib);
        total.private_kib = total.private_kib.saturating_add(rollup.private_kib);
    }
    total
}

/// Decode a NUL-separated `/proc/<pid>/cmdline` into arguments.
pub fn decode_cmdline(raw: &[u8]) -> Vec<String> {
    raw.split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect()
}

/// True when any decoded command-line argument contains `needle`.
pub fn cmdline_args_contain(raw: &[u8], needle: &str) -> bool {
    decode_cmdline(raw)
        .iter()
        .any(|argument| argument.contains(needle))
}

/// Parse parent pid from `/proc/<pid>/stat`, tolerating `)` in the comm field.
pub fn parse_proc_stat_ppid(text: &str) -> Option<u32> {
    let close = text.rfind(')')?;
    text[close + 1..].split_whitespace().nth(1)?.parse().ok()
}

/// Parse total user+system CPU ticks (utime+stime) from `/proc/<pid>/stat`.
pub fn parse_proc_stat_cpu_ticks(text: &str) -> Option<u64> {
    let close = text.rfind(')')?;
    let fields: Vec<&str> = text[close + 1..].split_whitespace().collect();
    let utime = fields.get(11)?.parse::<u64>().ok()?;
    let stime = fields.get(12)?.parse::<u64>().ok()?;
    Some(utime.saturating_add(stime))
}

/// Parse runtime nanoseconds (first schedstat field) for a task.
pub fn parse_schedstat_runtime_ns(text: &str) -> Option<u64> {
    text.split_whitespace().next()?.parse().ok()
}

/// Parse voluntary and non-voluntary context switches from `/proc/<pid>/status`
/// or `/proc/<pid>/task/<tid>/status`.
pub fn parse_ctxt_switches(text: &str) -> (u64, u64) {
    let mut voluntary = 0u64;
    let mut nonvoluntary = 0u64;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("voluntary_ctxt_switches:") {
            voluntary = rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("nonvoluntary_ctxt_switches:") {
            nonvoluntary = rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
        }
    }
    (voluntary, nonvoluntary)
}

/// Nearest-rank timing summary in microseconds. Empty input yields zeros.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimingStats {
    pub samples: usize,
    pub median_us: f64,
    pub p95_us: f64,
    pub p99_us: f64,
    pub worst_us: f64,
}

pub fn summarize_ns(samples_ns: &[u64]) -> TimingStats {
    if samples_ns.is_empty() {
        return TimingStats::default();
    }
    let mut sorted = samples_ns.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let percentile_us = |p: usize| -> f64 {
        let rank = (n * p).div_ceil(100).max(1).min(n);
        sorted[rank - 1] as f64 / 1000.0
    };
    TimingStats {
        samples: n,
        median_us: percentile_us(50),
        p95_us: percentile_us(95),
        p99_us: percentile_us(99),
        worst_us: sorted[n - 1] as f64 / 1000.0,
    }
}

/// Observable partial-damage vs full-frame pixel-traffic baseline.
///
/// `damage_pixels` is the worker's recomposed damage rectangle area reported by
/// `worker_composed_pixels`. The software output path still publishes the full
/// composed framebuffer (`write_output_frame` -> `FrameWriterState::write_frame`),
/// so the full-frame bytes are derived from the fixed output geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelTrafficBaseline {
    pub damage_pixels: u64,
    pub damage_bytes: u64,
    pub snapshot_bytes_copied: u64,
    pub full_frame_pixels: u64,
    pub full_frame_pixel_bytes: u64,
    pub full_frame_write_bytes: u64,
}

pub fn pixel_traffic_baseline(
    damage_pixels: u64,
    snapshot_bytes_copied: u64,
    width: u32,
    height: u32,
) -> Result<PixelTrafficBaseline, String> {
    let full_frame_pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| "output geometry overflow".to_string())?;
    let full_frame_pixel_bytes = full_frame_pixels
        .checked_mul(4)
        .ok_or_else(|| "output pixel byte overflow".to_string())?;
    let full_frame_write_bytes = full_frame_pixel_bytes
        .checked_add(OUTPUT_HEADER_BYTES)
        .ok_or_else(|| "output header byte overflow".to_string())?;
    let damage_bytes = damage_pixels
        .checked_mul(4)
        .ok_or_else(|| "damage byte overflow".to_string())?;
    Ok(PixelTrafficBaseline {
        damage_pixels,
        damage_bytes,
        snapshot_bytes_copied,
        full_frame_pixels,
        full_frame_pixel_bytes,
        full_frame_write_bytes,
    })
}

/// Ratio of the full-frame pixel payload to the recomposed damage rectangle.
pub fn pixel_traffic_ratio(baseline: &PixelTrafficBaseline) -> f64 {
    if baseline.damage_bytes == 0 {
        0.0
    } else {
        baseline.full_frame_pixel_bytes as f64 / baseline.damage_bytes as f64
    }
}

/// Validate and render one key=value summary line.
pub fn key_value_line(key: &str, value: &str) -> Result<String, String> {
    if key.is_empty()
        || key
            .bytes()
            .any(|byte| byte == b'=' || byte.is_ascii_whitespace())
    {
        return Err(format!("invalid summary key {key:?}"));
    }
    if value.contains('\n') || value.contains('\r') {
        return Err(format!("invalid summary value newline for key {key:?}"));
    }
    Ok(format!("{key}={value}\n"))
}

/// Render ordered key=value lines for the machine-readable artifact.
pub fn render_summary(lines: &[(String, String)]) -> Result<String, String> {
    let mut out = String::new();
    for (key, value) in lines {
        out.push_str(&key_value_line(key, value)?);
    }
    Ok(out)
}

/// Render the standard timing statistic fields for one metric.
pub fn timing_fields(prefix: &str, stats: TimingStats) -> Vec<(String, String)> {
    vec![
        (
            format!("timing_{prefix}_samples"),
            stats.samples.to_string(),
        ),
        (
            format!("timing_{prefix}_median_us"),
            format!("{:.1}", stats.median_us),
        ),
        (
            format!("timing_{prefix}_p95_us"),
            format!("{:.1}", stats.p95_us),
        ),
        (
            format!("timing_{prefix}_p99_us"),
            format!("{:.1}", stats.p99_us),
        ),
        (
            format!("timing_{prefix}_worst_us"),
            format!("{:.1}", stats.worst_us),
        ),
    ]
}
