import QtQuick
import QtQuick.Layouts
import "."

// Things on a phone that belong together, on a ground of their own.
Rectangle {
    id: card

    default property alias content: inner.data

    Layout.fillWidth: true
    // (Not `visible` of the card itself: what is in it would follow that.)
    readonly property bool empty: inner.implicitHeight === 0
    implicitHeight: empty ? 0 : inner.implicitHeight + 12
    radius: 18
    color: Theme.surface

    ColumnLayout {
        id: inner
        x: 6
        y: 6
        width: parent.width - 12
        spacing: 0
    }
}
