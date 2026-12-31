//! Source-boundary checks for the authority/pure-core split.
//!
//! The session authority and pure core must never depend on renderer, DRM, EGL,
//! GBM or seat types. The compile-only accelerated seam probe must live under
//! `src/backend` and stay behind the non-default `accelerated-seam` feature.

use std::fs;
use std::path::{Path, PathBuf};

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

fn assert_no_forbidden_tokens(path: &Path) {
    let source =
        fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let lower = source.to_ascii_lowercase();
    let forbidden = [
        "glesrenderer",
        "glestexture",
        "drmdevice",
        "drmsurface",
        "drmcompositor",
        "exportframebuffer",
        "render_frame",
        "libseat",
        "backend_drm",
        "backend_gbm",
        "backend_egl",
        "renderer_gl",
        "gbmdevice",
        "gbmallocator",
        "gbmbuffer",
        "egl",
        "gbm",
        "drm::",
        "gbm::",
        "evdev",
        "uinput",
        "libinput",
        "libudev",
        "udev",
        "seatd",
        "logind",
    ];
    for token in forbidden {
        assert!(
            !lower.contains(token),
            "{} must not reference renderer/DRM token {token:?}",
            path.display()
        );
    }
}

/// Production authority paths must never block on worker/process completion.
/// Non-blocking `try_wait`/SIGKILL/event-loop polling is required; blocking
/// `Child::wait`, `waitpid`, thread sleeps or blocking process-status/output
/// helpers are forbidden in the authority event loop and pure core.
#[test]
fn authority_has_no_blocking_process_wait_or_sleep() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let forbidden = [
        ".wait()",
        "waitpid",
        "thread::sleep",
        "sleep(",
        ".output()",
        ".status()",
    ];
    let mut files = Vec::new();
    for rel in ["src/core", "src/session"] {
        collect_rust_files(&manifest.join(rel), &mut files);
    }
    for rel in ["src/ipc.rs", "src/output.rs", "src/ctl.rs"] {
        files.push(manifest.join(rel));
    }
    assert!(!files.is_empty(), "expected authority sources");
    for file in files {
        let source = fs::read_to_string(&file).expect("read authority source");
        for (index, line) in source.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            let code = match line.find("//") {
                Some(cut) => &line[..cut],
                None => line,
            };
            for token in forbidden {
                assert!(
                    !code.contains(token),
                    "{}:{}: production authority must not contain blocking token {token:?}",
                    file.display(),
                    index + 1
                );
            }
        }
    }
}

#[test]
fn authority_modules_reference_no_renderer_or_drm_types() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for rel in ["src/core", "src/session"] {
        let dir = manifest.join(rel);
        let mut files = Vec::new();
        collect_rust_files(&dir, &mut files);
        assert!(
            !files.is_empty(),
            "expected sources under {}",
            dir.display()
        );
        for file in files {
            assert_no_forbidden_tokens(&file);
        }
    }
    for rel in ["src/ipc.rs", "src/output.rs", "src/ctl.rs"] {
        assert_no_forbidden_tokens(&manifest.join(rel));
    }
}

#[test]
fn omarchy_adapter_is_production_neutral_and_executes_nothing() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let path = manifest.join("src/omarchy.rs");
    assert_no_forbidden_tokens(&path);
    let source = fs::read_to_string(&path).expect("read src/omarchy.rs");
    for token in ["Command::new", "std::process", "unsafe", "sh -c"] {
        assert!(
            !source.contains(token),
            "src/omarchy.rs must stay a typed control-socket adapter without {token:?}"
        );
    }
}

#[test]
fn accelerated_probe_is_cfg_gated_and_only_under_backend() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    assert!(
        backend_mod.contains("#[cfg(feature = \"accelerated-seam\")]\npub mod accelerated_probe;"),
        "accelerated_probe must be gated behind the accelerated-seam feature"
    );
    assert!(
        manifest.join("src/backend/accelerated_probe.rs").is_file(),
        "probe module must live under src/backend"
    );

    let mut all_sources = Vec::new();
    collect_rust_files(&manifest.join("src"), &mut all_sources);
    for file in all_sources {
        let rel = file.strip_prefix(&manifest).unwrap_or(&file);
        if rel == Path::new("src/backend/mod.rs") {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        assert!(
            !source.contains("accelerated_probe"),
            "{} must not reference the probe module",
            rel.display()
        );
    }
}

