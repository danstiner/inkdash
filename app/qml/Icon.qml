import QtQuick

// Monochrome SVG icon from assets/icons, drawn at the screen's pixel size
// (ScreenImage) so it stays sharp when the canvas is scaled up.
ScreenImage {
    property string name
    property int size: 18
    width: size
    height: size
    source: name ? "qrc:/icons/" + name + ".svg" : ""
    fillMode: Image.PreserveAspectFit
    smooth: true
}
