#include "datasource.h"

#include <QJsonDocument>
#include <QJsonObject>
#include <QSignalSpy>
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
        ds.setOfflineAfterMs(400);
        ds.setSource(url());
        waitPeer();
        QVERIFY(!ds.online());
        peer->sendTextMessage(QStringLiteral("{\"type\":\"heartbeat\"}"));
        QTRY_VERIFY_WITH_TIMEOUT(ds.online(), 2000);
        QVERIFY(ds.lastMessageAt().isValid());
        QVERIFY(!ds.ready());
        for (int i = 0; i < 4; ++i) {
            QTest::qWait(150);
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
        QTRY_VERIFY_WITH_TIMEOUT(ds.canSend(), 2000);
    }

    void sendMatchesResults()
    {
        DataSource ds;
        ds.setSource(url());
        waitPeer();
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
