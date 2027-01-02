import QtQuick
import "."

// How many messages are unread; louder when somebody was named.
Rectangle {
    property int count
    property bool loud: false

    visible: count > 0
    implicitWidth: Math.max(implicitHeight, label.implicitWidth + 10)
    implicitHeight: label.implicitHeight + 4
    radius: height / 2
    color: loud ? Theme.primary : Theme.tint(Theme.text, 0.1)

    Text {
        id: label
        anchors.centerIn: parent
        text: parent.count > 99 ? "99+" : parent.count
        color: parent.loud ? Theme.primaryText : Theme.text
        font.pixelSize: Theme.small
        font.weight: Font.Bold
    }
}
