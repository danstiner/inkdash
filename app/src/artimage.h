#pragma once

#include <QImage>
#include <QQuickAsyncImageProvider>
#include <QUrl>

class QNetworkAccessManager;
class QQmlNetworkAccessManagerFactory;

// Grey levels the image is reduced to with Floyd-Steinberg error diffusion
// (serpentine). The result is Format_Grayscale8 holding only the values
// round(i * 255 / (levels - 1)). levels < 2 just converts to grey.
QImage ditherToLevels(const QImage &image, int levels);

// The size to decode `source` at for a box of `box` pixels: covering it
// (crop) or fitting inside it. An empty box keeps the source size.
QSize decodeSize(const QSize &source, const QSize &box, bool crop);

// image://art/<crop|fit>/<percent-encoded URL>: the artwork, decoded at the
// requested (screen-pixel) size, in grey, dithered to the panel's levels.
// Dithering after scaling, at the screen's own pixels, keeps the pattern
// intact; dithering earlier would be smeared again by the rescale. qrc:,
// file: and http(s): URLs; network requests go through the factory's manager
// (token and disk cache).
class ArtImageProvider : public QQuickAsyncImageProvider
{
public:
    ArtImageProvider(QQmlNetworkAccessManagerFactory *network, int levels);
    QQuickImageResponse *requestImageResponse(const QString &id, const QSize &requestedSize) override;

private:
    QQmlNetworkAccessManagerFactory *m_network;
    int m_levels;
};
