#!/usr/bin/env bash
# Writes out/inkdash-addon/: the add-on's app files, a static musl binary and the release it
# hands out, ready to copy into Home Assistant's local add-ons folder.
# The release is a directory of app.bin and locale packs, by default out/release from
# scripts/release.sh (which needs the ESP toolchain); pass another as the argument. A missing or
# empty one stops the bundle.
set -euo pipefail
# A relative release is the caller's, so it is resolved before the cd.
release=${1:-}
case "$release" in /* | "") ;; *) release=$PWD/$release ;; esac
cd "$(dirname "$0")/.."
release=${release:-$PWD/out/release}

target=x86_64-unknown-linux-musl
out=out/inkdash-addon
if [ ! -f "$release/app.bin" ] || ! ls "$release"/locale-*.pack >/dev/null 2>&1; then
    echo "error: $release has no app.bin and locale pack; run scripts/release.sh or name a release directory." >&2
    exit 1
fi

# The TLS library is C, so the build needs a musl C compiler: Homebrew's
# filosottile/musl-cross/musl-cross on a Mac, musl-tools on Debian and Ubuntu.
if ! command -v x86_64-linux-musl-gcc >/dev/null && ! command -v musl-gcc >/dev/null; then
    echo "error: no musl C compiler (x86_64-linux-musl-gcc or musl-gcc); see README.md." >&2
    exit 1
fi
# rust-lld and Rust's own C runtime link it.
RUSTFLAGS="${RUSTFLAGS:-} -C linker=rust-lld -C link-self-contained=yes -C relocation-model=static" \
    cargo build --release --locked -p addon --target "$target"

rm -rf "$out"
mkdir -p "$out"
cp addon/config.yaml addon/Dockerfile addon/DOCS.md "$out/"
# Only the files the add-on reads: a stray one would stop it on the VM.
mkdir "$out/release"
cp "$release/app.bin" "$release"/locale-*.pack "$out/release/"
cp "target/$target/release/addon" "$out/inkdash-addon"
echo "wrote $out"
