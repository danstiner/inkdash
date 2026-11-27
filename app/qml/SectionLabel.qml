import QtQuick

// TODAY, HEAT, LIGHTS…: sans 500, 14 px, uppercase, +0.1em, grey.
Txt {
    font.pixelSize: Theme.label[0]
    lineBox: Theme.label[1]
    font.weight: Font.Medium
    font.capitalization: Font.AllUppercase
    font.letterSpacing: 1.4
    color: Theme.grey
}
