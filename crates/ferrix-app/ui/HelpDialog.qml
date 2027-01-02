import QtQuick
import QtQuick.Layouts
import "."

// The keys and the commands.
Dialog {
    id: dialog

    title: qsTr("Keys and commands")
    preferredWidth: 620

    signal keysRequested

    // These cannot be changed.
    readonly property var fixed: [
        [qsTr("Enter"), qsTr("Send")], [qsTr("Shift+Enter"), qsTr("New line")], ["Tab", qsTr("Complete a name or a command")],
        ["↑", qsTr("Last own text, in an empty field")], [qsTr("Ctrl") + "+B / I", qsTr("Bold, italic")],
        [qsTr("PgUp / PgDn"), qsTr("Scroll the messages")], ["Esc", qsTr("Close what is open")]
    ]
    readonly property var keys: Shortcuts.all.map(action => [Shortcuts.shown(action.id) || qsTr("none"), action.name]).concat(fixed)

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
    TextButton { text: qsTr("Choose your own keys…"); onClicked: dialog.keysRequested() }
    Label { Layout.topMargin: 8; text: qsTr("Commands"); font.pixelSize: Theme.large; font.weight: Font.DemiBold; Accessible.role: Accessible.Heading }
    Repeater {
        model: dialog.visible ? Ferrix.commands("") : []
        Line { required property var modelData; keys: "/" + modelData.name + " " + modelData.usage; meaning: Ferrix.about(modelData) }
    }
}
