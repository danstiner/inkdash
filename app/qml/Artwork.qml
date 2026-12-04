import QtQuick

// Column 3: the artwork of the day, as wide as the column and starting at its top,
// with its caption (title in serif, credit in grey sans beneath, both 16 px) right
// under it; the room a wide work leaves is at the bottom. A work taller than the
// room above a bottom-set caption is cut to that room, evenly top and bottom. With
// no picture yet, the light ground fills that room. Tap for the full-screen gallery.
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
        return Theme.artSource(work ? base + work.id + "-panel.png" + (work.rev ? "?v=" + work.rev : "") : "", "width", true);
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

    readonly property int decodeWidth: Math.round(width * Theme.pixelScale)     // the picture's width in screen pixels
    // The title's capitals start 12 px below the image (not its line box).
    readonly property real capGap: Theme.capTop(Theme.text[0], Theme.text[1], Theme.serifCap) - Theme.px(12)
    readonly property real captionHeight: title.lineCount * Theme.text[1] + Theme.px(2) + Theme.text[1]
    readonly property real maxBox: height - captionHeight + capGap       // the picture's room with the caption at the bottom
    // The picture's own height at the column's width; 0 with none on screen.
    readonly property real natural: picture.status === Image.Ready && picture.implicitWidth > 0
                                    ? Math.round(width * picture.implicitHeight / picture.implicitWidth) : 0
    readonly property real boxHeight: natural > 0 ? Math.min(natural, maxBox) : maxBox
    readonly property real titleTop: boxHeight - capGap
    readonly property real creditTop: titleTop + title.lineCount * Theme.text[1] + Theme.px(2)

    Rectangle {
        id: box
        objectName: "artBox"
        width: parent.width
        height: fig.boxHeight
        color: Theme.ground
        clip: true

        Image {
            id: picture
            objectName: "artImage"
            width: parent.width
            height: fig.natural > 0 ? fig.natural : parent.height
            y: Math.round(Math.min(0, (fig.boxHeight - height) / 2))
            // Decode straight to the width on screen: one good downscale
            // instead of resampling fine line work on every frame.
            sourceSize: Qt.size(fig.decodeWidth, fig.decodeWidth)
            // Dithered pixels must land on screen pixels as they are.
            smooth: Theme.greyLevels < 2
            source: fig.shownSource
        }
        // The wanted work, loading out of sight. Once it is ready the picture above
        // takes it over (the same image, from the pixmap cache) with its caption.
        Image {
            id: next
            visible: false
            width: parent.width
            sourceSize: Qt.size(fig.decodeWidth, fig.decodeWidth)
            source: fig.wantedSource
            onStatusChanged: {
                if (status === Image.Ready && fig.art) {
                    fig.shown = fig.art;
                    fig.shownSource = source;
                }
            }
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
