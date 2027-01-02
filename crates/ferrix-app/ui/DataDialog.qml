import QtQuick
import QtQuick.Layouts
import "."

// What is on this device: backups, files for other programs, and deleting.
Dialog {
    id: dialog

    readonly property var current: Ferrix.current
    readonly property bool hasCurrent: !!current.id && current.kind !== "server"
    /// Whether only the open conversation is meant.
    property bool only: false
    readonly property string which: only && hasCurrent ? current.name : ""
    /// What is being written, until it is done.
    property string doing: ""
    property string problem: ""
    property string news: ""
    /// Where the last file is.
    property string folder: ""
    signal networksWanted

    title: qsTr("My data on this device")
    preferredWidth: 600

    function begin() {
        doing = problem = news = folder = passphrase.text = again.text = "";
        only = false;
        forget.asked = wipe.asked = false;
        open();
    }
    function write(what, details) {
        doing = what;
        problem = news = folder = "";
        Ferrix.ask(what, details);
    }
    onClosed: passphrase.text = again.text = ""
    onOnlyChanged: forget.asked = false

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "safe")
                return;
            dialog.doing = "";
            if (event.problem) {
                dialog.problem = Ferrix.safeProblem(event.problem);
                return;
            }
            dialog.folder = event.folder || "";
            switch (event.about) {
            case "back-up":
                passphrase.text = again.text = "";
                dialog.news = qsTr("The backup is written. Keep its passphrase: nobody can restore it.") + "\n" + event.path;
                break;
            case "messages": dialog.news = qsTr("Messages written: %1").arg(event.count) + "\n" + event.path; break;
            case "networks": dialog.news = qsTr("Networks written: %1").arg(event.count) + "\n" + event.path; break;
            case "wipe": dialog.close(); break;
            }
        }
    }

    component Heading: Label {
        Layout.topMargin: 6
        font.pixelSize: Theme.large
        font.weight: Font.DemiBold
        color: Theme.primary
        Accessible.role: Accessible.Heading
    }
    component Note: Label {
        Layout.fillWidth: true
        color: Theme.muted
        font.pixelSize: Theme.small
    }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.news; color: Theme.ok; Accessible.role: Accessible.AlertMessage }
    TextButton { visible: dialog.folder !== ""; text: qsTr("Open the folder"); onClicked: Qt.openUrlExternally(dialog.folder) }
    Note { text: qsTr("Files go to your folder for downloads, each with a name of its own.") }

    Heading { text: qsTr("Backup"); Layout.topMargin: 0 }
    Note { text: qsTr("Everything that is here: networks, passwords and messages, encrypted with a passphrase. Only the keys of this device for encrypted conversations are left out. A new Ferrix can restore it at its first start.") }
    RowLayout {
        spacing: 10
        Field { id: passphrase; label: qsTr("Passphrase for the backup"); secret: true; hint: qsTr("At least %1 characters.").arg(Ferrix.overview.minPassphrase || 10) }
        Field { id: again; label: qsTr("The same passphrase again"); secret: true; problem: text && text !== passphrase.text ? qsTr("This is not the same.") : "" }
    }
    TextButton {
        text: dialog.doing === "back-up" ? qsTr("Please wait…") : qsTr("Write a backup")
        enabled: !dialog.doing && Array.from(passphrase.text).length >= (Ferrix.overview.minPassphrase || 10) && passphrase.text === again.text
        onClicked: dialog.write("back-up", { passphrase: passphrase.text })
    }

    Heading { text: qsTr("Networks") }
    Note { text: qsTr("The list of your networks with their channels, for another device or for somebody else. Passwords are not in it, but your names are.") }
    Flow {
        Layout.fillWidth: true
        spacing: 8
        TextButton { text: qsTr("Write networks"); enabled: !dialog.doing && Ferrix.overview.networks > 0; onClicked: dialog.write("write-networks", {}) }
        TextButton { text: qsTr("Add networks from a file…"); onClicked: { dialog.close(); dialog.networksWanted(); } }
    }

    Heading { text: qsTr("Messages") }
    Choice {
        visible: dialog.hasCurrent
        label: qsTr("Which ones")
        value: dialog.only
        options: [{ value: false, name: qsTr("All conversations") }, { value: true, name: qsTr("Only %1").arg(dialog.current.name || "") }]
        onChosen: value => dialog.only = value
    }
    Note { text: qsTr("Such a file is not encrypted, also where the conversation is. Whoever has the file can read it."); color: Theme.warning }
    Flow {
        Layout.fillWidth: true
        spacing: 8
        TextButton { text: dialog.doing === "write-messages" ? qsTr("Please wait…") : qsTr("Write as text"); enabled: !dialog.doing; onClicked: dialog.write("write-messages", { form: "text", id: dialog.which ? dialog.current.id : null }) }
        TextButton { text: qsTr("Write as JSON"); enabled: !dialog.doing; onClicked: dialog.write("write-messages", { form: "json", id: dialog.which ? dialog.current.id : null }) }
        TextButton {
            id: forget
            property bool asked: false
            kind: "danger"
            text: !asked ? qsTr("Delete messages…") : dialog.which ? qsTr("Really delete those of %1").arg(dialog.which) : qsTr("Really delete all messages")
            onClicked: {
                if (!asked) {
                    asked = true;
                    return;
                }
                asked = false;
                Ferrix.ask("forget-messages", { id: dialog.which ? dialog.current.id : null });
                dialog.problem = dialog.folder = "";
                dialog.news = qsTr("The messages are deleted on this device.");
            }
        }
    }
    Note { text: qsTr("Deleting is only for this device. Bookmarks go as well. What the server keeps can come back from there.") }

    Heading { text: qsTr("Delete everything") }
    Note { text: qsTr("Networks, passwords, messages, keys and settings on this device. Ferrix begins anew then. Your accounts on the servers stay, and so do files you have saved. Nobody can undo this.") }
    TextButton {
        id: wipe
        property bool asked: false
        kind: "danger"
        text: asked ? qsTr("Really delete everything here") : qsTr("Delete everything…")
        enabled: !dialog.doing
        onClicked: {
            if (asked)
                dialog.write("wipe", {});
            asked = !asked;
        }
    }
}
