#include "artimage.h"

#include <QBuffer>
#include <QFile>
#include <QImageReader>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QQmlNetworkAccessManagerFactory>
#include <QThread>
#include <QThreadStorage>

#include <algorithm>
#include <cmath>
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

QSize decodeSize(const QSize &source, const QSize &box, bool crop)
{
    if (source.isEmpty() || box.width() <= 0 || box.height() <= 0)
        return source;
    const double sx = double(box.width()) / source.width();
    const double sy = double(box.height()) / source.height();
    const double s = crop ? std::max(sx, sy) : std::min(sx, sy);
    return QSize(std::max(1, int(std::lround(source.width() * s))),
                 std::max(1, int(std::lround(source.height() * s))));
}

namespace {

class ArtImageResponse : public QQuickImageResponse
{
public:
    ArtImageResponse(const QUrl &url, bool crop, const QSize &box, int levels, QNetworkAccessManager *nam)
        : m_crop(crop), m_box(box), m_levels(levels)
    {
        if (url.scheme() == QLatin1String("http") || url.scheme() == QLatin1String("https")) {
            QNetworkReply *reply = nam->get(QNetworkRequest(url));
            connect(reply, &QNetworkReply::finished, this, [this, reply] {
                reply->deleteLater();
                if (reply->error() != QNetworkReply::NoError)
                    fail(reply->errorString());
                else
                    process(reply->readAll());
            });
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

    QQuickTextureFactory *textureFactory() const override
    {
        return QQuickTextureFactory::textureFactoryForImage(m_image);
    }
    QString errorString() const override { return m_error; }

private:
    void process(const QByteArray &data)
    {
        QBuffer buffer;
        buffer.setData(data);
        buffer.open(QIODevice::ReadOnly);
        QImageReader reader(&buffer);
        reader.setScaledSize(decodeSize(reader.size(), m_box, m_crop));
        const QImage decoded = reader.read();
        if (decoded.isNull())
            return fail(reader.errorString());
        m_image = ditherToLevels(decoded, m_levels);
        emit finished();
    }
    void fail(const QString &error)
    {
        m_error = error;
        emit finished();
    }

    bool m_crop;
    QSize m_box;
    int m_levels;
    QImage m_image;
    QString m_error;
};

} // namespace

ArtImageProvider::ArtImageProvider(QQmlNetworkAccessManagerFactory *network, int levels)
    : m_network(network), m_levels(levels)
{
}

QQuickImageResponse *ArtImageProvider::requestImageResponse(const QString &id, const QSize &requestedSize)
{
    // One manager per loading thread, made by the factory (token, disk cache).
    static QThreadStorage<QNetworkAccessManager *> managers;
    if (!managers.hasLocalData())
        managers.setLocalData(m_network->create(nullptr));
    const int slash = id.indexOf(QLatin1Char('/'));
    const bool crop = id.left(slash) == QLatin1String("crop");
    const QUrl url(QUrl::fromPercentEncoding(id.mid(slash + 1).toUtf8()));
    return new ArtImageResponse(url, crop, requestedSize, m_levels, managers.localData());
}
