#!/usr/bin/env bash
# Builds the firmware and writes this tree's release to DIR (default out/release/): app.bin, the
# app image espflash saves from the ELF, and the English locale pack the same build made. It needs the
# ESP toolchain, like scripts/flash.sh, whose build steps it follows.
# Usage: scripts/release.sh [DIR]
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-out/release}

scripts/patch-crates.sh --check || scripts/patch-crates.sh
messages=$(mktemp)
trap 'rm -f "$messages"' EXIT
(cd firmware && cargo build --release --locked --message-format=json-render-diagnostics) > "$messages"
elf=firmware/target/xtensa-esp32s3-espidf/release/firmware
# The pack comes from this build's cargo output: the newest out dir would be an old build's.
ui_dir=$(grep -F '"reason":"build-script-executed"' "$messages" | grep -F -- '/crates/ui#' \
    | sed 's/.*"out_dir":"\([^"]*\)".*/\1/' | tail -n 1) || true
pack=${ui_dir:+$ui_dir/locale-en.pack}
if [ ! -f "${pack:-}" ]; then
    echo "error: this build's locale pack is missing: ${pack:-no out dir in the cargo output}." >&2
    exit 1
fi

# Only a release's own files are replaced, so a wrong DIR loses nothing else.
mkdir -p "$out"
rm -f "$out/app.bin" "$out"/locale-*.pack
# Flash mode and speed as scripts/flash.sh writes them (sdkconfig.defaults), so the image matches.
espflash save-image --chip esp32s3 -f 80mhz -m qio --flash-size 32mb --partition-table firmware/partitions.csv "$elf" "$out/app.bin" >/dev/null
cp "$pack" "$out/locale-en.pack"
echo "wrote $out"
