import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// A switch with an explanation. `changed` comes only from the person.
AbstractButton {
    id: toggle

    property string hint

    checkable: true
    opacity: enabled ? 1 : 0.5
    Layout.fillWidth: true
    implicitHeight: content.implicitHeight + 12
    Accessible.role: Accessible.CheckBox
    Accessible.name: text
    Accessible.description: hint
    Accessible.checked: checked

    background: Rectangle {
        radius: 8
        color: "transparent"
        border.width: toggle.visualFocus ? 2 : 0
        border.color: Theme.secondary
    }
    contentItem: RowLayout {
        id: content
        spacing: 12
        ColumnLayout {
            spacing: 2
            Label { text: toggle.text; Layout.fillWidth: true }
            Label {
                visible: text !== ""
                text: toggle.hint
                color: Theme.muted
                font.pixelSize: Theme.small
                Layout.fillWidth: true
            }
        }
        Rectangle {
            implicitWidth: 42
            implicitHeight: 24
            radius: 12
            color: toggle.checked ? Theme.primary : Theme.raised
            border.width: toggle.checked ? 0 : 1
            border.color: Theme.muted
            Rectangle {
                width: 16
                height: 16
                radius: 8
                y: 4
                x: toggle.checked ? 22 : 4
                color: toggle.checked ? Theme.primaryText : Theme.muted
                Behavior on x { NumberAnimation { duration: Theme.duration } }
            }
        }
    }
}
