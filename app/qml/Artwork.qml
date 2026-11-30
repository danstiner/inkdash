import QtQuick

// Column 3: the artwork of the day on a light ground, filling the height the
// caption leaves (title in serif, credit in grey sans beneath, both 16 px). An optional
// native-language title is set vertically in the top-right corner. Tap for
// the full-screen gallery.
//
// The work on screen changes only once the next one's picture has loaded. Until
// then the picture and caption already showing stay; the provider keeps retrying
// a download that fails, so a failure changes nothing on screen. With nothing
// shown yet, the caption is the wanted work's, over a blank box, until it loads.
Item {
    id: fig
    required property var art          // catalog entry, or undefined
    required property url base         // folder holding <id>-panel.png
    signal tapped()

    property var shown: undefined                  // the work whose picture is on screen
    property string shownSource: ""                // ... and that picture
    readonly property var captioned: shown !== undefined ? shown : art
    function sourceOf(work) {
        return Theme.artSource(work ? base + work.id + "-panel.png" + (work.rev ? "?v=" + work.rev : "") : "", "crop", true);
    }
    readonly property string wantedSource: sourceOf(art)
    onArtChanged: {
        if (!art) {
            shown = undefined;
            shownSource = "";
        } else if (shown && art.id === shown.id && sourceOf(art) === shownSource) {
            shown = art;                           // the same picture, perhaps a corrected caption
        }
    }

    readonly property real creditTop: height - Theme.text[1]
    readonly property real titleTop: creditTop - Theme.px(2) - title.lineCount * Theme.text[1]

    Rectangle {
        id: box
        objectName: "artBox"
        width: parent.width
        // The title's capitals start 12 px below the image (not its line box).
        height: fig.titleTop + Theme.capTop(Theme.text[0], Theme.text[1], Theme.serifCap) - Theme.px(12)
        color: Theme.ground
        clip: true

        Image {
            objectName: "artImage"
            anchors.fill: parent
            fillMode: Image.PreserveAspectCrop
            // Decode straight to the size on screen: one good downscale
            // instead of resampling fine line work on every frame.
            sourceSize.width: Math.round(width * Theme.pixelScale)
            sourceSize.height: Math.round(height * Theme.pixelScale)
            // Dithered pixels must land on screen pixels as they are.
            smooth: Theme.greyLevels < 2
            source: fig.shownSource
        }
        // The wanted work, loading out of sight. Once it is ready the picture above
        // takes it over (the same image, from the pixmap cache) with its caption.
        Image {
            id: next
            visible: false
            anchors.fill: parent
            fillMode: Image.PreserveAspectCrop
            sourceSize.width: Math.round(width * Theme.pixelScale)
            sourceSize.height: Math.round(height * Theme.pixelScale)
            source: fig.wantedSource
            onStatusChanged: {
                if (status === Image.Ready && fig.art) {
                    fig.shown = fig.art;
                    fig.shownSource = source;
                }
            }
        }

        Txt {
            visible: text !== ""
            x: parent.width - Theme.px(12) - width
            boxTop: Theme.px(10.5)                        // 12 in the reference; horizontal lines sit lower than vertical text
            width: Theme.px(14)
            lineBox: Theme.px(18)                         // 14 px characters + 4 px tracking
            horizontalAlignment: Text.AlignHCenter
            text: fig.captioned && fig.captioned.nativeTitle ? fig.captioned.nativeTitle.split("").join("\n") : ""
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
        text: fig.captioned ? fig.captioned.title : ""
        font.family: Theme.serif
        font.weight: Font.Medium
        font.pixelSize: Theme.text[0]       // same size as the credit beneath
        lineBox: Theme.text[1]
    }
    Txt {
        width: parent.width
        boxTop: fig.creditTop
        elide: Text.ElideRight
        text: fig.captioned ? (fig.captioned.shortArtist || fig.captioned.artist) + ", " + fig.captioned.date : ""
        color: Theme.grey
    }

    MouseArea {
        anchors.fill: box
        onClicked: fig.tapped()
    }
}
