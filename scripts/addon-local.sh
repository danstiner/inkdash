#!/bin/bash
# Runs the add-on on this machine for the Wi-Fi development loop: it offers the release in
# out/release (app and packs, updates "all") to a device provisioned with this machine as its
# host. It logs to the terminal and to out/addon-local.log, which `scripts/flash.sh --wifi` reads.
# It restarts the add-on when out/release/app.bin changes, since the add-on reads the release at
# start; `flash.sh --wifi` moves the app in last.
# The device token comes from ~/.inkdash-options.json (override: OPTIONS), through a private
# options file that is removed on exit. The token is never printed. Home Assistant is not used:
# the add-on gets a fixed time zone, so no Home Assistant token is needed.
# Usage: scripts/addon-local.sh
# Environment: OPTIONS (the options file to take device_token from), PORT (default 8766),
# CLOCK_SKEW_S (seconds, may be negative: skews the clock sent to the device; its dates stay on
# the real clock, so near midnight they can disagree with its clock).
set -eu
# Never trace: the options file holds the token.
set +x

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
options=${OPTIONS:-$HOME/.inkdash-options.json}
release=out/release
log=out/addon-local.log
pidfile=out/addon-local.pid

command -v jq > /dev/null || { echo "error: this needs jq." >&2; exit 1; }
[ -f "$options" ] || { echo "error: the options file is missing; set OPTIONS or create ~/.inkdash-options.json." >&2; exit 1; }
if [ ! -f "$release/app.bin" ]; then
    echo "error: $release has no release; run scripts/release.sh first." >&2
    exit 1
fi

umask 077
work=$(mktemp -d)
mkdir -p out
addon=
tailer=
cleanup() {
    [ -z "$addon" ] || kill "$addon" 2> /dev/null || true
    [ -z "$tailer" ] || kill "$tailer" 2> /dev/null || true
    [ "$(cat "$pidfile" 2> /dev/null)" != "$$" ] || rm -f "$pidfile"
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# The pid file is taken before the build, atomically; one that names no live addon-local.sh (left
# by a kill -9) is stale and replaced.
running() {
    case $(ps -o command= -p "${1:-0}" 2> /dev/null) in
        *addon-local.sh*) return 0 ;;
    esac
    return 1
}
if ! (set -C; echo $$ > "$pidfile") 2> /dev/null; then
    if running "$(cat "$pidfile" 2> /dev/null)"; then
        echo "error: the add-on is already running (pid $(cat "$pidfile"))." >&2
        exit 1
    fi
    rm -f "$pidfile"
    if ! (set -C; echo $$ > "$pidfile") 2> /dev/null; then
        echo "error: cannot take $pidfile." >&2
        exit 1
    fi
fi

# The token goes from one file to another, never through a command line.
jq '{device_token, log_level: "info", updates: "all"}' "$options" > "$work/options.json" 2> /dev/null || {
    echo "error: the options file is not readable JSON." >&2
    exit 1
}
if [ "$(jq -r '.device_token | type' "$work/options.json")" != string ]; then
    echo "error: the options file has no device_token." >&2
    exit 1
fi
printf '{"time_zone": "UTC"}\n' > "$work/home.json"
mkdir -p out/addon-data

cargo build --release --locked -p addon
bin=target/release/addon

# The log is appended to, so a reader holding a line count stays right across restarts.
touch "$log"
tail -n 0 -f "$log" &
tailer=$!

# A signature of the release's app: a change means a new build was moved in.
stamp() { stat -f '%m:%z' "$release/app.bin" 2> /dev/null || echo none; }
while :; do
    seen=$(stamp)
    "$bin" --options "$work/options.json" --data out/addon-data --home "$work/home.json" \
        --release "$release" --port "${PORT:-8766}" \
        ${CLOCK_SKEW_S:+--dev-clock-skew-s "$CLOCK_SKEW_S"} >> "$log" 2>&1 &
    addon=$!
    while kill -0 "$addon" 2> /dev/null; do
        if [ "$(stamp)" != "$seen" ]; then
            sleep 1
            echo "INFO: addon-local: the release changed; restarting the add-on" >> "$log"
            kill "$addon" 2> /dev/null || true
            wait "$addon" 2> /dev/null || true
            break
        fi
        sleep 1
    done
    # It ended, by itself or killed for a new release.
    if wait "$addon"; then status=0; else status=$?; fi
    addon=
    [ "$(stamp)" != "$seen" ] && continue
    exit "$status"
done
