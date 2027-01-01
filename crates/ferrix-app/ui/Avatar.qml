import QtQuick
import "."

// The first letter of a name in its color.
Rectangle {
    property string name
    property int colorIndex: 0
    /// The color somebody has chosen, or nothing.
    property string accent
    readonly property color tone: accent || Theme.nameColor(colorIndex)

    implicitWidth: 38
    implicitHeight: width
    radius: width * 0.32
    color: accent ? tone : Theme.tint(tone, Theme.dark ? 0.2 : 0.16)
    Accessible.ignored: true

    Text {
        anchors.centerIn: parent
        // By code points, so that an emoji stays whole.
        text: (Array.from(parent.name.replace(/^[^\p{L}\p{N}]+/u, "") || parent.name)[0] || "?").toUpperCase()
        // On a color that somebody chose, whatever can be read there.
        color: !parent.accent ? parent.tone : 0.299 * parent.tone.r + 0.587 * parent.tone.g + 0.114 * parent.tone.b > 0.55 ? "#101216" : "#FFFFFF"
        font.pixelSize: parent.width * 0.45
        font.weight: Font.Bold
    }
}
