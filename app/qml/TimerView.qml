import QtQuick

// One timer in one of four shapes (ActivityPanel picks):
//   block  finished, full width: name (H3) and "done 6:42" on black
//   line   finished, one inverted line
//   large  the soonest running one: name label, "12 min" in H1, done time, buttons
//   row    a running one on one line: name left, minutes right
// Finished timers are black with white text ("inverted") or a heavy black
// frame on white ("outline"); a tap anywhere on one dismisses it.
Item {
    id: v
    required property var t              // {name, status, minutes, doneText}
    property string mode: "row"
    property string finishedStyle: "inverted"
    signal action(string name)            // timer.dismiss | timer.add | timer.cancel

    readonly property bool finished: mode === "block" || mode === "line"
    readonly property bool inverted: finishedStyle !== "outline"
    readonly property color fg: finished && inverted ? Theme.paper : Theme.ink
    readonly property bool paused: t.status === "paused"
    readonly property string minutesText: t.minutes + " min"

    Rectangle {
        objectName: v.mode === "block" ? "finished0" : (v.mode === "line" ? "line" : "")
        visible: v.finished
        anchors.fill: parent
        property color fill: v.inverted ? Theme.ink : Theme.paper
        color: fill
        border.width: v.inverted ? 0 : Theme.px(4)
        border.color: Theme.ink

        MouseArea {
            anchors.fill: parent
            onClicked: v.action("timer.dismiss")
        }
        Column {
            visible: v.mode === "block"
            x: Theme.pad
            y: Theme.pad
            width: parent.width - 2 * Theme.pad
            spacing: Theme.px(4)
            Txt {
                width: parent.width
                text: v.t.name
                elide: Text.ElideRight
                color: v.fg
                font.pixelSize: Theme.h3[0]
                lineBox: Theme.h3[1]
                font.weight: Font.Medium
            }
            Txt { text: v.t.doneText; color: v.fg }
        }
        Txt {
            visible: v.mode === "line"
            x: Theme.pad
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - 2 * Theme.pad
            elide: Text.ElideRight
            text: v.t.name + " · " + v.t.doneText
            color: v.fg
            font.weight: Font.Medium
        }
    }

    // ---- one-line row
    Item {
        visible: v.mode === "row"
        objectName: v.mode === "row" ? "row" : ""
        anchors.fill: parent
        Txt {
            id: rowMinutes
            anchors.right: parent.right
            text: v.minutesText + (v.paused ? " · paused" : "")
            color: v.paused ? Theme.grey : Theme.ink
        }
        Txt {
            width: parent.width - rowMinutes.width - Theme.px(12)
            elide: Text.ElideRight
            text: v.t.name
        }
    }

    // ---- large
    Item {
        visible: v.mode === "large"
        objectName: v.mode === "large" ? "large" : ""
        anchors.fill: parent

        SectionLabel {
            id: nameLabel
            width: parent.width
            elide: Text.ElideRight
            boxTop: 0
            text: v.t.name
        }
        Txt {
            id: bigNum
            boxTop: Theme.label[1] + Theme.px(8)
            text: String(v.t.minutes)
            font.family: Theme.serifTime
            font.pixelSize: Theme.h1[0]
            lineBox: Theme.h1[1]
        }
        Txt {
            x: bigNum.width + Theme.px(8)
            y: bigNum.y + bigNum.baselineOffset - baselineOffset
            text: "min"
            font.family: Theme.serif
            font.weight: Font.Medium
            font.pixelSize: Theme.h2[0]
            lineBox: Theme.h2[1]
        }
        Txt {
            id: sub
            boxTop: Theme.label[1] + Theme.px(8) + Theme.h1[1] + Theme.px(2)
            text: v.paused ? "paused" : v.t.doneText
            color: Theme.grey
        }
        Row {
            y: parent.height - Theme.px(44)
            spacing: Theme.px(8)
            TextButton {
                objectName: "add"
                text: "+1 min"
                onClicked: v.action("timer.add")
            }
            TextButton {
                objectName: "cancel"
                text: "Cancel"
                onClicked: v.action("timer.cancel")
            }
        }
    }
}
