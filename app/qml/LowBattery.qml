import QtQuick
import "Fmt.js" as Fmt

// Replaces the dashboard when the tablet is nearly flat. Nothing here changes
// while it shows (the "since" time is fixed at entry), so the panel is left
// alone to save what's left.
Rectangle {
    id: low
    property date since
    color: Theme.paper

    // Taps do nothing.
    MouseArea { anchors.fill: parent }

    Column {
        anchors.centerIn: parent
        spacing: Theme.px(14)

        Icon {
            anchors.horizontalCenter: parent.horizontalCenter
            name: "battery-low"
            size: Theme.px(64)
        }
        Txt {
            anchors.horizontalCenter: parent.horizontalCenter
            text: "Battery empty"
            font.family: Theme.serif
            font.weight: Font.Bold
            font.pixelSize: Theme.para[0] * 2
        }
        Txt {
            anchors.horizontalCenter: parent.horizontalCenter
            text: "Plug in the tablet to bring the dashboard back."
            font.family: Theme.serif
            font.pixelSize: Theme.para[0]
        }
        Txt {
            objectName: "since"
            anchors.horizontalCenter: parent.horizontalCenter
            text: "Since " + Fmt.clock(Fmt.hhmm(low.since)) + " " + Fmt.dayName(low.since).substring(0, 3)
            color: Theme.grey
        }
    }
}
