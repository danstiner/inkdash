import QtQuick

// The one player when music is the only thing going on, filling the activity
// panel: its name, a 209 px cover at the left inset, the song (serif) and
// artist (grey), and five buttons across the column: volume down, previous,
// play/pause (the action cards' circle), next, volume up. Only the buttons
// take taps. Buttons the player doesn't support leave their slots empty and
// nothing else moves. The panel gives the height: when it is 324.6 design px tall,
// the play circle's bottom lands on its bottom.
Item {
    id: hero
    required property var m          // {entity, player, title, artist, playing, canPrevious, canNext, canVolume, coverHero}
    signal action(string name)       // media.volume_down | media.previous | media.play_pause | media.next | media.volume_up
    signal coverFailed()             // the cover won't load: the panel shows the row instead

    readonly property real inset: Theme.px(4)
    readonly property real textBaseline: Theme.baselineIn(Theme.text[0], Theme.text[1])

    // The visible gaps: 10 px from the label's baseline to the cover, 10 px from the cover to
    // the title's capitals, 8 px from the artist's baseline to the circle. Each is placed on a
    // whole pixel, the title's line box too, like the other line boxes on screen.
    readonly property real coverTop: Math.round(inset + Theme.baselineIn(Theme.label[0], Theme.label[1]) + Theme.px(10))
    readonly property real coverSize: Theme.px(209)
    readonly property real titleTop: Math.round(coverTop + coverSize + Theme.px(10) - Theme.capTop(Theme.text[0], Theme.text[1], Theme.serifCap))
    readonly property real artistTop: titleTop + Theme.text[1]
    readonly property real circleTop: Math.round(artistTop + textBaseline + Theme.px(8))
    // A CircleButton centres its 36 px circle in the 44 px tap area; of an odd difference, the extra pixel goes above.
    readonly property real buttonsTop: circleTop - Math.ceil((Theme.px(44) - Theme.px(36)) / 2)

    // Five slots split the width between the insets, their edges on whole pixels so the icons stay sharp.
    function slotLeft(slot) { return Math.round(inset + slot * (width - 2 * inset) / 5); }
    function slotWidth(slot) { return slotLeft(slot + 1) - slotLeft(slot); }

    SectionLabel {
        objectName: "heroLabel"
        x: hero.inset
        width: hero.width - 2 * hero.inset
        boxTop: hero.inset
        text: hero.m.player || ""
        elide: Text.ElideRight
        maximumLineCount: 1
    }
    // A new cover loads in heroCover while the previous one stays up in heroPrevious, so a
    // track change goes cover to cover, not cover to blank to cover.
    property string lastReady: ""
    Image {
        objectName: "heroPrevious"
        visible: hero.lastReady !== "" && heroCover.status !== Image.Ready
        x: hero.inset
        y: hero.coverTop
        width: hero.coverSize
        height: hero.coverSize
        fillMode: Image.PreserveAspectCrop
        sourceSize.width: Math.round(width * Theme.pixelScale)
        sourceSize.height: Math.round(height * Theme.pixelScale)
        smooth: Theme.greyLevels < 2
        source: hero.lastReady
    }
    Image {
        id: heroCover
        objectName: "heroCover"
        visible: status === Image.Ready
        x: hero.inset
        y: hero.coverTop
        width: hero.coverSize
        height: hero.coverSize
        fillMode: Image.PreserveAspectCrop
        sourceSize.width: Math.round(width * Theme.pixelScale)
        sourceSize.height: Math.round(height * Theme.pixelScale)
        smooth: Theme.greyLevels < 2
        source: Theme.artSource(hero.m.coverHero, "crop")
        onStatusChanged: {
            if (status === Image.Ready) hero.lastReady = source;
            else if (status === Image.Error) hero.coverFailed();
        }
    }
    Txt {
        objectName: "heroTitle"
        x: hero.inset
        width: hero.width - 2 * hero.inset
        boxTop: hero.titleTop
        text: hero.m.title || ""
        elide: Text.ElideRight
        maximumLineCount: 1
        font.family: Theme.serif
        font.weight: Font.Medium
        lineBox: Theme.text[1]
    }
    Txt {
        objectName: "heroArtist"
        x: hero.inset
        width: hero.width - 2 * hero.inset
        boxTop: hero.artistTop
        text: hero.m.artist || ""
        elide: Text.ElideRight
        maximumLineCount: 1
        color: Theme.grey
        lineBox: Theme.text[1]
    }

    IconButton {
        objectName: "volumeDownButton"
        x: hero.slotLeft(0)
        y: hero.buttonsTop
        width: hero.slotWidth(0)
        visible: !!hero.m.canVolume
        iconName: "volume-down"
        onClicked: hero.action("media.volume_down")
    }
    IconButton {
        objectName: "previousButton"
        x: hero.slotLeft(1)
        y: hero.buttonsTop
        width: hero.slotWidth(1)
        visible: !!hero.m.canPrevious
        iconName: "skip-back"
        onClicked: hero.action("media.previous")
    }
    CircleButton {
        objectName: "playPauseButton"
        x: hero.slotLeft(2)
        y: hero.buttonsTop
        width: hero.slotWidth(2)
        iconName: hero.m.playing ? "pause" : "play"
        onClicked: hero.action("media.play_pause")
    }
    IconButton {
        objectName: "nextButton"
        x: hero.slotLeft(3)
        y: hero.buttonsTop
        width: hero.slotWidth(3)
        visible: !!hero.m.canNext
        iconName: "skip-forward"
        onClicked: hero.action("media.next")
    }
    IconButton {
        objectName: "volumeUpButton"
        x: hero.slotLeft(4)
        y: hero.buttonsTop
        width: hero.slotWidth(4)
        visible: !!hero.m.canVolume
        iconName: "volume-up"
        onClicked: hero.action("media.volume_up")
    }
}
