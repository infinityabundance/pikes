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
            if path.ends_with("backend")
                || path.ends_with("compat_adapter")
                || path.ends_with("bin")
                || path.ends_with("cli")
            {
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
fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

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
    let renderer_sloc = production_sloc(
        &fs::read_to_string(manifest.join("src/backend/software.rs")).expect("read software"),
    ) + production_sloc(
        &fs::read_to_string(manifest.join("src/backend/worker.rs")).expect("read worker"),
    );
    // D109-D112: the shared surface hierarchy is trusted production code and
    // the pure geometry module stays free of unsafe code; both are measured in
    // the authority total rather than excluded.
    for required in [
        "src/core/surface.rs",
        "src/session/surface.rs",
        "src/session/selection.rs",
    ] {
        assert!(
            per_file.contains_key(required),
            "surface hierarchy source {required} must be counted in production SLOC"
        );
    }
    let pure_geometry = fs::read_to_string(manifest.join("src/core/surface.rs"))
        .expect("read core surface geometry");
    assert!(
        pure_geometry.contains("#![deny(unsafe_code)]"),
        "core surface geometry must remain pure and unsafe-free"
    );
    let renderer_budget = budget(&map, "RENDERER_SLOC_BUDGET");
    println!("architecture_budget: renderer_sloc={renderer_sloc} budget={renderer_budget}");
    assert!(
        renderer_sloc <= renderer_budget,
        "renderer/worker SLOC {renderer_sloc} exceeds budget {renderer_budget}"
    );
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
fn external_lua_adapter_is_separate_and_bounded() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let map = budgets();
    let protocol = fs::read_to_string(manifest.join("src/compat_adapter/protocol.rs"))
        .expect("read adapter protocol");
    let bin = fs::read_to_string(manifest.join("src/bin/pikes-compat-lua.rs"))
        .expect("read adapter binary");
    let shim =
        fs::read_to_string(manifest.join("src/compat_adapter/hl_shim.lua")).expect("read Lua shim");
    assert!(
        protocol.contains("pub fn translate"),
        "adapter protocol module present"
    );
    assert!(
        bin.contains("pikes-compat-lua"),
        "adapter binary target present"
    );
    assert!(
        shim.contains("function hl.bind"),
        "Lua recording shim present"
    );
    // Match lab/budget.sh: sum production SLOC over every .rs source under
    // src/compat_adapter/** and src/bin/** (external Lua + Hyprland adapters).
    let mut adapter_files = Vec::new();
    for subdir in ["src/compat_adapter", "src/bin"] {
        collect_rust_files(&manifest.join(subdir), &mut adapter_files);
    }
    adapter_files.sort();
    assert!(
        !adapter_files.is_empty(),
        "expected external adapter Rust sources"
    );
    let adapter_sloc: usize = adapter_files
        .iter()
        .map(|file| {
            production_sloc(&fs::read_to_string(file).expect("read external adapter source"))
        })
        .sum();
    let adapter_budget = budget(&map, "ADAPTER_RUST_SLOC_BUDGET");
    println!("architecture_budget: adapter_rust_sloc={adapter_sloc} budget={adapter_budget}");
    assert!(
        adapter_sloc <= adapter_budget,
        "external adapter Rust SLOC {adapter_sloc} exceeds budget {adapter_budget}"
    );
    let mut files = Vec::new();
    collect_production_rust(&manifest.join("src"), &mut files);
    let trusted_sloc: usize = files
        .iter()
        .map(|file| production_sloc(&fs::read_to_string(file).expect("read production source")))
        .sum();
    let renderer_sloc = production_sloc(
        &fs::read_to_string(manifest.join("src/backend/software.rs")).expect("read software"),
    ) + production_sloc(
        &fs::read_to_string(manifest.join("src/backend/worker.rs")).expect("read worker"),
    );
    let nested_presenter_sloc = if manifest.join("src/backend/nested_worker.rs").is_file() {
        production_sloc(
            &fs::read_to_string(manifest.join("src/backend/nested_worker.rs"))
                .expect("read nested presenter"),
        )
    } else {
        0
    };
    let mut client_files = Vec::new();
    collect_rust_files(&manifest.join("src/cli"), &mut client_files);
    client_files.sort();
    let client_presentation_sloc: usize = client_files
        .iter()
        .map(|file| {
            production_sloc(&fs::read_to_string(file).expect("read client presentation source"))
        })
        .sum();
    let deployment_sloc = trusted_sloc
        + renderer_sloc
        + nested_presenter_sloc
        + adapter_sloc
        + client_presentation_sloc;
    let deployment_budget = budget(&map, "DEPLOYMENT_SLOC_BUDGET");
    println!(
        "architecture_budget: deployment_sloc={deployment_sloc} (authority={trusted_sloc} renderer={renderer_sloc} nested_presenter={nested_presenter_sloc} adapter={adapter_sloc} client_presentation={client_presentation_sloc}) budget={deployment_budget}"
    );
    assert!(
        deployment_sloc <= deployment_budget,
        "complete deployment SLOC {deployment_sloc} exceeds budget {deployment_budget}"
    );
    let shim_lines = shim.lines().count();
    let shim_budget = budget(&map, "ADAPTER_LUA_SHIM_LINES_BUDGET");
    println!("architecture_budget: adapter_lua_shim_lines={shim_lines} budget={shim_budget}");
    assert!(
        shim_lines <= shim_budget,
        "external Lua shim lines {shim_lines} exceed budget {shim_budget}"
    );
    let lib = fs::read_to_string(manifest.join("src/lib.rs")).expect("read lib.rs");
    assert!(
        !lib.contains("compat_adapter") && !lib.contains("compat-lua"),
        "authority library must not link the external compatibility adapter"
    );
    let lock = fs::read_to_string(manifest.join("Cargo.lock")).expect("read Cargo.lock");
    for crate_name in ["mlua", "rlua", "lua-src"] {
        assert!(
            !lock.contains(&format!("name = \"{crate_name}\"")),
            "no Lua interpreter crate may be linked into the authority: {crate_name}"
        );
    }
    for rel in [
        "src/session/adapter_ipc.rs",
        "src/core/bindings.rs",
        "src/session/mod.rs",
        "src/main.rs",
    ] {
        let source = fs::read_to_string(manifest.join(rel)).expect("read authority source");
        for token in ["pikes-compat-lua", "hl_shim", "mlua", "rlua"] {
            assert!(
                !source.contains(token),
                "authority source {rel} must not reference external Lua adapter token {token:?}"
            );
        }
    }
}

