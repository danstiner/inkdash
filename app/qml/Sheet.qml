import QtQuick

// Modal card with a hard offset shadow (no translucency: it dithers badly on
// e-ink). Tapping outside the card closes it.
Item {
    id: sheet
    default property alias content: body.data
    property int cardWidth: Theme.px(360)
    property int padding: Theme.px(24)
    signal closed()

    MouseArea {
        anchors.fill: parent
        onClicked: sheet.closed()
    }
    Rectangle {
        x: card.x + Theme.px(6)
        y: card.y + Theme.px(6)
        width: card.width
        height: card.height
        radius: card.radius
        color: Theme.ink
    }
    Rectangle {
        id: card
        anchors.centerIn: parent
        width: sheet.cardWidth
        height: body.childrenRect.height + 2 * sheet.padding
        radius: Theme.px(12)
        color: Theme.paper
        border.width: Theme.stroke
        border.color: Theme.ink
        MouseArea { anchors.fill: parent }    // swallow taps on the card itself
        Item {
            id: body
            x: sheet.padding
            y: sheet.padding
            width: parent.width - 2 * sheet.padding
        }
    }
}
