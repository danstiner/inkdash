#!/usr/bin/env bash
# Writes out/inkdash-addon/: the add-on's app files, a static musl binary and the release it
# hands out, ready to copy into Home Assistant's local add-ons folder.
# The release is a directory of app.bin and locale packs, by default out/release from
# scripts/release.sh (which needs the ESP toolchain); pass another as the argument. A missing or
# empty one stops the bundle.
set -euo pipefail
cd "$(dirname "$0")/.."

target=x86_64-unknown-linux-musl
out=out/inkdash-addon
release=${1:-out/release}
if [ ! -f "$release/app.bin" ] || ! ls "$release"/locale-*.pack >/dev/null 2>&1; then
    echo "error: $release has no app.bin and locale pack; run scripts/release.sh or name a release directory." >&2
    exit 1
fi

# rust-lld and Rust's own C runtime link it; no cross C compiler is needed.
RUSTFLAGS="${RUSTFLAGS:-} -C linker=rust-lld -C link-self-contained=yes -C relocation-model=static" \
    cargo build --release --locked -p addon --target "$target"

rm -rf "$out"
mkdir -p "$out"
cp addon/config.yaml addon/Dockerfile addon/DOCS.md "$out/"
cp -R "$release" "$out/release"
cp "target/$target/release/addon" "$out/inkdash-addon"
echo "wrote $out"
