import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// A message that was found, and where.
AbstractButton {
    id: item

    required property string json
    readonly property var hit: JSON.parse(json)
    /// Whether the bookmark can be taken away here.
    property bool removable: false

    width: ListView.view ? ListView.view.width : 0
    implicitHeight: texts.implicitHeight + 16
    Accessible.name: hit.nick + ": " + hit.text
    background: Rectangle {
        color: item.hovered || item.visualFocus ? Theme.raised : "transparent"
    }
    padding: 8
    leftPadding: 14
    contentItem: ColumnLayout {
        id: texts
        spacing: 2
        RowLayout {
            Label { text: item.hit.nick; color: Theme.nameColor(item.hit.color); font.weight: Font.DemiBold }
            Label {
                Layout.fillWidth: true
                text: item.hit.name + (Ferrix.overview.networks > 1 ? " · " + item.hit.network : "") + " · " + Ferrix.day(item.hit.time) + ", " + Ferrix.time(item.hit.time)
                color: Theme.muted
                font.pixelSize: Theme.small
                elide: Text.ElideRight
                wrapMode: Text.NoWrap
            }
            Icon {
                visible: !!item.hit.bookmark && !item.removable
                name: "bookmark"
                size: 13
                color: Theme.secondary
                Accessible.role: Accessible.StaticText
                Accessible.name: qsTr("Bookmark")
            }
            IconButton {
                visible: item.removable
                symbol: "close"
                size: 12
                text: qsTr("Remove the bookmark")
                onClicked: Ferrix.bookmark(item.hit.conversation, item.hit.id, false, null)
            }
        }
        Label { Layout.fillWidth: true; text: item.hit.text; maximumLineCount: 3; elide: Text.ElideRight }
        Label {
            visible: !!item.hit.bookmark && !!item.hit.bookmark.remind
            text: visible ? qsTr("Reminder: %1").arg(Ferrix.dayTime(item.hit.bookmark.remind)) : ""
            color: Theme.secondary
            font.pixelSize: Theme.small
        }
    }
}
