#pragma once

#include <QObject>
#include <QString>
#include <QtQml/qqmlregistration.h>

// Time zone offsets for QML, from Qt's time zone database (the system's
// zoneinfo on the tablet). The dashboard shows Home Assistant's zone, whatever
// zone the device runs in.
class TimeZones : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

public:
    using QObject::QObject;

    // Seconds east of UTC in the IANA zone `zone` at `epochMs` (ms since the
    // epoch). An empty or unknown zone gives the device's own offset.
    Q_INVOKABLE int offsetSeconds(const QString &zone, double epochMs) const;
};
