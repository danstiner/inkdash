import QtQuick
import "Fmt.js" as Fmt

// Columns 1-2, top: the time, with the day and the date stacked beside it.
// Long-press anywhere on it for the system menu.
Item {
    id: head
    required property date now
    signal menuRequested()

    width: 232
    height: Theme.h1[1]

    Txt {
        id: time
        objectName: "time"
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
        objectName: "day"
        x: time.width + 16
        boxTop: -2                       // its capitals level with the top of the digits
        text: Fmt.dayName(head.now)
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h2[0]
        lineBox: Theme.h2[1]
    }
    Txt {
        id: date
        objectName: "date"
        x: day.x
        boxTop: day.boxTop + Theme.h2[1]
        text: Fmt.dayMonth(head.now)
        color: Theme.grey
    }
    MouseArea {
        width: parent.width
        height: parent.height
        pressAndHoldInterval: 800
        onPressAndHold: head.menuRequested()
    }
}
