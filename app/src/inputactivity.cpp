#include "inputactivity.h"

#include <QEvent>

bool InputActivity::eventFilter(QObject *watched, QEvent *event)
{
    switch (event->type()) {
    case QEvent::MouseButtonPress:
    case QEvent::TouchBegin:
    case QEvent::TabletPress:
        emit input();
        break;
    default:
        break;
    }
    return QObject::eventFilter(watched, event);
}
