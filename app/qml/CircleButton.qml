import QtQuick

// A 36 px circle in a 44 x 44 hit area (about 11.6 mm on the tablet): outlined, or solid
// black when `on`. It inverts while pressed, which is the fastest feedback
// an e-ink panel can give.
Item {
    id: btn
    property string iconName
    property int iconSize: Theme.px(18)
    property bool on: false
    signal clicked()

    width: Theme.px(44)
    height: Theme.px(44)
    readonly property bool solid: on !== area.pressed

    Rectangle {
        anchors.centerIn: parent
        width: Theme.px(36)
        height: Theme.px(36)
        radius: width / 2
        color: btn.solid ? Theme.ink : Theme.paper
        border.width: Theme.stroke
        border.color: Theme.ink
    }
    Icon {
        anchors.centerIn: parent
        size: btn.iconSize
        // The white icons have no grey variant.
        name: btn.solid ? btn.iconName.replace(/-grey$/, "") + "-white" : btn.iconName
    }
    MouseArea {
        id: area
        anchors.fill: parent
        onClicked: btn.clicked()
    }
}
