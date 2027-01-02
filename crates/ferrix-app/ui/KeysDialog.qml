import QtQuick
import QtQuick.Layouts
import "."

// Other keys for what Ferrix does.
Dialog {
    id: dialog

    /// The action that waits for its keys.
    property string waiting: ""
    /// What is wrong, and with which action.
    property string problem: ""
    property string about: ""

    title: qsTr("Choose your own keys")
    preferredWidth: 620
    onClosed: waiting = problem = ""

    Label { Layout.fillWidth: true; color: Theme.muted; text: qsTr("Choose “Change”, then press the keys. Esc leaves them as they are, Backspace takes them away.") }

    Repeater {
        model: dialog.visible ? Shortcuts.all : []
        ColumnLayout {
            id: line
            required property var modelData
            readonly property bool waits: dialog.waiting === modelData.id
            Layout.fillWidth: true
            spacing: 4
            RowLayout {
                spacing: 8
                Label { Layout.fillWidth: true; text: line.modelData.name }
                Label { text: Shortcuts.shown(line.modelData.id) || qsTr("none"); wrapMode: Text.NoWrap; color: Theme.muted; font.family: "monospace"; font.pixelSize: Theme.small }
                TextButton {
                    visible: typeof Shortcuts.chosen[line.modelData.id] === "string"
                    text: qsTr("As before")
                    Accessible.name: qsTr("%1: as before").arg(line.modelData.name)
                    onClicked: { dialog.problem = Shortcuts.back(line.modelData.id); dialog.waiting = ""; dialog.about = line.modelData.id; }
                }
                TextButton {
                    id: change
                    text: line.waits ? qsTr("Press the keys…") : qsTr("Change")
                    kind: line.waits ? "primary" : "plain"
                    Accessible.name: line.waits ? text : qsTr("%1: change the keys").arg(line.modelData.name)
                    onClicked: { dialog.problem = ""; dialog.about = dialog.waiting = line.modelData.id; forceActiveFocus(); }
                    onActiveFocusChanged: if (!activeFocus && line.waits) dialog.waiting = ""
                    // Otherwise the keys would do what they do now.
                    Keys.onShortcutOverride: event => event.accepted = line.waits
                    Keys.onPressed: event => {
                        if (!line.waits)
                            return;
                        event.accepted = true;
                        const plain = !(event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier));
                        if (plain && event.key === Qt.Key_Escape) {
                            dialog.waiting = dialog.problem = "";
                            return;
                        }
                        if (plain && event.key === Qt.Key_Backspace) {
                            Shortcuts.choose(line.modelData.id, "");
                            dialog.waiting = dialog.problem = "";
                            return;
                        }
                        const keys = Shortcuts.read(event);
                        if (!keys)
                            return;
                        dialog.problem = Shortcuts.problem(line.modelData.id, keys);
                        if (dialog.problem)
                            return;
                        Shortcuts.choose(line.modelData.id, keys);
                        dialog.waiting = "";
                    }
                }
            }
            Label { visible: dialog.about === line.modelData.id && dialog.problem !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }
        }
    }

    buttons: [
        TextButton { text: qsTr("All as before"); visible: Object.keys(Shortcuts.chosen).length > 0; onClicked: { dialog.problem = dialog.waiting = ""; Shortcuts.reset(); } },
        TextButton { text: qsTr("Close"); kind: "primary"; onClicked: dialog.close() }
    ]
}
