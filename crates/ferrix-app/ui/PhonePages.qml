import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// The main views of a phone apart from the conversations: the networks, the
// calls, and the person.
Rectangle {
    id: pages

    property string tab
    readonly property var network: Ferrix.network
    readonly property bool online: !!network && network.phase === "online"
    readonly property var mine: network && network.profile || ({})
    /// Whoever can be called: the other side has to be there.
    readonly property var people: tab === "calls" && Phone.here && network ? Ferrix.everywhere().filter(one => one.kind === "direct" && one.online && one.id.startsWith(network.id + "/")) : []
    readonly property var calls: tab === "calls" && Phone.here ? Phone.here.channels : []

    signal networkChosen
    signal conversationChosen
    signal addRequested
    signal editRequested
    signal inboxRequested
    signal profileRequested
    signal awayRequested
    signal accountRequested
    signal ignoredRequested
    signal securityRequested
    signal settingsRequested
    signal lockRequested

    color: Theme.sidebar
    onTabChanged: flick.contentY = 0

    component Title: Label {
        Layout.fillWidth: true
        Layout.leftMargin: 10
        Layout.topMargin: 10
        color: Theme.muted
        font.pixelSize: Theme.small
        font.weight: Font.DemiBold
        Accessible.role: Accessible.Heading
    }

    Flickable {
        id: flick
        anchors.fill: parent
        contentHeight: column.implicitHeight + 32
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        ColumnLayout {
            id: column
            x: 14
            width: parent.width - 28
            spacing: 12
            Label {
                Layout.leftMargin: 6
                Layout.topMargin: 18
                Layout.bottomMargin: 4
                text: pages.tab === "servers" ? qsTr("Servers") : pages.tab === "calls" ? qsTr("Calls") : qsTr("Profile")
                font.pixelSize: Math.round(Theme.fontSize * 1.9)
                font.weight: Font.Bold
                Accessible.role: Accessible.Heading
            }

            // --- networks ---
            Card {
                visible: pages.tab === "servers" && !empty
                Repeater {
                    model: pages.tab === "servers" ? Ferrix.networks : null
                    NetworkRow {
                        required property string json
                        network: JSON.parse(json)
                        onClicked: {
                            Ferrix.ask("show-network", { id: network.id });
                            pages.networkChosen();
                        }
                    }
                }
            }
            Card {
                visible: pages.tab === "servers"
                SheetItem { tiled: true; tone: Theme.primary; symbol: "plus"; text: qsTr("Add a network"); onClicked: pages.addRequested() }
                SheetItem { visible: !!pages.network; tiled: true; symbol: "gear"; text: qsTr("Edit network…"); detail: pages.network ? pages.network.name : ""; more: true; onClicked: pages.editRequested() }
            }

            // --- calls ---
            Card {
                visible: pages.tab === "calls" && !!Phone.active
                SheetItem {
                    tiled: true
                    tone: Theme.ok
                    symbol: "phone"
                    text: Phone.active ? Phone.active.name || Phone.active.channel || "" : ""
                    detail: Phone.status
                    more: true
                    onClicked: { if (Phone.active.buffer) Ferrix.open(Phone.active.buffer); pages.conversationChosen(); }
                }
            }
            Title { visible: pages.calls.length > 0; text: qsTr("A call goes on") }
            Card {
                visible: pages.calls.length > 0
                Repeater {
                    model: pages.calls
                    SheetItem {
                        required property var modelData
                        tiled: true
                        tone: Theme.primary
                        symbol: "hash"
                        text: modelData.channel || ""
                        more: true
                        onClicked: { Ferrix.open(modelData.buffer); pages.conversationChosen(); }
                    }
                }
            }
            Title { visible: pages.people.length > 0; text: qsTr("Online now") }
            Card {
                visible: pages.people.length > 0
                Repeater {
                    model: pages.people
                    RowLayout {
                        id: person
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.minimumHeight: 60
                        Layout.leftMargin: 10
                        Layout.rightMargin: 6
                        spacing: 12
                        Avatar { Layout.preferredWidth: 42; Layout.preferredHeight: 42; name: person.modelData.name; colorIndex: person.modelData.color || 0 }
                        Label { Layout.fillWidth: true; text: person.modelData.name; font.weight: Font.DemiBold; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                        IconButton { symbol: "phone"; color: Theme.primary; text: qsTr("Call…") + " " + person.modelData.name; onClicked: Phone.callPerson(person.modelData.name, false) }
                        IconButton { symbol: "video"; color: Theme.primary; text: qsTr("Call with video…") + " " + person.modelData.name; onClicked: Phone.callPerson(person.modelData.name, true) }
                    }
                }
            }
            ColumnLayout {
                visible: pages.tab === "calls" && !Phone.active && pages.calls.length === 0 && pages.people.length === 0
                Layout.fillWidth: true
                Layout.topMargin: Math.max(24, pages.height * 0.16)
                spacing: 16
                Rectangle {
                    Layout.alignment: Qt.AlignHCenter
                    implicitWidth: 92
                    implicitHeight: 92
                    radius: 46
                    color: Theme.tint(Theme.primary, Theme.dark ? 0.2 : 0.12)
                    Icon { anchors.centerIn: parent; name: "phone"; size: 40; color: Theme.primary }
                }
                Label {
                    Layout.fillWidth: true
                    Layout.leftMargin: 20
                    Layout.rightMargin: 20
                    horizontalAlignment: Text.AlignHCenter
                    color: Theme.muted
                    text: Phone.here ? qsTr("Here are the calls that go on, and the people you can call: those you have written with and who are online.") : qsTr("This server has no calls, or there is no connection now.")
                }
            }

            // --- the person ---
            Card {
                visible: pages.tab === "me" && !!pages.network
                Pressable {
                    id: me
                    Layout.fillWidth: true
                    implicitHeight: 88
                    leftPadding: 10
                    rightPadding: 14
                    text: pages.mine["display-name"] || (pages.network ? pages.network.nick : "")
                    readonly property string about: pages.network ? (Ferrix.account(pages.network) ? qsTr("Account %1").arg(Ferrix.account(pages.network)) : qsTr("Guest")) + " · " + pages.network.name : ""
                    Accessible.role: Accessible.Button
                    Accessible.name: text + ". " + about
                    onClicked: pages.profileRequested()
                    background: Rectangle {
                        radius: 14
                        color: me.down ? Theme.tint(Theme.text, 0.1) : "transparent"
                        border.width: me.visualFocus ? 2 : 0
                        border.color: Theme.secondary
                    }
                    contentItem: RowLayout {
                        spacing: 16
                        Avatar {
                            Layout.preferredWidth: 64
                            Layout.preferredHeight: 64
                            name: me.text
                            colorIndex: pages.network && pages.network.color || 0
                            accent: pages.mine.color || ""
                            picture: pages.mine.avatar || ""
                        }
                        ColumnLayout {
                            spacing: 2
                            Label { Layout.fillWidth: true; text: me.text; font.pixelSize: Theme.large; font.weight: Font.Bold; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                            Label { Layout.fillWidth: true; text: me.about; color: Theme.muted; font.pixelSize: Theme.small; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                            Label { visible: text !== ""; Layout.fillWidth: true; text: pages.mine.status || ""; font.pixelSize: Theme.small; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                        }
                        Icon { name: "right"; size: 13; color: Theme.muted }
                    }
                }
            }
            Card {
                visible: pages.tab === "me"
                SheetItem { tiled: true; tone: Theme.primary; symbol: "inbox"; text: qsTr("Inbox"); detail: qsTr("Unread, mentions, bookmarks"); badge: Ferrix.overview.mentions; more: true; onClicked: pages.inboxRequested() }
                SheetItem {
                    readonly property bool away: !!pages.network && typeof pages.network.away === "string"
                    tiled: true
                    tone: Theme.warning
                    enabled: pages.online
                    symbol: "clock"
                    text: qsTr("Away…")
                    detail: away ? pages.network.away : ""
                    more: true
                    onClicked: pages.awayRequested()
                }
            }
            Card {
                visible: pages.tab === "me" && !!pages.network
                SheetItem { tiled: true; symbol: "key"; text: qsTr("Account and devices…"); more: true; onClicked: pages.accountRequested() }
                SheetItem {
                    readonly property var security: Ferrix.security(pages.network)
                    tiled: true
                    tone: security.color
                    symbol: security.icon
                    text: qsTr("Security…")
                    detail: security.name
                    more: true
                    onClicked: pages.securityRequested()
                }
                SheetItem { tiled: true; symbol: "silent"; text: qsTr("Ignored people…"); more: true; onClicked: pages.ignoredRequested() }
            }
            Card {
                visible: pages.tab === "me"
                SheetItem { tiled: true; tone: Theme.muted; symbol: "gear"; text: qsTr("Settings"); more: true; onClicked: pages.settingsRequested() }
                SheetItem { visible: Ferrix.overview.protected === true; tiled: true; tone: Theme.muted; symbol: "lock"; text: qsTr("Lock Ferrix"); onClicked: pages.lockRequested() }
            }
        }
    }
}
