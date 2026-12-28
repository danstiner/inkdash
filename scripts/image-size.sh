#!/bin/sh
# Build the plain release firmware, print the image's size against its OTA slot (the size of
# ota_0 in firmware/partitions.csv), and fail if it leaves less than 512 KB of the slot free.
# Usage: scripts/image-size.sh
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

slot=$(($(awk -F'[ ,]+' '$1 == "ota_0" { print $5 }' firmware/partitions.csv)))
ceiling=$((slot - 524288))

(cd firmware && cargo build --release --locked)
elf=firmware/target/xtensa-esp32s3-espidf/release/firmware
bin=$(mktemp)
trap 'rm -f "$bin"' EXIT
espflash save-image --chip esp32s3 --flash-size 32mb --partition-table firmware/partitions.csv "$elf" "$bin" >/dev/null
size=$(wc -c < "$bin" | tr -d ' ')
echo "image: $size of $slot ($((size * 100 / slot)) %), $((ceiling - size)) bytes below the 512 KB headroom line"
if [ "$size" -gt "$ceiling" ]; then
    echo "error: the image is $((size - ceiling)) bytes over $ceiling, the slot less 512 KB." >&2
    exit 1
fi
