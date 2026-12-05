#!/bin/sh
# Make .patched/i-slint-compiler: Slint's compiler from crates.io, checked against the
# checksum Cargo.lock pins, with our patches applied. Cargo.toml points [patch] at it.
set -eu
cd "$(dirname "$0")/.."
name=i-slint-compiler version=1.19.1
sum=1667da24d1930e9f28e41a987e74611c6c923598d7c67a338ed585ad8b43a900
dir=.patched/$name
rm -rf "$dir" && mkdir -p .patched
crate=.patched/$name-$version.crate
curl -sfL -o "$crate" "https://static.crates.io/crates/$name/$name-$version.crate"
echo "$sum  $crate" | shasum -a 256 -c - >/dev/null || { echo "checksum mismatch for $crate" >&2; exit 1; }
tar -xzf "$crate" -C .patched && mv ".patched/$name-$version" "$dir" && rm "$crate"
for p in patches/$name-$version-*.patch; do
  patch -s -p1 -d "$dir" < "$p"
done
echo "patched $dir"
