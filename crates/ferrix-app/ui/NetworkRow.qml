import QtQuick
import QtQuick.Layouts
import "."

// A network in a list on a phone.
Pressable {
    id: row

    property var network: ({})

    Layout.fillWidth: true
    implicitHeight: Math.max(64, texts.implicitHeight + 22)
    leftPadding: 10
    rightPadding: 14
    text: network.name || ""
    Accessible.role: Accessible.ListItem
    Accessible.name: text + ", " + Ferrix.phase(network.phase)
    Accessible.selected: network.current === true

    background: Rectangle {
        radius: 14
        color: row.down ? Theme.tint(Theme.text, 0.1) : "transparent"
        border.width: row.visualFocus ? 2 : 0
        border.color: Theme.secondary
    }
    contentItem: RowLayout {
        spacing: 12
        Rectangle {
            implicitWidth: 44
            implicitHeight: 44
            radius: 14
            color: Theme.raised
            border.width: row.network.current ? 2 : 0
            border.color: Theme.primary
            NetworkFace { anchors.centerIn: parent; network: row.network }
        }
        ColumnLayout {
            id: texts
            spacing: 2
            Label { Layout.fillWidth: true; text: row.text; font.weight: Font.DemiBold; elide: Text.ElideRight; wrapMode: Text.NoWrap }
            Label { Layout.fillWidth: true; text: Ferrix.phase(row.network.phase); color: Ferrix.phaseColor(row.network.phase); font.pixelSize: Theme.small; elide: Text.ElideRight; wrapMode: Text.NoWrap }
        }
        Badge { count: row.network.mentions || 0; loud: true }
        Icon { visible: row.network.current === true; name: "check"; size: 18; color: Theme.primary }
    }
}
