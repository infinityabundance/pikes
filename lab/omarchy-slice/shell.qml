// Minimal real Quickshell Omarchy shell slice for Pikes M1.5.
//
// This is NOT the full Omarchy shell: it is a bounded, deterministic bar slice
// that exercises real Quickshell 0.3.2 (Qt6 Wayland client) against the Pikes
// authority through the native `pikes omarchy-adapter` process. It displays
// authority-owned workspace/focus/lock/theme state and uses the same three
// Omarchy theme colors parsed from the pinned colors.toml. No Hyprland IPC,
// plugins, services, PAM UI, notifications, tray or wallpapers are included.
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

ShellRoot {
  id: root

  property var state: ({
    version: 1,
    wm: false,
    workspace: 1,
    workspaceCount: 10,
    workspaces: [
      { id: 1, active: true, windows: 0 },
      { id: 2, active: false, windows: 0 },
      { id: 3, active: false, windows: 0 },
      { id: 4, active: false, windows: 0 },
      { id: 5, active: false, windows: 0 },
      { id: 6, active: false, windows: 0 },
      { id: 7, active: false, windows: 0 },
      { id: 8, active: false, windows: 0 },
      { id: 9, active: false, windows: 0 },
      { id: 10, active: false, windows: 0 }
    ],
    focus: null,
    windows: [],
    locked: false,
    lockPhase: "unlocked",
    theme: {
      source: "default",
      background: "#101315",
      foreground: "#cacccc",
      accent: "#cacccc"
    },
    usableArea: { x: 0, y: 0, width: 320, height: 240 },
    layersMapped: 0,
    windowsTotal: 0,
    truncated: false
  })
  property string lastEvent: "-"

  readonly property color bg: state && state.theme && state.theme.background ? state.theme.background : "#101315"
  readonly property color fg: state && state.theme && state.theme.foreground ? state.theme.foreground : "#cacccc"
  readonly property color accent: state && state.theme && state.theme.accent ? state.theme.accent : "#cacccc"

  readonly property var workspaceSlots: {
    var entries = state && state.workspaces ? state.workspaces : []
    var out = []
    for (var i = 0; i < 10; i++) {
      out.push(entries[i] ? entries[i] : { id: i + 1, active: i === 0, windows: 0 })
    }
    return out
  }

  readonly property string focusLabel: {
    if (state && state.locked) return "LOCKED:" + String(state.lockPhase)
    if (!state || !state.focus) return "no-focus"
    var app = state.focus.appId ? String(state.focus.appId) : "?"
    var title = state.focus.title ? String(state.focus.title) : ""
    return title.length > 0 ? app + ":" + title : app
  }

  readonly property string adapterBin: Quickshell.env("PIKES_ADAPTER_BIN") || "pikes"
  readonly property string adapterRuntime: Quickshell.env("PIKES_RUNTIME_DIR") || Quickshell.env("XDG_RUNTIME_DIR") || ""
  readonly property string adapterLog: Quickshell.env("PIKES_ADAPTER_LOG") || ""

  readonly property var adapterCommand: {
    var cmd = [adapterBin, "omarchy-adapter", "--runtime-dir", adapterRuntime, "--watch"]
    if (adapterLog.length > 0) {
      cmd.push("--log")
      cmd.push(adapterLog)
    }
    return cmd
  }

  function handleAdapterLine(line) {
    if (!line || line.length === 0) return
    try {
      var obj = JSON.parse(line)
      if (obj && obj.type === "state") {
        root.state = obj
      } else if (obj && obj.type === "event") {
        root.lastEvent = obj.name ? String(obj.name) : "-"
      } else if (obj && obj.type === "error") {
        root.lastEvent = "error"
      }
    } catch (e) {
      root.lastEvent = "parse-error"
    }
  }

  function focusWorkspace(id) {
    if (!adapterRuntime || adapterRuntime.length === 0) return
    Quickshell.execDetached([adapterBin, "omarchy-adapter", "--runtime-dir", adapterRuntime, "--workspace", String(id)])
  }

  Process {
    id: adapterProcess
    command: root.adapterCommand
    stdout: SplitParser {
      onRead: function(line) { root.handleAdapterLine(line) }
    }
    onExited: function(exitCode, exitStatus) { adapterRestart.restart() }
    Component.onCompleted: running = true
  }

  Timer {
    id: adapterRestart
    interval: 200
    repeat: false
    onTriggered: adapterProcess.running = true
  }

  Variants {
    model: Quickshell.screens
    delegate: PanelWindow {
      required property var modelData
      screen: modelData
      anchors { top: true; bottom: false; left: true; right: true }
      implicitHeight: 24
      exclusiveZone: 24
      color: root.bg
      WlrLayershell.namespace: "pikes-omarchy-slice"
      WlrLayershell.layer: WlrLayer.Top
      WlrLayershell.keyboardFocus: WlrKeyboardFocus.None

      // Ten fixed workspace blocks (16x24 each): active = accent fill,
      // inactive = background with a 2px foreground underline.
      Repeater {
        model: root.workspaceSlots
        delegate: Item {
          required property var modelData
          required property int index
          x: index * 16
          y: 0
          width: 16
          height: 24
          Rectangle {
            anchors.fill: parent
            color: modelData.active ? root.accent : root.bg
          }
          Rectangle {
            x: 2; y: 22; width: 12; height: 2
            color: root.fg
            visible: !modelData.active
          }
          Text {
            anchors.centerIn: parent
            text: String(modelData.id)
            color: modelData.active ? root.bg : root.fg
            font.family: "DejaVu Sans Mono"
            font.pixelSize: 9
          }
          MouseArea {
            anchors.fill: parent
            onClicked: root.focusWorkspace(modelData.id)
          }
        }
      }

      // Focused window app/title (or truthful lock state) in theme foreground.
      Text {
        x: 164; y: 0; width: 128; height: 24
        text: root.focusLabel
        color: root.fg
        elide: Text.ElideRight
        verticalAlignment: Text.AlignVCenter
        horizontalAlignment: Text.AlignLeft
        font.family: "DejaVu Sans Mono"
        font.pixelSize: 11
      }

      // Status chip: solid theme foreground block with a background glyph.
      Rectangle {
        x: 296; y: 0; width: 24; height: 24
        color: root.fg
        Text {
          anchors.centerIn: parent
          text: root.state && root.state.locked ? "L" : "O"
          color: root.bg
          font.family: "DejaVu Sans Mono"
          font.pixelSize: 11
        }
      }
    }
  }
}
