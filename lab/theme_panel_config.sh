#!/bin/sh
# Minimal Omarchy theme -> waybar config/style adapter (POSIX sh + awk only,
# no Python, no command evaluation of the theme file).
#
# Usage: theme_panel_config.sh COLORS_TOML OUTDIR [HEIGHT]
# Reads only the bounded key = "#RRGGBB" lines for background, foreground and
# accent from the pinned Omarchy theme's colors.toml and writes:
#   OUTDIR/config.json  (one top layer bar, height 24, two static modules)
#   OUTDIR/style.css    (background/foreground/accent from the theme)
#
# The modules are deliberately static (no clock, no script, interval 0) so the
# rendered panel pixels are deterministic across worker recovery tests.
set -eu

colors="${1:?usage: theme_panel_config.sh COLORS_TOML OUTDIR [HEIGHT]}"
outdir="${2:?usage: theme_panel_config.sh COLORS_TOML OUTDIR [HEIGHT]}"
height="${3:-24}"

get_color() {
    awk -v key="$1" '
        BEGIN { FS = "=" }
        {
            line = $0
            sub(/^[[:space:]]+/, "", line)
            if (line ~ /^#/) next
            if (index(line, "=") == 0) next
            k = substr(line, 1, index(line, "=") - 1)
            gsub(/[[:space:]]/, "", k)
            if (k != key) next
            v = substr(line, index(line, "=") + 1)
            gsub(/["[:space:]]/, "", v)
            print v
            exit
        }
    ' "$colors"
}

valid_hex() {
    case "$1" in
        \#[0-9a-fA-F][0-9a-fA-F][0-9a-fA-F][0-9a-fA-F][0-9a-fA-F][0-9a-fA-F]) return 0 ;;
        *) return 1 ;;
    esac
}

bg="$(get_color background)"
fg="$(get_color foreground)"
accent="$(get_color accent)"
if ! valid_hex "$bg" || ! valid_hex "$fg" || ! valid_hex "$accent"; then
    echo "theme_panel_config: invalid or missing theme colors (bg=$bg fg=$fg accent=$accent)" >&2
    exit 2
fi
case "$height" in
    ''|*[!0-9]*) echo "theme_panel_config: invalid height: $height" >&2; exit 2 ;;
esac

mkdir -p "$outdir"
cat > "$outdir/config.json" <<EOF
{
  "layer": "top",
  "position": "top",
  "height": $height,
  "spacing": 0,
  "margin-top": 0,
  "margin-left": 0,
  "margin-right": 0,
  "margin-bottom": 0,
  "modules-left": ["custom/pikes"],
  "modules-center": [],
  "modules-right": ["custom/theme"],
  "custom/pikes": {
    "format": "PIKES",
    "tooltip": false,
    "interval": 0
  },
  "custom/theme": {
    "format": "M1.3",
    "tooltip": false,
    "interval": 0
  }
}
EOF
cat > "$outdir/style.css" <<EOF
* {
  font-family: "DejaVu Sans Mono";
  font-size: 11px;
  border: none;
  border-radius: 0;
  box-shadow: none;
  text-shadow: none;
}
window#waybar {
  background-color: $bg;
  color: $fg;
}
window#waybar.top {
  background-color: $bg;
  color: $fg;
}
#custom-pikes {
  color: $bg;
  background-color: $accent;
  padding: 0 16px;
}
#custom-theme {
  color: $bg;
  background-color: $fg;
  padding: 0 16px;
}
EOF
printf '%s\n' "$outdir/config.json"
