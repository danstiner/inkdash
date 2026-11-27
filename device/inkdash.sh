#!/bin/sh
# Runs on the reMarkable 2: swap the reMarkable UI (xochitl) for inkdash, and
# bring the UI back when inkdash exits (menu > Exit, Ctrl-C, or a crash).
#
#   ./inkdash.sh                       the 800x480 dashboard, filling the screen
#   ./inkdash.sh --simulate-inches 7.3 the 7.3" target screen at its real size
#
# Settings come from $INKDASH_CONF (default /home/root/.config/inkdash/inkdash.conf)
# when that file exists; see inkdash.conf.example. INKDASH_DRY_RUN=1 prints the
# command that would run and exits.

# Read the config before cd, so a relative INKDASH_CONF is relative to the caller.
CONF="${INKDASH_CONF:-/home/root/.config/inkdash/inkdash.conf}"
if [ -f "$CONF" ]; then
  . "$CONF"
fi
export INKDASH_TOKEN

# The example config ships with placeholders; refuse to run until they are replaced.
placeholder=
case "${INKDASH_TOKEN:-}" in PASTE_DASHBOARD_TOKEN_HERE) placeholder=1 ;; esac
case "${INKDASH_DATA:-}" in *HA_VM_ADDRESS*) placeholder=1 ;; esac
if [ -n "$placeholder" ]; then
  echo "inkdash: edit $CONF first" >&2
  exit 1
fi

cd "$(dirname "$0")"

# Order: --data, then INKDASH_ARGS (split on spaces on purpose), then our arguments.
if [ -n "${INKDASH_DATA:-}" ]; then
  set -- --data "$INKDASH_DATA" $INKDASH_ARGS "$@"
else
  set -- $INKDASH_ARGS "$@"
fi

# Keep the tablet awake while inkdash runs, if systemd-inhibit is there.
if command -v systemd-inhibit >/dev/null 2>&1; then
  set -- systemd-inhibit --what=sleep:idle --who=inkdash --why="dashboard running" \
    ./inkdash -platform epaper "$@"
else
  set -- ./inkdash -platform epaper "$@"
fi

if [ "${INKDASH_DRY_RUN:-}" = 1 ]; then
  echo "$*"
  exit 0
fi

trap 'exit 130' INT TERM
# Under the boot unit, systemd stops xochitl and restarts it (ExecStopPost).
if [ "${INKDASH_UNDER_SYSTEMD:-}" != 1 ]; then
  trap 'systemctl start xochitl' EXIT
  systemctl stop xochitl
fi

# From https://developer.remarkable.com/documentation/qt_epaper
export QT_QUICK_BACKEND=epaper
export QT_QPA_EVDEV_TOUCHSCREEN_PARAMETERS="rotate=180:invertx"   # rM2 touch orientation

"$@"
