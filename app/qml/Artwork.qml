import QtQuick

// Column 3: the artwork of the day on a light ground, filling the height the
// caption leaves (title in serif, credit in grey sans beneath, both 16 px). An optional
// native-language title is set vertically in the top-right corner. Tap for
// the full-screen gallery.
Item {
    id: fig
    required property var art          // catalog entry, or undefined
    required property url base         // folder holding <id>-panel.png
    signal tapped()

    readonly property real creditTop: height - Theme.text[1]
    readonly property real titleTop: creditTop - Theme.px(2) - title.lineCount * Theme.text[1]

    Rectangle {
        id: box
        objectName: "artBox"
        width: parent.width
        // The title's capitals start 10 px below the image (not its line box).
        height: fig.titleTop + Theme.capTop(Theme.text[0], Theme.text[1], Theme.serifCap) - Theme.px(10)
        color: Theme.ground
        clip: true

        Image {
            anchors.fill: parent
            fillMode: Image.PreserveAspectCrop
            // Decode straight to the size on screen: one good downscale
            // instead of resampling fine line work on every frame.
            sourceSize.width: Math.round(width * Theme.pixelScale)
            sourceSize.height: Math.round(height * Theme.pixelScale)
            // Dithered pixels must land on screen pixels as they are.
            smooth: Theme.greyLevels < 2
            source: Theme.artSource(fig.art ? fig.base + fig.art.id + "-panel.png" + (fig.art.rev ? "?v=" + fig.art.rev : "") : "", "crop")
        }

        Txt {
            visible: text !== ""
            x: parent.width - Theme.px(12) - width
            boxTop: Theme.px(10.5)                        // 12 in the reference; horizontal lines sit lower than vertical text
            width: Theme.px(14)
            lineBox: Theme.px(18)                         // 14 px characters + 4 px tracking
            horizontalAlignment: Text.AlignHCenter
            text: fig.art && fig.art.nativeTitle ? fig.art.nativeTitle.split("").join("\n") : ""
            font.family: Theme.serif
            font.weight: Font.Bold
            font.pixelSize: Theme.px(14)
        }
    }

    Txt {
        id: title
        objectName: "artTitle"
        width: parent.width
        boxTop: fig.titleTop
        wrapMode: Text.Wrap
        maximumLineCount: 2
        elide: Text.ElideRight
        text: fig.art ? fig.art.title : ""
        font.family: Theme.serif
        font.weight: Font.Medium
        font.pixelSize: Theme.text[0]       // same size as the credit beneath
        lineBox: Theme.text[1]
    }
    Txt {
        width: parent.width
        boxTop: fig.creditTop
        elide: Text.ElideRight
        text: fig.art ? (fig.art.shortArtist || fig.art.artist) + ", " + fig.art.date : ""
        color: Theme.grey
    }

    MouseArea {
        anchors.fill: box
        onClicked: fig.tapped()
    }
}
