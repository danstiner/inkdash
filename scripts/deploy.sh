#!/usr/bin/env bash
# Copy inkdash to a reMarkable 2 over SSH and optionally start it.
#
#   scripts/deploy.sh                          copy only
#   scripts/deploy.sh --run [inkdash options]  copy, then run it; Ctrl-C quits
#                                              and the reMarkable UI comes back
#
# Defaults to the USB address; set RM_HOST=root@<wifi-ip> to use Wi-Fi. The
# root password is shown on the tablet under Settings > Help > Copyrights and
# licenses.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
HOST="${RM_HOST:-root@10.11.99.1}"
DEST=/home/root/inkdash

if [[ ! -f "$ROOT/build-rm2/inkdash" ]]; then
  echo "no build-rm2/inkdash yet; run scripts/build-rm2.sh first" >&2
  exit 1
fi

ssh "$HOST" "mkdir -p $DEST"
# -O: classic scp protocol; the tablet's SSH server has no SFTP subsystem.
scp -O "$ROOT/build-rm2/inkdash" "$ROOT/device/inkdash.sh" "$HOST:$DEST/"
ssh "$HOST" "chmod +x $DEST/inkdash $DEST/inkdash.sh"
echo "==> deployed to $HOST:$DEST"

if [[ "${1:-}" == "--run" ]]; then
  shift
  exec ssh -t "$HOST" "$DEST/inkdash.sh $*"
fi
