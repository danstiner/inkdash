import QtQuick
import "Fmt.js" as Fmt

// Thermostat: − / set point / +, then "Now 66° · Heating". Shows the cool set
// point instead when the system is cooling. Changes are local until a bridge
// sends them on (climate.set_temperature). Any number may be null when its
// source is unavailable; it then shows "—".
Item {
    id: card
    objectName: "climate"
    required property var climate      // {entity, mode, action, current, humidity, heatTo, coolTo}
    property var actions: null         // DataSource-like: live, send(map), actionResult(id, ok, error)
    property int debounceMs: 1500
    property int confirmTimeoutMs: 15000
    signal failed(string text)

    width: 168
    height: 95

    function num(v) { return typeof v === "number" && !isNaN(v) ? v : null; }
    function isCooling(c) { return c.mode === "cool" || (c.mode === "heat_cool" && c.action === "cooling"); }
    function reportedFor(c) { return num(isCooling(c) ? c.coolTo : c.heatTo); }

    readonly property bool cooling: isCooling(climate)
    readonly property var reported: reportedFor(climate)
    property var target: reported
    // A push that reports different set points replaces local changes; one
    // that reports the same ones leaves them alone. (Read climate directly:
    // the bindings above may not have caught up yet when this handler runs.)
    property string seen: reportedKey(climate)
    function reportedKey(c) { return JSON.stringify({ mode: c.mode, heatTo: c.heatTo, coolTo: c.coolTo }); }
    onClimateChanged: {
        const key = reportedKey(climate);
        const changed = key !== seen;
        seen = key;
        if (debounce.running)
            return;                     // mid-adjustment: taps win over any push
        const rep = reportedFor(climate);
        if (pending) {
            if (rep === pending.value) {
                pending = null;         // confirmed; keep target
                confirmTimer.stop();
            } else if (changed) {
                pending = null;         // someone else changed it; theirs wins
                confirmTimer.stop();
                target = rep;
            }
            return;
        }
        if (changed)
            target = rep;
    }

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
        if (target === null)
            return;
        let t = target + delta;
        if (cooling) {
            const floor = climate.mode === "heat_cool" && num(climate.heatTo) !== null ? climate.heatTo + 2 : 60;
            t = Math.max(floor, Math.min(90, t));
        } else {
            const ceiling = climate.mode === "heat_cool" && num(climate.coolTo) !== null ? climate.coolTo - 2 : 80;
            t = Math.min(ceiling, Math.max(45, t));
        }
        if (t === target)
            return;
        target = t;
        if (actions && actions.live)
            debounce.restart();
    }

    // The value sent and not yet seen in the data: {id, value}, or null.
    property var pending: null
    function revert() {
        pending = null;
        confirmTimer.stop();
        target = reported;
    }
    function fail() {
        revert();
        failed("Couldn't reach the thermostat");
    }
    Timer {
        id: debounce
        interval: card.debounceMs
        onTriggered: {
            if (!(card.actions && card.actions.live) || card.target === null)
                return;
            const value = card.target;
            const id = card.actions.send({ action: "climate.set", entity: card.climate.entity,
                                           target: card.cooling ? "cool" : "heat", value: value });
            if (id < 0) {
                card.fail();
                return;
            }
            card.pending = { id: id, value: value };
            confirmTimer.restart();
        }
    }
    Timer {
        id: confirmTimer
        interval: card.confirmTimeoutMs
        onTriggered: if (card.pending) card.revert()
    }
    Connections {
        target: card.actions
        ignoreUnknownSignals: true
        function onActionResult(id, ok, error) {
            if (!card.pending || card.pending.id !== id || ok)
                return;
            card.fail();
        }
    }

    SectionLabel { boxTop: 0; text: card.cooling ? "Cool" : "Heat" }
    SectionLabel {
        objectName: "rh"
        boxTop: 0
        anchors.right: parent.right
        visible: card.climate.humidity != null
        text: visible ? Math.round(card.climate.humidity) + "% RH" : ""
    }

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
