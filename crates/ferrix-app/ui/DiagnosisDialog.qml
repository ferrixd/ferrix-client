import QtQuick
import QtQuick.Layouts
import "."

// Goes the way to a server step by step, and shows where it ends.
Dialog {
    id: dialog

    property var network: null
    /// What was found, or null while Ferrix still looks.
    property var checks: null

    title: qsTr("Check the connection")

    function begin(what) {
        if (!what)
            return;
        network = what;
        again();
        open();
    }
    function again() {
        checks = null;
        Ferrix.ask("diagnose", { id: network.id });
    }
    function stepName(check) {
        switch (check.step) {
        case "name": return qsTr("The name %1 is known").arg(check.what);
        case "address": return qsTr("%1 answers").arg(check.what);
        case "connection": return check.what ? qsTr("Secure connection (%1)").arg(check.what) : qsTr("Connection");
        default: return qsTr("The server speaks IRC");
        }
    }
    /// What the steps mean together.
    readonly property string advice: {
        if (!checks)
            return "";
        const failed = step => checks.some(check => check.step === step && check.problem);
        const worked = step => checks.some(check => check.step === step && !check.problem);
        if (checks.length === 0)
            return qsTr("Ferrix does not try this way: something in the settings does not fit. The message above the conversation says what.");
        if (failed("name"))
            return qsTr("The name was not found. Either it is written wrong, or this device is offline.");
        if (failed("address") && !worked("address"))
            return qsTr("The name is right, but nobody answers there. The server is down, the port is wrong, or a firewall is in between. Many servers can also be reached over WebSocket at port 443; that is in the settings of the network.");
        if (failed("connection"))
            return qsTr("Something answers, but no connection that is good enough comes about.");
        if (failed("irc"))
            return qsTr("The connection is fine, but there is no IRC server behind it.");
        if (failed("address"))
            return qsTr("Everything works, though not over every address. Ferrix takes one that answers.");
        return qsTr("Everything works.");
    }

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what === "diagnosis" && dialog.network && event.network === dialog.network.id)
                dialog.checks = event.checks;
        }
    }

    Label {
        Layout.fillWidth: true
        color: Theme.muted
        text: dialog.checks ? dialog.advice : qsTr("This takes a few seconds …")
        Accessible.role: Accessible.AlertMessage
    }
    Repeater {
        model: dialog.checks || []
        RowLayout {
            id: line
            required property var modelData
            spacing: 10
            Layout.fillWidth: true
            Accessible.role: Accessible.StaticText
            Accessible.name: name.text + ": " + (modelData.problem ? modelData.problem : qsTr("yes"))
            Icon {
                Layout.alignment: Qt.AlignTop
                name: line.modelData.problem ? "warning" : "check"
                color: line.modelData.problem ? Theme.warning : Theme.ok
                size: 20
            }
            ColumnLayout {
                spacing: 2
                Label { id: name; Layout.fillWidth: true; text: dialog.stepName(line.modelData) }
                Label {
                    visible: text !== ""
                    Layout.fillWidth: true
                    text: line.modelData.problem || ""
                    color: Theme.muted
                    font.pixelSize: Theme.small
                }
            }
            Label { text: qsTr("%1 ms").arg(line.modelData.milliseconds); color: Theme.muted; font.pixelSize: Theme.small; Layout.alignment: Qt.AlignTop }
        }
    }

    buttons: [
        TextButton { text: qsTr("Check again"); enabled: dialog.checks !== null; onClicked: dialog.again() },
        TextButton { text: qsTr("Close"); kind: "primary"; onClicked: dialog.close() }
    ]
}
