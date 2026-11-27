import QtQuick

// Car battery: charge %, a bar with a tick at the charge limit, and the
// add-on's one-line status.
Item {
    id: card
    objectName: "car"
    required property var car          // {battery, limit, line}; battery and limit may be null

    width: Theme.cardWidth
    height: Theme.px(95)

    SectionLabel { boxTop: 0; text: "EV" }

    Txt {
        id: pct
        boxTop: Theme.px(24.2 + 8)
        lineBox: Theme.px(28)
        text: card.car.battery == null ? "—" : Math.round(card.car.battery) + "%"
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h2[0]
    }
    Rectangle {
        id: bar
        x: pct.width + Theme.px(12)
        y: Theme.px(24.2 + 20)
        width: card.width - x
        height: Theme.px(4)
        color: Theme.track
        Rectangle {
            width: parent.width * Math.max(0, Math.min(100, card.car.battery || 0)) / 100
            height: parent.height
            color: Theme.ink
        }
        Rectangle {
            visible: card.car.limit != null && card.car.limit > 0
            x: parent.width * card.car.limit / 100
            y: -Theme.px(4)
            width: Theme.px(2)
            height: Theme.px(12)
            color: Theme.ink
        }
    }

    Txt {
        boxTop: Theme.px(74.2)
        color: Theme.grey
        text: card.car.line || ""
    }
}
