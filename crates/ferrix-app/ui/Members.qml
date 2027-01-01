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

    ListView {
        anchors.fill: parent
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

            width: ListView.view.width
            Label {
                visible: entry.member.heads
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
                height: Theme.fontSize + (Theme.modern ? 21 : 10)
                Accessible.role: Accessible.ListItem
                Accessible.name: entry.member.nick + (entry.member.away ? ", " + qsTr("away") : "")
                ToolTip.visible: hovered && ToolTip.text !== ""
                ToolTip.delay: 500
                ToolTip.text: entry.member.account ? qsTr("Account %1").arg(entry.member.account) : qsTr("Not logged in")
                onClicked: menu.popup()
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
                    }
                    Label {
                        Layout.fillWidth: true
                        text: entry.member.nick
                        color: Theme.modern ? Theme.text : Theme.nameColor(entry.member.color)
                        elide: Text.ElideRight
                        wrapMode: Text.NoWrap
                    }
                }
                Menu {
                    id: menu
                    MenuItem {
                        text: qsTr("Write to %1").arg(entry.member.nick)
                        onTriggered: Ferrix.ask("send", { id: Ferrix.current.id, text: "/msg " + entry.member.nick })
                    }
                    MenuItem {
                        text: qsTr("Who is this?")
                        onTriggered: Ferrix.ask("send", { id: Ferrix.current.id, text: "/whois " + entry.member.nick })
                    }
                }
            }
        }
    }
}
