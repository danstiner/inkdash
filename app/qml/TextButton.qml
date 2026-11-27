import QtQuick

// Pill-shaped text button, 44 px tall (the design's touch target). Inverts
// while pressed.
Rectangle {
    id: btn
    property string text
    signal clicked()

    implicitWidth: label.implicitWidth + Theme.px(48)
    implicitHeight: Theme.px(44)
    radius: height / 2
    border.width: Theme.stroke
    border.color: Theme.ink
    color: area.pressed ? Theme.ink : Theme.paper

    Txt {
        id: label
        anchors.centerIn: parent
        text: btn.text
        font.weight: Font.Medium
        color: area.pressed ? Theme.paper : Theme.ink
    }
    MouseArea {
        id: area
        anchors.fill: parent
        onClicked: btn.clicked()
    }
}
