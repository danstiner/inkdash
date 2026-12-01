.pragma library
// Touch gestures for QtQuickTest, driven through the TestCase `tc`.

function swipe(tc, item, x0, y0, x1, y1) {
    const t = tc.touchEvent(item);
    t.press(0, item, x0, y0);
    t.commit();
    for (let i = 1; i <= 10; i++) {
        t.move(0, item, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10);
        t.commit();
    }
    t.release(0, item, x1, y1);
    t.commit();
}

function tap(tc, item, x, y) {
    const t = tc.touchEvent(item);
    t.press(0, item, x, y);
    t.commit();
    t.release(0, item, x, y);
    t.commit();
}

function hold(tc, item, x, y, ms) {
    const t = tc.touchEvent(item);
    t.press(0, item, x, y);
    t.commit();
    tc.wait(ms);
    t.release(0, item, x, y);
    t.commit();
}
