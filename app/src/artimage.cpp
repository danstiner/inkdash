#include "artimage.h"

#include <QBuffer>
#include <QFile>
#include <QImageReader>
#include <QLocale>
#include <QMetaEnum>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QPointer>
#include <QQmlNetworkAccessManagerFactory>
#include <QThread>
#include <QThreadStorage>
#include <QTimeZone>
#include <QTimer>

#include <algorithm>
#include <cmath>
#include <optional>
#include <vector>

QImage ditherToLevels(const QImage &image, int levels)
{
    QImage grey = image.convertToFormat(QImage::Format_Grayscale8);
    if (levels < 2 || grey.isNull())
        return grey;
    const int w = grey.width(), h = grey.height();
    const float step = 255.0f / float(levels - 1);
    // Error carried to this row and the next, with a one-pixel margin each side.
    std::vector<float> cur(w + 2, 0.0f), next(w + 2, 0.0f);
    for (int y = 0; y < h; ++y) {
        uchar *row = grey.scanLine(y);
        const bool ltr = (y % 2) == 0;
        const int dir = ltr ? 1 : -1;
        for (int i = 0; i < w; ++i) {
            const int x = ltr ? i : w - 1 - i;
            const float want = float(row[x]) + cur[x + 1];
            const float level = std::round(std::clamp(want, 0.0f, 255.0f) / step);
            const float got = level * step;
            row[x] = uchar(std::lround(got));
            const float err = want - got;
            cur[x + 1 + dir] += err * 7.0f / 16.0f;
            next[x + 1 - dir] += err * 3.0f / 16.0f;
            next[x + 1] += err * 5.0f / 16.0f;
            next[x + 1 + dir] += err * 1.0f / 16.0f;
        }
        std::swap(cur, next);
        std::fill(next.begin(), next.end(), 0.0f);
    }
    return grey;
}

QSize decodeSize(const QSize &source, const QSize &box, bool crop, bool widthOnly)
{
    if (source.isEmpty() || box.width() <= 0 || (box.height() <= 0 && !widthOnly))
        return source;
    const double sx = double(box.width()) / source.width();
    const double sy = double(box.height()) / source.height();
    // widthOnly: as wide as the box, whatever height that gives.
    const double s = widthOnly ? sx : crop ? std::max(sx, sy) : std::min(sx, sy);
    return QSize(std::max(1, int(std::lround(source.width() * s))),
                 std::max(1, int(std::lround(source.height() * s))));
}

ArtRetry::ArtRetry(int minMs, int maxMs)
    : m_minMs(std::max(1, minMs)), m_maxMs(std::max(m_minMs, maxMs)), m_backoffMs(m_minMs)
{
}

int ArtRetry::nextDelayMs(const QByteArray &retryAfter, const QDateTime &now)
{
    const int backoff = m_backoffMs;
    m_backoffMs = int(std::min<qint64>(qint64(m_backoffMs) * 2, m_maxMs));
    const QByteArray value = retryAfter.trimmed();
    if (value.isEmpty())
        return backoff;
    constexpr qint64 minMs = 1000, maxMs = 60 * 60 * 1000;
    bool isNumber = false;
    const qint64 seconds = value.toLongLong(&isNumber);
    qint64 ms;
    if (isNumber && seconds >= 0) {
        ms = std::min<qint64>(seconds, maxMs / 1000) * 1000;
    } else {
        // An HTTP date: "Sun, 06 Nov 1994 08:49:37 GMT".
        QDateTime when = QLocale::c().toDateTime(QString::fromLatin1(value), QStringLiteral("ddd, dd MMM yyyy HH:mm:ss 'GMT'"));
        if (!when.isValid())
            return backoff;
        when.setTimeZone(QTimeZone::UTC);
        ms = now.msecsTo(when);
    }
    return int(std::clamp(ms, minMs, maxMs));
}

namespace {

class ArtImageResponse : public QQuickImageResponse
{
public:
    ArtImageResponse(const QUrl &url, bool crop, bool widthOnly, const QSize &box, int levels, QNetworkAccessManager *nam,
                     std::optional<ArtRetry> retry)
        : m_url(url), m_crop(crop), m_widthOnly(widthOnly), m_box(box), m_levels(levels), m_nam(nam), m_retry(retry)
    {
        if (url.scheme() == QLatin1String("http") || url.scheme() == QLatin1String("https")) {
            m_network = true;
            m_retryTimer.setSingleShot(true);
            connect(&m_retryTimer, &QTimer::timeout, this, [this] { get(); });
            get();
            return;
        }
        const QString path = url.scheme() == QLatin1String("qrc") ? QLatin1Char(':') + url.path() : url.toLocalFile();
        // finished() must come after the caller has connected to it.
        QMetaObject::invokeMethod(this, [this, path] {
            QFile file(path);
            if (!file.open(QIODevice::ReadOnly))
                fail(QStringLiteral("cannot open %1").arg(path));
            else
                process(file.readAll());
        }, Qt::QueuedConnection);
    }
    ~ArtImageResponse() override { dropReply(); }

