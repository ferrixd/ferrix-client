import QtQuick
import QtQuick.Layouts
import "."

// Makes an account on a server, or a new password for one, or logs in with a
// passkey.
Dialog {
    id: dialog

    /// The network as it is set up so far.
    property var config: ({})
    /// `ask`, `register`, `verify`, `forgot`, `reset` or `passkey`.
    property string step: "ask"
    /// What comes after the server has said what it wants.
    property string goal: "register"
    property var terms: null
    property bool waiting: false
    property string problem: ""
    /// A certificate that somebody has to check first, or null.
    property var certificate: null
    readonly property bool sets: step === "register" || step === "reset"
    readonly property int shortest: terms ? terms.minPassword : 0
    readonly property bool valid: {
        if (waiting || (step !== "passkey" && !account.text.trim()) || /\s/.test(account.text.trim()))
            return false;
        if (sets && (!password.text || password.problem || again.text !== password.text))
            return false;
        if (step === "register" && terms && terms.emailRequired && !email.text.trim())
            return false;
        return (step !== "verify" && step !== "reset") || code.text.trim() !== "";
    }

    /// The account exists: with its name, its password and the certificate
    /// that was confirmed on the way.
    signal finished(string account, string password, var pin)

    title: goal === "passkey" ? qsTr("Log in to %1 with a passkey").arg(config.host || "") : goal === "register" ? qsTr("Make an account on %1").arg(config.host || "") : qsTr("New password for %1").arg(config.host || "")
    preferredWidth: 460

    function begin(what, how, name) {
        config = Object.assign({}, what);
        goal = how;
        step = "ask";
        terms = null;
        problem = "";
        certificate = null;
        account.text = name;
        for (const field of [email, code, password, again, pin])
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
        case "register": return send({ step: "register", account: name, email: email.text.trim(), password: password.text });
        case "passkey": return send({ step: "passkey", account: name, pin: pin.text });
        case "verify": return send({ step: "verify", account: name, code: code.text.trim() });
        case "forgot": return send({ step: "forgot", account: name });
        case "reset": return send({ step: "reset", account: name, code: code.text.trim(), password: password.text });
        }
    }
    onClosed: {
        waiting = false;
        password.text = again.text = pin.text = "";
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
                dialog.finished(event.login.account, event.login.token, dialog.config.pin || null);
                dialog.close();
                return;
            }
            if (event.terms) {
                dialog.terms = event.terms;
                dialog.step = dialog.goal;
                if (dialog.goal === "register" && !event.terms.open)
                    dialog.problem = qsTr("This server does not let anybody make an account here. Ask its operator.");
                else if (dialog.goal === "passkey" && !event.terms.passkeys)
                    dialog.problem = qsTr("This server has no passkeys.");
                else if (dialog.goal === "passkey")
                    pin.input.forceActiveFocus();
                else
                    (account.text ? (dialog.goal === "register" ? password : account) : account).input.forceActiveFocus();
                return;
            }
            if (event.result.outcome !== "done") {
                dialog.problem = Ferrix.refusal(event.result);
                // With the account there, only the mail is missing.
                if (event.result.code === "DELIVERY_FAILED")
                    dialog.step = "verify";
                return;
            }
            if (dialog.step === "forgot") {
                dialog.step = "reset";
                code.input.forceActiveFocus();
            } else if (event.result.code === "VERIFICATION_REQUIRED") {
                dialog.step = "verify";
                code.input.forceActiveFocus();
            } else {
                dialog.finished(account.text.trim(), password.text, dialog.config.pin || null);
                dialog.close();
            }
        }
    }

    Label {
        visible: dialog.step === "ask" && dialog.waiting
        text: qsTr("Asking the server…")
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
        visible: dialog.step !== "ask" && !(dialog.goal === "register" && dialog.terms && !dialog.terms.open)
        spacing: 12
        Label {
            Layout.fillWidth: true
            color: Theme.muted
            visible: text !== ""
            text: dialog.step === "passkey" ? dialog.waiting ? qsTr("Plug in the key and touch it when it blinks.") : qsTr("For a passkey on a security key with USB. Ferrix gets a login from the server for the next times, and renews it by itself.") : dialog.step === "verify" ? qsTr("The server has sent a code to your e-mail address.") : dialog.step === "forgot" ? qsTr("The server sends a code to the e-mail address of the account, if it has one.") : dialog.step === "reset" ? qsTr("If the account has an e-mail address, a code is on its way.") : ""
        }
        Field { id: account; label: dialog.step === "passkey" ? qsTr("Account (optional)") : qsTr("Account"); enabled: ["register", "forgot", "passkey"].includes(dialog.step) && !dialog.waiting; onAccepted: dialog.go() }
        Field { id: pin; visible: dialog.step === "passkey"; label: qsTr("PIN of the key"); hint: qsTr("Empty if it has a fingerprint reader."); secret: true; onAccepted: dialog.go() }
        Field { id: code; visible: dialog.step === "verify" || dialog.step === "reset"; label: qsTr("Code from the mail"); onAccepted: dialog.go() }
        Field {
            id: email
            visible: dialog.step === "register"
            label: dialog.terms && dialog.terms.emailRequired ? qsTr("E-mail") : qsTr("E-mail (optional)")
            hint: qsTr("For a new password if you forget it. Only the operator of the server can see it.")
            onAccepted: dialog.go()
        }
        RowLayout {
            visible: dialog.sets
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
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }

    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton {
            visible: dialog.step === "ask" && !dialog.waiting && !dialog.certificate
            text: qsTr("Try again")
            onClicked: dialog.send({ step: "ask" })
        },
        TextButton {
            visible: dialog.step !== "ask" && !(dialog.goal === "register" && dialog.terms && !dialog.terms.open)
            text: dialog.waiting ? qsTr("Please wait…") : dialog.step === "passkey" ? qsTr("Log in") : dialog.step === "forgot" ? qsTr("Send the code") : dialog.step === "reset" ? qsTr("Set the password") : dialog.step === "verify" ? qsTr("Confirm") : qsTr("Make the account")
            kind: "primary"
            enabled: dialog.valid
            onClicked: dialog.go()
        }
    ]
}
