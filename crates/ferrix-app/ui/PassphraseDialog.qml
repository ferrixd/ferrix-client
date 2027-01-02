import QtQuick
import QtQuick.Layouts
import "."

// Sets a passphrase for the database, changes it, or takes it away.
Dialog {
    id: dialog

    readonly property bool isSet: Ferrix.overview.protected === true
    readonly property int shortest: Ferrix.overview.minPassphrase || 10
    /// `set`, `remove`, or `person`: then a finger or the face opens Ferrix.
    property string goal: "set"
    property bool waiting: false
    property string problem: ""
    readonly property bool valid: !waiting && (!isSet || old.text !== "") && (goal !== "set" || (Array.from(fresh.text).length >= shortest && again.text === fresh.text))

    title: goal === "person" ? qsTr("Unlock with finger or face") : goal === "remove" ? qsTr("Remove the passphrase") : isSet ? qsTr("Change the passphrase") : qsTr("Set a passphrase")
    preferredWidth: 460

    function begin(what) {
        goal = what;
        waiting = false;
        problem = old.text = fresh.text = again.text = "";
        open();
        (isSet ? old : fresh).input.forceActiveFocus();
    }
    function save() {
        if (!valid)
            return;
        waiting = true;
        problem = "";
        Ferrix.ask("protect", { old: isSet ? old.text : null, new: goal === "remove" ? null : goal === "person" ? old.text : fresh.text });
    }
    /// What a finger opens is the passphrase, and so it has to be the new one.
    function done() {
        if (goal === "remove")
            Ferrix.askPerson("person-off");
        else if (goal === "person" || Ferrix.device.person === "on")
            Ferrix.askPerson("person-on", { passphrase: goal === "person" ? old.text : fresh.text });
        close();
    }
    onClosed: old.text = fresh.text = again.text = ""

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "safe" || event.about !== "protect")
                return;
            dialog.waiting = false;
            if (event.problem)
                dialog.problem = Ferrix.safeProblem(event.problem);
            else
                dialog.done();
        }
    }

    Label {
        Layout.fillWidth: true
        color: Theme.muted
        text: dialog.goal === "person" ? qsTr("The device keeps the passphrase then, and gives it out only after it has recognized you. Whoever else is set up there can open Ferrix too.") : dialog.goal === "remove" ? qsTr("The key store of the system opens your messages then. Whoever can use your login on this computer can read them. Ferrix cannot be locked any more.") : qsTr("It encrypts your messages and passwords on this device. Ferrix asks for it at every start, and when it was locked. Nobody can restore it: without it, everything here is lost.")
    }
    Field { id: old; visible: dialog.isSet; label: qsTr("Current passphrase"); secret: true; onAccepted: dialog.goal !== "set" ? dialog.save() : fresh.input.forceActiveFocus() }
    Field { id: fresh; visible: dialog.goal === "set"; label: qsTr("New passphrase"); secret: true; hint: qsTr("At least %1 characters. Several words are easier to remember.").arg(dialog.shortest); onAccepted: again.input.forceActiveFocus() }
    Field { id: again; visible: dialog.goal === "set"; label: qsTr("The same passphrase again"); secret: true; problem: text && text !== fresh.text ? qsTr("This is not the same.") : ""; onAccepted: dialog.save() }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }

    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: dialog.waiting ? qsTr("Please wait…") : dialog.goal === "remove" ? qsTr("Remove") : qsTr("Save"); kind: dialog.goal === "remove" ? "danger" : "primary"; enabled: dialog.valid; onClicked: dialog.save() }
    ]
}
