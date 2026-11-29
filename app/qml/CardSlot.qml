import QtQuick

// One column of the bottom row. The card's `type` picks the component; an
// unknown type or a missing card leaves the column empty. While the type stays
// the same the item is kept, and with it any local state.
Item {
    id: slot
    required property var card
    property var extraRows: []          // for the status card only
    property var shownCardTypes: []     // types of the cards on screen; for the status card
    property bool cookingOpen: false    // for the actions card
    property var actions: null          // forwarded to the heat and actions cards
    signal failed(string text)
    readonly property Item item: loader.item

    width: Theme.cardWidth
    height: Theme.px(95)

    Component { id: heat;   HeatCard   { climate: slot.card; actions: slot.actions; onFailed: text => slot.failed(text) } }
    Component { id: actionsC; ActionsCard { buttons: slot.card.buttons || []; label: slot.card.label || "Actions"; cookingOpen: slot.cookingOpen; actions: slot.actions; onFailed: text => slot.failed(text) } }
    Component { id: car;    CarCard    { car: slot.card } }
    Component { id: status; HomeCard   { status: slot.card; extraRows: slot.extraRows; shownCardTypes: slot.shownCardTypes } }

    Loader {
        id: loader
        sourceComponent: {
            switch (slot.card ? slot.card.type : "") {
            case "climate": return heat;
            case "actions": return actionsC;
            case "car":     return car;
            case "status":  return status;
            default:        return null;
            }
        }
    }
}
