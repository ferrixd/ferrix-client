import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import "."

// Makes an account on a server, with a passkey or a password, or a new password
// for one, or logs in with a passkey.
Dialog {
    id: dialog

    /// The network as it is set up so far.
    property var config: ({})
    /// `ask`, `register`, `verify`, `adding`, `recovery`, `forgot`, `reset`, `own`
    /// (looks for a passkey on this device) or `passkey` (on others).
    property string step: "ask"
    /// What comes after the server has said what it wants.
    property string goal: "register"
    property var terms: null
    property bool waiting: false
    /// Whether the new account gets a passkey, and whether Ferrix keeps it.
    property bool byPasskey: true
    property bool own: true
    /// The password of an account with a passkey, for emergencies.
    property string code: ""
    /// The login that the server gave for the passkey.
    property var login: null
    /// The system asks for its passkeys itself, and knows more than keys with USB.
    readonly property bool system: Qt.platform.os === "windows"
    readonly property bool withPasskey: byPasskey && !!terms && terms.passkeys
    property string problem: ""
    /// A certificate that somebody has to check first, or null.
    property var certificate: null
    readonly property string touch: system ? qsTr("Follow the window of the system.") : qsTr("Plug in the key and touch it when it blinks.")
    readonly property bool sets: step === "register" || step === "reset"
    readonly property int shortest: terms ? terms.minPassword : 0
    readonly property bool valid: {
        if (waiting || (!["passkey", "recovery"].includes(step) && !account.text.trim()) || /\s/.test(account.text.trim()))
            return false;
        if (sets && !(step === "register" && withPasskey) && (!password.text || password.problem || again.text !== password.text))
            return false;
        if (step === "register" && terms && terms.emailRequired && !email.text.trim())
            return false;
        return (step !== "verify" && step !== "reset") || mailed.text.trim() !== "";
    }

    /// The account exists: with its name, its password or what the server gave
    /// for the passkey, and the certificate that was confirmed on the way.
    signal finished(string account, string secret, bool passkey, var pin)

    title: goal === "passkey" ? qsTr("Log in to %1 with a passkey").arg(config.host || "") : goal === "register" ? qsTr("Make an account on %1").arg(config.host || "") : qsTr("New password for %1").arg(config.host || "")
    preferredWidth: 460
    // Nobody may miss the password of an account that is there already.
    closePolicy: step === "adding" || step === "recovery" ? Controls.Popup.NoAutoClose : Controls.Popup.CloseOnEscape

    function begin(what, how, name, passkey) {
        config = Object.assign({}, what);
        goal = how;
        step = "ask";
        terms = null;
        problem = "";
        certificate = login = null;
        code = "";
        byPasskey = passkey;
        own = true;
        account.text = name;
        for (const field of [email, mailed, password, again, pin])
            field.text = "";
        open();
        send({ step: "ask" });
    }
    function send(what) {
        waiting = true;
        problem = "";
        Ferrix.ask("enroll", { config: config, step: what });
    }
    function go() {
        if (!valid)
            return;
        const name = account.text.trim();
        switch (step) {
        case "register":
            if (withPasskey && !code)
                code = Ferrix.recoveryCode();
            if (withPasskey && !code) {
                problem = qsTr("The system gives no random numbers.");
                return;
            }
            return send({ step: "register", account: name, email: email.text.trim(), password: withPasskey ? code : password.text });
        case "adding": return add();
        case "recovery": return end();
        case "passkey": return send({ step: "passkey", account: name, pin: pin.text });
        case "verify": return send({ step: "verify", account: name, code: mailed.text.trim() });
        case "forgot": return send({ step: "forgot", account: name });
        case "reset": return send({ step: "reset", account: name, code: mailed.text.trim(), password: password.text });
        }
    }
    /// The account is there, and gets its passkey.
    function add() {
        step = "adding";
        send({ step: "add-passkey", account: account.text.trim(), password: code, name: own ? qsTr("Ferrix") : qsTr("Security key"), pin: own ? "" : pin.text, own: own });
    }
    /// Without the passkey, the password is there as well.
    function end() {
        const name = login ? login.account : account.text.trim(), secret = login ? login.token : code, passkey = !!login;
        step = "ask";
        finished(name, secret, passkey, config.pin || null);
        close();
    }
    onClosed: {
        // The account exists, however this is closed.
        if (step === "recovery")
            end();
        waiting = false;
        login = null;
        code = password.text = again.text = pin.text = "";
    }

    Connections {
        target: Ferrix
        enabled: dialog.visible && dialog.waiting
        function onHappened(event) {
            if (event.what !== "enrolled" || event.host !== dialog.config.host)
                return;
            dialog.waiting = false;
            if (event.problem) {
                if (event.problem.kind === "certificate" && event.problem.fingerprint) {
                    dialog.certificate = event.problem;
                } else {
                    const words = Ferrix.problem(event.problem);
                    dialog.problem = [words.title, words.text, words.detail].filter(t => t).join(" ");
                }
                return;
            }
            if (event.login) {
                dialog.login = event.login;
                if (dialog.goal === "register")
                    dialog.step = "recovery";
                else
                    dialog.end();
                return;
            }
            if (event.terms) {
                dialog.terms = event.terms;
                dialog.step = dialog.goal;
                if (dialog.goal === "register" && !event.terms.open)
                    dialog.problem = qsTr("This server does not let anybody make an account here. Ask its operator.");
                else if (dialog.goal === "passkey" && !event.terms.passkeys)
                    dialog.problem = qsTr("This server has no passkeys.");
                else if (dialog.goal === "passkey") {
                    // The one on this device needs nothing more from anybody.
                    dialog.step = "own";
                    dialog.send({ step: "passkey", account: account.text.trim(), own: true });
                } else
                    (account.text && dialog.goal === "register" ? dialog.withPasskey ? email : password : account).input.forceActiveFocus();
                return;
            }
            if (event.result.outcome !== "done") {
                if (dialog.step === "own") {
                    dialog.step = "passkey";
                    if (event.result.code === "NONE_HERE") {
                        if (!dialog.system)
                            pin.input.forceActiveFocus();
                        return;
                    }
                }
                dialog.problem = Ferrix.refusal(event.result);
                // With the account there, only the mail is missing.
                if (event.result.code === "DELIVERY_FAILED")
                    dialog.step = "verify";
                return;
            }
            if (dialog.step === "forgot") {
                dialog.step = "reset";
                mailed.input.forceActiveFocus();
            } else if (event.result.code === "VERIFICATION_REQUIRED") {
                dialog.step = "verify";
                mailed.input.forceActiveFocus();
            } else if (dialog.goal === "register" && dialog.withPasskey) {
                dialog.add();
            } else {
                dialog.finished(account.text.trim(), password.text, false, dialog.config.pin || null);
                dialog.close();
            }
        }
    }

    Label {
        visible: ["ask", "own"].includes(dialog.step) && dialog.waiting
        text: dialog.step === "own" ? qsTr("Looking for a passkey on this device…") : qsTr("Asking the server…")
        color: Theme.muted
    }
    ColumnLayout {
        visible: !!dialog.certificate
        spacing: 10
        Label { Layout.fillWidth: true; text: qsTr("The identity of the server is not confirmed"); font.weight: Font.DemiBold }
        Label { Layout.fillWidth: true; color: Theme.muted; text: dialog.certificate ? Ferrix.certificateReason(dialog.certificate.reason) + " " + qsTr("Ask the operator of the server for the fingerprint, in another way than over this connection, and compare it.") : "" }
        Label { Layout.fillWidth: true; text: dialog.certificate ? dialog.certificate.fingerprint : ""; font.family: "monospace"; wrapMode: Text.WrapAnywhere }
        TextButton {
            text: qsTr("It is the right one")
            onClicked: {
                dialog.config = Object.assign({}, dialog.config, { pin: dialog.certificate.fingerprint });
                dialog.certificate = null;
                dialog.send({ step: "ask" });
            }
        }
    }
    ColumnLayout {
        visible: !["ask", "own", "recovery"].includes(dialog.step) && !(dialog.goal === "register" && dialog.terms && !dialog.terms.open)
        spacing: 12
        Label {
            Layout.fillWidth: true
            color: Theme.muted
            visible: text !== ""
            text: dialog.step === "adding" && dialog.waiting && dialog.own ? qsTr("The account is there. Making the passkey…") : ["passkey", "adding"].includes(dialog.step) && dialog.waiting ? dialog.touch : dialog.step === "adding" ? qsTr("The account is there, but it has no passkey yet.") : dialog.step === "passkey" ? dialog.system ? qsTr("There is no passkey for this server in Ferrix yet. Windows shows the others: those of Windows Hello, of a phone, or of a security key.") : qsTr("There is no passkey for this server on this device yet. Take a security key with USB. Or log in with the password once: under “Account and devices” you can then make a passkey for this device.") : dialog.step === "verify" ? qsTr("The server has sent a code to your e-mail address.") : dialog.step === "forgot" ? qsTr("The server sends a code to the e-mail address of the account, if it has one.") : dialog.step === "reset" ? qsTr("If the account has an e-mail address, a code is on its way.") : ""
        }
        Field { id: account; visible: dialog.step !== "adding"; label: dialog.step === "passkey" ? qsTr("Account (optional)") : qsTr("Account"); enabled: ["register", "forgot", "passkey"].includes(dialog.step) && !dialog.waiting; onAccepted: dialog.go() }
        Choice {
            visible: dialog.step === "register" && !!dialog.terms && dialog.terms.passkeys
            label: qsTr("How to log in later")
            value: dialog.byPasskey
            options: [{ value: true, name: qsTr("With a passkey") }, { value: false, name: qsTr("With a password") }]
            hint: dialog.byPasskey ? qsTr("There is nothing to think of, and nothing that anybody could guess or steal from the server.") : ""
            onChosen: value => dialog.byPasskey = value
        }
        Choice {
            visible: (dialog.step === "register" && dialog.withPasskey) || (dialog.step === "adding" && !dialog.waiting)
            label: qsTr("Where the passkey is")
            value: dialog.own
            options: [{ value: true, name: qsTr("On this device") }, { value: false, name: dialog.system ? qsTr("Windows Hello, phone or key") : qsTr("On a security key") }]
            hint: dialog.own ? qsTr("Ferrix keeps it in its encrypted database, and in your backups.") : dialog.system ? "" : qsTr("It is plugged in over USB. You can use it on other computers as well.")
            onChosen: value => dialog.own = value
        }
        Field { id: pin; visible: !dialog.system && (dialog.step === "passkey" || (!dialog.own && ((dialog.step === "register" && dialog.withPasskey) || dialog.step === "adding"))); label: qsTr("PIN of the key"); hint: qsTr("Empty if it has a fingerprint reader."); secret: true; onAccepted: dialog.go() }
        Field { id: mailed; visible: dialog.step === "verify" || dialog.step === "reset"; label: qsTr("Code from the mail"); onAccepted: dialog.go() }
        Field {
            id: email
            visible: dialog.step === "register"
            label: dialog.terms && dialog.terms.emailRequired ? qsTr("E-mail") : qsTr("E-mail (optional)")
            hint: dialog.withPasskey ? qsTr("For a new password if you lose the passkey. Only the operator of the server can see it.") : qsTr("For a new password if you forget it. Only the operator of the server can see it.")
            onAccepted: dialog.go()
        }
        RowLayout {
            visible: dialog.sets && !(dialog.step === "register" && dialog.withPasskey)
            spacing: 10
            Field {
                id: password
                label: qsTr("Password")
                secret: true
                hint: dialog.shortest ? qsTr("At least %1 characters").arg(dialog.shortest) : ""
                problem: !text ? "" : /\s/.test(text) ? qsTr("No spaces, please.") : Array.from(text).length < dialog.shortest ? hint : ""
                onAccepted: dialog.go()
            }
            Field { id: again; label: qsTr("The same again"); secret: true; problem: text && text !== password.text ? qsTr("These are not the same.") : ""; onAccepted: dialog.go() }
        }
    }
    ColumnLayout {
        visible: dialog.step === "recovery"
        spacing: 10
        Label { Layout.fillWidth: true; text: dialog.login ? qsTr("Your account is ready, and logs in with the passkey.") : qsTr("Your account is ready, without a passkey so far. This device uses the password below."); font.weight: Font.DemiBold }
        Label { Layout.fillWidth: true; color: Theme.muted; text: qsTr("If the passkey is lost one day, this password is the way back in. Write it down and keep it in a safe place. Ferrix shows it only now.") }
        RowLayout {
            spacing: 10
            TextEdit {
                id: shown
                Layout.fillWidth: true
                text: dialog.code
                readOnly: true
                selectByMouse: true
                wrapMode: TextEdit.WrapAnywhere
                color: Theme.text
                selectionColor: Theme.secondary
                font.family: "monospace"
                font.pixelSize: Theme.fontSize
                Accessible.role: Accessible.StaticText
                Accessible.name: text
            }
            TextButton { text: qsTr("Copy"); onClicked: { shown.selectAll(); shown.copy(); shown.deselect(); } }
        }
    }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }

    buttons: [
        TextButton { visible: !["adding", "recovery"].includes(dialog.step); text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { visible: dialog.step === "adding" && !dialog.waiting; text: qsTr("Only with a password"); onClicked: dialog.step = "recovery" },
        TextButton {
            visible: dialog.step === "ask" && !dialog.waiting && !dialog.certificate
            text: qsTr("Try again")
            onClicked: dialog.send({ step: "ask" })
        },
        TextButton {
            visible: !["ask", "own"].includes(dialog.step) && !(dialog.goal === "register" && dialog.terms && !dialog.terms.open)
            text: dialog.waiting ? qsTr("Please wait…") : dialog.step === "recovery" ? qsTr("I have written it down") : dialog.step === "adding" ? qsTr("Make the passkey") : dialog.step === "passkey" ? qsTr("Log in") : dialog.step === "forgot" ? qsTr("Send the code") : dialog.step === "reset" ? qsTr("Set the password") : dialog.step === "verify" ? qsTr("Confirm") : qsTr("Make the account")
            kind: "primary"
            enabled: dialog.valid
            onClicked: dialog.go()
        }
    ]
}
