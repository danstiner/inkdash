.pragma library
// The tablet's own battery: the header icon, and when the dashboard
// gives way to the low-battery screen.

const ENTER = 5;        // the low screen at or below this, unplugged
const LEAVE = 10;       // and it stays until the level is above this (or it's plugged in)

// The header icon's fill, in steps of 20: 20 to 100, or 0 (no icon) when unreadable.
function iconStep(known, level) {
    return known ? Math.min(100, Math.max(20, Math.ceil(level / 20) * 20)) : 0;
}

// Black rather than grey below 20%, unplugged.
function iconLow(known, level, charging) { return known && !charging && level < 20; }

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
