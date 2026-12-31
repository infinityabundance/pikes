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
/// `client_damage_pixels` is the client-supplied damaged area mapped into
/// output coordinates; `damage_pixels` (composed damage) is the worker's real
/// recomposed area reported by `worker_composed_pixels`. The software output
/// path still publishes the full composed framebuffer (`write_output_frame` ->
/// `FrameWriterState::write_frame`), so the full-frame bytes are derived from
/// the fixed output geometry (D230 output publication remains open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelTrafficBaseline {
    pub client_damage_pixels: u64,
    pub client_damage_bytes: u64,
    pub damage_pixels: u64,
    pub damage_bytes: u64,
    pub snapshot_bytes_copied: u64,
    pub full_frame_pixels: u64,
    pub full_frame_pixel_bytes: u64,
    pub full_frame_write_bytes: u64,
}

pub fn pixel_traffic_baseline(
    client_damage_pixels: u64,
    composed_damage_pixels: u64,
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
    let client_damage_bytes = client_damage_pixels
        .checked_mul(4)
        .ok_or_else(|| "client damage byte overflow".to_string())?;
    let damage_bytes = composed_damage_pixels
        .checked_mul(4)
        .ok_or_else(|| "damage byte overflow".to_string())?;
    Ok(PixelTrafficBaseline {
        client_damage_pixels,
        client_damage_bytes,
        damage_pixels: composed_damage_pixels,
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

/// Ratio of composed damage pixels to client-damaged pixels (1.0 = no
/// composition amplification). Zero client damage yields 0.0.
pub fn composition_amplification(baseline: &PixelTrafficBaseline) -> f64 {
    if baseline.client_damage_pixels == 0 {
        0.0
    } else {
        baseline.damage_pixels as f64 / baseline.client_damage_pixels as f64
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

// ---------------------------------------------------------------------------
// Dynamic deployment process discovery, classification and boundaries (D219).
// ---------------------------------------------------------------------------

/// Minimal `/proc` process record used by pure descendant discovery and
/// classification. The harness fills this from `/proc/<pid>/stat` (ppid) and
/// `/proc/<pid>/cmdline`; tests use synthetic fixtures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessRecord {
    pub pid: u32,
    pub ppid: u32,
    pub cmdline: Vec<String>,
}

/// Known deployment root processes spawned and owned by the court harness.
/// Every descendant is discovered dynamically from `/proc` ppid links; the
/// harness test process itself and unrelated host/container processes are not
/// roots and are never attributed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeploymentRoots {
    pub authority: u32,
    pub lua_adapter: u32,
    pub hypr_adapter: u32,
    pub client_gtk: u32,
    pub client_foot: u32,
}

/// Three reporting boundaries: trusted authority core, complete compositor,
/// and compositor + application workload. Quickshell/Omarchy services are not
/// launched by the perf-baseline court, so the workload boundary is explicitly
/// named for what it measures rather than a complete desktop claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeploymentBoundary {
    Authority,
    CompleteCompositor,
    CompositorAndApplicationWorkload,
}

pub const BOUNDARY_AUTHORITY_KEY: &str = "authority_boundary";
pub const BOUNDARY_COMPLETE_COMPOSITOR_KEY: &str = "complete_compositor_boundary";
pub const BOUNDARY_COMPOSITOR_APPLICATION_KEY: &str = "compositor_application_workload_boundary";
pub const BOUNDARY_COMPOSITOR_APPLICATION_SCOPE: &str =
    "compositor + application workload (Quickshell/Omarchy services not launched)";
pub const CONSERVATIVE_AGGREGATION_LABEL: &str =
    "conservative_aggregate_of_independently_observed_per_role_maxima_not_simultaneous_deployment_peak";
pub const SINGLE_PASS_AGGREGATION_LABEL: &str =
    "one_bounded_pass_all_live_pids_sequential_reads_not_atomic_snapshot";

pub fn boundary_key(boundary: DeploymentBoundary) -> &'static str {
    match boundary {
        DeploymentBoundary::Authority => BOUNDARY_AUTHORITY_KEY,
        DeploymentBoundary::CompleteCompositor => BOUNDARY_COMPLETE_COMPOSITOR_KEY,
        DeploymentBoundary::CompositorAndApplicationWorkload => BOUNDARY_COMPOSITOR_APPLICATION_KEY,
    }
}

pub fn boundary_human_label(boundary: DeploymentBoundary) -> &'static str {
    match boundary {
        DeploymentBoundary::Authority => "AUTHORITY boundary",
        DeploymentBoundary::CompleteCompositor => "COMPLETE COMPOSITOR boundary",
        DeploymentBoundary::CompositorAndApplicationWorkload => "COMPOSITOR + APPLICATION WORKLOAD",
    }
}

