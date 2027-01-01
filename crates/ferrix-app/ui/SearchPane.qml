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

    Connections {
        target: Ferrix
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
            hint: qsTr("Also: from:nick  in:channel  has:link  before:2026-12-31  after:2026-01-01")
            onTextChanged: delay.restart()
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
            delegate: AbstractButton {
                id: item
                required property string json
                readonly property var hit: JSON.parse(json)

                width: ListView.view.width
                implicitHeight: texts.implicitHeight + 16
                Accessible.name: hit.nick + ": " + hit.text
                onClicked: pane.hitChosen(hit.conversation, hit.id)
                background: Rectangle {
                    color: item.hovered || item.visualFocus ? Theme.raised : "transparent"
                }
                padding: 8
                leftPadding: 14
                contentItem: ColumnLayout {
                    id: texts
                    spacing: 2
                    RowLayout {
                        Label { text: item.hit.nick; color: Theme.nameColor(item.hit.color); font.weight: Font.DemiBold }
                        Label {
                            Layout.fillWidth: true
                            text: item.hit.name + " · " + Ferrix.day(item.hit.time) + ", " + Ferrix.time(item.hit.time)
                            color: Theme.muted
                            font.pixelSize: Theme.small
                            elide: Text.ElideRight
                            wrapMode: Text.NoWrap
                        }
                    }
                    Label { Layout.fillWidth: true; text: item.hit.text; maximumLineCount: 3; elide: Text.ElideRight }
                }
            }
        }
    }
}
