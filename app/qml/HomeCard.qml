import QtQuick
import "Fmt.js" as Fmt

// The house, exceptions only: anything that needs attention is a bold line
// with an icon (garage open, a door unlocked, a print running, high power
// draw). When the doors are all shut, that collapses to one grey line. Rows
// stack up from the bottom so the card lines up with its neighbours.
Item {
    id: card
    required property var home         // {printer, power, garage, locks}

    width: 168
    height: 95

    readonly property int maxRows: 3
    readonly property var rows: {
        const h = home || {};
        const alerts = [];
        if (h.garage === "open" || h.garage === "opening")
            alerts.push({ icon: "garage", text: "Garage " + h.garage });
        for (const lock of (h.locks || []))
            if (lock.state !== "locked")
                alerts.push({ icon: "unlock", text: lock.name + " " + (lock.state || "unlocked") });
        const secure = alerts.length === 0;
        if (h.printer && h.printer.state === "printing")
            alerts.push({ icon: "printer", text: h.printer.finishesAt ? "Print done " + Fmt.clock(h.printer.finishesAt)
                                                                      : "Printing" });
        if (h.power && h.power.value >= (h.power.notifyAbove || 0))
            alerts.push({ icon: "bolt", text: "Using " + h.power.value + " " + (h.power.unit || "kW") });

        const rows = alerts.map(a => Object.assign({ strong: true }, a));
        if (secure)
            rows.push({ icon: "check", text: "Everything locked", strong: false });
        if (rows.length > maxRows) {
            const more = rows.length - (maxRows - 1);
            rows.splice(maxRows - 1, rows.length, { icon: "", text: "+" + more + " more", strong: false });
        }
        return rows;
    }

    readonly property real pitch: Theme.text[1] + 5
    readonly property real lastRowTop: 74.2

    SectionLabel {
        boxTop: card.lastRowTop - (card.rows.length - 1) * card.pitch - 5 - Theme.label[1]
        text: "Home"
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
