#!/bin/bash
# One development cycle through the Home Assistant add-on, unplugged: builds the release, bundles the
# add-on, copies it to the app folder on the Home Assistant OS VM, rebuilds and starts it, waits for the
# device to take the new app and confirm it, then records its log lines in out/device.log.
# The add-on offers the bundled release (its `updates` option is "all"); the device takes it over Wi-Fi.
# Usage: scripts/ha-dev.sh [SECONDS]
# Environment: INKDASH_HA_SSH (required: the SSH destination of the VM, as ssh takes it, logging in as
# root; key login only), FEATURES (cargo features to build with, e.g. debug-log), UNTIL (a line that
# ends the recording early, as a regular expression), LOG (default out/device.log), WAIT (seconds to
# wait for the device's confirmation, default 600).
# Like `scripts/flash.sh --wifi` it refuses when the bootloader or the partition table differs from the
# last USB flash, which out/usb-flash.sha256 records. The add-on's log holds secrets (its options line),
# so only the lines this script needs are ever printed or written.
set -eu
# Never trace: the add-on's log holds secrets.
set +x

if [ $# -gt 1 ] || case "${1:-0}" in *[!0-9]*) true ;; *) false ;; esac; then
    echo "usage: $0 [SECONDS]" >&2
    exit 2
fi
seconds=${1:-30}
wait_for=${WAIT:-600}
host=${INKDASH_HA_SSH:-}
if [ -z "$host" ]; then
    echo "error: set INKDASH_HA_SSH to the SSH destination of the Home Assistant VM (root, key login)." >&2
    exit 2
fi

cd "$(dirname "$0")/.."
if [ ! -f out/usb-flash.sha256 ]; then
    echo "error: no USB flash is recorded in out/usb-flash.sha256; flash over USB once first." >&2
    exit 1
fi

remote() { ssh -o BatchMode=yes -o ConnectTimeout=10 "$host" "$@"; }
# The add-on's log with colour codes removed, in the shell only: it is never written out whole.
addon_log() { remote 'ha apps logs local_inkdash' 2> /dev/null | sed $'s/\x1b\\[[0-9;]*m//g' || true; }

mkdir -p out
scripts/patch-crates.sh --check || scripts/patch-crates.sh
BOOTLOADER_OUT=out/bootloader.new scripts/release.sh
mine=$(scripts/flash-hashes.sh out/bootloader.new)
rm -f out/bootloader.new
for part in bootloader partitions; do
    if [ "$(printf '%s\n' "$mine" | grep "^$part ")" != "$(grep "^$part " out/usb-flash.sha256)" ]; then
        echo "error: the $part changed since the last USB flash; an update over Wi-Fi cannot carry it. Flash over USB." >&2
        exit 1
    fi
done
scripts/addon-bundle.sh

echo "copying the add-on to the VM."
COPYFILE_DISABLE=1 tar -C out/inkdash-addon -cf - . | remote 'tar -C /local_apps/inkdash -xf -'
remote 'ha store reload && ha apps rebuild local_inkdash && ha apps start local_inkdash' > /dev/null

# The add-on logs the release it read at its start; the app's id is there, and only lines after it count.
start=0
app_id=
waited=0
while [ -z "$app_id" ]; do
    log=$(addon_log)
    start=$(printf '%s\n' "$log" | grep -n '^INFO: release: app [0-9a-f]' | tail -n 1 | cut -d: -f1) || true
    app_id=$(printf '%s\n' "$log" | sed -n 's/^INFO: release: app \([0-9a-f]*\) .*/\1/p' | tail -n 1)
    if [ -z "$app_id" ]; then
        if [ "$waited" -ge 120 ]; then
            echo "error: the add-on did not log its release in 120 s; see 'ha apps logs local_inkdash' on the VM." >&2
            exit 1
        fi
        sleep 3
        waited=$((waited + 3))
    fi
done
echo "the add-on holds app $app_id."

# The device's lines, prefix kept, after the add-on's start.
device_lines() { printf '%s\n' "$1" | tail -n "+${start:-1}" | grep -E '^[A-Z]+: .* #[0-9]+ \| ' || true; }
status_lines() { printf '%s\n' "$1" | tail -n "+${start:-1}" | grep -E '^[A-Z]+: device [^|]*firmware' || true; }

waited=0
while :; do
    log=$(addon_log)
    if status_lines "$log" | grep -qE ", app $app_id on [^,]*, confirmed"; then
        echo "the device runs app $app_id, confirmed."
        break
    fi
    if [ "$waited" -ge "$wait_for" ]; then
        echo "error: the device did not confirm app $app_id within $wait_for s." >&2
        if device_lines "$log" | grep -qi 'rollback\|rolled back'; then
            echo "The device logged a rollback; the new app was rejected." >&2
        fi
        last=$(status_lines "$log" | tail -n 1 | sed 's/^[A-Z]*: //')
        [ -z "$last" ] || echo "Its last status: $last" >&2
        case "$last" in
            *unknown* | *pending*) echo "The app is running but never confirmed (state unknown or pending)." >&2 ;;
            '') echo "The add-on logged no status for the device; is it powered, in range and provisioned to this add-on?" >&2 ;;
        esac
        exit 1
    fi
    sleep 3
    waited=$((waited + 3))
done

log_file=${LOG:-out/device.log}
mkdir -p "$(dirname "$log_file")"
echo "recording the device's lines for up to $seconds s in $log_file."
waited=0
while :; do
    device_lines "$log" > "$log_file"
    if [ -n "${UNTIL:-}" ] && grep -aqE -- "$UNTIL" "$log_file"; then
        break
    fi
    [ "$waited" -lt "$seconds" ] || break
    sleep 3
    waited=$((waited + 3))
    log=$(addon_log)
done
cat "$log_file"
