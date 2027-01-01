import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// Asks whether a certificate that nobody vouches for is the right one.
Dialog {
    id: dialog

    property var network: null
    readonly property var problem: network && network.problem ? network.problem : ({})
    readonly property bool changed: problem.reason === "changed"

    title: qsTr("Is this the right server?")

    function begin(what) {
        network = what;
        compared.checked = false;
        open();
    }

    Label {
        Layout.fillWidth: true
        text: dialog.network ? qsTr("Ferrix stopped connecting to %1.").arg(dialog.network.config.host) + " " + Ferrix.certificateReason(dialog.problem.reason) : ""
    }
    RowLayout {
        spacing: 8
        Icon { name: "check"; color: Theme.ok; size: 18 }
        Label { Layout.fillWidth: true; text: qsTr("Your password and your messages were not sent.") }
    }
    Label {
        visible: !!dialog.problem.detail
        Layout.fillWidth: true
        text: dialog.problem.detail || ""
        color: Theme.muted
        font.pixelSize: Theme.small
    }
    Rectangle {
        visible: !!dialog.problem.fingerprint
        Layout.fillWidth: true
        implicitHeight: shown.implicitHeight + 24
        radius: 10
        color: Theme.background
        ColumnLayout {
            id: shown
            anchors.fill: parent
            anchors.margins: 12
            Label { text: qsTr("Fingerprint of the certificate (SHA-256)"); color: Theme.muted; font.pixelSize: Theme.small }
            TextEdit {
                Layout.fillWidth: true
                readOnly: true
                selectByMouse: true
                wrapMode: TextEdit.WrapAnywhere
                text: dialog.problem.fingerprint || ""
                color: Theme.text
                font.family: "monospace"
                font.pixelSize: Theme.fontSize
                Accessible.name: text
            }
        }
    }
    Label {
        Layout.fillWidth: true
        color: dialog.changed ? Theme.error : Theme.muted
        text: dialog.changed ? qsTr("If the operator has not told you about a new certificate, do not go on.") : qsTr("Ask the operator of the server for the fingerprint, in another way than over this connection, and compare it.")
    }
    Toggle {
        id: compared
        visible: !!dialog.problem.fingerprint
        text: qsTr("I have compared the fingerprint, and it is the same")
    }

    buttons: [
        TextButton { text: qsTr("Do not connect"); onClicked: dialog.close() },
        TextButton {
            visible: !!dialog.problem.fingerprint
            enabled: compared.checked
            kind: dialog.changed ? "danger" : "primary"
            text: qsTr("Trust this certificate")
            onClicked: {
                Ferrix.ask("trust", { id: dialog.network.id, fingerprint: dialog.problem.fingerprint });
                dialog.close();
            }
        }
    ]
}
