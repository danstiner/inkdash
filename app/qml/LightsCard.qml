import QtQuick

// Up to three lights as bulb buttons with their names: solid means on. Tap to
// switch; local until a bridge sends it on (light.toggle).
Item {
    id: card
    objectName: "lights"
    required property var lights       // [{entity, name, on}]

    property var actions: null         // DataSource-like: live, send(map), actionResult(id, ok, error)
    property int confirmTimeoutMs: 15000
    signal failed(string text)

    width: Theme.cardWidth
    height: Theme.px(95)

    function stateOf(list) { return (list || []).slice(0, 3).map(l => !!l.on); }
    readonly property var shown: (lights || []).slice(0, 3)
    property var on: stateOf(lights)
    // A push replaces only the lights whose reported state (or entity) changed.
    property var seen: (lights || []).slice(0, 3).map(l => ({ entity: l.entity, on: !!l.on }))
    onLightsChanged: {
        clearConfirmed();
        const fresh = (lights || []).slice(0, 3).map(l => ({ entity: l.entity, on: !!l.on }));
        const next = fresh.map((f, i) => {
            const old = seen[i];
            return old && old.entity === f.entity && old.on === f.on ? !!on[i] : f.on;
        });
        seen = fresh;
        on = next;
    }

    // Sent and not yet seen in the data, by light index: {id, entity, want}.
    property var pending: ({})
    function setPending(i, p) {
        const m = Object.assign({}, pending);
        if (p) m[i] = p; else delete m[i];
        pending = m;
        if (Object.keys(m).length === 0)
            confirmTimer.stop();
        else if (p)
            confirmTimer.restart();
    }
    function setOn(i, v) {
        const next = on.slice();
        next[i] = v;
        on = next;
    }
    function clearConfirmed() {
        for (const k in pending) {
            const l = (lights || [])[k];
            if (!l || l.entity !== pending[k].entity || !!l.on === pending[k].want)
                setPending(k, null);
        }
    }
    function revert(i) {
        const l = (lights || [])[i];
        setPending(i, null);
        setOn(i, l ? !!l.on : false);
    }

    function toggle(i) {
        const want = !on[i];
        setOn(i, want);
        if (!(actions && actions.live))
            return;
        const l = lights[i];
        const id = actions.send({ action: "light.set", entity: l.entity, on: want });
        if (id < 0) {
            revert(i);
            failed("Couldn't reach " + l.name);
            return;
        }
        setPending(i, { id: id, entity: l.entity, want: want });
    }
    Timer {
        id: confirmTimer
        interval: card.confirmTimeoutMs
        onTriggered: {
            for (const k in card.pending)
                card.revert(k);
        }
    }
    Connections {
        target: card.actions
        ignoreUnknownSignals: true
        function onActionResult(id, ok, error) {
            if (ok)
                return;
            for (const k in card.pending) {
                if (card.pending[k].id === id) {
                    const name = card.lights[k].name;
                    card.revert(k);
                    card.failed("Couldn't reach " + name);
                    return;
                }
            }
        }
    }

    SectionLabel { boxTop: 0; text: "Lights" }

    // Names are centred under their bulbs, which are close together, so a
    // long name is elided to the room its neighbours leave (at least 6 px
    // apart). At each boundary the names share the room fairly: both keep
    // their width if they fit; otherwise a short one keeps its own half and
    // the other gets the rest, else each gets half. Outer sides are free.
    readonly property real step: shown.length < 2 ? 0 : (width + Theme.px(8) - Theme.px(44)) / (shown.length - 1)
    property var nameWidths: []            // natural widths, measured once per change of lights
    TextMetrics {
        id: nameProbe
        font.family: Theme.sans
        font.pixelSize: Theme.text[0]
    }
    function measureNames() {
        nameWidths = shown.map(l => { nameProbe.text = l.name; return nameProbe.advanceWidth; });
    }
    onShownChanged: measureNames()
    Component.onCompleted: measureNames()
    // Half of name i's width that the boundary with name j leaves it.
    function halfAt(i, j) {
        const L = step - Theme.px(6), wi = nameWidths[i] / 2, wj = nameWidths[j] / 2;
        if (wi + wj <= L) return wi;
        if (wi < L / 2) return wi;
        if (wj < L / 2) return L - wj;
        return L / 2;
    }
    function nameWidth(i) {
        const w = nameWidths[i];
        if (w === undefined) return 0;
        let half = w / 2;
        if (i > 0) half = Math.min(half, halfAt(i, i - 1));
        if (i < shown.length - 1) half = Math.min(half, halfAt(i, i + 1));
        return Math.max(0, 2 * half);
    }

    Repeater {
        model: card.shown
        delegate: Item {
            id: light
            required property var modelData
            required property int index
            readonly property bool lit: !!card.on[index]
            // Spread across the card; the edge buttons bleed 4 px so their
            // circles line up with the label.
            x: card.shown.length < 2 ? -Theme.px(4)
               : -Theme.px(4) + index * card.step
            y: Theme.px(24.2)
            width: Theme.px(44)

            CircleButton {
                iconName: "bulb"
                on: light.lit
                onClicked: card.toggle(light.index)
            }
            Txt {
                anchors.horizontalCenter: parent.horizontalCenter
                objectName: "name" + light.index
                boxTop: Theme.px(44 + 6)
                text: light.modelData.name
                width: card.nameWidth(light.index)
                elide: Text.ElideRight
                color: light.lit ? Theme.ink : Theme.grey
            }
        }
    }
}
