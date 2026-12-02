#include "artimage.h"
#include "artnetwork.h"
#include "battery.h"
#include "datasource.h"
#include "fonts.h"
#include "inputactivity.h"

#include <QCommandLineParser>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QtQml/QQmlExtensionPlugin>
#include <QQuickWindow>
#include <QStandardPaths>
#include <QTimer>

Q_IMPORT_QML_PLUGIN(inkdashPlugin)

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    QCoreApplication::setApplicationName(QStringLiteral("inkdash"));
    QCoreApplication::setApplicationVersion(QStringLiteral("0.1"));

    QCommandLineParser cli;
    cli.setApplicationDescription(QStringLiteral("E-ink home dashboard (1872x1404 canvas: the reMarkable 2's pixels, scaled to other screens)"));
    cli.addHelpOption();
    const QCommandLineOption dataOpt(QStringLiteral("data"),
        QStringLiteral("Dashboard JSON: file path, http(s) URL or ws(s) URL. Default: built-in fake data."),
        QStringLiteral("source"), QStringLiteral(":/data/fake-data.json"));
    const QCommandLineOption artOpt(QStringLiteral("art"),
        QStringLiteral("Artwork catalog JSON; images are read from the same folder. Default: the add-on's "
                       "/art/catalog.json when --data is an http(s) or ws(s) URL, else built-in."),
        QStringLiteral("catalog"), QStringLiteral(":/art/catalog.json"));
    const QCommandLineOption refreshOpt(QStringLiteral("refresh"),
        QStringLiteral("Reload the data every N seconds (0 = only on demand). File and http(s) sources only; ws(s) sources are pushed."),
        QStringLiteral("seconds"), QStringLiteral("0"));
    const QCommandLineOption sizeOpt(QStringLiteral("size"),
        QStringLiteral("Window size WxH for desktop runs (default 936x702, half the canvas; 1872x1404 with --screenshot). "
                       "A portrait size shows the canvas rotated, as on the tablet."),
        QStringLiteral("WxH"));
    const QCommandLineOption rotateOpt(QStringLiteral("rotate"),
        QStringLiteral("Canvas rotation in degrees on portrait screens: 90 or 270."),
        QStringLiteral("degrees"), QStringLiteral("90"));
    const QCommandLineOption simulateOpt(QStringLiteral("simulate-inches"),
        QStringLiteral("Draw the 1872x1404 canvas at the physical size of a screen with this diagonal."),
        QStringLiteral("inches"));
    const QCommandLineOption dpiOpt(QStringLiteral("dpi"),
        QStringLiteral("Screen density for --simulate-inches when the platform reports a wrong one."),
        QStringLiteral("dpi"));
    const QCommandLineOption artworkOpt(QStringLiteral("artwork"),
        QStringLiteral("Show this artwork id instead of the artwork of the day."), QStringLiteral("id"));
    const QCommandLineOption freezeOpt(QStringLiteral("freeze-clock"),
        QStringLiteral("Show the snapshot time from the data instead of the real clock."));
    const QCommandLineOption fullRefreshOpt(QStringLiteral("full-refresh-after"),
        QStringLiteral("Also do a full black/white refresh after this many partial updates (0, the default, disables)."),
        QStringLiteral("n"), QStringLiteral("0"));
    const QCommandLineOption showOpt(QStringLiteral("show"),
        QStringLiteral("Open a page at startup: contents, calendar, gallery or touch."),
        QStringLiteral("overlay"));
    const QCommandLineOption shotOpt(QStringLiteral("screenshot"),
        QStringLiteral("Render once, save a PNG to <file> and exit."), QStringLiteral("file"));
    const QCommandLineOption greyOpt(QStringLiteral("grey-levels"),
        QStringLiteral("Dither the artwork to this many grey levels at the screen's own pixels "
                       "(default: 16 on the epaper platform, else 0 = grey, not dithered)."),
        QStringLiteral("n"));
    const QCommandLineOption tokenOpt(QStringLiteral("token"),
        QStringLiteral("Bearer token for an http(s) or ws(s) --data source. Safer: set $INKDASH_TOKEN "
                       "(a --token argument is visible in ps)."),
        QStringLiteral("token"));
    cli.addOptions({dataOpt, artOpt, refreshOpt, sizeOpt, rotateOpt, simulateOpt, dpiOpt, artworkOpt, freezeOpt,
                    fullRefreshOpt, showOpt, shotOpt, greyOpt, tokenOpt});
    cli.process(app);

    registerBundledFonts();

    InputActivity inputActivity;
    app.installEventFilter(&inputActivity);

    // INKDASH_POWER_SUPPLY points at a fake sysfs tree for desktop testing.
    const QString powerSupply = qEnvironmentVariable("INKDASH_POWER_SUPPLY");
    Battery battery(powerSupply.isEmpty() ? QStringLiteral("/sys/class/power_supply") : powerSupply);

    const QString token = cli.isSet(tokenOpt) ? cli.value(tokenOpt) : qEnvironmentVariable("INKDASH_TOKEN");
    DataSource source;
    source.setToken(token);
    source.setSource(cli.value(dataOpt));
    source.setRefreshSeconds(cli.value(refreshOpt).toInt());

    // The artwork comes from the add-on when the data does; the built-in set
    // stands in until (or unless) the add-on's catalog loads.
    const QUrl dataUrl(cli.value(dataOpt));
    const QString scheme = dataUrl.scheme();
    const bool fromAddon = scheme == QLatin1String("http") || scheme == QLatin1String("https")
                           || scheme == QLatin1String("ws") || scheme == QLatin1String("wss");
    QUrl addonOrigin;
    if (fromAddon) {
        addonOrigin.setScheme(scheme == QLatin1String("https") || scheme == QLatin1String("wss")
                                  ? QStringLiteral("https") : QStringLiteral("http"));
        addonOrigin.setHost(dataUrl.host());
        addonOrigin.setPort(dataUrl.port());
    }
    DataSource art;
    art.setToken(token);
    if (cli.isSet(artOpt) || !fromAddon)
        art.setSource(cli.value(artOpt));
    else
        art.setSource(addonOrigin.resolved(QUrl(QStringLiteral("/art/catalog.json"))).toString());
    DataSource builtinArt;
    builtinArt.setSource(QStringLiteral(":/art/catalog.json"));
    ArtNetworkFactory artNetwork(addonOrigin, token,
                                 QStandardPaths::writableLocation(QStandardPaths::CacheLocation)
                                     + QStringLiteral("/art"));

    QVariantMap props{
        {QStringLiteral("dataSource"), QVariant::fromValue(&source)},
        {QStringLiteral("inputActivity"), QVariant::fromValue(&inputActivity)},
        {QStringLiteral("battery"), QVariant::fromValue(&battery)},
        {QStringLiteral("artSource"), QVariant::fromValue(&art)},
        {QStringLiteral("builtinArt"), QVariant::fromValue(&builtinArt)},
        {QStringLiteral("canvasRotation"), cli.value(rotateOpt).toInt()},
        {QStringLiteral("kiosk"), QGuiApplication::platformName() == QLatin1String("epaper")},
        {QStringLiteral("freezeClock"), cli.isSet(freezeOpt)},
        {QStringLiteral("fullRefreshAfter"), cli.value(fullRefreshOpt).toInt()},
        {QStringLiteral("qtVersion"), QString::fromLatin1(qVersion())},
        {QStringLiteral("initialOverlay"), cli.value(showOpt)},
        {QStringLiteral("initialArtwork"), cli.value(artworkOpt)},
        {QStringLiteral("simulateInches"), cli.value(simulateOpt).toDouble()},
        {QStringLiteral("dpiOverride"), cli.value(dpiOpt).toDouble()},
        {QStringLiteral("fullSize"), cli.isSet(shotOpt)},
    };
    if (cli.isSet(sizeOpt)) {
        const QStringList wh = cli.value(sizeOpt).split(QLatin1Char('x'));
        if (wh.size() == 2) {
            props.insert(QStringLiteral("width"), wh[0].toInt());
            props.insert(QStringLiteral("height"), wh[1].toInt());
        }
    }

    const bool epaper = QGuiApplication::platformName() == QLatin1String("epaper");
    const int greyLevels = cli.isSet(greyOpt) ? cli.value(greyOpt).toInt() : (epaper ? 16 : 0);

    props.insert(QStringLiteral("greyLevels"), greyLevels);

    QQmlApplicationEngine engine;
    engine.setNetworkAccessManagerFactory(&artNetwork);
    engine.addImageProvider(QStringLiteral("art"), new ArtImageProvider(&artNetwork, greyLevels));
    engine.setInitialProperties(props);
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app,
                     [] { QCoreApplication::exit(-1); }, Qt::QueuedConnection);
    engine.loadFromModule("inkdash", "Main");

    if (cli.isSet(shotOpt)) {
        const QString path = cli.value(shotOpt);
        QTimer::singleShot(1500, &app, [&engine, path] {
            auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().value(0));
            const QImage image = window ? window->grabWindow() : QImage();
            const bool ok = !image.isNull() && image.save(path);
            qInfo("inkdash: screenshot %s %s", qPrintable(path), ok ? "saved" : "FAILED");
            QCoreApplication::exit(ok ? 0 : 1);
        });
    }

    return app.exec();
}
