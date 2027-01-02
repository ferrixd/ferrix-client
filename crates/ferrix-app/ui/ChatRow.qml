import QtQuick
import QtQuick.Layouts
import "."

// A conversation in the list of a phone: who, what was said last, and when.
Pressable {
    id: row

    property var conversation: ({})
    readonly property bool channel: conversation.kind === "channel"
    readonly property bool server: conversation.kind === "server"
    readonly property var last: conversation.last || null
    readonly property var profile: conversation.profile || ({})
    readonly property string name: server ? qsTr("Server messages") : channel ? (conversation.name || "").replace(/^#/, "") : profile["display-name"] || conversation.name || ""
    readonly property bool fresh: conversation.unread > 0 && !conversation.muted
    /// The network, where that is not clear.
    property string place
    /// What was said last, in one line.
    readonly property string said: {
        if (!last)
            return channel && !conversation.joined ? qsTr("You are not in this channel now.") : "";
        const text = Ferrix.sealedText(last.seal) || last.text || fileName(last.file);
        return last.own ? qsTr("You: %1").arg(text) : channel ? last.nick + ": " + text : text;
    }
    readonly property string words: [place, said].filter(part => part).join(" · ")

    function fileName(kind) {
        switch (kind) {
        case "image": return qsTr("Picture");
        case "video": return qsTr("Video");
        case "audio": return qsTr("Sound");
        default: return kind ? qsTr("File") : "";
        }
    }

    implicitHeight: Math.max(70, texts.implicitHeight + 24)
    leftPadding: 10
    rightPadding: 12
    text: name
    Accessible.role: Accessible.ListItem
    Accessible.name: (conversation.unread > 0 ? qsTr("%1, unread: %2").arg(name).arg(conversation.unread) : name) + (words ? ". " + words : "")

    background: Rectangle {
        radius: 16
        color: row.down ? Theme.tint(Theme.text, 0.08) : row.hovered ? Theme.tint(Theme.text, 0.04) : "transparent"
        border.width: row.visualFocus ? 2 : 0
        border.color: Theme.secondary
    }
    contentItem: RowLayout {
        spacing: 12
        Item {
            implicitWidth: 48
            implicitHeight: 48
            Avatar {
                visible: !row.channel && !row.server
                anchors.fill: parent
                name: row.name
                colorIndex: row.conversation.color || 0
                accent: row.profile.color || ""
                picture: row.profile.avatar || ""
            }
            Rectangle {
                readonly property color tone: row.server ? Theme.muted : Theme.nameColor(row.conversation.color || 0)
                visible: row.channel || row.server
                anchors.fill: parent
                radius: width * 0.32
                color: Theme.tint(tone, Theme.dark ? 0.2 : 0.14)
                Icon { anchors.centerIn: parent; name: row.server ? "grid" : "hash"; size: 22; color: parent.tone }
            }
            Rectangle {
                visible: row.conversation.kind === "direct" && row.conversation.online === true
                x: parent.width - width + 3
                y: parent.height - height + 3
                width: 15
                height: 15
                radius: 8
                color: row.conversation.away ? Theme.warning : Theme.ok
                border.width: 2.5
                border.color: Theme.sidebar
                Accessible.role: Accessible.StaticText
                Accessible.name: row.conversation.away ? qsTr("away") : qsTr("online")
            }
        }
        ColumnLayout {
            id: texts
            spacing: 3
            RowLayout {
                spacing: 6
                Label {
                    Layout.fillWidth: true
                    text: row.name
                    font.pixelSize: Theme.fontSize + 1
                    font.weight: row.fresh ? Font.Bold : Font.DemiBold
                    font.italic: row.channel && !row.conversation.joined
                    elide: Text.ElideRight
                    wrapMode: Text.NoWrap
                }
                Icon {
                    readonly property bool mine: !!Phone.active && Phone.active.buffer === row.conversation.id
                    visible: mine || (!!Phone.here && Phone.here.channels.some(call => call.buffer === row.conversation.id))
                    name: "phone"
                    size: 15
                    color: mine ? Theme.ok : Theme.primary
                    Accessible.role: Accessible.StaticText
                    Accessible.name: qsTr("A call goes on")
                }
                Icon { visible: row.conversation.muted === true; name: "silent"; size: 14; color: Theme.muted; Accessible.role: Accessible.StaticText; Accessible.name: qsTr("Silent") }
                Icon { visible: row.conversation.secret === true; name: "lock"; size: 12; color: Theme.muted; Accessible.role: Accessible.StaticText; Accessible.name: qsTr("Encrypted") }
                Label {
                    visible: !!row.last
                    text: row.last ? Ferrix.when(row.last.time) : ""
                    color: row.fresh ? Theme.primary : Theme.muted
                    font.pixelSize: Theme.small
                    wrapMode: Text.NoWrap
                }
            }
            RowLayout {
                visible: row.words !== "" || row.conversation.unread > 0
                spacing: 6
                // The same height with and without a number.
                Layout.minimumHeight: Theme.small + 7
                Icon { visible: !!row.last && (row.last.lost || row.last.waits); name: failed ? "warning" : "clock"; size: 13; color: failed ? Theme.error : Theme.muted; readonly property bool failed: !!row.last && row.last.lost && !row.last.waits }
                Label {
                    Layout.fillWidth: true
                    text: row.words
                    color: row.fresh ? Theme.text : Theme.muted
                    font.pixelSize: Theme.fontSize - 1
                    elide: Text.ElideRight
                    wrapMode: Text.NoWrap
                    maximumLineCount: 1
                }
                Badge {
                    count: row.conversation.mentions || row.conversation.unread || 0
                    loud: !row.conversation.muted && (row.conversation.mentions > 0 || row.conversation.kind === "direct")
                }
            }
        }
    }
}
