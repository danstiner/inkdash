import QtQuick

// "What's cooking?" over columns 1-2 (DESIGN.md, "Cooking"), one column the
// picker's full width (x 16 to 517.4), titles serif 18:
//
//   PLANNED TODAY     left out when nothing is planned; at most three rows
//   BROWSE            Mealie's categories with their counts, or one
//   ...               category's recipes A-Z, paged
//
// RECENT isn't shown for now (user: "Recent is a good idea but let's not do it
// yet"); the add-on still sends it. A category opens in place with
// "‹ <Category>" to go back; that is local, and starts over when the view
// does. With only one list (no categories: "All recipes"), BROWSE shows its
// recipes straight away, with nothing to go back to.
//
// A tap on a title opens it (openRequested; the dashboard shows its card at
// once). Before the add-on has sent the lists (`loading`: CookingNav's stand-in
// right after Cook), the header and "Loading recipes…".
Item {
    id: pick
    required property var cooking          // {view: "picker", planned: [{id, name, meal}], recent (not shown), categories: [{name, recipes}]}
    signal openRequested(var id, string name)
    signal closeRequested()

    property bool loading: false           // no lists yet: the add-on hasn't answered Cook
    readonly property var planned: (cooking && cooking.planned) || []
    readonly property var categories: (cooking && cooking.categories) || []

    // ---- geometry (picker coordinates)
    readonly property real titleCapTop: Theme.capTop(Theme.h3[0], Theme.h3[1], Theme.serifCap)
    readonly property real bodyTop: Theme.px(56)                      // the first label
    readonly property real labelToRows: Theme.label[1] + Theme.px(6)
    readonly property real pitch: Theme.para[1] + Theme.px(6)
    readonly property real sectionGap: Theme.px(12)                   // after a section's last row's pitch
    function fit(rowsTop, bottom) { return Math.max(0, Math.floor((bottom - rowsTop + Theme.px(6)) / pitch)); }

    // ---- planned: at most three rows
    readonly property int maxPlanned: 3
    readonly property var plannedShown: planned.slice(0, maxPlanned)
    readonly property real plannedRowsTop: bodyTop + labelToRows

    // ---- browse: the categories, or one category's recipes, paged
    property string category: ""
    property int page: 0
    readonly property bool single: categories.length === 1
    readonly property var current: single ? categories[0]
        : category === "" ? null : (categories.find(c => c.name === category) || null)
    readonly property var browse: current
        ? (current.recipes || []).slice().sort((a, b) => String(a.name).localeCompare(String(b.name)))
        : categories.map(c => ({ name: c.name, count: (c.recipes || []).length }))
    readonly property real browseTop: plannedShown.length ? plannedRowsTop + plannedShown.length * pitch + sectionGap : bodyTop
    readonly property real browseRowsTop: browseTop + labelToRows
    // Down to the frame's bottom, or above the pager when it pages.
    readonly property int perPage: {
        const all = fit(browseRowsTop, height);
        return Math.max(1, browse.length <= all ? all : fit(browseRowsTop, height - pager.inkBottom));
    }
    readonly property int pages: Math.max(1, Math.ceil(browse.length / perPage))
    readonly property var browseShown: browse.slice(page * perPage, (page + 1) * perPage)
    function openCategory(name) { category = name; page = 0; }
    // Out of an open category, back to the list; false when there is none.
    function up() {
        if (category === "" || single) return false;
        openCategory("");
        return true;
    }
    // A category the add-on no longer lists: back to the list.
    onCurrentChanged: if (category !== "" && !current) openCategory("")
    // Down to one list: nothing open; that list is BROWSE now.
    onSingleChanged: if (single) openCategory("")
    onPagesChanged: if (page >= pages) page = pages - 1

    function open(entry) { if (entry && entry.id !== undefined) openRequested(entry.id, entry.name || ""); }

    function turn(delta) {
        const p = page + delta;
        if (p >= 0 && p < pages) page = p;
    }
    // Swipes over the browse list turn its page.
    SwipeZone {
        objectName: "listZone"
        y: pick.browseTop
        width: pick.width
        height: pick.height - y
        onSwiped: kind => pick.turn(kind === "up" ? 1 : kind === "down" ? -1 : 0)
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
        iconName: "close-grey"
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

    // A title in serif 18, the picker's width and elided, with an optional grey count at the right.
    component PickRow: Item {
        id: prow
        required property var entry          // {id, name} or {name, count}
        required property int index
        signal tapped()
        width: pick.width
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
        }
        MouseArea {
            y: -Theme.px(3)
            width: prow.width
            height: pick.pitch
            onClicked: prow.tapped()
        }
    }

    // ---- planned
    SectionLabel { objectName: "plannedLabel"; visible: pick.plannedShown.length > 0; boxTop: pick.bodyTop; text: "Planned today" }
    Repeater {
        model: pick.plannedShown
        delegate: PickRow {
            required property var modelData
            objectName: "plannedRow" + index
            entry: modelData
            y: pick.plannedRowsTop + index * pick.pitch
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
            onClicked: pick.up()
        }
    }
    Repeater {
        model: pick.browseShown
        delegate: PickRow {
            required property var modelData
            objectName: "browseRow" + index
            entry: modelData
            y: pick.browseRowsTop + index * pick.pitch
            onTapped: entry.count !== undefined ? pick.openCategory(entry.name) : pick.open(entry)
        }
    }

    Pager {
        id: pager
        objectName: "pager"
        visible: pick.pages > 1
        x: pick.width + Theme.px(15) - width
        y: pick.height - inkBottom
        page: pick.page
        pages: pick.pages
        onTurned: p => pick.page = p
    }
}
