import QtQuick
import QtQuick.Layouts
import "."

// Removes, bans or mutes somebody.
Dialog {
    id: dialog

    property string what: "kick"
    property string nick
    property var member: null
    property string conversation
    property int minutes: 0

    title: what === "kick" ? qsTr("Remove %1").arg(nick) : what === "ban" ? qsTr("Ban %1").arg(nick) : qsTr("Mute %1").arg(nick)
    preferredWidth: 460

    function begin(kind, who, which) {
        what = kind;
        nick = who;
        member = which;
        conversation = Ferrix.current.id;
        minutes = 0;
        reason.text = "";
        also.checked = true;
        open();
        if (kind === "kick")
            reason.input.forceActiveFocus();
    }
    function go() {
        const id = member ? member.id : null;
        if (what === "kick")
            Ferrix.ask("channel", { id: conversation, act: { act: "kick", nick: nick, reason: reason.text.trim(), member: id } });
        else
            Ferrix.ask("channel", { id: conversation, act: { act: "ban", who: nick, mute: what === "mute", minutes: minutes || null, kick: what === "ban" && also.checked, member: id } });
        close();
    }

    Label {
        Layout.fillWidth: true
        color: Theme.muted
        text: dialog.what === "kick" ? qsTr("They can come back at once.") : dialog.what === "ban" ? qsTr("They cannot come back. The ban is for their account if they have one, otherwise for their address.") : qsTr("They can read along, but not write.")
    }
    Field { id: reason; visible: dialog.what === "kick"; label: qsTr("Reason, for everybody to read"); onAccepted: dialog.go() }
    Choice {
        visible: dialog.what !== "kick"
        label: qsTr("How long")
        value: dialog.minutes
        options: [{ value: 10, name: qsTr("10 minutes") }, { value: 60, name: qsTr("1 hour") }, { value: 1440, name: qsTr("1 day") }, { value: 10080, name: qsTr("1 week") }, { value: 43200, name: qsTr("30 days") }, { value: 0, name: qsTr("Until somebody lifts it") }]
        onChosen: value => dialog.minutes = value
    }
    Toggle { id: also; visible: dialog.what === "ban"; text: qsTr("Also remove them now") }
    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: dialog.what === "kick" ? qsTr("Remove") : dialog.what === "ban" ? qsTr("Ban") : qsTr("Mute"); kind: "danger"; onClicked: dialog.go() }
    ]
}
