import QtQuick
import QtQuick.Controls
import "."

// A few reactions to choose from.
Popup {
    id: menu

    signal chosen(string emoji)
    readonly property var all: ["👍", "👎", "❤️", "😂", "😮", "😢", "🎉", "🚀", "👀", "✅", "❌", "🙏", "🔥", "💯", "🤔", "👋"]

    padding: 6
    background: Rectangle { radius: 10; color: Theme.raised; border.color: Theme.border }
    contentItem: Grid {
        columns: 8
        Repeater {
            model: menu.all
            AbstractButton {
                id: button
                required property string modelData
                width: 34
                height: 34
                Accessible.name: modelData
                background: Rectangle {
                    radius: 8
                    color: button.hovered || button.visualFocus ? Theme.tint(Theme.text, 0.12) : "transparent"
                }
                contentItem: Text {
                    text: button.modelData
                    color: Theme.text
                    font.family: Theme.emoji
                    font.pixelSize: 20
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }
                onClicked: {
                    menu.chosen(modelData);
                    menu.close();
                }
            }
        }
    }
}
