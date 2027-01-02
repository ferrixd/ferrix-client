#pragma once

#include <QtCore/QElapsedTimer>
#include <QtCore/QObject>
#include <QtCore/QString>
#include <QtCore/QStringList>
#include <QtGui/QKeySequence>

class QLocalServer;

namespace ferrix {

/// Gives `link` to the Ferrix that already runs with the data behind
/// `address`, with the token that lets its window come to the front. False if
/// there is none: then this one listens from now on.
bool handOver(const QString &address, const QString &link, const QString &token);

/// Chooses Wayland where there is one, and X11 only if that does not work.
/// Before there is an application.
void preferWayland();

/// Gives the program and its windows the name and the icon that the desktop
/// knows.
void introduce();

/// What comes from outside of the window.
class Desktop : public QObject
{
    Q_OBJECT
public:
    explicit Desktop(QObject *parent = nullptr);
    ~Desktop() override;

    /// Everything that came before the interface was there.
    Q_INVOKABLE QStringList waiting();

    /// Lets a window come to the front with what the system gave for it. Under
    /// Wayland nobody can do that without.
    Q_INVOKABLE void allow(const QString &token);

    /// How long nobody has used the program, in milliseconds.
    Q_INVOKABLE double idle() const;

    /// Listens for keys that are held, such as "F9". None ends that.
    Q_INVOKABLE void listen(const QString &keys);

Q_SIGNALS:
    /// These keys are down, or up again.
    void held(bool down);
    /// Somebody opened a link, or started Ferrix once more: then it is empty.
    /// The token may be empty, see `allow`.
    void asked(const QString &link, const QString &token);
    /// The person came back to the program, without a window to click on.
    void activated();
    /// The program is to end, and not only its window is to close.
    void quitting();

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    bool hold(QEvent *event);

    QKeySequence m_keys;
    bool m_down = false;
    QElapsedTimer m_used;
    qint64 m_usedAt = 0;
};

} // namespace ferrix
