import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// What comes up from the lower edge on a phone, where the thumb is.
Popup {
    id: sheet

    default property alias content: body.data
    property string title
    /// How far a finger has pushed it down.
    property real pushed: 0

    parent: Overlay.overlay
    x: 0
    y: parent ? parent.height - height + pushed : 0
    onAboutToShow: pushed = 0
    width: parent ? parent.width : 0
    height: Math.min(implicitHeight, parent ? parent.height * 0.85 : implicitHeight)
    modal: true
    focus: true
    padding: 8
    topPadding: 0
    bottomPadding: 14 + Ferrix.covered.bottom
    onVisibleChanged: Ferrix.dialogs += visible ? 1 : -1

    Connections {
        target: Ferrix
        function onLocked() { sheet.close(); }
    }

    Overlay.modal: Rectangle { color: Theme.tint(Qt.rgba(0, 0, 0, 1), 0.55) }
    background: Rectangle {
        radius: 24
        color: Theme.surface
        // Round only where it ends.
        Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 26; color: parent.color }
    }
    enter: Transition { NumberAnimation { property: "y"; from: sheet.parent ? sheet.parent.height : 0; duration: Theme.duration; easing.type: Easing.OutCubic } }
    exit: Transition { NumberAnimation { property: "y"; to: sheet.parent ? sheet.parent.height : 0; duration: Theme.duration } }

    contentItem: ColumnLayout {
        spacing: 0
        SheetHandle { sheet: sheet; title: sheet.title }
        Flickable {
            Layout.fillWidth: true
            Layout.fillHeight: true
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
}