    QQuickTextureFactory *textureFactory() const override
    {
        return QQuickTextureFactory::textureFactoryForImage(m_image);
    }
    QString errorString() const override { return m_error; }

    // The engine no longer wants the image (the source changed): stop trying.
    void cancel() override
    {
        m_retryTimer.stop();
        dropReply();
        if (!m_done)
            fail(QStringLiteral("cancelled"));
    }

private:
    void get()
    {
        m_reply = m_nam->get(QNetworkRequest(m_url));
        connect(m_reply, &QNetworkReply::finished, this, [this, reply = m_reply] {
            reply->deleteLater();
            m_reply = nullptr;
            if (reply->error() == QNetworkReply::NoError)
                return process(reply->readAll());
            if (!m_retry)
                return fail(reply->errorString());
            retryLater(QMetaEnum::fromType<QNetworkReply::NetworkError>().valueToKey(reply->error()),
                       reply->rawHeader("Retry-After"));
        });
    }
    void retryLater(const char *why, const QByteArray &retryAfter = {})
    {
        // Logged without the query (or the host): the path names the work.
        const int ms = m_retry->nextDelayMs(retryAfter, QDateTime::currentDateTimeUtc());
        qInfo("inkdash: %s failed (%s), trying again in %d s", qPrintable(m_url.path()), why, (ms + 999) / 1000);
        m_retryTimer.start(ms);
    }
    void dropReply()
    {
        if (QNetworkReply *reply = m_reply.data()) {
            m_reply = nullptr;
            reply->disconnect(this);
            reply->abort();
            reply->deleteLater();
        }
    }
    void process(const QByteArray &data)
    {
        QBuffer buffer;
        buffer.setData(data);
        buffer.open(QIODevice::ReadOnly);
        QImageReader reader(&buffer);
        reader.setScaledSize(decodeSize(reader.size(), m_box, m_crop, m_widthOnly));
        const QImage decoded = reader.read();
        if (decoded.isNull()) {
            // A download cut short or garbled is worth another try; a bad file isn't.
            if (m_retry && m_network)
                return retryLater("not an image");
            return fail(reader.errorString());
        }
        m_image = ditherToLevels(decoded, m_levels);
        m_done = true;
        emit finished();
    }
    void fail(const QString &error)
    {
        m_error = error;
        m_done = true;
        emit finished();
    }

    QUrl m_url;
    bool m_crop;
    bool m_widthOnly;
    QSize m_box;
    int m_levels;
    QNetworkAccessManager *m_nam = nullptr;
    std::optional<ArtRetry> m_retry;
    QPointer<QNetworkReply> m_reply;
    QTimer m_retryTimer;
    bool m_network = false;
    bool m_done = false;
    QImage m_image;
    QString m_error;
};

} // namespace

ArtImageProvider::ArtImageProvider(QQmlNetworkAccessManagerFactory *network, int levels, int retryMinMs, int retryMaxMs)
    : m_network(network), m_levels(levels), m_retryMinMs(retryMinMs), m_retryMaxMs(retryMaxMs)
{
}

QQuickImageResponse *ArtImageProvider::requestImageResponse(const QString &id, const QSize &requestedSize)
{
    // One manager per loading thread, made by the factory (token, disk cache).
    static QThreadStorage<QNetworkAccessManager *> managers;
    if (!managers.hasLocalData())
        managers.setLocalData(m_network->create(nullptr));
    const int slash = id.indexOf(QLatin1Char('/'));
    const QStringList options = id.left(slash).split(QLatin1Char('+'));
    const bool crop = options.contains(QLatin1String("crop"));
    const bool widthOnly = options.contains(QLatin1String("width"));
    std::optional<ArtRetry> retry;
    if (options.contains(QLatin1String("retry")))
        retry.emplace(m_retryMinMs, m_retryMaxMs);
    const QUrl url(QUrl::fromPercentEncoding(id.mid(slash + 1).toUtf8()));
    return new ArtImageResponse(url, crop, widthOnly, requestedSize, m_levels, managers.localData(), retry);
}
