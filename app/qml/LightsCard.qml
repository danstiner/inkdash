import QtQuick

// Up to three lights as bulb buttons with their names: solid means on. Tap to
// switch; local until a bridge sends it on (light.toggle).
Item {
    id: card
    objectName: "lights"
    required property var lights       // [{entity, name, on}]

    width: 168
    height: 95

    function stateOf(list) { return (list || []).slice(0, 3).map(l => !!l.on); }
    readonly property var shown: (lights || []).slice(0, 3)
    property var on: stateOf(lights)
    onLightsChanged: on = stateOf(lights)   // new data replaces local changes

    function toggle(i) {
        const next = on.slice();
        next[i] = !next[i];
        on = next;
    }

    SectionLabel { boxTop: 0; text: "Lights" }

    Repeater {
        model: card.shown
        delegate: Item {
            id: light
            required property var modelData
            required property int index
            readonly property bool lit: !!card.on[index]
            // Spread across the card; the edge buttons bleed 4 px so their
            // circles line up with the label.
            x: card.shown.length < 2 ? -4
               : -4 + index * (card.width + 8 - 44) / (card.shown.length - 1)
            y: 24.2
            width: 44

            CircleButton {
                iconName: "bulb"
                on: light.lit
                onClicked: card.toggle(light.index)
            }
            Txt {
                anchors.horizontalCenter: parent.horizontalCenter
                boxTop: 44 + 6
                text: light.modelData.name
                color: light.lit ? Theme.ink : Theme.grey
            }
        }
    }
}
