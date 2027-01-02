import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts
import "."

// Joins a channel, or opens a conversation with somebody.
Dialog {
    id: dialog

    readonly property bool channel: /^[#&+!]/.test(name.text.trim())

    property bool needsKey: false
    /// Somebody gave a link instead of a name.
    readonly property bool isLink: /^ircs?:\/\//i.test(name.text.trim())
    property string problem: ""

    signal linkRequested(string link)
    signal cameraRequested

    title: qsTr("Join or write to somebody")
    preferredWidth: 420

    /// With a channel, only its key is missing.
    function begin(which) {
        name.text = which || "#";
        key.text = "";
        needsKey = !!which;
        problem = "";
        open();
        (which ? key : name).input.forceActiveFocus();
    }
    function go() {
        const target = name.text.trim();
        if (isLink) {
            close();
            linkRequested(target);
            return;
        }
        if (!target || target === "#" || /\s/.test(target))
            return;
        const text = channel ? "/join " + target + (key.text ? " " + key.text : "") : "/msg " + target;
        Ferrix.ask("send", { id: Ferrix.network.id + "/", text: text });
        close();
    }

    Field { id: name; label: qsTr("Channel or name"); hint: qsTr("Channels start with #. An invitation, as in ircs://…, works as well."); onAccepted: dialog.go() }
    Field { id: key; visible: dialog.channel; label: qsTr("Key, if the channel needs one"); hint: dialog.needsKey ? qsTr("The server wants the right key for this channel.") : ""; secret: true; onAccepted: dialog.go() }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }
    Flow {
        visible: !dialog.needsKey
        Layout.fillWidth: true
        spacing: 8
        TextButton { text: qsTr("QR code from a picture…"); onClicked: { dialog.problem = ""; pictures.open(); } }
        TextButton { text: qsTr("QR code with the camera…"); onClicked: { dialog.close(); dialog.cameraRequested(); } }
    }
    FileDialog {
        id: pictures
        title: qsTr("Picture with a QR code")
        nameFilters: [qsTr("Pictures") + " (*.png *.jpg *.jpeg *.webp *.gif)"]
        onAccepted: Ferrix.ask("scan", { file: selectedFile.toString() })
    }
    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "scanned")
                return;
            if (event.text) {
                dialog.close();
                dialog.linkRequested(event.text);
            } else {
                dialog.problem = qsTr("There is no QR code in this picture that Ferrix can read.");
            }
        }
    }
    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: dialog.isLink ? qsTr("Open") : dialog.channel ? qsTr("Join") : qsTr("Write"); kind: "primary"; onClicked: dialog.go() }
    ]
}