#[test]
fn external_hyprland_adapter_is_separate_and_bounded() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let bin = fs::read_to_string(manifest.join("src/bin/pikes-compat-hypr.rs"))
        .expect("read Hyprland adapter binary");
    let module = fs::read_to_string(manifest.join("src/compat_adapter/hypr_ipc.rs"))
        .expect("read Hyprland adapter module");
    let state = fs::read_to_string(manifest.join("src/compat_adapter/state.rs"))
        .expect("read shared adapter state module");
    let hyprctl = fs::read_to_string(manifest.join("src/compat_adapter/hyprctl.rs"))
        .expect("read hyprctl shim module");
    assert!(
        bin.contains("pikes-compat-hypr"),
        "Hyprland adapter binary target present"
    );
    assert!(
        bin.contains("#[path = \"../compat_adapter/hypr_ipc.rs\"]"),
        "Hyprland adapter must include the standalone pure module by path"
    );
    assert!(
        bin.contains("#[path = \"../compat_adapter/hyprctl.rs\"]"),
        "Hyprland adapter must include the standalone pure hyprctl module by path"
    );
    for needle in [
        "pub fn parse_dispatch",
        "pub fn diff_events",
        "pub fn monitors_json",
        "pub fn workspaces_json",
        "pub fn clients_json",
    ] {
        assert!(
            module.contains(needle),
            "Hyprland adapter module must own {needle:?}"
        );
    }
    assert!(
        state.contains("pub fn parse_state_response"),
        "shared adapter state module must own parse_state_response"
    );
    for needle in [
        "pub fn parse_args",
        "pub fn batch_json",
        "pub fn devices_json",
        "pub fn bounded_text",
    ] {
        assert!(
            hyprctl.contains(needle),
            "hyprctl shim module must own {needle:?}"
        );
    }
    for (name, source) in [
        ("hypr binary", &bin),
        ("hypr module", &module),
        ("hyprctl module", &hyprctl),
    ] {
        for token in [
            "pikes::",
            "Command::new",
            "std::process::Command",
            "mlua",
            "hl_shim",
            "pikes-compat-lua",
        ] {
            assert!(
                !source.contains(token),
                "{name} must stay standalone without token {token:?}"
            );
        }
    }
    for (name, source) in [("hypr protocol", &module), ("hyprctl shim", &hyprctl)] {
        for token in [
            "std::fs",
            "std::net",
            "std::process",
            "std::env",
            "std::io",
            "std::thread",
            "std::os::unix::net",
            "UnixStream",
            "UnixListener",
        ] {
            assert!(
                !source.contains(token),
                "pure {name} module must not contain I/O token {token:?}"
            );
        }
    }
    let lib = fs::read_to_string(manifest.join("src/lib.rs")).expect("read lib.rs");
    for token in ["compat_adapter", "hypr_ipc", "pikes-compat-hypr"] {
        assert!(
            !lib.contains(token),
            "authority library must not reference external Hyprland adapter token {token:?}"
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
    // Six operations plus the explicit authorized capture and target-bound
    // input agent primitives are frozen; capabilities must not advertise
    // delegated agent identity.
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
            "rollback",
            "capture",
            "input"
        ],
        "control-plane operations are frozen at six plus capture and input"
    );
    assert_eq!(pikes::core::control::ACTIONS.len(), 8);
    assert_eq!(pikes::core::control::ACTIONS[0].name, "layout.move_window");
    assert!(pikes::core::control::ACTIONS[0].requires_window_id);
    assert_eq!(pikes::core::control::ACTIONS[0].target_workspace_max, 10);
    let close = pikes::core::control::ACTIONS
        .iter()
        .find(|action| action.name == "window.close")
        .expect("window.close action");
    assert!(!close.reversible);
    assert!(pikes::core::control::ACTIONS[0].reversible);
    for op in pikes::core::control::OPERATIONS {
        assert_eq!(
            op.requires_expected_session,
            op.name == "apply" || op.name == "rollback" || op.name == "input",
            "session binding required for apply/rollback/input"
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
            "worker_confirmed",
            "parent_acknowledged",
            "parent_presentation_confirmed",
            "physical_presentation_confirmed"
        ]
    );
    let physical_available = pikes::core::control::PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE;
    if physical_available {
        panic!("software headless/nested lab has no physical presentation evidence");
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
        "explicit_trusted_controller_exe_capabilities_capture_and_input"
    );
    assert!(pikes::core::control_presentation::PERMISSIONS
        .contains(&"local_same_uid_private_socket_cli_trust_only"));
    assert!(pikes::core::control_presentation::PERMISSIONS
        .contains(&"no_delegated_or_scoped_agent_permissions"));
    assert!(pikes::core::control_presentation::UNSUPPORTED.contains(&"delegated_agent_permissions"));
    assert!(pikes::core::control_presentation::UNSUPPORTED.contains(&"scoped_agent_permissions"));
    assert!(pikes::core::control_presentation::UNSUPPORTED
        .contains(&"physical_presentation_confirmed_unavailable_software_nested_guest"));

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

