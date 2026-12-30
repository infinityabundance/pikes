//! Built-in client CLI help registry.
//!
//! One closed metadata table drives top-level help, per-command help and the
//! static shell completion scripts so they cannot drift. Help text is plain
//! ASCII/UTF-8 with no ANSI and no environment or filesystem lookup, and it
//! reflects only syntax parsed by this checkout. Runtime-directory selection is
//! documented as explicit, environment, or bounded unambiguous discovery.

use std::fmt::Write as _;
use std::process::ExitCode;

use super::completions;
use super::style::display_text;

const RUNTIME_NOTE: &str = "  --runtime-dir DIR selects a session explicitly; without it, PIKES_RUNTIME_DIR or exactly one unambiguous live private session under $XDG_RUNTIME_DIR/pikes is used (never guessed).";
const SESSION_RUNTIME_NOTE: &str = "  --runtime-dir DIR selects a session runtime explicitly; without it, PIKES_RUNTIME_DIR or a new unique private namespace under $XDG_RUNTIME_DIR/pikes is created automatically.";
const EXPLICIT_RUNTIME_NOTE: &str =
    "  --runtime-dir DIR is required explicitly (this command does not auto-discover sessions).";
const COLOR_VALUES: &[&str] = &["auto", "always", "never"];
const WAIT_CONDITIONS: &[&str] = &[
    "worker-confirmed",
    "renderer-running",
    "locked",
    "unlocked",
    "content-changed",
];
const DIRECTIONS: &[&str] = &["left", "right", "up", "down"];
const INSPECT_TARGETS: &[&str] = &[
    "workspace",
    "scene",
    "renderer",
    "resources",
    "policies",
    "recovery",
    "metrics",
    "surface",
];
const ACTION_FORMS: &[&str] = &[
    "move",
    "swap",
    "focus",
    "focus-direction",
    "workspace",
    "float",
    "fullscreen",
    "close",
    "layout.move_window",
    "layout.swap_window",
    "focus.window",
    "focus.direction",
    "workspace.switch",
    "window.toggle_float",
    "window.toggle_fullscreen",
    "window.close",
];
const INPUT_ACTIONS: &[&str] = &["move", "click", "axis", "key", "text"];
const COMPLETION_SHELLS: &[&str] = &["bash", "zsh", "fish"];
const SNAPSHOT_TRANSPORTS: &[&str] = &["copy", "mapped", "arena"];
const PRESENTERS: &[&str] = &["software", "accelerated", "auto", "guest", "nested"];
const WORKER_PRESENTERS: &[&str] = &["software", "accelerated", "guest", "nested"];
const CTL_COMMANDS: &[&str] = &[
    "status",
    "diagnose",
    "journal",
    "omarchy-state",
    "omarchy-workspace",
    "omarchy-focus",
    "omarchy-focus-window",
    "omarchy-focus-direction",
    "omarchy-move-window",
    "omarchy-tag-window",
    "omarchy-toggle-special",
    "omarchy-close-window",
    "omarchy-toggle-float",
    "omarchy-toggle-fullscreen",
    "lock-takeover-challenge",
    "lock-takeover-authorize",
    "restart-presenter",
    "quit",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandSpec {
    pub name: &'static str,
    pub summary: &'static str,
    pub usage: &'static str,
    pub options: &'static [&'static str],
    pub flags: &'static [&'static str],
    pub value_flags: &'static [(&'static str, &'static [&'static str])],
    pub positionals: &'static [&'static [&'static str]],
}