#[test]
fn replaceable_nested_presenter_is_cfg_gated_and_only_under_backend() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    assert!(
        backend_mod.contains("#[cfg(feature = \"nested-presenter\")]\npub mod nested_worker;"),
        "nested_worker must be gated behind the nested-presenter feature"
    );
    assert!(
        manifest.join("src/backend/nested_worker.rs").is_file(),
        "nested presenter worker module must live under src/backend"
    );
    assert!(
        backend_mod.contains("#[cfg(feature = \"nested-court\")]\npub mod nested_court;"),
        "nested_court fixture must be gated behind nested-court"
    );
    assert!(
        backend_mod.contains("#[cfg(feature = \"nested-court\")]\npub mod nested_input;"),
        "nested_input fixture must be gated behind nested-court"
    );
    let mut all_sources = Vec::new();
    collect_rust_files(&manifest.join("src"), &mut all_sources);
    for file in all_sources {
        let rel = file.strip_prefix(&manifest).unwrap_or(&file);
        if rel == Path::new("src/backend/mod.rs")
            || rel == Path::new("src/backend/nested_worker.rs")
            || rel == Path::new("src/backend/nested_court.rs")
            || rel == Path::new("src/backend/nested_input.rs")
            || rel == Path::new("src/main.rs")
        {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        for token in ["nested_worker", "nested_court", "nested_input"] {
            assert!(
                !source.contains(token),
                "{} must not reference nested presenter/court module {token:?}",
                rel.display()
            );
        }
    }
    // Authority/core/session/input IPC must not carry parent Wayland client
    // tokens; the nested presenter worker alone owns parent Wayland client I/O.
    // The one bounded exception is `src/session/exec.rs`, which only sets the
    // child launch environment variable for session-owned applications and
    // never links or uses Wayland client I/O.
    for rel in ["src/core", "src/session"] {
        let mut files = Vec::new();
        collect_rust_files(&manifest.join(rel), &mut files);
        for file in files {
            let source = fs::read_to_string(&file).expect("read authority source");
            for token in ["wayland_client", "wl_display"] {
                assert!(
                    !source.contains(token),
                    "{} must not contain parent Wayland client token {token:?}",
                    file.display()
                );
            }
            if file.strip_prefix(&manifest).unwrap_or(&file) != Path::new("src/session/exec.rs") {
                assert!(
                    !source.contains("WAYLAND_DISPLAY"),
                    "{} must not contain parent Wayland client token \"WAYLAND_DISPLAY\"",
                    file.display()
                );
            }
        }
    }
    for rel in ["src/ipc.rs", "src/output.rs", "src/ctl.rs"] {
        let source = fs::read_to_string(manifest.join(rel)).expect("read authority source");
        for token in ["wayland_client", "WAYLAND_DISPLAY", "wl_display"] {
            assert!(
                !source.contains(token),
                "{rel} must not contain parent Wayland client token {token:?}"
            );
        }
    }
}

#[test]
fn accelerated_gl_worker_is_cfg_gated_and_only_under_backend() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    assert!(
        backend_mod.contains("#[cfg(feature = \"accelerated-gl\")]\npub mod gles_worker;"),
        "gles_worker must be gated behind the accelerated-gl feature"
    );
    assert!(
        manifest.join("src/backend/gles_worker.rs").is_file(),
        "GL worker module must live under src/backend"
    );

    let mut all_sources = Vec::new();
    collect_rust_files(&manifest.join("src"), &mut all_sources);
    for file in all_sources {
        let rel = file.strip_prefix(&manifest).unwrap_or(&file);
        if rel == Path::new("src/backend/mod.rs")
            || rel == Path::new("src/backend/gles_worker.rs")
            || rel == Path::new("src/main.rs")
        {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        assert!(
            !source.contains("gles_worker"),
            "{} must not reference the GL worker module",
            rel.display()
        );
    }
}

