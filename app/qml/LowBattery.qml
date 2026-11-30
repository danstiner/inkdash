import QtQuick
import "Fmt.js" as Fmt

// Replaces the dashboard when the tablet is nearly flat. Nothing here changes
// while it shows (the "since" time is fixed at entry; it appears once, when the
// house zone is known), so the panel is left alone to save what's left.
Rectangle {
    id: low
    property real sinceMs: 0
    property bool zoneKnown: false                  // the house zone has arrived; until then there is no "since" line
    property var houseTime: ms => new Date(ms)      // ms -> Date whose local fields read the house's clock
    readonly property date since: houseTime(sinceMs)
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
            text: "Plug in now"
            font.family: Theme.serif
            font.pixelSize: Theme.para[0]
        }
        Txt {
            objectName: "since"
            anchors.horizontalCenter: parent.horizontalCenter
            visible: low.zoneKnown
            text: "Since " + Fmt.clockAmPm(Fmt.hhmm(low.since)) + " " + Fmt.dayName(low.since).substring(0, 3) + " " + Fmt.dayMonth(low.since, true)
            color: Theme.grey
        }
    }
}
