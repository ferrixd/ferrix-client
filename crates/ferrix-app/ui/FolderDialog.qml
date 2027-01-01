import QtQuick
import QtQuick.Layouts
import "."

// Puts a conversation into a new folder.
Dialog {
    id: dialog

    property var conversation: null

    title: qsTr("New folder")
    preferredWidth: 380

    function begin(what) {
        conversation = what;
        name.text = "";
        open();
        name.input.forceActiveFocus();
    }
    function go() {
        if (!name.text.trim())
            return;
        Ferrix.arrange(conversation.id, { folder: name.text.trim(), favorite: false, archived: false });
        close();
    }

    Field { id: name; label: qsTr("Name of the folder"); hint: dialog.conversation ? qsTr("%1 goes into it. A folder is gone with its last conversation.").arg(dialog.conversation.name) : ""; input.maximumLength: 60; onAccepted: dialog.go() }
    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: qsTr("Create"); kind: "primary"; enabled: name.text.trim() !== ""; onClicked: dialog.go() }
    ]
}
