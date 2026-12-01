import QtQuick

// "‹ 1 / 2 ›" for the cooking view: chevrons in 44 px tap areas (ink when
// there is a page that way, track grey when not) around the grey count. The
// chevrons' lowest ink is `inkBottom` below the pager's top; a parent puts that
// on its own bottom edge (`y: height - inkBottom`). Turning a page is an ordinary (partial) update.
Item {
    id: pager
    required property int page          // 0-based
    required property int pages
    signal turned(int page)

    readonly property real tap: Theme.px(44)
    // The count's baseline, from the top: its line box is centred in the tap areas.
    readonly property real countBaseline: (tap - Theme.text[1]) / 2 + Theme.baselineIn(Theme.text[0], Theme.text[1])

    // The lowest ink of either chevron, from the pager's top.
    readonly property real inkBottom: Math.max(prev.inkBottom, next.inkBottom)

    width: 2 * tap + count.width
    height: tap

    component Chevron: Item {
        id: chev
        property string glyph
        property bool on
        signal tapped()
        // The glyph's lowest ink, from the chevron's top: a fixed 0.088 em above the baseline in
        // this font (measured from rendered pixels; TextMetrics.tightBoundingRect reports it at the baseline).
        readonly property real inkBottom: glyphText.y + glyphText.baselineOffset - 0.088 * glyphText.font.pixelSize
        width: pager.tap
        height: pager.tap
        Txt {
            id: glyphText
            objectName: "glyph"
            anchors.centerIn: parent
            text: chev.glyph
            font.pixelSize: Theme.h2[0]
            lineBox: Theme.h2[1]
            color: chev.on ? Theme.ink : Theme.track
        }
        MouseArea {
            anchors.fill: parent
            onClicked: if (chev.on) chev.tapped()
        }
    }

    Chevron {
        id: prev
        objectName: "prev"
        glyph: "‹"
        on: pager.page > 0
        onTapped: pager.turned(pager.page - 1)
    }
    Txt {
        id: count
        objectName: "count"
        x: pager.tap
        boxTop: (pager.tap - Theme.text[1]) / 2
        text: (pager.page + 1) + " / " + pager.pages
        color: Theme.grey
    }
    Chevron {
        id: next
        objectName: "next"
        x: pager.tap + count.width
        glyph: "›"
        on: pager.page < pager.pages - 1
        onTapped: pager.turned(pager.page + 1)
    }
}