#[test]
fn replaceable_nested_presenter_is_separate_and_bounded() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let map = budgets();
    let cargo = fs::read_to_string(manifest.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        cargo.contains("nested-presenter = [\"dep:wayland-client\"]"),
        "nested-presenter must be feature-gated on the already-pinned wayland-client"
    );
    assert!(
        cargo.contains("nested-court = [\"nested-presenter\", \"seat-court\"]"),
        "nested-court must build on nested-presenter and seat-court"
    );
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    assert!(
        backend_mod.contains("#[cfg(feature = \"nested-presenter\")]\npub mod nested_worker;"),
        "nested_worker must live under src/backend behind nested-presenter"
    );
    assert!(
        backend_mod.contains("#[cfg(feature = \"nested-court\")]\npub mod nested_court;"),
        "nested_court must be gated behind nested-court"
    );
    assert!(
        backend_mod.contains("#[cfg(feature = \"nested-court\")]\npub mod nested_input;"),
        "nested_input must be gated behind nested-court"
    );
    let nested_path = manifest.join("src/backend/nested_worker.rs");
    assert!(
        nested_path.is_file(),
        "nested presenter worker source missing"
    );
    let nested_sloc =
        production_sloc(&fs::read_to_string(&nested_path).expect("read nested presenter worker"));
    let nested_budget = budget(&map, "NESTED_PRESENTER_SLOC_BUDGET");
    println!("architecture_budget: nested_presenter_sloc={nested_sloc} budget={nested_budget}");
    assert!(
        nested_sloc <= nested_budget,
        "nested presenter SLOC {nested_sloc} exceeds budget {nested_budget}"
    );
    // Authority owners stay neutral: no parent Wayland client logic in the
    // authority/core/input IPC files; only worker dispatch in main.rs and the
    // feature-gated backend module may reference the nested presenter.
    for rel in [
        "src/core/presenter.rs",
        "src/core/journal.rs",
        "src/session/mod.rs",
        "src/session/input_source.rs",
        "src/ipc.rs",
        "src/output.rs",
    ] {
        let source = fs::read_to_string(manifest.join(rel)).expect("read authority source");
        for token in [
            "nested_worker",
            "NestedPresenter",
            "WAYLAND_DISPLAY",
            "wayland_client",
            "wl_display",
        ] {
            assert!(
                !source.contains(token),
                "authority source {rel} must not contain parent Wayland/nested presenter token {token:?}"
            );
        }
    }
    let main_source = fs::read_to_string(manifest.join("src/main.rs")).expect("read main.rs");
    for token in [
        "WAYLAND_DISPLAY",
        "wayland_client",
        "wl_display",
        "NestedPresenter",
    ] {
        assert!(
            !main_source.contains(token),
            "main.rs must stay authority-neutral without parent Wayland token {token:?}"
        );
    }
    let input_source =
        fs::read_to_string(manifest.join("src/session/input_source.rs")).expect("read");
    assert!(
        input_source.contains("PresenterMode::Nested"),
        "session authority must carry only the neutral nested presenter mode"
    );
}

