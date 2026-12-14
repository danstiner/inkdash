#!/bin/sh
# Build the firmware, flash it to the E1003 and record SECONDS of its log in out/device.log.
# Usage: scripts/flash.sh [--first] [SECONDS]
#        scripts/flash.sh --wifi [SECONDS]
# Environment: FEATURES (cargo features to build with), LOG (the log's path), UNTIL (a line
# that ends the recording early, as a regular expression), PACK (a file to write to the locale
# partition instead of the build's pack, to see how the device copes with a damaged or empty
# one; it must fit the partition as the build's pack must. A file of 0xFF bytes stands in for an
# erased partition, and 4096 of them suffice, since the pack's magic is in the first sector).
# It never erases nvs: the settings scripts/provision.sh wrote live there.
# It flashes the bootloader esp-idf-sys built, which has app rollback; espflash's own does not.
# It also writes the English locale pack this build made to the locale partition; espflash skips
# the write when the flash already holds the same pack (its checksum matches) and verifies it
# after writing. The first 8 bytes of the pack's 16-byte id, in hex, go to out/locale.id.
# The partition table is written on every flash.
# Every flash erases otadata, so the image flashed is the one that boots.
# --first also erases coredump and log, which an earlier layout may have left data in.
# --wifi does not flash: it builds, hands the release to the add-on that scripts/addon-local.sh
# runs (moving the files into out/release, app last) and waits up to SECONDS (default 600) for the
# add-on's log to show the device on this build's app, confirmed. It refuses when the bootloader or
# the partition table differs from the last USB flash, which out/usb-flash.sha256 records. PACK
# and FEATURES do not go with it. Packs: set WAIT_PACK=1 to wait for this build's pack in use too
# (needs the add-on to offer packs).
set -eu

first=
wifi=
seconds=
for arg in "$@"; do
    case "$arg" in
        --first) first=1 ;;
        --wifi) wifi=1 ;;
        ''|*[!0-9]*) echo "usage: $0 [--first] [SECONDS]" >&2; echo "       $0 --wifi [SECONDS]" >&2; exit 2 ;;
        *) seconds=$arg ;;
    esac
done
if [ -n "$wifi" ] && [ -n "$first" ]; then
    echo "error: --first is a USB flash; it does not go with --wifi." >&2
    exit 2
fi
if [ -n "$wifi" ]; then
    seconds=${seconds:-600}
else
    seconds=${seconds:-30}
fi

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

addon_log=out/addon-local.log
addon_pid=out/addon-local.pid
# Whether the pid file names a live scripts/addon-local.sh; a stale file left by a kill -9 does not count.
addon_running() {
    pid=$(cat "$addon_pid" 2> /dev/null) || return 1
    [ -n "$pid" ] || return 1
    case $(ps -o command= -p "$pid" 2> /dev/null) in
        *addon-local.sh*) return 0 ;;
    esac
    return 1
}
if [ -n "$wifi" ]; then
    if [ -n "${FEATURES:-}" ] || [ -n "${PACK:-}" ]; then
        echo "error: FEATURES and PACK are for USB flashes; --wifi sends the product build." >&2
        exit 2
    fi
    if [ ! -f out/usb-flash.sha256 ]; then
        echo "error: no USB flash is recorded in out/usb-flash.sha256; flash over USB once first." >&2
        exit 1
    fi
    if ! addon_running; then
        echo "error: the add-on is not running; start scripts/addon-local.sh in another terminal." >&2
        exit 1
    fi
fi

