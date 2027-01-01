import QtQuick
import QtQuick.Layouts
import "."

// Adds a network, or changes one.
Dialog {
    id: dialog

    /// The network to change, or null.
    property var network: null
    readonly property bool valid: host.text.trim() !== "" && portNumber > 0 && portNumber < 65536 && nick.text.trim() !== "" && !/\s/.test(nick.text.trim()) && (!login.checked || (account.text.trim() !== "" && (password.text !== "" || (network && network.config.account !== ""))))
    readonly property int portNumber: /^\d+$/.test(port.text) ? parseInt(port.text) : 0

    title: network ? qsTr("Edit network") : qsTr("Add a network")

    function begin(what) {
        network = what;
        const config = what ? what.config : { host: "", port: 6697, tls: true, nick: "", account: "", name: "", autoconnect: true };
        host.text = config.host;
        port.text = config.port;
        tls.checked = config.tls;
        nick.text = config.nick;
        login.checked = config.account !== "";
        account.text = config.account;
        password.text = "";
        channels.text = "";
        name.text = config.name;
        autoconnect.checked = config.autoconnect;
        remove.asked = false;
        open();
        host.input.forceActiveFocus();
    }

    function save() {
        if (!valid)
            return;
        // What is not in the dialog stays as it is.
        const config = Object.assign({}, network ? network.config : {}, {
            host: host.text.trim(), port: portNumber, tls: tls.checked, nick: nick.text.trim(),
            account: login.checked ? account.text.trim() : "", name: name.text.trim(), autoconnect: autoconnect.checked
        });
        if (network)
            Ferrix.ask("edit-network", { id: network.id, config: config, password: password.text || (login.checked ? null : "") });
        else
            Ferrix.ask("add-network", { config: config, password: login.checked ? password.text : "", channels: channels.text.split(/[\s,]+/).filter(c => c).map(c => /^[#&+!]/.test(c) ? c : "#" + c) });
        password.text = "";
        close();
    }

    onClosed: password.text = ""

    RowLayout {
        spacing: 10
        Field { id: host; label: qsTr("Server"); placeholder: "irc.example.org"; input.inputMethodHints: Qt.ImhUrlCharactersOnly | Qt.ImhNoAutoUppercase; onAccepted: dialog.save() }
        Field { id: port; label: qsTr("Port"); Layout.maximumWidth: 90; input.inputMethodHints: Qt.ImhDigitsOnly; problem: dialog.portNumber > 0 && dialog.portNumber < 65536 ? "" : qsTr("1 to 65535"); onAccepted: dialog.save() }
    }
    Field { id: nick; label: qsTr("Your name there"); placeholder: qsTr("Nickname"); onAccepted: dialog.save() }
    Toggle {
        id: login
        text: qsTr("I have an account on this server")
        onClicked: if (checked) { if (!account.text) account.text = nick.text; account.input.forceActiveFocus(); }
    }
    RowLayout {
        visible: login.checked
        spacing: 10
        Field { id: account; label: qsTr("Account"); onAccepted: dialog.save() }
        Field {
            id: password
            label: qsTr("Password")
            secret: true
            placeholder: dialog.network && dialog.network.config.account !== "" ? qsTr("unchanged") : ""
            onAccepted: dialog.save()
        }
    }
    Field {
        id: channels
        visible: !dialog.network
        label: qsTr("Channels to join")
        placeholder: "#ferrix #chat"
        onAccepted: dialog.save()
    }
    Field { id: name; label: qsTr("Name of the network"); placeholder: qsTr("as the server calls it"); onAccepted: dialog.save() }
    Toggle {
        id: tls
        text: qsTr("Encrypt the connection (TLS)")
        hint: checked ? "" : qsTr("Without encryption, everybody on the way can read and change everything. It also has to be allowed in the security settings.")
        onClicked: if (port.text === "6697" || port.text === "6667") port.text = checked ? "6697" : "6667"
    }
    Toggle { id: autoconnect; text: qsTr("Connect when Ferrix starts") }

    buttons: [
        TextButton {
            id: remove
            property bool asked: false
            visible: !!dialog.network
            kind: "danger"
            text: asked ? qsTr("Really remove, with all messages") : qsTr("Remove")
            onClicked: {
                if (!asked) {
                    asked = true;
                    return;
                }
                Ferrix.ask("remove-network", { id: dialog.network.id });
                dialog.close();
            }
        },
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: dialog.network ? qsTr("Save") : qsTr("Connect"); kind: "primary"; enabled: dialog.valid; onClicked: dialog.save() }
    ]
}
