import QtQuick

// The house, exceptions only. The add-on decides the rows (icon, text, bold
// when strong); this shows the first two and "+N more" past three. The label
// sits at the top like the other cards'; rows stack up from the bottom so the
// last one lines up with their grey lines.
Item {
    id: card
    objectName: "status"
    required property var status       // {label, rows: [{icon, text, strong}]}

    width: 168
    height: 95

    readonly property int maxRows: 3
    property var extraRows: []         // shown ahead of status.rows (e.g. "Offline since")

    readonly property var rows: {
        const all = (extraRows || []).concat((status && status.rows) || []);
        if (all.length <= maxRows)
            return all;
        return all.slice(0, maxRows - 1).concat([{ icon: "", text: "+" + (all.length - (maxRows - 1)) + " more", strong: false }]);
    }

    readonly property real pitch: Theme.text[1] + 5
    readonly property real lastRowTop: 74.2

    SectionLabel {
        objectName: "label"
        boxTop: 0
        text: (card.status && card.status.label) || "Home"
    }

    Repeater {
        model: card.rows
        delegate: Item {
            required property var modelData
            required property int index
            y: card.lastRowTop - (card.rows.length - 1 - index) * card.pitch
            width: card.width
            height: Theme.text[1]
            Icon {
                y: (Theme.text[1] - size) / 2
                name: modelData.icon && (modelData.icon + (modelData.strong ? "" : "-grey"))
            }
            Txt {
                x: 18 + 8
                width: card.width - x
                boxTop: 0
                elide: Text.ElideRight
                text: modelData.text
                font.weight: modelData.strong ? Font.Bold : Font.Normal
                color: modelData.strong ? Theme.ink : Theme.grey
            }
        }
    }
}
