import QtQuick
import QtQuick.Controls

// Everything that can be pressed. Qt itself only takes the space bar.
AbstractButton {
    id: pressable

    function press() {
        if (checkable)
            toggle();
        clicked();
    }
    Keys.onReturnPressed: pressable.press()
    Keys.onEnterPressed: pressable.press()
}
