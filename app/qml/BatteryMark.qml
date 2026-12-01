import QtQuick
import "Power.js" as Power

// A faint battery in four parts, with a badge on its left: a bolt while
// charging, a "!" when low. Its visible properties bind only to the derived
// parts / color / badge, so e-ink redraws only when one of those changes.
Item {
    id: root

    property bool known: false
    property int level: 0
    property bool charging: false

    readonly property int parts: Power.batteryParts(level)
    readonly property bool low: Power.batteryLow(level, charging)
    // Chosen on the tablet: lighter than Theme.grey, darker than Theme.track.
    readonly property color color: low ? Theme.ink : "#aaaaaa"
    readonly property string badge: charging ? "bolt" : low ? "alert" : ""
    // Room the badge takes left of the body (badge + gap), 0 without one.
    readonly property real lead: badge ? Theme.px(5.1) + Theme.px(1.7) : 0

    // Placed on the canvas by itself: badge and body centred across it, the
    // middle on the bottom padding's middle.
    readonly property var origin: Power.batteryOrigin(Theme.canvasWidth, Theme.canvasHeight, Theme.pad, Theme.px(15), Theme.px(7.5), lead)
    x: origin.x
    y: origin.y
    visible: known
    width: lead + body.width + Theme.px(0.6) + Theme.px(1.2)
    height: body.height

    readonly property real inset: 1.1 + 0.625
    readonly property real gap: 0.625
    readonly property real partW: (15 - 2 * inset - 3 * gap) / 4

    Rectangle {
        id: body
        objectName: "body"
        x: root.lead
        width: Theme.px(15)
        height: Theme.px(7.5)
        radius: Theme.px(1.6)
        color: "transparent"
        border.width: Theme.px(1.1)
        border.color: root.color
    }
    Rectangle {
        objectName: "nub"
        x: body.x + body.width + Theme.px(0.6)
        y: Math.round((body.height - height) / 2)
        width: Theme.px(1.2)
        height: Theme.px(2.7)
        color: root.color
    }
    Repeater {
        model: 4
        Rectangle {
            required property int index
            objectName: "part" + index
            visible: index < root.parts
            x: body.x + Theme.px(root.inset + index * (root.partW + root.gap))
            y: Theme.px(root.inset)
            width: Theme.px(root.partW)
            height: body.height - 2 * Theme.px(root.inset)
            color: root.color
        }
    }

    // The badge: 12 x 18 screen px at the rM2's scale, as tall as the body.
    Item {
        id: badgeBox
        objectName: "badge"
        visible: root.badge !== ""
        width: Theme.px(5.1)
        height: body.height

        // Whole-pixel edges of a 12 x 18 grid cell, at any scale.
        function gx(c) { return Math.round(c * width / 12) }
        function gy(r) { return Math.round(r * height / 18) }

        // The bolt (row runs of the 12 x 18 drawing: top y, rows h, left x, w).
        Repeater {
            objectName: "bolt"
            model: root.badge === "bolt" ? [
                { y: 0, h: 1, x: 6, w: 2 }, { y: 1, h: 2, x: 5, w: 3 }, { y: 3, h: 2, x: 4, w: 4 },
                { y: 5, h: 1, x: 3, w: 5 }, { y: 6, h: 1, x: 2, w: 6 }, { y: 7, h: 1, x: 2, w: 10 },
                { y: 8, h: 2, x: 1, w: 10 }, { y: 10, h: 1, x: 0, w: 10 }, { y: 11, h: 1, x: 4, w: 6 },
                { y: 12, h: 1, x: 4, w: 5 }, { y: 13, h: 2, x: 4, w: 4 }, { y: 15, h: 2, x: 4, w: 3 },
                { y: 17, h: 1, x: 4, w: 2 }] : []
            Rectangle {
                required property var modelData
                x: badgeBox.gx(modelData.x)
                y: badgeBox.gy(modelData.y)
                width: badgeBox.gx(modelData.x + modelData.w) - x
                height: badgeBox.gy(modelData.y + modelData.h) - y
                color: root.color
            }
        }

        // The "!": a 4 x 11 bar, a 3 px gap, a 4 x 4 dot.
        Rectangle {
            objectName: "alertBar"
            visible: root.badge === "alert"
            x: badgeBox.gx(4); y: 0
            width: badgeBox.gx(8) - x; height: badgeBox.gy(11)
            radius: Theme.px(0.4)
            color: root.color
        }
        Rectangle {
            objectName: "alertDot"
            visible: root.badge === "alert"
            x: badgeBox.gx(4); y: badgeBox.gy(14)
            width: badgeBox.gx(8) - x; height: badgeBox.gy(18) - y
            radius: Theme.px(0.4)
            color: root.color
        }
    }
}
