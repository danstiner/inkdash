import QtQuick
import "Swipe.js" as Swipe

// Turns touch swipes into swiped(kind, x, y) on lift; x, y is where the finger
// went down, in this item's coordinates. Stack it above the content: taps and
// long presses still reach what is underneath, and a swipe cancels it.
//
// Touch only: a DragHandler would swallow mouse presses before they reach the
// items below it, so mouse input is left out.
// A press held 800 ms (the app's long-press time) before the finger travels is
// a long press, never also a swipe: the grab is stolen at the threshold, and
// if that comes 800 ms or more after the press nothing is emitted on lift.
// The threshold is in scene pixels, so it follows the canvas scale like
// Swipe.kind's canvas-pixel measure does.
// Reads the result from grabChanged: by activeChanged the centroid is already
// reset, but the lifted point still carries its press and end positions.
Item {
    id: layer

    signal swiped(string kind, real x, real y)

    DragHandler {
        target: null
        acceptedDevices: PointerDevice.TouchScreen
        dragThreshold: Theme.px(60) * Theme.pixelScale
        property double pressedAt: 0
        property bool held: false
        onGrabChanged: (transition, point) => {
            if (transition === PointerDevice.GrabPassive) {
                pressedAt = Date.now();
                held = false;
            } else if (transition === PointerDevice.GrabExclusive) {
                held = Date.now() - pressedAt >= 800;
            }
            if (transition !== PointerDevice.UngrabExclusive)
                return;
            if (held)
                return;
            const a = layer.mapFromItem(null, point.scenePressPosition.x, point.scenePressPosition.y);
            const b = layer.mapFromItem(null, point.scenePosition.x, point.scenePosition.y);
            const k = Swipe.kind(b.x - a.x, b.y - a.y, Theme.px(60));
            if (k !== "")
                layer.swiped(k, a.x, a.y);
        }
    }
}
