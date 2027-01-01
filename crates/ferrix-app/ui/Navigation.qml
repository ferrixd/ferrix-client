import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// The conversations of the network that is shown.
Rectangle {
    id: navigation

    readonly property var network: Ferrix.network
    signal editRequested
    signal joinRequested
    signal securityRequested
    signal profileRequested
    signal awayRequested
    signal accountRequested
    signal ignoredRequested
    signal channelsRequested
    /// Something was chosen: in a narrow window, the conversation comes up.
    signal chosen

    implicitWidth: 248
    color: Theme.sidebar

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.margins: 12
            Layout.rightMargin: 6
            spacing: 2
            ColumnLayout {
                spacing: 1
                Label {
                    Layout.fillWidth: true
                    text: navigation.network ? navigation.network.name : ""
                    font.pixelSize: Theme.large
                    font.weight: Font.Bold
                    elide: Text.ElideRight
                    wrapMode: Text.NoWrap
                    Accessible.role: Accessible.Heading
                }
                Label {
                    text: navigation.network ? Ferrix.phase(navigation.network.phase) : ""
                    color: navigation.network ? Ferrix.phaseColor(navigation.network.phase) : Theme.muted
                    font.pixelSize: Theme.small
                }
            }
            IconButton {
                symbol: "plus"
                text: qsTr("Join or write to somebody (Ctrl+T)")
                enabled: !!navigation.network && navigation.network.phase === "online"
                onClicked: navigation.joinRequested()
            }
            IconButton {
                symbol: "more"
                text: qsTr("Network")
                onClicked: menu.popup()
                Menu {
                    id: menu
                    MenuItem {
                        readonly property bool on: !!navigation.network && navigation.network.phase !== "offline"
                        text: on ? qsTr("Disconnect") : qsTr("Connect")
                        onTriggered: Ferrix.ask(on ? "disconnect" : "connect", { id: navigation.network.id })
                    }
                    MenuItem {
                        text: qsTr("Find channels…")
                        enabled: !!navigation.network && navigation.network.phase === "online"
                        onTriggered: navigation.channelsRequested()
                    }
                    MenuItem {
                        text: qsTr("Edit network…")
                        onTriggered: navigation.editRequested()
                    }
                    MenuItem {
                        text: qsTr("Security…")
                        onTriggered: navigation.securityRequested()
                    }
                }
            }
        }
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border; opacity: 0.6 }

        ListView {
            id: list
            Layout.fillWidth: true
            Layout.fillHeight: true
            topMargin: 6
            bottomMargin: 6
            clip: true
            model: Ferrix.conversations
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Conversations")
            ScrollBar.vertical: ScrollBar {}

            delegate: Column {
                id: entry
                required property string json
                readonly property var conversation: JSON.parse(json)

                width: ListView.view.width

                Label {
                    visible: entry.conversation.heads && entry.conversation.kind !== "server"
                    leftPadding: 14
                    topPadding: 12
                    bottomPadding: 4
                    text: entry.conversation.kind === "channel" ? qsTr("Channels") : qsTr("Direct messages")
                    color: Theme.muted
                    font.pixelSize: Theme.small
                    font.weight: Font.DemiBold
                }
                AbstractButton {
                    id: button
                    readonly property bool server: entry.conversation.kind === "server"

                    x: 8
                    width: parent.width - 16
                    height: Theme.fontSize + (Theme.modern ? 19 : 11)
                    text: server ? qsTr("Server messages") : entry.conversation.name
                    Accessible.role: Accessible.ListItem
                    Accessible.name: entry.conversation.unread > 0 ? qsTr("%1, unread: %2").arg(text).arg(entry.conversation.unread) : text
                    Accessible.selected: entry.conversation.current
                    onClicked: {
                        Ferrix.open(entry.conversation.id);
                        navigation.chosen();
                    }

                    background: Rectangle {
                        radius: 8
                        color: entry.conversation.current ? Theme.raised : button.hovered ? Theme.tint(Theme.text, 0.06) : "transparent"
                        border.width: button.visualFocus ? 2 : 0
                        border.color: Theme.secondary
                    }
                    leftPadding: 10
                    rightPadding: 8
                    contentItem: RowLayout {
                        spacing: 8
                        Icon {
                            name: button.server ? "more" : entry.conversation.kind === "channel" ? "hash" : "people"
                            size: 15
                            color: Theme.muted
                        }
                        Label {
                            Layout.fillWidth: true
                            text: entry.conversation.kind === "channel" ? button.text.replace(/^#/, "") : entry.conversation.profile && entry.conversation.profile["display-name"] || button.text
                            color: entry.conversation.current || entry.conversation.unread > 0 ? Theme.text : Theme.muted
                            font.weight: entry.conversation.unread > 0 ? Font.Bold : Font.Normal
                            font.italic: entry.conversation.kind === "channel" && !entry.conversation.joined
                            elide: Text.ElideRight
                            wrapMode: Text.NoWrap
                        }
                        Icon {
                            readonly property var active: Phone.active
                            visible: (!!active && active.buffer === entry.conversation.id) || (!!Phone.here && Phone.here.channels.some(call => call.buffer === entry.conversation.id))
                            name: "phone"
                            size: 14
                            color: active && active.buffer === entry.conversation.id ? Theme.ok : Theme.primary
                            Accessible.role: Accessible.StaticText
                            Accessible.name: qsTr("A call goes on")
                        }
                        Icon {
                            visible: entry.conversation.secret === true
                            name: "lock"
                            size: 12
                            color: Theme.muted
                            Accessible.role: Accessible.StaticText
                            Accessible.name: qsTr("Encrypted")
                        }
                        Rectangle {
                            visible: entry.conversation.kind === "direct" && entry.conversation.online === true
                            implicitWidth: 8
                            implicitHeight: 8
                            radius: 4
                            color: entry.conversation.away ? Theme.warning : Theme.ok
                            Accessible.role: Accessible.StaticText
                            Accessible.name: entry.conversation.away ? qsTr("away") : qsTr("online")
                        }
                        Badge {
                            count: entry.conversation.mentions || entry.conversation.unread
                            loud: entry.conversation.mentions > 0 || entry.conversation.kind === "direct"
                        }
                    }
                    TapHandler {
                        acceptedButtons: Qt.RightButton
                        onTapped: if (!button.server) leave.popup()
                    }
                    Menu {
                        id: leave
                        MenuItem {
                            visible: entry.conversation.kind === "direct"
                            height: visible ? implicitHeight : 0
                            text: qsTr("Who is this?")
                            onTriggered: Ferrix.personWanted(entry.conversation.name, null)
                        }
                        MenuItem {
                            text: entry.conversation.kind === "channel" ? qsTr("Leave channel") : qsTr("Close conversation")
                            onTriggered: Ferrix.ask("close", { id: entry.conversation.id })
                        }
                    }
                }
            }
        }

        // Who one is here, and how the way to the server is protected.
        AbstractButton {
            id: profile
            focusPolicy: Qt.TabFocus
            readonly property var security: Ferrix.security(navigation.network)
            readonly property var mineToo: navigation.network && navigation.network.profile || ({})
            readonly property bool away: !!navigation.network && typeof navigation.network.away === "string"

            visible: !!navigation.network
            Layout.fillWidth: true
            Layout.margins: 8
            implicitHeight: 48
            Accessible.role: Accessible.Button
            Accessible.name: navigation.network ? navigation.network.nick + ". " + security.name : ""
            onClicked: mine.popup(0, -mine.height)
            Menu {
                id: mine
                MenuItem { text: qsTr("My profile…"); onTriggered: navigation.profileRequested() }
                MenuItem { text: profile.away ? qsTr("Away: %1").arg(navigation.network.away) : qsTr("Away…"); onTriggered: navigation.awayRequested() }
                MenuItem { text: qsTr("Account and devices…"); onTriggered: navigation.accountRequested() }
                MenuItem { text: qsTr("Ignored people…"); onTriggered: navigation.ignoredRequested() }
                MenuItem { text: qsTr("Security…"); onTriggered: navigation.securityRequested() }
            }

            background: Rectangle {
                radius: 10
                color: profile.hovered ? Theme.raised : Theme.surface
                border.width: profile.visualFocus ? 2 : 0
                border.color: Theme.secondary
            }
            leftPadding: 10
            rightPadding: 12
            contentItem: RowLayout {
                spacing: 8
                ColumnLayout {
                    spacing: 0
                    Label {
                        Layout.fillWidth: true
                        text: profile.mineToo["display-name"] || (navigation.network ? navigation.network.nick : "")
                        font.weight: Font.DemiBold
                        elide: Text.ElideRight
                        wrapMode: Text.NoWrap
                    }
                    Label {
                        Layout.fillWidth: true
                        text: profile.away ? qsTr("Away") : profile.mineToo.status ? profile.mineToo.status : Ferrix.account(navigation.network) ? qsTr("Account %1").arg(Ferrix.account(navigation.network)) : qsTr("Guest")
                        color: Theme.muted
                        font.pixelSize: Theme.small
                        elide: Text.ElideRight
                        wrapMode: Text.NoWrap
                    }
                }
                Label {
                    text: profile.security.short
                    color: profile.security.color
                    font.pixelSize: Theme.small
                    font.weight: Font.DemiBold
                }
                Icon { name: profile.security.icon; color: profile.security.color; size: 18 }
            }
        }
    }
}