#[test]
fn drm_probe_is_cfg_gated_and_only_under_backend() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    assert!(
        backend_mod.contains("#[cfg(feature = \"drm-court\")]\npub mod drm_probe;"),
        "drm_probe must be gated behind the drm-court feature"
    );
    assert!(
        manifest.join("src/backend/drm_probe.rs").is_file(),
        "DRM probe module must live under src/backend"
    );
    let cargo = fs::read_to_string(manifest.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        cargo.contains("drm-court = [\"dep:libc\"]"),
        "drm-court must be a non-default feature exposing only the optional libc dependency"
    );

    let mut all_sources = Vec::new();
    collect_rust_files(&manifest.join("src"), &mut all_sources);
    for file in all_sources {
        let rel = file.strip_prefix(&manifest).unwrap_or(&file);
        if rel == Path::new("src/backend/mod.rs")
            || rel == Path::new("src/backend/drm_probe.rs")
            || rel == Path::new("src/backend/drm_court.rs")
            || rel == Path::new("src/backend/drm_court_worker.rs")
            || rel == Path::new("src/backend/drm_smithay_seam.rs")
            || rel == Path::new("src/backend/drm_session_court.rs")
            || rel == Path::new("src/backend/drm_session_worker.rs")
            || rel == Path::new("src/backend/drm_session_oracle.rs")
            || rel == Path::new("src/backend/drm_session_client.rs")
            || rel == Path::new("src/backend/drm_session_keeper.rs")
            || rel == Path::new("src/backend/drm_wb_crash.rs")
            || rel == Path::new("src/main.rs")
        {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        assert!(
            !source.contains("drm_probe"),
            "{} must not reference the DRM probe module",
            rel.display()
        );
    }
}

#[test]
fn drm_court_modules_are_cfg_gated_and_only_under_backend() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    for module in ["drm_court", "drm_court_worker"] {
        assert!(
            backend_mod.contains(&format!(
                "#[cfg(feature = \"drm-court\")]\npub mod {module};"
            )),
            "{module} must be gated behind the drm-court feature"
        );
        assert!(
            manifest.join(format!("src/backend/{module}.rs")).is_file(),
            "{module} must live under src/backend"
        );
    }
    let cargo = fs::read_to_string(manifest.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        cargo.contains("drm-court = [\"dep:libc\"]"),
        "drm-court must remain non-default and expose only optional libc"
    );
    let mut all_sources = Vec::new();
    collect_rust_files(&manifest.join("src"), &mut all_sources);
    for file in all_sources {
        let rel = file.strip_prefix(&manifest).unwrap_or(&file);
        if rel == Path::new("src/backend/mod.rs")
            || rel == Path::new("src/backend/drm_court.rs")
            || rel == Path::new("src/backend/drm_court_worker.rs")
            || rel == Path::new("src/backend/drm_smithay_seam.rs")
            || rel == Path::new("src/backend/drm_session_court.rs")
            || rel == Path::new("src/backend/drm_session_worker.rs")
            || rel == Path::new("src/backend/drm_session_oracle.rs")
            || rel == Path::new("src/backend/drm_session_client.rs")
            || rel == Path::new("src/backend/drm_session_keeper.rs")
            || rel == Path::new("src/backend/drm_wb_crash.rs")
            || rel == Path::new("src/main.rs")
        {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        assert!(
            !source.contains("drm_court"),
            "{} must not reference the DRM court modules",
            rel.display()
        );
    }
}

#[test]
fn drm_smithay_seam_is_cfg_gated_and_only_under_backend() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    assert!(
        backend_mod.contains("#[cfg(feature = \"drm-smithay-seam\")]\npub mod drm_smithay_seam;"),
        "drm_smithay_seam must be gated behind the drm-smithay-seam feature"
    );
    assert!(
        manifest.join("src/backend/drm_smithay_seam.rs").is_file(),
        "Smithay seam module must live under src/backend"
    );
    let cargo = fs::read_to_string(manifest.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        cargo.contains("drm-smithay-seam = [\"accelerated-seam\", \"drm-court\", \"dep:libc\"]"),
        "drm-smithay-seam must stay non-default and depend only on existing features/libc"
    );
    let mut all_sources = Vec::new();
    collect_rust_files(&manifest.join("src"), &mut all_sources);
    for file in all_sources {
        let rel = file.strip_prefix(&manifest).unwrap_or(&file);
        if rel == Path::new("src/backend/mod.rs")
            || rel == Path::new("src/backend/drm_smithay_seam.rs")
            || rel == Path::new("src/main.rs")
        {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        assert!(
            !source.contains("drm_smithay_seam"),
            "{} must not reference the Smithay seam module",
            rel.display()
        );
    }
}