pub(super) const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "status",
        summary: "Query the authority status endpoint and render a client-derived report.",
        usage: "usage: pikes status [--runtime-dir DIR] [--json] [--color auto|always|never] [--no-animation]",
        options: &[
            RUNTIME_NOTE,
            "  --json  Emit one compact pikes-status/1 JSON line.",
            "  --color auto|always|never  Color policy (default auto).",
            "  --no-animation  Disable spinner/animation.",
        ],
        flags: &["--runtime-dir", "--json", "--color", "--no-animation"],
        value_flags: &[("--runtime-dir", &[]), ("--color", COLOR_VALUES)],
        positionals: &[],
    },
    CommandSpec {
        name: "wait",
        summary: "Wait for one observed session condition with a monotonic timeout.",
        usage: "usage: pikes wait [--runtime-dir DIR] --for CONDITION [CONDITION FLAGS] [--timeout DURATION] [--json] [--color auto|always|never] [--no-animation]",
        options: &[
            RUNTIME_NOTE,
            "  --for CONDITION  Condition to observe (required).",
            "  --for worker-confirmed --transaction TXN",
            "  --for renderer-running [--epoch N]",
            "  --for locked | --for unlocked",
            "  --for content-changed --window ID --after GEN",
            "  --transaction TXN  Transaction id for worker-confirmed.",
            "  --epoch N  Minimum worker epoch for renderer-running.",
            "  --window ID  Target window id for content-changed.",
            "  --after GEN  Minimum scene generation for content-changed.",
            "  --timeout DURATION  Strict ms|s|m duration (default 5s, max 300s).",
            "  --json  Emit one compact pikes-wait/1 JSON line.",
            "  --color auto|always|never  Color policy (default auto).",
            "  --no-animation  Disable spinner/animation.",
            "  Exit codes: 0 satisfied, 1 error, 2 superseded, 124 timeout.",
        ],
        flags: &[
            "--runtime-dir", "--for", "--transaction", "--epoch", "--window", "--after", "--timeout",
            "--json", "--color", "--no-animation",
        ],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--for", WAIT_CONDITIONS),
            ("--transaction", &[]),
            ("--epoch", &[]),
            ("--window", &[]),
            ("--after", &[]),
            ("--timeout", &[]),
            ("--color", COLOR_VALUES),
        ],
        positionals: &[],
    },
    CommandSpec {
        name: "watch",
        summary: "Poll the authority status endpoint and render only changed frames.",
        usage: "usage: pikes watch [--runtime-dir DIR] [--interval-ms N] [--once] [--json] [--color auto|always|never] [--no-animation]",
        options: &[
            RUNTIME_NOTE,
            "  --interval-ms N  Poll interval 50..=5000 (default 500).",
            "  --once  Print one frame and exit.",
            "  --json  Emit one compact pikes-watch/1 line per changed frame.",
            "  --color auto|always|never  Color policy (default auto).",
            "  --no-animation  Disable spinner/animation.",
        ],
        flags: &["--runtime-dir", "--interval-ms", "--once", "--json", "--color", "--no-animation"],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--interval-ms", &[]),
            ("--color", COLOR_VALUES),
        ],
        positionals: &[],
    },
    CommandSpec {
        name: "events",
        summary: "Read the bounded event journal; optionally follow or emit JSONL.",
        usage: "usage: pikes events [--runtime-dir DIR] [--since N] [--follow] [--jsonl] [--json] [--interval-ms N] [--color auto|always|never] [--no-animation]",
        options: &[
            RUNTIME_NOTE,
            "  --since N  Read from sequence N (default 0; follow defaults to newest).",
            "  --follow  Tail the bounded event journal (rejects --json).",
            "  --jsonl  Emit one compact canonical event record per line (rejects --json).",
            "  --json  Emit the canonical events response envelope.",
            "  --interval-ms N  Follow poll interval 20..=1000 (default 100).",
            "  --color auto|always|never  Color policy (default auto).",
            "  --no-animation  Disable spinner/animation.",
        ],
        flags: &[
            "--runtime-dir", "--since", "--follow", "--jsonl", "--json", "--interval-ms", "--color",
            "--no-animation",
        ],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--since", &[]),
            ("--interval-ms", &[]),
            ("--color", COLOR_VALUES),
        ],
        positionals: &[],
    },
    CommandSpec {
        name: "capabilities",
        summary: "Render the canonical control capabilities document.",
        usage: "usage: pikes capabilities [--runtime-dir DIR] [--json]",
        options: &[
            "  --runtime-dir DIR  Optional explicit authority query target; omit for local canonical definitions.",
            "  --runtime-dir DIR is required explicitly for authority queries (capabilities does not auto-discover).",
            "  --json  Emit the exact canonical capabilities JSON.",
        ],
        flags: &["--runtime-dir", "--json"],
        value_flags: &[("--runtime-dir", &[])],
        positionals: &[],
    },
    CommandSpec {
        name: "inspect",
        summary: "Inspect one authoritative observation target.",
        usage: "usage: pikes inspect <workspace|scene|renderer|resources|policies|recovery|metrics|surface KEY> [--runtime-dir DIR] [--explain] [--json]",
        options: &[
            RUNTIME_NOTE,
            "  workspace|scene|renderer|resources|policies|recovery|metrics  Snapshot target.",
            "  surface KEY  Inspect one surface key CONNECTION:SURFACE.",
            "  --explain  Add typed decision codes and evidence (surface target only).",
            "  --json  Emit the canonical inspect response envelope.",
        ],
        flags: &["--runtime-dir", "--explain", "--json"],
        value_flags: &[("--runtime-dir", &[])],
        positionals: &[INSPECT_TARGETS],
    },
    CommandSpec {
        name: "validate",
        summary: "Dry-run a closed layout or window action without mutating state.",
        usage: "usage: pikes validate (move WINDOW_ID --workspace N | ACTION_JSON | --action-json JSON) [--session ID] [--if-layout-gen G] [--runtime-dir DIR] [--json]",
        options: &[
            RUNTIME_NOTE,
            "  actions: move swap focus focus-direction workspace float fullscreen close",
            "  dotted aliases: layout.move_window layout.swap_window focus.window focus.direction",
            "                  workspace.switch window.toggle_float window.toggle_fullscreen window.close",
            "  ACTION_JSON or --action-json JSON  Closed typed action JSON.",
            "  --workspace N / --to-workspace N / --target-workspace N  Target workspace.",
            "  --direction left|right|up|down  Direction for swap/focus-direction.",
            "  --follow / --no-follow  Follow flag for move (default no-follow).",
            "  --session ID  Expected authority session id (optional for validate).",
            "  --if-layout-gen G  Expected layout generation (aliases --if-geometry-gen, --expected-layout-generation).",
            "  --json  Emit the canonical response envelope.",
        ],
        flags: &[
            "--runtime-dir", "--session", "--if-layout-gen", "--if-geometry-gen",
            "--expected-layout-generation", "--workspace", "--to-workspace", "--target-workspace",
            "--direction", "--follow", "--no-follow", "--action-json", "--json",
        ],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--session", &[]),
            ("--if-layout-gen", &[]),
            ("--if-geometry-gen", &[]),
            ("--expected-layout-generation", &[]),
            ("--workspace", &[]),
            ("--to-workspace", &[]),
            ("--target-workspace", &[]),
            ("--direction", DIRECTIONS),
            ("--action-json", &[]),
        ],
        positionals: &[ACTION_FORMS],
    },
    CommandSpec {
        name: "apply",
        summary: "Validate and atomically apply a closed action with session/layout checks.",
        usage: "usage: pikes apply (move WINDOW_ID --workspace N | ACTION_JSON | --action-json JSON) --session ID --if-layout-gen G [--runtime-dir DIR] [--json]",
        options: &[
            RUNTIME_NOTE,
            "  actions: move swap focus focus-direction workspace float fullscreen close",
            "  dotted aliases: layout.move_window layout.swap_window focus.window focus.direction",
            "                  workspace.switch window.toggle_float window.toggle_fullscreen window.close",
            "  ACTION_JSON or --action-json JSON  Closed typed action JSON.",
            "  --workspace N / --to-workspace N / --target-workspace N  Target workspace.",
            "  --direction left|right|up|down  Direction for swap/focus-direction.",
            "  --follow / --no-follow  Follow flag for move (default no-follow).",
            "  --session ID required.  --if-layout-gen G required (aliases --if-geometry-gen, --expected-layout-generation).",
            "  --json  Emit the canonical response envelope.",
        ],
        flags: &[
            "--runtime-dir", "--session", "--if-layout-gen", "--if-geometry-gen",
            "--expected-layout-generation", "--workspace", "--to-workspace", "--target-workspace",
            "--direction", "--follow", "--no-follow", "--action-json", "--json",
        ],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--session", &[]),
            ("--if-layout-gen", &[]),
            ("--if-geometry-gen", &[]),
            ("--expected-layout-generation", &[]),
            ("--workspace", &[]),
            ("--to-workspace", &[]),
            ("--target-workspace", &[]),
            ("--direction", DIRECTIONS),
            ("--action-json", &[]),
        ],
        positionals: &[ACTION_FORMS],
    },
    CommandSpec {
        name: "rollback",
        summary: "Roll back one reversible committed transaction with generation/session checks.",
        usage: "usage: pikes rollback TXN --session ID --if-layout-gen G [--runtime-dir DIR] [--json]",
        options: &[
            RUNTIME_NOTE,
            "  TXN  Reversible transaction id (positional).",
            "  --session ID required.",
            "  --if-layout-gen G required (aliases --if-geometry-gen, --expected-layout-generation).",
            "  --json  Emit the canonical response envelope.",
        ],
        flags: &[
            "--runtime-dir", "--session", "--if-layout-gen", "--if-geometry-gen",
            "--expected-layout-generation", "--json",
        ],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--session", &[]),
            ("--if-layout-gen", &[]),
            ("--if-geometry-gen", &[]),
            ("--expected-layout-generation", &[]),
        ],
        positionals: &[],
    },
    CommandSpec {
        name: "capture",
        summary: "Capture one authorized toplevel window as a PPM P6 image descriptor.",
        usage: "usage: pikes capture --window WINDOW_ID [--output PATH] [--session ID] [--if-layout-gen G] [--if-hierarchy-gen G] [--runtime-dir DIR] [--json]",
        options: &[
            RUNTIME_NOTE,
            "  --window WINDOW_ID  Target window (nonzero; positional WINDOW_ID also accepted).",
            "  --output PATH  Write the image to PATH (mode 0600) after hash/size verification.",
            "  --session ID  Expected authority session id (optional).",
            "  --if-layout-gen G  Expected layout generation (aliases --if-geometry-gen, --expected-layout-generation).",
            "  --if-hierarchy-gen G  Expected window-relative hierarchy geometry generation.",
            "  --json  Emit the canonical response envelope.",
        ],
        flags: &[
            "--runtime-dir", "--window", "--output", "--session", "--if-layout-gen",
            "--if-geometry-gen", "--expected-layout-generation", "--if-hierarchy-gen",
            "--json",
        ],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--window", &[]),
            ("--output", &[]),
            ("--session", &[]),
            ("--if-layout-gen", &[]),
            ("--if-geometry-gen", &[]),
            ("--expected-layout-generation", &[]),
            ("--if-hierarchy-gen", &[]),
        ],
        positionals: &[],
    },
    CommandSpec {
        name: "input",
        summary: "Send one authorized atomic target-bound pointer, key or text action.",
        usage: "usage: pikes input --window WINDOW_ID --session ID [--if-geometry-gen G|--if-layout-gen G] [--if-hierarchy-gen G] [--runtime-dir DIR] [--json] (move X Y | click X Y [--button left|right|middle|side|extra|forward|back|task|CODE] | axis X Y vertical|horizontal VALUE | key KEYCODE [tap] [--modifiers MASK] | text STRING)",
        options: &[
            RUNTIME_NOTE,
            "  --window WINDOW_ID required (nonzero).",
            "  --session ID required.",
            "  --if-geometry-gen G | --if-layout-gen G  Optional expected generation (alias --expected-layout-generation G).",
            "  --if-hierarchy-gen G  Optional expected window-relative hierarchy geometry generation.",
            "  Signed window-relative coordinates map into the captured hierarchy bounds.",
            "  actions: move X Y | click X Y [--button left|right|middle|side|extra|forward|back|task|CODE] |",
            "           axis X Y vertical|horizontal VALUE | key KEYCODE [tap] [--modifiers MASK] | text STRING",
            "  --button left|right|middle|side|extra|forward|back|task|CODE  Click button (default left 272).",
            "  --modifiers MASK  Modifier bitmask for key (0..=255).",
            "  text STRING  Layout-independent atomic text (1..=1024 bytes, up to 432 distinct chars;",
            "               newline/tab map to reserved Return/Tab; ordinary keycode-pool phases;",
            "               unsupported control characters are rejected explicitly, never substituted).",
            "  Responses distinguish delivery (delivery=dispatched/none) from application acceptance",
            "  (acceptance=unconfirmed); text also reports bounded text_chars.",
            "  --json  Emit the canonical response envelope per action.",
        ],
        flags: &[
            "--runtime-dir", "--window", "--session", "--if-geometry-gen", "--if-layout-gen",
            "--expected-layout-generation", "--if-hierarchy-gen", "--button", "--modifiers",
            "--json",
        ],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--window", &[]),
            ("--session", &[]),
            ("--if-geometry-gen", &[]),
            ("--if-layout-gen", &[]),
            ("--expected-layout-generation", &[]),
            ("--if-hierarchy-gen", &[]),
            (
                "--button",
                &["left", "right", "middle", "side", "extra", "forward", "back", "task"],
            ),
            ("--modifiers", &[]),
        ],
        positionals: &[INPUT_ACTIONS],
    },
    CommandSpec {
        name: "diagnose",
        summary: "Read the canonical bounded diagnostic snapshot or print its schema.",
        usage: "usage: pikes diagnose [--runtime-dir DIR] | pikes diagnose --schema",
        options: &[
            RUNTIME_NOTE,
            "  --schema  Print the canonical diagnostics schema and exit (cannot combine with --runtime-dir).",
        ],
        flags: &["--runtime-dir", "--schema"],
        value_flags: &[("--runtime-dir", &[])],
        positionals: &[],
    },
    CommandSpec {
        name: "ctl",
        summary: "Send one closed newline-delimited authority control command.",
        usage: "usage: pikes ctl [--runtime-dir DIR] <status|diagnose|journal|omarchy-state|omarchy-workspace N|omarchy-focus next|prev|omarchy-focus-window ID|omarchy-focus-direction left|right|up|down|omarchy-move-window ID N|special:NAME [follow|nofollow]|omarchy-tag-window ID +|-NAME|omarchy-toggle-special NAME|omarchy-close-window ID|omarchy-toggle-float ID|omarchy-toggle-fullscreen ID|lock-takeover-challenge|lock-takeover-authorize NONCE|restart-presenter|quit>",
        options: &[
            RUNTIME_NOTE,
            "  commands: status | diagnose | journal | omarchy-state | quit | restart-presenter",
            "  omarchy-workspace N | omarchy-focus next|prev | omarchy-focus-window ID",
            "  omarchy-focus-direction left|right|up|down",
            "  omarchy-move-window ID N|special:NAME [follow|nofollow] | omarchy-tag-window ID +|-NAME | omarchy-toggle-special NAME",
            "  omarchy-close-window ID | omarchy-toggle-float ID | omarchy-toggle-fullscreen ID",
            "  lock-takeover-challenge | lock-takeover-authorize NONCE",
            "  Remaining arguments are joined with spaces into one control request line.",
        ],
        flags: &["--runtime-dir"],
        value_flags: &[("--runtime-dir", &[])],
        positionals: &[CTL_COMMANDS],
    },
    CommandSpec {
        name: "session",
        summary: "Run the session authority with Wayland server, control socket and worker.",
        usage: "usage: pikes session [--runtime-dir DIR] [--output-size WxH] [--socket NAME] [--worker-stall-ms N] [--worker-retire-grace-ms N] [--snapshot-budget-bytes N] [--snapshot-transport copy|mapped|arena] [--presenter software|accelerated|auto|guest|nested] [--theme PATH] [--trusted-locker PATH]... [--trusted-input-source PATH]... [--trusted-data-control PATH]... [--trusted-agent-capture PATH]... [--trusted-controller PATH,caps]... [--input-source] [--bench-in-process-presenter] [--wm]",
        options: &[
            SESSION_RUNTIME_NOTE,
            "  --output-size WxH  Output geometry.",
            "  --socket NAME  Wayland socket name (default wayland-0).",
            "  --worker-stall-ms N  Worker stall detection threshold.",
            "  --worker-retire-grace-ms N  Worker retirement grace period.",
            "  --snapshot-budget-bytes N  Snapshot arena budget.",
            "  --snapshot-transport copy|mapped|arena  Snapshot transport (default copy).",
            "  --presenter software|accelerated|auto|guest|nested  Presenter mode (default software).",
            "  --theme PATH  Theme file path.",
            "  --trusted-locker PATH ...  Trusted locker executable.",
            "  --trusted-input-source PATH ...  Trusted input-source executable.",
            "  --trusted-data-control PATH ...  Trusted data-control executable.",
            "  --trusted-agent-capture PATH ...  Trusted capture-only controller.",
            "  --trusted-controller PATH,caps ...  Trusted controller path and capture[,input] capabilities.",
            "  --input-source  Enable the private input-source endpoint.",
            "  --bench-in-process-presenter  Use the in-process presenter for benchmarking.",
            "  --wm  Enable the minimal window manager.",
        ],
        flags: &[
            "--runtime-dir", "--output-size", "--socket", "--worker-stall-ms",
            "--worker-retire-grace-ms", "--snapshot-budget-bytes", "--snapshot-transport",
            "--presenter", "--theme", "--trusted-locker", "--trusted-input-source",
            "--trusted-data-control", "--trusted-agent-capture", "--trusted-controller",
            "--input-source", "--bench-in-process-presenter", "--wm",
        ],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--output-size", &[]),
            ("--socket", &[]),
            ("--worker-stall-ms", &[]),
            ("--worker-retire-grace-ms", &[]),
            ("--snapshot-budget-bytes", &[]),
            ("--snapshot-transport", SNAPSHOT_TRANSPORTS),
            ("--presenter", PRESENTERS),
            ("--theme", &[]),
            ("--trusted-locker", &[]),
            ("--trusted-input-source", &[]),
            ("--trusted-data-control", &[]),
            ("--trusted-agent-capture", &[]),
            ("--trusted-controller", &[]),
        ],
        positionals: &[],
    },
    CommandSpec {
        name: "session-supervisor",
        summary: "Supervise the session authority process with bounded restart and fallback.",
        usage: "usage: pikes session-supervisor --runtime-root DIR [--receipt PATH] [--freshly-authenticated-startup] [--authority PATH] [--authority-arg ARG]... [--fallback PATH] [--fallback-arg ARG]... [--fallback-ready-file NAME] [--probe-interval-ms N] [--probe-timeout-ms N] [--fallback-start-timeout-ms N] [--authorized-terminate-unresponsive-ms N] [--isolated-test-env]",
        options: &[
            "  --runtime-root DIR required (absolute path).",
            "  --receipt PATH  Absolute receipt output path.",
            "  --freshly-authenticated-startup  Allow one startup fallback after fresh authentication.",
            "  --authority PATH  Authority executable (default current executable).",
            "  --authority-arg ARG ...  Argument passed to the authority.",
            "  --fallback PATH  Optional fallback executable.",
            "  --fallback-arg ARG ...  Argument passed to the fallback.",
            "  --fallback-ready-file NAME  Relative readiness marker name.",
            "  --probe-interval-ms N  Probe interval.",
            "  --probe-timeout-ms N  Probe timeout.",
            "  --fallback-start-timeout-ms N  Fallback startup timeout.",
            "  --authorized-terminate-unresponsive-ms N  Bounded termination deadline.",
            "  --isolated-test-env  Use cleared private test environment mode.",
        ],
        flags: &[
            "--runtime-root", "--receipt", "--freshly-authenticated-startup", "--authority",
            "--authority-arg", "--fallback", "--fallback-arg", "--fallback-ready-file",
            "--probe-interval-ms", "--probe-timeout-ms", "--fallback-start-timeout-ms",
            "--authorized-terminate-unresponsive-ms", "--isolated-test-env",
        ],
        value_flags: &[
            ("--runtime-root", &[]),
            ("--receipt", &[]),
            ("--authority", &[]),
            ("--authority-arg", &[]),
            ("--fallback", &[]),
            ("--fallback-arg", &[]),
            ("--fallback-ready-file", &[]),
            ("--probe-interval-ms", &[]),
            ("--probe-timeout-ms", &[]),
            ("--fallback-start-timeout-ms", &[]),
            ("--authorized-terminate-unresponsive-ms", &[]),
        ],
        positionals: &[],
    },
    CommandSpec {
        name: "worker",
        summary: "Run one replaceable presentation worker process.",
        usage: "usage: pikes worker --ipc-fd FD --epoch N --output-fd FD [--output-size WxH] [--import-transport copy|mapped|arena] [--arena-fd FD] [--presenter software|accelerated|guest|nested] [--input-socket PATH] [--input-token TOKEN] [--background RRGGBB]",
        options: &[
            "  --ipc-fd FD required.  --epoch N required.  --output-fd FD required.",
            "  --output-size WxH  Output geometry.",
            "  --import-transport copy|mapped|arena  Import transport (default copy).",
            "  --arena-fd FD  Snapshot arena descriptor.",
            "  --presenter software|accelerated|guest|nested  Presenter mode (default software).",
            "  --input-socket PATH  Nested presenter input socket.",
            "  --input-token TOKEN  Nested presenter input token.",
            "  --background RRGGBB  Background color.",
        ],
        flags: &[
            "--ipc-fd", "--epoch", "--output-fd", "--output-size", "--import-transport",
            "--arena-fd", "--presenter", "--input-socket", "--input-token", "--background",
        ],
        value_flags: &[
            ("--ipc-fd", &[]),
            ("--epoch", &[]),
            ("--output-fd", &[]),
            ("--output-size", &[]),
            ("--import-transport", SNAPSHOT_TRANSPORTS),
            ("--arena-fd", &[]),
            ("--presenter", WORKER_PRESENTERS),
            ("--input-socket", &[]),
            ("--input-token", &[]),
            ("--background", &[]),
        ],
        positionals: &[],
    },
    CommandSpec {
        name: "omarchy-adapter",
        summary: "Translate Pikes authority state for the Omarchy shell slice.",
        usage: "usage: pikes omarchy-adapter --runtime-dir DIR (--once | --watch [--interval-ms N] [--log PATH] | --workspace N | --focus next|prev)",
        options: &[
            EXPLICIT_RUNTIME_NOTE,
            "  --once  Print one snapshot and exit.",
            "  --watch  Stream snapshot and event lines.",
            "  --interval-ms N  Watch poll interval 20..=1000 (default 100).",
            "  --log PATH  Append watch output to PATH.",
            "  --workspace N  Switch workspace 1..=32.",
            "  --focus next|prev  Focus next or previous window.",
        ],
        flags: &[
            "--runtime-dir", "--once", "--watch", "--interval-ms", "--log", "--workspace", "--focus",
        ],
        value_flags: &[
            ("--runtime-dir", &[]),
            ("--interval-ms", &[]),
            ("--log", &[]),
            ("--workspace", &[]),
            ("--focus", &["next", "prev"]),
        ],
        positionals: &[],
    },
    CommandSpec {
        name: "help",
        summary: "Show concise top-level help or focused help for one command.",
        usage: "usage: pikes help [COMMAND]",
        options: &[
            "  COMMAND  Registered command name; prints focused help to stdout and exits 0.",
            "  Without COMMAND prints top-level help; unknown commands exit 1 on stderr.",
        ],
        flags: &[],
        value_flags: &[],
        positionals: &[],
    },
    CommandSpec {
        name: "completions",
        summary: "Write a static shell completion script for bash, zsh or fish.",
        usage: "usage: pikes completions <bash|zsh|fish>",
        options: &[
            "  bash | zsh | fish  Target shell; the script is written to stdout and exits 0.",
            "  Scripts are static and deterministic from built-in command metadata; no files are written.",
        ],
        flags: &[],
        value_flags: &[],
        positionals: &[COMPLETION_SHELLS],
    },
];

