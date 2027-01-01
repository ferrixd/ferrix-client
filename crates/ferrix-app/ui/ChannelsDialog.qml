import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// The public channels of a network.
Dialog {
    id: dialog

    property var channels: null
    property bool large: false

    title: qsTr("Channels of %1").arg(Ferrix.network ? Ferrix.network.name : "")
    preferredWidth: 560

    function begin(text) {
        channels = null;
        words.text = text || "";
        open();
        words.input.forceActiveFocus();
        find();
    }
    function find() {
        delay.stop();
        Ferrix.question({ ask: "channels", text: words.text.trim() });
    }

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what === "answer" && event.answer === "channels" && event.text === words.text.trim()) {
                dialog.channels = event.channels;
                dialog.large = event.large;
            }
        }
    }
    Timer { id: delay; interval: 400; onTriggered: dialog.find() }

    Field {
        id: words
        label: qsTr("Part of the name or the topic")
        onTextChanged: if (dialog.visible) delay.restart()
        onAccepted: dialog.find()
    }
    Label {
        Layout.fillWidth: true
        visible: text !== ""
        color: Theme.muted
        font.pixelSize: Theme.small
        text: !dialog.channels ? qsTr("Asking the server…") : dialog.channels.length === 0 ? qsTr("No public channel fits.") : dialog.large && !words.text.trim() ? qsTr("This network has very many channels. These are the largest ones; enter a word to find others.") : dialog.channels.length >= 200 ? qsTr("The 200 largest channels:") : ""
    }
    ListView {
        Layout.fillWidth: true
        Layout.preferredHeight: 380
        clip: true
        model: dialog.channels || []
        Accessible.role: Accessible.List
        ScrollBar.vertical: ScrollBar {}
        delegate: AbstractButton {
            id: entry
            required property var modelData
            width: ListView.view.width
            implicitHeight: lines.implicitHeight + 14
            padding: 7
            Accessible.name: modelData.name + ", " + qsTr("Members: %1").arg(modelData.people)
            background: Rectangle { radius: 8; color: entry.hovered || entry.visualFocus ? Theme.raised : "transparent" }
            contentItem: ColumnLayout {
                id: lines
                spacing: 1
                RowLayout {
                    Label { text: entry.modelData.name; font.weight: Font.DemiBold; Layout.fillWidth: true; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                    Label { visible: entry.modelData.joined; text: qsTr("joined"); color: Theme.ok; font.pixelSize: Theme.small }
                    Icon { name: "people"; size: 14; color: Theme.muted }
                    Label { text: entry.modelData.people; color: Theme.muted; font.pixelSize: Theme.small }
                }
                Label { visible: text !== ""; Layout.fillWidth: true; text: entry.modelData.topic; color: Theme.muted; font.pixelSize: Theme.small; maximumLineCount: 2; elide: Text.ElideRight }
            }
            onClicked: {
                Ferrix.ask("send", { id: Ferrix.network.id + "/", text: "/join " + modelData.name });
                dialog.close();
            }
        }
    }
}
