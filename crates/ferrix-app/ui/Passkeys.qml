import QtQuick
import QtQuick.Layouts
import "."

// The passkeys of the account.
ColumnLayout {
    id: section

    /// Null as long as the server has none to offer.
    property var passkeys: null
    property string doing: ""
    property string problem: ""
    property string news: ""
    property bool adding: false
    /// The passkey that is renamed or removed now.
    property string renamed: ""
    property string removed: ""

    visible: !!passkeys
    spacing: 10

    function begin() {
        passkeys = null;
        doing = problem = news = renamed = removed = pin.text = "";
        adding = false;
        look();
    }
    function look() { Ferrix.question({ ask: "passkeys" }); }
    function change(what, question) {
        if (doing)
            return;
        doing = what;
        problem = news = "";
        Ferrix.question(question);
    }

    Connections {
        target: Ferrix
        function onHappened(event) {
            if (event.what !== "answer" || !Ferrix.network || event.network !== Ferrix.network.id)
                return;
            if (event.answer === "passkeys") {
                section.passkeys = event.passkeys;
            } else if (event.answer === "done" && event.about === section.doing) {
                section.doing = section.renamed = section.removed = pin.text = "";
                if (event.outcome !== "done") {
                    section.problem = Ferrix.refusal(event);
                    return;
                }
                if (event.about === "passkey-added") {
                    section.adding = false;
                    section.news = qsTr("The passkey is there. You can log in with it now.");
                }
                section.look();
            }
        }
    }

    Label { text: qsTr("Passkeys"); font.pixelSize: Theme.large; font.weight: Font.DemiBold; Accessible.role: Accessible.Heading }
    Label { Layout.fillWidth: true; color: Theme.muted; text: qsTr("With a passkey you log in without the password. Ferrix uses those on security keys with USB.") }
    Label { visible: text !== ""; Layout.fillWidth: true; text: section.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }
    Label { visible: text !== ""; Layout.fillWidth: true; text: section.news; color: Theme.ok; Accessible.role: Accessible.AlertMessage }

    Repeater {
        model: section.passkeys || []
        ColumnLayout {
            id: entry
            required property var modelData
            spacing: 6
            RowLayout {
                spacing: 10
                Icon { name: "key"; size: 16; color: Theme.muted }
                ColumnLayout {
                    spacing: 0
                    Label { Layout.fillWidth: true; text: entry.modelData.name || qsTr("Passkey") }
                    Label {
                        Layout.fillWidth: true
                        color: Theme.muted
                        font.pixelSize: Theme.small
                        text: entry.modelData.lastUsed ? qsTr("made %1, last used %2").arg(Ferrix.dayTime(entry.modelData.created)).arg(Ferrix.dayTime(entry.modelData.lastUsed)) : qsTr("made %1, never used").arg(Ferrix.dayTime(entry.modelData.created))
                    }
                }
                TextButton {
                    text: qsTr("Rename")
                    onClicked: {
                        section.removed = "";
                        section.renamed = section.renamed === entry.modelData.id ? "" : entry.modelData.id;
                        name.text = entry.modelData.name;
                    }
                }
                TextButton {
                    text: qsTr("Remove")
                    onClicked: {
                        section.renamed = "";
                        section.removed = section.removed === entry.modelData.id ? "" : entry.modelData.id;
                    }
                }
            }
            RowLayout {
                visible: section.renamed === entry.modelData.id
                spacing: 8
                Field { id: name; label: qsTr("Name of the passkey"); onAccepted: rename.clicked() }
                TextButton { id: rename; text: qsTr("Rename"); kind: "primary"; Layout.alignment: Qt.AlignVCenter; enabled: !section.doing && name.text.trim() !== ""; onClicked: if (enabled) section.change("passkey-renamed", { ask: "rename-passkey", id: entry.modelData.id, name: name.text.trim() }) }
            }
            RowLayout {
                visible: section.removed === entry.modelData.id
                spacing: 8
                Label { Layout.fillWidth: true; color: Theme.warning; text: qsTr("It does not log in any more then. Saved logins on other devices end as well.") }
                TextButton { text: qsTr("Remove"); kind: "danger"; enabled: !section.doing; onClicked: section.change("passkey-removed", { ask: "remove-passkey", id: entry.modelData.id }) }
            }
        }
    }

    TextButton { visible: !section.adding; text: qsTr("Add a security key…"); enabled: !section.doing; onClicked: { section.adding = true; section.news = section.problem = ""; } }
    ColumnLayout {
        visible: section.adding
        spacing: 8
        RowLayout {
            spacing: 10
            Field { id: label; label: qsTr("Name of the passkey"); placeholder: qsTr("Security key") }
            Field { id: pin; label: qsTr("PIN of the key"); hint: qsTr("Empty if it has a fingerprint reader."); secret: true; onAccepted: add.clicked() }
        }
        Label { visible: section.doing === "passkey-added"; Layout.fillWidth: true; color: Theme.warning; text: qsTr("Plug in the key and touch it when it blinks."); Accessible.role: Accessible.AlertMessage }
        RowLayout {
            spacing: 8
            TextButton { text: qsTr("Cancel"); enabled: !section.doing; onClicked: { section.adding = false; pin.text = ""; } }
            TextButton { id: add; text: section.doing === "passkey-added" ? qsTr("Please wait…") : qsTr("Add"); kind: "primary"; enabled: !section.doing; onClicked: if (enabled) section.change("passkey-added", { ask: "add-passkey", name: label.text.trim() || qsTr("Security key"), pin: pin.text }) }
        }
    }
}
