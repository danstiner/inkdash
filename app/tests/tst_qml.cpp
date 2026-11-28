#include "fonts.h"

#include <QtQuickTest>
#include <QtQml/QQmlEngine>
#include <QtQml/QQmlExtensionPlugin>
#include <QtQuick/QQuickImageProvider>
Q_IMPORT_QML_PLUGIN(inkdashPlugin)

// Stands in for the app's art provider: every address loads as a grey square,
// except one naming "nonexistent" or "fails-hero", which fails as an unreachable cover does.
class TestArt : public QQuickImageProvider
{
public:
    TestArt() : QQuickImageProvider(QQuickImageProvider::Image) {}
    QImage requestImage(const QString &id, QSize *size, const QSize &) override
    {
        if (id.contains(QStringLiteral("nonexistent")) || id.contains(QStringLiteral("fails-hero")))
            return {};
        QImage img(8, 8, QImage::Format_Grayscale8);
        img.fill(128);
        *size = img.size();
        return img;
    }
};

// The tests measure text, so they need the same fonts the app ships.
class Setup : public QObject
{
    Q_OBJECT
public slots:
    void applicationAvailable() { registerBundledFonts(); }
    void qmlEngineAvailable(QQmlEngine *engine) { engine->addImageProvider(QStringLiteral("art"), new TestArt); }
};

QUICK_TEST_MAIN_WITH_SETUP(inkdash, Setup)
#include "tst_qml.moc"
