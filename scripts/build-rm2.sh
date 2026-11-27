#!/usr/bin/env bash
# Cross-compile inkdash for the reMarkable 2 inside Docker, using the official
# reMarkable SDK. Works on Apple Silicon (aarch64 SDK) and x86_64 hosts.
#
#   scripts/build-rm2.sh            -> build-rm2/inkdash (ARMv7 binary)
#
# Match SDK_VERSION to the tablet's software version (Settings > General >
# About); see https://developer.remarkable.com/links for other versions and
# set SDK_URL_AARCH64 / SDK_URL_X86_64 accordingly.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SDK_VERSION="${SDK_VERSION:-3.29.1.0}"
SDK_URL_AARCH64="${SDK_URL_AARCH64:-https://storage.googleapis.com/remarkable-codex-toolchain/3.29.1.0/remarkable-production-image-6.0.112-rm2-public-aarch64-toolchain.sh}"
SDK_URL_X86_64="${SDK_URL_X86_64:-https://storage.googleapis.com/remarkable-codex-toolchain/3.29.1.0/remarkable-production-image-6.0.112-rm2-public-x86_64-toolchain.sh}"

case "$(uname -m)" in
  arm64|aarch64) host=aarch64; platform=linux/arm64; url="$SDK_URL_AARCH64" ;;
  x86_64|amd64)  host=x86_64;  platform=linux/amd64; url="$SDK_URL_X86_64" ;;
  *) echo "unsupported host architecture: $(uname -m)" >&2; exit 1 ;;
esac

cache="$ROOT/.cache/sdk"
installer="rm2-$SDK_VERSION-$host-toolchain.sh"
image="inkdash-rm2-sdk:$SDK_VERSION-$host"

mkdir -p "$cache"
if [[ ! -f "$cache/$installer" ]]; then
  echo "==> downloading reMarkable SDK $SDK_VERSION ($host host)"
  curl -fL --progress-bar -o "$cache/$installer.part" "$url"
  mv "$cache/$installer.part" "$cache/$installer"
fi

if ! docker image inspect "$image" >/dev/null 2>&1; then
  echo "==> building SDK image $image"
  docker build --platform "$platform" -f "$ROOT/docker/rm2-sdk.Dockerfile" \
    --build-arg SDK_INSTALLER="$installer" -t "$image" "$cache"
fi

echo "==> cross-compiling"
docker run --rm --platform "$platform" -e LANG=C.UTF-8 -e LC_ALL=C.UTF-8 \
  -v "$ROOT:/src" -w /src "$image" \
  'cmake -S app -B build-rm2 -DCMAKE_BUILD_TYPE=Release \
   && cmake --build build-rm2 -j"$(nproc)" \
   && $STRIP build-rm2/inkdash'

file "$ROOT/build-rm2/inkdash" 2>/dev/null || true
echo "==> built build-rm2/inkdash; deploy with scripts/deploy.sh"
