import QtQuick
import QtQuick.Layouts
import "."

// The keys and the commands.
Dialog {
    id: dialog

    title: qsTr("Keys and commands")
    preferredWidth: 620

    readonly property var keys: [
        ["Ctrl+K", qsTr("Switch the conversation")], ["Ctrl+P", qsTr("All actions")],
        ["Ctrl+F", qsTr("Search here")], ["Ctrl+Shift+F", qsTr("Search everywhere")],
        ["Ctrl+J", qsTr("Inbox: unread, mentions, bookmarks")],
        ["Alt+↑ / Alt+↓", qsTr("Previous and next conversation")], ["Alt+Shift+↑ / ↓", qsTr("Previous and next unread conversation")],
        ["Ctrl+T", qsTr("Join or write to somebody")], ["Ctrl+W", qsTr("Close conversation")],
        ["Ctrl+N", qsTr("Add a network")], ["Ctrl+,", qsTr("Settings")], ["Ctrl+L", qsTr("Lock Ferrix")], ["Ctrl+/", qsTr("This overview")],
        [qsTr("Enter"), qsTr("Send")], [qsTr("Shift+Enter"), qsTr("New line")], ["Tab", qsTr("Complete a name or a command")],
        ["↑", qsTr("Last own text, in an empty field")], ["Ctrl+B / I", qsTr("Bold, italic")],
        ["Alt+M / V / H", qsTr("In a call: microphone, camera, raise a hand")],
        ["PgUp / PgDn", qsTr("Scroll the messages")], ["Esc", qsTr("Close what is open")]
    ]

    component Line: RowLayout {
        property string keys
        property string meaning
        spacing: 12
        Label { text: keys; font.family: "monospace"; font.pixelSize: Theme.small; Layout.preferredWidth: 190; Layout.alignment: Qt.AlignTop }
        Label { text: meaning; Layout.fillWidth: true }
    }
    Repeater {
        model: dialog.visible ? dialog.keys : []
        Line { required property var modelData; keys: modelData[0]; meaning: modelData[1] }
    }
    Label { Layout.topMargin: 8; text: qsTr("Commands"); font.pixelSize: Theme.large; font.weight: Font.DemiBold; Accessible.role: Accessible.Heading }
    Repeater {
        model: dialog.visible ? Ferrix.commands("") : []
        Line { required property var modelData; keys: "/" + modelData.name + " " + modelData.usage; meaning: Ferrix.about(modelData) }
    }
}
