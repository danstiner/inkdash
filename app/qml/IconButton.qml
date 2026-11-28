import QtQuick

// A bare 24 px icon (no circle) centred in a 54 x 44 tap area: the activity
// rows' pause, play, × and skip controls.
Item {
    id: btn
    property string iconName
    signal clicked()

    width: Theme.px(54)
    height: Theme.px(44)

    Icon {
        objectName: "icon"
        anchors.centerIn: parent
        size: Theme.px(24)
        name: btn.iconName
    }
    MouseArea {
        anchors.fill: parent
        onClicked: btn.clicked()
    }
}
