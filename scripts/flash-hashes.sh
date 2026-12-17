#!/bin/sh
# Prints the hashes of what a USB flash writes besides the app, one "bootloader <hash>" and one
# "partitions <hash>" line: a change to either cannot go over Wi-Fi. scripts/flash.sh records them in
# out/usb-flash.sha256 and compares them for --wifi; scripts/ha-dev.sh compares them too.
# Usage: scripts/flash-hashes.sh BOOTLOADER
set -eu
[ $# -eq 1 ] && [ -f "$1" ] || { echo "usage: $0 BOOTLOADER" >&2; exit 2; }
cd "$(dirname "$0")/.."
hash_of() { shasum -a 256 "$1" | cut -d' ' -f1; }
# The bootloader image carries the time it was built (the 24 bytes at offset 72) and, at its end, the
# checksum byte and SHA-256 that cover them, so a rebuild of the same source changes both. The hash
# leaves them out: a rebuild gives the same hash, a change of code or config does not.
bootloader_hash() {
    size=$(wc -c < "$1")
    { head -c 72 "$1"; tail -c +97 "$1" | head -c $((size - 33 - 96)); } | shasum -a 256 | cut -d' ' -f1
}
printf 'bootloader %s\npartitions %s\n' "$(bootloader_hash "$1")" "$(hash_of firmware/partitions.csv)"
