import QtQuick

// Monochrome SVG icon from assets/icons, rasterised at its size on the screen.
Image {
    property string name
    property int size: Theme.px(18)
    width: size
    height: size
    source: name ? "qrc:/icons/" + name + ".svg" : ""
    sourceSize.width: Math.ceil(size * Theme.pixelScale)
    sourceSize.height: Math.ceil(size * Theme.pixelScale)
    fillMode: Image.PreserveAspectFit
    smooth: true
}
