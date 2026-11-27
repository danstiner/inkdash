import QtQuick

// The house, exceptions only: nothing but the label when all is well. The
// add-on decides the rows (icon, text, bold when strong); this shows the first
// two and "+N more" past three. Rows hang from just under the label, at the
// same places a full card uses, so the third lines up with the other cards'
// grey lines.
Item {
    id: card
    objectName: "status"
    required property var status       // {label, rows: [{icon, text, strong}]}

    width: Theme.cardWidth
    height: Theme.px(95)

    readonly property int maxRows: 3
    property var extraRows: []         // shown ahead of status.rows (e.g. "Offline since")

    readonly property var rows: {
        const all = (extraRows || []).concat((status && status.rows) || []);
        if (all.length <= maxRows)
            return all;
        return all.slice(0, maxRows - 1).concat([{ icon: "", text: "+" + (all.length - (maxRows - 1)) + " more", strong: false }]);
    }

    readonly property real pitch: Theme.text[1] + Theme.px(5)
    readonly property real lastRowTop: Theme.px(74.2)
    readonly property real firstRowTop: lastRowTop - (maxRows - 1) * pitch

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
            objectName: "row" + index
            y: card.firstRowTop + index * card.pitch
            width: card.width
            height: Theme.text[1]
            // Text from the left edge, under the label; the icon at the right edge.
            Icon {
                id: icon
                objectName: "icon"
                x: card.width - width
                y: (Theme.text[1] - size) / 2
                name: modelData.icon && (modelData.icon + (modelData.strong ? "" : "-grey"))
            }
            Txt {
                objectName: "text"
                width: card.width - (modelData.icon ? icon.width + Theme.px(8) : 0)
                boxTop: 0
                elide: Text.ElideRight
                text: modelData.text
                font.weight: modelData.strong ? Font.Bold : Font.Normal
                color: modelData.strong ? Theme.ink : Theme.grey
            }
        }
    }
}
