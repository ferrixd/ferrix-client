import QtQuick
import QtQuick.Layouts
import "."

// Asks somebody from the channel to come to its call.
Dialog {
    id: dialog

    property var people: []
    readonly property var fitting: people.filter(nick => nick.toLowerCase().includes(who.text.trim().toLowerCase())).slice(0, 30)

    title: qsTr("Invite to the call")
    preferredWidth: 440

    function begin() {
        const call = Phone.active;
        if (!call)
            return;
        who.text = "";
        // Only the members of the open channel are known.
        const here = call.buffer === Ferrix.current.id;
        const inside = call.participants.map(person => person.nick).concat(call.nick);
        const all = [];
        for (let at = 0; here && at < Ferrix.members.rowCount(); at++) {
            const member = Ferrix.row(Ferrix.members, at);
            if (member && !inside.includes(member.nick))
                all.push(member.nick);
        }
        people = all;
        open();
        who.input.forceActiveFocus();
    }
    function invite(nick) {
        Phone.act({ call: "invite", nick: nick });
        close();
    }

    Field {
        id: who
        label: qsTr("Name")
        onAccepted: if (text.trim()) dialog.invite(dialog.fitting.length === 1 ? dialog.fitting[0] : text.trim())
    }
    Flow {
        Layout.fillWidth: true
        spacing: 6
        Repeater {
            model: dialog.fitting
            TextButton { required property string modelData; text: modelData; onClicked: dialog.invite(modelData) }
        }
    }
    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: qsTr("Invite"); kind: "primary"; enabled: who.text.trim() !== ""; onClicked: dialog.invite(who.text.trim()) }
    ]
}
