#include "datasource.h"

#include <QFile>
#include <QFileInfo>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonParseError>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QUrl>
#include <QWebSocket>
#include <utility>
#include <QJsonValue>

DataSource::DataSource(QObject *parent)
    : QObject(parent)
{
    connect(&m_timer, &QTimer::timeout, this, &DataSource::reload);
    m_batch.setSingleShot(true);
    connect(&m_batch, &QTimer::timeout, this, [this] { applyMap(m_pending); });
    m_reconnect.setSingleShot(true);
    connect(&m_reconnect, &QTimer::timeout, this, &DataSource::connectSocket);
    m_onlineCheck.setSingleShot(true);
    connect(&m_onlineCheck, &QTimer::timeout, this, &DataSource::refreshOnline);
}

bool DataSource::live() const
{
    const QString scheme = QUrl(m_source).scheme();
    return scheme == QLatin1String("ws") || scheme == QLatin1String("wss");
}

bool DataSource::connected() const
{
    return m_ws && m_ws->state() == QAbstractSocket::ConnectedState;
}

void DataSource::setSource(const QString &source)
{
    closeSocket();
    m_batch.stop();
    m_reconnect.stop();
    m_source = source;
    m_lastMessageAt = QDateTime();
    m_backoffMs = m_minMs;
    updateRefreshTimer();
    if (live())
        emit dataChanged(); // `live` changed
    refreshOnline();
    reload();
}

void DataSource::setOfflineAfterMs(int ms)
{
    m_offlineAfterMs = ms;
    refreshOnline();
}

void DataSource::setReconnectMs(int minMs, int maxMs)
{
    m_minMs = minMs;
    m_maxMs = qMax(minMs, maxMs);
    m_backoffMs = m_minMs;
}

bool DataSource::online() const
{
    if (!live() && !m_source.startsWith(QLatin1String("http://")) && !m_source.startsWith(QLatin1String("https://")))
        return true;
    return m_lastMessageAt.isValid() && m_lastMessageAt.msecsTo(QDateTime::currentDateTime()) < m_offlineAfterMs;
}

// Called whenever a message arrives or a load succeeds.
void DataSource::touch()
{
    m_lastMessageAt = QDateTime::currentDateTime();
    m_lastOnline = !online(); // force the signal: lastMessageAt changed
    refreshOnline();
}

void DataSource::refreshOnline()
{
    const bool now = online();
    const bool conn = connected();
    const bool wentSilent = live() && conn && m_lastOnline && !now;
    const bool changed = now != m_lastOnline || conn != m_lastConnected;
    m_lastOnline = now;
    m_lastConnected = conn;
    m_onlineCheck.stop();
    if (now && m_lastMessageAt.isValid() && (live() || m_source.startsWith(QLatin1String("http")))) {
        const qint64 left = m_offlineAfterMs - m_lastMessageAt.msecsTo(QDateTime::currentDateTime());
        m_onlineCheck.start(int(qMax<qint64>(left, 0)) + 5);
    }
    if (changed)
        emit onlineChanged();
    if (wentSilent) {
        // A socket that has gone silent is dead (VM reset, power loss): reconnect.
        m_ws->abort();
        failOutstanding();
        scheduleReconnect();
    }
}

void DataSource::failOutstanding()
{
    const QSet<int> ids = std::exchange(m_outstanding, {});
    for (int id : ids)
        emit actionResult(id, false, QStringLiteral("connection lost"));
}

void DataSource::closeSocket()
{
    if (!m_ws)
        return;
    m_closingIntentionally = true;
    m_ws->abort();
    m_closingIntentionally = false;
    failOutstanding();
}

void DataSource::connectSocket()
{
    if (!live())
        return;
    if (!m_ws) {
        m_ws = new QWebSocket(QString(), QWebSocketProtocol::VersionLatest, this);
        connect(m_ws, &QWebSocket::connected, this, [this] { refreshOnline(); });
        connect(m_ws, &QWebSocket::disconnected, this, [this] {
            failOutstanding();
            refreshOnline();
            if (!m_closingIntentionally)
                scheduleReconnect();
        });
        connect(m_ws, &QWebSocket::errorOccurred, this, [this] {
            setError(m_ws->errorString());
            if (!m_closingIntentionally && m_ws->state() == QAbstractSocket::UnconnectedState)
                scheduleReconnect();
        });
        connect(m_ws, &QWebSocket::textMessageReceived, this, &DataSource::handleMessage);
    }
    closeSocket();
    QNetworkRequest request{QUrl(m_source)};
    if (!m_token.isEmpty())
        request.setRawHeader("Authorization", "Bearer " + m_token.toUtf8());
    m_ws->open(request);
}

void DataSource::scheduleReconnect()
{
    if (m_reconnect.isActive())
        return;
    m_reconnect.start(m_backoffMs);
    m_backoffMs = qMin(m_backoffMs * 2, m_maxMs);
}

