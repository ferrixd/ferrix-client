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
        { key: "chats", symbol: "chat", text: qsTr("Chats"), count: Ferrix.overview.mentions },
        { key: "servers", symbol: "grid", text: qsTr("Servers"), count: 0 },
        { key: "calls", symbol: "phone", text: qsTr("Calls"), count: Phone.calls.ringing.length },
        { key: "me", symbol: "person", text: qsTr("Profile"), count: 0 }
    ]

    implicitHeight: 48 + Theme.small + 8
    color: Theme.surface
    Accessible.role: Accessible.PageTabList

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 6
        anchors.rightMargin: 6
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
                background: null
                contentItem: Item {
                    // Around the icon of the one that is shown.
                    Rectangle {
                        anchors.centerIn: picture
                        width: button.current || button.down ? 60 : 32
                        height: 32
                        radius: 16
                        color: button.current ? Theme.tint(Theme.primary, Theme.dark ? 0.24 : 0.16) : button.down ? Theme.tint(Theme.text, 0.08) : "transparent"
                        border.width: button.visualFocus ? 2 : 0
                        border.color: Theme.secondary
                        Behavior on width { NumberAnimation { duration: Theme.duration; easing.type: Easing.OutCubic } }
                    }
                    Item {
                        id: picture
                        anchors.horizontalCenter: parent.horizontalCenter
                        y: 10
                        width: 24
                        height: 24
                        Icon { anchors.centerIn: parent; name: button.modelData.symbol; size: 22; color: button.current ? Theme.primary : Theme.muted }
                        Badge { x: 15; y: -6; count: button.modelData.count; loud: true }
                    }
                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.top: picture.bottom
                        anchors.topMargin: 6
                        text: button.text
                        color: button.current ? Theme.text : Theme.muted
                        font.pixelSize: Theme.small
                        font.weight: button.current ? Font.Bold : Font.Medium
                    }
                }
            }
        }
    }
}
