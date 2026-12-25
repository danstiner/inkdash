#!/bin/sh
# Build the firmware with its benchmark cases, flash it, record its log in out/bench.log until
# "bench: done" (or SECONDS, 900 by default), print the result lines and check each page's
# hash against `cargo run -p desktop -- hashes`, then, for a plain bench build, hold the device
# numbers to firmware/perf-budget.
# The desktop hashes are computed in the background while the firmware builds and flashes.
# Usage: [FEATURES=bench,sweep] scripts/bench.sh [SECONDS]
# With taps, the run is the user's taps: it checks no hashes and prints the taps lines.
# With sweep, the device restarts between thresholds; the log runs on to "bench: done".
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

FEATURES="${FEATURES:-bench}"
# A new id makes the firmware start the sweep again at the first threshold.
BENCH_RUN=$(date +%s)
export FEATURES BENCH_RUN

# The desktop build is a different target directory from the firmware's: it runs alongside.
hashes=$(mktemp)
hashes_pid=
# It runs in a process group of its own (monitor mode), so the trap can end cargo and the
# desktop binary it started together; macOS has no setsid.
trap '[ -z "$hashes_pid" ] || kill -- "-$hashes_pid" 2>/dev/null || true; rm -f "$hashes"' EXIT
case ",$FEATURES," in
    *,taps,*) ;;
    *)
        set -m
        cargo run -q -p desktop -- hashes > "$hashes" &
        hashes_pid=$!
        set +m
        ;;
esac
LOG=out/bench.log UNTIL='bench: (done|failed)|task_wdt' scripts/flash.sh "${1:-900}" > /dev/null
grep -aE ' [EWIDT] firmware::(bench|bench_boot|alloc|heap): ((bench|turn|load|hash|cores|allocs|heap|sweep|clock) \[|stack:|done|request:)' out/bench.log | sed -E 's/^ *[0-9]+\.[0-9]+ [EWIDT] [a-z_:]+: //'

if grep -aq 'task_wdt' out/bench.log; then
    echo "error: the task watchdog fired during the run; see out/bench.log." >&2
    exit 1
fi
if grep -aq 'bench: failed' out/bench.log; then
    grep -a 'bench: failed' out/bench.log >&2
    exit 1
fi
grep -aq 'bench: done' out/bench.log || { echo "error: no 'bench: done' in out/bench.log." >&2; exit 1; }

# The device draws with any valid locale pack, so check that it loaded the one this build made.
locale_id=$(cat out/locale.id)
if ! grep -aqE "fonts: locale pack .* id $locale_id" out/bench.log; then
    echo "error: the device's log does not show the locale pack $locale_id this build made." >&2
    grep -a 'fonts:' out/bench.log >&2 || true
    exit 1
fi

case ",$FEATURES," in
    *,sweep,*)
        if grep -aqE 'sweep \[[0-9]+\]: failed' out/bench.log; then
            grep -aE 'sweep \[[0-9]+\]: failed' out/bench.log >&2
            echo "error: a sweep threshold failed; see out/bench.log." >&2
            exit 1
        fi
        pages=$(grep -acE 'sweep \[[0-9]+\]: all [0-9]+ pages' out/bench.log || true)
        if [ "$pages" -ne 5 ]; then
            echo "error: expected 5 'sweep [n]: all N pages' lines in out/bench.log, found $pages." >&2
            exit 1
        fi
        ;;
esac

# The taps run has no pages to hash.
case ",$FEATURES," in
    *,taps,*)
        grep -aE ' [EWIDT] firmware::[a-z_]+: (taps:|stack: io|io thread)' out/bench.log | sed -E 's/^ *[0-9]+\.[0-9]+ [EWIDT] [a-z_:]+: //'
        exit 0
        ;;
esac

wait "$hashes_pid" || { echo "error: desktop hashes failed." >&2; exit 1; }
hashes_pid=
expected=$(cat "$hashes")
seen=$(grep -aE ' [EWIDT] firmware::bench: hash \[' out/bench.log | sed 's/^.*hash \[\([a-z-]*\)\]: \([0-9a-f]*\).*$/\1 \2/')
printf '%s\n' "$expected" | while read -r name want; do
    printf '%s\n' "$seen" | awk -v n="$name" '$1 == n { found = 1 } END { exit !found }' || {
        echo "error: no hash for $name in out/bench.log." >&2
        exit 1
    }
done
printf '%s\n' "$seen" | while read -r name hash; do
    want=$(printf '%s\n' "$expected" | awk -v n="$name" '$1 == n { print $2 }')
    if [ "$hash" != "$want" ]; then
        echo "error: hash of $name is $hash on the device, ${want:-missing} on the desktop." >&2
        exit 1
    fi
done

# A sweep build runs other thresholds and holds memory differently by design.
if [ "$FEATURES" = bench ]; then
    scripts/budget-check.sh out/bench.log
fi
