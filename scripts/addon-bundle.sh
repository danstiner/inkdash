#!/bin/sh
# Copy the add-on as Home Assistant needs it to out/inkdash-addon/: the config, the
# Dockerfile, the docs and the package. Not the rest of addon/: dev/ holds your options
# (tokens) and the art cache, and tests/ and .venv/ only matter on this machine.
#
#   scripts/addon-bundle.sh                       # then copy out/inkdash-addon to /local_apps/inkdash (/addons before 2026)
#   scripts/addon-bundle.sh root@homeassistant.local   # or copy it there over SSH (the SSH add-on)
set -eu
cd "$(dirname "$0")/.."
out=out/inkdash-addon
rm -rf "$out"
mkdir -p "$out"
cp addon/config.yaml addon/Dockerfile addon/DOCS.md addon/pyproject.toml addon/.dockerignore "$out"/
rsync -a --exclude __pycache__ addon/inkdash_bridge "$out"/
echo "==> $out"
if [ $# -gt 0 ]; then
  # Home Assistant 2026 calls add-ons "apps": local ones live in /local_apps, before that /addons.
  dest=$(ssh "$1" 'if [ -d /local_apps ]; then echo /local_apps/inkdash; else echo /addons/inkdash; fi')
  tar -C "$out" -cf - . | ssh "$1" "rm -rf '$dest' && mkdir -p '$dest' && tar -C '$dest' -xf -"
  echo "==> copied to $1:$dest"
fi
