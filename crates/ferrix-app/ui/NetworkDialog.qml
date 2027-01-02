import QtQuick
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import "."

// Adds a network, or changes one.
Dialog {
    id: dialog

    /// The network to change, or null.
    property var network: null
    readonly property bool valid: host.text.trim() !== "" && portNumber > 0 && portNumber < 65536 && nick.text.trim() !== "" && !/\s/.test(nick.text.trim()) && (!login.checked || loginFits)
    /// How to log in: `auto`, `plain`, `scram`, `external` or `token`.
    property string method: "auto"
    property string route: "default"
    /// What happens to the certificate of this device: `keep`, `make`,
    /// `chosen` or `remove`.
    property string certificate: "keep"
    property string fingerprint: ""
    property string certificateProblem: ""
    readonly property bool byToken: method === "token"
    readonly property bool byCertificate: method === "external"
    /// Whether the secret of this way to log in is saved already.
    readonly property bool saved: !!network && hadLogin(network.config) && (network.config.method === "token") === byToken
    readonly property bool loginFits: byCertificate ? certificate === "make" || fingerprint !== "" : (byToken || account.text.trim() !== "") && (password.text !== "" || saved)
    function hadLogin(config) { return config.account !== "" || ["external", "token"].includes(config.method); }
    readonly property bool reachable: host.text.trim() !== "" && portNumber > 0 && portNumber < 65536
    /// The certificate that was confirmed while making an account.
    property var pin: null
    readonly property int portNumber: /^\d+$/.test(port.text) ? parseInt(port.text) : 0

    title: network ? qsTr("Edit network") : qsTr("Add a network")

    /// With a server that a link names, and no account there yet.
    function beginAt(place) {
        begin(null);
        host.text = place.host;
        port.text = place.port;
        channels.text = place.channels.filter(channel => !channel.key).map(channel => channel.name).join(" ");
        nick.input.forceActiveFocus();
    }

    function begin(what) {
        network = what;
        pin = null;
        const config = what ? what.config : { host: "", port: 6697, tls: true, nick: "", account: "", name: "", autoconnect: true, method: "auto", route: "default", ca_file: null };
        host.text = config.host;
        port.text = config.port;
        tls.checked = config.tls;
        nick.text = config.nick;
        login.checked = hadLogin(config);
        method = config.method;
        route = config.route;
        certificate = "keep";
        certificateProblem = "";
        fingerprint = what ? what.certificate || "" : "";
        caFile.text = config.ca_file || "";
        advanced.checked = config.method !== "auto" || config.route !== "default" || !!config.ca_file;
        account.text = config.account;
        password.text = "";
        channels.text = "";
        name.text = config.name;
        autoconnect.checked = config.autoconnect;
        remove.asked = false;
        open();
        host.input.forceActiveFocus();
    }

    /// The network as it stands in the dialog. What is not in it stays.
    function draft() {
        const config = Object.assign({}, network ? network.config : {}, {
            host: host.text.trim(), port: portNumber, tls: tls.checked, nick: nick.text.trim(),
            account: login.checked ? account.text.trim() : "", name: name.text.trim(), autoconnect: autoconnect.checked,
            method: login.checked ? method : "auto", route: route, ca_file: caFile.text.trim() || null
        });
        // What was confirmed for one server says nothing about another.
        if (network && (network.config.host !== config.host || network.config.port !== config.port))
            config.pin = null;
        return pin ? Object.assign(config, { pin: pin }) : config;
    }

    function save() {
        if (!valid)
            return;
        const config = draft();
        if (network)
            Ferrix.ask("edit-network", { id: network.id, config: config, password: password.text || (login.checked ? null : ""), certificate: certificate });
        else
            Ferrix.ask("add-network", { config: config, password: login.checked ? password.text : "", certificate: certificate, channels: channels.text.split(/[\s,]+/).filter(c => c).map(c => /^[#&+!]/.test(c) ? c : "#" + c) });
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
        Field { id: account; label: qsTr("Account"); hint: dialog.byToken || dialog.byCertificate ? qsTr("Can stay empty.") : ""; onAccepted: dialog.save() }
        Field {
            id: password
            visible: !dialog.byCertificate
            label: dialog.byToken ? qsTr("Access token") : qsTr("Password")
            hint: dialog.byToken ? qsTr("From the central login of the server. When it runs out, Ferrix needs a new one.") : ""
            secret: true
            placeholder: dialog.saved ? qsTr("unchanged") : ""
            onAccepted: dialog.save()
        }
    }
    Flow {
        Layout.fillWidth: true
        spacing: 8
        TextButton { text: qsTr("Make an account…"); visible: !dialog.saved && !dialog.byToken; enabled: dialog.reachable; onClicked: enroll.begin(dialog.draft(), "register", account.text.trim() || nick.text.trim()) }
        TextButton { text: qsTr("Log in with a passkey…"); enabled: dialog.reachable; onClicked: enroll.begin(dialog.draft(), "passkey", login.checked ? account.text.trim() : "") }
        TextButton { text: qsTr("Forgot the password?"); visible: login.checked && !dialog.byToken; enabled: dialog.reachable; onClicked: enroll.begin(dialog.draft(), "forgot", account.text.trim()) }
    }
    EnrollDialog {
        id: enroll
        onFinished: (name, secret, pin) => {
            dialog.pin = pin;
            // What comes back is a password.
            dialog.method = "auto";
            login.checked = true;
            account.text = name;
            password.text = secret;
            if (!nick.text.trim())
                nick.text = name;
            dialog.save();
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
    Toggle { id: advanced; text: qsTr("Show more settings") }
    ColumnLayout {
        visible: advanced.checked
        spacing: 14
        Choice {
            label: qsTr("Way to the server")
            hint: dialog.route === "proxy" && Ferrix.settings.network && Ferrix.settings.network.proxy.kind === "none" ? qsTr("There is no proxy in the settings yet. Until then, Ferrix does not connect here.") : qsTr("The proxy itself is in the settings of Ferrix.")
            value: dialog.route
            options: [{ value: "default", name: qsTr("As in the settings") }, { value: "direct", name: qsTr("Direct") }, { value: "proxy", name: qsTr("Only through the proxy") }]
            onChosen: value => dialog.route = value
        }
        Choice {
            visible: login.checked
            label: qsTr("How to log in")
            value: dialog.method
            options: [{ value: "auto", name: qsTr("Password") }, { value: "scram", name: qsTr("Password, never sent") }, { value: "external", name: qsTr("Certificate") }, { value: "token", name: qsTr("Access token") }].concat(dialog.method === "plain" ? [{ value: "plain", name: "PLAIN" }] : [])
            hint: dialog.method === "scram" ? qsTr("The server gets only a proof that you know it. Some servers cannot do that.") : ""
            onChosen: value => { dialog.method = value; password.text = ""; }
        }
        ColumnLayout {
            visible: dialog.byCertificate || dialog.fingerprint !== "" || dialog.certificate !== "keep"
            spacing: 6
            Label { text: qsTr("Certificate of this device") }
            Label {
                Layout.fillWidth: true
                color: dialog.certificateProblem ? Theme.error : Theme.muted
                font.pixelSize: Theme.small
                text: dialog.certificateProblem || (dialog.certificate === "make" ? qsTr("A new one is made when you save. Its fingerprint is in the security overview then; the account has to know it.") : dialog.certificate === "remove" ? qsTr("It is removed when you save.") : dialog.fingerprint || qsTr("None yet. It is easier to log in with the password first, and to add a certificate under “Account and devices”."))
            }
            Flow {
                Layout.fillWidth: true
                spacing: 8
                TextButton { text: qsTr("Make a new one"); onClicked: { dialog.certificate = "make"; dialog.fingerprint = dialog.certificateProblem = ""; } }
                TextButton { text: qsTr("From a file…"); onClicked: certificateFile.open() }
                TextButton { text: qsTr("Remove"); visible: dialog.fingerprint !== "" || dialog.certificate === "make"; onClicked: { dialog.certificate = "remove"; dialog.fingerprint = dialog.certificateProblem = ""; } }
            }
        }
        RowLayout {
            visible: tls.checked
            spacing: 10
            Field { id: caFile; label: qsTr("Own authority (PEM file)"); hint: qsTr("Only for servers whose certificate comes from an authority of your own.") }
            TextButton { text: qsTr("Choose…"); Layout.alignment: Qt.AlignVCenter; onClicked: authorityFile.open() }
        }
    }
    Dialogs.FileDialog {
        id: certificateFile
        title: qsTr("Choose a certificate with its key")
        nameFilters: [qsTr("PEM files (%1)").arg("*.pem *.crt *.cer"), qsTr("All files (%1)").arg("*")]
        onAccepted: Ferrix.ask("read-certificate", { file: selectedFile.toString() })
    }
    Dialogs.FileDialog {
        id: authorityFile
        title: qsTr("Choose the certificate of the authority")
        nameFilters: [qsTr("PEM files (%1)").arg("*.pem *.crt *.cer"), qsTr("All files (%1)").arg("*")]
        onAccepted: caFile.text = Ferrix.localPath(selectedFile)
    }
    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "certificate-read")
                return;
            dialog.certificateProblem = event.problem ? Ferrix.safeProblem(event.problem) : "";
            if (!event.problem) {
                dialog.certificate = "chosen";
                dialog.fingerprint = event.fingerprint;
            }
        }
    }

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
