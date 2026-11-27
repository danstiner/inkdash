#include "artnetwork.h"

#include <QDir>
#include <QNetworkRequest>
#include <QTest>

class TestArtNetwork : public QObject
{
    Q_OBJECT
private slots:
    void tokenOnlyForTheOrigin()
    {
        ArtNetworkAccessManager nam(QUrl(QStringLiteral("http://bridge.lan:8765")), QStringLiteral("s3cret"));
        auto auth = [&](const char *url) {
            return nam.prepare(QNetworkRequest(QUrl(QString::fromLatin1(url)))).rawHeader("Authorization");
        };
        QCOMPARE(auth("http://bridge.lan:8765/art/x-panel.png?v=1"), QByteArray("Bearer s3cret"));
        QCOMPARE(auth("http://BRIDGE.lan:8765/art/catalog.json"), QByteArray("Bearer s3cret"));
        QCOMPARE(auth("http://bridge.lan:8766/art/x-panel.png"), QByteArray());
        QCOMPARE(auth("https://bridge.lan:8765/art/x-panel.png"), QByteArray());
        QCOMPARE(auth("http://elsewhere.example/art/x-panel.png"), QByteArray());
        QCOMPARE(auth("qrc:/art/great-wave-panel.png"), QByteArray());
    }

    void defaultPortsMatch()
    {
        ArtNetworkAccessManager nam(QUrl(QStringLiteral("https://bridge.lan")), QStringLiteral("t"));
        QCOMPARE(nam.prepare(QNetworkRequest(QUrl(QStringLiteral("https://bridge.lan:443/a")))).rawHeader("Authorization"),
                 QByteArray("Bearer t"));
    }

    void noTokenNoHeader()
    {
        ArtNetworkAccessManager nam(QUrl(QStringLiteral("http://bridge.lan:8765")), QString());
        QVERIFY(!nam.prepare(QNetworkRequest(QUrl(QStringLiteral("http://bridge.lan:8765/a")))).hasRawHeader("Authorization"));
    }

    void factoryGivesEachManagerItsOwnCache()
    {
        ArtNetworkFactory factory(QUrl(QStringLiteral("http://bridge.lan:8765")), QStringLiteral("t"),
                                  QDir::tempPath() + QStringLiteral("/inkdash-test-cache"));
        QObject parent;
        auto *a = factory.create(&parent);
        auto *b = factory.create(&parent);
        QVERIFY(a->cache() && b->cache());
        QVERIFY(a->cache() != b->cache());
    }
};

QTEST_MAIN(TestArtNetwork)
#include "tst_artnetwork.moc"
