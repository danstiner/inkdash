#include "fonts.h"

#include <QDirIterator>
#include <QFont>
#include <QFontDatabase>
#include <QGuiApplication>

void registerBundledFonts()
{
    QDirIterator fonts(QStringLiteral(":/fonts"), {QStringLiteral("*.ttf")});
    while (fonts.hasNext()) {
        const QString path = fonts.next();
        if (QFontDatabase::addApplicationFont(path) < 0)
            qWarning("inkdash: could not load font %s", qPrintable(path));
    }
    QGuiApplication::setFont(QFont(QStringLiteral("Zen Kaku Gothic Antique"), 16));
}
