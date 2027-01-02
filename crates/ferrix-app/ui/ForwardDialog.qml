import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// Sends a message once more, to another conversation, or what another app
// has shared.
Dialog {
    id: dialog

    /// The text, and who wrote it.
    property var message: null
    property bool wasSecret: false
    /// Files of another app.
    property var files: []
    readonly property bool sharing: !!message && !message.nick
    property var all: []
    property var chosen: null
    readonly property var found: {
        const words = search.text.toLowerCase().split(/\s+/).filter(word => word);
        return all.filter(place => words.every(word => (place.name + " " + place.network).toLowerCase().includes(word))).slice(0, 50);
    }
    signal told(string text)

    title: sharing ? qsTr("Send with Ferrix") : qsTr("Forward a message")

    function share(what) {
        begin({ nick: "", text: what.text }, false);
        files = what.files;
    }
    function begin(what, secret) {
        message = what;
        files = [];
        wasSecret = secret;
        chosen = null;
        search.text = "";
        named.checked = true;
        all = Ferrix.everywhere().filter(place => place.kind !== "server" && !place.archived).sort((a, b) => b.favorite - a.favorite || a.name.localeCompare(b.name));
        open();
        search.input.forceActiveFocus();
    }
    function send() {
        if (!chosen)
            return;
        // Each line of a quotation has a mark, so that nobody takes it for
        // the words of this person.
        const text = named.checked && !sharing ? qsTr("%1 wrote:").arg(message.nick) + "\n" + quote(message.text) : message.text;
        for (const file of files)
            Ferrix.ask("attach", { id: chosen.id, file: file });
        if (text)
            Ferrix.ask("send", { id: chosen.id, text: text.startsWith("/") ? "/" + text : text, reply: null });
        if (sharing)
            Ferrix.open(chosen.id);
        else
            told(qsTr("Forwarded to %1.").arg(chosen.name));
        close();
    }
    function quote(text) {
        return text.split("\n").map(line => "> " + line).join("\n");
    }

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: preview.implicitHeight + 16
        radius: 8
        color: Theme.raised
        Label {
            id: preview
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 8 }
            text: {
                if (!dialog.sharing)
                    return dialog.message ? dialog.message.nick + ": " + dialog.message.text : "";
                return [dialog.message.text].concat(dialog.files.map(file => decodeURIComponent(file.toString().split("/").pop()))).filter(line => line).join("\n");
            }
            maximumLineCount: 4
            elide: Text.ElideRight
        }
    }
    Field { id: search; label: qsTr("To"); onAccepted: { if (!dialog.chosen && dialog.found.length) dialog.chosen = dialog.found[0]; dialog.send(); } }
    ListView {
        id: list
        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(220, Math.max(1, count) * 36)
        clip: true
        model: dialog.found
        ScrollBar.vertical: ScrollBar {}
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Conversations")
        delegate: Pressable {
            id: item
            required property var modelData
            readonly property bool taken: !!dialog.chosen && dialog.chosen.id === modelData.id
            width: ListView.view.width
            height: 36
            Accessible.role: Accessible.RadioButton
            Accessible.name: modelData.name + ", " + modelData.network
            Accessible.checked: taken
            onClicked: dialog.chosen = modelData
            background: Rectangle {
                radius: 8
                color: item.taken ? Theme.tint(Theme.secondary, 0.25) : item.hovered ? Theme.tint(Theme.text, 0.05) : "transparent"
                border.width: item.visualFocus ? 2 : 0
                border.color: Theme.secondary
            }
            leftPadding: 12
            rightPadding: 12
            contentItem: RowLayout {
                Label { text: item.modelData.name; Layout.fillWidth: true; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                Icon { visible: item.modelData.secret === true; name: "shield"; size: 14; color: Theme.ok; Accessible.role: Accessible.StaticText; Accessible.name: qsTr("encrypted") }
                Label { text: item.modelData.network; color: Theme.muted; font.pixelSize: Theme.small }
            }
        }
    }
    Toggle { id: named; visible: !dialog.sharing; text: qsTr("Say who wrote it"); checked: true }
    Label {
        visible: dialog.wasSecret && !!dialog.chosen && dialog.chosen.secret !== true
        Layout.fillWidth: true
        text: qsTr("This message was encrypted from one end to the other. Where you send it now, the server can read it.")
        color: Theme.warning
        Accessible.role: Accessible.AlertMessage
    }

    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: dialog.sharing ? qsTr("Send") : qsTr("Forward"); kind: "primary"; enabled: !!dialog.chosen; onClicked: dialog.send() }
    ]
}
