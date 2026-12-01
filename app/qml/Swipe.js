.pragma library
// Classify a finger movement: "up", "down", "left", "right", or "" when it
// is too short or too diagonal (the dominant axis must be at least twice the other).

function kind(dx, dy, min) {
    const ax = Math.abs(dx), ay = Math.abs(dy);
    if (ay > min && ay >= 2 * ax)
        return dy < 0 ? "up" : "down";
    if (ax > min && ax >= 2 * ay)
        return dx > 0 ? "right" : "left";
    return "";
}
