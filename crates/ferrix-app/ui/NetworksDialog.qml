import QtQuick
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import "."

// Adds networks from a file. It may come from somebody else, so the person
// sees first what is in it.
Dialog {
    id: dialog

    property var networks: []
    property var chosen: []
    property string problem: ""

    title: qsTr("Networks from a file")

    function begin() {
        networks = chosen = [];
        problem = "";
        choose.open();
    }

    Dialogs.FileDialog {
        id: choose
        title: qsTr("Choose a file with networks")
        nameFilters: [qsTr("Networks (%1)").arg("*.json"), qsTr("All files (%1)").arg("*")]
        onAccepted: { dialog.open(); Ferrix.ask("read-networks", { file: selectedFile.toString() }); }
    }
    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "networks-read")
                return;
            dialog.problem = event.problem ? Ferrix.safeProblem(event.problem) : "";
            dialog.networks = event.networks;
            dialog.chosen = event.networks.map(network => !network.known);
        }
    }

    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }
    Label { visible: !dialog.problem; Layout.fillWidth: true; color: Theme.muted; text: dialog.networks.length ? qsTr("Ferrix connects to what you choose here. Passwords are not in such a file; enter them afterwards.") : qsTr("There are no networks in this file.") }
    Repeater {
        model: dialog.networks
        Toggle {
            required property var modelData
            required property int index
            text: (modelData.name ? modelData.name + " – " : "") + modelData.host + ":" + modelData.port
            hint: [modelData.known ? qsTr("You have this one already.") : "", modelData.tls ? "" : qsTr("Not encrypted"), modelData.account ? qsTr("Account %1").arg(modelData.account) : qsTr("As %1, without an account").arg(modelData.nick), modelData.channels.join(" ")].filter(t => t).join(" · ")
            checked: dialog.chosen[index] === true
            onClicked: {
                const now = dialog.chosen.slice();
                now[index] = checked;
                dialog.chosen = now;
            }
        }
    }

    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton {
            text: qsTr("Add")
            kind: "primary"
            enabled: dialog.chosen.includes(true)
            onClicked: {
                Ferrix.ask("take-networks", { which: dialog.chosen.map((on, at) => on ? at : -1).filter(at => at >= 0) });
                dialog.close();
            }
        }
    ]
}
