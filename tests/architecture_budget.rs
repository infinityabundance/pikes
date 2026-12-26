//! Permanent source/dependency/protocol regression budgets (D67).
//!
//! These checks run in the default test suite inside the bounded lab. They are
//! architecture regression gates, not performance-correctness guarantees.
//! Release binary size, ready RSS, idle CPU, allocation and control-plane
//! interference gates live in `./lab/run budget` / `./lab/run footprint` /
//! `tests/bench.rs` and consume the same `lab/budgets.env` values.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn budgets() -> BTreeMap<String, u64> {
    let text = include_str!("../lab/budgets.env");
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if let Ok(parsed) = value.trim().parse::<u64>() {
            out.insert(key.trim().to_string(), parsed);
        }
    }
    out
}

fn budget(map: &BTreeMap<String, u64>, key: &str) -> usize {
    map.get(key)
        .copied()
        .unwrap_or_else(|| panic!("lab/budgets.env missing budget {key}")) as usize
}

fn collect_production_rust(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            if path.ends_with("backend") {
                continue;
            }
            collect_production_rust(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && !path.ends_with("lock_fixture.rs")
        {
            out.push(path);
        }
    }
}

/// Non-empty, non-comment physical lines before the first inline `#[cfg(test)]`
/// module. This is the documented trusted-production size metric.
fn production_sloc(source: &str) -> usize {
    let mut count = 0;
    for line in source.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[cfg(test)]") {
            break;
        }
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("/*") {
            continue;
        }
        count += 1;
    }
    count
}

#[test]
fn production_source_size_budgets_hold() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let map = budgets();
    let mut files = Vec::new();
    collect_production_rust(&manifest.join("src"), &mut files);
    files.sort();
    assert!(!files.is_empty(), "expected production Rust sources");
    let mut per_file = BTreeMap::new();
    let mut total = 0usize;
    for file in &files {
        let source = fs::read_to_string(file).expect("read production source");
        let cfg_test_count = source
            .lines()
            .filter(|line| line.trim_start().starts_with("#[cfg(test)]"))
            .count();
        assert!(
            cfg_test_count <= 1,
            "{} has {cfg_test_count} inline #[cfg(test)] blocks; the SLOC rule assumes at most one at the end",
            file.display()
        );
        let sloc = production_sloc(&source);
        let rel = file
            .strip_prefix(&manifest)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        total += sloc;
        per_file.insert(rel, sloc);
    }
    let mut ranked: Vec<(&String, &usize)> = per_file.iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    println!(
        "architecture_budget: production files={} total_sloc={total}",
        files.len()
    );
    for (path, sloc) in ranked.iter().take(12) {
        println!("architecture_budget: top path={path} sloc={sloc}");
    }
    let total_budget = budget(&map, "SOURCE_TOTAL_SLOC_BUDGET");
    assert!(
        total <= total_budget,
        "trusted production source SLOC {total} exceeds budget {total_budget}"
    );
    let module_budget = budget(&map, "SOURCE_MAX_MODULE_SLOC_BUDGET");
    for (path, sloc) in &ranked {
        assert!(
            **sloc <= module_budget,
            "production module {path} SLOC {sloc} exceeds per-module budget {module_budget}"
        );
    }
    let session_mod = fs::read_to_string(manifest.join("src/session/mod.rs")).expect("session mod");
    let session_raw = session_mod.lines().count();
    let session_raw_budget = budget(&map, "SOURCE_SESSION_MOD_MAX_RAW_LINES_BUDGET");
    println!(
        "architecture_budget: src/session/mod.rs raw_lines={session_raw} budget={session_raw_budget}"
    );
    assert!(
        session_raw <= session_raw_budget,
        "src/session/mod.rs raw lines {session_raw} exceeds budget {session_raw_budget}"
    );
    for (path, key) in [
        ("src/core/control.rs", "SOURCE_CONTROL_SLOC_BUDGET"),
        (
            "src/core/control_presentation.rs",
            "SOURCE_CONTROL_PRESENTATION_SLOC_BUDGET",
        ),
        (
            "src/session/control_plane.rs",
            "SOURCE_CONTROL_PLANE_SLOC_BUDGET",
        ),
        ("src/control_cli.rs", "SOURCE_CONTROL_CLI_SLOC_BUDGET"),
    ] {
        let sloc = *per_file
            .get(path)
            .unwrap_or_else(|| panic!("missing {path}"));
        let limit = budget(&map, key);
        println!("architecture_budget: {path} sloc={sloc} budget={limit}");
        assert!(
            sloc <= limit,
            "{path} SLOC {sloc} exceeds budget {limit} ({key})"
        );
    }
}

