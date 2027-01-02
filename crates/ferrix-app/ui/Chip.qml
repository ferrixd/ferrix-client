import QtQuick
import QtQuick.Controls
import "."

// A small button that is on or off.
Pressable {
    id: chip

    checkable: false
    leftPadding: Ferrix.touch ? 14 : 10
    rightPadding: leftPadding
    topPadding: Ferrix.touch ? 9 : 4
    bottomPadding: topPadding
    Accessible.role: Accessible.CheckBox
    Accessible.name: text
    Accessible.checked: checked
    background: Rectangle {
        radius: height / 2
        color: chip.checked ? Theme.tint(Theme.secondary, 0.25) : chip.hovered ? Theme.raised : Theme.background
        border.width: chip.visualFocus ? 2 : 1
        border.color: chip.checked || chip.visualFocus ? Theme.secondary : Theme.border
    }
    contentItem: Text {
        text: chip.text
        color: chip.checked ? Theme.text : Theme.muted
        font.pixelSize: Theme.small
        font.weight: Font.DemiBold
    }
}
