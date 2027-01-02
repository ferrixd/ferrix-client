import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// All pictures, sounds and files of a conversation that are on this device.
Dialog {
    id: dialog

    property string place: ""
    property var items: []
    property string kind: "image"
    property bool waiting: false
    readonly property var shown: items.filter(item => item.kind === kind)
    readonly property int across: Math.max(2, Math.floor(grid.width / 150))

    signal pictureRequested(string link, string name)
    signal videoRequested(string link, string name)
    signal jumpRequested(int id)

    title: qsTr("Files in %1").arg(Ferrix.current.name)
    preferredWidth: 680

    function begin() {
        place = Ferrix.current.id;
        items = [];
        waiting = true;
        Ferrix.ask("gallery", { id: place });
        open();
    }

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "gallery" || event.id !== dialog.place)
                return;
            dialog.waiting = false;
            dialog.items = event.items;
            // Begin with something that is there.
            if (!dialog.shown.length && event.items.length)
                dialog.kind = event.items[0].kind;
        }
    }

    Flow {
        Layout.fillWidth: true
        spacing: 8
        Repeater {
            model: [{ kind: "image", name: qsTr("Pictures") }, { kind: "video", name: qsTr("Videos") }, { kind: "audio", name: qsTr("Sounds") }, { kind: "file", name: qsTr("Other files") }]
            TextButton {
                required property var modelData
                readonly property int count: dialog.items.filter(item => item.kind === modelData.kind).length
                text: modelData.name + (count ? " · " + count : "")
                kind: dialog.kind === modelData.kind ? "primary" : ""
                Accessible.role: Accessible.PageTab
                onClicked: dialog.kind = modelData.kind
            }
        }
    }
    GridView {
        id: grid
        visible: dialog.kind === "image" && count > 0
        Layout.fillWidth: true
        Layout.preferredHeight: 420
        clip: true
        cellWidth: Math.floor(width / dialog.across)
        cellHeight: cellWidth
        model: dialog.kind === "image" ? dialog.shown : []
        ScrollBar.vertical: ScrollBar {}
        delegate: Pressable {
            id: cell
            required property var modelData
            readonly property var loaded: Ferrix.picture("picture", modelData.link)
            readonly property bool ready: !!loaded && !loaded.problem
            readonly property bool may: Ferrix.mayShow(modelData.address)
            width: grid.cellWidth - 6
            height: grid.cellHeight - 6
            Accessible.name: qsTr("Picture from %1, %2").arg(modelData.nick).arg(Ferrix.dayTime(modelData.time))
            ToolTip.visible: hovered
            ToolTip.delay: 400
            ToolTip.text: modelData.nick + ", " + Ferrix.dayTime(modelData.time)
            Component.onCompleted: load()
            onMayChanged: load()
            function load() {
                if (may && !loaded)
                    Ferrix.fetch("picture", modelData.link);
            }
            onClicked: {
                if (ready || may) {
                    dialog.pictureRequested(modelData.link, ready ? loaded.name : "");
                } else {
                    Ferrix.fetch("picture", modelData.link);
                }
            }
            background: Rectangle { radius: 8; color: Theme.raised; border.width: cell.visualFocus ? 2 : 0; border.color: Theme.secondary }
            contentItem: Item {
                Image {
                    anchors.fill: parent
                    visible: cell.ready
                    source: cell.ready ? cell.loaded.source : ""
                    sourceSize.width: 480
                    fillMode: Image.PreserveAspectCrop
                    smooth: true
                    asynchronous: true
                    clip: true
                }
                Label {
                    visible: !cell.ready
                    anchors.fill: parent
                    anchors.margins: 8
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                    color: Theme.muted
                    font.pixelSize: Theme.small
                    text: cell.loaded && cell.loaded.problem ? Ferrix.fileProblem(cell.loaded.problem) : cell.may ? qsTr("Loading …") : Ferrix.mayLoad(cell.modelData.address) ? qsTr("Show") : qsTr("Load from %1").arg(Ferrix.hostOf(cell.modelData.address))
                }
            }
        }
    }
    ListView {
        id: list
        visible: dialog.kind !== "image" && count > 0
        Layout.fillWidth: true
        Layout.preferredHeight: 420
        clip: true
        spacing: 10
        model: dialog.kind === "image" ? [] : dialog.shown
        ScrollBar.vertical: ScrollBar {}
        delegate: ColumnLayout {
            id: entry
            required property var modelData
            width: ListView.view.width - 12
            spacing: 2
            RowLayout {
                Label { text: entry.modelData.nick + " · " + Ferrix.dayTime(entry.modelData.time); color: Theme.muted; font.pixelSize: Theme.small; Layout.fillWidth: true }
                IconButton { symbol: "reply"; size: 14; text: qsTr("Show the message"); onClicked: { dialog.close(); dialog.jumpRequested(entry.modelData.id); } }
            }
            FileView {
                modelData: entry.modelData
                onVideoRequested: (link, name) => dialog.videoRequested(link, name)
            }
        }
    }
    Label {
        visible: dialog.shown.length === 0
        Layout.fillWidth: true
        Layout.topMargin: 20
        Layout.bottomMargin: 20
        horizontalAlignment: Text.AlignHCenter
        color: Theme.muted
        text: dialog.waiting ? qsTr("Loading …") : qsTr("There is nothing of this kind among the messages on this device.")
    }
}
