.pragma library
// The tablet's own battery: when the Home card warns, and when the dashboard
// gives way to the low-battery screen.

const ENTER = 5;        // the low screen at or below this, unplugged
const LEAVE = 10;       // and it stays until the level is above this (or it's plugged in)

// The Home row's step: 20, 15 or 10 for "under N%", else 0 (no row). The
// low screen takes over at ENTER, so there is no row there.
function warningStep(known, level, charging) {
    if (!known || charging || level <= ENTER)
        return 0;
    return level < 10 ? 10 : level < 15 ? 15 : level < 20 ? 20 : 0;
}

function warningText(step) { return step ? "Battery < " + step + "%" : ""; }

function lowScreen(wasLow, known, level, charging) {
    if (!known)
        return wasLow;          // a failed read changes nothing
    if (charging)
        return false;
    return wasLow ? level <= LEAVE : level <= ENTER;
}

// What the tablet tells the add-on, or null while the battery is unreadable.
function reportMessage(battery) {
    if (!battery.known)
        return null;
    return { type: "device", battery: { level: battery.level, charging: battery.charging } };
}
