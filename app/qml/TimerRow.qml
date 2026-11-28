import QtQuick
import "Fmt.js" as Fmt

// One timer in the activity panel, 92 px tall: "PASTA TIMER", the countdown,
// and bare pause (play while paused) and × icons at the right. Up to 90
// minutes the countdown is a big number and "min"; past that one small line,
// "1 hr 31 min", its tops where the big digits' are. The icons sit at one
// place whichever form shows. A finished timer is the same row in white on
// black, without pause, and a tap anywhere on it dismisses it.
Item {
    id: row
    required property var t          // {key, name, status: "active" | "paused" | "finished", minutes: int | null, removing}
    property real extTop: 0          // finished: the black runs this far above the row, and below it
    property real extBottom: 0       //   (screen px: half the gap to a neighbour)
    signal action(string name)       // timer.pause | timer.resume | timer.cancel | timer.dismiss

    height: Theme.px(92)

    readonly property bool finished: t.status === "finished"
    readonly property bool paused: t.status === "paused"
    readonly property color fg: finished ? Theme.paper : Theme.ink
    readonly property real inset: Theme.px(4)
    readonly property var countdown: Fmt.countdown(t.minutes)
    readonly property bool big: countdown.big !== undefined
    readonly property string titleBase: Fmt.timerTitleBase(t.name)

    readonly property real numberTop: inset + Theme.label[1]
    readonly property real digitBaseline: numberTop + Theme.baselineIn(Theme.h1[0], Theme.h1[1])
    readonly property real digitTop: numberTop + Theme.capTop(Theme.h1[0], Theme.h1[1], Theme.timeCap)
    // The icons' tap areas start here, so the pause glyph's bottom (unit 21 of
    // the icon's 24) sits on the big digits' baseline.
    readonly property real iconsTop: Math.round(digitBaseline - Theme.px(31))
    // A tap off the icons does what the pause slot would.
    readonly property string rowAction: finished ? "timer.dismiss" : (paused ? "timer.resume" : "timer.pause")

    // A bare 24 px icon centred in its 54 x 44 tap area.
    component IconButton: Item {
        id: btn
        property string iconName
        signal clicked()
        width: Theme.px(54)
        height: Theme.px(44)
        Icon {
            objectName: "icon"
            anchors.centerIn: parent
            size: Theme.px(24)
            name: btn.iconName
        }
        MouseArea {
            anchors.fill: parent
            onClicked: btn.clicked()
        }
    }

    Rectangle {
        objectName: "finishedFill"
        visible: row.finished
        y: -row.extTop
        width: row.width
        height: row.height + row.extTop + row.extBottom
        color: Theme.ink
    }
    MouseArea {
        y: row.finished ? -row.extTop : 0
        width: row.width
        height: row.height + (row.finished ? row.extTop + row.extBottom : 0)
        enabled: !row.t.removing         // pending: the row keeps its place, taps ignored
        onClicked: row.action(row.rowAction)
    }

    // "BREAD DOUGH PROO… TIMER": a long name gives way, the ending stays.
    SectionLabel {
        id: title
        objectName: "timerTitle"
        x: row.inset
        boxTop: row.inset
        text: row.titleBase === "" ? "TIMER" : baseMetrics.elidedText + " TIMER"
        color: row.finished ? Theme.paper : Theme.grey
    }
    TextMetrics { id: suffixMetrics; font: title.font; text: " TIMER" }
    TextMetrics {
        id: baseMetrics
        font: title.font
        text: row.titleBase
        elide: Qt.ElideRight
        elideWidth: row.width - 2 * row.inset - suffixMetrics.advanceWidth
    }

    Txt {
        id: number
        objectName: "timerNumber"
        visible: row.big
        x: row.inset
        boxTop: row.numberTop
        text: row.big ? row.countdown.big : ""
        color: row.fg
        font.family: Theme.serifTime
        font.weight: Font.ExtraBold
        font.pixelSize: Theme.h1[0]
        lineBox: Theme.h1[1]
        font.letterSpacing: -Theme.px(1)
    }
    Txt {
        objectName: "timerUnit"
        visible: row.big
        x: number.x + number.width + Theme.px(10)
        boxTop: row.digitTop - Theme.capTop(Theme.h2[0], Theme.h2[1], Theme.serifCap)
        text: "min"
        color: row.fg
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h2[0]
        lineBox: Theme.h2[1]
    }
    Row {
        objectName: "timerHours"
        visible: !row.big && row.countdown.parts !== undefined
        x: row.inset
        y: row.digitTop - Theme.capTop(Theme.h2[0], Theme.h2[1], Theme.timeCap)
        spacing: Theme.px(9)
        Repeater {
            model: row.countdown.parts || []
            Txt {
                required property string modelData
                required property int index
                readonly property bool digits: index % 2 === 0      // number, word, number, word
                boxTop: 0
                text: modelData
                color: row.fg
                font.family: digits ? Theme.serifTime : Theme.serif
                font.weight: digits ? Font.ExtraBold : Font.Bold
                font.pixelSize: Theme.h2[0]
                lineBox: Theme.h2[1]
                font.letterSpacing: digits ? -Theme.px(0.45) : 0    // the big number's -1, at this size
            }
        }
    }

    IconButton {
        objectName: "pauseButton"
        visible: !row.finished
        enabled: !row.t.removing
        x: row.width - Theme.px(108)
        y: row.iconsTop
        iconName: row.paused ? "play" : "pause"
        onClicked: row.action(row.rowAction)
    }
    IconButton {
        objectName: "cancelButton"
        enabled: !row.t.removing
        x: row.width - width
        y: row.iconsTop
        iconName: row.finished ? "x-white" : "x"
        onClicked: row.action(row.finished ? "timer.dismiss" : "timer.cancel")
    }
}
