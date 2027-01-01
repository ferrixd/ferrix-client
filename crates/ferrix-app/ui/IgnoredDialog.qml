import QtQuick
import QtQuick.Layouts
import "."

// Whose messages are hidden.
Dialog {
    id: dialog

    property var people: []

    title: qsTr("Ignored people on %1").arg(Ferrix.network ? Ferrix.network.name : "")
    preferredWidth: 440

    function begin() {
        nick.text = "";
        open();
        Ferrix.question({ ask: "ignored" });
    }
    function add() {
        const name = nick.text.trim();
        if (!name || /\s/.test(name))
            return;
        Ferrix.question({ ask: "ignore", nick: name, account: null, on: true });
        nick.text = "";
    }

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what === "answer" && event.answer === "ignored")
                dialog.people = event.people;
        }
    }

    Label {
        Layout.fillWidth: true
        color: Theme.muted
        text: qsTr("You do not see what they write. They are not told. Somebody with an account stays ignored with another name, too.")
    }
    RowLayout {
        spacing: 8
        Field { id: nick; label: qsTr("Nickname"); onAccepted: dialog.add() }
        TextButton { Layout.alignment: Qt.AlignBottom; text: qsTr("Ignore"); enabled: nick.text.trim() !== ""; onClicked: dialog.add() }
    }
    Label { visible: dialog.people.length === 0; text: qsTr("You ignore nobody."); color: Theme.muted }
    Repeater {
        model: dialog.people
        RowLayout {
            required property var modelData
            Label { Layout.fillWidth: true; text: modelData.nick + (modelData.account && modelData.account !== modelData.nick ? " (" + modelData.account + ")" : "") }
            TextButton { text: qsTr("Stop ignoring"); onClicked: Ferrix.question({ ask: "ignore", nick: modelData.nick, account: modelData.account, on: false }) }
        }
    }
}
