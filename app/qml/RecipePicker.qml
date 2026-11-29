import QtQuick

// "What's cooking?" over columns 1-2 (DESIGN.md, "Cooking"). Everything below
// the title sits on one grid of `browseColumns` columns across the picker's
// width: 2 (the dashboard's columns, serif 18 titles) or 3 (24 px gutters,
// sans 16 titles so they fit).
//
//   PLANNED TODAY | RECENT        each left out when empty; side by side when
//   ...           | ...           both show (PLANNED in the first column), else
//                                 across the grid; at most three rows
//   BROWSE                        Mealie's categories with their counts, or
//   ... | ... | ...               one category's recipes A-Z, paged
//
// Lists fill down a column, then the next (newspaper order), their columns
// balanced. A category opens in place with "‹ <Category>" to go back; that is
// local, and starts over when the view does. With only one list (no
// categories: "All recipes"), BROWSE shows its recipes straight away, with
// nothing to go back to.
//
// A tap on a title opens it (openRequested; the dashboard shows its card at
// once). Before the add-on has sent the lists (`loading`: CookingNav's stand-in
// right after Cook), the header and "Loading recipes…".
Item {
    id: pick
    required property var cooking          // {view: "picker", planned: [{id, name, meal}], recent: [{id, name}], categories: [{name, recipes}]}
    property int browseColumns: 2          // 2 or 3
    signal openRequested(var id, string name)
    signal closeRequested()

    property bool loading: false           // no lists yet: the add-on hasn't answered Cook
    readonly property var planned: (cooking && cooking.planned) || []
    readonly property var recent: (cooking && cooking.recent) || []
    readonly property var categories: (cooking && cooking.categories) || []

    // ---- geometry (picker coordinates)
    readonly property int cols: browseColumns === 3 ? 3 : 2
    readonly property real colGap: cols === 3 ? Theme.px(24) : Theme.columnGutter
    readonly property real colW: (width - (cols - 1) * colGap) / cols
    function colX(c) { return c * (colW + colGap); }
    readonly property bool serifRows: cols === 2
    readonly property var rowType: serifRows ? Theme.para : Theme.text      // [size, line]
    readonly property real titleCapTop: Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.serifCap)
    readonly property real bodyTop: Theme.px(56)                      // the first labels
    readonly property real labelToRows: Theme.label[1] + Theme.px(6)
    readonly property real pitch: rowType[1] + Theme.px(6)
    readonly property real sectionGap: Theme.px(12)                   // after a section's last row's pitch
    function fit(rowsTop, bottom) { return Math.max(0, Math.floor((bottom - rowsTop + Theme.px(6)) / pitch)); }
    // Item k of n in c columns, filled down then across, the columns balanced.
    function cell(k, n, c) {
        const r = Math.max(1, Math.ceil(n / Math.max(1, c)));
        return { col: Math.floor(k / r), row: k % r };
    }

    // ---- planned and recent: side by side when both show, else across the grid
    readonly property int maxTopRows: 3
    readonly property int plannedCols: planned.length ? (recent.length ? 1 : cols) : 0
    readonly property int recentCols: recent.length ? cols - plannedCols : 0
    function rowsFor(n, c) { return c ? Math.min(maxTopRows, Math.ceil(n / c)) : 0; }
    readonly property int topRows: Math.max(rowsFor(planned.length, plannedCols), rowsFor(recent.length, recentCols))
    readonly property real topRowsTop: bodyTop + labelToRows
    readonly property var plannedShown: planned.slice(0, plannedCols * topRows)
    readonly property var recentShown: recent.slice(0, recentCols * topRows)

    // ---- browse: the categories, or one category's recipes, paged
    property string category: ""
    property int page: 0
    readonly property bool single: categories.length === 1
    readonly property var current: single ? categories[0]
        : category === "" ? null : (categories.find(c => c.name === category) || null)
    readonly property var browse: current
        ? (current.recipes || []).slice().sort((a, b) => String(a.name).localeCompare(String(b.name)))
        : categories.map(c => ({ name: c.name, count: (c.recipes || []).length }))
    readonly property real browseTop: topRows ? topRowsTop + topRows * pitch + sectionGap : bodyTop
    readonly property real browseRowsTop: browseTop + labelToRows
    // Rows per column: down to the frame's bottom, or above the pager when it pages.
    readonly property int perCol: {
        const all = fit(browseRowsTop, height);
        return Math.max(1, browse.length <= all * cols ? all : fit(browseRowsTop, height - pager.countBaseline));
    }
    readonly property int perPage: perCol * cols
    readonly property int pages: Math.max(1, Math.ceil(browse.length / perPage))
    readonly property var browseShown: browse.slice(page * perPage, (page + 1) * perPage)
    function openCategory(name) { category = name; page = 0; }
    // A category the add-on no longer lists: back to the list.
    onCurrentChanged: if (category !== "" && !current) openCategory("")
    // Down to one list: nothing open; that list is BROWSE now.
    onSingleChanged: if (single) openCategory("")
    onPagesChanged: if (page >= pages) page = pages - 1

    function open(entry) { if (entry && entry.id !== undefined) openRequested(entry.id, entry.name || ""); }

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

    // Until the add-on sends the lists: one grey line, its capitals level with the labels'.
    Txt {
        objectName: "loading"
        visible: pick.loading
        boxTop: pick.bodyTop + Theme.capTop(Theme.label[0], Theme.label[1], Theme.sansCap) - Theme.capTop(Theme.text[0], Theme.text[1], Theme.sansCap)
        text: "Loading recipes…"
        color: Theme.grey
    }

    // A title, one column wide and elided (serif 18 in two columns, sans 16 in
    // three), with an optional grey count at the right.
    component PickRow: Item {
        id: prow
        required property var entry          // {id, name} or {name, count}
        required property int index
        signal tapped()
        width: pick.colW
        height: pick.rowType[1]
        Txt {
            id: count
            objectName: "count"
            visible: prow.entry.count !== undefined
            x: prow.width - width
            boxTop: Theme.baselineIn(pick.rowType[0], pick.rowType[1]) - Theme.baselineIn(Theme.text[0], Theme.text[1])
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
            font.family: pick.serifRows ? Theme.serif : Theme.sans
            font.weight: pick.serifRows ? Font.Medium : Font.Normal
            font.pixelSize: pick.rowType[0]
            lineBox: pick.rowType[1]
        }
        MouseArea {
            y: -Theme.px(3)
            width: prow.width
            height: pick.pitch
            onClicked: prow.tapped()
        }
    }

    // ---- planned and recent
    SectionLabel { objectName: "plannedLabel"; visible: pick.plannedShown.length > 0; boxTop: pick.bodyTop; text: "Planned today" }
    Repeater {
        model: pick.plannedShown
        delegate: PickRow {
            required property var modelData
            readonly property var at: pick.cell(index, pick.plannedShown.length, pick.plannedCols)
            objectName: "plannedRow" + index
            entry: modelData
            x: pick.colX(at.col)
            y: pick.topRowsTop + at.row * pick.pitch
            onTapped: pick.open(entry)
        }
    }
    SectionLabel { objectName: "recentLabel"; visible: pick.recentShown.length > 0; x: pick.colX(pick.plannedCols); boxTop: pick.bodyTop; text: "Recent" }
    Repeater {
        model: pick.recentShown
        delegate: PickRow {
            required property var modelData
            readonly property var at: pick.cell(index, pick.recentShown.length, pick.recentCols)
            objectName: "recentRow" + index
            entry: modelData
            x: pick.colX(pick.plannedCols + at.col)
            y: pick.topRowsTop + at.row * pick.pitch
            onTapped: pick.open(entry)
        }
    }

    // ---- browse
    SectionLabel { objectName: "browseLabel"; visible: !pick.loading && (pick.category === "" || pick.single); boxTop: pick.browseTop; text: "Browse" }
    // "‹ Dinner" in the label's place, in a 44 px tall tap area.
    Item {
        objectName: "back"
        visible: pick.category !== "" && !pick.single
        y: pick.browseTop + Theme.label[1] / 2 - height / 2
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
            required property var modelData
            readonly property var at: pick.cell(index, pick.browseShown.length, pick.cols)
            objectName: "browseRow" + index
            entry: modelData
            x: pick.colX(at.col)
            y: pick.browseRowsTop + at.row * pick.pitch
            onTapped: entry.count !== undefined ? pick.openCategory(entry.name) : pick.open(entry)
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
