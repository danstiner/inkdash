#!/bin/bash
# Put the device's settings into its `nvs` partition: the Wi-Fi network's name and password and
# the add-on's host, port and token. Nothing the script is given is printed, logged or put on a
# command line; the values pass through files in a private folder that is removed on every exit.
# Usage: scripts/provision.sh [--dummy] [--pin CERT_FILE]
#        scripts/provision.sh --only KEY[,KEY...] [--token-file PATH]
# Run it in a terminal with the E1003 plugged in. It asks for each value; the password and the
# token are not echoed. The port is 8766 unless you type another.
# --dummy writes made-up values and asks nothing.
# --pin also writes CERT_FILE (a public certificate) as the blob `pin`.
# --only changes just the keys named (from ssid, psk, host, port, token) and keeps the rest: it
#   reads the partition from the device, decodes it with ESP-IDF's NVS parser, asks only for the
#   named keys, builds the new image, checks that no other key differs, then writes it;
#   nothing is written when no value would change. It stops
#   with an error if the device lacks the full settings; run a full provision then. Like the full
#   mode it rewrites the whole partition, so the Wi-Fi driver's and PHY's own namespaces are
#   dropped; they re-create them. The blob `pin` is kept.
# --token-file reads the token from PATH (one trailing newline stripped) instead of asking;
#   only with --only token. --options PATH instead reads the add-on options JSON file's
#   device_token (needs jq); not together with --token-file.
# --image FILE (for tests, with --only) uses a partition image file instead of the device, and
#   writes the result back to it.
# Environment: ESPFLASH_PORT, as for flash.sh; INKDASH_EMBUILD for another firmware/.embuild.
# The key names are firmware/src/settings.rs's; keep the two in step.
set -eu

usage="usage: $0 [--dummy] [--pin CERT_FILE] | --only KEY[,KEY...] [--token-file PATH | --options PATH]"
dummy=
pin=
only=
token_file=
options=
image=
while [ $# -gt 0 ]; do
    case "$1" in
        --dummy) dummy=1 ;;
        --pin|--only|--token-file|--options|--image)
            [ $# -ge 2 ] || { echo "$usage" >&2; exit 2; }
            case "$1" in
                --pin) pin=$2 ;;
                --only) only=$2 ;;
                --token-file) token_file=$2 ;;
                --options) options=$2 ;;
                --image) image=$2 ;;
            esac
            shift
            ;;
        *) echo "$usage" >&2; exit 2 ;;
    esac
    shift
done
if [ -n "$pin" ] && [ ! -f "$pin" ]; then
    echo "error: the --pin file is not a file." >&2
    exit 2
fi
if [ -n "$only" ]; then
    if [ -n "$dummy" ] || [ -n "$pin" ]; then
        echo "error: --only does not go with --dummy or --pin." >&2
        exit 2
    fi
    only_keys=
    for key in $(printf '%s' "$only" | tr ',' ' '); do
        case "$key" in
            ssid|psk|host|port|token) ;;
            *) echo "error: --only takes keys from ssid, psk, host, port, token." >&2; exit 2 ;;
        esac
        case ",$only_keys," in
            *",$key,"*) echo "error: the key $key is named twice." >&2; exit 2 ;;
        esac
        only_keys=${only_keys:+$only_keys,}$key
    done
    if [ -z "$only_keys" ]; then
        echo "error: --only names no key." >&2
        exit 2
    fi
elif [ -n "$token_file" ] || [ -n "$options" ] || [ -n "$image" ]; then
    echo "error: --token-file, --options and --image go with --only." >&2
    exit 2
fi
if [ -n "$token_file" ] && [ -n "$options" ]; then
    echo "error: --token-file and --options are alternatives." >&2
    exit 2
fi
if [ -n "$token_file$options" ]; then
    case ",$only_keys," in
        *,token,*) ;;
        *) echo "error: --token-file and --options need token in --only." >&2; exit 2 ;;
    esac
    if [ -n "$token_file" ] && [ ! -f "$token_file" ]; then
        echo "error: the --token-file is not a file." >&2
        exit 2
    fi
    if [ -n "$options" ] && [ ! -f "$options" ]; then
        echo "error: the --options file is not a file." >&2
        exit 2
    fi
    if [ -n "$options" ] && ! command -v jq > /dev/null; then
        echo "error: --options needs jq." >&2
        exit 2
    fi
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
        if [ -t 0 ]; then stty -echo; fi
        IFS= read -r "$1" || true
        if [ -t 0 ]; then stty echo; fi
        printf '\n' >&2
    else
        printf '%s: ' "$2" >&2
        IFS= read -r "$1" || true
    fi
}

ssid=; psk=; host=; port=; token=
if [ -n "$only" ]; then
    :
elif [ -n "$dummy" ]; then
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


# The partition's place comes from the table the firmware is flashed with.
read -r offset size < <(awk -F'[ ,]+' '$1 == "nvs" { print $4, $5 }' firmware/partitions.csv)
if [ -z "$offset" ] || [ -z "$size" ]; then
    echo "error: no nvs partition in firmware/partitions.csv." >&2
    exit 1
fi

