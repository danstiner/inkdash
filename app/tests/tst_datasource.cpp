#include "datasource.h"

#include <QJsonDocument>
#include <QJsonObject>
#include <QElapsedTimer>
#include <QSignalSpy>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTest>
#include <QWebSocket>
#include <QWebSocketServer>

class TestDataSource : public QObject
{
    Q_OBJECT

private:
    QWebSocketServer *server = nullptr;
    QWebSocket *peer = nullptr;
    QByteArray authHeader;
    QStringList received;

    QString url() const { return QStringLiteral("ws://127.0.0.1:%1/live").arg(server->serverPort()); }

    static QString dash(int n)
    {
        return QStringLiteral("{\"type\":\"dashboard\",\"data\":{\"n\":%1}}").arg(n);
    }

    void waitPeer()
    {
        QTRY_VERIFY_WITH_TIMEOUT(peer && peer->state() == QAbstractSocket::ConnectedState, 3000);
    }

private slots:
    void init()
    {
        server = new QWebSocketServer(QStringLiteral("t"), QWebSocketServer::NonSecureMode, this);
        QVERIFY(server->listen(QHostAddress::LocalHost, 0));
        peer = nullptr;
        authHeader.clear();
        received.clear();
        connect(server, &QWebSocketServer::newConnection, this, [this] {
            peer = server->nextPendingConnection();
            authHeader = peer->request().rawHeader("Authorization");
            connect(peer, &QWebSocket::textMessageReceived, this, [this](const QString &m) { received << m; });
            connect(peer, &QWebSocket::disconnected, this, [p = peer, this] {
                if (peer == p)
                    peer = nullptr;
            });
        });
    }

    void cleanup()
    {
        delete server;
        server = nullptr;
        peer = nullptr;
    }

    void connectsWithBearerToken()
    {
        DataSource ds;
        ds.setToken(QStringLiteral("secret"));
        ds.setSource(url());
        waitPeer();
        QCOMPARE(authHeader, QByteArray("Bearer secret"));
        QVERIFY(ds.live());
    }

    void firstDashboardImmediate()
    {
        DataSource ds;
        ds.setBatchMs(5000);
        ds.setSource(url());
        QSignalSpy spy(&ds, &DataSource::dataChanged);
        waitPeer();
        peer->sendTextMessage(dash(1));
        QTRY_COMPARE_WITH_TIMEOUT(spy.count(), 1, 2000);
        QCOMPARE(ds.data().value("n").toInt(), 1);
        QVERIFY(ds.ready());
    }

    void batchesBurst()
    {
        DataSource ds;
        ds.setBatchMs(300);
        ds.setSource(url());
        QSignalSpy spy(&ds, &DataSource::dataChanged);
        waitPeer();
        peer->sendTextMessage(dash(1));
        QTRY_COMPARE_WITH_TIMEOUT(spy.count(), 1, 2000);
        peer->sendTextMessage(dash(2));
        QTest::qWait(30);
        peer->sendTextMessage(dash(3));
        QTest::qWait(30);
        peer->sendTextMessage(dash(4));
        QTRY_COMPARE_WITH_TIMEOUT(ds.data().value("n").toInt(), 4, 3000);
        QCOMPARE(spy.count(), 2);
        QTest::qWait(500);
        QCOMPARE(spy.count(), 2);
    }

    void heartbeatKeepsOnline()
    {
        DataSource ds;
        ds.setOfflineAfterMs(1500);
        ds.setSource(url());
        waitPeer();
        QVERIFY(!ds.online());
        peer->sendTextMessage(QStringLiteral("{\"type\":\"heartbeat\"}"));
        QTRY_VERIFY_WITH_TIMEOUT(ds.online(), 2000);
        QVERIFY(ds.lastMessageAt().isValid());
        QVERIFY(!ds.ready());
        for (int i = 0; i < 3; ++i) {
            QTest::qWait(300);
            peer->sendTextMessage(QStringLiteral("{\"type\":\"heartbeat\"}"));
            QTest::qWait(10);
            QVERIFY(ds.online());
        }
    }

