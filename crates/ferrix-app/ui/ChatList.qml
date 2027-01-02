import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// The conversations on a phone: the network above, a field to find one of
// them, and a button for a new one below.
Rectangle {
    id: chats

    readonly property var network: Ferrix.network
    readonly property bool online: !!network && network.phase === "online"
    readonly property string wanted: finder.text.trim().toLowerCase()
    /// What was found, in all networks.
    readonly property var found: wanted === "" ? [] : Ferrix.everywhere().filter(one => one.kind !== "server" && one.name.toLowerCase().includes(wanted))
    readonly property int others: Ferrix.overview.networks || 0

    signal networkChosen(int id)
    signal addRequested
    signal editRequested
    signal joinRequested
    signal securityRequested
    signal diagnosisRequested
    signal channelsRequested
    signal folderRequested(var conversation)
    signal staffRequested
    signal searchRequested(string text)
    /// Something was chosen: the conversation comes up.
    signal chosen

    color: Theme.sidebar
    onVisibleChanged: if (!visible) finder.text = ""

    function choose(id) {
        Ferrix.open(id);
        chosen();
    }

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

    PlaceSheet { id: placeSheet; onFolderRequested: conversation => chats.folderRequested(conversation) }
    NetworkSheet {
        id: networkSheet
        onNetworkChosen: id => chats.networkChosen(id)
        onAddRequested: chats.addRequested()
        onEditRequested: chats.editRequested()
        onSecurityRequested: chats.securityRequested()
        onDiagnosisRequested: chats.diagnosisRequested()
        onChannelsRequested: chats.channelsRequested()
        onStaffRequested: chats.staffRequested()
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 10
            Layout.rightMargin: 8
            Layout.topMargin: 10
            spacing: 4
            Pressable {
                id: title
                Layout.fillWidth: true
                padding: 6
                text: chats.network ? chats.network.name : ""
                Accessible.role: Accessible.Button
                Accessible.name: text + ", " + phase.text
                onClicked: networkSheet.begin("networks")
                background: Rectangle {
                    radius: 14
                    color: title.down ? Theme.tint(Theme.text, 0.08) : "transparent"
                    border.width: title.visualFocus ? 2 : 0
                    border.color: Theme.secondary
                }
                contentItem: RowLayout {
                    spacing: 12
                    Rectangle {
                        implicitWidth: 44
                        implicitHeight: 44
                        radius: 14
                        color: Theme.raised
                        NetworkFace { anchors.centerIn: parent; network: chats.network }
                    }
                    ColumnLayout {
                        spacing: 1
                        RowLayout {
                            spacing: 6
                            Label {
                                Layout.fillWidth: true
                                Layout.maximumWidth: Math.ceil(implicitWidth)
                                text: title.text
                                font.pixelSize: Math.round(Theme.fontSize * 1.45)
                                font.weight: Font.Bold
                                elide: Text.ElideRight
                                wrapMode: Text.NoWrap
                            }
                            Icon { name: "down"; size: 12; color: Theme.muted }
                        }
                        RowLayout {
                            spacing: 6
                            Rectangle { implicitWidth: 8; implicitHeight: 8; radius: 4; color: phase.color }
                            Label {
                                id: phase
                                Layout.fillWidth: true
                                text: chats.network ? Ferrix.phase(chats.network.phase) : ""
                                color: chats.network ? Ferrix.phaseColor(chats.network.phase) : Theme.muted
                                font.pixelSize: Theme.small
                                elide: Text.ElideRight
                                wrapMode: Text.NoWrap
                            }
                        }
                    }
                }
            }
            IconButton { symbol: "more"; text: qsTr("Network"); onClicked: networkSheet.begin("actions") }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.margins: 16
            Layout.topMargin: 8
            Layout.bottomMargin: 6
            implicitHeight: Math.max(46, finder.implicitHeight)
            radius: height / 2
            color: Theme.surface
            border.width: finder.activeFocus ? 2 : 0
            border.color: Theme.secondary
            Icon { id: glass; x: 16; anchors.verticalCenter: parent.verticalCenter; name: "search"; size: 18; color: Theme.muted }
            TextField {
                id: finder
                anchors.left: glass.right
                anchors.leftMargin: 4
                anchors.right: clear.visible ? clear.left : parent.right
                anchors.rightMargin: clear.visible ? 0 : 12
                anchors.verticalCenter: parent.verticalCenter
                background: null
                color: Theme.text
                placeholderTextColor: Theme.muted
                selectionColor: Theme.secondary
                selectedTextColor: Theme.background
                font.pixelSize: Theme.fontSize
                // With suggestions, the text would only be there after the word.
                inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhNoAutoUppercase
                placeholderText: qsTr("Search")
                Accessible.name: qsTr("Find conversations and messages")
                onAccepted: {
                    if (chats.found.length > 0)
                        chats.choose(chats.found[0].id);
                    else if (chats.wanted)
                        chats.searchRequested(text.trim());
                }
            }
            IconButton {
                id: clear
                visible: finder.text !== ""
                anchors.right: parent.right
                anchors.rightMargin: 2
                anchors.verticalCenter: parent.verticalCenter
                symbol: "close"
                size: 14
                text: qsTr("Clear")
                onClicked: finder.text = ""
            }
        }

        // --- what was found ---
        ListView {
            visible: chats.wanted !== ""
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: chats.found
            boundsBehavior: Flickable.StopAtBounds
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Conversations")
            header: Item {
                width: ListView.view.width
                height: everywhere.implicitHeight + 8
                SheetItem {
                    id: everywhere
                    x: 8
                    width: parent.width - 16
                    tiled: true
                    symbol: "search"
                    text: qsTr("Search the messages for “%1”").arg(finder.text.trim())
                    more: true
                    onClicked: chats.searchRequested(finder.text.trim())
                }
            }
            delegate: ChatRow {
                required property var modelData
                x: 8
                width: ListView.view.width - 16
                conversation: modelData
                place: chats.others > 1 ? modelData.network : ""
                onClicked: chats.choose(modelData.id)
            }
        }

        // --- all of this network ---
        ListView {
            id: list
            visible: chats.wanted === ""
            Layout.fillWidth: true
            Layout.fillHeight: true
            topMargin: 2
            // Nothing stays below the round button.
            bottomMargin: 84
            clip: true
            model: Ferrix.conversations
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Conversations")
            ScrollBar.vertical: ScrollBar {}
            header: Item {
                readonly property bool shown: !!chats.network && chats.network.staff === true
                width: ListView.view.width
                height: shown ? staff.implicitHeight : 0
                SheetItem {
                    id: staff
                    visible: parent.shown
                    x: 8
                    width: parent.width - 16
                    tiled: true
                    tone: Theme.warning
                    symbol: "shield"
                    text: qsTr("Administration")
                    more: true
                    onClicked: chats.staffRequested()
                }
            }

            delegate: Item {
                id: entry
                required property string json
                readonly property var conversation: JSON.parse(json)
                readonly property bool head: !!conversation.head
                width: ListView.view.width
                height: head ? part.implicitHeight : row.implicitHeight

                // The name of a part of the list, which opens and closes it.
                Pressable {
                    id: part
                    visible: entry.head
                    x: 8
                    width: parent.width - 16
                    topPadding: 14
                    bottomPadding: 8
                    leftPadding: 12
                    rightPadding: 12
                    text: chats.partName(entry.conversation)
                    Accessible.name: entry.conversation.closed ? qsTr("%1, closed").arg(text) : text
                    onClicked: Ferrix.ask("turn", { group: entry.conversation.key })
                    background: Rectangle {
                        radius: 10
                        color: part.down ? Theme.tint(Theme.text, 0.06) : "transparent"
                        border.width: part.visualFocus ? 2 : 0
                        border.color: Theme.secondary
                    }
                    contentItem: RowLayout {
                        spacing: 8
                        Label {
                            Layout.fillWidth: true
                            text: part.text
                            color: Theme.muted
                            font.pixelSize: Theme.small
                            font.weight: Font.Bold
                            elide: Text.ElideRight
                            wrapMode: Text.NoWrap
                        }
                        Badge {
                            visible: entry.conversation.closed === true && count > 0
                            count: entry.conversation.mentions || entry.conversation.unread || 0
                            loud: entry.conversation.mentions > 0
                        }
                        Icon { name: entry.conversation.closed ? "right" : "down"; size: 11; color: Theme.muted }
                    }
                }
                ChatRow {
                    id: row
                    visible: !entry.head
                    x: 8
                    width: parent.width - 16
                    conversation: entry.head ? ({}) : entry.conversation
                    onClicked: chats.choose(entry.conversation.id)
                    onPressAndHold: if (!server) placeSheet.begin(entry.conversation)
                    Keys.onPressed: event => {
                        if (!server && event.key === Qt.Key_Menu) {
                            event.accepted = true;
                            placeSheet.begin(entry.conversation);
                        }
                    }
                }
            }
        }
    }

    RoundButton {
        visible: chats.wanted === ""
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: 18
        size: 58
        raised: true
        symbol: "plus"
        enabled: chats.online
        text: qsTr("Join or write to somebody")
        onClicked: chats.joinRequested()
    }
}
