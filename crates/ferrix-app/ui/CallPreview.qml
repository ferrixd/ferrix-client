import QtQuick
import QtQuick.Layouts
import chat.ferrix.video
import "."

// A look at oneself before a call begins.
Dialog {
    id: dialog

    property var target: ({ kind: "place", name: "" })
    property bool audio: true
    property bool camera: false
    property bool encrypted: true
    property real level: 0
    property bool heard: false
    property string trouble
    property bool begun: false
    readonly property var server: Phone.calls.networks[target.network] || ({ encryption: "off" })

    title: target.kind === "place" ? qsTr("Call %1").arg(target.name) : target.kind === "join" ? qsTr("Join the call in %1").arg(target.name) : qsTr("Start a call in %1").arg(target.name)
    preferredWidth: 520

    function begin(what) {
        target = what;
        audio = true;
        camera = what.video;
        encrypted = !Ferrix.settings.calls || Ferrix.settings.calls.encrypted;
        heard = false;
        begun = false;
        trouble = "";
        open();
        look();
    }
    function look() {
        level = 0;
        if (visible || opened)
            Ferrix.ask("look", { look: Phone.active ? null : { audio: audio, video: camera } });
    }
    function go() {
        const call = { call: target.kind, audio: audio, video: camera };
        for (const name of ["nick", "id", "channel"])
            if (target[name] !== undefined)
                call[name] = target[name];
        if (target.kind === "start")
            call.encrypted = encrypted;
        begun = true;
        Ferrix.ask("call", { network: target.network, call: call });
        close();
    }
    onClosed: if (!begun) Ferrix.ask("look", { look: null })

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what === "level") {
                dialog.level = event.level;
                if (event.level > 0.12)
                    dialog.heard = true;
            } else if (event.what === "device-trouble") {
                dialog.trouble = Phone.trouble(event.device, event.detail);
            }
        }
    }

    Rectangle {
        Layout.fillWidth: true
        Layout.preferredHeight: dialog.camera ? width * 9 / 16 : 96
        radius: 12
        color: Theme.raised
        Video {
            id: video
            anchors.fill: parent
            visible: dialog.camera && size.width > 0
            source: "me/camera"
            fill: true
            mirrored: true
        }
        Label {
            anchors.centerIn: parent
            visible: !video.visible
            color: Theme.muted
            text: dialog.camera ? qsTr("The camera is turned on…") : qsTr("The camera is off")
        }
    }
    RowLayout {
        visible: dialog.audio && !Phone.active
        spacing: 10
        Icon { name: "microphone"; size: 18; color: dialog.heard ? Theme.ok : Theme.muted }
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: 6
            radius: 3
            color: Theme.raised
            Accessible.ignored: true
            Rectangle { height: parent.height; radius: 3; width: parent.width * dialog.level; color: Theme.ok; Behavior on width { NumberAnimation { duration: 80 } } }
        }
        Label { text: dialog.heard ? qsTr("You can be heard") : qsTr("Say something"); color: Theme.muted; font.pixelSize: Theme.small }
    }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.trouble; color: Theme.error; Accessible.role: Accessible.AlertMessage }
    Toggle { text: qsTr("With microphone"); checked: dialog.audio; onClicked: { dialog.audio = checked; dialog.look(); } }
    Toggle { text: qsTr("With camera"); checked: dialog.camera; onClicked: { dialog.trouble = ""; dialog.camera = checked; dialog.look(); } }
    Toggle {
        visible: dialog.target.kind === "start" && dialog.server.encryption === "optional"
        text: qsTr("Encrypt from one end to the other")
        hint: qsTr("Then only people whose program can do this may join.")
        checked: dialog.encrypted
        onClicked: dialog.encrypted = checked
    }
    TextButton { visible: !devices.visible; text: qsTr("Choose devices…"); onClicked: devices.visible = true }
    CallDevices { id: devices; visible: false }
    Label {
        Layout.fillWidth: true
        color: Theme.muted
        font.pixelSize: Theme.small
        visible: text !== ""
        text: Phone.active ? qsTr("Your call with %1 ends then.").arg(Phone.active.peer) : dialog.server.encryption === "off" ? qsTr("This server does not allow calls that are encrypted from one end to the other.") : ""
    }
    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: dialog.target.kind === "place" ? qsTr("Call") : dialog.target.kind === "join" ? qsTr("Join") : qsTr("Start"); kind: "primary"; onClicked: dialog.go() }
    ]
}