#[test]
fn egl_probe_is_cfg_gated_and_only_under_backend() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    assert!(
        backend_mod.contains("#[cfg(feature = \"accelerated-gl\")]\npub mod egl_probe;"),
        "egl_probe must be gated behind the accelerated-gl feature"
    );
    assert!(
        manifest.join("src/backend/egl_probe.rs").is_file(),
        "EGL probe module must live under src/backend"
    );

    let mut all_sources = Vec::new();
    collect_rust_files(&manifest.join("src"), &mut all_sources);
    for file in all_sources {
        let rel = file.strip_prefix(&manifest).unwrap_or(&file);
        if rel == Path::new("src/backend/mod.rs")
            || rel == Path::new("src/backend/egl_probe.rs")
            || rel == Path::new("src/main.rs")
        {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        assert!(
            !source.contains("egl_probe"),
            "{} must not reference the EGL probe module",
            rel.display()
        );
    }
}

#[test]
fn drm_session_court_modules_are_cfg_gated_and_only_under_backend() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    for module in [
        "drm_session_court",
        "drm_session_worker",
        "drm_session_oracle",
        "drm_session_client",
        "drm_session_keeper",
        "drm_wb_crash",
    ] {
        assert!(
            backend_mod.contains(&format!(
                "#[cfg(feature = \"drm-session-court\")]\npub mod {module};"
            )),
            "{module} must be gated behind the drm-session-court feature"
        );
        assert!(
            manifest.join(format!("src/backend/{module}.rs")).is_file(),
            "{module} must live under src/backend"
        );
    }
    let cargo = fs::read_to_string(manifest.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        cargo.contains("drm-session-court = [\"drm-court\", \"dep:libc\", \"dep:wayland-client\"]"),
        "drm-session-court must stay non-default and depend only on existing features/libc/wayland-client"
    );
    let mut all_sources = Vec::new();
    collect_rust_files(&manifest.join("src"), &mut all_sources);
    for file in all_sources {
        let rel = file.strip_prefix(&manifest).unwrap_or(&file);
        if rel == Path::new("src/backend/mod.rs")
            || rel == Path::new("src/backend/drm_session_court.rs")
            || rel == Path::new("src/backend/drm_session_worker.rs")
            || rel == Path::new("src/backend/drm_session_oracle.rs")
            || rel == Path::new("src/backend/drm_session_client.rs")
            || rel == Path::new("src/backend/drm_session_keeper.rs")
            || rel == Path::new("src/backend/drm_wb_crash.rs")
            || rel == Path::new("src/main.rs")
        {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        for module in [
            "drm_session_court",
            "drm_session_worker",
            "drm_session_oracle",
            "drm_session_client",
            "drm_session_keeper",
            "drm_wb_crash",
        ] {
            assert!(
                !source.contains(module),
                "{} must not reference {module}",
                rel.display()
            );
        }
    }
}

#[test]
fn seat_court_modules_are_cfg_gated_and_only_under_backend() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let backend_mod =
        fs::read_to_string(manifest.join("src/backend/mod.rs")).expect("read src/backend/mod.rs");
    for module in ["seat_broker", "seat_client", "seat_court"] {
        assert!(
            backend_mod.contains(&format!(
                "#[cfg(feature = \"seat-court\")]\npub mod {module};"
            )),
            "{module} must be gated behind the seat-court feature"
        );
        assert!(
            manifest.join(format!("src/backend/{module}.rs")).is_file(),
            "{module} must live under src/backend"
        );
    }
    let cargo = fs::read_to_string(manifest.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        cargo.contains("seat-court = [\"drm-session-court\", \"lock-fixture\"]"),
        "seat-court must stay non-default and depend only on existing guest/lock features"
    );
    let mut all_sources = Vec::new();
    collect_rust_files(&manifest.join("src"), &mut all_sources);
    for file in all_sources {
        let rel = file.strip_prefix(&manifest).unwrap_or(&file);
        if rel == Path::new("src/backend/mod.rs")
            || rel == Path::new("src/backend/seat_broker.rs")
            || rel == Path::new("src/backend/seat_client.rs")
            || rel == Path::new("src/backend/seat_court.rs")
            || rel == Path::new("src/backend/nested_court.rs")
            || rel == Path::new("src/backend/nested_input.rs")
            || rel == Path::new("src/main.rs")
        {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        for module in ["seat_broker", "seat_client", "seat_court"] {
            assert!(
                !source.contains(module),
                "{} must not reference {module}",
                rel.display()
            );
        }
    }
}

