import QtQuick
import "Fmt.js" as Fmt

// Column 1: the time, the day and date, then the weather (now, today's high
// and low, and the next three days). Long-press the time for the system menu.
Item {
    id: head
    required property date now
    required property var weather
    signal menuRequested()

    width: 232
    height: 188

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
        readonly property bool fits: x + fullDate.advanceWidth <= head.width + Theme.gutter / 2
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

    // ---- weather
    readonly property real weatherTop: day.boxTop + Theme.h2[1] + 18

    Item {
        id: current
        visible: !!head.weather
        y: head.weatherTop
        width: nowIcon.width + 4 + nowTemp.width
        height: Theme.h2[1]
        Icon {
            id: nowIcon
            size: 30
            y: (Theme.h2[1] - size) / 2
            name: Fmt.weatherIcon(head.weather ? head.weather.condition : "", true)
        }
        Txt {
            id: nowTemp
            x: nowIcon.width + 4
            boxTop: 0
            text: Fmt.deg(head.weather ? head.weather.temperature : null)
            font.family: Theme.serif
            font.weight: Font.Bold
            font.pixelSize: Theme.h2[0]
            lineBox: Theme.h2[1]
        }
    }
    Txt {
        visible: !!head.weather
        x: current.width - width
        boxTop: head.weatherTop + Theme.h2[1] + 2
        text: head.weather ? Fmt.hiLo(head.weather.high, head.weather.low) : ""
        color: Theme.grey
    }

    Repeater {
        model: ((head.weather && head.weather.daily) || []).slice(0, 3)
        delegate: Item {
            required property var modelData
            required property int index
            x: current.width + 14
            y: head.weatherTop + index * (Theme.text[1] + 2)
            height: Theme.text[1]
            // The day column fits the widest name ("Wed" is 31 px), then a 6 px gap.
            readonly property real iconX: 32 + 6
            Txt { boxTop: 0; text: modelData.day; color: Theme.grey }
            Icon {
                x: parent.iconX
                y: (Theme.text[1] - size) / 2
                name: Fmt.weatherIcon(modelData.condition, false)
            }
            Txt { x: parent.iconX + 18 + 2 + 4; boxTop: 0; text: Fmt.hiLo(modelData.high, modelData.low) }
        }
    }
}
