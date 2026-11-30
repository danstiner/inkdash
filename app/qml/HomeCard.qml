import QtQuick

// The house, exceptions only: nothing but the label when all is well. The
// add-on decides the rows (icon, text, bold when strong, and an optional
// detail such as a time, right-aligned in grey like TODO's due dates); this
// hides rows whose `hideWith` card is on screen, shows the first two and "+N more" past three, as text at the left edge. Rows hang from just under the label, at the
// same places a full card uses, so the third lines up with the other cards'
// grey lines.
Item {
    id: card
    objectName: "status"
    required property var status       // {label, rows: [{icon, text, strong, detail?}]}

    width: Theme.cardWidth
    height: Theme.px(95)

    readonly property int maxRows: 3
    property var extraRows: []         // shown ahead of status.rows (e.g. "Offline since")

    property var shownCardTypes: []    // rows with `hideWith` among these are left out

    readonly property var rows: {
        const all = (extraRows || []).concat((status && status.rows) || [])
            .filter(r => !(r.hideWith && (shownCardTypes || []).indexOf(r.hideWith) >= 0));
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
        text: (card.status && card.status.label) || "Status"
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
            Icon {
                y: (Theme.text[1] - size) / 2
                name: modelData.icon && (modelData.icon + (modelData.strong ? "" : "-grey"))
            }
            Txt {
                id: detail
                objectName: "detail"
                visible: text !== ""
                x: card.width - width
                boxTop: 0
                text: modelData.detail || ""
                color: Theme.grey
            }
            Txt {
                objectName: "text"
                x: modelData.icon ? Theme.px(18 + 8) : 0
                width: (detail.visible ? detail.x - Theme.px(10) : card.width) - x
                boxTop: 0
                elide: Text.ElideRight
                text: modelData.text
                font.weight: modelData.strong ? Font.Bold : Font.Normal
                color: modelData.strong ? Theme.ink : Theme.grey
            }
        }
    }
}
