#include "battery.h"

#include <QDir>
#include <QFile>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>

class TestBattery : public QObject
{
    Q_OBJECT

    static void put(const QTemporaryDir &dir, const QString &path, const QString &text)
    {
        QDir().mkpath(QFileInfo(dir.filePath(path)).absolutePath());
        QFile f(dir.filePath(path));
        QVERIFY(f.open(QIODevice::WriteOnly));
        f.write(text.toUtf8());
    }

    static void fill(const QTemporaryDir &dir, const QString &capacity, const QString &status,
                     const QString &online)
    {
        put(dir, "max77818_battery/capacity", capacity);
        put(dir, "max77818_battery/status", status);
        put(dir, "max77818-charger/online", online);
    }

private slots:
    void discharging()
    {
        QTemporaryDir dir;
        fill(dir, "87\n", "Discharging\n", "0\n");
        Battery b(dir.path());
        b.read();
        QVERIFY(b.known());
        QCOMPARE(b.level(), 87);
        QVERIFY(!b.charging());
    }

    void charging()
    {
        QTemporaryDir dir;
        fill(dir, "50\n", "Charging\n", "0\n");
        Battery b(dir.path());
        b.read();
        QVERIFY(b.charging());
    }

    void full()
    {
        QTemporaryDir dir;
        fill(dir, "100\n", "Full\n", "0\n");
        Battery b(dir.path());
        b.read();
        QVERIFY(b.known());
        QCOMPARE(b.level(), 100);
        QVERIFY(b.charging());
    }

    void chargerOnlineNotCharging()
    {
        QTemporaryDir dir;
        fill(dir, "100\n", "Not charging\n", "1\n");
        Battery b(dir.path());
        b.read();
        QVERIFY(b.charging());
    }

    void missingDirectory()
    {
        QTemporaryDir dir;
        Battery b(dir.filePath("nothing"));
        QTest::failOnWarning();
        b.read();
        QVERIFY(!b.known());
        QCOMPARE(b.level(), 0);
        QVERIFY(!b.charging());
    }

    void garbage_data()
    {
        QTest::addColumn<QString>("capacity");
        QTest::newRow("text") << "abc\n";
        QTest::newRow("tooHigh") << "150\n";
        QTest::newRow("negative") << "-3\n";
    }
    void garbage()
    {
        QFETCH(QString, capacity);
        QTemporaryDir dir;
        fill(dir, capacity, "Discharging\n", "0\n");
        Battery b(dir.path());
        b.read();
        QVERIFY(!b.known());
    }

    void changedOnlyOnChange()
    {
        QTemporaryDir dir;
        fill(dir, "87\n", "Discharging\n", "0\n");
        Battery b(dir.path());
        QSignalSpy spy(&b, &Battery::changed);
        b.read();
        b.read();
        QCOMPARE(spy.count(), 1);
        fill(dir, "86\n", "Discharging\n", "0\n");
        b.read();
        QCOMPARE(spy.count(), 2);
    }
};

QTEST_MAIN(TestBattery)
#include "tst_battery.moc"
