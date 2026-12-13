#!/bin/bash
# Put the device's settings into its `nvs` partition: the Wi-Fi network's name and password and
# the add-on's host, port and token. Nothing the script is given is printed, logged or put on a
# command line; the values pass through files in a private folder that is removed on every exit.
# Usage: scripts/provision.sh [--dummy] [--pin FILE] [--options FILE] [KEY | KEY=- | port=N]...
#        scripts/provision.sh --show
# Run it in a terminal with the E1003 plugged in. Prompts always use the terminal (/dev/tty).
# No keys named: it asks for each setting (ssid, psk, host, port, token) and writes them all; the
#   password and the token are not echoed, and the port is 8766 unless you type another. The
#   password cannot be empty (the firmware joins WPA2 networks only). An existing pin on the device
#   is kept unless --pin replaces it.
# Keys named: it changes just those and keeps the rest. It reads the partition from the device,
#   decodes it with ESP-IDF's NVS parser, builds the new image, checks that no other key differs,
#   then writes it; nothing is written when no value would change. It stops with an error if the
#   device lacks the full settings; run a full provision then. Like the full mode it rewrites the
#   whole partition, so the Wi-Fi driver's and PHY's own namespaces are dropped; they re-create
#   them.
#   KEY alone asks for that value; Enter on port keeps the device's port. KEY=- reads it from
#   stdin (one line, UTF-8, one trailing newline stripped), for one key per run, so
#   `token=- < FILE` works. port=N is the only key given as a value on the command line; the
#   others are refused so a value never lands in shell history or `ps`.
#   The key `pin` (with --pin FILE) replaces the pin blob; the pin is otherwise kept.
# --dummy writes made-up values and asks nothing (no keys).
# --pin FILE is the pin: a public certificate stored as the blob `pin`. With named keys, name pin.
# --options FILE takes the token from the add-on options JSON's device_token (needs jq), in
#   either mode; with named keys, name token; not with token=-.
# --show lists each key in the device's partition as set or missing (pin: present or missing),
#   never a value, and writes nothing.
# --image FILE (for tests) uses a partition image file instead of the device: it is read (a full
#   provision may start from a missing file), and the result is written back to it.
# Environment: ESPFLASH_PORT, as for flash.sh; INKDASH_EMBUILD for another firmware/.embuild.
# The key names are firmware/src/settings.rs's; keep the two in step.
set -eu
# Never trace: under bash -x a prompted or stdin value would be printed.
set +x

usage="usage: $0 [--dummy] [--pin FILE] [--options FILE] [KEY | KEY=- | port=N]... | --show
keys: ssid psk host port token pin (pin needs --pin FILE)"
fail_usage() { echo "error: $1" >&2; echo "$usage" >&2; exit 2; }

dummy=
show=
pin=
options=
image=
keys=
stdin_key=
port_lit=
have_key() { case ",$keys," in *",$1,"*) return 0 ;; esac; return 1; }
add_key() {
    if have_key "$1"; then fail_usage "the key $1 is named twice."; fi
    keys=${keys:+$keys,}$1
}
while [ $# -gt 0 ]; do
    case "$1" in
        --dummy) dummy=1 ;;
        --show) show=1 ;;
        --pin|--options|--image)
            [ $# -ge 2 ] || fail_usage "$1 needs a file."
            case "$1" in
                --pin) pin=$2 ;;
                --options) options=$2 ;;
                --image) image=$2 ;;
            esac
            shift
            ;;
        -*) fail_usage "unknown option." ;;
        *=*)
            # Neither the value nor an unknown name is echoed: it may be a secret.
            key=${1%%=*}
            value=${1#*=}
            case "$key" in
                ssid|psk|host|token)
                    [ "$value" = - ] || fail_usage "a $key value on the command line would land in shell history; use the prompt ($key) or $key=- with the value on stdin."
                    ;;
                pin) fail_usage "pin takes no value; name pin with --pin FILE." ;;
                port)
                    if [ "$value" != - ]; then
                        case "$value" in
                            ''|*[!0-9]*) fail_usage "port=N takes a number from 1 to 65535." ;;
                        esac
                        [ ${#value} -le 5 ] && [ "$value" -ge 1 ] && [ "$value" -le 65535 ] || fail_usage "port=N takes a number from 1 to 65535."
                        port_lit=$value
                    fi
                    ;;
                *) fail_usage "unknown key." ;;
            esac
            add_key "$key"
            if [ "$value" = - ]; then
                [ -z "$stdin_key" ] || fail_usage "only one key can be read from stdin."
                stdin_key=$key
            fi
            ;;
        ssid|psk|host|port|token|pin) add_key "$1" ;;
        *) fail_usage "unknown key." ;;
    esac
    shift
done

if [ -n "$show" ]; then
    if [ -n "$dummy$pin$options$keys" ]; then
        fail_usage "--show goes with no keys and no other option."
    fi
