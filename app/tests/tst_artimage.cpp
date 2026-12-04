#include "artimage.h"

#include <QBuffer>
#include <QElapsedTimer>
#include <QNetworkAccessManager>
#include <QQmlNetworkAccessManagerFactory>
#include <QQuickTextureFactory>
#include <QSet>
#include <QSignalSpy>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTest>
#include <QTimeZone>

#include <functional>
#include <memory>

namespace {

class PlainNetwork : public QQmlNetworkAccessManagerFactory
{
public:
    QNetworkAccessManager *create(QObject *parent) override { return new QNetworkAccessManager(parent); }
};

QByteArray png()
{
    QImage img(6, 4, QImage::Format_Grayscale8);
    img.fill(200);
    QByteArray out;
    QBuffer buf(&out);
    buf.open(QIODevice::WriteOnly);
    img.save(&buf, "PNG");
    return out;
}

// A one-route HTTP server: the n-th request (from 0) gets answer(n), a full response.
class Server : public QObject
{
public:
    explicit Server(std::function<QByteArray(int)> answer) : m_answer(std::move(answer))
    {
        QVERIFY(m_tcp.listen(QHostAddress::LocalHost, 0));
        connect(&m_tcp, &QTcpServer::newConnection, this, [this] {
            QTcpSocket *s = m_tcp.nextPendingConnection();
            connect(s, &QTcpSocket::readyRead, s, [this, s] {
                s->readAll();
                s->write(m_answer(requests++));
                s->disconnectFromHost();
            });
            connect(s, &QTcpSocket::disconnected, s, &QObject::deleteLater);
        });
    }
    QString url(const char *path) const
    {
        return QStringLiteral("http://127.0.0.1:%1%2").arg(m_tcp.serverPort()).arg(QLatin1String(path));
    }
    int requests = 0;

private:
    QTcpServer m_tcp;
    std::function<QByteArray(int)> m_answer;
};

QByteArray ok()
{
    const QByteArray body = png();
    return "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nConnection: close\r\nContent-Length: "
        + QByteArray::number(body.size()) + "\r\n\r\n" + body;
}

QByteArray unavailable(const QByteArray &retryAfter = {})
{
    return "HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n"
        + (retryAfter.isEmpty() ? QByteArray() : "Retry-After: " + retryAfter + "\r\n") + "\r\n";
}

QString id(const QString &mode, const QString &url)
{
    return mode + QLatin1Char('/') + QString::fromLatin1(QUrl::toPercentEncoding(url));
}

} // namespace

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
        // Width only: a wide work and a full-height one, each as wide as the box.
        QCOMPARE(decodeSize(QSize(600, 400), QSize(549, 549), false, true), QSize(549, 366));
        QCOMPARE(decodeSize(QSize(600, 750), QSize(549, 0), false, true), QSize(549, 686));
    }

    // ---- retrying a failed load

    void retryWaitsBackOffWithoutRetryAfter()
    {
        ArtRetry retry(60000, 1800000);
        const QDateTime now = QDateTime::currentDateTimeUtc();
        QList<int> waits;
        for (int i = 0; i < 7; ++i)
            waits << retry.nextDelayMs({}, now);
        QCOMPARE(waits, (QList<int>{60000, 120000, 240000, 480000, 960000, 1800000, 1800000}));
    }

    void retryAfterWins()
    {
        ArtRetry retry(60000, 1800000);
        const QDateTime now(QDate(2026, 11, 29), QTime(12, 0), QTimeZone::UTC);
        QCOMPARE(retry.nextDelayMs("120", now), 120000);
        QCOMPARE(retry.nextDelayMs("7", now), 7000);                                       // sooner than the backoff
        QCOMPARE(retry.nextDelayMs("Sun, 29 Nov 2026 12:01:30 GMT", now), 90000);           // an HTTP date
        QCOMPARE(retry.nextDelayMs("Sun, 29 Nov 2026 11:00:00 GMT", now), 1000);            // past: soon, not at once
        QCOMPARE(retry.nextDelayMs("0", now), 1000);
        QCOMPARE(retry.nextDelayMs("86400", now), 3600000);                                 // at most an hour
        QCOMPARE(retry.nextDelayMs("soon", now), 1800000);                                  // unreadable: the backoff (7th failure, capped)
    }

    void failedLoadIsRetriedUntilItLoads()
    {
        Server server([](int n) { return n < 2 ? unavailable() : ok(); });
        PlainNetwork network;
        ArtImageProvider provider(&network, 0, 20, 80);
        std::unique_ptr<QQuickImageResponse> r(
            provider.requestImageResponse(id(QStringLiteral("crop+retry"), server.url("/art/a-panel.png?v=1")), QSize()));
        QSignalSpy finished(r.get(), &QQuickImageResponse::finished);
        QTRY_COMPARE_WITH_TIMEOUT(finished.count(), 1, 5000);
        QCOMPARE(server.requests, 3);
        QCOMPARE(r->errorString(), QString());
        std::unique_ptr<QQuickTextureFactory> tex(r->textureFactory());
        QCOMPARE(tex->image().size(), QSize(6, 4));
    }

    void failedLoadWaitsRetryAfter()
    {
        Server server([](int n) { return n == 0 ? unavailable("1") : ok(); });
        PlainNetwork network;
        ArtImageProvider provider(&network, 0, 20, 80);
        QElapsedTimer t;
        t.start();
        std::unique_ptr<QQuickImageResponse> r(
            provider.requestImageResponse(id(QStringLiteral("crop+retry"), server.url("/art/a-panel.png")), QSize()));
        QSignalSpy finished(r.get(), &QQuickImageResponse::finished);
        QTRY_VERIFY_WITH_TIMEOUT(server.requests == 1, 3000);
        QTest::qWait(500);
        QCOMPARE(server.requests, 1);                       // not after the 20 ms backoff
        QTRY_COMPARE_WITH_TIMEOUT(finished.count(), 1, 5000);
        QVERIFY2(t.elapsed() >= 900, qPrintable(QString::number(t.elapsed())));
        QCOMPARE(server.requests, 2);
        QCOMPARE(r->errorString(), QString());
    }

    void undecodableImageIsRetried()
    {
        Server server([](int n) {
            return n == 0 ? QByteArray("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 4\r\n\r\njunk") : ok();
        });
        PlainNetwork network;
        ArtImageProvider provider(&network, 0, 20, 80);
        std::unique_ptr<QQuickImageResponse> r(
            provider.requestImageResponse(id(QStringLiteral("crop+retry"), server.url("/art/a-panel.png")), QSize()));
        QSignalSpy finished(r.get(), &QQuickImageResponse::finished);
        QTRY_COMPARE_WITH_TIMEOUT(finished.count(), 1, 5000);
        QCOMPARE(server.requests, 2);
        QCOMPARE(r->errorString(), QString());
    }

    void withoutRetryAFailureFinishes()
    {
        Server server([](int) { return unavailable(); });
        PlainNetwork network;
        ArtImageProvider provider(&network, 0, 20, 80);
        std::unique_ptr<QQuickImageResponse> r(
            provider.requestImageResponse(id(QStringLiteral("crop"), server.url("/media/x-row.png")), QSize()));
        QSignalSpy finished(r.get(), &QQuickImageResponse::finished);
        QTRY_COMPARE_WITH_TIMEOUT(finished.count(), 1, 3000);
        QVERIFY(!r->errorString().isEmpty());
        QTest::qWait(200);
        QCOMPARE(server.requests, 1);
    }

    void cancelStopsRetrying()
    {
        Server server([](int) { return unavailable(); });
        PlainNetwork network;
        ArtImageProvider provider(&network, 0, 20, 80);
        std::unique_ptr<QQuickImageResponse> r(
            provider.requestImageResponse(id(QStringLiteral("crop+retry"), server.url("/art/a-panel.png")), QSize()));
        QSignalSpy finished(r.get(), &QQuickImageResponse::finished);
        QTRY_VERIFY_WITH_TIMEOUT(server.requests >= 2, 3000);
        QCOMPARE(finished.count(), 0);                      // still trying: nothing to show, nothing redrawn
        r->cancel();
        QCOMPARE(finished.count(), 1);                      // the engine needs finished() to clean up
        const int asked = server.requests;
        QTest::qWait(300);
        QCOMPARE(server.requests, asked);
    }
};

QTEST_MAIN(TestArtImage)
#include "tst_artimage.moc"
