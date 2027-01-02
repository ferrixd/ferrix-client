import QtQuick
import "."

// A number on a line, to drag or to change with the arrows.
Item {
    id: level

    property string label
    property real value
    property real least: 0
    property real most: 100
    property real step: 5
    /// What is there now, drawn behind it, or below 0.
    property real now: -1
    property string shown: Math.round(held ? draft : value) + " %"
    property alias held: area.pressed
    property real draft: 0
    signal chosen(real value)

    readonly property real place: ((held ? draft : value) - least) / (most - least)

    implicitHeight: 28
    implicitWidth: 200
    activeFocusOnTab: true
    Accessible.role: Accessible.Slider
    Accessible.name: label + ": " + shown
    Accessible.onIncreaseAction: choose(value + step)
    Accessible.onDecreaseAction: choose(value - step)
    Keys.onRightPressed: choose(value + step)
    Keys.onUpPressed: choose(value + step)
    Keys.onLeftPressed: choose(value - step)
    Keys.onDownPressed: choose(value - step)

    function choose(wanted) {
        const fitting = Math.max(least, Math.min(most, Math.round(wanted / step) * step));
        if (fitting !== value)
            chosen(fitting);
    }

    Rectangle {
        id: line
        anchors.left: parent.left
        anchors.right: number.left
        anchors.leftMargin: 9
        anchors.rightMargin: 19
        anchors.verticalCenter: parent.verticalCenter
        height: 6
        radius: 3
        color: Theme.border
        Rectangle {
            height: parent.height
            radius: 3
            width: parent.width * Math.max(0, Math.min(1, level.now >= 0 ? level.now : level.place))
            color: level.now < 0 ? Theme.primary : level.now >= level.place ? Theme.ok : Theme.muted
        }
    }
    Rectangle {
        width: 18
        height: 18
        radius: 9
        x: line.x + line.width * level.place - 9
        anchors.verticalCenter: parent.verticalCenter
        color: Theme.text
        border.width: level.activeFocus ? 3 : 0
        border.color: Theme.secondary
    }
    MouseArea {
        id: area
        anchors.fill: line
        anchors.margins: -11
        preventStealing: true
        cursorShape: Qt.PointingHandCursor
        function at(x) { return level.least + Math.max(0, Math.min(1, (x - 11) / line.width)) * (level.most - level.least); }
        onPressed: mouse => level.draft = at(mouse.x)
        onPositionChanged: mouse => level.draft = at(mouse.x)
        onReleased: level.choose(level.draft)
    }
    Label {
        id: number
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        width: 48
        horizontalAlignment: Text.AlignRight
        text: level.shown
        font.pixelSize: Theme.small
        color: Theme.muted
        wrapMode: Text.NoWrap
    }
}
