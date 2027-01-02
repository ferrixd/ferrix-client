import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// On a phone: the other networks, or what can be done with this one.
Sheet {
    id: sheet

    property bool choosing: false
    readonly property var network: Ferrix.network
    readonly property bool online: !!network && network.phase === "online"
    signal networkChosen(int id)
    signal addRequested
    signal editRequested
    signal securityRequested
    signal diagnosisRequested
    signal channelsRequested
    signal staffRequested

    title: choosing ? qsTr("Networks") : network ? network.name : ""

    function begin(what) {
        choosing = what === "networks";
        open();
    }
    function run(what) {
        close();
        what();
    }

    Repeater {
        model: sheet.choosing ? Ferrix.networks : null
        NetworkRow {
            required property string json
            network: JSON.parse(json)
            onClicked: sheet.run(() => sheet.networkChosen(network.id))
        }
    }
    SheetItem { visible: sheet.choosing; symbol: "plus"; text: qsTr("Add a network"); onClicked: sheet.run(() => sheet.addRequested()) }

    SheetItem {
        readonly property bool on: !!sheet.network && sheet.network.phase !== "offline"
        visible: !sheet.choosing && !!sheet.network
        symbol: on ? "close" : "check"
        text: on ? qsTr("Disconnect") : qsTr("Connect")
        onClicked: sheet.run(() => Ferrix.ask(on ? "disconnect" : "connect", { id: sheet.network.id }))
    }
    SheetItem { visible: !sheet.choosing; enabled: sheet.online; symbol: "search"; text: qsTr("Find channels…"); onClicked: sheet.run(() => sheet.channelsRequested()) }
    SheetItem { visible: !sheet.choosing; symbol: "gear"; text: qsTr("Edit network…"); onClicked: sheet.run(() => sheet.editRequested()) }
    SheetItem { visible: !sheet.choosing; symbol: "shield"; text: qsTr("Security…"); onClicked: sheet.run(() => sheet.securityRequested()) }
    SheetItem { visible: !sheet.choosing; symbol: "warning"; text: qsTr("Check the connection…"); onClicked: sheet.run(() => sheet.diagnosisRequested()) }
    SheetItem {
        visible: !sheet.choosing
        enabled: sheet.online
        symbol: "key"
        text: sheet.network && sheet.network.staff ? qsTr("Administration") : qsTr("Log in as a server operator…")
        onClicked: sheet.run(() => sheet.staffRequested())
    }
}
