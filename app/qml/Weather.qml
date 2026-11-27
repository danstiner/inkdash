import QtQuick
import "Fmt.js" as Fmt

// Column 3, top: the weather now (icon and temperature over today's high and
// low), with the next three days beside it. The block fills the column: the
// width left over is shared equally between the three gaps (after today,
// after the day names, after the icons).
//
//   ☂ 52°    Fri   ☂   50° / 39°
//   54° / 41°  Sat   ☁   47° / 36°
//              Sun   ☀   49° / 38°
Item {
    id: box
    required property var weather      // {condition, temperature, high, low, daily[]} or null

    width: 232
    readonly property real rowPitch: Theme.text[1] + Theme.px(2)
    height: 2 * rowPitch + Theme.text[1]

    readonly property var days: ((box.weather && box.weather.daily) || []).slice(0, 3)
    FontMetrics { id: fm; font.family: Theme.sans; font.pixelSize: Theme.text[0] }
    // advanceWidth() is a method, which a binding can't watch: each width names
    // its metrics' font so it is measured again once the font is set. Without
    // that, a weather present from the start is measured in the default font.
    readonly property real dayWidth: { fm.font; return Math.max(0, ...days.map(d => fm.advanceWidth(d.day))); }
    readonly property real tempsWidth: { fm.font; return Math.max(0, ...days.map(d => fm.advanceWidth(Fmt.hiLo(d.high, d.low)))); }
    readonly property real gap: Math.max(Theme.px(6), (width - current.width - dayWidth - Theme.px(18) - tempsWidth) / 3)

    // Today's temperature is H2, and smaller only on a day whose reading ("100°",
    // "-10°") would push the forecast past the column at the narrowest gaps.
    // Its icon keeps to the digits: a little over their em (30:28).
    readonly property string nowLabel: Fmt.deg(box.weather ? box.weather.temperature : null)
    readonly property real iconPerEm: 30 / 28
    FontMetrics { id: tm; font.family: Theme.serif; font.weight: Font.Bold; font.pixelSize: Theme.h2[0] }
    readonly property real nowSize: {
        tm.font;
        const room = width - 3 * Theme.px(6) - dayWidth - Theme.px(18) - tempsWidth - Theme.px(4);
        return Math.min(Theme.h2[0], room / (iconPerEm + tm.advanceWidth(nowLabel) / Theme.h2[0]));
    }
    readonly property real dayX: current.width + gap
    readonly property real iconX: dayX + dayWidth + gap
    readonly property real tempsX: iconX + Theme.px(18) + gap

    Item {
        id: current
        visible: !!box.weather

        width: nowIcon.width + Theme.px(4) + nowTemp.width
        height: Theme.h2[1]
        // The digits' tops level with the first forecast row's capitals ("Fri"),
        // the icon centred on the digits.
        readonly property real digitsTop: Theme.capTop(Theme.text[0], Theme.text[1], Theme.sansCap)
        Icon {
            id: nowIcon
            size: Math.round(box.nowSize * box.iconPerEm)
            y: current.digitsTop + Theme.serifCap * box.nowSize / 2 - size / 2
            name: Fmt.weatherIcon(box.weather ? box.weather.condition : "", true)
        }
        Txt {
            id: nowTemp
            x: nowIcon.width + Theme.px(4)
            boxTop: current.digitsTop - Theme.capTop(box.nowSize, Theme.h2[1], Theme.serifCap)
            text: box.nowLabel
            font.family: Theme.serif
            font.weight: Font.Bold
            font.pixelSize: box.nowSize
            lineBox: Theme.h2[1]
        }
    }
    Txt {
        visible: !!box.weather
        x: current.width - width
        // its capitals 8 px under the temperature's digits
        boxTop: current.digitsTop + Theme.serifCap * box.nowSize + Theme.px(8) - Theme.capTop(Theme.text[0], Theme.text[1], Theme.sansCap)
        text: box.weather ? Fmt.hiLo(box.weather.high, box.weather.low) : ""
        color: Theme.grey
    }

    Repeater {
        model: box.days
        delegate: Item {
            required property var modelData
            required property int index
            y: index * box.rowPitch
            width: box.width
            height: Theme.text[1]
            Txt { x: box.dayX; boxTop: 0; text: modelData.day; color: Theme.grey }
            Icon {
                x: box.iconX
                y: (Theme.text[1] - size) / 2
                name: Fmt.weatherIcon(modelData.condition, false)
            }
            Txt { objectName: "temps"; x: box.tempsX; boxTop: 0; text: Fmt.hiLo(modelData.high, modelData.low) }
        }
    }
}
