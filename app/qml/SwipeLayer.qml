import QtQuick
import "Swipe.js" as Swipe

// Turns touch swipes into swiped(kind, x, y) on lift; x, y is where the finger
// went down, in this item's coordinates. Stack it above the content: taps and
// long presses still reach what is underneath, and a swipe cancels it.
//
// Touch only: a DragHandler would swallow mouse presses before they reach the
// items below it, so mouse input is left out.
// Reads the result from grabChanged: by activeChanged the centroid is already
// reset, but the lifted point still carries its press and end positions.
Item {
    id: layer

    signal swiped(string kind, real x, real y)

    DragHandler {
        target: null
        acceptedDevices: PointerDevice.TouchScreen
        dragThreshold: Theme.px(60)
        onGrabChanged: (transition, point) => {
            if (transition !== PointerDevice.UngrabExclusive)
                return;
            const a = layer.mapFromItem(null, point.scenePressPosition.x, point.scenePressPosition.y);
            const b = layer.mapFromItem(null, point.scenePosition.x, point.scenePosition.y);
            const k = Swipe.kind(b.x - a.x, b.y - a.y, Theme.px(60));
            if (k !== "")
                layer.swiped(k, a.x, a.y);
        }
    }
}
