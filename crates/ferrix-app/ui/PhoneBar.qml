import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// The main views of Ferrix on a phone, at the lower edge.
Rectangle {
    id: bar

    property string tab: "chats"
    signal chosen(string tab)

    readonly property var tabs: [
        { key: "chats", symbol: "hash", text: qsTr("Chats"), count: Ferrix.overview.mentions },
        { key: "servers", symbol: "grid", text: qsTr("Servers"), count: 0 },
        { key: "calls", symbol: "phone", text: qsTr("Calls"), count: Phone.calls.ringing.length },
        { key: "me", symbol: "people", text: qsTr("Profile"), count: 0 }
    ]

    implicitHeight: 58
    color: Theme.background
    Accessible.role: Accessible.PageTabList

    Rectangle { width: parent.width; height: 1; color: Theme.border; opacity: 0.6 }
    RowLayout {
        anchors.fill: parent
        spacing: 0
        Repeater {
            model: bar.tabs
            Pressable {
                id: button
                required property var modelData
                readonly property bool current: bar.tab === modelData.key
                Layout.fillWidth: true
                Layout.preferredWidth: 1
                Layout.fillHeight: true
                text: modelData.text
                Accessible.role: Accessible.PageTab
                Accessible.name: modelData.count > 0 ? text + ", " + modelData.count : text
                Accessible.selected: current
                onClicked: bar.chosen(modelData.key)
                background: Rectangle {
                    anchors.fill: parent
                    anchors.margins: 4
                    radius: 12
                    color: button.down ? Theme.tint(Theme.text, 0.08) : "transparent"
                    border.width: button.visualFocus ? 2 : 0
                    border.color: Theme.secondary
                }
                contentItem: Column {
                    spacing: 2
                    topPadding: 4
                    Item {
                        anchors.horizontalCenter: parent.horizontalCenter
                        width: 30
                        height: 24
                        Icon { anchors.centerIn: parent; name: button.modelData.symbol; size: 22; color: button.current ? Theme.primary : Theme.muted }
                        Badge { x: 20; y: -4; count: button.modelData.count; loud: true }
                    }
                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: button.text
                        color: button.current ? Theme.text : Theme.muted
                        font.pixelSize: Theme.small
                        font.weight: button.current ? Font.DemiBold : Font.Normal
                    }
                }
            }
        }
    }
}
