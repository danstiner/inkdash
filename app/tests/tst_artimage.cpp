#include "artimage.h"

#include <QSet>
#include <QTest>

class TestArtImage : public QObject
{
    Q_OBJECT
private slots:
    void onlyTheLevelsAreUsed()
    {
        QImage ramp(64, 16, QImage::Format_Grayscale8);
        for (int y = 0; y < ramp.height(); ++y)
            for (int x = 0; x < ramp.width(); ++x)
                ramp.scanLine(y)[x] = uchar(x * 4);
        for (int levels : {2, 4, 16}) {
            const QImage out = ditherToLevels(ramp, levels);
            QCOMPARE(out.format(), QImage::Format_Grayscale8);
            QCOMPARE(out.size(), ramp.size());
            QSet<int> allowed;
            for (int i = 0; i < levels; ++i)
                allowed.insert(int(std::lround(i * 255.0 / (levels - 1))));
            for (int y = 0; y < out.height(); ++y)
                for (int x = 0; x < out.width(); ++x)
                    QVERIFY2(allowed.contains(out.scanLine(y)[x]), qPrintable(QString::number(levels)));
        }
    }

    void midGreyBecomesHalfBlackInTwoLevels()
    {
        QImage grey(100, 100, QImage::Format_Grayscale8);
        grey.fill(128);
        const QImage out = ditherToLevels(grey, 2);
        int black = 0;
        for (int y = 0; y < out.height(); ++y)
            for (int x = 0; x < out.width(); ++x)
                black += out.scanLine(y)[x] == 0;
        QVERIFY(black > 4700 && black < 5300);
    }

    void exactLevelsAreKept()
    {
        QImage flat(20, 20, QImage::Format_Grayscale8);
        flat.fill(17 * 5);
        QCOMPARE(ditherToLevels(flat, 16), flat);
    }

    void noLevelsMeansGreyOnly()
    {
        QImage rgb(4, 4, QImage::Format_RGB32);
        rgb.fill(QColor(200, 100, 50));
        const QImage out = ditherToLevels(rgb, 0);
        QCOMPARE(out.format(), QImage::Format_Grayscale8);
        QCOMPARE(out.size(), rgb.size());
    }

    void decodeSizeCoversOrFits()
    {
        QCOMPARE(decodeSize(QSize(600, 682), QSize(549, 626), true), QSize(551, 626));
        QCOMPARE(decodeSize(QSize(600, 682), QSize(549, 626), false), QSize(549, 624));
        QCOMPARE(decodeSize(QSize(1760, 1000), QSize(880, 880), false), QSize(880, 500));
        QCOMPARE(decodeSize(QSize(600, 682), QSize(), true), QSize(600, 682));
    }
};

QTEST_MAIN(TestArtImage)
#include "tst_artimage.moc"
