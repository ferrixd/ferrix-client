import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// Search in the messages on this device.
Rectangle {
    id: pane

    property int found: -1
    signal hitChosen(string conversation, int message)

    implicitWidth: 320
    color: Theme.sidebar

    /// `here` looks only in the conversation that is open.
    function begin(here) {
        const name = Ferrix.current.name;
        input.text = here && name ? "in:" + name + " " : "";
        input.input.forceActiveFocus();
        input.input.cursorPosition = input.text.length;
    }

    /// Looks for a text in all conversations.
    function look(text) {
        input.text = text;
        // Also for the same text as before: there may be new messages.
        delay.restart();
        input.input.forceActiveFocus();
        input.input.cursorPosition = input.text.length;
    }

    function tokens() {
        return input.text.split(/\s+/).filter(token => token);
    }
    /// Adds an operator, or takes it away.
    function turn(token) {
        const now = tokens();
        input.text = (now.includes(token) ? now.filter(t => t !== token) : [...now, token]).join(" ") + " ";
        input.input.forceActiveFocus();
        input.input.cursorPosition = input.text.length;
    }

    Connections {
        target: Ferrix
        function onLocked() { input.text = ""; pane.found = -1; }
        function onHappened(event) {
            if (event.what === "found" && event.query === input.text)
                pane.found = event.count;
        }
    }
    Timer {
        id: delay
        interval: 200
        onTriggered: Ferrix.ask("search", { text: input.text })
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.topMargin: 12
        spacing: 8
        Field {
            id: input
            Layout.leftMargin: 12
            Layout.rightMargin: 12
            label: qsTr("Search")
            hint: qsTr("Also: from:nick  in:channel  server:name  before:2026-12-31  after:2026-01-01")
            onTextChanged: delay.restart()
        }
        Flow {
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.rightMargin: 12
            spacing: 6
            Repeater {
                model: [{ token: "has:file", name: qsTr("Files") }, { token: "has:image", name: qsTr("Pictures") }, { token: "has:video", name: qsTr("Videos") }, { token: "has:link", name: qsTr("Links") }, { token: "has:reaction", name: qsTr("Reactions") }, { token: "is:mention", name: qsTr("Mentions") }, { token: "is:bookmarked", name: qsTr("Bookmarks") }]
                Chip {
                    required property var modelData
                    text: modelData.name
                    checked: pane.tokens().includes(modelData.token)
                    onClicked: pane.turn(modelData.token)
                }
            }
        }
        Label {
            Layout.leftMargin: 14
            visible: pane.found >= 0 && input.text.trim() !== ""
            text: pane.found === 0 ? qsTr("Nothing was found on this device.") : pane.found >= 200 ? qsTr("The newest 200 messages:") : qsTr("Messages found: %1").arg(pane.found)
            color: Theme.muted
            font.pixelSize: Theme.small
        }
        ListView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: Ferrix.hits
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Found messages")
            ScrollBar.vertical: ScrollBar {}
            delegate: HitRow { onClicked: pane.hitChosen(hit.conversation, hit.id) }
        }
    }
}
