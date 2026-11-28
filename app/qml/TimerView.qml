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
    required property var t              // {name, status, removing, hasTime, minutes, doneText}
    property string mode: "row"
    property string finishedStyle: "inverted"
    property real inset: Theme.pad          // block: ink to edge
    signal action(string name)            // timer.dismiss | timer.add | timer.cancel

    readonly property bool finished: mode === "block" || mode === "line"
    readonly property bool inverted: finishedStyle !== "outline"
    readonly property color fg: finished && inverted ? Theme.paper : Theme.ink
    readonly property bool paused: t.status === "paused"
    readonly property string minutesText: t.hasTime ? t.minutes + " min" : ""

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
            enabled: !v.t.removing              // pending: the block stays as it is, taps ignored
            onClicked: v.action("timer.dismiss")
        }
        Txt {
            visible: v.mode === "block"
            x: Theme.pad
            boxTop: v.inset - Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.sansCap)
            width: parent.width - 2 * Theme.pad
            text: v.t.name
            elide: Text.ElideRight
            color: v.fg
            font.pixelSize: Theme.h3[0]
            lineBox: Theme.h3[1]
            font.weight: Font.Medium
        }
        Txt {
            visible: v.mode === "block"
            x: Theme.pad
            boxTop: v.inset - Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.sansCap) + Theme.h3[1] + Theme.px(4)
            text: v.t.doneText
            color: v.fg
        }
        Txt {
            id: lineDone
            objectName: "lineDone"
            visible: v.mode === "line" && v.t.doneText !== ""
            anchors.right: parent.right
            anchors.rightMargin: Theme.pad
            anchors.verticalCenter: parent.verticalCenter
            text: v.t.doneText
            color: v.fg
        }
        Txt {
            visible: v.mode === "line"
            x: Theme.pad
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - 2 * Theme.pad - (lineDone.visible ? lineDone.width + Theme.px(12) : 0)
            elide: Text.ElideRight
            text: v.t.name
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
        TextMetrics {
            id: numH1
            font.family: Theme.serifTime
            font.pixelSize: Theme.h1[0]
            text: String(v.t.minutes)
        }
        TextMetrics {
            id: unitH2
            font.family: Theme.serif
            font.weight: Font.Medium
            font.pixelSize: Theme.h2[0]
            text: "min"
        }
        // H1 digits if "NNN min" fits the column, else H2.
        readonly property bool bigFits: numH1.advanceWidth + Theme.px(8) + unitH2.advanceWidth <= width
        Txt {
            id: bigNum
            visible: v.t.hasTime
            boxTop: Theme.label[1] + Theme.px(8)
            text: String(v.t.minutes)
            font.family: Theme.serifTime
            font.pixelSize: parent.bigFits ? Theme.h1[0] : Theme.h2[0]
            lineBox: Theme.h1[1]
        }
        Txt {
            visible: v.t.hasTime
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
            boxTop: Theme.label[1] + Theme.px(8) + Theme.h1[1] + Theme.px(9)
            visible: v.t.removing || v.t.doneText !== "" || v.paused
            text: v.t.removing ? "Cancelling…" : (v.paused ? "paused" : v.t.doneText)
            color: Theme.grey
        }
        Row {
            visible: !v.t.removing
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
