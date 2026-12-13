#!/usr/bin/env python3
"""Helper for `provision.sh --only`: decode, rebuild and check the `inkdash` NVS namespace.

Run as `python -I provision_nvs.py COMMAND ...`. It never prints a value, only key names; the
values live in files in provision.sh's private folder.
  decode TOOLDIR IMAGE OUT   decode IMAGE with ESP-IDF's nvs_tool.py into OUT (checked)
  plan   DEVICE WORK KEYS    write WORK/nvs.csv: DEVICE's values, with KEYS taken from WORK/new/
  compare DEVICE NEW WORK KEYS  check the generated image against the device's; print each key
"""
import base64
import json
import os
import subprocess
import sys

# Key -> type, as firmware/src/settings.rs reads it. `pin` is optional.
TYPES = {
    "v": "uint8_t",
    "ssid": "string",
    "psk": "string",
    "host": "string",
    "port": "uint16_t",
    "token": "string",
    "pin": "blob_data",
}
ORDER = ["v", "ssid", "psk", "host", "port", "token", "pin"]
REQUIRED = ["ssid", "psk", "host", "port", "token"]


def fail(message):
    print("error: " + message, file=sys.stderr)
    sys.exit(1)


def run_tool(tooldir, image, out):
    """nvs_tool.py needs its own folder on the path, which -I withholds; add it here."""
    code = (
        "import sys, runpy\n"
        "d = sys.argv[1]\n"
        "sys.path.insert(0, d)\n"
        "sys.argv = ['nvs_tool.py'] + sys.argv[2:]\n"
        "runpy.run_path(d + '/nvs_tool.py', run_name='__main__')\n"
    )
    with open(out, "wb") as f:
        result = subprocess.run(
            [sys.executable, "-I", "-c", code, tooldir, image, "-f", "json", "-d", "minimal"],
            stdout=f,
            stderr=subprocess.DEVNULL,
        )
    if result.returncode != 0:
        fail("ESP-IDF's NVS parser could not read the partition.")


def entries(path):
    """The `inkdash` entries as {key: (encoding, data)}; stops on anything unexpected."""
    try:
        with open(path) as f:
            raw = json.load(f)
    except ValueError:
        fail("the NVS parser's output could not be read.")
    found = {}
    for e in raw:
        if e.get("namespace") != "inkdash" or e.get("state") != "Written":
            continue
        key = e["key"]
        if key in found:
            fail("the key %s is stored twice." % key)
        found[key] = (e["encoding"], e["data"])
    return found


def check_layout(found):
    if "v" not in found or found["v"] != ("uint8_t", 1):
        fail("the namespace inkdash or its layout key v=1 is missing; run a full provision.")
    for key in REQUIRED:
        if key not in found:
            fail("the key %s is missing; run a full provision." % key)
    for key, (enc, _) in found.items():
        if key not in TYPES:
            fail("the key %s is not one inkDash knows; run a full provision." % key)
        if enc != TYPES[key]:
            fail("the key %s has the wrong type; run a full provision." % key)


def split(keys):
    return [k for k in keys.split(",") if k]


def read_new(work, key):
    with open(os.path.join(work, "new", key), "rb") as f:
        raw = f.read()
    if TYPES[key] == "uint16_t":
        return int(raw.decode())
    return raw.decode()


def cmd_decode(tooldir, image, out):
    run_tool(tooldir, image, out)
    check_layout(entries(out))


def cmd_plan(device, work, keys):
    found = entries(device)
    named = split(keys)
    vals = os.path.join(work, "vals")
    os.makedirs(vals, exist_ok=True)
    lines = ["key,type,encoding,value", "inkdash,namespace,,"]
    for key in ORDER:
        if key not in found:
            continue
        enc, data = found[key]
        if key in named:
            data = read_new(work, key)
        path = os.path.join(vals, key)
        if key == "v":
            lines.append("v,data,u8,1")
        elif key == "port":
            lines.append("port,data,u16,%d" % data)
        elif enc == "string":
            with open(path, "wb") as f:
                f.write(data.encode())
            lines.append("%s,file,string,%s" % (key, path))
        else:
            with open(path, "wb") as f:
                f.write(base64.b64decode(data))
            lines.append("%s,file,binary,%s" % (key, path))
    with open(os.path.join(work, "nvs.csv"), "w") as f:
        f.write("\n".join(lines) + "\n")


def cmd_compare(device, new, work, keys):
    old = entries(device)
    cur = entries(new)
    named = split(keys)
    bad = False
    for key in ORDER:
        if (key in old) != (key in cur):
            print("%s: presence differs" % key)
            bad = True
        elif key not in old:
            continue
        elif key in named:
            if cur[key][0] != old[key][0] or cur[key][1] != read_new(work, key):
                print("%s: wrong" % key)
                bad = True
            else:
                print("%s: %s" % (key, "same" if cur[key] == old[key] else "changed"))
        elif cur[key] != old[key]:
            print("%s: differs" % key)
            bad = True
        else:
            print("%s: same" % key)
    if bad:
        fail("the new image differs from the device's in more than the named keys; nothing written.")


def main(argv):
    commands = {"decode": (cmd_decode, 3), "plan": (cmd_plan, 3), "compare": (cmd_compare, 4)}
    if len(argv) < 2 or argv[1] not in commands or len(argv) != commands[argv[1]][1] + 2:
        fail("usage: provision_nvs.py decode|plan|compare ...")
    commands[argv[1]][0](*argv[2:])


main(sys.argv)