pub const ROLE_AUTHORITY: &str = "authority";
pub const ROLE_AUTHORITY_HELPER: &str = "authority_helper";
pub const ROLE_WORKER: &str = "worker";
pub const ROLE_WORKER_HELPER: &str = "worker_helper";
pub const ROLE_LUA_ADAPTER: &str = "lua_adapter";
pub const ROLE_LUA_INTERPRETER: &str = "lua_interpreter";
pub const ROLE_LUA_HELPER: &str = "lua_helper";
pub const ROLE_HYPR_ADAPTER: &str = "hypr_adapter";
pub const ROLE_HYPR_HELPER: &str = "hypr_helper";
pub const ROLE_CLIENT_GTK: &str = "client_gtk";
pub const ROLE_CLIENT_GTK_HELPER: &str = "client_gtk_helper";
pub const ROLE_CLIENT_FOOT: &str = "client_foot";
pub const ROLE_CLIENT_FOOT_PTY: &str = "client_foot_pty";
pub const ROLE_CLIENT_FOOT_HELPER: &str = "client_foot_helper";

/// Stable boundary of a role label. `client_*` roles are workload clients;
/// every other role is compositor infrastructure, and authority plus its
/// direct helper roles form the trusted authority core.
pub fn boundary_for_role(role: &str) -> DeploymentBoundary {
    match role {
        ROLE_AUTHORITY | ROLE_AUTHORITY_HELPER => DeploymentBoundary::Authority,
        role if role.starts_with("client_") => DeploymentBoundary::CompositorAndApplicationWorkload,
        _ => DeploymentBoundary::CompleteCompositor,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassifiedProcess {
    pub pid: u32,
    pub role: &'static str,
    pub boundary: DeploymentBoundary,
}

fn is_worker_cmdline(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "worker")
}

fn is_lua_interpreter_cmdline(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg.contains("hl_shim.lua") || arg == "--serve")
}