#[test]
fn lab_hooks_are_feature_gated_and_absent_from_production_dispatch() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(manifest.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        cargo.contains("default = []"),
        "lab-hooks must stay non-default"
    );
    assert!(
        cargo.contains("lab-hooks = []"),
        "lab-hooks feature must exist"
    );

    let session_mod =
        fs::read_to_string(manifest.join("src/session/mod.rs")).expect("read session/mod.rs");
    assert!(
        session_mod.contains("#[cfg(feature = \"lab-hooks\")]\nmod hooks;"),
        "session hooks module must be cfg-gated behind lab-hooks"
    );
    assert!(
        session_mod.contains("#[cfg(feature = \"lab-hooks\")]\npub use hooks::{"),
        "hook types must be cfg-gated behind lab-hooks"
    );
    assert!(
        manifest.join("src/session/hooks.rs").is_file(),
        "hook implementation must live in the gated hooks module"
    );

    let control =
        fs::read_to_string(manifest.join("src/session/control.rs")).expect("read control.rs");
    assert!(
        control.contains("#[cfg(feature = \"lab-hooks\")]\n        if let Some(response) = self.execute_hook_control"),
        "production control dispatch must only call hooks behind cfg(lab-hooks)"
    );
    assert!(
        control.contains("Some(\"diagnose\") =>") && control.contains("self.diagnose_text()"),
        "read-only diagnose must remain unconditional production control dispatch"
    );
    assert!(
        control.contains("command == \"control\"") && control.contains("execute_control_request"),
        "canonical control protocol must remain unconditional production dispatch"
    );
    assert!(
        manifest.join("src/core/control.rs").is_file()
            && manifest.join("src/session/control_plane.rs").is_file(),
        "canonical control plane definitions/handler must be production modules"
    );
    let hook_literals = [
        "synthetic-key",
        "synthetic-modifiers",
        "synthetic-pointer",
        "arm-fault",
        "arm-output-fault",
        "release-fault",
        "test-presenter-fail",
        "test-quarantine-hold",
        "restore_pause",
        "recv_pause",
        "before_completion",
    ];
    for file in [
        "src/session/mod.rs",
        "src/session/control.rs",
        "src/session/control_plane.rs",
        "src/session/status.rs",
        "src/session/input_source.rs",
    ] {
        let source = fs::read_to_string(manifest.join(file)).expect("read production source");
        for literal in hook_literals {
            assert!(
                !source.contains(literal),
                "{file} must not contain lab hook literal {literal:?} in production code"
            );
        }
    }

    let main = fs::read_to_string(manifest.join("src/main.rs")).expect("read main.rs");
    for flag in [
        "--worker-fault",
        "--fault-output-rotate",
        "--test-quarantine-hold",
        "--test-presenter-fail",
        "--test-presenter-failure-budget",
        "--test-session-exit-after-status",
        "--fault",
        "--fault-marker",
    ] {
        let needle = format!("#[cfg(feature = \"lab-hooks\")]\n            \"{flag}\"");
        let needle_simple = format!("#[cfg(feature = \"lab-hooks\")]\n        \"{flag}\"");
        assert!(
            main.contains(&needle) || main.contains(&needle_simple),
            "CLI hook flag {flag} must be cfg-gated"
        );
    }
    assert!(
        main.contains("#[cfg(feature = \"lab-hooks\")]\n        \"input-source-probe\""),
        "test probe subcommand must be cfg-gated"
    );
    assert!(
        main.contains("\"diagnose\" => match run_diagnose_command(&rest)")
            && main.contains("fn run_diagnose_command"),
        "read-only diagnose CLI mode must remain unconditional production dispatch"
    );
    assert!(
        main.contains(
            "\"capabilities\" | \"inspect\" | \"events\" | \"validate\" | \"apply\" | \"rollback\" | \"capture\"\n        | \"input\" =>"
        ) && main.contains("control_cli::run_command"),
        "six-operation plus capture control CLI must remain unconditional production dispatch"
    );

    let worker =
        fs::read_to_string(manifest.join("src/backend/worker.rs")).expect("read worker.rs");
    assert!(
        worker.contains("#[cfg(not(feature = \"lab-hooks\"))]\npub(crate) struct FaultState;"),
        "worker fault state must compile out without lab-hooks"
    );
    for name in [
        "FAULT_RECV_PAUSE",
        "FAULT_RESTORE_PAUSE",
        "FAULT_BEFORE_COMPLETION_PAUSE",
        "FAULT_EXIT_START",
    ] {
        assert!(
            worker.contains(&format!(
                "#[cfg(feature = \"lab-hooks\")]\npub const {name}"
            )),
            "worker fault constant {name} must be cfg-gated"
        );
    }
}