elif [ -n "$dummy" ] && [ -n "$keys$options" ]; then
    fail_usage "--dummy goes with no keys and no --options (--pin is fine)."
fi
if [ -n "$pin" ] && [ ! -f "$pin" ]; then
    fail_usage "the --pin file is not a file."
fi
if [ -n "$keys" ]; then
    if have_key pin && [ -z "$pin" ]; then fail_usage "pin needs --pin FILE."; fi
    if [ -n "$pin" ] && ! have_key pin; then fail_usage "--pin gives the pin; name pin or no keys."; fi
fi
if [ -n "$options" ]; then
    [ -f "$options" ] || fail_usage "the --options file is not a file."
    command -v jq > /dev/null || fail_usage "--options needs jq."
    if [ -n "$keys" ] && ! have_key token; then
        fail_usage "--options gives the token; name token or no keys."
    fi
    [ "$stdin_key" != token ] || fail_usage "--options and token=- both give the token."
fi
if [ -n "$stdin_key" ] && [ -t 0 ]; then
    fail_usage "$stdin_key=- reads stdin; pipe or redirect the value."
fi

# Which keys are written, and which of them need a prompt.
if [ -n "$show" ]; then
    all=
elif [ -n "$keys" ]; then
    all=$(printf '%s' "$keys" | tr ',' ' ')
else
    all="ssid psk host port token"
fi
prompts=
for key in $all; do
    if [ -n "$dummy" ] || [ "$key" = "$stdin_key" ] || [ "$key" = pin ]; then continue; fi
    if [ "$key" = port ] && [ -n "$port_lit" ]; then continue; fi
    if [ "$key" = token ] && [ -n "$options" ]; then continue; fi
    prompts=1
done
if [ -n "$prompts" ] && ! (: < /dev/tty) 2> /dev/null; then
    echo "error: there is no terminal to ask on; run this in your own terminal." >&2
    exit 1
fi

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

umask 077
work=$(mktemp -d)
restore_tty() {
    [ -z "$prompts" ] || { stty echo < /dev/tty; } 2>/dev/null || true
}
cleanup() { restore_tty; rm -rf "$work"; }
trap cleanup EXIT
trap 'exit 130' INT TERM

# ask NAME PROMPT [secret]: reads a line from the terminal into the variable NAME, with no echo
# for a secret. It always reads /dev/tty, so stdin stays free for a KEY=-.
ask() {
    [ "${3:-}" = secret ] && hide=1 || hide=
    printf '%s: ' "$2" >&2
    if [ -n "$hide" ]; then stty -echo < /dev/tty; fi
    IFS= read -r "$1" < /dev/tty || true
    if [ -n "$hide" ]; then stty echo < /dev/tty; printf '\n' >&2; fi
}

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

helper=$root/scripts/provision_nvs.py
mkdir "$work/new"
# A full provision without --pin reads the device too, to keep a pin it holds.
if [ -n "$show$keys" ] || [ -z "$pin" ]; then
    # The parser that ships with the ESP-IDF the firmware builds with.
    tool=$(ls -d "$embuild"/esp-idf/*/components/nvs_flash/nvs_partition_tool \
        "$embuild"/espressif/esp-idf/*/components/nvs_flash/nvs_partition_tool 2>/dev/null | head -n 1 || true)
    if [ -z "$tool" ] || [ ! -f "$tool/nvs_tool.py" ]; then
        echo "error: ESP-IDF's NVS parser (nvs_tool.py) is not in the build's ESP-IDF; build the firmware first." >&2
        exit 1
    fi
    if [ -n "$image" ]; then
        if [ -f "$image" ]; then
            [ "$(wc -c < "$image")" -eq $((size)) ] || { echo "error: the --image is not $size bytes." >&2; exit 2; }
            cp "$image" "$work/device.bin"
        elif [ -n "$show$keys" ]; then
            echo "error: the --image is not a file." >&2
            exit 2
        fi
    else
        find_serial
        espflash read-flash -p "$serial" -B 230400 "$offset" "$size" "$work/device.bin" > "$work/espflash.log" 2>&1 || {
            echo "error: espflash could not read the partition." >&2
            exit 1
        }
    fi
    if [ -n "$show" ]; then
        "$python" -I "$helper" show "$tool" "$work/device.bin" "$work/device.json" || exit 1
        exit 0
    fi
    if [ -z "$keys" ]; then
        if [ -f "$work/device.bin" ] && "$python" -I "$helper" dump "$tool" "$work/device.bin" "$work/new/pin" 2> /dev/null; then
            if [ -f "$work/new/pin" ]; then echo "keeping the pin the device holds." >&2; fi
        else
            echo "note: the device holds no readable settings; writing without a pin." >&2
        fi
    else
        "$python" -I "$helper" decode "$tool" "$work/device.bin" "$work/device.json" || exit 1
    fi
fi

