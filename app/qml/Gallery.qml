import QtQuick
import "Fmt.js" as Fmt

// The artwork alone, as large as the screen allows, with a wall label under
// its left edge and the time under its right. Tap the left or right third to
// browse, the middle to return to the dashboard.
Rectangle {
    id: gallery
    required property var items
    required property url base
    required property int index
    required property date now
    signal closed()
    signal browse(int delta)

    color: Theme.paper
    readonly property var art: items.length ? items[index] : undefined
    readonly property real labelHeight: Theme.caption[1] + Theme.px(2) + Theme.text[1]

    Image {
        id: img
        x: Theme.pad
        y: Theme.pad
        width: parent.width - 2 * Theme.pad
        height: parent.height - 2 * Theme.pad - Theme.px(14) - gallery.labelHeight
        fillMode: Image.PreserveAspectFit
        verticalAlignment: Image.AlignBottom
        sourceSize.width: Math.round(width * Theme.pixelScale)
        sourceSize.height: Math.round(height * Theme.pixelScale)
        smooth: Theme.greyLevels < 2
        source: Theme.artSource(gallery.art ? gallery.base + gallery.art.id + "-full.png" + (gallery.art.rev ? "?v=" + gallery.art.rev : "") : "", "fit")
    }

    readonly property real artLeft: img.x + (img.width - img.paintedWidth) / 2
    readonly property real artRight: artLeft + img.paintedWidth
    readonly property real labelTop: img.y + img.height + Theme.px(14)

    Txt {
        id: clock
        x: gallery.artRight - width
        boxTop: gallery.labelTop + gallery.labelHeight - Theme.h2[1]
        text: Fmt.clock(Fmt.hhmm(gallery.now))
        font.family: Theme.serif
        font.weight: Font.Bold
        font.pixelSize: Theme.h2[0]
        lineBox: Theme.h2[1]
    }
    Txt {
        x: gallery.artLeft
        width: clock.x - x - Theme.columnGutter
        boxTop: gallery.labelTop
        elide: Text.ElideRight
        text: gallery.art ? gallery.art.title : ""
        font.family: Theme.serif
        font.weight: Font.Medium
        font.pixelSize: Theme.caption[0]
        lineBox: Theme.caption[1]
    }
    Txt {
        x: gallery.artLeft
        width: clock.x - x - Theme.columnGutter
        boxTop: gallery.labelTop + Theme.caption[1] + Theme.px(2)
        elide: Text.ElideRight
        text: gallery.art ? [gallery.art.artist, gallery.art.date, gallery.art.medium].join(" · ") : ""
        color: Theme.grey
    }

    MouseArea {
        anchors.fill: parent
        onClicked: mouse => {
            if (mouse.x < width / 3)
                gallery.browse(-1);
            else if (mouse.x > width * 2 / 3)
                gallery.browse(1);
            else
                gallery.closed();
        }
    }
}
