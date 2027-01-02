import QtQuick
import QtQuick.Layouts
import "."

// A link to this channel, also as a code for the camera of a phone.
Dialog {
    id: dialog

    readonly property var network: Ferrix.network
    property string channel: ""
    property string key: ""
    readonly property string link: network ? "ircs://" + (network.config.host.includes(":") ? "[" + network.config.host + "]" : network.config.host) + ":" + network.config.port + "/" + encodeURIComponent(channel) + (withKey.checked && key ? "?key=" + encodeURIComponent(key) : "") : ""
    readonly property string code: visible && link ? Ferrix.drawCode(link) : ""

    title: qsTr("Invitation to %1").arg(channel)
    preferredWidth: 440

    function begin(key) {
        channel = Ferrix.current.name;
        dialog.key = key || "";
        withKey.checked = false;
        open();
    }

    Image {
        visible: dialog.code !== ""
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: 260
        Layout.preferredHeight: 260
        source: dialog.code
        smooth: false
        Accessible.role: Accessible.Graphic
        Accessible.name: qsTr("QR code with the link")
    }
    Field { id: text; label: qsTr("Link"); text: dialog.link; input.readOnly: true }
    Toggle {
        id: withKey
        visible: dialog.key !== ""
        text: qsTr("With the password of the channel")
        hint: qsTr("Then whoever sees the link can join.")
    }
    Label {
        Layout.fillWidth: true
        color: Theme.muted
        font.pixelSize: Theme.small
        text: qsTr("Ferrix and many other IRC programs open such links. Ferrix also reads the code: with “Open an invitation”.")
    }
    buttons: [
        TextButton { text: qsTr("Close"); visible: !Ferrix.device.phone; onClicked: dialog.close() },
        TextButton { text: qsTr("Share"); visible: Ferrix.device.phone; onClicked: Ferrix.askDevice("share", { text: dialog.link }) },
        TextButton {
            text: qsTr("Copy the link")
            kind: "primary"
            onClicked: {
                text.input.selectAll();
                text.input.copy();
                text.input.deselect();
            }
        }
    ]
}
