import QtQuick
import "."

// The line between two parts of the window, to make one of them wider.
Item {
    id: divider

    /// How wide the part is, and what it may be.
    property int value
    property int least: 180
    property int most: 480
    /// 1 if the part is on the left, -1 if it is on the right.
    property int direction: 1
    property int usual: 248

    signal moved(int value)
    signal released(int value)

    implicitWidth: 6
    activeFocusOnTab: true
    Accessible.role: Accessible.Separator
    Accessible.name: qsTr("Width of the list")
    z: 3

    function fit(value) {
        return Math.round(Math.max(least, Math.min(most, value)));
    }
    Keys.onPressed: event => {
        const step = event.key === Qt.Key_Right ? 16 : event.key === Qt.Key_Left ? -16 : 0;
        if (!step)
            return;
        divider.released(fit(value + step * direction));
        event.accepted = true;
    }

    Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        width: 2
        height: parent.height
        color: divider.activeFocus || area.containsMouse || area.pressed ? Theme.secondary : "transparent"
    }
    MouseArea {
        id: area
        property real from: 0
        property int before: 0
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.SplitHCursor
        preventStealing: true
        onPressed: mouse => {
            from = mapToItem(null, mouse.x, 0).x;
            before = divider.value;
        }
        onPositionChanged: mouse => {
            if (pressed)
                divider.moved(divider.fit(before + (mapToItem(null, mouse.x, 0).x - from) * divider.direction));
        }
        onReleased: divider.released(divider.value)
        onDoubleClicked: divider.released(divider.usual)
    }
}
