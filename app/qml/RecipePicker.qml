import QtQuick

// "What's cooking?" over columns 1-2 (DESIGN.md, "Cooking"): PLANNED TODAY
// (left out when nothing is planned) and RECENT in column 1, BROWSE in column
// 2, Mealie's categories with their counts. A category opens in place, its
// recipes A-Z and paged, with "‹ <Category>" to go back; that is local, and
// starts over when the view does. With only one list (no categories: "All
// recipes"), BROWSE shows its recipes straight away, with nothing to go back to.
//
// Tapping a title marks it pending (grey) and asks the add-on to open it; the
// card replaces the picker when the add-on pushes it. A failure or
// openTimeoutMs of silence un-marks it and reports "Recipe failed".
Item {
    id: pick
    required property var cooking          // {view: "picker", planned: [{id, name, meal}], recent: [{id, name}], categories: [{name, recipes}]}
    property var actions: null
    property int openTimeoutMs: 35000   // the add-on allows cooking actions 30 s
    signal failed(string text)
    signal closeRequested()

    readonly property var planned: (cooking && cooking.planned) || []
    readonly property var recent: (cooking && cooking.recent) || []
    readonly property var categories: (cooking && cooking.categories) || []

    // ---- geometry (picker coordinates)
    readonly property real colW: (width - Theme.columnGutter) / 2
    readonly property real col2X: colW + Theme.columnGutter
    readonly property real titleCapTop: Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.serifCap)
    readonly property real bodyTop: Theme.px(56)                      // the sections' labels
    readonly property real labelToRows: Theme.label[1] + Theme.px(6)
    readonly property real pitch: Theme.para[1] + Theme.px(6)
    readonly property real sectionGap: Theme.px(12)                   // after a section's last row's pitch
    function fit(rowsTop, bottom) { return Math.max(0, Math.floor((bottom - rowsTop + Theme.px(6)) / pitch)); }

    // Column 1: planned, then recent, as many as fit.
    readonly property real plannedRowsTop: bodyTop + labelToRows
    readonly property var plannedShown: planned.slice(0, fit(plannedRowsTop, height))
    readonly property real recentTop: plannedShown.length ? plannedRowsTop + plannedShown.length * pitch + sectionGap : bodyTop
    readonly property real recentRowsTop: recentTop + labelToRows
    readonly property var recentShown: recent.slice(0, fit(recentRowsTop, height))

    // Column 2: the categories, or one category's recipes, paged.
    property string category: ""
    property int page: 0
    readonly property bool single: categories.length === 1
    readonly property var current: single ? categories[0]
        : category === "" ? null : (categories.find(c => c.name === category) || null)
    readonly property var browse: current
        ? (current.recipes || []).slice().sort((a, b) => String(a.name).localeCompare(String(b.name)))
        : categories.map(c => ({ name: c.name, count: (c.recipes || []).length }))
    readonly property real browseRowsTop: bodyTop + labelToRows
    readonly property int perPage: {
        const all = fit(browseRowsTop, height);
        return Math.max(1, browse.length <= all ? all : fit(browseRowsTop, height - pager.countBaseline));
    }
    readonly property int pages: Math.max(1, Math.ceil(browse.length / perPage))
    readonly property var browseShown: browse.slice(page * perPage, (page + 1) * perPage)
    function openCategory(name) { category = name; page = 0; }
    // A category the add-on no longer lists: back to the list.
    onCurrentChanged: if (category !== "" && !current) openCategory("")
    // Down to one list: nothing open; that list is BROWSE now.
    onSingleChanged: if (single) openCategory("")
    onPagesChanged: if (page >= pages) page = pages - 1

    // ---- opening a recipe
    property string pendingId: ""
    property int pendingReq: -1
    function open(id) {
        if (pendingId !== "" || id === undefined || !(actions && actions.live)) return;
        const req = actions.send({ action: "cooking.open", recipe: id });
        if (req < 0) {
            failed("Recipe failed");
            return;
        }
        pendingId = String(id);
        pendingReq = req;
        openTimer.restart();
    }
    function unmark() {
        openTimer.stop();
        pendingId = "";
        pendingReq = -1;
    }
    Timer {
        id: openTimer
        interval: pick.openTimeoutMs
        onTriggered: {
            pick.unmark();
            pick.failed("Recipe failed");
        }
    }
    Connections {
        target: pick.actions
        ignoreUnknownSignals: true
        function onActionResult(id, ok, error) {
            if (!ok && pick.pendingId !== "" && id === pick.pendingReq) {
                pick.unmark();
                pick.failed("Recipe failed");
            }
        }
    }

    // ---- header, placed as the recipe card's
    Txt {
        objectName: "title"
        width: close.x - Theme.px(4)
        boxTop: 0
        text: "What's cooking?"
        elide: Text.ElideRight
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h3[0]
        lineBox: Theme.h3[1]
    }
    IconButton {
        id: close
        objectName: "close"
        x: pick.width - width + (width - Theme.px(24)) / 2
        y: pick.titleCapTop + Theme.serifCap * Theme.h3[0] / 2 - height / 2
        iconName: "x"
        onClicked: pick.closeRequested()
    }

    // A title in serif 18, elided, with an optional grey count at the right.
    component PickRow: Item {
        id: prow
        required property var entry          // {id, name} or {name, count}
        required property int index
        readonly property bool pending: entry.id !== undefined && pick.pendingId === String(entry.id)
        signal tapped()
        width: pick.colW
        height: Theme.para[1]
        Txt {
            id: count
            objectName: "count"
            visible: prow.entry.count !== undefined
            x: prow.width - width
            boxTop: Theme.baselineIn(Theme.para[0], Theme.para[1]) - Theme.baselineIn(Theme.text[0], Theme.text[1])
            text: prow.entry.count === undefined ? "" : String(prow.entry.count)
            color: Theme.grey
        }
        Txt {
            objectName: "name"
            width: (count.visible ? count.x - Theme.px(12) : prow.width)
            boxTop: 0
            text: prow.entry.name || ""
            elide: Text.ElideRight
            maximumLineCount: 1
            font.family: Theme.serif
            font.weight: Font.Medium
            font.pixelSize: Theme.para[0]
            lineBox: Theme.para[1]
            color: prow.pending ? Theme.grey : Theme.ink
        }
        MouseArea {
            y: -Theme.px(3)
            width: prow.width
            height: pick.pitch
            onClicked: prow.tapped()
        }
    }

    // ---- column 1
    SectionLabel { objectName: "plannedLabel"; visible: pick.plannedShown.length > 0; boxTop: pick.bodyTop; text: "Planned today" }
    Repeater {
        model: pick.plannedShown
        delegate: PickRow {
            objectName: "plannedRow" + index
            entry: modelData
            required property var modelData
            y: pick.plannedRowsTop + index * pick.pitch
            onTapped: pick.open(entry.id)
        }
    }
    SectionLabel { objectName: "recentLabel"; visible: pick.recentShown.length > 0; boxTop: pick.recentTop; text: "Recent" }
    Repeater {
        model: pick.recentShown
        delegate: PickRow {
            objectName: "recentRow" + index
            entry: modelData
            required property var modelData
            y: pick.recentRowsTop + index * pick.pitch
            onTapped: pick.open(entry.id)
        }
    }

    // ---- column 2
    SectionLabel { objectName: "browseLabel"; visible: pick.category === "" || pick.single; x: pick.col2X; boxTop: pick.bodyTop; text: "Browse" }
    // "‹ Dinner" in the label's place, in a 44 px tall tap area.
    Item {
        objectName: "back"
        visible: pick.category !== "" && !pick.single
        x: pick.col2X
        y: pick.bodyTop + Theme.label[1] / 2 - height / 2
        width: backText.width + Theme.px(16)
        height: Theme.px(44)
        SectionLabel {
            id: backText
            objectName: "backText"
            boxTop: parent.height / 2 - Theme.label[1] / 2
            text: "‹ " + pick.category
        }
        MouseArea {
            anchors.fill: parent
            onClicked: pick.openCategory("")
        }
    }
    Repeater {
        model: pick.browseShown
        delegate: PickRow {
            objectName: "browseRow" + index
            entry: modelData
            required property var modelData
            x: pick.col2X
            y: pick.browseRowsTop + index * pick.pitch
            onTapped: entry.count !== undefined ? pick.openCategory(entry.name) : pick.open(entry.id)
        }
    }

    Pager {
        id: pager
        objectName: "pager"
        visible: pick.pages > 1
        x: pick.width + Theme.px(15) - width
        y: pick.height - countBaseline
        page: pick.page
        pages: pick.pages
        onTurned: p => pick.page = p
    }
}
