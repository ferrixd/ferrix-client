import QtQuick
import QtQuick.Layouts
import "."

// The devices of the account that read encrypted messages.
ColumnLayout {
    id: section

    readonly property var keys: Ferrix.network && Ferrix.network.keys || ({ status: "off", waiting: 0 })
    property var devices: null
    property string doing: ""
    property string problem: ""
    property string news: ""
    /// The device that is renamed or removed now, and whether all is reset.
    property string renamed: ""
    property string removed: ""
    property bool starting: false

    visible: keys.status !== "off" && keys.status !== "guest"
    spacing: 10

    function begin() {
        devices = null;
        doing = problem = news = renamed = removed = "";
        starting = false;
        look();
    }
    function look() {
        if (visible)
            Ferrix.question({ ask: "keys", key: "devices" });
    }
    function change(what, details) {
        if (doing)
            return;
        doing = what;
        problem = news = "";
        Ferrix.question(Object.assign({ ask: "keys", key: what }, details));
    }

    Connections {
        target: Ferrix
        enabled: section.visible
        function onHappened(event) {
            if (event.what !== "answer" || !Ferrix.network || event.network !== Ferrix.network.id)
                return;
            if (event.answer === "key-devices") {
                section.devices = event.devices;
            } else if (event.answer === "keys-changed") {
                section.look();
            } else if (event.answer === "done" && event.about === "key-" + section.doing) {
                section.doing = section.renamed = section.removed = "";
                section.starting = false;
                if (event.outcome !== "done")
                    section.problem = Ferrix.refusal(event);
                else if (event.code === "wrong-code")
                    section.problem = qsTr("That is not the code of this device.");
                else if (event.about === "key-approve")
                    section.news = qsTr("Sent: the device can read as soon as it has checked the code.");
                section.look();
            }
        }
    }
    onKeysChanged: look()

    Label { text: qsTr("Encrypted messages"); font.pixelSize: Theme.large; font.weight: Font.DemiBold; Accessible.role: Accessible.Heading }
    Label {
        Layout.fillWidth: true
        color: section.keys.status === "ready" ? Theme.muted : Theme.warning
        text: section.keys.status === "ready" ? qsTr("This device can read and write encrypted messages. New devices see no older ones.") : Ferrix.unsealed(section.keys.status, "")
    }
    Label { visible: section.keys.status === "failed" && text !== ""; Layout.fillWidth: true; color: Theme.muted; font.pixelSize: Theme.small; text: section.keys.problem || "" }
    Label { visible: text !== ""; Layout.fillWidth: true; text: section.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }
    Label { visible: text !== ""; Layout.fillWidth: true; text: section.news; color: Theme.ok; Accessible.role: Accessible.AlertMessage }

    Rectangle {
        visible: section.keys.status === "pending" && !!section.keys.code
        Layout.fillWidth: true
        implicitHeight: own.implicitHeight + 24
        radius: 10
        color: Theme.raised
        ColumnLayout {
            id: own
            anchors.fill: parent
            anchors.margins: 12
            spacing: 4
            Label { text: qsTr("Code of this device"); color: Theme.muted; font.pixelSize: Theme.small }
            TextEdit { readOnly: true; selectByMouse: true; text: section.keys.code || ""; color: Theme.text; font.family: "monospace"; font.pixelSize: Theme.large; font.weight: Font.Bold; Accessible.name: text }
            Label { Layout.fillWidth: true; color: Theme.muted; font.pixelSize: Theme.small; text: qsTr("Open “Account and devices” on a device that can already read your messages and enter this code there. No such device left? Start over below.") }
        }
    }

    Repeater {
        model: section.devices || []
        ColumnLayout {
            id: device
            required property var modelData
            readonly property bool own: modelData.state === "this"
            spacing: 6
            RowLayout {
                spacing: 10
                Icon { name: device.modelData.state === "pending" ? "clock" : device.modelData.state === "foreign" ? "warning" : "lock"; size: 16; color: device.modelData.state === "pending" ? Theme.warning : device.modelData.state === "foreign" ? Theme.error : Theme.ok }
                ColumnLayout {
                    spacing: 0
                    Label { Layout.fillWidth: true; text: device.modelData.name || (device.own ? qsTr("This device") : qsTr("Another device of your account")); font.weight: device.own ? Font.DemiBold : Font.Normal }
                    Label {
                        Layout.fillWidth: true
                        color: device.modelData.state === "foreign" ? Theme.error : Theme.muted
                        font.pixelSize: Theme.small
                        text: device.own ? qsTr("This device") : device.modelData.state === "approved" ? qsTr("Can read your messages") : device.modelData.state === "pending" ? qsTr("Waits for approval") : qsTr("Has another key: remove it if you do not know it")
                    }
                }
                TextButton {
                    visible: section.keys.status === "ready" && (device.own || device.modelData.state === "approved")
                    text: qsTr("Rename")
                    onClicked: {
                        section.removed = "";
                        section.renamed = section.renamed === device.modelData.device ? "" : device.modelData.device;
                        name.text = device.modelData.name;
                    }
                }
                TextButton {
                    visible: section.keys.status === "ready" && !device.own
                    text: qsTr("Remove")
                    onClicked: {
                        section.renamed = "";
                        section.removed = section.removed === device.modelData.device ? "" : device.modelData.device;
                    }
                }
            }
            RowLayout {
                visible: device.modelData.state === "pending" && section.keys.status === "ready"
                spacing: 8
                Field { id: code; label: qsTr("Code the new device shows"); onAccepted: approve.clicked() }
                TextButton { id: approve; text: qsTr("Approve"); kind: "primary"; Layout.alignment: Qt.AlignVCenter; enabled: !section.doing && code.text.trim() !== ""; onClicked: if (enabled) section.change("approve", { device: device.modelData.device, code: code.text.trim() }) }
            }
            RowLayout {
                visible: section.renamed === device.modelData.device
                spacing: 8
                Field { id: name; label: qsTr("Name of the device"); hint: qsTr("Only your devices see it."); onAccepted: rename.clicked() }
                TextButton { id: rename; text: qsTr("Rename"); kind: "primary"; Layout.alignment: Qt.AlignVCenter; enabled: !section.doing && name.text.trim() !== ""; onClicked: if (enabled) section.change("rename", { device: device.modelData.device, name: name.text.trim() }) }
            }
            RowLayout {
                visible: section.removed === device.modelData.device
                spacing: 8
                Label { Layout.fillWidth: true; color: Theme.warning; text: qsTr("It reads no new messages then. If it was stolen, start over instead: it knows your key.") }
                TextButton { text: qsTr("Remove"); kind: "danger"; enabled: !section.doing; onClicked: section.change("remove", { device: device.modelData.device }) }
            }
        }
    }

    TextButton { visible: section.keys.status === "removed"; text: qsTr("Set up again"); kind: "primary"; enabled: !section.doing; onClicked: section.change("rejoin", {}) }
    TextButton {
        text: section.starting ? qsTr("Really start over") : qsTr("Start over with a new key")
        kind: "danger"
        enabled: !section.doing && section.keys.status !== "starting"
        onClicked: section.starting ? section.change("reset", {}) : section.starting = true
    }
    Label { Layout.fillWidth: true; color: section.starting ? Theme.warning : Theme.muted; font.pixelSize: Theme.small; text: section.starting ? qsTr("Your other devices are removed, and the people you write to have to accept your new key.") : qsTr("Removes all other devices. The people you write to are told that your key has changed.") }
}
