import QtQuick

// Text laid out the way the browser lays out the design reference: `boxTop`
// is the top of the first line box and lines sit `lineBox` px apart, so
// positions can be read straight off dashboard.html. Leave boxTop unset to
// place the item with anchors instead.
Text {
    property real boxTop: NaN
    property real lineBox: Math.round(font.pixelSize * 13) / 10   // CSS line-height: 1.3

    y: isNaN(boxTop) ? 0 : boxTop + Theme.baselineIn(font.pixelSize, lineBox) - baselineOffset
    lineHeightMode: Text.FixedHeight
    lineHeight: lineBox
    color: Theme.ink
    font.family: Theme.sans
    font.pixelSize: 16
    textFormat: Text.PlainText
}
