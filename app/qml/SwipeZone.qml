import QtQuick

// Marks where an up or down swipe turns a list's page. The router finds zones
// by swipeZone and calls swiped(kind). Inert and invisible: no input handling,
// so taps underneath are unaffected.
Item {
    readonly property bool swipeZone: true
    signal swiped(string kind)
}
