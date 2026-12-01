.pragma library
.import "Fmt.js" as Fmt

// The three-day calendar view's arithmetic (WeekView; the spec is
// docs/superpowers/specs/2026-11-29-week-calendar-design.md, "Layout").
// Days are the contract's calendar.days: [{date: "YYYY-MM-DD", events}], an
// event {title, allDay: true} or {title, start, end} ("HH:MM", clamped to
// "00:00"/"23:59" at the day's edges) with, when clipped there, "from"/"until":
// the real start/end, "YYYY-MM-DD HH:MM" when on another day. Times below are
// minutes after the day's midnight.

const MAX_LANES = 3;
const SHORT_DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

function timed(events) { return (events || []).filter(e => !e.allDay && e.start); }
function startOf(e) { return Fmt.mins(e.start); }
// "23:59" is the contract's clamp to the day's end: midnight.
function endOf(e) {
    const m = Fmt.mins(e.end);
    return Math.max(startOf(e), m === 23 * 60 + 59 ? 24 * 60 : m);
}
function hhmm(m) { return Fmt.pad2(Math.floor(m / 60)) + ":" + Fmt.pad2(m % 60); }

function parseDate(iso) {
    const p = String(iso).split("-").map(Number);
    return new Date(p[0], p[1] - 1, p[2]);
}
function isoDate(date) {
    return date.getFullYear() + "-" + Fmt.pad2(date.getMonth() + 1) + "-" + Fmt.pad2(date.getDate());
}
// "Sun 29", or "Tue 1 Dec" on the 1st.
function dayLabel(iso) {
    const d = parseDate(iso);
    return SHORT_DAYS[d.getDay()] + " " + d.getDate() + (d.getDate() === 1 ? " " + Fmt.dayMonth(d, true).split(" ")[1] : "");
}

// The hours shown, one range for all the days: from the earliest real start
// (no later than 8 am) to the later of the latest end of an event that ends
// the day it starts and the latest real start + 1 h (no earlier than 8 pm,
// no later than midnight). A part continued from the day before ("from") has
// neither a real start nor a real end on its day; a part cut at the day's end
// ("until") has no real end.
function hourRange(days) {
    let first = 8 * 60, last = 20 * 60;
    for (const day of days || []) {
        for (const e of timed(day.events)) {
            if (e.from) continue;
            first = Math.min(first, startOf(e));
            last = Math.max(last, startOf(e) + 60);
            if (!e.until) last = Math.max(last, endOf(e));
        }
    }
    return { start: Math.floor(first / 60), end: Math.min(24, Math.ceil(last / 60)) };
}

// One day's timed events in lanes, by start: [{event, lane, lanes}]. Only
// events that overlap as drawn share the width (back to back is no overlap);
// `lanes` is the count across that group of overlapping events. At most 3: an
// event needing a 4th lane is hidden, with any lane-2 event it overlaps; each
// run of overlapping hidden events becomes one {more: N, events, lane: 2}
// entry, whose `event` is a "+N" spanning that run.
// As drawn: every event is at least `lineMins` (one text line, in minutes)
// from where it shows, its start or `top` (the grid's first minute) for a part
// continued from the day before, so a short event and the one right after it
// go side by side; without `lineMins`, at least a minute, so two events with
// no length at the same time do too.
function lanes(events, top, lineMins) {
    const line = Math.max(1, lineMins || 0);
    const items = timed(events).map((e, i) => {
        const shown = top !== undefined ? Math.max(startOf(e), top) : startOf(e);
        return { event: e, i: i, start: startOf(e), end: Math.max(endOf(e), shown + line), realEnd: endOf(e) };
    }).sort((a, b) => a.start - b.start || b.end - a.end || a.i - b.i);
    const out = [];
    let group = [], groupEnd = -1;
    function flush() {
        const ends = [];
        for (const it of group) {
            let lane = ends.findIndex(end => end <= it.start);
            if (lane < 0) { lane = ends.length; ends.push(0); }
            ends[lane] = it.end;
            it.lane = lane;
        }
        const n = Math.min(MAX_LANES, ends.length);
        const last = MAX_LANES - 1;
        const beyond = group.filter(it => it.lane > last);
        const hidden = group.filter(it => it.lane > last
            || it.lane === last && beyond.some(b => b.start < it.end && it.start < b.end));
        for (const it of group)
            if (hidden.indexOf(it) < 0) out.push({ event: it.event, lane: it.lane, lanes: n });
        let run = [], runEnd = -1;
        function pushRun() {
            const first = run.reduce((a, b) => b.start < a.start ? b : a);
            const latest = run.reduce((a, b) => b.realEnd > a.realEnd ? b : a);
            const more = { title: "+" + run.length, start: hhmm(first.start), end: hhmm(Math.min(latest.realEnd, 23 * 60 + 59)) };
            if (first.event.from) more.from = first.event.from;
            if (latest.event.until) more.until = latest.event.until;
            out.push({ event: more, more: run.length, events: run.map(it => it.event), lane: last, lanes: n });
        }
        for (const it of hidden) {                     // in start order, as the group is
            if (run.length && it.start >= runEnd) { pushRun(); run = []; }
            run.push(it);
            runEnd = Math.max(runEnd, it.end);
        }
        if (run.length) pushRun();
        group = [];
    }
    for (const it of items) {
        if (group.length && it.start >= groupEnd) flush();
        group.push(it);
        groupEnd = Math.max(groupEnd, it.end);
    }
    if (group.length) flush();
    return out;
}

