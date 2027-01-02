import QtQuick
import QtQuick.Layouts
import "."

// The client certificates that log in to the account.
ColumnLayout {
    id: section

    /// Null as long as the server has no such login.
    property var certificates: null
    readonly property var network: Ferrix.network
    readonly property string own: plain(network ? network.certificate : "")
    readonly property bool inUse: !!network && network.config.method === "external"
    property string doing: ""
    property string problem: ""
    property string news: ""
    /// The certificate that is removed now.
    property string removed: ""

    visible: !!certificates
    spacing: 10

    function plain(fingerprint) { return (fingerprint || "").replace(/:/g, "").toLowerCase(); }
    function begin() {
        certificates = null;
        doing = problem = news = removed = "";
        look();
    }
    function look() { Ferrix.question({ ask: "certificates" }); }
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
            if (event.what !== "answer" || !section.network || event.network !== section.network.id)
                return;
            if (event.answer === "certificates") {
                section.certificates = event.certificates;
            } else if (event.answer === "done" && event.about === section.doing) {
                section.doing = section.removed = "";
                if (event.outcome !== "done") {
                    section.problem = Ferrix.refusal(event);
                    return;
                }
                if (event.about === "certificate-added")
                    section.news = qsTr("From the next connection on, this device logs in with its certificate.");
                section.look();
            }
        }
    }

    Label { text: qsTr("Certificates"); font.pixelSize: Theme.large; font.weight: Font.DemiBold; Accessible.role: Accessible.Heading }
    Label { Layout.fillWidth: true; color: Theme.muted; text: qsTr("With a certificate, this device logs in without sending a password. Its key is only in the encrypted database here.") }
    Label { visible: text !== ""; Layout.fillWidth: true; text: section.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }
    Label { visible: text !== ""; Layout.fillWidth: true; text: section.news; color: Theme.ok; Accessible.role: Accessible.AlertMessage }

    Repeater {
        model: section.certificates || []
        ColumnLayout {
            id: entry
            required property string modelData
            readonly property bool here: section.own !== "" && section.plain(modelData) === section.own
            spacing: 6
            RowLayout {
                spacing: 10
                Icon { name: "shield"; size: 16; color: entry.here ? Theme.ok : Theme.muted }
                ColumnLayout {
                    spacing: 0
                    Label { Layout.fillWidth: true; text: entry.here ? qsTr("This device") : qsTr("Another device"); font.weight: entry.here ? Font.DemiBold : Font.Normal }
                    Label { Layout.fillWidth: true; color: Theme.muted; font.pixelSize: Theme.small; font.family: "monospace"; wrapMode: Text.NoWrap; elide: Text.ElideMiddle; text: entry.modelData; Accessible.name: entry.modelData }
                }
                TextButton { text: qsTr("Remove"); onClicked: section.removed = section.removed === entry.modelData ? "" : entry.modelData }
            }
            RowLayout {
                visible: section.removed === entry.modelData
                spacing: 8
                Label { Layout.fillWidth: true; color: Theme.warning; text: entry.here ? qsTr("This device needs the password again then.") : qsTr("It does not log in any more then.") }
                TextButton { text: qsTr("Remove"); kind: "danger"; enabled: !section.doing; onClicked: section.change("certificate-removed", { ask: "remove-certificate", fingerprint: entry.modelData }) }
            }
        }
    }
    TextButton {
        visible: !!section.certificates && !(section.inUse && section.certificates.some(it => section.plain(it) === section.own))
        text: section.doing === "certificate-added" ? qsTr("Please wait…") : qsTr("Log in with a certificate from now on")
        enabled: !section.doing
        onClicked: section.change("certificate-added", { ask: "add-certificate" })
    }
}
