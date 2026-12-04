import QtQuick

// Car battery: charge %, a bar with a tick at the charge limit, and the
// add-on's status line: its parts joined by ", ", "Unlocked" in bold.
Item {
    id: card
    objectName: "car"
    required property var car          // {battery, limit, status: [{text, strong}], label?}; battery and limit may be null

    width: Theme.cardWidth
    height: Theme.px(95)

    // The car's name from Home Assistant, or "EV" without one.
    SectionLabel { objectName: "label"; boxTop: 0; width: card.width; elide: Text.ElideRight; text: card.car.label || "EV" }

    Txt {
        id: pct
        // the digits centred on the control row's centre line (the buttons', the charge bar's)
        boxTop: Theme.px(24.2 + 22) - Theme.serifCap * Theme.h3[0] / 2 - Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.serifCap)
        lineBox: Theme.h3[1]
        text: card.car.battery == null ? "—" : Math.round(card.car.battery) + "%"
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h3[0]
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
        objectName: "status"
        color: Theme.grey
        textFormat: Text.StyledText
        text: (card.car.status || []).map(p => {
            const t = p.text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
            return p.strong ? "<font color=\"" + Theme.ink + "\"><b>" + t + "</b></font>" : t
        }).join(", ")
    }
}
