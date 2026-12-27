#!/usr/bin/env bash
# Install letocons for the current user (Arch / Omarchy / Hyprland).
#   scripts/install.sh                      build + install binary, seed demo DB on first run
#   scripts/install.sh --timer              install + enable the daily reminder timer
#   scripts/install.sh --hyprland           add the floating window rule and SUPER+ALT+L binding
#   scripts/install.sh --no-build           reuse target/release binaries
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WITH_TIMER=0
WITH_HYPRLAND=0
DO_BUILD=1

usage() {
    sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
    case "$1" in
        --timer) WITH_TIMER=1; shift ;;
        --hyprland) WITH_HYPRLAND=1; shift ;;
        --no-build) DO_BUILD=0; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done

BIN_DIR="${HOME}/.local/bin"
BIN="${BIN_DIR}/letocons"
DATA_DIR="${LETOCONS_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/letocons}"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}"

echo "==> letocons install from ${ROOT}"
if [ "$DO_BUILD" = 1 ]; then
    (cd "$ROOT" && cargo build --release -p letocons -p letocons-gui)
fi
if [ ! -x "$ROOT/target/release/letocons" ] || [ ! -x "$ROOT/target/release/letocons-gui" ]; then
    echo "target/release/letocons or letocons-gui not found; build first" >&2
    exit 1
fi
mkdir -p "$BIN_DIR"
install -m 0755 "$ROOT/target/release/letocons" "$BIN"
install -m 0755 "$ROOT/target/release/letocons-gui" "${BIN_DIR}/letocons-gui"
echo "==> binaries: ${BIN} and ${BIN_DIR}/letocons-gui"
APP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$APP_DIR"
install -m 0644 "$ROOT/contrib/desktop/letocons.desktop" "${APP_DIR}/letocons.desktop"
echo "==> desktop launcher: ${APP_DIR}/letocons.desktop"

if [ ! -f "${DATA_DIR}/letocons.db" ]; then
    echo "==> no database yet: seeding neutral demo meters (the TUI also seeds on first launch)"
    "$BIN" seed
else
    echo "==> existing database kept: ${DATA_DIR}/letocons.db"
fi

if [ "$WITH_TIMER" = 1 ]; then
    UNIT_DIR="${CONFIG_DIR}/systemd/user"
    mkdir -p "$UNIT_DIR"
    install -m 0644 "$ROOT/contrib/systemd/letocons-remind.service" "$UNIT_DIR/letocons-remind.service"
    install -m 0644 "$ROOT/contrib/systemd/letocons-remind.timer" "$UNIT_DIR/letocons-remind.timer"
    if command -v systemctl >/dev/null 2>&1; then
        systemctl --user daemon-reload
        systemctl --user enable --now letocons-remind.timer
        echo "==> daily reminder timer enabled (09:00 local, catches up if the machine was off)"
        systemctl --user list-timers letocons-remind.timer --no-pager 2>/dev/null | sed -n '1,3p' || true
    else
        echo "systemctl not found; units copied to ${UNIT_DIR}" >&2
    fi
fi

if [ "$WITH_HYPRLAND" = 1 ]; then
    HYPR_DIR="${CONFIG_DIR}/hypr"
    mkdir -p "$HYPR_DIR"
    install -m 0644 "$ROOT/contrib/hypr/letocons.lua" "$HYPR_DIR/letocons.lua"
    if ! grep -q 'require("hypr.letocons")' "$HYPR_DIR/hyprland.lua" 2>/dev/null; then
        if [ -f "$HYPR_DIR/hyprland.lua" ]; then
            cp "$HYPR_DIR/hyprland.lua" "$HYPR_DIR/hyprland.lua.bak.$(date +%s)"
            if grep -q '^-- Added by hyprmoncfg' "$HYPR_DIR/hyprland.lua"; then
                awk 'BEGIN{added=0} /^-- Added by hyprmoncfg/ && !added {print "require(\"hypr.letocons\")"; print ""; added=1} {print}' \
                    "$HYPR_DIR/hyprland.lua" > "$HYPR_DIR/hyprland.lua.tmp" && mv "$HYPR_DIR/hyprland.lua.tmp" "$HYPR_DIR/hyprland.lua"
            else
                printf '\nrequire("hypr.letocons")\n' >> "$HYPR_DIR/hyprland.lua"
            fi
        else
            printf 'require("hypr.letocons")\n' > "$HYPR_DIR/hyprland.lua"
        fi
    fi
    if command -v hyprctl >/dev/null 2>&1 && [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]; then
        hyprctl reload >/dev/null 2>&1 || true
        sleep 0.4
        errors="$(hyprctl configerrors 2>/dev/null || true)"
        if [ -n "$errors" ] && [ "$errors" != "no errors" ]; then
            echo "==> Hyprland reports config errors:" >&2
            echo "$errors" >&2
        else
            echo "==> Hyprland config OK: SUPER + ALT + L opens letocons (floating, blur, opacity)"
        fi
    fi
fi

cat <<EOF

Done. Next steps:
  letocons-gui             open the regular desktop app (also in the app launcher as "letocons")
  letocons                 open the TUI (SUPER + ALT + L if Hyprland integration is enabled)
  letocons remind --dry-run    see which meters are missing readings today
  letocons doctor          show paths, counts and available tools
EOF
