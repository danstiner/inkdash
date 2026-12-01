.pragma library
// The tablet's own battery: when the dashboard gives way to the low-battery
// screen, and what the tablet reports to the add-on.

const ENTER = 5;        // the low screen at or below this, unplugged
const LEAVE = 10;       // and it stays until the level is above this (or it's plugged in)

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

// The battery mark: parts lit per 20% above 20 (so empty is exactly the
// black "low" range), and when it turns black.
function batteryParts(level) {
    return Math.max(0, Math.min(4, Math.ceil((level - 20) / 20)));
}

function batteryLow(level, charging) {
    return level <= 20 && !charging;
}

// Top-left of the battery mark, in whole screen pixels: the badge (lead) and
// body centred across the canvas, vertically centred on the middle of the
// bottom padding.
function batteryOrigin(canvasWidth, canvasHeight, pad, bodyWidth, bodyHeight, lead) {
    return { x: Math.round((canvasWidth - (lead || 0) - bodyWidth) / 2),
             y: Math.round(canvasHeight - pad / 2 - bodyHeight / 2) };
}
