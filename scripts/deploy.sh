#!/usr/bin/env bash
# Copy inkdash to a reMarkable 2 over SSH, install its config and unit, and
# optionally start it or enable it at boot.
#
#   scripts/deploy.sh                          copy and install only
#   scripts/deploy.sh --run [inkdash options]  copy, then run it; Ctrl-C quits
#                                              and the reMarkable UI comes back
#   scripts/deploy.sh --enable-boot            also start inkdash at every boot
#
# Defaults to the USB address; set RM_HOST=root@<wifi-ip> to use Wi-Fi. The
# root password is shown on the tablet under Settings > Help > Copyrights and
# licenses. The config (URL and token) lives at
# /home/root/.config/inkdash/inkdash.conf; it is created from
# device/inkdash.conf.example only if missing, so an existing one is kept.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
HOST="${RM_HOST:-root@10.11.99.1}"
DEST=/home/root/inkdash
CONF_DIR=/home/root/.config/inkdash
UNIT=/etc/systemd/system/inkdash.service

usage() {
  cat <<'USAGE'
usage: scripts/deploy.sh [--enable-boot] [--run [inkdash options]]

  --run           run inkdash on the tablet after copying (Ctrl-C quits)
  --enable-boot   start inkdash at every boot, instead of the reMarkable UI
                  (xochitl). To undo it, run on the tablet:
                  systemctl disable inkdash.service && systemctl enable xochitl.service
USAGE
}

RUN=0
ENABLE_BOOT=0
RUN_ARGS=""
while (( $# )); do
  case "$1" in
    --enable-boot) ENABLE_BOOT=1 ;;
    --run) RUN=1 ;;
    -h|--help) usage; exit 0 ;;
    *)
      if (( RUN )); then
        RUN_ARGS="${RUN_ARGS:+$RUN_ARGS }$1"
      else
        echo "unknown option: $1" >&2
        usage >&2
        exit 2
      fi
      ;;
  esac
  shift
done

if [[ ! -f "$ROOT/build-rm2/inkdash" ]]; then
  echo "no build-rm2/inkdash yet; run scripts/build-rm2.sh first" >&2
  exit 1
fi

ssh "$HOST" "mkdir -p $DEST $CONF_DIR"
# A running inkdash holds its binary open; stop it so scp can replace it.
ssh "$HOST" 'systemctl stop inkdash.service 2>/dev/null || true'
# -O: classic scp protocol; the tablet's SSH server has no SFTP subsystem.
scp -O "$ROOT/build-rm2/inkdash" "$ROOT/device/inkdash.sh" \
  "$ROOT/device/inkdash.conf.example" "$ROOT/device/inkdash.service" "$HOST:$DEST/"
ssh "$HOST" "chmod +x $DEST/inkdash $DEST/inkdash.sh && \
  cp $DEST/inkdash.service $UNIT && \
  { [ -f $CONF_DIR/inkdash.conf ] || cp $DEST/inkdash.conf.example $CONF_DIR/inkdash.conf; } && \
  systemctl daemon-reload"
echo "==> deployed to $HOST:$DEST (config: $CONF_DIR/inkdash.conf)"

if ssh "$HOST" "grep -q PASTE_DASHBOARD_TOKEN_HERE $CONF_DIR/inkdash.conf"; then
  echo "warning: $CONF_DIR/inkdash.conf on the tablet still has placeholders;" >&2
  echo "         edit it (URL and token) or inkdash will refuse to start" >&2
fi

if (( ENABLE_BOOT )); then
  echo "==> enabling inkdash at boot; this replaces the reMarkable UI at boot."
  echo "    To undo: ssh $HOST 'systemctl disable inkdash.service && systemctl enable xochitl.service'"
  ssh "$HOST" "systemctl enable inkdash.service && systemctl disable xochitl.service"
fi

if (( ! RUN )) && ssh "$HOST" "systemctl is-enabled --quiet inkdash.service"; then
  echo "==> starting inkdash.service (enabled); the reMarkable UI stops until it exits"
  ssh "$HOST" "systemctl start inkdash.service"
fi

if (( RUN )); then
  # shellcheck disable=SC2029  # RUN_ARGS is meant to expand locally
  exec ssh -t "$HOST" "$DEST/inkdash.sh $RUN_ARGS"
fi
