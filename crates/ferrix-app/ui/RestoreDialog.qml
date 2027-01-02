import QtQuick
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import "."

// Takes a backup to begin with.
Dialog {
    id: dialog

    property string file: ""
    property bool waiting: false
    property string problem: ""

    title: qsTr("Restore a backup")
    preferredWidth: 460

    function begin() {
        file = problem = passphrase.text = "";
        waiting = false;
        open();
        choose.open();
    }
    function go() {
        if (waiting || !file || !passphrase.text)
            return;
        waiting = true;
        problem = "";
        Ferrix.ask("restore", { file: file, passphrase: passphrase.text });
    }
    onClosed: passphrase.text = ""

    Dialogs.FileDialog {
        id: choose
        title: qsTr("Choose a backup")
        nameFilters: [qsTr("Backups of Ferrix (%1)").arg("*.ferrix-backup"), qsTr("All files (%1)").arg("*")]
        onAccepted: { dialog.file = selectedFile.toString(); passphrase.input.forceActiveFocus(); }
    }
    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "safe" || event.about !== "restore")
                return;
            dialog.waiting = false;
            if (event.problem)
                dialog.problem = event.problem.why === "wrong" ? qsTr("The passphrase is wrong, or this is no backup of Ferrix.") : Ferrix.safeProblem(event.problem);
            else
                dialog.close();
        }
    }

    RowLayout {
        spacing: 10
        Label { Layout.fillWidth: true; elide: Text.ElideMiddle; wrapMode: Text.NoWrap; text: dialog.file ? Ferrix.localPath(dialog.file) : qsTr("No file chosen") }
        TextButton { text: qsTr("Choose…"); enabled: !dialog.waiting; onClicked: choose.open() }
    }
    Field { id: passphrase; label: qsTr("Passphrase of the backup"); secret: true; onAccepted: dialog.go() }
    Label { Layout.fillWidth: true; color: Theme.muted; font.pixelSize: Theme.small; text: qsTr("For encrypted conversations this is a new device: another device of yours has to approve it. Connections begin at once.") }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }

    buttons: [
        TextButton { text: qsTr("Cancel"); enabled: !dialog.waiting; onClicked: dialog.close() },
        TextButton { text: dialog.waiting ? qsTr("Please wait…") : qsTr("Restore"); kind: "primary"; enabled: !dialog.waiting && dialog.file !== "" && passphrase.text !== ""; onClicked: dialog.go() }
    ]
}
