import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// What comes up from the lower edge on a phone, where the thumb is.
Popup {
    id: sheet

    default property alias content: body.data
    property string title

    parent: Overlay.overlay
    x: 0
    y: parent ? parent.height - height : 0
    width: parent ? parent.width : 0
    height: Math.min(implicitHeight, parent ? parent.height * 0.85 : implicitHeight)
    modal: true
    focus: true
    padding: 8
    topPadding: 18
    bottomPadding: 14 + Ferrix.covered.bottom
    onVisibleChanged: Ferrix.dialogs += visible ? 1 : -1

    Connections {
        target: Ferrix
        function onLocked() { sheet.close(); }
    }

    Overlay.modal: Rectangle { color: Theme.tint(Qt.rgba(0, 0, 0, 1), 0.55) }
    background: Rectangle {
        radius: 18
        color: Theme.raised
        // Round only where it ends.
        Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 20; color: parent.color }
        Rectangle { anchors.horizontalCenter: parent.horizontalCenter; y: 7; width: 40; height: 4; radius: 2; color: Theme.muted; opacity: 0.6 }
    }
    enter: Transition { NumberAnimation { property: "y"; from: sheet.parent ? sheet.parent.height : 0; duration: Theme.duration; easing.type: Easing.OutCubic } }
    exit: Transition { NumberAnimation { property: "y"; to: sheet.parent ? sheet.parent.height : 0; duration: Theme.duration } }

    contentItem: Flickable {
        implicitHeight: body.implicitHeight
        contentHeight: body.implicitHeight
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        ColumnLayout {
            id: body
            width: parent.width
            spacing: 2
            Accessible.role: Accessible.PopupMenu
            Accessible.name: sheet.title
        }
    }
}
