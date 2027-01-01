import QtQuick
import QtQuick.Layouts
import "."

// Whether a conversation is encrypted, for whom, and whether these are really
// the people they seem to be.
Dialog {
    id: dialog

    readonly property var secrecy: Ferrix.current.secrecy || ({})
    readonly property var keys: Ferrix.network && Ferrix.network.keys || ({ status: "off" })
    readonly property bool ready: keys.status === "ready"
    readonly property bool direct: Ferrix.current.kind === "direct"
    /// What the server said: `{ readers, without, complete }`, or null.
    property var found: null
    /// The account whose key is compared now, and its number.
    property string account: ""
    property var safety: null
    property bool known: true
    property bool asking: false
    /// Turning it off is asked about first.
    property bool ending: false

    signal devicesRequested

    preferredWidth: 590
    title: account ? qsTr("Is this really %1?").arg(account) : qsTr("Message encryption")

    /// Shows the conversation, or only the key of somebody.
    function begin(who) {
        found = null;
        ending = false;
        account = "";
        open();
        if (who)
            compare(who);
        else
            look();
    }
    function look() {
        if (Ferrix.current.kind !== "server" && ready)
            Ferrix.question({ ask: "keys", key: "readers", conversation: Ferrix.current.name });
    }
    function compare(who) {
        account = who;
        safety = null;
        asking = true;
        Ferrix.question({ ask: "keys", key: "safety", account: who });
    }
    function trust(verified) {
        Ferrix.question({ ask: "keys", key: "trust", account: account, "public": safety.key, verified: verified });
        account = "";
        look();
    }
    function trustName(trust) {
        switch (trust) {
        case "verified": return qsTr("Compared by you");
        case "known": return qsTr("Known key, not compared");
        case "new": return qsTr("Not written to yet");
        case "changed": return qsTr("The key has changed: cannot read until you accept it");
        default: return qsTr("Has no device for encrypted messages");
        }
    }
    function trustColor(trust) {
        return trust === "verified" ? Theme.ok : trust === "changed" ? Theme.error : trust === "none" ? Theme.warning : Theme.muted;
    }

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what === "opened")
                dialog.close();
            if (event.what !== "answer" || !Ferrix.network || event.network !== Ferrix.network.id)
                return;
            if (event.answer === "readers" && event.conversation === Ferrix.current.name) {
                dialog.found = event;
            } else if (event.answer === "safety" && event.account === dialog.account) {
                dialog.asking = false;
                dialog.known = event.known;
                dialog.safety = event.safety;
            } else if (event.answer === "keys-changed" || event.answer === "done" && event.about === "key-trust") {
                if (!dialog.account)
                    dialog.look();
            }
        }
    }

    // --- the conversation ---
    ColumnLayout {
        visible: !dialog.account
        spacing: 12
        Toggle {
            id: toggle
            visible: Ferrix.current.kind !== "server"
            text: qsTr("Encrypt messages here")
            hint: dialog.secrecy.required ? qsTr("Messages here have to be encrypted: a channel operator or the server wants it so.") : qsTr("Only the devices of the people here can read encrypted messages; the server cannot. Whoever writes encrypted here turns it on for you, too.")
            enabled: dialog.secrecy.available === true && !dialog.secrecy.required
            checkable: false
            checked: dialog.secrecy.on === true
            onClicked: {
                if (dialog.secrecy.on)
                    dialog.ending = true;
                else
                    Ferrix.question({ ask: "encrypt", conversation: Ferrix.current.name, on: true });
            }
        }
        RowLayout {
            visible: dialog.ending && dialog.secrecy.on === true
            spacing: 10
            Label { Layout.fillWidth: true; text: qsTr("Send messages to %1 without encryption from now on? The server can then read them.").arg(Ferrix.current.name); color: Theme.warning }
            TextButton {
                text: qsTr("Turn off")
                kind: "danger"
                onClicked: {
                    dialog.ending = false;
                    Ferrix.question({ ask: "encrypt", conversation: Ferrix.current.name, on: false });
                }
            }
        }
        RowLayout {
            visible: !dialog.ready
            spacing: 10
            Icon { name: "warning"; color: Theme.warning; size: 20 }
            Label { Layout.fillWidth: true; text: Ferrix.unsealed(dialog.keys.status, ""); color: Theme.muted }
            TextButton {
                visible: dialog.keys.status === "pending" || dialog.keys.status === "removed"
                text: qsTr("Your devices…")
                onClicked: { dialog.close(); dialog.devicesRequested(); }
            }
        }
        Label { visible: dialog.ready; text: qsTr("Who can read"); font.pixelSize: Theme.large; font.weight: Font.DemiBold; Accessible.role: Accessible.Heading }
        Label { visible: dialog.ready && !dialog.found; text: qsTr("Looking up keys…"); color: Theme.muted }
        Label { visible: !!dialog.found && !dialog.found.complete; Layout.fillWidth: true; text: qsTr("The server did not say everything. Try again later."); color: Theme.warning }
        Repeater {
            model: dialog.found ? dialog.found.readers : []
            RowLayout {
                id: reader
                required property var modelData
                spacing: 10
                Icon { name: reader.modelData.trust === "verified" ? "shield" : reader.modelData.trust === "changed" ? "warning" : reader.modelData.trust === "none" ? "unlock" : "lock"; color: dialog.trustColor(reader.modelData.trust); size: 18 }
                ColumnLayout {
                    spacing: 0
                    Label { Layout.fillWidth: true; text: reader.modelData.account; font.weight: Font.DemiBold }
                    Label {
                        Layout.fillWidth: true
                        text: dialog.trustName(reader.modelData.trust) + (reader.modelData.devices > 0 ? " · " + (reader.modelData.devices === 1 ? qsTr("1 device") : qsTr("%1 devices").arg(reader.modelData.devices)) : "")
                        color: reader.modelData.trust === "changed" ? Theme.error : Theme.muted
                        font.pixelSize: Theme.small
                    }
                }
                TextButton { visible: reader.modelData.trust !== "none"; text: qsTr("Compare keys"); onClicked: dialog.compare(reader.modelData.account) }
            }
        }
        Label {
            visible: !!dialog.found && dialog.found.readers.length === 0 && dialog.found.without.length === 0
            Layout.fillWidth: true
            color: Theme.muted
            text: dialog.direct ? qsTr("Encryption needs an account at the other end, and %1 has none that is known.").arg(Ferrix.current.name) : qsTr("Nobody else is here.")
        }
        Label {
            visible: !!dialog.found && dialog.found.without.length > 0
            Layout.fillWidth: true
            color: Theme.muted
            text: dialog.found ? qsTr("Cannot read (no account): %1").arg(dialog.found.without.join(", ")) : ""
        }
    }

    // --- the key of somebody ---
    ColumnLayout {
        visible: dialog.account !== ""
        spacing: 12
        Label { visible: dialog.asking; text: qsTr("Looking up keys…"); color: Theme.muted }
        Label {
            visible: !dialog.asking && !dialog.safety
            Layout.fillWidth: true
            color: Theme.warning
            text: dialog.known ? qsTr("%1 has no key, or its devices show different ones. Do not write to it until that is cleared up.").arg(dialog.account) : qsTr("The server did not say everything. Try again later.")
        }
        Label {
            visible: !!dialog.safety && dialog.safety.changed
            Layout.fillWidth: true
            color: Theme.error
            text: Ferrix.unsealed("changed", dialog.account)
        }
        Label { visible: !!dialog.safety; Layout.fillWidth: true; text: qsTr("Compare this number with %1 in person or on a call. %1 sees the same number under the same menu. If it differs, somebody reads along.").arg(dialog.account) }
        Rectangle {
            visible: !!dialog.safety
            Layout.fillWidth: true
            implicitHeight: number.implicitHeight + 28
            radius: 10
            color: Theme.raised
            TextEdit {
                id: number
                anchors.centerIn: parent
                readOnly: true
                selectByMouse: true
                font.family: "monospace"
                font.pixelSize: Theme.large
                color: Theme.text
                horizontalAlignment: TextEdit.AlignHCenter
                // Four groups in a line are easy to read out.
                text: dialog.safety ? dialog.safety.number.replace(/((?:\d+ ){3}\d+) /g, "$1\n") : ""
                Accessible.name: qsTr("Safety number") + ": " + (dialog.safety ? dialog.safety.number : "")
            }
        }
        Label { visible: !!dialog.safety && dialog.safety.verified; text: qsTr("Compared by you"); color: Theme.ok }
    }

    buttons: [
        TextButton {
            visible: dialog.account !== ""
            text: qsTr("Back")
            onClicked: { dialog.account = ""; dialog.look(); }
        },
        TextButton {
            visible: dialog.account !== "" && !!dialog.safety && (dialog.safety.verified || dialog.safety.changed)
            text: dialog.safety && dialog.safety.verified ? qsTr("Forget the comparison") : qsTr("Accept without comparing")
            onClicked: dialog.trust(false)
        },
        TextButton {
            visible: dialog.account !== "" && !!dialog.safety && !dialog.safety.verified
            text: qsTr("The numbers are the same")
            kind: "primary"
            onClicked: dialog.trust(true)
        }
    ]
}
