#include "artnetwork.h"

#include <QNetworkDiskCache>
#include <QNetworkRequest>

namespace {
int defaultPort(const QString &scheme)
{
    return scheme == QLatin1String("https") || scheme == QLatin1String("wss") ? 443 : 80;
}
bool sameOrigin(const QUrl &a, const QUrl &b)
{
    return a.scheme() == b.scheme() && a.host().compare(b.host(), Qt::CaseInsensitive) == 0
        && a.port(defaultPort(a.scheme())) == b.port(defaultPort(b.scheme()));
}
}

ArtNetworkAccessManager::ArtNetworkAccessManager(const QUrl &origin, const QString &token, QObject *parent)
    : QNetworkAccessManager(parent), m_origin(origin)
{
    if (!token.isEmpty())
        m_authorization = "Bearer " + token.toUtf8();
}

QNetworkRequest ArtNetworkAccessManager::prepare(const QNetworkRequest &request) const
{
    QNetworkRequest out(request);
    if (!m_authorization.isEmpty() && m_origin.isValid() && sameOrigin(request.url(), m_origin))
        out.setRawHeader("Authorization", m_authorization);
    return out;
}

QNetworkReply *ArtNetworkAccessManager::createRequest(Operation op, const QNetworkRequest &request, QIODevice *data)
{
    return QNetworkAccessManager::createRequest(op, prepare(request), data);
}

ArtNetworkFactory::ArtNetworkFactory(const QUrl &origin, const QString &token, const QString &cacheDir)
    : m_origin(origin), m_token(token), m_cacheDir(cacheDir)
{
}

QNetworkAccessManager *ArtNetworkFactory::create(QObject *parent)
{
    auto *nam = new ArtNetworkAccessManager(m_origin, m_token, parent);
    if (!m_cacheDir.isEmpty()) {
        // One cache directory per manager: two disk caches must not share one.
        int n;
        {
            QMutexLocker lock(&m_mutex);
            n = m_created++;
        }
        auto *cache = new QNetworkDiskCache(nam);
        cache->setCacheDirectory(m_cacheDir + QLatin1Char('/') + QString::number(n));
        // Today's panel (~300 KB), a few gallery images (~800 KB) and covers. The
        // add-on keeps the originals, so anything dropped costs one LAN fetch.
        cache->setMaximumCacheSize(5LL * 1024 * 1024);
        nam->setCache(cache);
    }
    return nam;
}
