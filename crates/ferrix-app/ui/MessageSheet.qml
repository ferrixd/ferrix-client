import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// What can be done with a message, after a long press on it.
Sheet {
    id: sheet

    /// The `MessageRow`. It may go away while this is open.
    property var row: null
    readonly property var message: row ? row.message : ({})
    /// Whether the times of reminders are shown.
    property bool later: false

    title: qsTr("Message")
    onRowChanged: if (!row) close()
    onClosed: later = false

    function begin(what) {
        row = what;
        open();
    }
    function run(what) {
        const of = row;
        close();
        if (of)
            what(of);
    }

    TextEdit { id: clipboard; visible: false; textFormat: TextEdit.PlainText }

    RowLayout {
        visible: !!sheet.row && sheet.row.canReact && !sheet.later
        Layout.fillWidth: true
        Layout.margins: 6
        Repeater {
            model: ["👍", "❤️", "😂", "🎉", "😮", "😢"]
            Pressable {
                required property string modelData
                Layout.fillWidth: true
                implicitHeight: 48
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("React with %1").arg(modelData)
                onClicked: sheet.run(row => Ferrix.ask("react", { msgid: row.message.msgid, emoji: modelData, on: true }))
                background: Rectangle { radius: 12; color: parent.down ? Theme.tint(Theme.text, 0.1) : "transparent" }
                contentItem: Text { text: parent.modelData; font.family: Theme.emoji; font.pixelSize: 25; horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter }
            }
        }
        IconButton {
            symbol: "plus"
            text: qsTr("Another emoji")
            onClicked: emojis.open()
            EmojiMenu {
                id: emojis
                y: -height
                x: (parent ? parent.width : 0) - width
                onChosen: emoji => sheet.run(row => Ferrix.ask("react", { msgid: row.message.msgid, emoji: emoji, on: true }))
            }
        }
    }
    SheetItem {
        visible: !sheet.later && !!sheet.message.msgid && Ferrix.current.canWrite === true
        symbol: "reply"
        text: qsTr("Reply")
        onClicked: sheet.run(row => row.replyRequested())
    }
    SheetItem {
        visible: !sheet.later && !!sheet.message.text && (Ferrix.current.canWrite === true || Ferrix.current.canQueue === true)
        symbol: "more"
        text: qsTr("Quote")
        onClicked: sheet.run(row => row.quoteRequested())
    }
    SheetItem {
        visible: !sheet.later && !!sheet.message.text
        symbol: "forward"
        text: qsTr("Forward…")
        onClicked: sheet.run(row => row.forwardRequested())
    }
    SheetItem {
        visible: !sheet.later && !!sheet.message.text
        symbol: "copy"
        text: qsTr("Copy")
        onClicked: sheet.run(row => {
            clipboard.text = row.message.text;
            clipboard.selectAll();
            clipboard.copy();
            clipboard.clear();
        })
    }
    SheetItem {
        visible: !sheet.later && Ferrix.device.phone && !!sheet.message.text
        symbol: "share"
        text: qsTr("Share with another app…")
        onClicked: sheet.run(row => Ferrix.askDevice("share", { text: row.message.text }))
    }
    SheetItem {
        visible: !sheet.later && sheet.message.canBookmark === true
        symbol: "bookmark"
        text: sheet.message.bookmark ? qsTr("Remove the bookmark") : qsTr("Bookmark")
        onClicked: sheet.run(row => row.message.bookmark ? Ferrix.bookmark(Ferrix.current.id, row.message.id, false, null) : row.keep(null))
    }
    SheetItem {
        visible: !sheet.later && sheet.message.canBookmark === true
        symbol: "pin"
        text: qsTr("Remind me…")
        onClicked: sheet.later = true
    }
    Repeater {
        model: sheet.later ? [
            { text: qsTr("Remind me in 20 minutes"), at: () => Date.now() + 20 * 60000 },
            { text: qsTr("Remind me in an hour"), at: () => Date.now() + 3600000 },
            { text: qsTr("Remind me in three hours"), at: () => Date.now() + 3 * 3600000 },
            { text: qsTr("Remind me tomorrow at 9"), at: () => sheet.row.morning(1) },
            { text: qsTr("Remind me in a week at 9"), at: () => sheet.row.morning(7) }
        ] : []
        SheetItem {
            required property var modelData
            text: modelData.text
            onClicked: { const at = modelData.at(); sheet.run(row => row.keep(at)); }
        }
    }
    SheetItem {
        visible: !sheet.later && !!sheet.row && sheet.row.canRedact
        symbol: "trash"
        color: Theme.error
        text: qsTr("Delete")
        onClicked: sheet.run(row => row.redactRequested())
    }
}
