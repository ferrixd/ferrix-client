import QtQuick
import QtQuick.Layouts
import "."

// The account of this person on a network, and its devices.
Dialog {
    id: dialog

    readonly property var network: Ferrix.network
    readonly property string account: network ? network.account || "" : ""
    property var devices: null
    property var email: undefined
    /// What is being done, until the server has answered.
    property string doing: ""
    property bool codeWanted: false
    property string problem: ""
    property string news: ""

    title: account ? qsTr("Account %1").arg(account) : qsTr("No account")

    function begin() {
        devices = null;
        email = undefined;
        doing = "";
        problem = "";
        news = "";
        codeWanted = false;
        remove.asked = false;
        for (const field of [address, code, old, fresh, again, last])
            field.text = "";
        open();
        keyDevices.begin();
        if (account) {
            Ferrix.question({ ask: "devices" });
            Ferrix.question({ ask: "email" });
            passkeys.begin();
            certificates.begin();
        }
    }
    function change(what, question) {
        if (doing)
            return;
        doing = what;
        problem = "";
        news = "";
        Ferrix.question(question);
    }
    onClosed: old.text = fresh.text = again.text = last.text = ""

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "answer" || !dialog.network || event.network !== dialog.network.id)
                return;
            if (event.answer === "devices")
                dialog.devices = event.devices;
            else if (event.answer === "email")
                dialog.email = event.address || "";
            else if (event.answer === "done" && event.about === dialog.doing) {
                dialog.doing = "";
                if (event.outcome !== "done") {
                    dialog.problem = Ferrix.refusal(event);
                    return;
                }
                switch (event.about) {
                case "password":
                    old.text = fresh.text = again.text = "";
                    dialog.news = qsTr("The password is changed. Ferrix has saved the new one.");
                    break;
                case "email":
                    dialog.codeWanted = event.code === "VERIFICATION_REQUIRED";
                    dialog.news = dialog.codeWanted ? qsTr("The server has sent a code to the new address.") : qsTr("The e-mail address is changed.");
                    if (!dialog.codeWanted)
                        address.text = "";
                    Ferrix.question({ ask: "email" });
                    break;
                case "verify":
                    dialog.codeWanted = false;
                    address.text = code.text = "";
                    dialog.news = qsTr("The e-mail address is changed.");
                    Ferrix.question({ ask: "email" });
                    break;
                case "logins":
                    dialog.news = qsTr("Saved logins do not work any more. Devices that are connected stay connected until they leave.");
                    break;
                case "delete":
                    dialog.close();
                    break;
                }
            }
        }
    }

    component Heading: Label {
        Layout.topMargin: 6
        font.pixelSize: Theme.large
        font.weight: Font.DemiBold
        Accessible.role: Accessible.Heading
    }

    Label {
        visible: !dialog.account
        Layout.fillWidth: true
        text: dialog.network && dialog.network.phase === "online" ? qsTr("You are a guest here. With an account, nobody else can take your name, and messages reach you on all your devices. Edit the network to log in or to make an account.") : qsTr("There is no connection to the server now.")
    }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.news; color: Theme.ok; Accessible.role: Accessible.AlertMessage }

    ColumnLayout {
        visible: dialog.account !== ""
        spacing: 10
        Heading { text: qsTr("Devices"); Layout.topMargin: 0 }
        Label { visible: !dialog.devices || dialog.devices.length === 0; color: Theme.muted; text: dialog.devices ? qsTr("The server does not tell.") : qsTr("Asking the server…") }
        Repeater {
            model: dialog.devices || []
            RowLayout {
                required property var modelData
                spacing: 10
                Icon { name: modelData.secure ? "lock" : "unlock"; size: 16; color: modelData.secure ? Theme.ok : Theme.error }
                ColumnLayout {
                    spacing: 0
                    Label { Layout.fillWidth: true; text: modelData.here ? qsTr("This device") : modelData.address || qsTr("Another device"); font.weight: modelData.here ? Font.DemiBold : Font.Normal }
                    Label { Layout.fillWidth: true; color: Theme.muted; font.pixelSize: Theme.small; text: qsTr("since %1, last active %2").arg(Ferrix.dayTime(modelData.since)).arg(Ferrix.dayTime(modelData.active)) }
                }
            }
        }
        TextButton { text: qsTr("End saved logins"); enabled: !dialog.doing; onClicked: dialog.change("logins", { ask: "end-logins" }) }
        Label { Layout.fillWidth: true; color: Theme.muted; font.pixelSize: Theme.small; text: qsTr("Web browsers that stay logged in will need the password again. If somebody else may know your password, change it as well.") }

        KeyDevices { id: keyDevices; Layout.topMargin: 6 }
        Passkeys { id: passkeys; Layout.topMargin: 6 }
        Certificates { id: certificates; Layout.topMargin: 6 }

        Heading { text: qsTr("E-mail") }
        Label { Layout.fillWidth: true; color: Theme.muted; text: dialog.email === undefined ? qsTr("Asking the server…") : dialog.email ? qsTr("%1. Only needed if you forget the password.").arg(dialog.email) : qsTr("None. Without one, a forgotten password cannot be replaced.") }
        RowLayout {
            spacing: 8
            Field { id: address; label: qsTr("New address"); hint: qsTr("Empty: none."); onAccepted: changeEmail.clicked() }
            TextButton { id: changeEmail; text: qsTr("Change"); Layout.alignment: Qt.AlignVCenter; enabled: !dialog.doing && (address.text.trim() !== "" || !!dialog.email); onClicked: if (enabled) dialog.change("email", { ask: "change-email", address: address.text.trim() }) }
        }
        RowLayout {
            visible: dialog.codeWanted
            spacing: 8
            Field { id: code; label: qsTr("Code from the mail"); onAccepted: verify.clicked() }
            TextButton { id: verify; text: qsTr("Confirm"); kind: "primary"; Layout.alignment: Qt.AlignVCenter; enabled: !dialog.doing && code.text.trim() !== ""; onClicked: if (enabled) dialog.change("verify", { ask: "verify-email", code: code.text.trim() }) }
        }

        Heading { text: qsTr("Password") }
        Field { id: old; label: qsTr("Current password"); secret: true }
        RowLayout {
            spacing: 10
            Field { id: fresh; label: qsTr("New password"); secret: true; problem: /\s/.test(text) ? qsTr("No spaces, please.") : "" }
            Field { id: again; label: qsTr("The new password again"); secret: true; problem: text && text !== fresh.text ? qsTr("These are not the same.") : "" }
        }
        TextButton {
            text: qsTr("Change password")
            enabled: !dialog.doing && old.text !== "" && fresh.text !== "" && !fresh.problem && fresh.text === again.text
            onClicked: dialog.change("password", { ask: "change-password", old: old.text, new: fresh.text })
        }

        Heading { text: qsTr("Delete the account") }
        Label { Layout.fillWidth: true; color: Theme.muted; text: qsTr("The server forgets the account and what belongs to it. Nobody can undo this.") }
        Field { id: last; label: qsTr("Password"); secret: true }
        TextButton {
            id: remove
            property bool asked: false
            kind: "danger"
            text: asked ? qsTr("Really delete for ever") : qsTr("Delete the account")
            enabled: !dialog.doing && last.text !== ""
            onClicked: {
                if (!asked) {
                    asked = true;
                    return;
                }
                asked = false;
                dialog.change("delete", { ask: "delete-account", password: last.text });
            }
        }
    }
}
