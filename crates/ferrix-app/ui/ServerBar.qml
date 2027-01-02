import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// All networks, one below the other.
Rectangle {
    id: bar

    signal addRequested
    signal settingsRequested
    signal inboxRequested
    signal lockRequested
    property bool inbox: false

    implicitWidth: 64
    color: Theme.background

    ColumnLayout {
        anchors.fill: parent
        anchors.topMargin: 10
        anchors.bottomMargin: 10
        spacing: 8

        Item {
            Layout.alignment: Qt.AlignHCenter
            implicitWidth: 40
            implicitHeight: 40
            IconButton {
                anchors.centerIn: parent
                symbol: "inbox"
                size: 22
                text: Shortcuts.hint(qsTr("Inbox: unread, mentions, bookmarks"), "inbox")
                checked: bar.inbox
                onClicked: bar.inboxRequested()
            }
            Badge {
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.margins: -3
                count: Ferrix.overview.mentions
                loud: true
            }
        }
        ListView {
            id: list
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 8
            clip: true
            model: Ferrix.networks
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Networks")

            delegate: Pressable {
                id: item
                required property string json
                readonly property var network: JSON.parse(json)

                width: ListView.view.width
                height: 48
                text: network.name
                Accessible.role: Accessible.ListItem
                Accessible.name: network.name + ", " + Ferrix.phase(network.phase)
                ToolTip.visible: hovered
                ToolTip.delay: 400
                ToolTip.text: network.name + " – " + Ferrix.phase(network.phase)
                onClicked: Ferrix.ask("show-network", { id: network.id })

                background: Rectangle {
                    x: 0
                    y: 10
                    width: 4
                    height: 28
                    radius: 2
                    visible: item.network.current
                    color: Theme.primary
                }
                contentItem: Item {
                    Rectangle {
                        anchors.centerIn: parent
                        width: 44
                        height: 44
                        radius: item.network.current || item.hovered ? 14 : 22
                        color: item.network.current ? Theme.raised : Theme.surface
                        border.width: item.visualFocus ? 2 : 0
                        border.color: Theme.secondary
                        Behavior on radius { NumberAnimation { duration: Theme.duration } }
                        Image {
                            id: face
                            readonly property string address: item.network.icon || ""
                            readonly property bool allowed: address !== "" && Ferrix.mayLoad(address, item.network)
                            readonly property var loaded: allowed ? Ferrix.picture("face", address) : null
                            function load() {
                                if (allowed && !loaded)
                                    Ferrix.fetch("face", address, item.network);
                            }
                            onAllowedChanged: load()
                            Component.onCompleted: load()
                            anchors.centerIn: parent
                            width: 34
                            height: 34
                            mipmap: true
                            visible: !!loaded && !!loaded.source
                            source: visible ? loaded.source : ""
                        }
                        Text {
                            visible: !face.visible
                            anchors.centerIn: parent
                            text: Array.from(item.network.name).slice(0, 2).join("").toUpperCase()
                            color: Theme.text
                            font.pixelSize: 15
                            font.weight: Font.Bold
                        }
                        Rectangle {
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            width: 13
                            height: 13
                            radius: 7
                            color: Ferrix.phaseColor(item.network.phase)
                            border.width: 2
                            border.color: Theme.background
                        }
                        Badge {
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: -4
                            count: item.network.mentions
                            loud: true
                        }
                    }
                }
            }
            footer: Item {
                width: list.width
                height: 52
                IconButton {
                    anchors.centerIn: parent
                    symbol: "plus"
                    text: Shortcuts.hint(qsTr("Add a network"), "add-network")
                    onClicked: bar.addRequested()
                }
            }
        }
        IconButton {
            Layout.alignment: Qt.AlignHCenter
            visible: Ferrix.overview.protected === true
            symbol: "lock"
            text: Shortcuts.hint(qsTr("Lock Ferrix"), "lock")
            onClicked: bar.lockRequested()
        }
        IconButton {
            Layout.alignment: Qt.AlignHCenter
            symbol: "gear"
            text: Shortcuts.hint(qsTr("Settings"), "settings")
            onClicked: bar.settingsRequested()
        }
    }
}
