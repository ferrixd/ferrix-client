import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import chat.ferrix.video
import "."

// Somebody in a call, or the screen they show.
Rectangle {
    id: tile

    /// `<sid>/camera` or `<sid>/screen`.
    property string key
    property bool small: false
    /// It is in a window of its own.
    property bool apart: false
    readonly property string sid: key.split("/")[0]
    readonly property bool screen: key.endsWith("/screen")
    readonly property bool me: sid === "me"
    readonly property var person: Phone.person(sid)
    readonly property bool shows: video.size.width > 0
    readonly property bool speaks: !screen && person.speaking === true

    radius: 12
    color: screen ? "#000000" : Theme.raised
    Accessible.role: Accessible.Grouping
    Accessible.name: label.text + ". " + [speaks ? qsTr("speaks") : "", !screen && !person.audio ? qsTr("Microphone off") : "", person.hand && !screen ? qsTr("Raises a hand") : ""].filter(t => t).join(", ")

    Avatar {
        visible: !tile.shows && !tile.screen
        anchors.centerIn: parent
        width: Math.max(28, Math.min(96, tile.height * 0.42))
        height: width
        name: tile.person.nick || "?"
        colorIndex: Phone.color(tile.person.nick || "")
    }
    Label {
        visible: !tile.shows && tile.screen
        anchors.centerIn: parent
        text: tile.me ? qsTr("Your screen is being recorded…") : qsTr("The screen is on its way…")
        color: "#C8CDD8"
    }
    Video {
        id: video
        anchors.fill: parent
        anchors.margins: 1
        visible: tile.shows
        source: tile.key
        fill: !tile.screen
        mirrored: tile.me && !tile.screen
    }
    // Rounds the corners of the picture.
    Rectangle {
        visible: tile.radius > 0
        anchors.fill: parent
        anchors.margins: -5
        radius: tile.radius + 5
        color: "transparent"
        border.width: 6
        border.color: Theme.background
    }
    Rectangle {
        anchors.fill: parent
        radius: parent.radius
        color: "transparent"
        border.width: tile.speaks ? 3 : 0
        border.color: Theme.ok
    }
    HoverHandler { id: hover }
    TapHandler { onDoubleTapped: if (tile.shows) Phone.large = tile.key }

    Rectangle {
        anchors.left: parent.left
        anchors.bottom: parent.bottom
        anchors.margins: tile.small ? 4 : 8
        width: Math.min(words.implicitWidth + 14, parent.width - 16)
        height: words.implicitHeight + 6
        radius: 7
        color: Qt.rgba(0.05, 0.06, 0.08, 0.72)
        RowLayout {
            id: words
            anchors.fill: parent
            anchors.leftMargin: 7
            anchors.rightMargin: 7
            spacing: 5
            Icon { visible: !tile.screen && !!tile.person.hand; name: "hand"; size: 14; color: "#F4BB55" }
            Icon { visible: !tile.screen && !tile.person.audio; name: "microphone-off"; size: 14; color: "#FF8A97" }
            Icon { visible: !tile.me && tile.person.connected === false; name: "warning"; size: 14; color: "#F4BB55" }
            Label {
                id: label
                Layout.fillWidth: true
                text: tile.me ? (tile.screen ? qsTr("Your screen") : qsTr("You")) : tile.screen ? qsTr("Screen of %1").arg(tile.person.nick) : tile.person.nick
                color: "#F1F3F6"
                font.pixelSize: Theme.small
                wrapMode: Text.NoWrap
                elide: Text.ElideRight
            }
        }
    }

    component Small: IconButton {
        size: 16
        color: "#F1F3F6"
        background: Rectangle {
            radius: 7
            color: Qt.rgba(0.05, 0.06, 0.08, parent.hovered ? 0.9 : 0.72)
            border.width: parent.visualFocus ? 2 : 0
            border.color: Theme.secondary
        }
        // Always bright: what is behind it is a picture.
        contentItem: Item { Icon { anchors.centerIn: parent; name: parent.parent.symbol; size: 16; color: parent.parent.checked ? "#FF9A75" : "#F1F3F6" } }
    }
    Row {
        id: tools
        readonly property bool wanted: hover.hovered || menu.visible || Array.from(children).some(child => child.visualFocus)
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: 6
        spacing: 4
        visible: !tile.small
        opacity: wanted ? 1 : 0
        Small {
            visible: tile.screen && !tile.me
            symbol: Phone.hushed[tile.sid] ? "speaker-off" : "speaker"
            text: Phone.hushed[tile.sid] ? qsTr("Play the sound of this screen") : qsTr("Turn off the sound of this screen")
            onClicked: Phone.hush(tile.sid, !Phone.hushed[tile.sid])
        }
        Small {
            visible: !tile.apart
            symbol: "pin"
            checked: Phone.pinned === tile.key
            text: checked ? qsTr("Show all again") : qsTr("Show large")
            onClicked: Phone.pinned = checked ? "" : tile.key
        }
        Small {
            visible: tile.shows
            symbol: "maximize"
            text: qsTr("Fill the whole screen")
            onClicked: Phone.large = tile.key
        }
        Small {
            visible: tile.shows && !tile.apart
            symbol: "window"
            text: qsTr("In a window of its own")
            onClicked: Phone.apart = tile.key
        }
        Small {
            visible: !tile.me && !tile.screen
            symbol: "more"
            text: qsTr("More about %1").arg(tile.person.nick)
            onClicked: menu.open()
        }
    }
    Popup {
        id: menu
        y: 42
        x: parent.width - width - 6
        padding: 8
        background: Rectangle { radius: 10; color: Theme.surface; border.color: Theme.border }
        contentItem: ColumnLayout {
            spacing: 6
            readonly property bool moderates: !!Phone.active && Phone.active.moderator === true
            Label { text: loud.label; font.pixelSize: Theme.small; color: Theme.muted }
            Level {
                id: loud
                Layout.fillWidth: true
                Layout.preferredWidth: 220
                label: qsTr("How loud %1 is for you").arg(tile.person.nick || "")
                most: 200
                step: 10
                value: Phone.volumes[tile.sid] === undefined ? 100 : Phone.volumes[tile.sid]
                onChosen: value => Phone.volume(tile.sid, value)
            }
            TextButton { visible: parent.moderates; Layout.fillWidth: true; text: tile.person.muted ? qsTr("Let speak again") : qsTr("Mute"); onClicked: { menu.close(); Phone.act({ call: "mute", nick: tile.person.nick, on: !tile.person.muted }); } }
            TextButton { visible: parent.moderates; Layout.fillWidth: true; kind: "danger"; text: qsTr("Remove from the call"); onClicked: { menu.close(); Phone.act({ call: "remove", nick: tile.person.nick, ban: false }); } }
            TextButton { visible: parent.moderates; Layout.fillWidth: true; kind: "danger"; text: qsTr("Ban from the call"); onClicked: { menu.close(); Phone.act({ call: "remove", nick: tile.person.nick, ban: true }); } }
        }
    }
}
