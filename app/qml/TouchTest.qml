import QtQuick

// Draws a crosshair under every finger (up to five) with its canvas
// coordinates: a quick check that the touch transform is right.
Rectangle {
    id: test
    signal done()
    color: Theme.paper

    Txt {
        anchors.centerIn: parent
        horizontalAlignment: Text.AlignHCenter
        text: "Touch anywhere.\nMarkers should land under your fingers."
        font.family: Theme.serif
        font.weight: Font.Medium
        font.pixelSize: Theme.para[0]
        lineBox: Theme.para[1]
        color: Theme.grey
    }

    MultiPointTouchArea {
        anchors.fill: parent
        mouseEnabled: true
        maximumTouchPoints: 5
        touchPoints: [
            TouchPoint { id: p0 }, TouchPoint { id: p1 }, TouchPoint { id: p2 },
            TouchPoint { id: p3 }, TouchPoint { id: p4 }
        ]
    }

    Repeater {
        model: [p0, p1, p2, p3, p4]
        delegate: Item {
            id: marker
            required property var modelData
            property bool seen: false
            Connections {
                target: marker.modelData
                function onPressedChanged() { if (marker.modelData.pressed) marker.seen = true; }
            }
            visible: seen
            x: modelData.x
            y: modelData.y
            Rectangle {
                x: -Theme.px(18); y: -Theme.px(18); width: Theme.px(36); height: Theme.px(36); radius: width / 2
                color: marker.modelData.pressed ? Theme.ink : "transparent"
                border.width: Theme.stroke
                border.color: Theme.ink
            }
            Rectangle { x: -Theme.px(1); y: -Theme.px(30); width: Theme.px(2); height: Theme.px(60); color: Theme.ink }
            Rectangle { x: -Theme.px(30); y: -Theme.px(1); width: Theme.px(60); height: Theme.px(2); color: Theme.ink }
            Txt {
                x: Theme.px(24); y: -Theme.px(40)
                text: Math.round(marker.modelData.x) + ", " + Math.round(marker.modelData.y)
                font.weight: Font.Bold
            }
        }
    }

    TextButton {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: Theme.pad
        text: "Done"
        onClicked: test.done()
    }
}