    void goesOfflineAfterSilence()
    {
        DataSource ds;
        ds.setOfflineAfterMs(200);
        ds.setSource(url());
        waitPeer();
        QSignalSpy spy(&ds, &DataSource::onlineChanged);
        peer->sendTextMessage(dash(1));
        QTRY_VERIFY_WITH_TIMEOUT(ds.online(), 2000);
        QTRY_VERIFY_WITH_TIMEOUT(!ds.online(), 3000);
        QTRY_VERIFY_WITH_TIMEOUT(spy.count() >= 2, 1000);
    }

    void reconnectsAfterClose()
    {
        DataSource ds;
        ds.setReconnectMs(50, 200);
        ds.setSource(url());
        waitPeer();
        QWebSocket *first = peer;
        first->close();
        QTRY_VERIFY_WITH_TIMEOUT(peer && peer != first && peer->state() == QAbstractSocket::ConnectedState, 3000);
        peer->sendTextMessage(dash(1));
        QTRY_VERIFY_WITH_TIMEOUT(ds.canSend(), 2000);
    }

    // A raw TCP listener that accepts and drops, counting connection times.
    void backoffGrowsAndCaps()
    {
        QTcpServer tcp;
        QVERIFY(tcp.listen(QHostAddress::LocalHost, 0));
        QList<qint64> times;
        QElapsedTimer clock;
        clock.start();
        connect(&tcp, &QTcpServer::newConnection, this, [&] {
            times << clock.elapsed();
            while (QTcpSocket *s = tcp.nextPendingConnection()) {
                s->close();
                s->deleteLater();
            }
        });
        DataSource ds;
        ds.setReconnectMs(50, 200);
        ds.setSource(QStringLiteral("ws://127.0.0.1:%1/live").arg(tcp.serverPort()));
        QTRY_VERIFY_WITH_TIMEOUT(times.size() >= 7, 8000);
        QList<qint64> gaps;
        for (int i = 1; i < times.size(); ++i)
            gaps << times[i] - times[i - 1];
        // Gaps start near 50 ms, then 100, then cap at 200 (plus latency).
        QVERIFY2(gaps[0] < gaps[2], qPrintable(QString::number(gaps[0]) + " vs " + QString::number(gaps[2])));
        for (qint64 g : gaps)
            QVERIFY2(g < 600, qPrintable(QString::number(g)));
        QVERIFY(gaps.last() >= 150);
        QVERIFY(gaps.last() <= gaps.first() + 600);
    }

    void backoffResetsAfterMessage()
    {
        DataSource ds;
        ds.setReconnectMs(50, 800);
        ds.setSource(url());
        waitPeer();
        // Fail a few times to grow the backoff: close the server so attempts fail.
        const quint16 port = server->serverPort();
        server->close();
        peer->close();
        QTest::qWait(500); // several failed attempts: backoff is now 200+ ms
        QVERIFY(server->listen(QHostAddress::LocalHost, port));
        QTRY_VERIFY_WITH_TIMEOUT(peer && peer->state() == QAbstractSocket::ConnectedState, 4000);
        peer->sendTextMessage(dash(1)); // a connection that delivered a message
        QTRY_VERIFY_WITH_TIMEOUT(ds.ready(), 2000);
        QWebSocket *second = peer;
        QElapsedTimer t;
        t.start();
        second->close();
        QTRY_VERIFY_WITH_TIMEOUT(peer && peer != second && peer->state() == QAbstractSocket::ConnectedState, 3000);
        QVERIFY2(t.elapsed() < 250, qPrintable(QString::number(t.elapsed())));
    }

