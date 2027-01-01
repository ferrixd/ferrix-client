import QtQuick
import "."

// The first letter of a name in its color.
Rectangle {
    property string name
    property int colorIndex: 0

    implicitWidth: 38
    implicitHeight: width
    radius: width * 0.32
    color: Theme.tint(Theme.nameColor(colorIndex), Theme.dark ? 0.2 : 0.16)
    Accessible.ignored: true

    Text {
        anchors.centerIn: parent
        // By code points, so that an emoji stays whole.
        text: (Array.from(parent.name.replace(/^[^\p{L}\p{N}]+/u, "") || parent.name)[0] || "?").toUpperCase()
        color: Theme.nameColor(parent.colorIndex)
        font.pixelSize: parent.width * 0.45
        font.weight: Font.Bold
    }
}
