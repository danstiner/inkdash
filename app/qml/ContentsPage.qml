import QtQuick
import "Fmt.js" as Fmt

// The contents page, full screen (docs/superpowers/specs/2026-11-30-contents-page-design.md,
// "Part 3"; 16 px padding):
//
//   Contents                                                     ✕
//   ───────────────────────────────  ──────────────────────
//   Cook                          ›  TABLET
//   ───────────────────────────────  Battery     60%
//   Calendar                      ›  Updated     2:46 pm
//   ───────────────────────────────  Connection  Connected
//   ...                              [ Refresh data ] ... [ Exit to reMarkable ]
//                       ‹ 1 / 2 ›    info line
//
// A pure view: values come in as properties and are read once by whoever
// shows the page; taps go out as signals. Eight rows a page, always opened on
// page 1. Nothing here changes with time, so the panel stays calm.
Rectangle {
    id: view
    property var sections: []              // [{key: "cook", name: "Cook"}], in order
    property var battery: null             // {known, level, charging} or null
    property var lastMessageAt             // Date (house time) or undefined
    property bool online: false
    property string info: ""               // the old menu's info line
    signal sectionTapped(string key)
    signal action(string name)             // "refresh" | "clean" | "rotate" | "exit"
    signal touchTestRequested()
    signal closed()

    color: Theme.paper

    // ---- geometry
    readonly property real bottomLimit: Theme.px(584)         // nothing but a pager's tap area below
    readonly property real listRight: Theme.px(517.4)
    readonly property real listTop: Theme.px(84)
    readonly property real rowH: Theme.px(54)
    readonly property real colX: Theme.px(549.3)
    readonly property real colW: width - Theme.pad - colX
    readonly property int perPage: 8

    // ---- paging
    property int page: 0
    readonly property var list: sections || []
    readonly property int pages: Math.max(1, Math.ceil(list.length / perPage))
    readonly property var pageRows: list.slice(page * perPage, (page + 1) * perPage)
    onPagesChanged: if (page >= pages) page = pages - 1

    function turn(delta) {
        const p = page + delta;
        if (p >= 0 && p < pages) page = p;
    }
    // Swipes over the list turn its page.
    SwipeZone {
        objectName: "listZone"
        y: view.listTop
        width: view.listRight + Theme.columnGutter / 2
        height: view.height - y
        onSwiped: kind => view.turn(kind === "up" ? 1 : kind === "down" ? -1 : 0)
    }

    // Taps on the empty areas stop here, so nothing underneath gets them.
    MouseArea {
        objectName: "swallow"
        anchors.fill: parent
    }

    // ---- header, placed as the week view's and the picker's
    readonly property real titleCapTop: Theme.pad
    Txt {
        objectName: "title"
        x: Theme.pad
        boxTop: view.titleCapTop - Theme.capTop(Theme.h2[0], Theme.h2[1], Theme.serifCap)
        text: "Contents"
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h2[0]
        lineBox: Theme.h2[1]
    }
    IconButton {
        objectName: "close"
        x: view.width - Theme.pad - width + (width - Theme.px(24)) / 2
        y: Math.round(view.titleCapTop + Theme.serifCap * Theme.h2[0] / 2 - height / 2)
        iconName: "close-grey"
        onClicked: view.closed()
    }

    // ---- the list
    Repeater {
        model: view.pageRows
        delegate: Item {
            id: row
            required property var modelData
            required property int index
            objectName: "row" + index
            x: Theme.pad
            y: view.listTop + index * view.rowH
            width: view.listRight - Theme.pad
            height: view.rowH

            Rectangle {
                objectName: "rule" + row.index
                width: parent.width
                height: Theme.stroke
                color: Theme.track
            }
            Txt {
                objectName: "name"
                boxTop: Math.round((row.height - Theme.h3[1]) / 2)       // the line box centred in the row
                text: row.modelData.name
                font.family: Theme.serif
                font.weight: Font.Bold
                font.pixelSize: Theme.h3[0]
                lineBox: Theme.h3[1]
            }
            Icon {
                objectName: "chevron"
                name: "chevron-right-grey"
                size: Theme.px(18)
                x: row.width - width
                y: Math.round((row.height - height) / 2)
            }
            MouseArea {
                anchors.fill: parent
                onClicked: view.sectionTapped(row.modelData.key)
            }
        }
    }
    // The rule under the last row.
    Rectangle {
        objectName: "ruleEnd"
        visible: view.pageRows.length > 0
        x: Theme.pad
        y: view.listTop + view.pageRows.length * view.rowH
        width: view.listRight - Theme.pad
        height: Theme.stroke
        color: Theme.track
    }

    // Placed as the recipe card's method pager: the › about level with the list's right edge,
    // its chevron ink on the 584 line.
    Pager {
        objectName: "pager"
        visible: view.pages > 1
        x: view.listRight + Theme.px(15) - width
        y: view.bottomLimit - inkBottom
        page: view.page
        pages: view.pages
        onTurned: p => view.page = p
    }

    // ---- the tablet column
    Rectangle {
        objectName: "tabletRule"
        x: view.colX
        y: view.listTop
        width: view.colW
        height: Theme.stroke
        color: Theme.track
    }
    SectionLabel {
        id: tabletLabel
        objectName: "tabletLabel"
        x: view.colX
        boxTop: view.listTop + Theme.px(14)
        text: "Tablet"
        // A long press (as the time's was) opens the touch test.
        MouseArea {
            anchors.fill: parent
            pressAndHoldInterval: 800
            onPressAndHold: view.touchTestRequested()
        }
    }

    readonly property string batteryText: {
        const b = view.battery;
        if (!b || !b.known) return "";
        return Math.round(b.level) + "%" + (b.charging ? ", charging" : "");
    }
    readonly property string updatedText: {
        const d = view.lastMessageAt;
        return d instanceof Date && !isNaN(d) ? Fmt.clockAmPm(Fmt.hhmm(d)) : "Never";
    }
    readonly property var facts: {
        const f = [];
        if (batteryText) f.push({ key: "battery", label: "Battery", value: batteryText });
        f.push({ key: "updated", label: "Updated", value: updatedText });
        f.push({ key: "connection", label: "Connection", value: view.online ? "Connected" : "Not connected" });
        return f;
    }
    // The values start 76 in, or after the longest label when that is wider ("Connection").
    TextMetrics {
        id: widest
        font.family: Theme.sans
        font.pixelSize: Theme.text[0]
        text: "Connection"
    }
    readonly property real valueX: Math.max(Theme.px(76), Math.ceil(widest.width + Theme.px(8)))
    Column {
        id: factRows
        x: view.colX
        y: tabletLabel.y + tabletLabel.height + Theme.px(10)
        spacing: Theme.px(3.2)
        Repeater {
            model: view.facts
            delegate: Item {
                id: fact
                required property var modelData
                width: view.colW
                height: Theme.text[1]
                Txt {
                    objectName: fact.modelData.key + "Label"
                    boxTop: 0
                    text: fact.modelData.label
                    color: Theme.grey
                }
                Txt {
                    objectName: fact.modelData.key + "Value"
                    x: view.valueX
                    width: fact.width - x
                    boxTop: 0
                    text: fact.modelData.value
                    elide: Text.ElideRight
                }
            }
        }
    }

    Column {
        x: view.colX
        y: factRows.y + factRows.height + Theme.px(20)
        width: view.colW
        spacing: Theme.px(8)
        Repeater {
            model: [
                { text: "Refresh data", name: "refresh" },
                { text: "Clean screen", name: "clean" },
                { text: "Rotate 180°", name: "rotate" },
                { text: "Exit to reMarkable", name: "exit" }
            ]
            delegate: TextButton {
                required property var modelData
                required property int index
                objectName: "button" + index
                width: parent.width
                text: modelData.text
                onClicked: view.action(modelData.name)
            }
        }
    }

    // The info line wraps; its last line's bottom sits on the 584 line.
    Txt {
        objectName: "info"
        x: view.colX
        y: view.bottomLimit - height
        width: view.colW
        wrapMode: Text.Wrap
        text: view.info
        font.pixelSize: Theme.label[0]
        lineBox: Theme.label[1]
        color: Theme.grey
    }
}
