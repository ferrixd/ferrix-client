import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// One thing to do, in a sheet or a list on a phone. Large enough for a thumb.
Pressable {
    id: item

    property string symbol
    property string detail
    property color color: Theme.text
    property int badge: 0

    Layout.fillWidth: true
    implicitHeight: Math.max(50, Theme.fontSize + (detail ? Theme.small : 0) + 30)
    leftPadding: 14
    rightPadding: 14
    Accessible.role: Accessible.Button
    Accessible.name: detail ? text + ". " + detail : text

    background: Rectangle {
        radius: 10
        color: item.down ? Theme.tint(Theme.text, 0.1) : item.hovered ? Theme.tint(Theme.text, 0.05) : "transparent"
        border.width: item.visualFocus ? 2 : 0
        border.color: Theme.secondary
    }
    contentItem: RowLayout {
        spacing: 14
        opacity: item.enabled ? 1 : 0.5
        Icon { visible: item.symbol !== ""; name: item.symbol; size: 20; color: item.color === Theme.text ? Theme.muted : item.color }
        ColumnLayout {
            spacing: 1
            Label {
                Layout.fillWidth: true
                text: item.text
                color: item.color
                elide: Text.ElideRight
                wrapMode: Text.NoWrap
            }
            Label {
                visible: item.detail !== ""
                Layout.fillWidth: true
                text: item.detail
                color: Theme.muted
                font.pixelSize: Theme.small
                elide: Text.ElideRight
                wrapMode: Text.NoWrap
            }
        }
        Badge { count: item.badge; loud: true }
    }
}