pub(super) fn lookup(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|spec| spec.name == name)
}

pub(super) fn top_level_help() -> String {
    let mut out = String::from(
        "usage: pikes <command> [options]\n\nPikes display system client CLI.\n\nCommands:\n",
    );
    for spec in COMMANDS {
        let _ = writeln!(&mut out, "  {:<18} {}", spec.name, spec.summary);
    }
    out.push_str("\nRun `pikes help COMMAND` or `pikes COMMAND --help` for command details.\n");
    out
}

pub(super) fn command_help(name: &str) -> Option<String> {
    let spec = lookup(name)?;
    let mut out = String::new();
    let _ = writeln!(&mut out, "{}\n\n{}", spec.usage, spec.summary);
    if !spec.options.is_empty() {
        out.push_str("\nOptions / subcommands:\n");
        for line in spec.options {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("\n  -h, --help  Show this help and exit.\n");
    Some(out)
}

fn unknown_command_error(target: &str) -> String {
    format!("help: unknown command: {}", display_text(target, 64))
}

fn run_help(args: &[String]) -> ExitCode {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print!("{}", command_help("help").unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    match args {
        [] => {
            print!("{}", top_level_help());
            ExitCode::SUCCESS
        }
        [target] => match command_help(target) {
            Some(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("{}", unknown_command_error(target));
                ExitCode::from(1)
            }
        },
        [_, _, ..] => {
            eprintln!("help: expected at most one COMMAND");
            ExitCode::from(1)
        }
    }
}

fn run_completions(args: &[String]) -> ExitCode {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print!("{}", command_help("completions").unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    match completions::render_command(args) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}

/// Intercept help and static completion commands before normal dispatch.
pub fn run_early(name: &str, args: &[String]) -> Option<ExitCode> {
    if name == "-h" || name == "--help" {
        print!("{}", top_level_help());
        return Some(ExitCode::SUCCESS);
    }
    if name == "help" {
        return Some(run_help(args));
    }
    if name == "completions" {
        return Some(run_completions(args));
    }
    if lookup(name).is_some() && args.iter().any(|arg| arg == "-h" || arg == "--help") {
        if let Some(text) = command_help(name) {
            print!("{text}");
            return Some(ExitCode::SUCCESS);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISCOVERY_NOTE_SUBSTRING: &str =
        "selects a session explicitly; without it, PIKES_RUNTIME_DIR or exactly one unambiguous live private session";
    const EXPLICIT_NOTE_SUBSTRING: &str =
        "--runtime-dir DIR is required explicitly (this command does not auto-discover sessions)";
    const SESSION_NOTE_SUBSTRING: &str =
        "without it, PIKES_RUNTIME_DIR or a new unique private namespace under $XDG_RUNTIME_DIR/pikes is created automatically";

    #[test]
    fn registry_metadata_is_unique_complete_and_plain() {
        let mut names = Vec::new();
        for spec in COMMANDS {
            assert!(!spec.name.is_empty());
            assert!(
                spec.name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'-'),
                "unexpected command name {:?}",
                spec.name
            );
            assert!(
                !names.contains(&spec.name),
                "duplicate command name {}",
                spec.name
            );
            names.push(spec.name);
            assert!(!spec.summary.is_empty());
            assert!(
                !spec.summary.contains('\x1b') && !spec.summary.contains('\n'),
                "summary for {} must be one plain line",
                spec.name
            );
            let prefix = format!("usage: pikes {}", spec.name);
            assert!(
                spec.usage.starts_with(&prefix),
                "usage for {} must start with {prefix:?}: {:?}",
                spec.name,
                spec.usage
            );
            for line in spec.options {
                assert!(
                    !line.contains('\x1b') && !line.contains('\r'),
                    "option line for {} contains control bytes",
                    spec.name
                );
            }
            for flag in spec.flags {
                assert!(
                    flag.starts_with("--")
                        && flag
                            .bytes()
                            .all(|byte| byte.is_ascii_lowercase() || byte == b'-'),
                    "flag {flag:?} for {} is not a plain long flag",
                    spec.name
                );
            }
            for (flag, values) in spec.value_flags {
                assert!(
                    spec.flags.contains(flag),
                    "value flag {flag} for {} missing from flags",
                    spec.name
                );
                assert!(!flag.is_empty());
                for value in *values {
                    assert!(!value.is_empty() && !value.contains('\x1b') && !value.contains('\''));
                }
            }
        }
        for expected in [
            "status",
            "wait",
            "watch",
            "events",
            "capabilities",
            "inspect",
            "validate",
            "apply",
            "rollback",
            "capture",
            "input",
            "diagnose",
            "ctl",
            "session",
            "session-supervisor",
            "worker",
            "omarchy-adapter",
            "help",
            "completions",
        ] {
            assert!(names.contains(&expected), "missing command {expected}");
        }
    }

    #[test]
    fn runtime_dir_commands_document_runtime_dir_selection() {
        for spec in COMMANDS {
            if !spec.flags.contains(&"--runtime-dir") {
                continue;
            }
            if spec.name == "capabilities" {
                assert!(
                    spec.options
                        .iter()
                        .any(|line| line.contains("does not auto-discover")),
                    "capabilities must document explicit-only runtime selection"
                );
                continue;
            }
            let expected = if spec.name == "omarchy-adapter" {
                EXPLICIT_NOTE_SUBSTRING
            } else if spec.name == "session" {
                SESSION_NOTE_SUBSTRING
            } else {
                DISCOVERY_NOTE_SUBSTRING
            };
            assert!(
                spec.options.iter().any(|line| line.contains(expected)),
                "command {} advertises --runtime-dir without accurate selection notes",
                spec.name
            );
        }
    }

    #[test]
    fn help_rendering_is_plain_bounded_and_rejects_unknown_commands() {
        let top = top_level_help();
        assert!(top.starts_with("usage: pikes"));
        assert!(!top.contains('\x1b'));
        assert!(top.len() < 8192);
        for spec in COMMANDS {
            assert!(top.contains(spec.name));
            let help = command_help(spec.name).expect("registered command help");
            assert!(help.contains(&format!("usage: pikes {}", spec.name)));
            assert!(help.contains(spec.summary));
            assert!(help.contains("-h, --help"));
            assert!(!help.contains('\x1b'));
            assert!(help.len() < 8192);
        }
        assert!(command_help("bogus").is_none());
        let status = command_help("status").expect("status help");
        assert!(status.contains("usage: pikes status"));
        assert!(status.contains("--color auto|always|never"));
        let wait = command_help("wait").expect("wait help");
        assert!(wait.contains("usage: pikes wait"));
        assert!(wait.contains("--for worker-confirmed --transaction TXN"));
    }

    #[test]
    fn unknown_command_error_truncates_and_sanitizes_text() {
        let raw = format!("bad\x1b[31m{}\n", "x".repeat(200));
        let message = unknown_command_error(&raw);
        assert!(message.starts_with("help: unknown command: "));
        assert!(!message.contains('\x1b'));
        assert!(!message.contains('\n'));
        assert!(message.len() < 120);
    }
}
