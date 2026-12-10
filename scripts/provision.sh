#!/bin/bash
# Put the device's settings into its `nvs` partition: the Wi-Fi network's name and password and
# the add-on's host, port and token. Nothing the script is given is printed, logged or put on a
# command line; the values pass through files in a private folder that is removed on every exit.
# Usage: scripts/provision.sh [--dummy] [--pin CERT_FILE]
#        scripts/provision.sh --check-leaks
# Run it in a terminal with the E1003 plugged in. It asks for each value; the password and the
# token are not echoed. The port is 8766 unless you type another.
# --dummy writes made-up values and asks nothing.
# --pin also writes CERT_FILE (a public certificate) as the blob `pin`.
# --check-leaks asks for the same values and prints how many times each is in `git log -p --all` and
# in out/, and nothing else.
# Environment: ESPFLASH_PORT, as for flash.sh.
# The key names are firmware/src/settings.rs's; keep the two in step.
set -eu

dummy=
pin=
check=
while [ $# -gt 0 ]; do
    case "$1" in
        --dummy) dummy=1 ;;
        --check-leaks) check=1 ;;
        --pin)
            [ $# -ge 2 ] || { echo "usage: $0 [--dummy] [--pin CERT_FILE] | --check-leaks" >&2; exit 2; }
            pin=$2
            shift
            ;;
        *) echo "usage: $0 [--dummy] [--pin CERT_FILE] | --check-leaks" >&2; exit 2 ;;
    esac
    shift
done
if [ -n "$check" ] && { [ -n "$dummy" ] || [ -n "$pin" ]; }; then
    echo "error: --check-leaks takes no other option." >&2
    exit 2
fi
if [ -n "$pin" ] && [ ! -f "$pin" ]; then
    echo "error: the --pin file is not a file." >&2
    exit 2
fi

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

umask 077
work=$(mktemp -d)
restore_tty() { [ -t 0 ] && stty echo 2>/dev/null || true; }
cleanup() { restore_tty; rm -rf "$work"; }
trap cleanup EXIT
trap 'exit 130' INT TERM

# ask NAME PROMPT [secret]: reads into the variable NAME, with no echo for a secret.
ask() {
    if [ "${3:-}" = secret ]; then
        printf '%s: ' "$2" >&2
        stty -echo
        IFS= read -r "$1" || true
        stty echo
        printf '\n' >&2
    else
        printf '%s: ' "$2" >&2
        IFS= read -r "$1" || true
    fi
}

ssid=; psk=; host=; port=; token=
if [ -n "$dummy" ]; then
    ssid=dummy-network
    psk=dummy-password
    host=dummy.invalid
    port=8766
    token=dummy-token-dummy-token-dummy-token-00
else
    if [ ! -t 0 ]; then
        echo "error: input is not a terminal; run this in your own terminal (or use --dummy)." >&2
        exit 1
    fi
    ask ssid "Wi-Fi network name"
    ask psk "Wi-Fi password" secret
    ask host "Add-on host"
    ask port "Add-on port [8766]"
    ask token "Add-on token" secret
    port=${port:-8766}
fi

if [ -n "$check" ]; then
    # Each value is searched for with its own pattern file, so no value is on a command line.
    for name in ssid psk host token; do
        eval "value=\$$name"
        if [ -z "$value" ]; then
            echo "$name: empty, not searched"
            continue
        fi
        printf '%s' "$value" > "$work/pattern"
        history=$(git log -p --all | grep -aoF -f "$work/pattern" | wc -l)
        files=0
        if [ -d out ]; then
            files=$(grep -raoF -f "$work/pattern" out | wc -l)
        fi
        echo "$name: $((history)) in git history, $((files)) in out/"
    done
    value=
    exit 0
fi

# The partition's place comes from the table the firmware is flashed with.
read -r offset size < <(awk -F'[ ,]+' '$1 == "nvs" { print $4, $5 }' firmware/partitions.csv)
if [ -z "$offset" ] || [ -z "$size" ]; then
    echo "error: no nvs partition in firmware/partitions.csv." >&2
    exit 1
fi

# ESP-IDF's own generator, from the build's Python environment.
python=$(ls "$root"/firmware/.embuild/espressif/python_env/*/bin/python 2>/dev/null | head -n 1 || true)
if [ -z "$python" ] || ! "$python" -c 'import esp_idf_nvs_partition_gen' 2>/dev/null; then
    echo "error: ESP-IDF's NVS generator is not in the build's Python environment; build the firmware first." >&2
    exit 1
fi

# Each string goes in as a file, so the CSV holds no value and needs no quoting.
printf '%s' "$ssid" > "$work/ssid"
printf '%s' "$psk" > "$work/psk"
printf '%s' "$host" > "$work/host"
printf '%s' "$token" > "$work/token"
case "$port" in
    ''|*[!0-9]*) echo "error: the port is not a number." >&2; exit 1 ;;
esac
if [ "$port" -lt 1 ] || [ "$port" -gt 65535 ]; then
    echo "error: the port is out of range." >&2
    exit 1
fi
{
    echo "key,type,encoding,value"
    echo "inkdash,namespace,,"
    echo "v,data,u8,1"
    echo "ssid,file,string,$work/ssid"
    echo "psk,file,string,$work/psk"
    echo "host,file,string,$work/host"
    echo "port,data,u16,$port"
    echo "token,file,string,$work/token"
    if [ -n "$pin" ]; then
        cp "$pin" "$work/pin"
        echo "pin,file,binary,$work/pin"
    fi
} > "$work/nvs.csv"
ssid=; psk=; host=; token=; port=

(cd "$work" && "$python" -I -m esp_idf_nvs_partition_gen generate --outdir "$work" nvs.csv nvs.bin "$size") > "$work/generator.log" 2>&1 || {
    echo "error: the NVS generator failed." >&2
    exit 1
}

if [ -n "${ESPFLASH_PORT:-}" ]; then
    serial=$ESPFLASH_PORT
else
    ports=$(ls /dev/cu.wchusbserial* 2>/dev/null || true)
    count=$(printf '%s' "$ports" | grep -c . || true)
    if [ "$count" -ne 1 ]; then
        echo "error: expected exactly one /dev/cu.wchusbserial* port, found $count." >&2
        echo "Is the E1003 plugged in, and the CH340 driver installed? Or set ESPFLASH_PORT." >&2
        exit 1
    fi
    serial=$ports
fi
for pid in $(lsof -t "$serial" 2>/dev/null || true); do
    case $(ps -o command= -p "$pid") in
        *espflash*) kill "$pid" 2>/dev/null || true ;;
    esac
done
sleep 1

espflash write-bin -p "$serial" -B 230400 "$offset" "$work/nvs.bin" > "$work/espflash.log" 2>&1 || {
    echo "error: espflash could not write the partition." >&2
    exit 1
}
echo "provisioned"
