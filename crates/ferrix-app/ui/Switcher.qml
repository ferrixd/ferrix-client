import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// Finds a conversation (Ctrl+K) or something to do (Ctrl+P).
Popup {
    id: switcher

    /// What can be done: `[{ name, keys, run }]`.
    property var actions: []
    property bool forActions: false
    property var all: []
    readonly property var found: {
        const words = input.text.toLowerCase().split(/\s+/).filter(w => w);
        return all.filter(e => words.every(w => e.search.includes(w))).slice(0, 50);
    }

    parent: Overlay.overlay
    x: (parent.width - width) / 2
    y: Math.min(90, parent.height * 0.1)
    width: Math.min(560, parent.width - 24)
    padding: 10
    modal: true
    focus: true
    background: Rectangle { radius: 14; color: Theme.surface; border.color: Theme.border }
    Overlay.modal: Rectangle { color: Theme.tint(Qt.rgba(0, 0, 0, 1), 0.45) }

    onVisibleChanged: Ferrix.dialogs += visible ? 1 : -1

    function begin(wantActions) {
        forActions = wantActions;
        if (wantActions) {
            all = actions.map(a => ({ name: a.name, detail: a.keys, search: a.name.toLowerCase(), run: a.run, unread: 0, mentions: 0 }));
        } else {
            // Unread ones first, those with one's own name before all others.
            all = Ferrix.everywhere().filter(c => c.kind !== "server").map(c => c.muted ? Object.assign(c, { mentions: 0, unread: 0 }) : c).sort((a, b) => b.mentions - a.mentions || (b.unread > 0) - (a.unread > 0) || b.favorite - a.favorite || a.archived - b.archived).map(c => ({
                name: c.name, detail: c.network, search: (c.name + " " + c.network + " " + c.folder).toLowerCase(), unread: c.unread, mentions: c.mentions, run: () => Ferrix.open(c.id)
            }));
        }
        input.clear();
        list.currentIndex = 0;
        open();
        input.forceActiveFocus();
    }

    function choose(entry) {
        close();
        if (entry)
            entry.run();
    }

    contentItem: ColumnLayout {
        spacing: 8
        TextField {
            id: input
            Layout.fillWidth: true
            padding: 10
            inputMethodHints: Ferrix.touch ? Qt.ImhNoPredictiveText : Qt.ImhNone
            color: Theme.text
            placeholderTextColor: Theme.muted
            font.pixelSize: Theme.large
            placeholderText: switcher.forActions ? qsTr("What do you want to do?") : qsTr("Where do you want to go?")
            Accessible.name: placeholderText
            background: Rectangle { radius: 8; color: Theme.background }
            onTextChanged: list.currentIndex = 0
            onAccepted: switcher.choose(switcher.found[list.currentIndex])
            Keys.onDownPressed: list.incrementCurrentIndex()
            Keys.onUpPressed: list.decrementCurrentIndex()
        }
        ListView {
            id: list
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(360, count * 40)
            clip: true
            model: switcher.found
            delegate: Pressable {
                id: item
                required property var modelData
                required property int index
                width: ListView.view.width
                height: 40
                Accessible.name: modelData.name + ", " + modelData.detail
                onClicked: switcher.choose(modelData)
                background: Rectangle { radius: 8; color: item.ListView.isCurrentItem ? Theme.raised : item.hovered ? Theme.tint(Theme.text, 0.05) : "transparent" }
                leftPadding: 12
                rightPadding: 12
                contentItem: RowLayout {
                    Label { text: item.modelData.name; Layout.fillWidth: true; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                    Label { text: item.modelData.detail; color: Theme.muted; font.pixelSize: Theme.small }
                    Badge { count: item.modelData.mentions || item.modelData.unread; loud: item.modelData.mentions > 0 }
                }
            }
        }
        Label {
            visible: list.count === 0
            Layout.margins: 8
            text: qsTr("Nothing fits.")
            color: Theme.muted
        }
    }
}
