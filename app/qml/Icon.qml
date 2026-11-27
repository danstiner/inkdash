import QtQuick

// Monochrome SVG icon from assets/icons, rasterised at the screen's pixel
// size so it stays sharp when the canvas is scaled up.
Image {
    property string name
    property int size: 18
    width: size
    height: size
    source: name ? "qrc:/icons/" + name + ".svg" : ""
    sourceSize.width: Math.ceil(size * Theme.pixelScale)
    sourceSize.height: Math.ceil(size * Theme.pixelScale)
    fillMode: Image.PreserveAspectFit
    smooth: true
}
