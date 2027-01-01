import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// Who is in the channel.
Rectangle {
    id: members

    implicitWidth: 220
    color: Theme.sidebar

    function rankName(rank) {
        switch (rank) {
        case "~": return qsTr("Owners");
        case "&": return qsTr("Admins");
        case "@": return qsTr("Operators");
        case "%": return qsTr("Half-operators");
        case "+": return qsTr("Voiced");
        default: return qsTr("Members");
        }
    }

    /// What was typed to find somebody.
    readonly property string wanted: filter.visible ? filter.text.trim().toLowerCase() : ""
    function fits(member) {
        const name = member.profile && member.profile["display-name"] || "";
        return !wanted || [member.nick, member.account || "", name].some(text => text.toLowerCase().includes(wanted));
    }
    Connections {
        target: Ferrix
        function onHappened(event) {
            if (event.what === "opened")
                filter.text = "";
        }
    }

    Field {
        id: filter
        visible: list.count > 12
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
        label: qsTr("Find a member")
    }
    ListView {
        id: list
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom; top: filter.visible ? filter.bottom : parent.top }
        topMargin: 6
        bottomMargin: 10
        clip: true
        model: Ferrix.members
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Members")
        ScrollBar.vertical: ScrollBar {}

        delegate: Column {
            id: entry
            required property string json
            readonly property var member: JSON.parse(json)

            readonly property string name: entry.member.profile && entry.member.profile["display-name"] || entry.member.nick

            width: ListView.view.width
            visible: members.fits(entry.member)
            height: visible ? implicitHeight : 0
            Label {
                visible: entry.member.heads && !members.wanted
                leftPadding: 14
                topPadding: 10
                bottomPadding: 4
                text: members.rankName(entry.member.rank) + " · " + entry.member.count
                color: Theme.muted
                font.pixelSize: Theme.small
                font.weight: Font.DemiBold
            }
            AbstractButton {
                id: button
                x: 8
                width: parent.width - 16
                height: Math.max(Theme.fontSize + (Theme.modern ? 21 : 10), implicitContentHeight + 6)
                Accessible.role: Accessible.ListItem
                Accessible.name: entry.name + (entry.name !== entry.member.nick ? " (" + entry.member.nick + ")" : "") + (entry.member.away ? ", " + qsTr("away") : "")
                ToolTip.visible: hovered && ToolTip.text !== ""
                ToolTip.delay: 500
                ToolTip.text: entry.member.nick + ", " + (entry.member.account ? qsTr("Account %1").arg(entry.member.account) : qsTr("Not logged in"))
                onClicked: Ferrix.personWanted(entry.member.nick, entry.member)
                background: Rectangle {
                    radius: 8
                    color: button.hovered ? Theme.tint(Theme.text, 0.06) : "transparent"
                    border.width: button.visualFocus ? 2 : 0
                    border.color: Theme.secondary
                }
                leftPadding: 6
                contentItem: RowLayout {
                    spacing: 8
                    opacity: entry.member.away ? 0.55 : 1
                    Avatar {
                        visible: Theme.modern
                        Layout.preferredWidth: 24
                        Layout.preferredHeight: 24
                        name: entry.member.nick
                        colorIndex: entry.member.color
                        accent: entry.member.profile && entry.member.profile.color || ""
                        picture: entry.member.profile && entry.member.profile.avatar || ""
                    }
                    ColumnLayout {
                        spacing: 0
                        Label {
                            Layout.fillWidth: true
                            text: entry.name
                            color: Theme.modern ? Theme.text : Theme.nameColor(entry.member.color)
                            elide: Text.ElideRight
                            wrapMode: Text.NoWrap
                        }
                        Label {
                            visible: Theme.modern && text !== ""
                            Layout.fillWidth: true
                            text: entry.member.profile && entry.member.profile.status || ""
                            color: Theme.muted
                            font.pixelSize: Theme.small - 1
                            elide: Text.ElideRight
                            wrapMode: Text.NoWrap
                            maximumLineCount: 1
                        }
                    }
                    Label { visible: entry.member.bot; text: qsTr("Bot"); color: Theme.muted; font.pixelSize: Theme.small - 1 }
                }
            }
        }
    }
}
