#!/bin/sh
# Runs on the reMarkable 2: swap the reMarkable UI (xochitl) for inkdash, and
# bring the UI back when inkdash exits (menu > Exit, Ctrl-C, or a crash).
#
#   ./inkdash.sh                       the 800x480 dashboard, filling the screen
#   ./inkdash.sh --simulate-inches 7.3 the 7.3" target screen at its real size
cd "$(dirname "$0")"

trap 'systemctl start xochitl' EXIT
trap 'exit 130' INT TERM
systemctl stop xochitl

# From https://developer.remarkable.com/documentation/qt_epaper
export QT_QUICK_BACKEND=epaper
export QT_QPA_EVDEV_TOUCHSCREEN_PARAMETERS="rotate=180:invertx"   # rM2 touch orientation

./inkdash -platform epaper "$@"
