import QtQuick
import QtQuick.Controls
import "."

// Every emoji, to choose one. What is in it is only made when it opens.
Popup {
    id: menu

    signal chosen(string emoji)

    padding: 8
    focus: true
    // Never outside of the window.
    margins: 8
    width: Math.min(340, parent && parent.Window.window ? parent.Window.window.width - 16 : 340)
    height: 330
    background: Rectangle { radius: 10; color: Theme.raised; border.color: Theme.border }
    contentItem: Loader {
        active: menu.visible
        focus: true
        source: "EmojiGrid.qml"
        onLoaded: {
            item.chosen.connect(emoji => {
                menu.chosen(emoji);
                menu.close();
            });
            item.begin();
        }
    }
}
