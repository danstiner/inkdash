#include "timezones.h"

#include <QDateTime>
#include <QTimeZone>

int TimeZones::offsetSeconds(const QString &zone, double epochMs) const
{
    const QDateTime at = QDateTime::fromMSecsSinceEpoch(qint64(epochMs), QTimeZone::UTC);
    QTimeZone tz = zone.isEmpty() ? QTimeZone::systemTimeZone() : QTimeZone(zone.toUtf8());
    if (!tz.isValid())
        tz = QTimeZone::systemTimeZone();
    return tz.offsetFromUtc(at);
}
