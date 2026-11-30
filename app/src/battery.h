#pragma once

#include <QObject>
#include <QString>
#include <QtQml/qqmlregistration.h>

// The tablet's battery, read from sysfs on demand (the minute tick). Where
// there is no such directory (desktop), known stays false.
class Battery : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("Battery is created by main.cpp")
    Q_PROPERTY(bool known READ known NOTIFY changed)
    Q_PROPERTY(int level READ level NOTIFY changed)
    Q_PROPERTY(bool charging READ charging NOTIFY changed)

public:
    explicit Battery(const QString &powerSupplyDir = QStringLiteral("/sys/class/power_supply"),
                     QObject *parent = nullptr);

    bool known() const { return m_known; }
    int level() const { return m_level; }
    bool charging() const { return m_charging; }

    Q_INVOKABLE void read();

signals:
    void changed();

private:
    QString m_dir;
    bool m_known = false;
    int m_level = 0;
    bool m_charging = false;
};
