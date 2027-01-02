import QtQuick
import QtQuick.Layouts
import "."

// Before there is anything to show: the passphrase, the first network, or why
// Ferrix cannot start.
Rectangle {
    id: page

    readonly property var overview: Ferrix.overview
    readonly property string stage: overview.stage
    readonly property bool isNew: stage === "new"
    property bool waiting: false
    signal addRequested
    signal restoreRequested
    signal networksRequested

    color: Theme.background

    readonly property bool byPerson: stage === "locked" && Ferrix.device.person === "on"
    function unlockByPerson() {
        if (byPerson)
            Ferrix.askPerson("person-unlock");
    }
    onByPersonChanged: unlockByPerson()

    function unlock() {
        if (!isNew && stage !== "locked")
            return;
        passphrase.problem = "";
        repeated.problem = "";
        if (isNew && Array.from(passphrase.text).length < overview.minPassphrase) {
            passphrase.problem = qsTr("At least %1 characters are needed.").arg(overview.minPassphrase);
            return;
        }
        if (isNew && repeated.text !== passphrase.text) {
            repeated.problem = qsTr("This is not the same.");
            return;
        }
        waiting = true;
        Ferrix.ask("unlock", { passphrase: passphrase.text });
    }

    onStageChanged: {
        waiting = false;
        wipe.asked = forgotten.checked = false;
        passphrase.text = "";
        repeated.text = "";
        if (stage === "new" || stage === "locked")
            passphrase.input.forceActiveFocus();
        else if (stage === "ready")
            go.forceActiveFocus();
    }

    Connections {
        target: Ferrix
        function onHappened(event) {
            if (event.what !== "unlock-failed")
                return;
            page.waiting = false;
            passphrase.problem = event.why === "wrong" ? qsTr("The passphrase is wrong.") : event.why === "short" ? qsTr("The passphrase is too short.") : event.detail;
            passphrase.input.selectAll();
        }
    }

    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(460, parent.width - 40)
        spacing: 16

        Rectangle {
            Layout.alignment: Qt.AlignHCenter
            implicitWidth: 76
            implicitHeight: 76
            radius: 24
            color: Theme.primary
            Text {
                anchors.centerIn: parent
                text: "Fx"
                color: Theme.primaryText
                font.pixelSize: 34
                font.weight: Font.Black
            }
        }
        Label {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            font.pixelSize: Theme.title
            font.weight: Font.Bold
            Accessible.role: Accessible.Heading
            text: {
                switch (page.stage) {
                case "new": return qsTr("Protect your messages");
                case "locked": return qsTr("Ferrix is locked");
                case "failed": return qsTr("Ferrix cannot start");
                case "ready": return qsTr("Welcome to Ferrix");
                default: return "";
                }
            }
        }
        Label {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            color: Theme.muted
            text: {
                switch (page.stage) {
                case "new": return qsTr("This system has no key store that Ferrix can use. Choose a passphrase instead: it encrypts your messages and passwords on this device. Nobody can restore it.");
                case "locked": return qsTr("Enter the passphrase for your messages on this device.");
                case "failed": return page.overview.detail;
                case "ready": return qsTr("Add a network to begin. Ferrix talks only to the servers that you choose, and sends nothing to anybody else.");
                default: return "";
                }
            }
        }
        Field {
            id: passphrase
            visible: page.stage === "new" || page.stage === "locked"
            label: qsTr("Passphrase")
            secret: true
            onAccepted: page.isNew ? repeated.input.forceActiveFocus() : page.unlock()
        }
        Field {
            id: repeated
            visible: page.isNew
            label: qsTr("The same passphrase again")
            secret: true
            onAccepted: page.unlock()
        }
        TextButton {
            id: go
            Layout.alignment: Qt.AlignHCenter
            visible: page.stage !== "starting" && page.stage !== "failed"
            enabled: !page.waiting
            kind: "primary"
            text: page.stage === "ready" ? qsTr("Add a network") : page.isNew ? qsTr("Continue") : page.waiting ? qsTr("Opening…") : qsTr("Unlock")
            onClicked: page.stage === "ready" ? page.addRequested() : page.unlock()
        }
        TextButton {
            Layout.alignment: Qt.AlignHCenter
            visible: page.byPerson
            enabled: !page.waiting
            text: qsTr("Unlock with finger or face")
            onClicked: page.unlockByPerson()
        }
        Row {
            Layout.alignment: Qt.AlignHCenter
            visible: page.stage === "ready" || page.isNew
            spacing: 8
            TextButton { text: qsTr("Restore a backup…"); enabled: !page.waiting; onClicked: page.restoreRequested() }
            TextButton { text: qsTr("Networks from a file…"); visible: page.stage === "ready"; onClicked: page.networksRequested() }
        }
        TextButton {
            id: forgotten
            Layout.alignment: Qt.AlignHCenter
            visible: page.stage === "locked"
            checkable: true
            text: qsTr("Passphrase forgotten?")
            onClicked: wipe.asked = false
        }
        Label {
            visible: wipe.visible
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            color: Theme.warning
            text: qsTr("Nobody can open your messages without it. You can only delete everything on this device and begin anew, or restore a backup then.")
        }
        TextButton {
            id: wipe
            property bool asked: false
            Layout.alignment: Qt.AlignHCenter
            visible: page.stage === "locked" && forgotten.checked
            kind: "danger"
            text: asked ? qsTr("Really delete everything here") : qsTr("Delete everything…")
            onClicked: {
                if (asked) {
                    Ferrix.askPerson("person-off");
                    Ferrix.ask("wipe", {});
                }
                asked = !asked;
            }
        }
    }
}
