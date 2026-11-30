import QtQuick
import "Fmt.js" as Fmt

// Columns 1-2, top: the time, with the day and the date stacked beside it.
// Long-press anywhere on it for the system menu.
Item {
    id: head
    required property date now
    signal menuRequested()
    // The tablet's battery, at the top right: 0 hides it. Only the step, the low
    // flag and charging change it, so it redraws once per 20%.
    property int batteryStep: 0
    property bool batteryLow: false
    property bool batteryCharging: false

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
    Item {
        id: battery
        objectName: "battery"
        visible: head.batteryStep > 0
        readonly property real bodyW: Theme.px(24)
        readonly property real bodyH: Theme.px(12)
        readonly property real nubW: Theme.px(2)
        width: bodyW + nubW
        height: bodyH
        x: head.width - width
        y: day.boxTop + Theme.h2[1] / 2 - height / 2     // centred on the day line
        readonly property color tone: head.batteryLow ? Theme.ink : Theme.grey
        Icon {
            objectName: "bolt"
            visible: head.batteryCharging
            name: "bolt-grey"
            size: Theme.px(12)
            x: -width - Theme.px(3)
            y: (parent.height - height) / 2
        }
        Rectangle {
            id: outline
            width: battery.bodyW
            height: battery.bodyH
            radius: Theme.px(2)
            color: "transparent"
            border.width: Theme.stroke
            border.color: battery.tone
        }
        Rectangle {                         // the nub
            x: battery.bodyW
            y: (battery.bodyH - height) / 2
            width: battery.nubW
            height: Theme.px(5)
            color: battery.tone
        }
        Rectangle {
            objectName: "fill"
            readonly property real inner: battery.bodyW - 2 * Theme.stroke - 2 * Theme.px(1)
            x: Theme.stroke + Theme.px(1)
            y: x
            width: inner * head.batteryStep / 100
            height: battery.bodyH - 2 * x
            color: battery.tone
        }
    }
    MouseArea {
        width: parent.width
        height: parent.height
        pressAndHoldInterval: 800
        onPressAndHold: head.menuRequested()
    }
}
