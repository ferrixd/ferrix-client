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
    signal diagnosisRequested
    signal profileRequested
    signal awayRequested
    signal accountRequested
    signal ignoredRequested
    signal channelsRequested
    signal folderRequested(var conversation)
    signal staffRequested
    /// Whether the administration is open.
    property bool staff: false
    /// On a phone, what is below has a view of its own.
    property bool phone: false
    /// Something was chosen: in a narrow window, the conversation comes up.
    signal chosen

    implicitWidth: 248
    color: Theme.sidebar

    function partName(part) {
        switch (part.head) {
        case "favorites": return qsTr("Favorites");
        case "folder": return part.name;
        case "channels": return qsTr("Channels");
        case "direct": return qsTr("Direct messages");
        case "archive": return qsTr("Archive");
        default: return "";
        }
    }

    // What can be done with a conversation.
    ActionMenu {
        id: place
        property var conversation: ({})
        property var folders: []

        function begin(what) {
            conversation = what;
            folders = [...new Set(Ferrix.everywhere().map(c => c.folder).filter(f => f))].sort();
            popup();
        }
        function put(what) {
            Ferrix.arrange(conversation.id, what);
        }
        ActionItem {
            text: place.conversation.favorite ? qsTr("Not a favorite any more") : qsTr("Favorite")
            onTriggered: place.put({ favorite: !place.conversation.favorite, archived: false })
        }
        ActionMenu {
            id: folderMenu
            title: qsTr("Folder")
            Instantiator {
                model: place.folders
                delegate: ActionItem {
                    required property string modelData
                    text: modelData
                    checkable: true
                    checked: place.conversation.folder === modelData
                    onTriggered: place.put({ folder: modelData, favorite: false, archived: false })
                }
                onObjectAdded: (index, item) => folderMenu.insertItem(index, item)
                onObjectRemoved: (index, item) => folderMenu.removeItem(item)
            }
            ActionItem { text: qsTr("New folder…"); onTriggered: navigation.folderRequested(place.conversation) }
            ActionItem { text: qsTr("No folder"); enabled: !!place.conversation.folder; onTriggered: place.put({ folder: "" }) }
        }
        ActionMenu {
            id: silence
            title: place.conversation.muted ? (place.conversation.mutedUntil ? qsTr("Silent until %1").arg(Ferrix.dayTime(place.conversation.mutedUntil)) : qsTr("Silent")) : qsTr("Silence")
            ActionItem { text: qsTr("Not silent any more"); enabled: place.conversation.muted === true; onTriggered: place.put({ mute: 0 }) }
            ActionItem { text: qsTr("For an hour"); onTriggered: place.put({ mute: 60 }) }
            ActionItem { text: qsTr("For 8 hours"); onTriggered: place.put({ mute: 480 }) }
            ActionItem { text: qsTr("For a day"); onTriggered: place.put({ mute: 1440 }) }
            ActionItem { text: qsTr("For a week"); onTriggered: place.put({ mute: 10080 }) }
            ActionItem { text: qsTr("For good"); onTriggered: place.put({ mute: -1 }) }
        }
        ActionItem {
            // The others tell about every message anyway.
            visible: place.conversation.kind === "channel"
            height: visible ? implicitHeight : 0
            text: qsTr("Notify of every message")
            checkable: true
            checked: place.conversation.every === true
            onTriggered: place.put({ every: !place.conversation.every })
        }
        ActionItem {
            text: place.conversation.archived ? qsTr("Out of the archive") : qsTr("Into the archive")
            onTriggered: place.put({ archived: !place.conversation.archived })
        }
        MenuSeparator {}
        ActionItem {
            visible: place.conversation.kind === "direct"
            height: visible ? implicitHeight : 0
            text: qsTr("Who is this?")
            onTriggered: Ferrix.personWanted(place.conversation.name, null)
        }
        ActionItem {
            text: place.conversation.kind === "channel" ? qsTr("Leave channel") : qsTr("Close conversation")
            onTriggered: Ferrix.ask("close", { id: place.conversation.id })
        }
    }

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
                text: Shortcuts.hint(qsTr("Join or write to somebody"), "join")
                enabled: !!navigation.network && navigation.network.phase === "online"
                onClicked: navigation.joinRequested()
            }
            IconButton {
                symbol: "more"
                text: qsTr("Network")
                onClicked: menu.popup()
                ActionMenu {
                    id: menu
                    ActionItem {
                        readonly property bool on: !!navigation.network && navigation.network.phase !== "offline"
                        text: on ? qsTr("Disconnect") : qsTr("Connect")
                        onTriggered: Ferrix.ask(on ? "disconnect" : "connect", { id: navigation.network.id })
                    }
                    ActionItem {
                        text: qsTr("Find channels…")
                        enabled: !!navigation.network && navigation.network.phase === "online"
                        onTriggered: navigation.channelsRequested()
                    }
                    ActionItem {
                        text: qsTr("Edit network…")
                        onTriggered: navigation.editRequested()
                    }
                    ActionItem {
                        text: qsTr("Security…")
                        onTriggered: navigation.securityRequested()
                    }
                    ActionItem {
                        text: qsTr("Check the connection…")
                        onTriggered: navigation.diagnosisRequested()
                    }
                    ActionItem {
                        text: navigation.network && navigation.network.staff ? qsTr("Administration") : qsTr("Log in as a server operator…")
                        enabled: !!navigation.network && navigation.network.phase === "online"
                        onTriggered: navigation.staffRequested()
                    }
                }
            }
        }
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border; opacity: 0.6 }
        Pressable {
            id: staffButton
            visible: !!navigation.network && navigation.network.staff === true
            Layout.fillWidth: true
            Layout.margins: 8
            Layout.bottomMargin: 0
            implicitHeight: Theme.fontSize + 22
            leftPadding: 10
            text: qsTr("Administration")
            Accessible.name: text
            onClicked: navigation.staffRequested()
            background: Rectangle {
                radius: 8
                color: Theme.tint(Theme.warning, navigation.staff ? 0.22 : staffButton.hovered ? 0.16 : 0.08)
                border.width: staffButton.visualFocus ? 2 : 1
                border.color: staffButton.visualFocus ? Theme.secondary : Theme.tint(Theme.warning, 0.5)
            }
            contentItem: RowLayout {
                spacing: 8
                Icon { name: "shield"; size: 16; color: Theme.warning }
                Label { Layout.fillWidth: true; text: staffButton.text; font.weight: Font.DemiBold }
            }
        }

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

                // The name of a part of the list, which opens and closes it.
                Pressable {
                    id: head
                    visible: !!entry.conversation.head
                    x: 8
                    width: parent.width - 16
                    topPadding: 11
                    bottomPadding: 3
                    leftPadding: 6
                    rightPadding: 8
                    text: navigation.partName(entry.conversation)
                    Accessible.name: entry.conversation.closed ? qsTr("%1, closed").arg(text) : text
                    onClicked: Ferrix.ask("turn", { group: entry.conversation.key })
                    background: Rectangle {
                        y: 7
                        height: parent.height - 7
                        radius: 6
                        color: "transparent"
                        border.width: head.visualFocus ? 2 : 0
                        border.color: Theme.secondary
                    }
                    contentItem: RowLayout {
                        spacing: 6
                        Icon { name: entry.conversation.closed ? "right" : "down"; size: 10; color: head.hovered ? Theme.text : Theme.muted }
                        Label {
                            Layout.fillWidth: true
                            text: head.text
                            color: head.hovered ? Theme.text : Theme.muted
                            font.pixelSize: Theme.small
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                            wrapMode: Text.NoWrap
                        }
                        Badge {
                            visible: entry.conversation.closed === true && count > 0
                            count: entry.conversation.mentions || entry.conversation.unread || 0
                            loud: entry.conversation.mentions > 0
                        }
                    }
                }
                Pressable {
                    id: button
                    visible: !entry.conversation.head
                    readonly property bool server: entry.conversation.kind === "server"

                    x: 8
                    width: parent.width - 16
                    height: Theme.fontSize + (Ferrix.touch ? 31 : Theme.modern ? 19 : 11)
                    text: server ? qsTr("Server messages") : entry.conversation.name || ""
                    Accessible.role: Accessible.ListItem
                    Accessible.name: entry.conversation.unread > 0 ? qsTr("%1, unread: %2").arg(text).arg(entry.conversation.unread) : text
                    Accessible.selected: entry.conversation.current === true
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
                            color: entry.conversation.current || (entry.conversation.unread > 0 && !entry.conversation.muted) ? Theme.text : Theme.muted
                            font.weight: entry.conversation.unread > 0 && !entry.conversation.muted ? Font.Bold : Font.Normal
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
                            visible: entry.conversation.muted === true
                            name: "silent"
                            size: 14
                            color: Theme.muted
                            Accessible.role: Accessible.StaticText
                            Accessible.name: qsTr("Silent")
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
                            count: entry.conversation.mentions || entry.conversation.unread || 0
                            loud: !entry.conversation.muted && (entry.conversation.mentions > 0 || entry.conversation.kind === "direct")
                        }
                    }
                    onPressAndHold: {
                        if (Ferrix.touch && !server)
                            place.begin(entry.conversation);
                    }
                    Keys.onPressed: event => {
                        if (!server && (event.key === Qt.Key_Menu || (event.key === Qt.Key_F10 && event.modifiers & Qt.ShiftModifier))) {
                            event.accepted = true;
                            place.begin(entry.conversation);
                        }
                    }
                    // No TapHandler: with Qt 6.4 under Wayland, that one takes
                    // every button for the right one.
                    MouseArea {
                        anchors.fill: parent
                        acceptedButtons: Qt.RightButton
                        onClicked: if (!button.server) place.begin(entry.conversation)
                    }
                }
            }
        }

        // Who one is here, and how the way to the server is protected.
        Pressable {
            id: profile
            focusPolicy: Qt.TabFocus
            readonly property var security: Ferrix.security(navigation.network)
            readonly property var mineToo: navigation.network && navigation.network.profile || ({})
            readonly property bool away: !!navigation.network && typeof navigation.network.away === "string"

            visible: !!navigation.network && !navigation.phone
            Layout.fillWidth: true
            Layout.margins: 8
            implicitHeight: 48
            Accessible.role: Accessible.Button
            Accessible.name: navigation.network ? navigation.network.nick + ". " + security.name : ""
            onClicked: mine.popup(0, -mine.height)
            ActionMenu {
                id: mine
                ActionItem { text: qsTr("My profile…"); onTriggered: navigation.profileRequested() }
                ActionItem { text: profile.away ? qsTr("Away: %1").arg(navigation.network.away) : qsTr("Away…"); onTriggered: navigation.awayRequested() }
                ActionItem { text: qsTr("Account and devices…"); onTriggered: navigation.accountRequested() }
                ActionItem { text: qsTr("Ignored people…"); onTriggered: navigation.ignoredRequested() }
                ActionItem { text: qsTr("Security…"); onTriggered: navigation.securityRequested() }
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