scripts/patch-crates.sh --check || scripts/patch-crates.sh
messages=$(mktemp)
monitor=
trap 'kill "$monitor" 2>/dev/null || true; rm -f "$messages"' EXIT
trap 'exit 130' INT TERM
(cd firmware && cargo build --release --message-format=json-render-diagnostics ${FEATURES:+--features "$FEATURES"}) > "$messages"
# A feature build is not the product image, so only the product is held to the budget.
[ -n "${FEATURES:-}" ] || scripts/image-size.sh
elf=firmware/target/xtensa-esp32s3-espidf/release/firmware
# The out dirs of this build, from cargo's JSON messages: the newest of several would be an old build's.
out_dir_of() {
    grep -F '"reason":"build-script-executed"' "$messages" | grep -F -- "$1" \
        | sed 's/.*"out_dir":"\([^"]*\)".*/\1/' | tail -n 1
}
ui_dir=$(out_dir_of '/crates/ui#')
pack=${ui_dir:+$ui_dir/locale-en.pack}
locale_at=$(awk -F'[ ,]+' '$1 == "locale" { print $4 }' firmware/partitions.csv)
sys_dir=$(out_dir_of 'esp-idf-sys')
bootloader=${sys_dir:+$sys_dir/build/bootloader/bootloader.bin}
for file in "${pack:-}" "${bootloader:-}"; do
    if [ ! -f "$file" ]; then
        echo "error: a file of this build is missing: ${file:-no out dir in the cargo output}." >&2
        echo "Flashing without the bootloader would leave espflash's, which has no app rollback." >&2
        exit 1
    fi
done

# What a USB flash writes besides the app: a change to either cannot go over Wi-Fi.
hash_of() { shasum -a 256 "$1" | cut -d' ' -f1; }
# The bootloader image carries the time it was built (the 24 bytes at offset 72) and, at its end, the
# checksum byte and SHA-256 that cover them, so a rebuild of the same source changes both. The hash
# leaves them out: a rebuild gives the same hash, a change of code or config does not.
bootloader_hash() {
    size=$(wc -c < "$1")
    { head -c 72 "$1"; tail -c +97 "$1" | head -c $((size - 33 - 96)); } | shasum -a 256 | cut -d' ' -f1
}
flash_hashes() { printf 'bootloader %s\npartitions %s\n' "$(bootloader_hash "$bootloader")" "$(hash_of firmware/partitions.csv)"; }

if [ -n "$wifi" ]; then
    mine=$(flash_hashes)
    for part in bootloader partitions; do
        if [ "$(printf '%s\n' "$mine" | grep "^$part ")" != "$(grep "^$part " out/usb-flash.sha256)" ]; then
            echo "error: the $part changed since the last USB flash; an update over Wi-Fi cannot carry it. Flash over USB." >&2
            exit 1
        fi
    done
    staging=out/release.new
    scripts/release.sh "$staging"
    pack_id=$(od -An -tx1 -j4 -N8 "$staging/locale-en.pack" | tr -d ' \n')
    mkdir -p out/release
    # The log's length now, so only lines the move causes are read.
    from=$(($(wc -l < "$addon_log") + 1))
    # Packs the new release lacks go; the staged ones replace their namesakes.
    for file in out/release/locale-*.pack; do
        [ -f "$staging/${file##*/}" ] || rm -f "$file"
    done
    for file in "$staging"/locale-*.pack; do mv "$file" out/release/; done
    mv "$staging/app.bin" out/release/app.bin
    rmdir "$staging"
    echo "release moved to out/release; waiting up to $seconds s for the device."
    [ "${WAIT_PACK:-0}" = 1 ] || echo "note: waiting for the app only; the device's pack is not checked until packs update over Wi-Fi."

    # The add-on restarts on the new app and logs the release it read; the app's id is there.
    waited=0
    app_id=
    while [ -z "$app_id" ]; do
        if ! addon_running; then
            echo "error: the add-on stopped; see $addon_log." >&2
            exit 1
        fi
        app_id=$(tail -n "+$from" "$addon_log" | sed -n 's/^INFO: release: app \([0-9a-f]*\) .*/\1/p' | tail -n 1)
        if [ -z "$app_id" ]; then
            if [ "$waited" -ge 60 ]; then
                echo "error: the add-on did not read the new release in 60 s; see $addon_log." >&2
                exit 1
            fi
            sleep 1
            waited=$((waited + 1))
        fi
    done
    if ! tail -n "+$from" "$addon_log" | grep -q "^INFO: release: .* en $pack_id"; then
        echo "error: the add-on's release does not hold this build's pack; see $addon_log." >&2
        exit 1
    fi
    echo "the add-on holds app $app_id."
    # Confirmed, or a build flashed over USB, which reports no rollback state: either way it runs this app.
    want=", app $app_id on [^,]*, (confirmed|no rollback state); locale "
    [ "${WAIT_PACK:-0}" != 1 ] || want="$want.* $pack_id, in use"
    while :; do
        if tail -n "+$from" "$addon_log" | grep -qE "^INFO: device .*$want"; then
            if tail -n "+$from" "$addon_log" | grep -q "^INFO: update: .* took app $app_id "; then
                echo "the device took app $app_id and runs it."
            else
                echo "the device already runs app $app_id; nothing needed updating."
            fi
            exit 0
        fi
        if ! addon_running; then
            echo "error: the add-on stopped; see $addon_log." >&2
            exit 1
        fi
        if [ "$waited" -ge "$seconds" ]; then
            echo "error: the device did not show app $app_id confirmed within $seconds s; see $addon_log." >&2
            echo "Is it powered, in range, and provisioned with this machine as its host?" >&2
            exit 1
        fi
        sleep 2
        waited=$((waited + 2))
    done
