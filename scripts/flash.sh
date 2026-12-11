#!/bin/sh
# Build the firmware, flash it to the E1003 and record SECONDS of its log in out/device.log.
# Usage: scripts/flash.sh [--first] [SECONDS]
# Environment: FEATURES (cargo features to build with), LOG (the log's path), UNTIL (a line
# that ends the recording early, as a regular expression).
# It never erases nvs: the settings scripts/provision.sh wrote live there.
# It flashes the bootloader esp-idf-sys built, which has app rollback; espflash's own does not.
# Every flash erases otadata, so the image flashed is the one that boots.
# --first also erases coredump and log, which an earlier layout may have left data in.
set -eu

first=
seconds=30
for arg in "$@"; do
    case "$arg" in
        --first) first=1 ;;
        ''|*[!0-9]*) echo "usage: $0 [--first] [SECONDS]" >&2; exit 2 ;;
        *) seconds=$arg ;;
    esac
done

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

scripts/patch-crates.sh --check || scripts/patch-crates.sh
# Cargo names the esp-idf-sys build directory this build used, in its JSON messages.
messages=$(mktemp)
trap 'rm -f "$messages"' EXIT
(cd firmware && cargo build --release --message-format=json-render-diagnostics ${FEATURES:+--features "$FEATURES"}) > "$messages"
# A feature build is not the product image, so only the product is held to the budget.
scripts/image-size.sh || [ -n "${FEATURES:-}" ]
elf=firmware/target/xtensa-esp32s3-espidf/release/firmware
out_dir=$(sed -n '/"reason":"build-script-executed"/{/esp-idf-sys/s/.*"out_dir":"\([^"]*\)".*/\1/p;}' "$messages" | tail -n 1)
bootloader=${out_dir:+$out_dir/build/bootloader/bootloader.bin}
if [ ! -f "${bootloader:-}" ]; then
    echo "error: this build's bootloader is missing (${bootloader:-no esp-idf-sys build directory in the cargo output})." >&2
    echo "Flashing without it would leave espflash's bootloader, which has no app rollback." >&2
    exit 1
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

if [ -n "$first" ]; then
    set -- --erase-parts otadata,coredump,log
else
    set -- --erase-parts otadata
fi
# The flash runs in QIO at 80 MHz (matches sdkconfig.defaults); espflash otherwise writes DIO at 40.
espflash flash -f 80mhz -m qio -p "$port" -B 230400 --bootloader "$bootloader" --partition-table firmware/partitions.csv "$@" "$elf"

log=${LOG:-out/device.log}
mkdir -p "$(dirname "$log")"
: > "$log"
espflash monitor -p "$port" --non-interactive --elf "$elf" > "$log" 2>&1 &
monitor=$!
trap 'kill "$monitor" 2>/dev/null || true; rm -f "$messages"' EXIT
trap 'exit 130' INT TERM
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
