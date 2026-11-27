import QtQuick
import "Fmt.js" as Fmt

// Column 2, top: the weather now (icon and temperature over today's high and
// low), with the next three days beside it.
Item {
    id: box
    required property var weather      // {condition, temperature, high, low, daily[]} or null

    width: 232
    height: 2 * (Theme.text[1] + 2) + Theme.text[1]

    Item {
        id: current
        visible: !!box.weather

        width: nowIcon.width + 4 + nowTemp.width
        height: Theme.h2[1]
        Icon {
            id: nowIcon
            size: 30
            y: (Theme.h2[1] - size) / 2
            name: Fmt.weatherIcon(box.weather ? box.weather.condition : "", true)
        }
        Txt {
            id: nowTemp
            x: nowIcon.width + 4
            boxTop: 0
            text: Fmt.deg(box.weather ? box.weather.temperature : null)
            font.family: Theme.serif
            font.weight: Font.Bold
            font.pixelSize: Theme.h2[0]
            lineBox: Theme.h2[1]
        }
    }
    Txt {
        visible: !!box.weather
        x: current.width - width
        boxTop: Theme.h2[1] + 2
        text: box.weather ? Fmt.hiLo(box.weather.high, box.weather.low) : ""
        color: Theme.grey
    }

    Repeater {
        model: ((box.weather && box.weather.daily) || []).slice(0, 3)
        delegate: Item {
            required property var modelData
            required property int index
            x: current.width + 14
            y: index * (Theme.text[1] + 2)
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