# The new values, one file per key in $work/new.
named=$keys
for key in $all; do
    if [ "$key" = pin ]; then continue; fi
    if [ -n "$dummy" ]; then
        case "$key" in
            ssid) printf '%s' dummy-network ;;
            psk) printf '%s' dummy-password ;;
            host) printf '%s' dummy.invalid ;;
            port) printf '%s' 8766 ;;
            token) printf '%s' dummy-token-dummy-token-dummy-token-00 ;;
        esac > "$work/new/$key"
    elif [ "$key" = token ] && [ -n "$options" ]; then
        jq -j '.device_token // empty | strings' "$options" > "$work/new/token" 2> /dev/null || {
            echo "error: the --options file has no readable device_token." >&2
            exit 1
        }
    elif [ "$key" = "$stdin_key" ]; then
        cat > "$work/new/$key"
        if [ -s "$work/new/$key" ] && [ "$(tail -c 1 "$work/new/$key" | od -An -tx1 | tr -d ' ')" = 0a ]; then
            head -c $(($(wc -c < "$work/new/$key") - 1)) "$work/new/$key" > "$work/new/$key.cut"
            mv "$work/new/$key.cut" "$work/new/$key"
        fi
        "$python" -I "$helper" line "$work/new/$key" "$key" || exit 1
    elif [ "$key" = port ] && [ -n "$port_lit" ]; then
        printf '%s' "$port_lit" > "$work/new/port"
    else
        case "$key" in
            ssid) ask val "Wi-Fi network name" ;;
            psk) ask val "Wi-Fi password" secret ;;
            host) ask val "Add-on host" ;;
            port)
                if [ -n "$keys" ]; then ask val "Add-on port [keep the device's]"; else ask val "Add-on port [8766]"; val=${val:-8766}; fi
                ;;
            token) ask val "Add-on token" secret ;;
        esac
        printf '%s' "$val" > "$work/new/$key"
        val=
        if [ "$key" = port ] && [ ! -s "$work/new/port" ]; then
            # Named port answered with Enter: the device's port stays.
            named=$(printf ',%s,' "$named" | sed 's/,port,/,/; s/^,//; s/,$//')
            continue
        fi
    fi
    case "$key" in
        ssid|psk|host|token)
            if [ ! -s "$work/new/$key" ]; then
                echo "error: the value for $key is empty." >&2
                exit 1
            fi
            ;;
        port)
            port=$(cat "$work/new/port")
            case "$port" in
                ''|*[!0-9]*) echo "error: the port is not a number." >&2; exit 1 ;;
            esac
            if [ ${#port} -gt 5 ] || [ "$port" -lt 1 ] || [ "$port" -gt 65535 ]; then
                echo "error: the port is out of range." >&2
                exit 1
            fi
            port=
            ;;
    esac
done
if [ -n "$pin" ]; then cp "$pin" "$work/new/pin"; fi

if [ -n "$keys" ]; then
    "$python" -I "$helper" plan "$work/device.json" "$work" "$named" || exit 1
else
    # Each string goes in as a file, so the CSV holds no value and needs no quoting.
    {
        echo "key,type,encoding,value"
        echo "inkdash,namespace,,"
        echo "v,data,u8,1"
        echo "ssid,file,string,$work/new/ssid"
        echo "psk,file,string,$work/new/psk"
        echo "host,file,string,$work/new/host"
        echo "port,data,u16,$(cat "$work/new/port")"
        echo "token,file,string,$work/new/token"
        if [ -f "$work/new/pin" ]; then echo "pin,file,binary,$work/new/pin"; fi
    } > "$work/nvs.csv"
fi
(cd "$work" && "$python" -I -m esp_idf_nvs_partition_gen generate --outdir "$work" nvs.csv nvs.bin "$size") > "$work/generator.log" 2>&1 || {
    echo "error: the NVS generator failed." >&2
    exit 1
}

if [ -n "$keys" ]; then
    "$python" -I "$helper" decode "$tool" "$work/nvs.bin" "$work/new.json" || exit 1
    echo "checking the new image against the device's:"
    if ! "$python" -I "$helper" compare "$work/device.json" "$work/new.json" "$work" "$named" > "$work/compare.txt"; then
        cat "$work/compare.txt"
        exit 1
    fi
    cat "$work/compare.txt"
    if ! grep -q ': changed$' "$work/compare.txt"; then
        echo "nothing to change; nothing written."
        exit 0
    fi
fi

if [ -n "$image" ]; then
    cp "$work/nvs.bin" "$image"
else
    find_serial
    espflash write-bin -p "$serial" -B 230400 "$offset" "$work/nvs.bin" > "$work/espflash.log" 2>&1 || {
        echo "error: espflash could not write the partition." >&2
        exit 1
    }
fi
if [ -n "$keys" ]; then
    echo "provisioned; changed: $(awk '$2 == "changed" { printf "%s%s", sep, substr($1, 1, length($1) - 1); sep = "," }' "$work/compare.txt")"
else
    echo "provisioned"
fi
