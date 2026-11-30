#pragma once

#include <QDateTime>
#include <QObject>
#include <QTimer>
#include <QSet>
#include <QUrl>
#include <QVariantMap>
#include <QtQml/qqmlregistration.h>

class QNetworkAccessManager;
class QWebSocket;

// Loads the dashboard snapshot (see data/fake-data.json) from a file, a qrc
// path, an http(s) URL or a ws(s) URL (pushed snapshots, plus actions), and exposes it to QML as a plain map. A real Home
// Assistant bridge only has to produce the same JSON shape.
class DataSource : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("DataSource is created by main.cpp")

    Q_PROPERTY(QVariantMap data READ data NOTIFY dataChanged)
    Q_PROPERTY(bool ready READ ready NOTIFY dataChanged)
    Q_PROPERTY(QString error READ error NOTIFY errorChanged)
    Q_PROPERTY(QDateTime loadedAt READ loadedAt NOTIFY dataChanged)
    // Folder of the source, for resolving relative assets (e.g. artwork).
    Q_PROPERTY(QUrl baseUrl READ baseUrl NOTIFY dataChanged)
    // File source: always true. http(s): a load succeeded within offlineAfterMs.
    // ws(s): a message arrived within offlineAfterMs.
    Q_PROPERTY(bool online READ online NOTIFY onlineChanged)
    Q_PROPERTY(QDateTime lastMessageAt READ lastMessageAt NOTIFY onlineChanged)
    // ws(s) source, connected, and heard from within offlineAfterMs.
    Q_PROPERTY(bool canSend READ canSend NOTIFY onlineChanged)
    // The source is ws:// or wss://.
    Q_PROPERTY(bool live READ live NOTIFY dataChanged)

public:
    explicit DataSource(QObject *parent = nullptr);

    void setSource(const QString &source);
    // Ignored for ws(s) sources, which are pushed to.
    void setRefreshSeconds(int seconds);
    // Sent as `Authorization: Bearer <token>` on http(s) and ws(s) requests when non-empty.
    void setToken(const QString &token);
    void setBatchMs(int ms) { m_batchMs = ms; }
    void setOfflineAfterMs(int ms);
    void setReconnectMs(int minMs, int maxMs);

    QVariantMap data() const { return m_data; }
    bool ready() const { return !m_data.isEmpty(); }
    QString error() const { return m_error; }
    QDateTime loadedAt() const { return m_loadedAt; }
    QUrl baseUrl() const;
    // A path relative to the data's address: media/<key>-row.png on the add-on, next to the sample file offline.
    Q_INVOKABLE QUrl resolve(const QString &path) const;

    bool online() const;
    QDateTime lastMessageAt() const { return m_lastMessageAt; }
    bool canSend() const { return live() && connected() && online(); }
    bool live() const;

    // Reloads; on a ws source, drops the connection and reconnects at once.
    Q_INVOKABLE void reload();
    // Sends an action over the ws connection, adding "type" and "id". Returns
    // the id, or -1 when not connected.
    Q_INVOKABLE int send(const QVariantMap &action);
    // Fire and forget: the map goes out as it is (no id, no "type" added).
    Q_INVOKABLE bool report(const QVariantMap &message);

signals:
    void dataChanged();
    void errorChanged();
    void onlineChanged();
    void actionResult(int id, bool ok, const QString &error);

private:
    bool apply(const QByteArray &json, const QString &origin);
    void setError(const QString &error);
    void applyMap(const QVariantMap &data);
    bool connected() const;
    void connectSocket();
    void closeSocket();
    void scheduleReconnect();
    void handleMessage(const QString &text);
    void touch();
    void updateRefreshTimer();
    void refreshOnline();
    void failOutstanding();

    QString m_source;
    QString m_token;
    QVariantMap m_data;
    QString m_error;
    QDateTime m_loadedAt;
    QTimer m_timer;
    QNetworkAccessManager *m_nam = nullptr;

    QWebSocket *m_ws = nullptr;
    bool m_closingIntentionally = false;
    QTimer m_batch;
    QTimer m_reconnect;
    QTimer m_onlineCheck;
    QVariantMap m_pending;
    QDateTime m_lastMessageAt;
    int m_refreshSeconds = 0;
    int m_batchMs = 1000;
    int m_offlineAfterMs = 300000;
    int m_minMs = 1000;
    int m_maxMs = 60000;
    int m_backoffMs = 1000;
    int m_nextId = 1;
    QSet<int> m_outstanding; // sent, no result yet
    bool m_lastOnline = true;
    bool m_lastConnected = false;
};
