#!/usr/bin/env bash
# Writes out/inkdash-next-addon/: the add-on's app files and a static musl binary,
# ready to copy into Home Assistant's local add-ons folder.
set -euo pipefail
cd "$(dirname "$0")/.."

target=x86_64-unknown-linux-musl
out=out/inkdash-next-addon

# rust-lld and Rust's own C runtime link it; no cross C compiler is needed.
RUSTFLAGS="${RUSTFLAGS:-} -C linker=rust-lld -C link-self-contained=yes -C relocation-model=static" \
    cargo build --release --locked -p addon --target "$target"

rm -rf "$out"
mkdir -p "$out"
cp addon/config.yaml addon/Dockerfile addon/DOCS.md "$out/"
cp "target/$target/release/addon" "$out/inkdash-addon"
echo "wrote $out"
