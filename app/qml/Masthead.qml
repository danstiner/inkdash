import QtQuick
import "Fmt.js" as Fmt

// Columns 1-2, top: the time, with the day and the date stacked beside it.
// Long-press anywhere on it for the system menu.
Item {
    id: head
    required property date now
    property string status: ""        // the line under the date; "" hides it
    signal menuRequested()

    width: 232
    height: Theme.h1[1]

    // The digits are proportional, so the day and date sit after the widest
    // time with as many characters ("1:00".."9:59", or "10:00".."12:59"):
    // they move only at 1:00 and 10:00, never as the minutes change.
    property real widest4: 0
    property real widest5: 0
    readonly property real dayX: Math.max(time.text.length > 4 ? widest5 : widest4, time.width) + Theme.px(16)
    TextMetrics {
        id: probe
        font: time.font
    }
    function widest(hours) {
        let w = 0;
        for (const h of hours)
            for (let m = 0; m < 60; m++) {
                probe.text = h + ":" + (m < 10 ? "0" : "") + m;
                w = Math.max(w, probe.advanceWidth);
            }
        return w;
    }
    Component.onCompleted: {
        widest4 = widest([1, 2, 3, 4, 5, 6, 7, 8, 9]);
        widest5 = widest([10, 11, 12]);
    }

    Txt {
        id: time
        objectName: "time"
        boxTop: 0
        text: Fmt.clock(Fmt.hhmm(head.now))
        font.family: Theme.serifTime
        font.weight: Font.ExtraBold
        font.pixelSize: Theme.h1[0]
        lineBox: Theme.h1[1]
        font.letterSpacing: -Theme.px(1)
    }
    Txt {
        id: day
        objectName: "day"
        x: head.dayX
        // its capitals level with the top of the digits
        boxTop: Theme.capTop(Theme.h1[0], Theme.h1[1], Theme.timeCap) - Theme.capTop(Theme.h2[0], Theme.h2[1], Theme.serifCap)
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
    Txt {
        id: lastUpdated
        objectName: "lastUpdated"
        visible: head.status !== ""
        x: day.x
        boxTop: date.boxTop + Theme.text[1]
        text: head.status
        font.bold: true
        color: Theme.ink
    }
    MouseArea {
        width: parent.width
        height: parent.height
        pressAndHoldInterval: 800
        onPressAndHold: head.menuRequested()
    }
}
