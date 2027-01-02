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
    // The keyboard of a phone holds back the last word while it may still change.
    onPressed: Qt.inputMethod.commit()
    Keys.onReturnPressed: pressable.press()
    Keys.onEnterPressed: pressable.press()
}
