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

DataSource::DataSource(QObject *parent)
    : QObject(parent)
{
    connect(&m_timer, &QTimer::timeout, this, &DataSource::reload);
}

void DataSource::setSource(const QString &source)
{
    m_source = source;
    reload();
}

QUrl DataSource::baseUrl() const
{
    QUrl url;
    if (m_source.startsWith(QLatin1Char(':')))
        url = QUrl(QLatin1String("qrc") + m_source);
    else if (m_source.startsWith(QLatin1String("http://")) || m_source.startsWith(QLatin1String("https://")))
        url = QUrl(m_source);
    else
        url = QUrl::fromLocalFile(QFileInfo(m_source).absoluteFilePath());
    return url.resolved(QUrl(QStringLiteral(".")));
}

void DataSource::setRefreshSeconds(int seconds)
{
    if (seconds > 0)
        m_timer.start(seconds * 1000);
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
    if (url.scheme() == QLatin1String("http") || url.scheme() == QLatin1String("https")) {
        if (!m_nam)
            m_nam = new QNetworkAccessManager(this);
        QNetworkRequest request(url);
        request.setTransferTimeout(15000);
        if (!m_token.isEmpty())
            request.setRawHeader("Authorization", "Bearer " + m_token.toUtf8());
        QNetworkReply *reply = m_nam->get(request);
        connect(reply, &QNetworkReply::finished, this, [this, reply] {
            reply->deleteLater();
            if (reply->error() != QNetworkReply::NoError) {
                setError(reply->errorString());
                return;
            }
            apply(reply->readAll(), reply->url().toString());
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

void DataSource::apply(const QByteArray &json, const QString &origin)
{
    QJsonParseError parseError;
    const QJsonDocument doc = QJsonDocument::fromJson(json, &parseError);
    if (parseError.error != QJsonParseError::NoError || !doc.isObject()) {
        // Keep showing the last good snapshot.
        setError(QStringLiteral("%1: invalid JSON (%2)").arg(origin, parseError.errorString()));
        return;
    }
    m_data = doc.object().toVariantMap();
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
