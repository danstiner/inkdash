import QtQuick

// Decides when to clear e-ink ghosting with a full refresh: after
// partialsBeforeFull screen updates and at 03:00, but only once the screen
// has been untouched for idleMs. All times are passed in, so it is testable.
QtObject {
    id: policy

    property int partialsBeforeFull: 30   // 0 disables counting
    property int idleMs: 30000
    property int coalesceMs: 1000         // frames closer than this are one update

    readonly property int partials: _partials
    readonly property bool due: _due

    signal fullRefreshDue()

    property int _partials: 0
    property bool _due: false
    property bool _emitted: false
    property double _lastCounted: -Infinity
    property double _lastTouch: -Infinity
    property string _lastThreeAm: ""

    function frame(ms) {
        if (partialsBeforeFull <= 0 || ms - _lastCounted < coalesceMs)
            return;
        _lastCounted = ms;
        _partials++;
        if (_partials >= partialsBeforeFull)
            _due = true;
    }

    // A full refresh about 2 s from now, whatever the idle rule says: the
    // black of a dismissed timer block would ghost otherwise.
    function refreshSoon() { _soon.restart(); }
    property Timer _soon: Timer {
        interval: 2000
        onTriggered: policy.fullRefreshDue()
    }

    function touched(ms) { _lastTouch = ms; }

    function tick(date) {
        if (date.getHours() === 3 && date.getMinutes() === 0) {
            const day = date.getFullYear() + "-" + date.getMonth() + "-" + date.getDate();
            if (day !== _lastThreeAm) {
                _lastThreeAm = day;
                _due = true;
            }
        }
        if (_due && !_emitted && date.getTime() - _lastTouch >= idleMs) {
            _emitted = true;
            fullRefreshDue();
        }
    }

    // Ends a flash, which was itself a full refresh: a pending refreshSoon is moot.
    function reset() {
        _soon.stop();
        _partials = 0;
        _due = false;
        _emitted = false;
        _lastCounted = -Infinity;
    }
}