void DataSource::handleMessage(const QString &text)
{
    m_backoffMs = m_minMs; // this connection works
    touch();
    QJsonParseError parseError;
    const QJsonDocument doc = QJsonDocument::fromJson(text.toUtf8(), &parseError);
    if (parseError.error != QJsonParseError::NoError || !doc.isObject()) {
        qWarning("inkdash: ignoring invalid message (%s)", qPrintable(parseError.errorString()));
        return;
    }
    const QJsonObject obj = doc.object();
    const QString type = obj.value(QLatin1String("type")).toString();
    if (type == QLatin1String("dashboard") && obj.value(QLatin1String("data")).isObject()) {
        const QVariantMap data = obj.value(QLatin1String("data")).toObject().toVariantMap();
        if (!ready()) {
            m_batch.stop();
            applyMap(data);
        } else {
            m_pending = data;
            if (!m_batch.isActive())
                m_batch.start(m_batchMs);
        }
    } else if (type == QLatin1String("heartbeat")) {
        // lastMessageAt only
    } else if (type == QLatin1String("result") && obj.value(QLatin1String("id")).isDouble()) {
        m_outstanding.remove(obj.value(QLatin1String("id")).toInt());
        emit actionResult(obj.value(QLatin1String("id")).toInt(), obj.value(QLatin1String("ok")).toBool(),
                          obj.value(QLatin1String("error")).toString());
    } else {
        qWarning("inkdash: ignoring message of type '%s'", qPrintable(type));
    }
}

int DataSource::send(const QVariantMap &action)
{
    if (!canSend())
        return -1;
    QVariantMap msg = action;
    const int id = m_nextId++;
    msg.insert(QStringLiteral("type"), QStringLiteral("action"));
    msg.insert(QStringLiteral("id"), id);
    m_outstanding.insert(id);
    m_ws->sendTextMessage(QString::fromUtf8(QJsonDocument(QJsonObject::fromVariantMap(msg)).toJson(QJsonDocument::Compact)));
    return id;
}

bool DataSource::report(const QVariantMap &message)
{
    if (!canSend())
        return false;
    m_ws->sendTextMessage(QString::fromUtf8(QJsonDocument(QJsonObject::fromVariantMap(message)).toJson(QJsonDocument::Compact)));
    return true;
}

QUrl DataSource::baseUrl() const
{
    QUrl url;
    if (m_source.startsWith(QLatin1Char(':')))
        url = QUrl(QLatin1String("qrc") + m_source);
    else if (m_source.startsWith(QLatin1String("http://")) || m_source.startsWith(QLatin1String("https://")))
        url = QUrl(m_source);
    else if (live()) {
        url = QUrl(m_source);
        url.setScheme(url.scheme() == QLatin1String("wss") ? QStringLiteral("https") : QStringLiteral("http"));
    }
    else
        url = QUrl::fromLocalFile(QFileInfo(m_source).absoluteFilePath());
    return url.resolved(QUrl(QStringLiteral(".")));
}

QUrl DataSource::resolve(const QString &path) const
{
    return baseUrl().resolved(QUrl(path));
}

void DataSource::setRefreshSeconds(int seconds)
{
    m_refreshSeconds = seconds;
    updateRefreshTimer();
}

// A live source is pushed to; a periodic reload would only drop the socket.
void DataSource::updateRefreshTimer()
{
    if (m_refreshSeconds > 0 && !live())
        m_timer.start(m_refreshSeconds * 1000);
    else
        m_timer.stop();
}

void DataSource::setToken(const QString &token)
{
    m_token = token;
}

void DataSource::reload()
{
    const QUrl url(m_source);
    if (live()) {
        m_reconnect.stop();
        connectSocket();
        return;
    }
    if (url.scheme() == QLatin1String("http") || url.scheme() == QLatin1String("https")) {
        if (!m_nam)
            m_nam = new QNetworkAccessManager(this);
        QNetworkRequest request(url);
        request.setTransferTimeout(30000);
        if (!m_token.isEmpty())
            request.setRawHeader("Authorization", "Bearer " + m_token.toUtf8());
        QNetworkReply *reply = m_nam->get(request);
        connect(reply, &QNetworkReply::finished, this, [this, reply] {
            reply->deleteLater();
            if (reply->error() != QNetworkReply::NoError) {
                setError(reply->errorString());
                return;
            }
            if (apply(reply->readAll(), reply->url().toString()))
                touch();
        });
        return;
    }

    QFile file(m_source);
    if (!file.open(QIODevice::ReadOnly)) {
        setError(QStringLiteral("cannot open %1: %2").arg(m_source, file.errorString()));
        return;
    }
    apply(file.readAll(), m_source);
}

bool DataSource::apply(const QByteArray &json, const QString &origin)
{
    QJsonParseError parseError;
    const QJsonDocument doc = QJsonDocument::fromJson(json, &parseError);
    if (parseError.error != QJsonParseError::NoError || !doc.isObject()) {
        // Keep showing the last good snapshot.
        setError(QStringLiteral("%1: invalid JSON (%2)").arg(origin, parseError.errorString()));
        return false;
    }
    applyMap(doc.object().toVariantMap());
    return true;
}

void DataSource::applyMap(const QVariantMap &data)
{
    m_data = data;
    m_loadedAt = QDateTime::currentDateTime();
    setError(QString());
    emit dataChanged();
}

void DataSource::setError(const QString &error)
{
    if (error == m_error)
        return;
    m_error = error;
    if (!error.isEmpty())
        qWarning("inkdash: %s", qPrintable(error));
    emit errorChanged();
}
