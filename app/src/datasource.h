#pragma once

#include <QDateTime>
#include <QObject>
#include <QTimer>
#include <QUrl>
#include <QVariantMap>
#include <QtQml/qqmlregistration.h>

class QNetworkAccessManager;

// Loads the dashboard snapshot (see data/fake-data.json) from a file, a qrc
// path or an http(s) URL, and exposes it to QML as a plain map. A real Home
// Assistant bridge only has to produce the same JSON shape.
class DataSource : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("DataSource is created by main.cpp")

    Q_PROPERTY(QVariantMap data READ data NOTIFY dataChanged)
    Q_PROPERTY(bool ready READ ready NOTIFY dataChanged)
    Q_PROPERTY(QString error READ error NOTIFY errorChanged)
    Q_PROPERTY(QDateTime loadedAt READ loadedAt NOTIFY dataChanged)
    // Folder of the source, for resolving relative assets (e.g. artwork).
    Q_PROPERTY(QUrl baseUrl READ baseUrl NOTIFY dataChanged)

public:
    explicit DataSource(QObject *parent = nullptr);

    void setSource(const QString &source);
    void setRefreshSeconds(int seconds);
    // Sent as `Authorization: Bearer <token>` on http(s) requests when non-empty.
    void setToken(const QString &token);

    QVariantMap data() const { return m_data; }
    bool ready() const { return !m_data.isEmpty(); }
    QString error() const { return m_error; }
    QDateTime loadedAt() const { return m_loadedAt; }
    QUrl baseUrl() const;

    Q_INVOKABLE void reload();

signals:
    void dataChanged();
    void errorChanged();

private:
    void apply(const QByteArray &json, const QString &origin);
    void setError(const QString &error);

    QString m_source;
    QString m_token;
    QVariantMap m_data;
    QString m_error;
    QDateTime m_loadedAt;
    QTimer m_timer;
    QNetworkAccessManager *m_nam = nullptr;
};