# ESP-IDF's own generator, from the build's Python environment.
embuild=${INKDASH_EMBUILD:-$root/firmware/.embuild}
python=$(ls "$embuild"/espressif/python_env/*/bin/python 2>/dev/null | head -n 1 || true)
if [ -z "$python" ] || ! "$python" -c 'import esp_idf_nvs_partition_gen' 2>/dev/null; then
    echo "error: ESP-IDF's NVS generator is not in the build's Python environment; build the firmware first." >&2
    exit 1
fi

# The serial port, with any espflash still holding it stopped.
find_serial() {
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
}

if [ -n "$only" ]; then
    helper=$root/scripts/provision_nvs.py
    # The parser that ships with the ESP-IDF the firmware builds with.
    tool=$(ls -d "$embuild"/esp-idf/*/components/nvs_flash/nvs_partition_tool \
        "$embuild"/espressif/esp-idf/*/components/nvs_flash/nvs_partition_tool 2>/dev/null | head -n 1 || true)
    if [ -z "$tool" ] || [ ! -f "$tool/nvs_tool.py" ]; then
        echo "error: ESP-IDF's NVS parser (nvs_tool.py) is not in the build's ESP-IDF; build the firmware first." >&2
        exit 1
    fi

    if [ -n "$image" ]; then
        [ -f "$image" ] || { echo "error: the --image is not a file." >&2; exit 2; }
        [ "$(wc -c < "$image")" -eq $((size)) ] || { echo "error: the --image is not $size bytes." >&2; exit 2; }
        cp "$image" "$work/device.bin"
    else
        if [ ! -t 0 ] && { [ -z "$token_file$options" ] || [ "$only_keys" != token ]; }; then
            echo "error: input is not a terminal; run this in your own terminal." >&2
            exit 1
        fi
        find_serial
        espflash read-flash -p "$serial" -B 230400 "$offset" "$size" "$work/device.bin" > "$work/espflash.log" 2>&1 || {
            echo "error: espflash could not read the partition." >&2
            exit 1
        }
    fi
    "$python" -I "$helper" decode "$tool" "$work/device.bin" "$work/device.json" || exit 1

    mkdir "$work/new"
    case ",$only_keys," in *,ssid,*) ask ssid "Wi-Fi network name" ;; esac
    case ",$only_keys," in *,psk,*) ask psk "Wi-Fi password" secret ;; esac
    case ",$only_keys," in *,host,*) ask host "Add-on host" ;; esac
    case ",$only_keys," in *,port,*) ask port "Add-on port [8766]"; port=${port:-8766} ;; esac
    if [ -n "$token_file" ]; then
        cp "$token_file" "$work/new/token"
        if [ -s "$work/new/token" ] && [ "$(tail -c 1 "$work/new/token" | od -An -tx1 | tr -d ' ')" = 0a ]; then
            head -c $(($(wc -c < "$work/new/token") - 1)) "$token_file" > "$work/new/token"
        fi
    elif [ -n "$options" ]; then
        jq -j '.device_token // empty | strings' "$options" > "$work/new/token" 2> /dev/null || {
            echo "error: the --options file has no readable device_token." >&2
            exit 1
        }
        token_file=$options
    else
        case ",$only_keys," in *,token,*) ask token "Add-on token" secret ;; esac
    fi
    for key in $(printf '%s' "$only_keys" | tr ',' ' '); do
        case "$key" in
            ssid) printf '%s' "$ssid" > "$work/new/ssid" ;;
            psk) printf '%s' "$psk" > "$work/new/psk" ;;
            host) printf '%s' "$host" > "$work/new/host" ;;
            port) printf '%s' "$port" > "$work/new/port" ;;
            token) [ -n "$token_file" ] || printf '%s' "$token" > "$work/new/token" ;;
        esac
        case "$key" in
            ssid|host|token)
                if [ ! -s "$work/new/$key" ]; then
                    echo "error: the value for $key is empty." >&2
                    exit 1
                fi
                ;;
        esac
    done
    ssid=; psk=; host=; token=
    case ",$only_keys," in
        *,port,*)
            case "$port" in
                ''|*[!0-9]*) echo "error: the port is not a number." >&2; exit 1 ;;
            esac
            if [ "$port" -lt 1 ] || [ "$port" -gt 65535 ]; then
                echo "error: the port is out of range." >&2
                exit 1
            fi
            ;;
    esac
    port=

    "$python" -I "$helper" plan "$work/device.json" "$work" "$only_keys" || exit 1
    (cd "$work" && "$python" -I -m esp_idf_nvs_partition_gen generate --outdir "$work" nvs.csv nvs.bin "$size") > "$work/generator.log" 2>&1 || {
        echo "error: the NVS generator failed." >&2
        exit 1
    }
    "$python" -I "$helper" decode "$tool" "$work/nvs.bin" "$work/new.json" || exit 1
    echo "checking the new image against the device's:"
    if ! "$python" -I "$helper" compare "$work/device.json" "$work/new.json" "$work" "$only_keys" > "$work/compare.txt"; then
        cat "$work/compare.txt"
        exit 1
    fi
    cat "$work/compare.txt"
    if ! grep -q ': changed$' "$work/compare.txt"; then
        echo "nothing to change; nothing written."
        exit 0
    fi

    if [ -n "$image" ]; then
        cp "$work/nvs.bin" "$image"
    else
        espflash write-bin -p "$serial" -B 230400 "$offset" "$work/nvs.bin" > "$work/espflash.log" 2>&1 || {
            echo "error: espflash could not write the partition." >&2
            exit 1
        }
    fi
    echo "provisioned; changed: $(awk '$2 == "changed" { printf "%s%s", sep, substr($1, 1, length($1) - 1); sep = "," }' "$work/compare.txt")"
    exit 0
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

find_serial

espflash write-bin -p "$serial" -B 230400 "$offset" "$work/nvs.bin" > "$work/espflash.log" 2>&1 || {
    echo "error: espflash could not write the partition." >&2
    exit 1
}
echo "provisioned"