    void httpOnlineFollowsLoads()
    {
        QTcpServer tcp;
        QVERIFY(tcp.listen(QHostAddress::LocalHost, 0));
        bool answer = true;
        connect(&tcp, &QTcpServer::newConnection, this, [&] {
            QTcpSocket *s = tcp.nextPendingConnection();
            connect(s, &QTcpSocket::readyRead, s, [s, &answer] {
                s->readAll();
                if (answer) {
                    const QByteArray body = "{\"n\":1}";
                    s->write("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: "
                             + QByteArray::number(body.size()) + "\r\n\r\n" + body);
                } else {
                    s->write("HTTP/1.1 500 Oops\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                }
                s->disconnectFromHost();
            });
            connect(s, &QTcpSocket::disconnected, s, &QObject::deleteLater);
        });
        DataSource ds;
        ds.setOfflineAfterMs(400);
        QVERIFY(ds.online() == true); // no source: treated like a file
        ds.setSource(QStringLiteral("http://127.0.0.1:%1/data.json").arg(tcp.serverPort()));
        QVERIFY(!ds.online());
        QTRY_VERIFY_WITH_TIMEOUT(ds.ready(), 3000);
        QVERIFY(ds.online());
        QVERIFY(ds.lastMessageAt().isValid());
        answer = false;
        ds.reload(); // fails: must not refresh online
        QTRY_VERIFY_WITH_TIMEOUT(!ds.error().isEmpty(), 3000);
        QTRY_VERIFY_WITH_TIMEOUT(!ds.online(), 3000);
        QVERIFY(ds.ready()); // last good snapshot kept
    }

    void refreshDoesNotReconnectLiveSource()
    {
        DataSource ds;
        ds.setSource(url());
        ds.setRefreshSeconds(1);
        waitPeer();
        QWebSocket *first = peer;
        first->sendTextMessage(dash(1));
        int connections = 1;
        connect(server, &QWebSocketServer::newConnection, this, [&] { ++connections; });
        QTest::qWait(2300);
        QCOMPARE(connections, 1);
        QCOMPARE(peer, first);
        QVERIFY(ds.canSend());
    }

    void sendMatchesResults()
    {
        DataSource ds;
        ds.setSource(url());
        waitPeer();
        peer->sendTextMessage(dash(1));
        QTRY_VERIFY_WITH_TIMEOUT(ds.canSend(), 2000);
        QSignalSpy spy(&ds, &DataSource::actionResult);
        const int a = ds.send({{"action", "x"}});
        const int b = ds.send({{"action", "y"}});
        QCOMPARE(a, 1);
        QCOMPARE(b, 2);
        QTRY_COMPARE_WITH_TIMEOUT(received.size(), 2, 2000);
        const QJsonObject o = QJsonDocument::fromJson(received[0].toUtf8()).object();
        QCOMPARE(o.value("type").toString(), QString("action"));
        QCOMPARE(o.value("id").toInt(), 1);
        QCOMPARE(o.value("action").toString(), QString("x"));
        peer->sendTextMessage(QStringLiteral("{\"type\":\"result\",\"id\":2,\"ok\":false,\"error\":\"boom\"}"));
        peer->sendTextMessage(QStringLiteral("{\"type\":\"result\",\"id\":1,\"ok\":true}"));
        QTRY_COMPARE_WITH_TIMEOUT(spy.count(), 2, 2000);
        QCOMPARE(spy[0][0].toInt(), 2);
        QCOMPARE(spy[0][1].toBool(), false);
        QCOMPARE(spy[0][2].toString(), QString("boom"));
        QCOMPARE(spy[1][0].toInt(), 1);
        QCOMPARE(spy[1][1].toBool(), true);
        QCOMPARE(spy[1][2].toString(), QString());
    }

    void reportSendsMessageUnchanged()
    {
        DataSource ds;
        ds.setSource(url());
        waitPeer();
        peer->sendTextMessage(dash(1));
        QTRY_VERIFY_WITH_TIMEOUT(ds.canSend(), 2000);
        QSignalSpy spy(&ds, &DataSource::actionResult);
        // A QML int arrives as a QVariant int: it must go out as 87, not 87.0.
        const QVariantMap msg{{"type", "device"}, {"battery", QVariantMap{{"level", 87}, {"charging", false}}}};
        QVERIFY(ds.report(msg));
        QTRY_COMPARE_WITH_TIMEOUT(received.size(), 1, 2000);
        QCOMPARE(received[0], QStringLiteral("{\"battery\":{\"charging\":false,\"level\":87},\"type\":\"device\"}"));
        // It is not an action: the next action still gets id 1, and nothing is awaited.
        QCOMPARE(ds.send({{"action", "x"}}), 1);
        QCOMPARE(spy.count(), 0);
        peer->sendTextMessage(QStringLiteral("{\"type\":\"result\",\"id\":1,\"ok\":true}"));
        QTRY_COMPARE_WITH_TIMEOUT(spy.count(), 1, 2000);
    }

    void reportFalseWhileNotConnected()
    {
        DataSource ds;
        QVERIFY(!ds.report({{"type", "device"}}));
        ds.setSource(url());
        waitPeer();
        QVERIFY(!ds.canSend()); // connected, but no message yet
        QVERIFY(!ds.report({{"type", "device"}}));
        QTest::qWait(100);
        QCOMPARE(received.size(), 0);
    }

    void silentSocketIsReconnected()
    {
        DataSource ds;
        ds.setOfflineAfterMs(300);
        ds.setReconnectMs(50, 200);
        QSignalSpy conns(server, &QWebSocketServer::newConnection);
        ds.setSource(url());
        waitPeer();
        peer->sendTextMessage(dash(1));
        QTRY_VERIFY_WITH_TIMEOUT(ds.ready(), 2000);
        // Then nothing: the client gives up on this socket and opens another.
        QTRY_VERIFY_WITH_TIMEOUT(conns.count() >= 2, 4000);
    }

    void outstandingActionFailsWhenSocketCloses()
    {
        DataSource ds;
        ds.setReconnectMs(50, 200);
        ds.setSource(url());
        waitPeer();
        peer->sendTextMessage(dash(1));
        QTRY_VERIFY_WITH_TIMEOUT(ds.canSend(), 2000);
        QSignalSpy spy(&ds, &DataSource::actionResult);
        const int id = ds.send({{"action", "x"}});
        const int answered = ds.send({{"action", "y"}});
        QTRY_COMPARE_WITH_TIMEOUT(received.size(), 2, 2000);
        peer->sendTextMessage(QStringLiteral("{\"type\":\"result\",\"id\":%1,\"ok\":true}").arg(answered));
        QTRY_COMPARE_WITH_TIMEOUT(spy.count(), 1, 2000);
        peer->close();
        QTRY_COMPARE_WITH_TIMEOUT(spy.count(), 2, 3000);
        QCOMPARE(spy[1][0].toInt(), id);
        QCOMPARE(spy[1][1].toBool(), false);
        QCOMPARE(spy[1][2].toString(), QString("connection lost"));
        QTest::qWait(300);
        QCOMPARE(spy.count(), 2);
    }

    void cannotSendWhileOffline()
    {
        DataSource ds;
        ds.setOfflineAfterMs(300);
        ds.setSource(url());
        waitPeer();
        QVERIFY(!ds.online());
        QVERIFY(!ds.canSend());
        QCOMPARE(ds.send({{"action", "x"}}), -1);
        peer->sendTextMessage(dash(1));
        QTRY_VERIFY_WITH_TIMEOUT(ds.canSend(), 2000);
        QTRY_VERIFY_WITH_TIMEOUT(!ds.online(), 3000);
        QVERIFY(!ds.canSend());
    }

    void sendWhenDisconnectedReturnsMinusOne()
    {
        DataSource ds;
        ds.setSource(QStringLiteral("ws://127.0.0.1:1/live"));
        QVERIFY(!ds.canSend());
        QCOMPARE(ds.send({{"action", "x"}}), -1);
        DataSource file;
        file.setSource(QStringLiteral("/nonexistent.json"));
        QCOMPARE(file.send({{"action", "x"}}), -1);
        QVERIFY(!file.live());
        QVERIFY(file.online());
    }
};

QTEST_MAIN(TestDataSource)
#include "tst_datasource.moc"
