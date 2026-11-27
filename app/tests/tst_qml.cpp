#include "fonts.h"

#include <QtQuickTest>
#include <QtQml/QQmlExtensionPlugin>
Q_IMPORT_QML_PLUGIN(inkdashPlugin)

// The tests measure text, so they need the same fonts the app ships.
class Setup : public QObject
{
    Q_OBJECT
public slots:
    void applicationAvailable() { registerBundledFonts(); }
};

QUICK_TEST_MAIN_WITH_SETUP(inkdash, Setup)
#include "tst_qml.moc"
