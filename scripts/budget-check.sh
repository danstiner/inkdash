#!/bin/sh
# Hold a bench log's device numbers to the `device.` lines of firmware/perf-budget.
# Usage: scripts/budget-check.sh LOG            check LOG, exit 1 on any line exceeded
#        scripts/budget-check.sh --measure LOG  print what LOG measured, as `name value` lines
# BUDGET=FILE checks against FILE in place of firmware/perf-budget (the test uses it).
# The lines are grouped: `device.page.<p>.{cold_us,warm_us,turn_ms}` for each page,
# `device.pure.*` (`reduce_us` and `diff_us` take the slowest of their cases), `device.load.*`,
# `device.change.*`, `device.looks.*`, `device.act.tap_to_wire_ms` (the slowest of the check-in boot's taps) and the memory floors. A page turn takes the slower of
# its turns. The `.lowest_free_bytes` lines are floors: the lowest free bytes in any phase.
# A case whose name ends in `+` is logged, not measured.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)

measure() {
    grep -aE '^ *[0-9]+\.[0-9]{3} [EWIDT] ' "$1" | awk '
        function put(name, n) { if (!(name in got)) { order[++count] = name } got[name] = n }
        # Fields cut from a line are strings; + 0 makes the comparisons numeric.
        function more(name, n) { if (!(name in got) || n + 0 > got[name] + 0) put(name, n) }
        function less(name, n) { if (!(name in got) || n + 0 < got[name] + 0) put(name, n) }
        /bench: bench \[[a-z_\/]+\]: .* us median of/ {
            name = $0; sub(/^.*bench: bench \[/, "", name); sub(/\].*$/, "", name)
            n = $0; sub(/ us median of.*$/, "", n); sub(/^.* /, "", n)
            split(name, part, "/")
            if (part[1] == "page") put("device.page." part[2] "." part[3] "_us", n)
            else if (name == "reduce/cut") put("device.pure.reduce_cut_us", n)
            else if (part[1] == "reduce" || part[1] == "diff") more("device.pure." part[1] "_us", n)
            else if (part[1] == "pack" || part[1] == "hash") put("device.pure." part[1] "_us", n)
            else if (part[1] ~ /^(load|change|looks)$/) put("device." part[1] "." part[2] "_us", n)
            else put("device.loop." name ".median_us", n)
        }
        /bench: turn \[.* -> .*\]:/ {
            name = $0; sub(/^.* -> /, "", name); sub(/\].*$/, "", name)
            n = $0; sub(/^.*total /, "", n); sub(/ ms.*$/, "", n)
            more("device.page." name ".turn_ms", n)
        }
        # `wire` is the whole load as the firmware does it, packing included; `touch` is 0.
        /bench: load \[1872x1404\]:/ {
            n = $0; sub(/^.*wire /, "", n); sub(/ ms.*$/, "", n)
            put("device.load.whole_ms", n)
        }
        # The slowest tap to the wire of the check-in boot.
        /bench_boot: act: tap to wire [0-9]+ ms/ {
            n = $0; sub(/^.*tap to wire /, "", n); sub(/ ms.*$/, "", n)
            more("device.act.tap_to_wire_ms", n)
        }
        /heap: heap \[.*\]: internal free [0-9]+, lowest in phase/ {
            n = $0; sub(/^.*internal free [0-9]+, lowest in phase /, "", n); sub(/,.*$/, "", n)
            less("device.internal_ram.lowest_free_bytes", n)
            n = $0; sub(/^.*psram free [0-9]+, lowest in phase /, "", n); sub(/[^0-9].*$/, "", n)
            less("device.psram.lowest_free_bytes", n)
        }
        BEGIN { bad = 0 }
    END { for (i = 1; i <= count; i++) print order[i], got[order[i]] }'
}

if [ "${1:-}" = "--measure" ]; then
    measure "${2:?usage: scripts/budget-check.sh --measure LOG}"
    exit 0
fi

log="${1:?usage: scripts/budget-check.sh LOG}"
budget="${BUDGET:-$root/firmware/perf-budget}"
seen=$(measure "$log")

# The budget and the measurements are joined in one awk run; a name on one side only fails.
{
    grep '^device\.' "$budget" | sed 's/^/B /'
    printf '%s\n' "$seen" | sed 's/^/M /'
} | awk '
    $1 == "B" {
        if ($2 in want) { print "error: " $2 " is in firmware/perf-budget twice." > "/dev/stderr"; bad = 1 }
        want[$2] = $3; next
    }
    $1 == "M" { got[$2] = $3 }
    END {
        for (name in want) {
            if (name == "device.act.tap_to_wire_ms" && !(name in got)) { print "note: no tap line: the check-in made no contact; the tap budget is unchecked."; continue }
            if (!(name in got)) { print "error: " name " is in firmware/perf-budget and the log has no such line." > "/dev/stderr"; bad = 1; continue }
            floor = (name ~ /\.lowest_free_bytes$/)
            if (floor ? got[name] + 0 < want[name] + 0 : got[name] + 0 > want[name] + 0) {
                printf "error: %s: budget %s, measured %s.\n", name, (floor ? "at least " : "at most ") want[name], got[name] > "/dev/stderr"
                bad = 1
            }
        }
        for (name in got) if (!(name in want)) { print "error: " name " is measured and has no line in firmware/perf-budget." > "/dev/stderr"; bad = 1 }
        exit bad
    }'
echo "perf budget: ok"