// The all-day band: {bars: [{title, firstDay, lastDay, row}], more: [N per
// day], rows}. The same title on consecutive days is one bar (a title once a
// day). Rows go first come, longest first; a day needing more than `maxRows`
// shows "+N more" on the last row instead (N: its events from that row down),
// and a bar in the last row is cut around such days.
function allDayRows(days, maxRows) {
    days = days || [];
    const titles = days.map(day => {
        const seen = [];
        for (const e of day.events || [])
            if (e.allDay && seen.indexOf(e.title) < 0) seen.push(e.title);
        return seen;
    });
    const items = [];
    titles.forEach((ts, d) => ts.forEach(t => {
        if (d > 0 && titles[d - 1].indexOf(t) >= 0) return;      // part of the bar from the day before
        let last = d;
        while (last + 1 < days.length && titles[last + 1].indexOf(t) >= 0) last++;
        items.push({ title: t, firstDay: d, lastDay: last, i: items.length });
    }));
    items.sort((a, b) => a.firstDay - b.firstDay || (b.lastDay - b.firstDay) - (a.lastDay - a.firstDay) || a.i - b.i);
    const rowEnds = [];
    for (const it of items) {
        let row = rowEnds.findIndex(end => end < it.firstDay);
        if (row < 0) { row = rowEnds.length; rowEnds.push(0); }
        rowEnds[row] = it.lastDay;
        it.row = row;
    }
    const on = (it, d) => it.firstDay <= d && d <= it.lastDay;
    const over = days.map((_, d) => items.some(it => it.row >= maxRows && on(it, d)));
    const more = days.map((_, d) => over[d] ? items.filter(it => it.row >= maxRows - 1 && on(it, d)).length : 0);
    const bars = [];
    for (const it of items) {
        if (it.row >= maxRows) continue;
        let first = -1;
        for (let d = it.firstDay; d <= it.lastDay + 1; d++) {
            const shown = d <= it.lastDay && !(it.row === maxRows - 1 && over[d]);
            if (shown && first < 0) first = d;
            if (!shown && first >= 0) {
                bars.push({ title: it.title, firstDay: first, lastDay: d - 1, row: it.row });
                first = -1;
            }
        }
    }
    return { bars: bars, more: more, rows: Math.min(maxRows, rowEnds.length) };
}

// "9:30", "10"; "noon".
function clockShort(m) {
    if (m === 12 * 60) return "noon";
    const h = Math.floor(m / 60) % 24;
    return ((h % 12) || 12) + (m % 60 ? ":" + Fmt.pad2(m % 60) : "");
}
function half(m) { return m % (24 * 60) < 12 * 60 ? "am" : "pm"; }
// "9:30 am" (narrow no-break space, U+202F, before am/pm), "noon", "midnight" (the day's end).
function clockFull(m) {
    if (m === 12 * 60) return "noon";
    if (m === 24 * 60) return "midnight";
    return clockShort(m) + "\u202f" + half(m);
}
// A real start or end, "HH:MM" or "YYYY-MM-DD HH:MM", as "1 am"; with the day's
// name when further than the day before or after `date`.
function realText(stamp, date) {
    const parts = String(stamp).split(" ");
    const text = clockFull(Fmt.mins(parts[parts.length - 1]));
    if (parts.length < 2 || !date) return text;
    const days = Math.round((parseDate(parts[0]) - parseDate(date)) / 86400000);
    return Math.abs(days) > 1 ? SHORT_DAYS[parseDate(parts[0]).getDay()] + " " + text : text;
}

// An event's time as the view shows it: "9:30–10 am", "1–3 pm", "noon–1 pm",
// "11 am–1:30 pm"; cut at the day's end "10 pm ↓ until 1 am"; continued from
// the day before "from 10 pm". `date` is the event's day (calendar.days[i].date).
function timeText(e, date) {
    if (e.from || e.until) {
        const head = e.from ? "from " + realText(e.from, date) : clockFull(startOf(e));
        return e.until ? head + " ↓ until " + realText(e.until, date) : head;
    }
    const s = startOf(e), en = endOf(e);
    if (en <= s) return clockFull(s);
    const bare = s !== 12 * 60 && en !== 12 * 60 && en !== 24 * 60 && half(s) === half(en);
    return (bare ? clockShort(s) : clockFull(s)) + "–" + clockFull(en);
}

// The start alone, when the whole range doesn't fit: "1:30", "noon"; none for
// a part continued from the day before.
function startText(e) { return e.from ? "" : clockShort(startOf(e)); }

// Whether an event on `date` had ended by `nowMins` on `today` (ISO dates).
function isPast(e, date, today, nowMins) {
    if (date !== today) return date < today;
    return !e.until && endOf(e) <= nowMins;
}
