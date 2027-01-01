import QtQuick
import Qt.labs.platform as Platform
import "."

// The icon next to the clock. In a file of its own, because this part of Qt
// may be missing: then there is just no icon.
Platform.SystemTrayIcon {
    id: tray

    signal opened
    signal quitRequested

    visible: true
    icon.source: Ferrix.overview.mentions > 0 ? "qrc:/ferrix/ui/icon-unread.png" : "qrc:/ferrix/ui/icon.png"
    tooltip: Ferrix.overview.mentions > 0 ? qsTr("Ferrix – new messages for you: %1").arg(Ferrix.overview.mentions) : "Ferrix"
    onActivated: reason => {
        if (reason !== Platform.SystemTrayIcon.Context)
            tray.opened();
    }
    menu: Platform.Menu {
        Platform.MenuItem { text: qsTr("Open Ferrix"); onTriggered: tray.opened() }
        Platform.MenuSeparator {}
        Platform.MenuItem { text: qsTr("Quit"); onTriggered: tray.quitRequested() }
    }
}
