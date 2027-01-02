import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import "."

// A window in the window, as wide as it needs to be and never too large.
Controls.Popup {
    id: dialog

    property string title
    property alias buttons: footer.data
    default property alias content: body.data
    property int preferredWidth: 520

    parent: Controls.Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(preferredWidth, parent ? parent.width - 24 : preferredWidth)
    height: Math.min(implicitHeight, parent ? parent.height - 24 : implicitHeight)
    modal: true
    focus: true
    padding: 20
    closePolicy: Controls.Popup.CloseOnEscape

    // Otherwise Escape would go to whatever had the focus before.
    onAboutToShow: contentItem.forceActiveFocus()
    onVisibleChanged: Ferrix.dialogs += visible ? 1 : -1

    Connections {
        target: Ferrix
        function onLocked() { dialog.close(); }
    }

    Controls.Overlay.modal: Rectangle { color: Theme.tint(Qt.rgba(0, 0, 0, 1), 0.55) }
    background: Rectangle {
        radius: 14
        color: Theme.surface
        border.color: Theme.border
    }
    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.duration } }
    exit: Transition { NumberAnimation { property: "opacity"; from: 1; to: 0; duration: Theme.duration } }

    contentItem: ColumnLayout {
        spacing: 14
        Accessible.role: Accessible.Dialog
        Accessible.name: dialog.title

        RowLayout {
            Label {
                text: dialog.title
                font.pixelSize: Theme.large
                font.weight: Font.Bold
                Layout.fillWidth: true
                Accessible.role: Accessible.Heading
            }
            IconButton {
                symbol: "close"
                text: qsTr("Close")
                visible: dialog.closePolicy !== Controls.Popup.NoAutoClose
                onClicked: dialog.close()
            }
        }
        Controls.ScrollView {
            id: scroll
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: body.implicitHeight
            contentWidth: availableWidth
            clip: true
            ColumnLayout {
                id: body
                width: scroll.availableWidth - 10
                spacing: 14
            }
        }
        // In one line where it fits, otherwise in several.
        Flow {
            id: footer
            readonly property real wanted: {
                const shown = Array.from(children).filter(child => child.visible);
                return shown.reduce((sum, child) => sum + child.implicitWidth, Math.max(0, shown.length - 1) * spacing);
            }
            visible: children.length > 0
            Layout.alignment: Qt.AlignRight
            Layout.fillWidth: true
            Layout.maximumWidth: Math.ceil(wanted)
            spacing: 8
        }
    }
}
