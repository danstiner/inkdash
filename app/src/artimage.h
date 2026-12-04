#pragma once

#include <QByteArray>
#include <QDateTime>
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
QSize decodeSize(const QSize &source, const QSize &box, bool crop, bool widthOnly = false);

// When to try a failed load again: after the server's Retry-After (seconds or
// an HTTP date; at least a second, at most an hour) when it sends one, else
// after a backoff from minMs doubling to maxMs. Every failure doubles the backoff.
class ArtRetry
{
public:
    ArtRetry(int minMs, int maxMs);
    int nextDelayMs(const QByteArray &retryAfter, const QDateTime &now);

private:
    int m_minMs;
    int m_maxMs;
    int m_backoffMs;
};

// image://art/<crop|fit>[+retry]/<percent-encoded URL>: the artwork, decoded
// at the requested (screen-pixel) size, in grey, dithered to the panel's
// levels. Dithering after scaling, at the screen's own pixels, keeps the
// pattern intact; dithering earlier would be smeared again by the rescale.
// qrc:, file: and http(s): URLs; network requests go through the factory's
// manager (token and disk cache).
//
// With +retry, a download that fails or doesn't decode is tried again (ArtRetry, from
// retryMinMs to retryMaxMs) until it loads or the engine cancels it: the
// image just stays loading, so nothing on screen changes until it arrives.
// Each load backs off on its own, so another work starts from retryMinMs.
class ArtImageProvider : public QQuickAsyncImageProvider
{
public:
    ArtImageProvider(QQmlNetworkAccessManagerFactory *network, int levels,
                     int retryMinMs = 60 * 1000, int retryMaxMs = 30 * 60 * 1000);
    QQuickImageResponse *requestImageResponse(const QString &id, const QSize &requestedSize) override;

private:
    QQmlNetworkAccessManagerFactory *m_network;
    int m_levels;
    int m_retryMinMs;
    int m_retryMaxMs;
};
