#!/bin/sh
# Make .patched/<crate>: each crate in patches/ downloaded from crates.io, checked against the
# checksum the root Cargo.lock pins, and patched. firmware/Cargo.toml points [patch] at them.
# A patch's file name is <crate>-<version>-<what>.patch.
# Usage: scripts/patch-crates.sh [--check]
# --check exits 0 when .patched/ was made from the current Cargo.lock and patches, else 1.
set -eu
cd "$(dirname "$0")/.."

if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum "$1" | cut -d' ' -f1; }
else
    sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
fi

# Names the Cargo.lock and patches .patched/ is made from.
inputs() { cat Cargo.lock patches/*.patch 2>/dev/null | sha256_stdin; }
if command -v sha256sum >/dev/null 2>&1; then
    sha256_stdin() { sha256sum | cut -d' ' -f1; }
else
    sha256_stdin() { shasum -a 256 | cut -d' ' -f1; }
fi

if [ "${1:-}" = --check ]; then
    [ -f .patched/.stamp ] && [ "$(cat .patched/.stamp)" = "$(inputs)" ]
    exit
fi

# The checksum Cargo.lock holds for NAME at VERSION.
locked() {
    awk -v n="$1" -v v="$2" '
        /^\[\[package\]\]/ { name = ""; ver = "" }
        $1 == "name" { name = $3; gsub(/"/, "", name) }
        $1 == "version" { ver = $3; gsub(/"/, "", ver) }
        $1 == "checksum" && name == n && ver == v { gsub(/"/, "", $3); print $3; exit }
    ' Cargo.lock
}

# Whether firmware/Cargo.lock builds NAME at VERSION (a patched crate has no checksum there).
built() {
    awk -v n="$1" -v v="$2" '
        /^\[\[package\]\]/ { name = "" }
        $1 == "name" { name = $3; gsub(/"/, "", name) }
        $1 == "version" && name == n { ver = $3; gsub(/"/, "", ver); if (ver == v) found = 1 }
        END { exit !found }
    ' firmware/Cargo.lock
}

rm -rf .patched
mkdir -p .patched
found=
for patch in patches/*.patch; do
    if [ ! -e "$patch" ]; then
        echo "error: patches/ holds no .patch files." >&2
        exit 1
    fi
    found=1
    base=$(basename "$patch" .patch)
    case $base in
        *-[0-9]*.[0-9]*.[0-9]*-*) ;;
        *) echo "error: $patch is not named <crate>-<X.Y.Z>-<what>.patch." >&2; exit 1 ;;
    esac
    # Name and version: the first "-<digit>" starts the version, the next "-" ends it.
    name=$(printf '%s' "$base" | sed -E 's/^(.*)-[0-9]+\.[0-9]+\.[0-9]+-.*$/\1/')
    version=$(printf '%s' "$base" | sed -E 's/^.*-([0-9]+\.[0-9]+\.[0-9]+)-.*$/\1/')
    sum=$(locked "$name" "$version")
    if [ -z "$sum" ]; then
        echo "error: $patch is for $name $version, which Cargo.lock does not hold." >&2
        exit 1
    fi
    if ! built "$name" "$version"; then
        echo "error: $patch is for $name $version, which firmware/Cargo.lock does not build." >&2
        exit 1
    fi
    dir=.patched/$name
    if [ -f "$dir.version" ] && [ "$(cat "$dir.version")" != "$version" ]; then
        echo "error: patches/ holds $name at two versions; [patch] can only point at one." >&2
        exit 1
    fi
    # .patched/ starts empty, so a crate is unpacked once and each of its patches then applies.
    if [ ! -d "$dir" ]; then
        crate=.patched/$name-$version.crate
        curl -sfL --retry 3 -o "$crate" "https://static.crates.io/crates/$name/$name-$version.crate" || {
            echo "error: could not download $name $version." >&2
            exit 1
        }
        if [ "$(sha256 "$crate")" != "$sum" ]; then
            echo "error: $crate does not match the checksum in Cargo.lock." >&2
            exit 1
        fi
        tar -xzf "$crate" -C .patched
        mv ".patched/$name-$version" "$dir"
        rm "$crate"
        printf '%s\n' "$version" > "$dir.version"
    fi
    patch -s -p1 -d "$dir" < "$patch"
    echo "patched $dir with $base"
done
inputs > .patched/.stamp
