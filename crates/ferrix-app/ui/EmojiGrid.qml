import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."
import "emoji.js" as Emoji

// Emoji in groups, with a search in English and German.
ColumnLayout {
    id: page

    signal chosen(string emoji)

    readonly property bool german: Qt.locale().name.startsWith("de")
    /// Those that are used most; then the groups of Unicode.
    readonly property var usual: ["👍", "👎", "❤️", "😂", "😮", "😢", "🎉", "🚀", "👀", "✅", "❌", "🙏", "🔥", "💯", "🤔", "👋"]
    readonly property var signs: ["🙂", "👋", "🐻", "🍔", "✈️", "⚽", "💡", "🔣", "🏁"]
    readonly property var groupNames: [qsTr("Smileys"), qsTr("People"), qsTr("Animals and nature"), qsTr("Food and drink"), qsTr("Travel and places"), qsTr("Activities"), qsTr("Objects"), qsTr("Symbols"), qsTr("Flags")]
    property int group: -1
    readonly property int columns: Math.max(1, Math.floor(grid.width / grid.cellWidth))

    readonly property var found: {
        const words = search.text.toLowerCase().split(/\s+/).filter(word => word);
        if (words.length === 0)
            return group < 0 ? usual.map(emoji => emoji + "\t") : Emoji.groups[group][1];
        const hits = [];
        for (const entry of Emoji.groups) {
            for (const line of entry[1]) {
                if (words.every(word => line.includes(word)))
                    hits.push(line);
            }
        }
        // Those that begin with the word come first.
        const rank = line => line.split("\t").slice(1).some(part => part.startsWith(words[0])) ? 0 : 1;
        return hits.map((line, at) => [rank(line), at, line]).sort((a, b) => a[0] - b[0] || a[1] - b[1]).map(hit => hit[2]).slice(0, 200);
    }
    onFoundChanged: grid.currentIndex = 0

    spacing: 6

    function begin() {
        search.forceActiveFocus();
    }
    function nameOf(line) {
        const parts = line.split("\t");
        return (german && parts[2] || parts[1] || parts[0]).split("|")[0];
    }

    TextField {
        id: search
        Layout.fillWidth: true
        padding: 8
        inputMethodHints: Ferrix.touch ? Qt.ImhNoPredictiveText : Qt.ImhNone
        color: Theme.text
        placeholderTextColor: Theme.muted
        font.pixelSize: Theme.fontSize
        placeholderText: qsTr("Find an emoji")
        Accessible.name: placeholderText
        background: Rectangle { radius: 8; color: Theme.background; border.width: search.activeFocus ? 1 : 0; border.color: Theme.secondary }
        onAccepted: if (page.found.length) page.chosen(page.found[grid.currentIndex].split("\t")[0])
        Keys.onDownPressed: grid.forceActiveFocus(Qt.TabFocusReason)
    }
    Row {
        visible: search.text.trim() === ""
        Layout.fillWidth: true
        Repeater {
            model: ["⭐"].concat(page.signs)
            Pressable {
                id: tab
                required property string modelData
                required property int index
                width: page.width / 10
                height: 30
                Accessible.role: Accessible.PageTab
                Accessible.name: index ? page.groupNames[index - 1] : qsTr("Used often")
                ToolTip.visible: hovered
                ToolTip.delay: 400
                ToolTip.text: Accessible.name
                onClicked: page.group = index - 1
                background: Rectangle {
                    radius: 7
                    color: page.group === tab.index - 1 ? Theme.tint(Theme.secondary, 0.25) : tab.hovered ? Theme.tint(Theme.text, 0.08) : "transparent"
                    border.width: tab.visualFocus ? 2 : 0
                    border.color: Theme.secondary
                }
                contentItem: Text {
                    text: tab.modelData
                    color: Theme.text
                    font.family: Theme.emoji
                    font.pixelSize: 16
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }
            }
        }
    }
    GridView {
        id: grid
        Layout.fillWidth: true
        Layout.fillHeight: true
        clip: true
        cellWidth: 36
        cellHeight: 36
        model: page.found
        activeFocusOnTab: true
        keyNavigationEnabled: true
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Emoji")
        ScrollBar.vertical: ScrollBar {}
        Keys.onReturnPressed: page.chosen(page.found[currentIndex].split("\t")[0])
        Keys.onSpacePressed: page.chosen(page.found[currentIndex].split("\t")[0])
        Keys.onPressed: event => {
            if (event.key === Qt.Key_Up && currentIndex < page.columns) {
                search.forceActiveFocus(Qt.BacktabFocusReason);
                event.accepted = true;
            }
        }
        delegate: Pressable {
            id: button
            required property string modelData
            required property int index
            readonly property bool current: GridView.isCurrentItem && grid.activeFocus
            width: 34
            height: 34
            focusPolicy: Qt.NoFocus
            Accessible.role: Accessible.ListItem
            Accessible.name: page.nameOf(modelData)
            ToolTip.visible: hovered && modelData.includes("\t") && ToolTip.text !== ""
            ToolTip.delay: 500
            ToolTip.text: page.nameOf(modelData)
            background: Rectangle {
                radius: 8
                color: button.hovered || button.current ? Theme.tint(Theme.text, 0.12) : "transparent"
                border.width: button.current ? 2 : 0
                border.color: Theme.secondary
            }
            contentItem: Text {
                text: button.modelData.split("\t")[0]
                color: Theme.text
                font.family: Theme.emoji
                font.pixelSize: 20
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
            }
            onClicked: page.chosen(modelData.split("\t")[0])
        }
    }
    Label {
        visible: page.found.length === 0
        text: qsTr("Nothing fits.")
        color: Theme.muted
    }
}
