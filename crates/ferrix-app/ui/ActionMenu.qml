import QtQuick
import QtQuick.Controls
import "."

// A menu that looks like the rest.
Menu {
    id: menu

    // Otherwise Escape and the arrows would go to the input field.
    focus: true
    padding: 4
    // Never outside of the window.
    margins: 8
    // The line between parts.
    palette.mid: Theme.border
    // As wide as the longest text in it.
    contentWidth: {
        let widest = 200;
        for (let at = 0; at < count; at++)
            widest = Math.max(widest, itemAt(at)?.implicitWidth ?? 0);
        return Math.ceil(widest);
    }
    delegate: ActionItem {}
    background: Rectangle {
        radius: 10
        color: Theme.raised
        border.color: Theme.border
    }
}
