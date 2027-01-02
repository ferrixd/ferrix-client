import QtQuick
import QtQuick.Controls
import "."

// A button with only an icon. `text` is read out, and shown as a hint.
Pressable {
    id: button

    property string symbol
    property color color: Theme.muted
    property int size: 20

    implicitWidth: size + (Ferrix.touch ? 24 : 16)
    implicitHeight: implicitWidth
    focusPolicy: Qt.TabFocus
    Accessible.role: Accessible.Button
    Accessible.name: text
    ToolTip.visible: !Ferrix.touch && (hovered || visualFocus) && text !== ""
    ToolTip.delay: 600
    ToolTip.text: text

    background: Rectangle {
        radius: Ferrix.touch ? height / 2 : 8
        color: button.down || button.checked ? Theme.raised : button.hovered ? Theme.tint(Theme.text, 0.08) : "transparent"
        border.width: button.visualFocus ? 2 : 0
        border.color: Theme.secondary
    }
    contentItem: Item {
        Icon {
            anchors.centerIn: parent
            name: button.symbol
            size: button.size
            color: button.enabled ? (button.hovered || button.checked ? Theme.text : button.color) : Theme.border
        }
    }
}