#[test]
fn client_presentation_is_separate_and_bounded() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let map = budgets();
    for required in [
        "src/cli/mod.rs",
        "src/cli/style.rs",
        "src/cli/status.rs",
        "src/cli/wait.rs",
        "src/cli/events.rs",
        "src/cli/watch.rs",
        "src/cli/help.rs",
        "src/cli/completions.rs",
        "src/cli/session.rs",
    ] {
        assert!(
            manifest.join(required).is_file(),
            "client presentation source {required} missing"
        );
    }
    let mut client_files = Vec::new();
    collect_rust_files(&manifest.join("src/cli"), &mut client_files);
    client_files.sort();
    assert!(
        !client_files.is_empty(),
        "expected client presentation Rust sources"
    );
    let mut client_sloc = 0usize;
    for file in &client_files {
        let source = fs::read_to_string(file).expect("read client presentation source");
        let rel = file
            .strip_prefix(&manifest)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        assert!(
            !source.contains("unsafe"),
            "client presentation source {rel} must not contain the word unsafe"
        );
        let cfg_test_count = source
            .lines()
            .filter(|line| line.trim_start().starts_with("#[cfg(test)]"))
            .count();
        assert!(
            cfg_test_count <= 1,
            "{rel} has {cfg_test_count} inline #[cfg(test)] blocks; the SLOC rule assumes at most one at the end"
        );
        client_sloc += production_sloc(&source);
    }
    let client_budget = budget(&map, "CLIENT_PRESENTATION_SLOC_BUDGET");
    println!("architecture_budget: client_presentation_sloc={client_sloc} budget={client_budget}");
    assert!(
        client_sloc <= client_budget,
        "client presentation SLOC {client_sloc} exceeds budget {client_budget}"
    );
    let main = fs::read_to_string(manifest.join("src/main.rs")).expect("read main.rs");
    assert!(
        main.contains("mod cli;"),
        "main.rs must declare the binary-only cli presentation module"
    );
    assert!(
        main.contains("\"status\" => match cli::run_command") && main.contains("cli::run_command"),
        "main.rs must dispatch pikes status through cli::run_command"
    );
    assert!(
        main.contains("\"wait\" | \"watch\" => match cli::run_command"),
        "main.rs must dispatch pikes wait/watch through cli::run_command"
    );
    let lib = fs::read_to_string(manifest.join("src/lib.rs")).expect("read lib.rs");
    assert!(
        !lib.contains("mod cli") && !lib.contains("cli::"),
        "authority library must not reference the client presentation module"
    );
    let mut production_files = Vec::new();
    collect_production_rust(&manifest.join("src"), &mut production_files);
    for file in &production_files {
        let rel = file
            .strip_prefix(&manifest)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        assert!(
            !rel.starts_with("src/cli/"),
            "trusted production accounting must exclude client presentation source {rel}"
        );
    }
}
