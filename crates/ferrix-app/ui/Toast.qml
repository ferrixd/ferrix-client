import QtQuick
import QtQuick.Layouts
import "."

// A short message that goes away by itself, sometimes with something to do.
Rectangle {
    id: toast

    property string text
    property string actionName
    property var action: null

    function show(what, name, run) {
        text = what;
        actionName = name || "";
        action = run || null;
        timer.restart();
    }

    visible: text !== ""
    width: Math.min(row.implicitWidth + 28, parent.width - 32)
    height: row.implicitHeight + 20
    radius: 12
    color: Theme.raised
    border.color: Theme.border

    Timer { id: timer; interval: toast.action ? 15000 : 7000; onTriggered: toast.text = "" }

    RowLayout {
        id: row
        anchors.fill: parent
        anchors.margins: 10
        anchors.leftMargin: 16
        spacing: 12
        Label { Layout.fillWidth: true; text: toast.text; Accessible.role: Accessible.AlertMessage }
        TextButton {
            visible: toast.actionName !== ""
            text: toast.actionName
            kind: "primary"
            onClicked: {
                const run = toast.action;
                toast.text = "";
                run();
            }
        }
        IconButton { symbol: "close"; size: 14; text: qsTr("Close"); onClicked: toast.text = "" }
    }
}
