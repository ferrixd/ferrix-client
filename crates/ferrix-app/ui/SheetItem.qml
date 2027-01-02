import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// One thing to do, in a sheet or a list on a phone. Large enough for a thumb.
Pressable {
    id: item

    property string symbol
    property string detail
    /// For names that people gave: they stay as they are.
    property bool exact: false
    property color color: Theme.text
    property int badge: 0
    /// Whether it leads on to something else.
    property bool more: false
    /// With the icon on a ground of its color, for the pages of a phone.
    property bool tiled: false
    property color tone: Theme.secondary

    Layout.fillWidth: true
    implicitHeight: Math.max(tiled ? 58 : 52, Theme.fontSize + (detail ? Theme.small : 0) + 32)
    leftPadding: tiled ? 10 : 14
    rightPadding: 14
    Accessible.role: Accessible.Button
    Accessible.name: detail ? text + ". " + detail : text

    background: Rectangle {
        radius: 14
        color: item.down ? Theme.tint(Theme.text, 0.1) : item.hovered ? Theme.tint(Theme.text, 0.05) : "transparent"
        border.width: item.visualFocus ? 2 : 0
        border.color: Theme.secondary
    }
    contentItem: RowLayout {
        spacing: 14
        opacity: item.enabled ? 1 : 0.5
        Rectangle {
            visible: item.symbol !== ""
            implicitWidth: item.tiled ? 38 : 22
            implicitHeight: implicitWidth
            radius: 12
            color: item.tiled ? Theme.tint(item.tone, Theme.dark ? 0.2 : 0.13) : "transparent"
            Icon { anchors.centerIn: parent; name: item.symbol; size: item.tiled ? 19 : 21; color: item.tiled ? item.tone : item.color === Theme.text ? Theme.muted : item.color }
        }
        ColumnLayout {
            spacing: 1
            Label {
                Layout.fillWidth: true
                // On a phone, everything leads on to something.
                text: item.exact ? item.text : item.text.replace(/\s*…$/, "")
                color: item.color
                font.weight: item.tiled ? Font.Medium : Font.Normal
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
        Icon { visible: item.more; name: "right"; size: 13; color: Theme.muted }
    }
}