#[test]
fn authority_modularization_budget_is_bounded() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let session_mod = manifest.join("src/session/mod.rs");
    let lines = fs::read_to_string(&session_mod)
        .expect("read session/mod.rs")
        .lines()
        .count();
    assert!(
        lines <= 7000,
        "src/session/mod.rs must stay orchestration-focused (got {lines} lines; budget 7000)"
    );
    for module in [
        "control.rs",
        "status.rs",
        "input_source.rs",
        "lock_auth.rs",
        "trust.rs",
        "in_process.rs",
        "snapshot.rs",
        "hooks.rs",
        "wayland.rs",
    ] {
        assert!(
            manifest.join("src/session").join(module).is_file(),
            "extracted session module {module} must exist"
        );
    }
    // Pure deterministic core stays dependency-free of renderer/process/types.
    let presenter =
        fs::read_to_string(manifest.join("src/core/presenter.rs")).expect("read core/presenter.rs");
    assert!(presenter.contains("FALLBACK_MAX_FAILURES_IN_WINDOW"));
    assert!(presenter.contains("FALLBACK_FAILURE_RING_CAPACITY"));
    assert!(
        !presenter.contains("Vec<u64>")
            && !presenter.contains("Instant")
            && !presenter.contains("std::time"),
        "presenter failure-rate budget must stay fixed-ring/clock-free"
    );
}

#[test]
fn session_supervisor_policy_is_pure_and_process_separate() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let policy = fs::read_to_string(manifest.join("src/core/session_supervisor.rs"))
        .expect("read core/session_supervisor.rs");
    for needle in [
        "DEGRADED_AFTER_MISSES",
        "FALLBACK_MAX_ATTEMPTS",
        "RECEIPT_CAPACITY",
        "AuthoritativeLockState",
        "HealthState",
        "AuthReason",
        "SupervisorDecision",
        "AdmissionState",
        "SpawnFailed",
        "spawn_failed",
        "admission_pre_admission",
        "admission_ambiguous",
    ] {
        assert!(
            policy.contains(needle),
            "supervisor policy missing bounded contract element {needle}"
        );
    }
    for forbidden in [
        "Instant",
        "std::time",
        "Vec<",
        "std::process",
        "Command",
        "unsafe {",
        "thread::sleep",
        ".wait()",
        ".status()",
    ] {
        assert!(
            !policy.contains(forbidden),
            "pure supervisor policy must stay clock/process/IO-free: {forbidden}"
        );
    }
    let supervisor =
        fs::read_to_string(manifest.join("src/supervisor.rs")).expect("read src/supervisor.rs");
    for needle in [
        "env_clear()",
        "{runtime-dir}",
        "EXIT_AUTH_REQUIRED",
        "freshly-authenticated-startup",
        "process_group(0)",
        "kill_process_group",
        "try_wait()",
        "is_stale_compositor_env",
        "WAYLAND_DISPLAY",
        "create_launch_dir",
        "on_authority_spawn_failed",
        "PIKES_ADMISSION_GATE_DIR",
        "process_group_members_in",
        "PgidScan::Unknown",
        "pre_admission",
    ] {
        assert!(
            supervisor.contains(needle),
            "supervisor IO glue missing expected bounded behavior {needle:?}"
        );
    }
    for forbidden in [
        "crate::session",
        "wayland_server",
        "smithay",
        "sh -c",
        "unsafe {",
        "XDG_RUNTIME_DIR/pikes",
    ] {
        assert!(
            !supervisor.contains(forbidden),
            "supervisor must stay a separate process with no authority protocol linkage: {forbidden}"
        );
    }
    let main = fs::read_to_string(manifest.join("src/main.rs")).expect("read main.rs");
    assert!(main.contains("\"session-supervisor\""));
    assert!(main.contains("\"pikes-session\""));
}
