import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// What waits for the person, in all networks together.
Rectangle {
    id: pane

    /// `unread`, `mentions` or `bookmarks`.
    property string what: "unread"
    /// What the list of messages shows now.
    property string loaded: ""
    readonly property var unread: visible && what === "unread" ? Ferrix.everywhere().filter(c => c.kind !== "server" && c.unread > 0 && !c.muted).sort((a, b) => b.mentions - a.mentions) : []
    /// Whether its name is above it.
    property bool headed: true
    signal hitChosen(string conversation, int message)
    signal conversationChosen

    implicitWidth: 320
    color: Theme.sidebar

    onVisibleChanged: load()
    onWhatChanged: load()
    function load() {
        if (visible && what !== "unread")
            Ferrix.ask("browse", { what: what });
    }

    Connections {
        target: Ferrix
        function onHappened(event) {
            if (event.what === "browsed")
                pane.loaded = event.pane;
            else if (event.what === "mentioned" || event.what === "reminder")
                pane.load();
        }
        function onBookmarksChanged() { pane.load(); }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.topMargin: 12
        spacing: 8
        Label {
            visible: pane.headed
            Layout.leftMargin: 14
            text: qsTr("Inbox")
            font.pixelSize: Theme.large
            font.weight: Font.Bold
            Accessible.role: Accessible.Heading
        }
        Flow {
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.rightMargin: 12
            spacing: 6
            Repeater {
                model: [{ what: "unread", name: qsTr("Unread") }, { what: "mentions", name: qsTr("Mentions") }, { what: "bookmarks", name: qsTr("Bookmarks") }]
                Chip {
                    required property var modelData
                    text: modelData.name
                    checked: pane.what === modelData.what
                    onClicked: pane.what = modelData.what
                }
            }
        }
        Label {
            visible: pane.what === "unread" ? unreadList.count === 0 : pane.loaded === pane.what && messages.count === 0
            Layout.fillWidth: true
            Layout.leftMargin: 14
            Layout.rightMargin: 14
            text: pane.what === "unread" ? qsTr("You have read everything.") : pane.what === "mentions" ? qsTr("Nobody has named you lately.") : qsTr("There are no bookmarks yet. The buttons at a message make one, also with a reminder.")
            color: Theme.muted
        }
        ListView {
            id: unreadList
            visible: pane.what === "unread"
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: pane.unread
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Unread conversations")
            ScrollBar.vertical: ScrollBar {}
            delegate: Ferrix.touch ? large : small
            function choose(id) {
                Ferrix.open(id);
                pane.conversationChosen();
            }
            Component {
                id: large
                ChatRow {
                    required property var modelData
                    x: 8
                    width: ListView.view.width - 16
                    conversation: modelData
                    place: Ferrix.overview.networks > 1 ? modelData.network : ""
                    onClicked: unreadList.choose(modelData.id)
                }
            }
            Component {
                id: small
                Pressable {
                    id: entry
                    required property var modelData
                    width: ListView.view.width
                    implicitHeight: place.implicitHeight + 16
                    text: modelData.name
                    Accessible.name: qsTr("%1, unread: %2").arg(modelData.name).arg(modelData.unread)
                    onClicked: unreadList.choose(modelData.id)
                    background: Rectangle { color: entry.hovered || entry.visualFocus ? Theme.raised : "transparent" }
                    leftPadding: 14
                    rightPadding: 14
                    contentItem: RowLayout {
                        id: place
                        spacing: 8
                        Icon { name: entry.modelData.kind === "channel" ? "hash" : "people"; size: 15; color: Theme.muted }
                        ColumnLayout {
                            spacing: 0
                            Label { Layout.fillWidth: true; text: entry.modelData.name.replace(/^#/, ""); font.weight: Font.DemiBold; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                            Label { Layout.fillWidth: true; text: entry.modelData.network; color: Theme.muted; font.pixelSize: Theme.small; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                        }
                        Badge { count: entry.modelData.mentions || entry.modelData.unread; loud: entry.modelData.mentions > 0 || entry.modelData.kind === "direct" }
                    }
                }
            }
        }
        ListView {
            id: messages
            visible: pane.what !== "unread" && pane.loaded === pane.what
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: Ferrix.marks
            Accessible.role: Accessible.List
            Accessible.name: pane.what === "mentions" ? qsTr("Mentions") : qsTr("Bookmarks")
            ScrollBar.vertical: ScrollBar {}
            delegate: HitRow {
                removable: pane.what === "bookmarks"
                onClicked: pane.hitChosen(hit.conversation, hit.id)
            }
        }
    }
}
