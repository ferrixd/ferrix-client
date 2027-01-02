import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// The upper edge of what comes from below on a phone. Pushed down far enough,
// it closes `sheet`, which has a `pushed`.
Item {
    id: handle

    required property var sheet
    property string title
    property bool closes: true

    Layout.fillWidth: true
    implicitHeight: title ? label.implicitHeight + 36 : 22

    Rectangle { visible: handle.closes; anchors.horizontalCenter: parent.horizontalCenter; y: 9; width: 36; height: 4; radius: 2; color: Theme.muted; opacity: 0.5 }
    Label {
        id: label
        visible: text !== ""
        x: 14
        y: 24
        width: parent.width - 28
        text: handle.title
        font.pixelSize: Theme.large
        font.weight: Font.Bold
        elide: Text.ElideRight
        wrapMode: Text.NoWrap
        Accessible.role: Accessible.Heading
    }
    DragHandler {
        enabled: handle.closes
        target: null
        xAxis.enabled: false
        // The handle moves with the finger: only the place on the screen counts.
        readonly property real way: centroid.scenePosition.y - centroid.scenePressPosition.y
        onWayChanged: if (active) handle.sheet.pushed = Math.max(0, way)
        onActiveChanged: {
            if (active)
                return;
            if (handle.sheet.pushed > 90)
                handle.sheet.close();
            else
                handle.sheet.pushed = 0;
        }
    }
}
