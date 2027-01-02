import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// What can be done with a conversation, after a long press on it in the list.
Sheet {
    id: sheet

    property var conversation: ({})
    /// What is shown: everything, the folders, or for how long it is silent.
    property string part: ""
    property var folders: []
    signal folderRequested(var conversation)

    title: conversation.name || ""
    onClosed: part = ""

    function begin(what) {
        conversation = what;
        folders = [...new Set(Ferrix.everywhere().map(c => c.folder).filter(f => f))].sort();
        open();
    }
    function put(what) {
        close();
        Ferrix.arrange(conversation.id, what);
    }

    SheetItem {
        visible: sheet.part === ""
        symbol: "star"
        text: sheet.conversation.favorite ? qsTr("Not a favorite any more") : qsTr("Favorite")
        onClicked: sheet.put({ favorite: !sheet.conversation.favorite, archived: false })
    }
    SheetItem { visible: sheet.part === ""; symbol: "folder"; text: qsTr("Folder"); detail: sheet.conversation.folder || ""; more: true; onClicked: sheet.part = "folder" }
    SheetItem {
        visible: sheet.part === ""
        symbol: "silent"
        text: qsTr("Silence")
        detail: !sheet.conversation.muted ? "" : sheet.conversation.mutedUntil ? qsTr("Silent until %1").arg(Ferrix.dayTime(sheet.conversation.mutedUntil)) : qsTr("Silent")
        more: true
        onClicked: sheet.part = "silence"
    }
    SheetItem {
        // The others tell about every message anyway.
        visible: sheet.part === "" && sheet.conversation.kind === "channel"
        symbol: sheet.conversation.every ? "check" : "inbox"
        color: sheet.conversation.every ? Theme.primary : Theme.text
        text: qsTr("Notify of every message")
        onClicked: sheet.put({ every: !sheet.conversation.every })
    }
    SheetItem {
        visible: sheet.part === ""
        symbol: "archive"
        text: sheet.conversation.archived ? qsTr("Out of the archive") : qsTr("Into the archive")
        onClicked: sheet.put({ archived: !sheet.conversation.archived })
    }
    SheetItem {
        visible: sheet.part === "" && sheet.conversation.kind === "direct"
        symbol: "people"
        text: qsTr("Who is this?")
        onClicked: { sheet.close(); Ferrix.personWanted(sheet.conversation.name, null); }
    }
    SheetItem {
        visible: sheet.part === ""
        symbol: "close"
        color: Theme.error
        text: sheet.conversation.kind === "channel" ? qsTr("Leave channel") : qsTr("Close conversation")
        onClicked: { sheet.close(); Ferrix.ask("close", { id: sheet.conversation.id }); }
    }

    Repeater {
        model: sheet.part === "folder" ? sheet.folders : []
        SheetItem {
            required property string modelData
            readonly property bool here: sheet.conversation.folder === modelData
            symbol: here ? "check" : "folder"
            color: here ? Theme.primary : Theme.text
            text: modelData
            exact: true
            onClicked: sheet.put({ folder: modelData, favorite: false, archived: false })
        }
    }
    SheetItem { visible: sheet.part === "folder"; symbol: "plus"; text: qsTr("New folder…"); onClicked: { sheet.close(); sheet.folderRequested(sheet.conversation); } }
    SheetItem { visible: sheet.part === "folder" && !!sheet.conversation.folder; symbol: "close"; text: qsTr("No folder"); onClicked: sheet.put({ folder: "" }) }

    SheetItem { visible: sheet.part === "silence" && sheet.conversation.muted === true; symbol: "speaker"; text: qsTr("Not silent any more"); onClicked: sheet.put({ mute: 0 }) }
    Repeater {
        model: sheet.part === "silence" ? [
            { text: qsTr("For an hour"), minutes: 60 }, { text: qsTr("For 8 hours"), minutes: 480 }, { text: qsTr("For a day"), minutes: 1440 },
            { text: qsTr("For a week"), minutes: 10080 }, { text: qsTr("For good"), minutes: -1 }
        ] : []
        SheetItem {
            required property var modelData
            symbol: modelData.minutes < 0 ? "silent" : "clock"
            text: modelData.text
            onClicked: sheet.put({ mute: modelData.minutes })
        }
    }
}
