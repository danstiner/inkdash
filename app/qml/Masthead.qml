import QtQuick
import "Fmt.js" as Fmt

// Column 1, top: the time, then the day and date. Long-press the time for the
// system menu.
Item {
    id: head
    required property date now
    signal menuRequested()

    width: 232
    height: Theme.h1[1] + 10 + Theme.h2[1]

    Txt {
        id: time
        boxTop: 0
        text: Fmt.clock(Fmt.hhmm(head.now))
        font.family: Theme.serifTime
        font.weight: Font.ExtraBold
        font.pixelSize: Theme.h1[0]
        lineBox: Theme.h1[1]
        font.letterSpacing: -1
    }
    Txt {
        id: day
        boxTop: Theme.h1[1] + 10
        text: Fmt.dayName(head.now)
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h2[0]
        lineBox: Theme.h2[1]
    }
    Txt {
        id: date
        x: day.width + 10
        anchors.baseline: day.baseline
        // "Wednesday 30 September" is too long: it may lean into half the
        // gutter, beyond that the month is shortened.
        readonly property bool fits: x + fullDate.advanceWidth <= head.width + Theme.columnGutter / 2
        text: Fmt.dayMonth(head.now, !fits)
        color: Theme.grey
        TextMetrics { id: fullDate; font: date.font; text: Fmt.dayMonth(head.now) }
    }
    MouseArea {
        width: parent.width
        height: day.y + day.height
        pressAndHoldInterval: 800
        onPressAndHold: head.menuRequested()
    }
}
