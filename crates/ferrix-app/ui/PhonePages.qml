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

    Flickable {
        anchors.fill: parent
        contentHeight: column.implicitHeight + 24
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        ColumnLayout {
            id: column
            x: 8
            width: parent.width - 16
            spacing: 2
            Label {
                Layout.margins: 10
                Layout.topMargin: 16
                text: pages.tab === "servers" ? qsTr("Servers") : pages.tab === "calls" ? qsTr("Calls") : qsTr("Profile")
                font.pixelSize: Theme.title
                font.weight: Font.Bold
                Accessible.role: Accessible.Heading
            }

            // --- networks ---
            Repeater {
                model: pages.tab === "servers" ? Ferrix.networks : null
                SheetItem {
                    required property string json
                    readonly property var one: JSON.parse(json)
                    symbol: one.current ? "check" : "grid"
                    color: one.current ? Theme.primary : Theme.text
                    text: one.name
                    detail: Ferrix.phase(one.phase)
                    badge: one.mentions
                    onClicked: {
                        Ferrix.ask("show-network", { id: one.id });
                        pages.networkChosen();
                    }
                }
            }
            SheetItem { visible: pages.tab === "servers"; symbol: "plus"; text: qsTr("Add a network"); onClicked: pages.addRequested() }
            SheetItem { visible: pages.tab === "servers" && !!pages.network; symbol: "gear"; text: qsTr("Edit network…"); detail: pages.network ? pages.network.name : ""; onClicked: pages.editRequested() }

            // --- calls ---
            SheetItem {
                visible: pages.tab === "calls" && !!Phone.active
                symbol: "phone"
                color: Theme.ok
                text: Phone.active ? Phone.active.name || Phone.active.channel || "" : ""
                detail: Phone.status
                onClicked: { if (Phone.active.buffer) Ferrix.open(Phone.active.buffer); pages.conversationChosen(); }
            }
            Repeater {
                model: pages.tab === "calls" && Phone.here ? Phone.here.channels : []
                SheetItem {
                    required property var modelData
                    symbol: "hash"
                    text: modelData.channel || ""
                    detail: qsTr("A call goes on")
                    onClicked: { Ferrix.open(modelData.buffer); pages.conversationChosen(); }
                }
            }
            Repeater {
                // Whoever can be called: the other side has to be there.
                model: pages.tab === "calls" && Phone.here ? Ferrix.everywhere().filter(one => one.kind === "direct" && one.online && one.id.startsWith(pages.network.id + "/")) : []
                SheetItem {
                    required property var modelData
                    symbol: "people"
                    text: modelData.name
                    detail: qsTr("Call…")
                    onClicked: Phone.callPerson(modelData.name, false)
                }
            }
            Label {
                visible: pages.tab === "calls"
                Layout.fillWidth: true
                Layout.margins: 12
                color: Theme.muted
                text: Phone.here ? qsTr("Here are the calls that go on, and the people you can call: those you have written with and who are online.") : qsTr("This server has no calls, or there is no connection now.")
            }

            // --- the person ---
            SheetItem {
                visible: pages.tab === "me" && !!pages.network
                symbol: "people"
                text: pages.mine["display-name"] || (pages.network ? pages.network.nick : "")
                detail: pages.network ? (Ferrix.account(pages.network) ? qsTr("Account %1").arg(Ferrix.account(pages.network)) : qsTr("Guest")) + " · " + pages.network.name : ""
                onClicked: pages.profileRequested()
            }
            SheetItem { visible: pages.tab === "me"; symbol: "inbox"; text: qsTr("Inbox"); detail: qsTr("Unread, mentions, bookmarks"); badge: Ferrix.overview.mentions; onClicked: pages.inboxRequested() }
            SheetItem { visible: pages.tab === "me"; enabled: pages.online; symbol: "silent"; text: qsTr("Away…"); onClicked: pages.awayRequested() }
            SheetItem { visible: pages.tab === "me" && !!pages.network; symbol: "key"; text: qsTr("Account and devices…"); onClicked: pages.accountRequested() }
            SheetItem { visible: pages.tab === "me" && !!pages.network; symbol: "eye"; text: qsTr("Ignored people…"); onClicked: pages.ignoredRequested() }
            SheetItem {
                readonly property var security: Ferrix.security(pages.network)
                visible: pages.tab === "me" && !!pages.network
                symbol: security.icon
                text: qsTr("Security…")
                detail: security.name
                onClicked: pages.securityRequested()
            }
            SheetItem { visible: pages.tab === "me"; symbol: "gear"; text: qsTr("Settings"); onClicked: pages.settingsRequested() }
            SheetItem { visible: pages.tab === "me" && Ferrix.overview.protected === true; symbol: "lock"; text: qsTr("Lock Ferrix"); onClicked: pages.lockRequested() }
        }
    }
}
