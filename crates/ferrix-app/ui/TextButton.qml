import QtQuick
import QtQuick.Controls
import "."

// A button with a text. `kind` is `primary`, `danger` or `plain`.
Pressable {
    id: button

    property string kind: "plain"
    readonly property color base: kind === "primary" ? Theme.primary : kind === "danger" ? Theme.error : Theme.raised

    implicitWidth: Math.max(88, label.implicitWidth + 32)
    implicitHeight: label.implicitHeight + (Ferrix.touch ? 26 : 18)
    opacity: enabled ? 1 : 0.5
    Accessible.role: Accessible.Button
    Accessible.name: text

    background: Rectangle {
        radius: Ferrix.touch ? height / 2 : 8
        color: button.kind === "danger" ? "transparent" : button.base
        border.width: button.visualFocus ? 2 : button.kind === "danger" ? 1 : 0
        border.color: button.visualFocus ? Theme.secondary : button.base
        Rectangle {
            anchors.fill: parent
            radius: parent.radius
            color: Theme.text
            opacity: button.down ? 0.16 : button.hovered ? 0.08 : 0
        }
    }
    contentItem: Text {
        id: label
        text: button.text
        color: button.kind === "primary" ? Theme.primaryText : button.kind === "danger" ? Theme.error : Theme.text
        font.pixelSize: Theme.fontSize
        font.weight: Font.DemiBold
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
