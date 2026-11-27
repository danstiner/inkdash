import QtQuick

// Car battery: charge %, a bar with a tick at the charge limit, and the
// add-on's one-line status.
Item {
    id: card
    objectName: "car"
    required property var car          // {battery, limit, line}; battery and limit may be null

    width: Theme.cardWidth
    height: 95

    SectionLabel { boxTop: 0; text: "EV" }

    Txt {
        id: pct
        boxTop: 24.2 + 8
        lineBox: 28
        text: card.car.battery == null ? "—" : Math.round(card.car.battery) + "%"
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h2[0]
    }
    Rectangle {
        id: bar
        x: pct.width + 12
        y: 24.2 + 20
        width: card.width - x
        height: 4
        color: Theme.track
        Rectangle {
            width: parent.width * Math.max(0, Math.min(100, card.car.battery || 0)) / 100
            height: parent.height
            color: Theme.ink
        }
        Rectangle {
            visible: card.car.limit != null && card.car.limit > 0
            x: parent.width * card.car.limit / 100
            y: -4
            width: 2
            height: 12
            color: Theme.ink
        }
    }

    Txt {
        boxTop: 74.2
        color: Theme.grey
        text: card.car.line || ""
    }
}