#[test]
fn dependency_and_protocol_freeze_budgets_hold() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let map = budgets();
    let lock = fs::read_to_string(manifest.join("Cargo.lock")).expect("read Cargo.lock");
    let packages = lock
        .lines()
        .filter(|line| line.trim() == "[[package]]")
        .count();
    let package_budget = budget(&map, "LOCK_PACKAGE_BUDGET");
    println!("architecture_budget: lock_packages={packages} budget={package_budget}");
    assert!(
        packages <= package_budget,
        "Cargo.lock package count {packages} exceeds budget {package_budget}"
    );
    // Exact six operations and one reversible action are frozen; capabilities
    // must not advertise delegated/scoped agent permissions.
    let ops: Vec<&str> = pikes::core::control::OPERATIONS
        .iter()
        .map(|op| op.name)
        .collect();
    assert_eq!(
        ops,
        vec![
            "capabilities",
            "inspect",
            "events",
            "validate",
            "apply",
            "rollback"
        ],
        "control-plane operations are frozen at six"
    );
    assert_eq!(pikes::core::control::ACTIONS.len(), 1);
    assert_eq!(pikes::core::control::ACTIONS[0].name, "layout.move_window");
    assert!(pikes::core::control::ACTIONS[0].requires_window_id);
    for op in pikes::core::control::OPERATIONS {
        assert_eq!(
            op.requires_expected_session,
            op.name == "apply" || op.name == "rollback",
            "session binding required for apply/rollback only"
        );
    }
    let levels: Vec<&str> = pikes::core::control::ConfirmationLevel::ALL
        .iter()
        .map(|level| level.label())
        .collect();
    assert_eq!(
        levels,
        vec![
            "accepted",
            "presented_worker_confirmed",
            "scanout_kernel_confirmed"
        ]
    );
    let kernel_available = pikes::core::control::KERNEL_SCANOUT_EVIDENCE_AVAILABLE;
    if kernel_available {
        panic!("software headless lab has no kernel scanout evidence");
    }
    assert_eq!(
        pikes::core::control_presentation::AUTHORIZATION_MODEL,
        "local_same_uid_private_socket_cli_trust_only"
    );
    assert_eq!(
        pikes::core::control_presentation::AUTHORIZATION_DELEGATED,
        "none_not_implemented"
    );
    assert_eq!(
        pikes::core::control_presentation::AUTHORIZATION_SCOPED,
        "none_not_implemented"
    );
    assert!(pikes::core::control_presentation::PERMISSIONS
        .contains(&"local_same_uid_private_socket_cli_trust_only"));
    assert!(pikes::core::control_presentation::PERMISSIONS
        .contains(&"no_delegated_or_scoped_agent_permissions"));
    assert!(pikes::core::control_presentation::UNSUPPORTED.contains(&"delegated_agent_permissions"));
    assert!(pikes::core::control_presentation::UNSUPPORTED.contains(&"scoped_agent_permissions"));
    assert!(pikes::core::control_presentation::UNSUPPORTED
        .contains(&"scanout_kernel_confirmed_software_headless"));

    // Presentation/documentation extraction boundary: prose descriptions and
    // capabilities rendering live outside the typed authority validation
    // module; only capabilities/CLI reference the presentation module.
    let core = fs::read_to_string(manifest.join("src/core/control.rs")).expect("read control");
    let presentation = fs::read_to_string(manifest.join("src/core/control_presentation.rs"))
        .expect("read presentation");
    let handler =
        fs::read_to_string(manifest.join("src/session/control_plane.rs")).expect("read handler");
    for needle in [
        "pub fn render_capabilities",
        "OPERATION_DESCRIPTIONS",
        "ACTION_DESCRIPTIONS",
        "CONFIRMATION_INFOS",
        "AUTHORIZATION_NOTE",
        "self-describing protocol, schemas",
    ] {
        assert!(
            !core.contains(needle),
            "typed protocol core must not contain presentation element {needle:?}"
        );
        assert!(
            presentation.contains(needle),
            "presentation module must own {needle:?}"
        );
    }
    for needle in [
        "parse_request_json",
        "SchemaBuilder",
        "simulate_action",
        "pub const OPERATIONS",
    ] {
        assert!(
            core.contains(needle),
            "typed protocol validation/semantics must stay in core: {needle}"
        );
    }
    assert_eq!(
        handler.matches("render_capabilities").count(),
        2,
        "authority handler may reference the presentation renderer only for capabilities"
    );
    assert!(
        !handler.contains("confirmation_level name=") && !handler.contains("authorization model="),
        "human-facing formatting must stay out of the authority handler"
    );
}
