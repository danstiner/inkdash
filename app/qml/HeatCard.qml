import QtQuick
import "Fmt.js" as Fmt

// Thermostat: − / set point / +, then "Heating · RH 38%" (the humidity left
// out when unknown). Shows the cool set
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

    width: Theme.cardWidth
    height: Theme.px(95)

    function num(v) { return typeof v === "number" && !isNaN(v) ? v : null; }
    function isCooling(c) { return c.mode === "cool" || (c.mode === "heat_cool" && c.action === "cooling"); }
    function sideOf(c) { return isCooling(c) ? "cool" : "heat"; }
    function reportedOn(c, side) { return num(side === "cool" ? c.coolTo : c.heatTo); }

    // The side being edited: locked from the first tap until the change is
    // confirmed, fails or times out, so a flip of the system's action in
    // between can't move the taps to the other set point.
    property string editingSide: ""
    readonly property string side: editingSide !== "" ? editingSide : sideOf(climate)
    readonly property bool cooling: side === "cool"
    readonly property var reported: reportedOn(climate, side)
    property var target: reported
    // A push that reports different set points (or flips the side with no edit
    // pending) replaces local changes; one that reports the same ones leaves
    // them alone. (Read climate directly: the bindings above may not have
    // caught up yet when this handler runs.)
    property string seenPoints: pointsKey(climate)
    property string seenSide: sideOf(climate)
    function pointsKey(c) { return JSON.stringify({ mode: c.mode, heatTo: c.heatTo, coolTo: c.coolTo }); }
    function unlock() {
        editingSide = "";
        target = reportedOn(climate, sideOf(climate));
    }
    onClimateChanged: {
        const points = pointsKey(climate);
        const pointsChanged = points !== seenPoints;
        const sideChanged = sideOf(climate) !== seenSide;
        seenPoints = points;
        seenSide = sideOf(climate);
        if (debounce.running)
            return;                     // mid-adjustment: taps win over any push
        if (pending) {
            const rep = reportedOn(climate, editingSide);
            if (rep === pending.value) {
                pending = null;         // confirmed
                confirmTimer.stop();
                const locked = editingSide;
                editingSide = "";
                if (sideOf(climate) !== locked)
                    target = reportedOn(climate, sideOf(climate));
            } else if (pointsChanged) {
                pending = null;         // someone else changed it; theirs wins
                confirmTimer.stop();
                unlock();
            }
            return;
        }
        if (pointsChanged || sideChanged)
            target = reportedOn(climate, sideOf(climate));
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
        const s = side;
        if (s === "cool") {
            const floor = climate.mode === "heat_cool" && num(climate.heatTo) !== null ? Math.max(60, climate.heatTo + 2) : 60;
            t = Math.max(floor, Math.min(90, t));
        } else {
            const ceiling = climate.mode === "heat_cool" && num(climate.coolTo) !== null ? Math.min(80, climate.coolTo - 2) : 80;
            t = Math.min(ceiling, Math.max(45, t));
        }
        if (t === target)
            return;
        target = t;
        if (actions && actions.live) {
            editingSide = s;
            debounce.restart();
        }
    }

    // The value sent and not yet seen in the data: {id, value}, or null.
    property var pending: null
    function revert() {
        pending = null;
        confirmTimer.stop();
        unlock();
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
                                           target: card.side, value: value });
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

    CircleButton {
        x: -Theme.px(4)
        y: Theme.px(24.2)
        iconName: "minus"
        iconSize: Theme.px(16)
        onClicked: card.step(-1)
    }
    Txt {
        x: (card.width - width) / 2
        // the digits centred on the control row's centre line (the buttons', the charge bar's)
        boxTop: Theme.px(24.2 + 22) - Theme.serifCap * Theme.h3[0] / 2 - Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.serifCap)
        lineBox: Theme.h3[1]
        text: Fmt.deg(card.target)
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h3[0]
    }
    CircleButton {
        x: card.width - Theme.px(40)
        y: Theme.px(24.2)
        iconName: "plus"
        iconSize: Theme.px(16)
        onClicked: card.step(1)
    }

    Txt {
        objectName: "line"
        width: card.width
        boxTop: Theme.px(74.2)
        elide: Text.ElideRight
        text: card.action
              + (card.climate.humidity != null ? " · RH " + Math.round(card.climate.humidity) + "%" : "")
        color: Theme.grey
    }
}
