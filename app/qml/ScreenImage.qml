import QtQuick

// An image drawn at the screen's own pixel size. Size it in canvas pixels like
// any item.
//
// The canvas is scaled up to the screen (Theme.pixelScale, 2.34 on the
// reMarkable 2). The tablet's e-paper renderer resamples an image to its item's
// size before applying that scale, so an 18 px icon became an 18 px bitmap
// stretched 2.34x, and the artwork lost most of its detail. Here the Image
// itself is screen-sized and scaled back by 1 / pixelScale: the canvas scale
// then brings it to the screen 1:1, and it is decoded once at that size.
Item {
    id: root
    property alias source: img.source
    property alias fillMode: img.fillMode
    property alias verticalAlignment: img.verticalAlignment
    property alias smooth: img.smooth
    readonly property alias status: img.status
    // In canvas pixels, like width and height.
    readonly property real paintedWidth: img.paintedWidth / Theme.pixelScale
    readonly property real paintedHeight: img.paintedHeight / Theme.pixelScale

    Image {
        id: img
        objectName: "image"
        width: Math.round(root.width * Theme.pixelScale)
        height: Math.round(root.height * Theme.pixelScale)
        scale: 1 / Theme.pixelScale
        transformOrigin: Item.TopLeft
        sourceSize.width: width
        sourceSize.height: height
    }
}
