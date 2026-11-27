import QtQuick

// Long-press the time to open. Device chores that don't belong on the
// dashboard itself.
Sheet {
    id: menu
    required property string info
    signal action(string name)

    Column {
        width: parent.width
        spacing: Theme.px(8)
        Txt {
            text: "inkdash"
            font.family: Theme.serif
            font.weight: Font.Bold
            font.pixelSize: Theme.h2[0]
            lineBox: Theme.h2[1]
        }
        Txt {
            width: parent.width
            wrapMode: Text.Wrap
            text: menu.info
            font.pixelSize: Theme.label[0]
            lineBox: Theme.label[1]
            color: Theme.grey
            bottomPadding: Theme.px(8)
        }
        TextButton { width: parent.width; text: "Refresh data"; onClicked: menu.action("refresh") }
        TextButton { width: parent.width; text: "Clean screen"; onClicked: menu.action("clean") }
        TextButton { width: parent.width; text: "Touch test"; onClicked: menu.action("touch") }
        TextButton { width: parent.width; text: "Rotate 180°"; onClicked: menu.action("rotate") }
        TextButton { width: parent.width; text: "Exit to reMarkable"; onClicked: menu.action("exit") }
    }
}
