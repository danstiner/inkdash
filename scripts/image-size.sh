#!/bin/sh
# Print the firmware image's size against its 7 MB OTA slot, and fail if it leaves less than
# 1 MB of the slot free, or passes firmware/image-budget.
# Usage: scripts/image-size.sh
set -eu
slot=7340032
ceiling=$((slot - 1048576))

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

elf=firmware/target/xtensa-esp32s3-espidf/release/firmware
bin=$(mktemp)
trap 'rm -f "$bin"' EXIT
espflash save-image --chip esp32s3 --flash-size 32mb --partition-table firmware/partitions.csv "$elf" "$bin" >/dev/null
size=$(wc -c < "$bin" | tr -d ' ')
echo "image: $size of $slot ($((size * 100 / slot)) %), $((ceiling - size)) bytes below the 1 MB headroom line"
if [ "$size" -gt "$ceiling" ]; then
    echo "error: the image is $((size - ceiling)) bytes over $ceiling, the slot less 1 MB." >&2
    exit 1
fi
budget=$(grep -v '^#' firmware/image-budget)
if [ "$size" -gt "$budget" ]; then
    echo "error: the image is $((size - budget)) bytes over firmware/image-budget ($budget)." >&2
    exit 1
fi
