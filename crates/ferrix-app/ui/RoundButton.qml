import QtQuick
import "."

// A round button with an icon, for the most important thing in a view.
Pressable {
    id: button

    property string symbol
    property int size: 46
    property color ground: Theme.primary
    property color color: Theme.primaryText
    /// Whether it floats above what is below it.
    property bool raised: false

    implicitWidth: size
    implicitHeight: size
    opacity: enabled ? 1 : 0.5
    scale: down ? 0.93 : 1
    Behavior on scale { NumberAnimation { duration: Theme.duration } }
    Accessible.role: Accessible.Button
    Accessible.name: text

    background: Item {
        Rectangle {
            visible: button.raised
            x: -1
            y: 2
            width: parent.width + 2
            height: parent.height + 1
            radius: height / 2
            color: Qt.rgba(0, 0, 0, Theme.dark ? 0.45 : 0.16)
        }
        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: button.ground
            border.width: button.visualFocus ? 2 : 0
            border.color: Theme.text
        }
    }
    contentItem: Item {
        Icon { anchors.centerIn: parent; name: button.symbol; size: Math.round(button.size * 0.46); color: button.color }
    }
}
