#include "inputactivity.h"

#include <QGuiApplication>
#include <QMouseEvent>
#include <QSignalSpy>
#include <QTest>
#include <QWindow>

class PressWindow : public QWindow
{
public:
    int presses = 0;

protected:
    void mousePressEvent(QMouseEvent *) override { ++presses; }
};

class TestInputActivity : public QObject
{
    Q_OBJECT

private slots:
    void press_isReportedAndNotConsumed()
    {
        InputActivity activity;
        qApp->installEventFilter(&activity);
        PressWindow w;
        w.resize(100, 100);
        w.show();
        QVERIFY(QTest::qWaitForWindowExposed(&w));

        QSignalSpy spy(&activity, &InputActivity::input);
        QTest::mousePress(&w, Qt::LeftButton, {}, {10, 10});
        QCOMPARE(spy.count(), 1);
        QCOMPARE(w.presses, 1);

        QTest::mouseRelease(&w, Qt::LeftButton, {}, {10, 10});
        QCOMPARE(spy.count(), 1);
        qApp->removeEventFilter(&activity);
    }
};

QTEST_MAIN(TestInputActivity)
#include "tst_inputactivity.moc"
