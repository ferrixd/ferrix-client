import QtQuick
import QtQuick.Layouts
import chat.ferrix.video
import "."

// Shows what the camera sees, to share a photo or to read a QR code.
Dialog {
    id: dialog

    /// Where the photo goes; empty to look for a code.
    property string place: ""
    property string trouble: ""
    readonly property bool scanning: place === ""
    readonly property bool ready: video.size.width > 0

    /// What a code says.
    signal scanned(string text)

    title: scanning ? qsTr("Read a QR code") : qsTr("Take a photo")
    preferredWidth: 560

    function begin(conversation) {
        place = conversation;
        trouble = "";
        open();
        Ferrix.ask("look", { look: { audio: false, video: true } });
    }
    // The camera must not stay on.
    onClosed: Ferrix.ask("look", { look: null })

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what === "device-trouble") {
                dialog.trouble = Phone.trouble(event.device, event.detail);
            } else if (event.what === "scanned" && event.text) {
                dialog.close();
                dialog.scanned(event.text);
            }
        }
    }
    Timer {
        running: dialog.visible && dialog.scanning && dialog.ready
        interval: 400
        repeat: true
        onTriggered: Ferrix.ask("scan", { file: null })
    }

    Rectangle {
        Layout.fillWidth: true
        Layout.preferredHeight: width * 9 / 16
        radius: 12
        color: Theme.raised
        Video {
            id: video
            anchors.fill: parent
            source: dialog.visible ? "me/camera" : ""
            // A code in a mirror cannot be lined up by hand, but a face can.
            mirrored: false
        }
        Label {
            anchors.centerIn: parent
            visible: !dialog.ready && !dialog.trouble
            color: Theme.muted
            text: qsTr("The camera is turned on…")
        }
    }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.trouble; color: Theme.error; Accessible.role: Accessible.AlertMessage }
    Label { visible: dialog.scanning; Layout.fillWidth: true; text: qsTr("Hold the code in front of the camera."); color: Theme.muted }

    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton {
            visible: !dialog.scanning
            text: qsTr("Share the photo")
            kind: "primary"
            enabled: dialog.ready
            onClicked: {
                Ferrix.ask("photo", { id: dialog.place });
                dialog.close();
            }
        }
    ]
}
