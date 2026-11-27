import QtQuick
import "Fmt.js" as Fmt

// Thermostat: − / set point / +, then "Now 66° · Heating". Shows the cool set
// point instead when the system is cooling. Changes are local until a bridge
// sends them on (climate.set_temperature).
Item {
    id: card
    objectName: "climate"
    required property var climate      // {mode, action, current, heatTo, coolTo}

    width: 168
    height: 95

    function isCooling(c) { return c.mode === "cool" || (c.mode === "heat_cool" && c.action === "cooling"); }
    function reportedFor(c) { return isCooling(c) ? c.coolTo : c.heatTo; }

    readonly property bool cooling: isCooling(climate)
    readonly property int reported: reportedFor(climate)
    property int target: reported
    // New data replaces local changes. (Read climate directly: the bindings
    // above may not have caught up yet when this handler runs.)
    onClimateChanged: target = reportedFor(climate)

    readonly property string action: {
        if (climate.mode === "off")
            return "Off";
        if (target === reported)
            return Fmt.capitalize(climate.action);
        if (cooling)
            return climate.current > target ? "Cooling" : "Idle";
        return climate.current < target ? "Heating" : "Idle";
    }

    function step(delta) {
        let t = target + delta;
        if (cooling)
            t = Math.max(climate.mode === "heat_cool" ? climate.heatTo + 2 : 60, Math.min(90, t));
        else
            t = Math.min(climate.mode === "heat_cool" ? climate.coolTo - 2 : 80, Math.max(45, t));
        target = t;
    }

    SectionLabel { boxTop: 0; text: card.cooling ? "Cool" : "Heat" }

    CircleButton {
        x: -4
        y: 24.2
        iconName: "minus"
        iconSize: 16
        onClicked: card.step(-1)
    }
    Txt {
        x: (card.width - width) / 2
        boxTop: 24.2 + 8
        lineBox: 28
        text: Fmt.deg(card.target)
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h2[0]
    }
    CircleButton {
        x: card.width - 40
        y: 24.2
        iconName: "plus"
        iconSize: 16
        onClicked: card.step(1)
    }

    Txt {
        boxTop: 74.2
        text: "Now " + Fmt.deg(card.climate.current) + " · " + card.action
        color: Theme.grey
    }
}
