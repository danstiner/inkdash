import QtQuick

// One player, in one of two shapes (ActivityPanel picks):
//   player  the whole panel: name label, 160 cover, title (serif, two lines), artist, controls
//   strip   one line: 40 cover, title and player name, play/pause at the right
// Only the buttons take taps; the cover and text do nothing.
Item {
    id: v
    required property var m      // {player, title, artist, playing, canPrevious, canNext, coverFull, coverStrip}
    property string mode: "strip"
    signal action(string name)   // media.play_pause | media.previous | media.next

    readonly property bool full: mode === "player"

    // The cover, or the music note on a frame when there is none or it won't load.
    component Cover: Rectangle {
        id: cover
        property string source
        color: Theme.ground
        border.width: Theme.stroke
        border.color: Theme.ink
        readonly property bool shown: img.status === Image.Ready
        Image {
            id: img
            anchors.fill: parent
            fillMode: Image.PreserveAspectCrop
            sourceSize.width: Math.round(width * Theme.pixelScale)
            sourceSize.height: Math.round(height * Theme.pixelScale)
            smooth: Theme.greyLevels < 2
            source: Theme.artSource(cover.source, "crop")
        }
        Icon {
            objectName: "music"
            visible: !cover.shown
            anchors.centerIn: parent
            size: Math.round(parent.width * 0.5)
            name: "music"
        }
    }

    // ---- strip
    Item {
        visible: !v.full
        objectName: v.full ? "" : "strip"
        anchors.fill: parent
        Cover {
            id: stripCover
            width: Theme.px(40); height: Theme.px(40)
            anchors.verticalCenter: parent.verticalCenter
            source: v.full ? "" : v.m.coverStrip
        }
        CircleButton {
            id: stripPlay
            objectName: v.full ? "" : "playpause"
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            iconName: v.m.playing ? "pause" : "play"
            onClicked: v.action("media.play_pause")
        }
        Column {
            x: stripCover.width + Theme.px(12)
            anchors.verticalCenter: parent.verticalCenter
            width: stripPlay.x - x - Theme.px(8)
            Txt {
                width: parent.width
                text: v.m.title
                elide: Text.ElideRight
                maximumLineCount: 1
            }
            Txt {
                width: parent.width
                text: v.m.player
                color: Theme.grey
                elide: Text.ElideRight
                maximumLineCount: 1
            }
        }
    }

    // ---- full panel
    Item {
        visible: v.full
        objectName: v.full ? "player" : ""
        anchors.fill: parent
        SectionLabel {
            id: nameLabel
            width: parent.width
            elide: Text.ElideRight
            boxTop: 0
            text: v.m.player
        }
        Cover {
            id: fullCover
            y: Theme.label[1] + Theme.px(6)
            anchors.horizontalCenter: parent.horizontalCenter
            width: Theme.px(160); height: Theme.px(160)
            source: v.full ? v.m.coverFull : ""
        }
        Txt {
            id: titleText
            y: fullCover.y + fullCover.height + Theme.px(8)
            width: parent.width
            text: v.m.title
            font.family: Theme.serif
            font.weight: Font.Medium
            font.pixelSize: Theme.h3[0]
            lineBox: Theme.h3[1]
            wrapMode: Text.Wrap
            maximumLineCount: 2
            elide: Text.ElideRight
        }
        Txt {
            y: titleText.y + titleText.lineCount * Theme.h3[1] + Theme.px(2)
            width: parent.width
            text: v.m.artist
            color: Theme.grey
            elide: Text.ElideRight
            maximumLineCount: 1
        }
        Row {
            y: parent.height - height
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: Theme.px(12)
            CircleButton {
                objectName: v.full ? "previous" : ""
                visible: v.m.canPrevious
                iconName: "skip-back"
                onClicked: v.action("media.previous")
            }
            CircleButton {
                objectName: v.full ? "playpause" : ""
                iconName: v.m.playing ? "pause" : "play"
                onClicked: v.action("media.play_pause")
            }
            CircleButton {
                objectName: v.full ? "next" : ""
                visible: v.m.canNext
                iconName: "skip-forward"
                onClicked: v.action("media.next")
            }
        }
    }
}