fn child_role(parent_role: &'static str, args: &[String]) -> &'static str {
    match parent_role {
        ROLE_AUTHORITY => {
            if is_worker_cmdline(args) {
                ROLE_WORKER
            } else {
                ROLE_AUTHORITY_HELPER
            }
        }
        ROLE_AUTHORITY_HELPER => ROLE_AUTHORITY_HELPER,
        ROLE_WORKER | ROLE_WORKER_HELPER => ROLE_WORKER_HELPER,
        ROLE_LUA_ADAPTER => {
            if is_lua_interpreter_cmdline(args) {
                ROLE_LUA_INTERPRETER
            } else {
                ROLE_LUA_HELPER
            }
        }
        ROLE_LUA_INTERPRETER | ROLE_LUA_HELPER => ROLE_LUA_HELPER,
        ROLE_HYPR_ADAPTER | ROLE_HYPR_HELPER => ROLE_HYPR_HELPER,
        ROLE_CLIENT_GTK | ROLE_CLIENT_GTK_HELPER => ROLE_CLIENT_GTK_HELPER,
        ROLE_CLIENT_FOOT => ROLE_CLIENT_FOOT_PTY,
        ROLE_CLIENT_FOOT_PTY | ROLE_CLIENT_FOOT_HELPER => ROLE_CLIENT_FOOT_HELPER,
        _ => ROLE_AUTHORITY_HELPER,
    }
}

fn walk_deployment_children(
    parent: u32,
    parent_role: &'static str,
    children: &BTreeMap<u32, Vec<u32>>,
    records: &BTreeMap<u32, &ProcessRecord>,
    roots: &BTreeMap<u32, &'static str>,
    visited: &mut BTreeMap<u32, &'static str>,
    out: &mut Vec<ClassifiedProcess>,
) -> Result<(), String> {
    let Some(kids) = children.get(&parent) else {
        return Ok(());
    };
    for &kid in kids {
        if let Some(root_role) = roots.get(&kid) {
            return Err(format!(
                "root process {kid} ({root_role}) is nested under deployment pid {parent}"
            ));
        }
        if let Some(existing) = visited.get(&kid) {
            return Err(format!(
                "process {kid} reached twice as {existing} and another role (cycle or duplicated parent link)"
            ));
        }
        let record = records
            .get(&kid)
            .ok_or_else(|| format!("missing process record for child {kid}"))?;
        let role = child_role(parent_role, &record.cmdline);
        visited.insert(kid, role);
        out.push(ClassifiedProcess {
            pid: kid,
            role,
            boundary: boundary_for_role(role),
        });
        walk_deployment_children(kid, role, children, records, roots, visited, out)?;
    }
    Ok(())
}

/// Discover descendants of the deployment roots from process records and
/// classify every reachable process into a stable role label. Unrelated
/// records (for example the test harness or host processes) are ignored;
/// cycles, duplicate records, missing roots and nested roots are errors rather
/// than silent omissions.
pub fn classify_deployment_processes(
    records: &[ProcessRecord],
    roots: &DeploymentRoots,
) -> Result<Vec<ClassifiedProcess>, String> {
    let root_entries = [
        (ROLE_AUTHORITY, roots.authority),
        (ROLE_LUA_ADAPTER, roots.lua_adapter),
        (ROLE_HYPR_ADAPTER, roots.hypr_adapter),
        (ROLE_CLIENT_GTK, roots.client_gtk),
        (ROLE_CLIENT_FOOT, roots.client_foot),
    ];
    let mut root_by_pid: BTreeMap<u32, &'static str> = BTreeMap::new();
    for (role, pid) in root_entries {
        if pid == 0 {
            return Err(format!("root role {role} has pid 0"));
        }
        if let Some(previous) = root_by_pid.insert(pid, role) {
            return Err(format!(
                "root pid {pid} assigned to both {previous} and {role}"
            ));
        }
    }
    let mut by_pid: BTreeMap<u32, &ProcessRecord> = BTreeMap::new();
    for record in records {
        if record.pid == 0 {
            return Err("process record with pid 0".to_string());
        }
        if by_pid.insert(record.pid, record).is_some() {
            return Err(format!("duplicate process record for pid {}", record.pid));
        }
    }
    for &pid in root_by_pid.keys() {
        if !by_pid.contains_key(&pid) {
            return Err(format!("missing root process record for pid {pid}"));
        }
    }
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for record in records {
        if record.pid == record.ppid {
            continue;
        }
        children.entry(record.ppid).or_default().push(record.pid);
    }
    for kids in children.values_mut() {
        kids.sort_unstable();
        kids.dedup();
    }
    let mut visited: BTreeMap<u32, &'static str> = root_by_pid.clone();
    let mut out: Vec<ClassifiedProcess> = root_by_pid
        .iter()
        .map(|(&pid, &role)| ClassifiedProcess {
            pid,
            role,
            boundary: boundary_for_role(role),
        })
        .collect();
    for (&root_pid, &root_role) in &root_by_pid {
        walk_deployment_children(
            root_pid,
            root_role,
            &children,
            &by_pid,
            &root_by_pid,
            &mut visited,
            &mut out,
        )?;
    }
    out.sort_by_key(|entry| (entry.boundary, entry.role, entry.pid));
    Ok(out)
}

fn add_rollup(target: &mut SmapsRollup, value: SmapsRollup) {
    target.pss_kib = target.pss_kib.saturating_add(value.pss_kib);
    target.rss_kib = target.rss_kib.saturating_add(value.rss_kib);
    target.uss_kib = target.uss_kib.saturating_add(value.uss_kib);
    target.shared_kib = target.shared_kib.saturating_add(value.shared_kib);
    target.private_kib = target.private_kib.saturating_add(value.private_kib);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoundaryTotals {
    pub authority: SmapsRollup,
    pub complete_compositor: SmapsRollup,
    pub compositor_and_application_workload: SmapsRollup,
}

/// Conservative aggregate: take the per-field maximum of each role across all
/// samples independently, then sum the resulting per-role maxima into nested
/// boundaries. Different roles may have reached their maxima in different
/// samples, so this is a conservative aggregate and never a simultaneous
/// deployment peak.
pub fn conservative_role_maxima(
    samples: &[BTreeMap<&'static str, SmapsRollup>],
) -> BTreeMap<&'static str, SmapsRollup> {
    let mut maxima: BTreeMap<&'static str, SmapsRollup> = BTreeMap::new();
    for sample in samples {
        for (&role, rollup) in sample {
            let entry = maxima.entry(role).or_default();
            entry.pss_kib = entry.pss_kib.max(rollup.pss_kib);
            entry.rss_kib = entry.rss_kib.max(rollup.rss_kib);
            entry.uss_kib = entry.uss_kib.max(rollup.uss_kib);
            entry.shared_kib = entry.shared_kib.max(rollup.shared_kib);
            entry.private_kib = entry.private_kib.max(rollup.private_kib);
        }
    }
    maxima
}

/// Sum per-role totals into the three nested reporting boundaries.
/// `authority` is a subset of `complete_compositor`, which is a subset of
/// `compositor_and_application_workload`; summing the same rollups at each
/// boundary preserves that containment and makes the attribution auditable.
/// When called with per-role maxima this produces the conservative aggregate
/// label; when called with one sample's live role sums it produces that single
/// bounded pass's totals.
pub fn boundary_totals(role_totals: &BTreeMap<&'static str, SmapsRollup>) -> BoundaryTotals {
    let mut totals = BoundaryTotals::default();
    for (&role, rollup) in role_totals {
        add_rollup(&mut totals.compositor_and_application_workload, *rollup);
        match boundary_for_role(role) {
            DeploymentBoundary::Authority => {
                add_rollup(&mut totals.authority, *rollup);
                add_rollup(&mut totals.complete_compositor, *rollup);
            }
            DeploymentBoundary::CompleteCompositor => {
                add_rollup(&mut totals.complete_compositor, *rollup);
            }
            DeploymentBoundary::CompositorAndApplicationWorkload => {}
        }
    }
    totals
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeploymentAccounting {
    pub role_totals: BTreeMap<&'static str, SmapsRollup>,
    pub role_pids: BTreeMap<&'static str, Vec<u32>>,
    pub boundaries: BoundaryTotals,
    pub authority_processes: usize,
    pub complete_compositor_processes: usize,
    pub compositor_and_application_workload_processes: usize,
}

/// Aggregate per-process rollups by classified role and boundary. Every
/// classified process must have a rollup; missing/unknown rollups are errors
/// so a measurement court never silently drops deployment memory.
pub fn account_deployment(
    classified: &[ClassifiedProcess],
    rollups: &BTreeMap<u32, SmapsRollup>,
) -> Result<DeploymentAccounting, String> {
    let mut seen = BTreeMap::new();
    let mut role_totals: BTreeMap<&'static str, SmapsRollup> = BTreeMap::new();
    let mut role_pids: BTreeMap<&'static str, Vec<u32>> = BTreeMap::new();
    let mut accounting = DeploymentAccounting::default();
    for process in classified {
        if seen.insert(process.pid, process.role).is_some() {
            return Err(format!("duplicate classified pid {}", process.pid));
        }
        if boundary_for_role(process.role) != process.boundary {
            return Err(format!(
                "classified pid {} role {} has inconsistent boundary {:?}",
                process.pid, process.role, process.boundary
            ));
        }
        let rollup = rollups
            .get(&process.pid)
            .copied()
            .ok_or_else(|| format!("missing memory rollup for pid {}", process.pid))?;
        add_rollup(role_totals.entry(process.role).or_default(), rollup);
        role_pids.entry(process.role).or_default().push(process.pid);
        accounting.compositor_and_application_workload_processes += 1;
        match process.boundary {
            DeploymentBoundary::Authority => {
                accounting.authority_processes += 1;
                accounting.complete_compositor_processes += 1;
            }
            DeploymentBoundary::CompleteCompositor => {
                accounting.complete_compositor_processes += 1;
            }
            DeploymentBoundary::CompositorAndApplicationWorkload => {}
        }
    }
    for pids in role_pids.values_mut() {
        pids.sort_unstable();
    }
    accounting.boundaries = boundary_totals(&role_totals);
    accounting.role_totals = role_totals;
    accounting.role_pids = role_pids;
    Ok(accounting)
}

#[cfg(test)]
mod dynamic_deployment_tests {
    use super::*;

    fn record(pid: u32, ppid: u32, cmdline: &[&str]) -> ProcessRecord {
        ProcessRecord {
            pid,
            ppid,
            cmdline: cmdline.iter().map(|part| part.to_string()).collect(),
        }
    }

    fn roots() -> DeploymentRoots {
        DeploymentRoots {
            authority: 10,
            lua_adapter: 20,
            hypr_adapter: 30,
            client_gtk: 40,
            client_foot: 50,
        }
    }

    fn fixture_records() -> Vec<ProcessRecord> {
        vec![
            record(1, 0, &["/sbin/init"]),
            record(
                10,
                1,
                &[
                    "/usr/bin/pikes",
                    "session",
                    "--runtime-dir",
                    "/lab/run/pikes-test-1",
                ],
            ),
            record(
                11,
                10,
                &["/usr/bin/pikes", "worker", "320x240", "--epoch", "1"],
            ),
            record(12, 11, &["/usr/bin/helper", "--worker-child"]),
            record(
                20,
                1,
                &[
                    "/usr/bin/pikes-compat-lua",
                    "--runtime-dir",
                    "/lab/run/pikes-test-1",
                ],
            ),
            record(
                21,
                20,
                &[
                    "/usr/bin/lua",
                    "/lab/run/compat-lua-20/hl_shim.lua",
                    "config.lua",
                    "result",
                    "--serve",
                ],
            ),
            record(22, 20, &["/bin/sh", "-c", "true"]),
            record(
                30,
                1,
                &[
                    "/usr/bin/pikes-compat-hypr",
                    "--signature",
                    "pikes-perf-baseline",
                ],
            ),
            record(
                40,
                1,
                &["/lab/run/perf-fixtures/gtk", "--log", "/lab/run/gtk.log"],
            ),
            record(
                50,
                1,
                &["/usr/bin/foot", "-D", "/lab/run", "/lab/run/terminal_keys"],
            ),
            record(
                51,
                50,
                &["/lab/run/terminal_keys", "--log", "/lab/run/proof.txt"],
            ),
            // Unrelated host/container processes must never be attributed.
            record(900, 1, &["/bin/sh", "-c", "unrelated"]),
            record(901, 900, &["/usr/bin/unrelated-child"]),
        ]
    }

    fn rollup(pss: u64) -> SmapsRollup {
        SmapsRollup {
            pss_kib: pss,
            rss_kib: pss + 10,
            uss_kib: pss + 5,
            shared_kib: 3,
            private_kib: pss + 5,
        }
    }

    #[test]
    fn discovery_classifies_dynamic_children_and_three_boundaries() {
        let classified =
            classify_deployment_processes(&fixture_records(), &roots()).expect("classify");
        let roles: BTreeMap<u32, &str> = classified
            .iter()
            .map(|entry| (entry.pid, entry.role))
            .collect();
        assert_eq!(roles.get(&10), Some(&ROLE_AUTHORITY));
        assert_eq!(roles.get(&11), Some(&ROLE_WORKER));
        assert_eq!(roles.get(&12), Some(&ROLE_WORKER_HELPER));
        assert_eq!(roles.get(&20), Some(&ROLE_LUA_ADAPTER));
        assert_eq!(roles.get(&21), Some(&ROLE_LUA_INTERPRETER));
        assert_eq!(roles.get(&22), Some(&ROLE_LUA_HELPER));
        assert_eq!(roles.get(&30), Some(&ROLE_HYPR_ADAPTER));
        assert_eq!(roles.get(&40), Some(&ROLE_CLIENT_GTK));
        assert_eq!(roles.get(&50), Some(&ROLE_CLIENT_FOOT));
        assert_eq!(roles.get(&51), Some(&ROLE_CLIENT_FOOT_PTY));
        assert!(!roles.contains_key(&900), "unrelated process attributed");
        assert!(!roles.contains_key(&901), "unrelated child attributed");
        assert!(!roles.contains_key(&1), "init attributed");
        assert_eq!(classified.len(), 10);

        // Deterministic ordering and repeatability.
        let again = classify_deployment_processes(&fixture_records(), &roots()).expect("again");
        assert_eq!(classified, again);

        let mut rollups = BTreeMap::new();
        for (index, entry) in classified.iter().enumerate() {
            rollups.insert(entry.pid, rollup((index as u64 + 1) * 100));
        }
        let accounting = account_deployment(&classified, &rollups).expect("account");
        assert_eq!(accounting.authority_processes, 1);
        // authority + worker + worker_helper + lua_adapter + lua_interpreter
        // + lua_helper + hypr_adapter = 7 compositor processes.
        assert_eq!(accounting.complete_compositor_processes, 7);
        assert_eq!(
            accounting.compositor_and_application_workload_processes,
            classified.len(),
            "compositor + application workload includes workload clients"
        );
        assert_eq!(
            accounting.role_totals.get(ROLE_LUA_INTERPRETER),
            Some(&rollup(500))
        );
        // The lua interpreter pid 21 is classified index 4 -> (4+1)*100 = 500.
        let authority_total = total_smaps(&[rollup(100)]);
        let compositor_expected = total_smaps(&[
            rollup(100),
            rollup(200),
            rollup(300),
            rollup(400),
            rollup(500),
            rollup(600),
            rollup(700),
        ]);
        let workload_expected = total_smaps(
            &(1..=classified.len() as u64)
                .map(|i| rollup(i * 100))
                .collect::<Vec<_>>(),
        );
        assert_eq!(accounting.boundaries.authority, authority_total);
        assert_eq!(
            accounting.boundaries.complete_compositor,
            compositor_expected
        );
        assert_eq!(
            accounting.boundaries.compositor_and_application_workload,
            workload_expected
        );
        assert_eq!(
            accounting.role_pids.get(ROLE_LUA_INTERPRETER),
            Some(&vec![21])
        );
    }

    #[test]
    fn discovery_rejects_duplicate_missing_nested_and_omitted_measurements() {
        let mut duplicate = fixture_records();
        duplicate.push(record(21, 20, &["/usr/bin/lua", "hl_shim.lua", "--serve"]));
        assert!(classify_deployment_processes(&duplicate, &roots()).is_err());

        let mut missing_root = fixture_records();
        missing_root.retain(|entry| entry.pid != 30);
        assert!(classify_deployment_processes(&missing_root, &roots()).is_err());

        let mut nested = fixture_records();
        nested.push(record(60, 10, &["/usr/bin/pikes", "worker"]));
        let nested_roots = DeploymentRoots {
            client_foot: 60,
            ..roots()
        };
        assert!(classify_deployment_processes(&nested, &nested_roots).is_err());

        let classified =
            classify_deployment_processes(&fixture_records(), &roots()).expect("classify");
        let mut incomplete = BTreeMap::new();
        incomplete.insert(10, rollup(100));
        assert!(account_deployment(&classified, &incomplete).is_err());

        let mut duplicated = classified.clone();
        duplicated.push(ClassifiedProcess {
            pid: 10,
            role: ROLE_AUTHORITY,
            boundary: DeploymentBoundary::Authority,
        });
        let rollups: BTreeMap<u32, SmapsRollup> = classified
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.pid, rollup((index as u64 + 1) * 100)))
            .collect();
        assert!(account_deployment(&duplicated, &rollups).is_err());

        let mismatched = vec![ClassifiedProcess {
            pid: 10,
            role: ROLE_AUTHORITY,
            boundary: DeploymentBoundary::CompleteCompositor,
        }];
        assert!(account_deployment(&mismatched, &rollups).is_err());
    }

    #[test]
    fn boundary_labels_and_conservative_maxima_vs_single_pass_are_explicit() {
        assert_eq!(
            boundary_for_role(ROLE_CLIENT_GTK),
            DeploymentBoundary::CompositorAndApplicationWorkload
        );
        assert_eq!(
            boundary_key(DeploymentBoundary::CompositorAndApplicationWorkload),
            "compositor_application_workload_boundary"
        );
        assert_eq!(
            boundary_human_label(DeploymentBoundary::CompositorAndApplicationWorkload),
            "COMPOSITOR + APPLICATION WORKLOAD"
        );
        assert!(BOUNDARY_COMPOSITOR_APPLICATION_SCOPE
            .contains("Quickshell/Omarchy services not launched"));
        assert!(CONSERVATIVE_AGGREGATION_LABEL.contains("not_simultaneous"));
        assert!(SINGLE_PASS_AGGREGATION_LABEL.contains("not_atomic_snapshot"));

        let mut sample_one: BTreeMap<&'static str, SmapsRollup> = BTreeMap::new();
        sample_one.insert(ROLE_AUTHORITY, rollup(100));
        sample_one.insert(ROLE_CLIENT_GTK, rollup(50));
        let mut sample_two: BTreeMap<&'static str, SmapsRollup> = BTreeMap::new();
        sample_two.insert(ROLE_AUTHORITY, rollup(40));
        sample_two.insert(ROLE_CLIENT_GTK, rollup(200));
        let maxima = conservative_role_maxima(&[sample_one.clone(), sample_two.clone()]);
        assert_eq!(maxima[ROLE_AUTHORITY].pss_kib, 100);
        assert_eq!(maxima[ROLE_CLIENT_GTK].pss_kib, 200);
        let aggregate = boundary_totals(&maxima);
        // Conservative aggregate sums independent per-role maxima and can
        // exceed either simultaneous sample total; it is never a peak claim.
        assert_eq!(aggregate.compositor_and_application_workload.pss_kib, 300);
        let single_one = boundary_totals(&sample_one);
        let single_two = boundary_totals(&sample_two);
        assert_eq!(single_one.compositor_and_application_workload.pss_kib, 150);
        assert_eq!(single_two.compositor_and_application_workload.pss_kib, 240);
        assert!(
            aggregate.compositor_and_application_workload.pss_kib
                > single_one.compositor_and_application_workload.pss_kib
        );
        assert!(
            aggregate.compositor_and_application_workload.pss_kib
                > single_two.compositor_and_application_workload.pss_kib
        );
        assert_eq!(aggregate.authority.pss_kib, 100);
        assert_eq!(single_two.authority.pss_kib, 40);
    }
}
