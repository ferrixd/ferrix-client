import QtQuick
import QtQuick.Controls
import "."

MenuItem {
    id: item

    font.pixelSize: Theme.fontSize
    implicitHeight: Ferrix.touch ? 44 : 32
    opacity: enabled ? 1 : 0.5
    background: Rectangle {
        radius: 7
        color: item.highlighted || item.down ? Theme.tint(Theme.text, 0.08) : "transparent"
    }
}
