#pragma once

#include <QtCore/QObject>
#include <QtCore/QString>
#include <QtCore/QStringList>

class QLocalServer;

namespace ferrix {

/// Gives `link` to the Ferrix that already runs with the data behind
/// `address`. False if there is none: then this one listens from now on.
bool handOver(const QString &address, const QString &link);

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

Q_SIGNALS:
    /// Somebody opened a link, or started Ferrix once more: then it is empty.
    void asked(const QString &link);
    /// The person came back to the program, without a window to click on.
    void activated();
    /// The program is to end, and not only its window is to close.
    void quitting();

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;
};

} // namespace ferrix
