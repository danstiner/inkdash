import QtQuick

// One player in the activity panel, 108 px tall: its name, the song (serif)
// and artist (grey), bare previous / play-pause / next icons beneath, and the
// cover at the right. Only the icons take taps. Without a cover, or with one
// that won't load, its place stays empty and nothing else moves.
Item {
    id: row
    required property var m          // {entity, player, title, artist, playing, canPrevious, canNext, cover}
    signal action(string name)       // media.previous | media.play_pause | media.next

    height: Theme.px(108)

    readonly property real inset: Theme.px(4)
    readonly property real titleTop: inset + Theme.label[1]
    readonly property bool hasCover: !!m.cover
    readonly property real textWidth: (hasCover ? cover.x - Theme.px(8) : width - inset) - inset

    // The icons' tap areas: a 54 px step from 9 px left of the inset, so the first glyph lines up with the text.
    readonly property real iconsTop: titleTop + Theme.px(41.6)
    function iconLeft(slot) { return inset - Theme.px(9) + slot * Theme.px(54); }

    // A bare 24 px icon centred in its 54 x 44 tap area.
    component IconButton: Item {
        id: btn
        property string iconName
        signal clicked()
        width: Theme.px(54)
        height: Theme.px(44)
        Icon {
            objectName: "icon"
            anchors.centerIn: parent
            size: Theme.px(24)
            name: btn.iconName
        }
        MouseArea {
            anchors.fill: parent
            onClicked: btn.clicked()
        }
    }

    SectionLabel {
        objectName: "mediaPlayer"
        x: row.inset
        width: row.width - 2 * row.inset
        boxTop: row.inset
        text: row.m.player || ""
        elide: Text.ElideRight
        maximumLineCount: 1
    }
    // Top at the song title's capitals; its bottom then meets the icons' glyphs.
    Image {
        id: cover
        objectName: "cover"
        visible: status === Image.Ready
        x: row.width - row.inset - width
        y: Math.round(row.titleTop + Theme.capTop(Theme.text[0], Theme.text[1], Theme.serifCap))
        width: Theme.px(67)
        height: Theme.px(67)
        fillMode: Image.PreserveAspectCrop
        sourceSize.width: Math.round(width * Theme.pixelScale)
        sourceSize.height: Math.round(height * Theme.pixelScale)
        smooth: Theme.greyLevels < 2
        source: Theme.artSource(row.m.cover, "crop")
    }
    Txt {
        objectName: "mediaTitle"
        x: row.inset
        width: row.textWidth
        boxTop: row.titleTop
        text: row.m.title || ""
        elide: Text.ElideRight
        maximumLineCount: 1
        font.family: Theme.serif
        font.weight: Font.Medium
        lineBox: Theme.text[1]
    }
    Txt {
        objectName: "mediaArtist"
        x: row.inset
        width: row.textWidth
        boxTop: row.titleTop + Theme.text[1]
        text: row.m.artist || ""
        elide: Text.ElideRight
        maximumLineCount: 1
        color: Theme.grey
        lineBox: Theme.text[1]
    }

    // Previous and next only when the player supports them; their slots stay empty otherwise.
    IconButton {
        objectName: "previousButton"
        x: row.iconLeft(0)
        y: row.iconsTop
        visible: !!row.m.canPrevious
        iconName: "skip-back"
        onClicked: row.action("media.previous")
    }
    IconButton {
        objectName: "playPauseButton"
        x: row.iconLeft(1)
        y: row.iconsTop
        iconName: row.m.playing ? "pause" : "play"
        onClicked: row.action("media.play_pause")
    }
    IconButton {
        objectName: "nextButton"
        x: row.iconLeft(2)
        y: row.iconsTop
        visible: !!row.m.canNext
        iconName: "skip-forward"
        onClicked: row.action("media.next")
    }
}
