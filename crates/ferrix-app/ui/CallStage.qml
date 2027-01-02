import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// The call this person is in: pictures, and what can be done.
Rectangle {
    id: stage

    property bool mini: false
    readonly property var call: Phone.active || ({ participants: [] })
    readonly property bool tight: width < 560

    signal devicesRequested
    signal surfacesRequested
    signal inviteRequested
    signal openRequested

    color: Theme.background
    radius: mini ? 14 : 0
    border.width: mini ? 1 : 0
    border.color: Theme.border
    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Call with %1").arg(call.peer || "")

    component Control: IconButton {
        property bool off: false
        property bool lit: false
        size: stage.mini || stage.tight ? 18 : 20
        implicitWidth: stage.mini || stage.tight ? 34 : 42
        implicitHeight: implicitWidth
        color: Theme.text
        background: Rectangle {
            radius: width / 2
            color: parent.lit ? Theme.tint(Theme.ok, 0.28) : parent.off ? Theme.tint(Theme.error, 0.24) : parent.hovered ? Theme.border : Theme.raised
            border.width: parent.visualFocus ? 2 : 0
            border.color: Theme.secondary
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: stage.mini ? 8 : 10
        spacing: 8

        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            IconButton {
                visible: stage.call.status === "connected"
                symbol: stage.call.encrypted ? "lock" : "unlock"
                size: 16
                color: stage.call.encrypted ? Theme.ok : Theme.muted
                text: stage.call.encrypted ? qsTr("Encrypted from one end to the other. Details") : qsTr("Encrypted only up to the server. Details")
                onClicked: safety.open()
            }
            Label {
                text: stage.call.peer || ""
                font.weight: Font.DemiBold
                wrapMode: Text.NoWrap
                elide: Text.ElideRight
                Layout.maximumWidth: stage.width * 0.4
            }
            Label {
                Layout.fillWidth: true
                text: Phone.status
                color: stage.call.status === "reconnecting" ? Theme.warning : Theme.muted
                font.pixelSize: Theme.small
                wrapMode: Text.NoWrap
                elide: Text.ElideRight
            }
            IconButton {
                visible: !stage.mini && Phone.keys.length > 2
                symbol: Phone.layout === "grid" ? "people" : "grid"
                size: 16
                text: Phone.layout === "grid" ? qsTr("Show whoever speaks large") : qsTr("Show all with the same size")
                onClicked: Phone.layout = Phone.layout === "grid" ? "speaker" : "grid"
            }
            IconButton {
                visible: !stage.mini
                symbol: Phone.size === "full" ? "down" : "maximize"
                rotation: Phone.size === "full" ? 180 : 0
                size: 16
                text: Phone.size === "full" ? qsTr("Show the messages") : qsTr("Fill the conversation")
                onClicked: Phone.size = Phone.size === "full" ? "top" : "full"
            }
            IconButton {
                symbol: stage.mini ? "maximize" : "minimize"
                size: 16
                text: stage.mini ? qsTr("Show the call above the messages") : qsTr("Show the call in a small window")
                onClicked: {
                    if (stage.mini) {
                        Phone.size = "top";
                        stage.openRequested();
                    } else {
                        Phone.size = "mini";
                    }
                }
            }
        }

        // --- pictures ---
        Item {
            id: field
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            readonly property string main: stage.mini ? Phone.main || Phone.keys[0] || "me/camera" : Phone.main
            readonly property var rest: Phone.keys.filter(key => key !== main)
            readonly property bool strip: main !== "" && !stage.mini && rest.length > 0 && height > 200
            readonly property real stripHeight: strip ? Math.min(110, height * 0.28) : 0
            /// As many columns as make the pictures largest.
            readonly property int columns: {
                const count = Math.max(1, Phone.keys.length);
                let best = 1, size = 0;
                for (let columns = 1; columns <= count; columns++) {
                    const rows = Math.ceil(count / columns);
                    const wide = Math.min(width / columns, height / rows * 16 / 9);
                    if (wide > size) {
                        size = wide;
                        best = columns;
                    }
                }
                return best;
            }
            readonly property int rows: Math.ceil(Math.max(1, Phone.keys.length) / columns)

            Repeater {
                model: Phone.keys
                CallTile {
                    required property string modelData
                    required property int index
                    readonly property bool first: field.main === modelData
                    readonly property int place: field.rest.indexOf(modelData)
                    readonly property real across: Math.min(field.stripHeight * 1.5, (field.width + 8) / Math.max(1, field.rest.length) - 8)
                    readonly property real cell: (field.width + 8) / field.columns - 8
                    readonly property real line: (field.height + 8) / field.rows - 8
                    // The last line is in the middle, too.
                    readonly property int last: Phone.keys.length - (field.rows - 1) * field.columns
                    readonly property real shift: Math.floor(index / field.columns) === field.rows - 1 ? (field.columns - last) * (cell + 8) / 2 : 0

                    key: modelData
                    small: field.main !== "" && !first || stage.mini
                    visible: field.main === "" || first || field.strip
                    x: field.main === "" ? shift + index % field.columns * (cell + 8) : first ? 0 : place * (across + 8)
                    y: field.main === "" ? Math.floor(index / field.columns) * (line + 8) : first ? 0 : field.height - field.stripHeight
                    width: field.main === "" ? cell : first ? field.width : across
                    height: field.main === "" ? line : first ? field.height - (field.strip ? field.stripHeight + 8 : 0) : field.stripHeight
                }
            }
            // Alone so far.
            ColumnLayout {
                anchors.centerIn: parent
                visible: Phone.keys.length === 0 && field.main === "" && (!stage.call.video || stage.mini)
                spacing: 10
                Avatar {
                    Layout.alignment: Qt.AlignHCenter
                    width: Math.min(84, field.height * 0.5)
                    height: width
                    name: stage.call.peer || "?"
                    colorIndex: Phone.color(stage.call.peer || "")
                }
            }

            // --- own picture ---
            CallTile {
                id: mine
                readonly property bool alone: Phone.keys.length === 0
                readonly property bool big: field.main === key
                key: Phone.pinned === "me/screen" ? "me/screen" : "me/camera"
                small: !big && !alone
                visible: !!Phone.active && (big || (alone ? stage.call.video : !Phone.hidesMe && !stage.mini && field.height > 120))
                width: big || alone ? field.width : Math.min(190, field.width * 0.24)
                height: big || alone ? field.height : width * 9 / 16
                readonly property real edge: 8
                x: big || alone ? 0 : Phone.corner % 2 ? field.width - width - edge : edge
                y: big || alone ? 0 : Phone.corner < 2 ? edge : field.height - height - edge - (field.strip ? field.stripHeight + 8 : 0)
                z: big ? 0 : 2
                border.width: small ? 1 : 0
                border.color: Theme.border
                Behavior on x { enabled: mine.small; NumberAnimation { duration: Theme.duration } }
                Behavior on y { enabled: mine.small; NumberAnimation { duration: Theme.duration } }
                Row {
                    visible: mine.small
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 2
                    opacity: over.hovered || move.visualFocus || hide.visualFocus ? 1 : 0
                    IconButton { id: move; symbol: "move"; size: 14; text: qsTr("Move your picture to another corner"); color: "#F1F3F6"; onClicked: Phone.corner = [1, 3, 0, 2][Phone.corner] }
                    IconButton { id: hide; symbol: "close"; size: 14; text: qsTr("Hide your picture"); color: "#F1F3F6"; onClicked: Phone.hidesMe = true }
                }
                HoverHandler { id: over }
            }
        }
        Label {
            visible: stage.call.screen === true && !stage.mini
            Layout.fillWidth: true
            text: qsTr("Others see your screen.")
            color: Theme.warning
            font.pixelSize: Theme.small
            horizontalAlignment: Text.AlignHCenter
        }

        Label {
            visible: Phone.byKey && stage.call.audio === true && !stage.mini
            Layout.fillWidth: true
            text: Phone.talking ? qsTr("Others hear you now.") : Shortcuts.shown("talk") ? qsTr("Hold %1 to talk.").arg(Shortcuts.shown("talk")) : qsTr("Hold the button to talk.")
            color: Phone.talking ? Theme.ok : Theme.muted
            font.pixelSize: Theme.small
            horizontalAlignment: Text.AlignHCenter
        }

        // --- what can be done ---
        Row {
            Layout.alignment: Qt.AlignHCenter
            spacing: stage.mini || stage.tight ? 5 : 8
            Control {
                symbol: stage.call.audio ? "microphone" : "microphone-off"
                off: !stage.call.audio
                enabled: !stage.call.muted
                text: stage.call.muted ? qsTr("A moderator has muted you.") : stage.call.audio ? Shortcuts.hint(qsTr("Turn off the microphone"), "microphone") : Shortcuts.hint(qsTr("Turn on the microphone"), "microphone")
                onClicked: Phone.toggleAudio()
            }
            Control {
                visible: Phone.byKey && stage.call.audio === true
                symbol: "speaker"
                lit: Phone.talking
                text: qsTr("Hold to talk")
                onPressedChanged: Phone.talk(pressed)
            }
            Control {
                symbol: stage.call.video ? "video" : "video-off"
                off: !stage.call.video
                text: stage.call.video ? Shortcuts.hint(qsTr("Turn off the camera"), "camera") : Shortcuts.hint(qsTr("Turn on the camera"), "camera")
                onClicked: Phone.toggleVideo()
            }
            Control {
                visible: !stage.mini && stage.call.screenShare === true
                symbol: "screen"
                lit: stage.call.screen === true
                text: lit ? qsTr("Stop showing the screen") : qsTr("Show your screen…")
                onClicked: lit ? Phone.act({ call: "screen", surface: null }) : stage.surfacesRequested()
            }
            Control {
                visible: !stage.mini && stage.call.group === true
                symbol: "hand"
                lit: stage.call.hand === true
                text: lit ? Shortcuts.hint(qsTr("Lower your hand"), "hand") : Shortcuts.hint(qsTr("Raise your hand"), "hand")
                onClicked: Phone.toggleHand()
            }
            Control {
                visible: !stage.mini && stage.call.group === true
                symbol: "plus"
                text: qsTr("Invite somebody…")
                onClicked: stage.inviteRequested()
            }
            Control {
                visible: !stage.mini
                symbol: "gear"
                text: qsTr("Microphone, camera and loudspeakers…")
                onClicked: stage.devicesRequested()
            }
            Control {
                visible: !stage.mini && Phone.hidesMe
                symbol: "eye"
                text: qsTr("Show your picture again")
                onClicked: Phone.hidesMe = false
            }
            Control {
                symbol: "hang-up"
                color: "#FFFFFF"
                text: stage.call.group ? qsTr("Leave the call") : qsTr("Hang up")
                background: Rectangle { radius: width / 2; color: parent.hovered ? "#D93549" : "#BC2940"; border.width: parent.visualFocus ? 2 : 0; border.color: Theme.text }
                contentItem: Item { Icon { anchors.centerIn: parent; name: "hang-up"; size: 20; color: "#FFFFFF" } }
                onClicked: Phone.act({ call: "hang-up" })
            }
            Control {
                visible: !stage.mini && stage.call.group === true && stage.call.moderator === true
                symbol: "trash"
                text: qsTr("End the call for everybody…")
                onClicked: endAll.open()
            }
        }
    }

    Dialog {
        id: safety
        title: qsTr("Encryption of the call")
        preferredWidth: 440
        Label {
            Layout.fillWidth: true
            text: stage.call.encrypted ? qsTr("Sound and pictures are encrypted from one end to the other. Nobody in between can hear or see them, not even the server.") : stage.call.mode === "server" ? qsTr("The connection to the media server is encrypted. The server itself could hear and see the call.") : qsTr("The connection between you is encrypted. Without end-to-end encryption, a dishonest server could still listen in.")
        }
        Label {
            visible: !!stage.call.code
            Layout.fillWidth: true
            text: stage.call.code || ""
            font.family: "monospace"
            font.pixelSize: Theme.title
            horizontalAlignment: Text.AlignHCenter
        }
        Label {
            visible: !!stage.call.code
            Layout.fillWidth: true
            color: Theme.muted
            text: qsTr("Read this code to each other. If it is the same for everybody, nobody is in between.")
        }
    }
    Dialog {
        id: endAll
        title: qsTr("End the call for everybody?")
        preferredWidth: 420
        Label { Layout.fillWidth: true; text: qsTr("Everybody in the call of %1 is disconnected.").arg(stage.call.peer || "") }
        buttons: [
            TextButton { text: qsTr("Cancel"); onClicked: endAll.close() },
            TextButton { text: qsTr("End"); kind: "danger"; onClicked: { endAll.close(); Phone.act({ call: "end" }); } }
        ]
    }
}
