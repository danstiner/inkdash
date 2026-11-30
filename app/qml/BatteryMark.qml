import QtQuick
import "Power.js" as Power

// A faint battery in four parts. Its visible properties bind only to the
// derived parts / color, so e-ink redraws only when a quarter or the colour changes.
Item {
    id: root

    property bool known: false
    property int level: 0
    property bool charging: false

    readonly property int parts: Power.batteryParts(level)
    readonly property bool low: Power.batteryLow(level, charging)
    // Chosen on the tablet: lighter than Theme.grey, darker than Theme.track.
    readonly property color color: low ? Theme.ink : "#aaaaaa"

    visible: known
    width: body.width + Theme.px(0.6) + Theme.px(1.2)
    height: body.height

    readonly property real inset: 1.1 + 0.625
    readonly property real gap: 0.625
    readonly property real partW: (15 - 2 * inset - 3 * gap) / 4

    Rectangle {
        id: body
        objectName: "body"
        width: Theme.px(15)
        height: Theme.px(7.5)
        radius: Theme.px(1.6)
        color: "transparent"
        border.width: Theme.px(1.1)
        border.color: root.color
    }
    Rectangle {
        objectName: "nub"
        x: body.width + Theme.px(0.6)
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
            x: Theme.px(root.inset + index * (root.partW + root.gap))
            y: Theme.px(root.inset)
            width: Theme.px(root.partW)
            height: body.height - 2 * Theme.px(root.inset)
            color: root.color
        }
    }
}
