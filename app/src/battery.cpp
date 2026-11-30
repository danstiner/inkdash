#include "battery.h"

#include <QFile>

namespace {
QString readTrimmed(const QString &path)
{
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        return {};
    return QString::fromUtf8(f.readAll()).trimmed();
}
}

Battery::Battery(const QString &powerSupplyDir, QObject *parent)
    : QObject(parent), m_dir(powerSupplyDir)
{
}

void Battery::read()
{
    bool ok = false;
    const int capacity = readTrimmed(m_dir + QStringLiteral("/max77818_battery/capacity")).toInt(&ok);
    const bool known = ok && capacity >= 0 && capacity <= 100;
    const QString status = readTrimmed(m_dir + QStringLiteral("/max77818_battery/status"));
    const bool online = readTrimmed(m_dir + QStringLiteral("/max77818-charger/online")) == QLatin1String("1");

    const int level = known ? capacity : 0;
    const bool charging = status == QLatin1String("Charging") || status == QLatin1String("Full") || online;
    if (known == m_known && level == m_level && charging == m_charging)
        return;
    m_known = known;
    m_level = level;
    m_charging = charging;
    emit changed();
}
