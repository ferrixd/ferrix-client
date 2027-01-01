import QtQuick
import QtQuick.Layouts
import "."

// Joins a channel, or opens a conversation with somebody.
Dialog {
    id: dialog

    readonly property bool channel: /^[#&+!]/.test(name.text.trim())

    property bool needsKey: false

    title: qsTr("Join or write to somebody")
    preferredWidth: 420

    /// With a channel, only its key is missing.
    function begin(which) {
        name.text = which || "#";
        key.text = "";
        needsKey = !!which;
        open();
        (which ? key : name).input.forceActiveFocus();
    }
    function go() {
        const target = name.text.trim();
        if (!target || target === "#" || /\s/.test(target))
            return;
        const text = channel ? "/join " + target + (key.text ? " " + key.text : "") : "/msg " + target;
        Ferrix.ask("send", { id: Ferrix.network.id + "/", text: text });
        close();
    }

    Field { id: name; label: qsTr("Channel or name"); hint: qsTr("Channels start with #."); onAccepted: dialog.go() }
    Field { id: key; visible: dialog.channel; label: qsTr("Key, if the channel needs one"); hint: dialog.needsKey ? qsTr("The server wants the right key for this channel.") : ""; secret: true; onAccepted: dialog.go() }
    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: dialog.channel ? qsTr("Join") : qsTr("Write"); kind: "primary"; onClicked: dialog.go() }
    ]
}
