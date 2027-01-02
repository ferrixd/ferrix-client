import QtQuick
import QtQuick.Controls
import "."

// A few reactions to choose from.
Popup {
    id: menu

    signal chosen(string emoji)
    readonly property var all: ["👍", "👎", "❤️", "😂", "😮", "😢", "🎉", "🚀", "👀", "✅", "❌", "🙏", "🔥", "💯", "🤔", "👋"]

    padding: 6
    focus: true
    onOpened: emojis.itemAt(0).forceActiveFocus(Qt.TabFocusReason)
    background: Rectangle { radius: 10; color: Theme.raised; border.color: Theme.border }
    contentItem: Grid {
        columns: 8
        Repeater {
            id: emojis
            model: menu.all
            Pressable {
                id: button
                required property string modelData
                required property int index
                Keys.onPressed: event => {
                    const step = ({ [Qt.Key_Left]: -1, [Qt.Key_Right]: 1, [Qt.Key_Up]: -8, [Qt.Key_Down]: 8 })[event.key];
                    if (!step)
                        return;
                    const next = emojis.itemAt(index + step);
                    if (next)
                        next.forceActiveFocus(Qt.TabFocusReason);
                    event.accepted = true;
                }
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
