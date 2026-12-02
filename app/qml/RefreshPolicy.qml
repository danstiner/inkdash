import QtQuick

// Decides when to clear e-ink ghosting with a full refresh: once a day, just
// after the house's midnight (when the new day has been drawn), and, if
// partialsBeforeFull is set, after that many screen updates; either waits until
// the screen has been untouched for idleMs. All times are passed in, so it is
// testable.
QtObject {
    id: policy

    property int partialsBeforeFull: 0    // 0 disables counting
    property int idleMs: 30000
    property int coalesceMs: 1000         // frames closer than this are one update
    property int newDayDelayMs: 10000     // lets the add-on's midnight update land first

    readonly property int partials: _partials
    readonly property bool due: _due

    signal fullRefreshDue()

    property int _partials: 0
    property bool _due: false
    property bool _emitted: false
    property double _lastCounted: -Infinity
    property double _lastTouch: -Infinity
    property string _lastDay: ""
    property double _notBefore: -Infinity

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

    // ms is a real instant (epoch ms, the clock touched() uses); day is the
    // house's calendar date at that instant ("2026-11-27"), only compared. The
    // first tick only learns the day: no refresh at start.
    function tick(ms, day) {
        if (day !== undefined && day !== _lastDay) {
            if (_lastDay !== "") {
                _due = true;
                _notBefore = ms + newDayDelayMs;
            }
            _lastDay = day;
        }
        if (_due && !_emitted && ms >= _notBefore && ms - _lastTouch >= idleMs) {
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
        _notBefore = -Infinity;
        _lastCounted = -Infinity;
    }
}
