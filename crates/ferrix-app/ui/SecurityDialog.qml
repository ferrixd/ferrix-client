import QtQuick
import QtQuick.Layouts
import "."

// What protects the connection, and what does not.
Dialog {
    id: dialog

    readonly property var network: Ferrix.network
    readonly property var security: Ferrix.security(network)
    readonly property var tls: network ? network.tls : null

    title: qsTr("Security")

    RowLayout {
        spacing: 14
        Icon { name: dialog.security.icon; color: dialog.security.color; size: 40 }
        Label { Layout.fillWidth: true; text: dialog.security.name; font.pixelSize: Theme.large; font.weight: Font.DemiBold }
    }
    Label { Layout.fillWidth: true; text: dialog.security.text; color: Theme.muted }

    component Detail: RowLayout {
        property string label
        property string value
        visible: value !== ""
        spacing: 10
        Label { text: parent.label; color: Theme.muted; Layout.preferredWidth: 150; Layout.alignment: Qt.AlignTop; font.pixelSize: Theme.small }
        TextEdit {
            Layout.fillWidth: true
            readOnly: true
            selectByMouse: true
            wrapMode: TextEdit.Wrap
            text: parent.value
            color: Theme.text
            font.pixelSize: Theme.small
            Accessible.name: text
        }
    }
    ColumnLayout {
        Layout.fillWidth: true
        spacing: 8
        Detail { label: qsTr("Server"); value: dialog.network ? dialog.network.config.host + ":" + dialog.network.config.port : "" }
        Detail { label: qsTr("Account"); value: dialog.network ? Ferrix.account(dialog.network) || qsTr("Guest") : "" }
        Detail { label: qsTr("Way to the server"); value: !dialog.network || !dialog.network.proxied ? qsTr("direct") : Ferrix.settings.network.proxy.kind === "tor" ? qsTr("through Tor") : qsTr("through the proxy") }
        Detail { label: qsTr("Own certificate (SHA-256)"); value: dialog.network ? dialog.network.certificate || "" : "" }
        Detail { label: qsTr("Encryption"); value: dialog.tls ? "TLS " + dialog.tls.version + ", " + dialog.tls.cipher : "" }
        Detail { label: qsTr("Key exchange"); value: dialog.tls ? dialog.tls.group : "" }
        Detail {
            label: qsTr("Identity")
            value: !dialog.tls ? "" : dialog.network.config.pin ? qsTr("You have confirmed this certificate yourself") : qsTr("Confirmed by a trusted authority")
        }
        Detail { label: qsTr("Certificate (SHA-256)"); value: dialog.tls ? dialog.tls.fingerprint || "" : "" }
        Detail { label: qsTr("Features in use"); value: dialog.network ? dialog.network.caps.join(", ") : "" }
    }
}
