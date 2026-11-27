#pragma once

#include <QObject>
#include <QtQml/qqmlregistration.h>

// Application-wide event filter that reports every press, wherever it lands,
// without consuming it. QML pointer handlers only see presses nobody else
// grabbed, so they miss taps on MouseArea-based controls.
class InputActivity : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("InputActivity is created by main.cpp")

public:
    using QObject::QObject;

signals:
    void input();

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;
};
