#include "desktop.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QDateTime>
#include <QtCore/QPointer>
#include <QtGui/QFileOpenEvent>
#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>
#include <QtNetwork/QLocalServer>
#include <QtNetwork/QLocalSocket>

namespace ferrix {

/// More than any link needs.
static constexpr qint64 MOST = 4096;

static QPointer<Desktop> current;
static QStringList early;

static void tell(const QString &link)
{
    if (current)
        Q_EMIT current->asked(link);
    else
        early.append(link);
}

/// Reads what another start of Ferrix has to say. It ends with the connection.
static void listen(QLocalSocket *socket)
{
    QObject::connect(socket, &QLocalSocket::readyRead, socket, [socket] {
        if (socket->bytesAvailable() > MOST)
            socket->abort();
    });
    QObject::connect(socket, &QLocalSocket::disconnected, socket, [socket] {
        const QByteArray all = socket->readAll();
        socket->deleteLater();
        // Whoever only looks whether somebody is there says nothing.
        if (all.startsWith("open "))
            tell(QString::fromUtf8(all.mid(5)));
    });
}

bool handOver(const QString &address, const QString &link)
{
    QLocalSocket socket;
    socket.connectToServer(address);
    if (socket.waitForConnected(1000)) {
        socket.write("open " + link.toUtf8());
        while (socket.bytesToWrite() > 0 && socket.waitForBytesWritten(1000)) { }
        socket.disconnectFromServer();
        if (socket.state() != QLocalSocket::UnconnectedState)
            socket.waitForDisconnected(1000);
        return true;
    }
    auto *server = new QLocalServer(QCoreApplication::instance());
    server->setSocketOptions(QLocalServer::UserAccessOption);
    QObject::connect(server, &QLocalServer::newConnection, server, [server] {
        while (QLocalSocket *other = server->nextPendingConnection())
            listen(other);
    });
    if (!server->listen(address)) {
        // What is left of one that crashed.
        QLocalServer::removeServer(address);
        if (!server->listen(address))
            qWarning("Ferrix cannot hear of other starts: %s", qPrintable(server->errorString()));
    }
    if (!link.isEmpty())
        early.append(link);
    return false;
}

void introduce()
{
    QGuiApplication::setDesktopFileName(QStringLiteral("chat.ferrix.Ferrix"));
    // On macOS, the bundle has a better one.
#ifndef Q_OS_MACOS
    QGuiApplication::setWindowIcon(QIcon(QStringLiteral(":/ferrix/ui/icon.png")));
#endif
}

Desktop::Desktop(QObject *parent)
    : QObject(parent)
{
    current = this;
    m_used.start();
    m_usedAt = QDateTime::currentMSecsSinceEpoch();
    QCoreApplication::instance()->installEventFilter(this);
}

Desktop::~Desktop() = default;

QStringList Desktop::waiting()
{
    QStringList all;
    all.swap(early);
    return all;
}

double Desktop::idle() const
{
    // The first clock may stand still while the computer sleeps.
    const qint64 asleep = QDateTime::currentMSecsSinceEpoch() - m_usedAt;
    return double(qMax(m_used.elapsed(), asleep));
}

bool Desktop::eventFilter(QObject *watched, QEvent *event)
{
    switch (event->type()) {
    case QEvent::KeyPress:
    case QEvent::InputMethod:
    case QEvent::MouseMove:
    case QEvent::MouseButtonPress:
    case QEvent::Wheel:
    case QEvent::TouchBegin:
    case QEvent::TouchUpdate:
    case QEvent::TabletMove:
        m_used.restart();
        m_usedAt = QDateTime::currentMSecsSinceEpoch();
        break;
    default:
        break;
    }
    if (watched == QCoreApplication::instance()) {
        if (event->type() == QEvent::FileOpen) {
            // This is how macOS hands over links.
            tell(static_cast<QFileOpenEvent *>(event)->url().toString(QUrl::FullyEncoded));
            return true;
        }
        if (event->type() == QEvent::ApplicationActivate)
            Q_EMIT activated();
        // It asks all windows first, and one that stays would stop it.
        if (event->type() == QEvent::Quit)
            Q_EMIT quitting();
    }
    return QObject::eventFilter(watched, event);
}

} // namespace ferrix
