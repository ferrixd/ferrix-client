import QtQuick
import QtQuick.Layouts
import "."

// Asks before something happens on the server, and says what it will do.
Dialog {
    id: dialog

    /// What it is about, such as `kill` or `ban`, and the details.
    property string what: ""
    property var about: ({})
    property int network: 0
    /// The answer that is waited for.
    property string waiting: ""
    property string problem: ""
    property string kind: "kline"
    property int minutes: 1440
    /// Whom a ban would hit: null while asked, `{ names }` with null for too
    /// many people to say.
    property var hits: null
    /// The server wants to hear twice that so many people are meant.
    property bool wide: false
    signal done(string what)

    readonly property var page: {
        const who = about.nick || about.name || about.mask || about.server || about.channel || "";
        switch (what) {
        case "kill": return { title: qsTr("Disconnect %1").arg(who), go: qsTr("Disconnect"), effect: qsTr("Their connection to the server ends at once, and everybody in their channels sees the reason. They can come back at once. To keep them away, set a ban.") };
        case "host": return { title: qsTr("Another host for %1").arg(who), go: qsTr("Change"), effect: qsTr("Others see this in place of their address, until they connect again.") };
        case "ban": return { title: qsTr("Ban from the server"), go: qsTr("Ban"), effect: kind === "gline" ? qsTr("Holds on all servers of this network. Whoever it fits to is disconnected at once and cannot come back.") : kind === "dline" ? qsTr("Holds on this server, for everybody with this address. They are disconnected at once, and refused before they can log in.") : qsTr("Holds on this server. Whoever it fits to is disconnected at once and cannot come back.") };
        case "lift": return { title: qsTr("Lift the ban on %1").arg(who), go: qsTr("Lift"), effect: qsTr("Whoever it kept away can connect again at once.") };
        case "password": return { title: qsTr("New password for %1").arg(who), go: qsTr("Change"), effect: qsTr("The old password does not work any more. Tell them the new one in a safe way.") };
        case "email": return { title: qsTr("E-mail address of %1").arg(who), go: qsTr("Change"), effect: qsTr("A lost password can be set anew through this address. Leave it empty for none.") };
        case "confirm": return { title: qsTr("Confirm %1").arg(who), go: qsTr("Confirm"), effect: qsTr("The account counts as confirmed, without a code from a mail.") };
        case "certificate": return { title: qsTr("Remove a certificate of %1").arg(who), go: qsTr("Remove"), effect: qsTr("Nobody can log in with it any more: %1").arg(about.fingerprint || "") };
        case "delete": return { title: qsTr("Delete the account %1").arg(who), go: qsTr("Delete"), effect: qsTr("The account is gone for good, with everything that belongs to it. Somebody else can take the name.") };
        case "take": return { title: qsTr("Enter %1 as an operator").arg(who), go: qsTr("Go in"), effect: qsTr("You come in past bans, keys and invitations, and become an operator of the channel. Everybody there reads that you used your rights.") };
        case "announce": return { title: qsTr("Announcement to everybody"), go: qsTr("Send"), effect: qsTr("Everybody on the network who wants announcements reads this, with your name.") };
        case "rehash": return { title: qsTr("Read the configuration again"), go: qsTr("Read"), effect: qsTr("Changes in the file of the server take effect at once. Nobody is disconnected. If the file has a mistake, everything stays as it is.") };
        case "connect": return { title: qsTr("Link a server"), go: qsTr("Link"), effect: qsTr("The server has to be in the configuration already.") };
        case "disconnect": return { title: qsTr("Cut the link to %1").arg(who), go: qsTr("Cut"), effect: qsTr("The network falls apart there: the people on both sides do not see each other any more until the link is back.") };
        case "restart": return { title: qsTr("Restart the server"), go: qsTr("Restart"), effect: qsTr("Everybody on this server is disconnected, also you. Most clients come back by themselves.") };
        case "stop": return { title: qsTr("Shut down the server"), go: qsTr("Shut down"), effect: qsTr("Everybody on this server is disconnected, also you. It does not come back by itself, and you cannot start it from here.") };
        default: return { title: "", go: "", effect: "" };
        }
    }

    title: page.title
    preferredWidth: 520

    function begin(which, details) {
        what = which;
        about = details || {};
        network = Ferrix.network.id;
        waiting = "";
        problem = "";
        hits = null;
        wide = false;
        force.checked = false;
        kind = about.kind || "kline";
        minutes = 1440;
        mask.text = about.mask || "";
        value.text = which === "email" ? about.email || "" : "";
        reason.text = "";
        secret.text = "";
        open();
        const first = [mask, value, reason, secret].find(field => field.visible);
        if (first)
            first.input.forceActiveFocus();
        look();
    }
    function look() {
        hits = null;
        delay.stop();
        if (what === "ban" && mask.text.trim())
            ask({ staff: "preview", kind: kind, mask: mask.text.trim() });
    }
    function ask(question) {
        Ferrix.ask("ask", { network: network, question: Object.assign({ ask: "staff" }, question) });
    }
    function change(answer, details) {
        waiting = answer;
        ask({ staff: "change-account", name: about.name, change: details });
    }
    function go() {
        if (!action.enabled)
            return;
        problem = "";
        const text = value.text.trim();
        switch (what) {
        case "kill": waiting = "staff-killed"; ask({ staff: "kill", nick: about.nick, reason: reason.text }); break;
        case "host": waiting = "staff-host"; ask({ staff: "host", nick: about.nick, host: text }); break;
        case "ban": waiting = "staff-banned"; ask({ staff: "ban", kind: kind, mask: mask.text.trim(), reason: reason.text, minutes: minutes || null, force: wide && force.checked }); break;
        case "lift": waiting = "staff-lifted"; ask({ staff: "lift", kind: about.kind, mask: about.mask }); break;
        case "password": change("staff-password", { change: "password", "new": secret.text }); break;
        case "email": change("staff-email", { change: "email", address: text }); break;
        case "confirm": change("staff-confirmed", { change: "confirm" }); break;
        case "certificate": change("staff-certificate", { change: "remove-certificate", fingerprint: about.fingerprint }); break;
        case "delete": change("staff-deleted", { change: "delete" }); break;
        case "take": ask({ staff: "take-channel", channel: about.channel }); close(); break;
        case "announce": waiting = "staff-announced"; ask({ staff: "announce", text: text }); break;
        case "rehash": waiting = "staff-rehashed"; ask({ staff: "rehash" }); break;
        case "connect": waiting = "staff-connected"; ask({ staff: "connect", server: text }); break;
        case "disconnect": waiting = "staff-disconnected"; ask({ staff: "disconnect", server: about.server }); break;
        case "restart":
        case "stop": waiting = "staff-stopped"; ask({ staff: "stop", restart: what === "restart", password: secret.text }); break;
        }
    }
    onClosed: secret.text = ""

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "answer" || event.network !== dialog.network)
                return;
            if (event.answer === "staff" && event.about === "preview" && event.kind === dialog.kind && event.mask === mask.text.trim()) {
                dialog.hits = { names: event.hits };
            } else if (event.answer === "done" && event.about === dialog.waiting) {
                dialog.waiting = "";
                if (event.outcome === "done") {
                    dialog.close();
                    dialog.done(event.about);
                } else {
                    dialog.wide = dialog.wide || event.code === "TOO_WIDE";
                    dialog.problem = Ferrix.refusal(event);
                }
            }
        }
    }
    Timer { id: delay; interval: 400; onTriggered: dialog.look() }

    Label { Layout.fillWidth: true; text: dialog.page.effect; color: Theme.muted }
    Choice {
        visible: dialog.what === "ban"
        label: qsTr("Whom")
        value: dialog.kind
        options: [{ value: "kline", name: qsTr("People, on this server") }, { value: "gline", name: qsTr("People, on the whole network") }, { value: "dline", name: qsTr("An address") }].filter(option => Ferrix.may(option.value))
        onChosen: kind => {
            // Between these, only the address is the same.
            const bare = mask.text.trim().replace(/^.*@/, "");
            mask.text = kind === "dline" ? bare : dialog.kind === "dline" && bare ? "*!*@" + bare : mask.text;
            dialog.kind = kind;
            dialog.wide = false;
            dialog.problem = "";
            dialog.look();
        }
    }
    Field {
        id: mask
        visible: dialog.what === "ban"
        label: dialog.kind === "dline" ? qsTr("Address or range") : qsTr("Mask")
        hint: dialog.kind === "dline" ? qsTr("Such as 192.0.2.7, 192.0.2.0/24 or 2001:db8::/32") : qsTr("name!user@address; * stands for anything")
        onTextChanged: if (dialog.visible) { dialog.hits = null; dialog.wide = false; dialog.problem = ""; delay.restart(); }
        onAccepted: dialog.go()
    }
    Rectangle {
        visible: dialog.what === "ban" && mask.text.trim() !== ""
        Layout.fillWidth: true
        implicitHeight: effect.implicitHeight + 20
        radius: 8
        color: Theme.background
        Label {
            id: effect
            readonly property var names: dialog.hits ? dialog.hits.names : null
            readonly property bool me: !!names && !!Ferrix.network && names.includes(Ferrix.network.nick)
            x: 12
            y: 10
            width: parent.width - 24
            color: me ? Theme.error : names && names.length ? Theme.warning : Theme.muted
            text: !dialog.hits ? qsTr("Looking who is hit…") : !names ? qsTr("There are too many people here to say who is hit.") : names.length === 0 ? qsTr("Hits nobody who is online now.") : (me ? qsTr("This hits you too!") + " " : "") + qsTr("Disconnects at once (%1): %2").arg(names.length).arg(names.slice(0, 12).join(", ") + (names.length > 12 ? " …" : ""))
        }
    }
    Label { visible: dialog.what === "ban" && text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error }
    Toggle {
        id: force
        visible: dialog.wide
        text: qsTr("Do it anyway")
    }
    Choice {
        visible: dialog.what === "ban"
        label: qsTr("How long")
        value: dialog.minutes
        options: [{ value: 60, name: qsTr("1 hour") }, { value: 1440, name: qsTr("1 day") }, { value: 10080, name: qsTr("1 week") }, { value: 43200, name: qsTr("30 days") }, { value: 0, name: qsTr("Until somebody lifts it") }]
        onChosen: value => dialog.minutes = value
    }
    Field {
        id: reason
        visible: dialog.what === "kill" || dialog.what === "ban"
        label: qsTr("Reason, for everybody to read")
        onAccepted: dialog.go()
    }
    Field {
        id: value
        visible: ["host", "email", "announce", "connect"].includes(dialog.what)
        label: dialog.what === "host" ? qsTr("Host") : dialog.what === "email" ? qsTr("E-mail address") : dialog.what === "connect" ? qsTr("Name of the server") : qsTr("Text")
        onAccepted: dialog.go()
    }
    Field {
        id: secret
        readonly property bool own: dialog.what === "stop" || dialog.what === "restart"
        visible: own || dialog.what === "password"
        secret: true
        label: own ? qsTr("Your operator password, once more") : qsTr("New password")
        onAccepted: dialog.go()
    }
    Label { visible: dialog.what !== "ban" && text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error }

    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton {
            id: action
            enabled: dialog.waiting === "" && (!mask.visible || mask.text.trim() !== "") && (!value.visible || dialog.what === "email" || value.text.trim() !== "") && (!secret.visible || secret.text !== "") && (!dialog.wide || force.checked)
            text: dialog.page.go
            kind: ["lift", "host", "email", "confirm", "announce", "rehash", "connect", "take"].includes(dialog.what) ? "primary" : "danger"
            onClicked: dialog.go()
        }
    ]
}
