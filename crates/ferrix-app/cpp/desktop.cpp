#include "desktop.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QDateTime>
#include <QtCore/QPointer>
#include <QtGui/QFileOpenEvent>
#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>
#include <QtGui/QKeyEvent>
#include <QtNetwork/QLocalServer>
#include <QtNetwork/QLocalSocket>

namespace ferrix {

/// More than any link needs.
static constexpr qint64 MOST = 4096;

static QPointer<Desktop> current;
static QStringList early;

/// Whether the platform was chosen here, and not by the person.
static bool chosen = false;

static void tell(const QString &link, const QString &token = {})
{
    if (current)
        Q_EMIT current->asked(link, token);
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
        {
            // No link has a line break.
            const QString said = QString::fromUtf8(all.mid(5));
            tell(said.section(u'\n', 0, 0), said.section(u'\n', 1, 1));
        }
    });
}

bool handOver(const QString &address, const QString &link, const QString &token)
{
    QLocalSocket socket;
    socket.connectToServer(address);
    if (socket.waitForConnected(1000)) {
        socket.write("open " + link.toUtf8() + "\n" + token.toUtf8());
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

void preferWayland()
{
#if defined(Q_OS_UNIX) && !defined(Q_OS_MACOS)
    const bool there = !qEnvironmentVariableIsEmpty("WAYLAND_DISPLAY") || qEnvironmentVariableIsSet("WAYLAND_SOCKET");
    chosen = there && !qEnvironmentVariableIsSet("QT_QPA_PLATFORM");
    if (chosen)
        qputenv("QT_QPA_PLATFORM", "wayland;xcb");
#endif
}

void introduce()
{
    // It is not for the programs that Ferrix starts.
    if (chosen)
        qunsetenv("QT_QPA_PLATFORM");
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

void Desktop::allow(const QString &token)
{
    // Qt takes it from there with the next request.
    if (!token.isEmpty())
        qputenv("XDG_ACTIVATION_TOKEN", token.toUtf8());
}

double Desktop::idle() const
{
    // The first clock may stand still while the computer sleeps.
    const qint64 asleep = QDateTime::currentMSecsSinceEpoch() - m_usedAt;
    return double(qMax(m_used.elapsed(), asleep));
}

void Desktop::listen(const QString &keys)
{
    m_keys = QKeySequence(keys, QKeySequence::PortableText);
    if (m_down) {
        m_down = false;
        Q_EMIT held(false);
    }
}

/// Whether the event was about the keys that are held.
bool Desktop::hold(QEvent *event)
{
    const auto *key = static_cast<QKeyEvent *>(event);
    const int wanted = m_keys[0].key();
    const bool down = event->type() == QEvent::KeyPress;
    if (down) {
        const auto modifiers = key->modifiers() & ~Qt::KeypadModifier;
        if (key->key() != wanted || (!m_down && modifiers != m_keys[0].keyboardModifiers()))
            return false;
    } else if (!m_down || key->key() != wanted) {
        return false;
    }
    // While it is held, it comes again and again.
    if (!key->isAutoRepeat() && down != m_down) {
        m_down = down;
        Q_EMIT held(down);
    }
    return true;
}

bool Desktop::eventFilter(QObject *watched, QEvent *event)
{
    if (!m_keys.isEmpty() && watched->isWindowType()) {
        if ((event->type() == QEvent::KeyPress || event->type() == QEvent::KeyRelease) && hold(event))
            return true;
        // Nobody would say that it is up.
        if (event->type() == QEvent::FocusOut && m_down) {
            m_down = false;
            Q_EMIT held(false);
        }
    }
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
