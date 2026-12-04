.pragma library
// Formatting helpers. Data times are local 24h "HH:MM"; the screen shows
// 12-hour times without am/pm where the context is obvious ("2:47", "4:00").

const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = ["January", "February", "March", "April", "May", "June", "July",
                "August", "September", "October", "November", "December"];
// Home Assistant weather conditions with an icon in assets/icons.
const CONDITIONS = ["sunny", "clear-night", "partlycloudy", "cloudy", "rainy", "pouring",
                    "lightning", "lightning-rainy", "snowy", "snowy-rainy", "hail", "fog",
                    "windy", "windy-variant", "exceptional"];

function pad2(n) { return (n < 10 ? "0" : "") + n; }
function mins(t) { if (!t) return 0; const p = String(t).split(":"); return Number(p[0]) * 60 + Number(p[1]); }
function minsOf(date) { return date.getHours() * 60 + date.getMinutes(); }
function hhmm(date) { return pad2(date.getHours()) + ":" + pad2(date.getMinutes()); }
function clock(t) { const m = mins(t); return ((Math.floor(m / 60) % 12) || 12) + ":" + pad2(m % 60); }  // "16:05" -> "4:05"
function clockAmPm(t) { return clock(t) + (mins(t) < 720 ? "\u202fam" : "\u202fpm"); }              // "23:40" -> "11:40 pm" (narrow no-break space, U+202F, before am/pm)
// The "last updated" line shown while the add-on has been silent: "" while online.
function lastUpdated(online, last, now) {
    if (online) return "";
    if (!(last instanceof Date) || isNaN(last)) return "Not updated yet";
    const sameDay = last.getFullYear() === now.getFullYear() && last.getMonth() === now.getMonth() && last.getDate() === now.getDate();
    return "Last updated " + (sameDay ? "" : DAYS[last.getDay()].slice(0, 3) + " ") + clock(hhmm(last));
}
function dayName(date) { return DAYS[date.getDay()]; }
function dayMonth(date, short) {                                         // "26 November", "26 Nov"
    const m = MONTHS[date.getMonth()];
    return date.getDate() + " " + (short ? m.slice(0, 3) : m);
}
function shortDate(iso) {                                                // "2026-11-12" -> "12 Nov"
    const p = String(iso).split("-").map(Number);
    return dayMonth(new Date(p[0], p[1] - 1, p[2]), true);
}
// A Date whose local fields (getHours, getDate…) read the wall clock of the
// zone `offsetSeconds` east of UTC at the moment `ms`, whatever the device's
// own zone. The dashboard formats times from local fields throughout.
function inZone(ms, offsetSeconds) {
    return new Date(ms + (offsetSeconds + new Date(ms).getTimezoneOffset() * 60) * 1000);
}
// The index in `items` of the artwork for `date` (a house-time Date): the catalog's
// schedule ({start: "2026-12-04", ids: [...]}) names one work per day from its start,
// by id. On a day it doesn't cover (before the start, past the end, an id not in
// `items`) the work is a random one: the date scrambled, so it holds all day and
// nothing is remembered. -1 with no items.
function artOfDay(items, schedule, date) {
    if (!items || !items.length)
        return -1;
    const p = schedule && schedule.ids ? String(schedule.start).split("-").map(Number) : [];
    if (p.length === 3) {
        // Whole days between two local midnights; rounding absorbs a daylight-saving hour.
        const day = Math.round((new Date(date.getFullYear(), date.getMonth(), date.getDate())
                                - new Date(p[0], p[1] - 1, p[2])) / 86400000);
        const k = day >= 0 && day < schedule.ids.length ? items.findIndex(a => a.id === schedule.ids[day]) : -1;
        if (k >= 0)
            return k;
    }
    let h = Math.imul(date.getFullYear() * 372 + date.getMonth() * 31 + date.getDate(), 2654435761) >>> 0;
    h = Math.imul(h ^ (h >>> 15), 2246822519) >>> 0;
    return ((h ^ (h >>> 13)) >>> 0) % items.length;
}
function dayOfYear(date) { return Math.floor((date - new Date(date.getFullYear(), 0, 1)) / 86400000); }
function deg(n) { return n == null ? "—" : Math.round(Number(n)) + "°"; }
function hiLo(high, low) { return deg(high) + "/ " + deg(low); }
function capitalize(s) { s = String(s || ""); return s.charAt(0).toUpperCase() + s.slice(1); }
function weatherIcon(condition, hero) {
    const c = CONDITIONS.indexOf(condition) >= 0 ? condition : "cloudy";
    return "weather-" + c + (hero ? "-hero" : "");
}
// Whole minutes left, rounded up, so the last minute reads "1 min" until it ends.
function minutesLeft(ms) { return Math.max(1, Math.ceil(ms / 60000)); }
// A timer's countdown from its whole minutes left: {big: "40"} (drawn with
// "min") up to 90 minutes; past that {parts: ["1", "hr", "31", "min"]}, without
// the minutes when they are 0, and from 10 hours whole hours rounded up
// (["11", "hr"]). {} when the time isn't known.
function countdown(minutes) {
    if (!Number.isFinite(minutes)) return {};
    if (minutes <= 90) return { big: String(minutes) };
    if (minutes >= 600) return { parts: [String(Math.ceil(minutes / 60)), "hr"] };
    const m = minutes % 60;
    return { parts: [String(Math.floor(minutes / 60)), "hr"].concat(m ? [String(m), "min"] : []) };
}
// "Pasta timer" -> "PASTA": the row's title adds " TIMER" itself.
function timerTitleBase(name) { return String(name || "").replace(/\s*timer\s*$/i, "").trim().toUpperCase(); }
