#pragma once

#include <QMutex>
#include <QNetworkAccessManager>
#include <QQmlNetworkAccessManagerFactory>
#include <QUrl>

// Network access for QML (the artwork images): adds the add-on's bearer token
// to requests for the add-on's own origin, and keeps responses in a disk cache
// so artwork already seen still shows when the add-on can't be reached.
class ArtNetworkAccessManager : public QNetworkAccessManager
{
public:
    ArtNetworkAccessManager(const QUrl &origin, const QString &token, QObject *parent = nullptr);

    // The request as sent: with `Authorization: Bearer <token>` when it goes
    // to the origin (same scheme, host and port), unchanged otherwise.
    QNetworkRequest prepare(const QNetworkRequest &request) const;

protected:
    QNetworkReply *createRequest(Operation op, const QNetworkRequest &request, QIODevice *data) override;

private:
    QUrl m_origin;
    QByteArray m_authorization;
};

class ArtNetworkFactory : public QQmlNetworkAccessManagerFactory
{
public:
    ArtNetworkFactory(const QUrl &origin, const QString &token, const QString &cacheDir);
    QNetworkAccessManager *create(QObject *parent) override;

private:
    QUrl m_origin;
    QString m_token;
    QString m_cacheDir;
    QMutex m_mutex;          // create() may run on several threads
    int m_created = 0;
};