fi

if [ -n "${PACK:-}" ]; then
    [ -f "$PACK" ] || { echo "error: PACK=$PACK is not a file." >&2; exit 1; }
    pack=$PACK
    echo "warning: writing $PACK to the locale partition instead of this build's pack." >&2
fi

if [ -n "${ESPFLASH_PORT:-}" ]; then
    port=$ESPFLASH_PORT
else
    ports=$(ls /dev/cu.wchusbserial* 2>/dev/null || true)
    count=$(printf '%s' "$ports" | grep -c . || true)
    if [ "$count" -ne 1 ]; then
        echo "error: expected exactly one /dev/cu.wchusbserial* port, found $count." >&2
        echo "ports found: ${ports:-none matching /dev/cu.wchusbserial*}" >&2
        echo "Is the E1003 plugged in, and the CH340 driver installed? Or set ESPFLASH_PORT." >&2
        exit 1
    fi
    port=$ports
fi

# A monitor left running holds the port.
for pid in $(lsof -t "$port" 2>/dev/null || true); do
    case $(ps -o command= -p "$pid") in
        *espflash*) kill "$pid" 2>/dev/null || true ;;
    esac
done
sleep 1

# The pack must fit its partition. It is written without a reset, so the old app does not
# boot between the steps; espflash skips a write whose checksum already matches.
locale_room=$(awk -F'[ ,]+' '$1 == "locale" { print $5 }' firmware/partitions.csv)
pack_size=$(wc -c < "$pack")
if [ "$pack_size" -gt "$((locale_room))" ]; then
    echo "error: the locale pack is $pack_size bytes; the locale partition holds $((locale_room))." >&2
    exit 1
fi
mkdir -p out
od -An -tx1 -j4 -N8 "$pack" | tr -d ' \n' > out/locale.id
espflash write-bin --after no-reset -p "$port" -B 230400 "$locale_at" "$pack"

if [ -n "$first" ]; then
    set -- --erase-parts otadata,coredump,log
else
    set -- --erase-parts otadata
fi
# The flash runs in QIO at 80 MHz (matches sdkconfig.defaults); espflash otherwise writes DIO at 40.
espflash flash -f 80mhz -m qio -p "$port" -B 230400 --bootloader "$bootloader" --partition-table firmware/partitions.csv "$@" "$elf"

flash_hashes > out/usb-flash.sha256

log=${LOG:-out/device.log}
mkdir -p "$(dirname "$log")"
: > "$log"
espflash monitor -p "$port" --non-interactive --elf "$elf" > "$log" 2>&1 &
monitor=$!
waited=0
while [ "$waited" -lt "$seconds" ]; do
    if [ -n "${UNTIL:-}" ] && grep -aqE -- "$UNTIL" "$log"; then
        break
    fi
    sleep 1
    waited=$((waited + 1))
done
kill "$monitor" 2>/dev/null || true
wait "$monitor" 2>/dev/null || true

# Leave out the ROM and ESP-IDF boot messages; keep our own lines, warnings and errors.
grep -Ev '^(ESP-ROM|Build:|rst:|SPIWP|mode:|load:|entry |Hash)|^I \([0-9]+\) (boot|cpu_start|esp_psram|spi_flash|heap_init|app_init|efuse_init|octal_psram|main_task|sleep_gpio|esp_image|clk|gpio|pp|net80211|phy_init|ota|boot_comm)' "$log" || true
