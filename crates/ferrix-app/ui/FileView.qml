import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// A file that a message leads to.
Item {
    id: view

    required property var modelData
    readonly property var file: modelData
    readonly property bool isPicture: file.kind === "image"
    /// Whether the person wants to see this one, though its host learns of it.
    property bool asked: false
    readonly property bool allowed: isPicture && (asked || Ferrix.mayShow(file.address))
    readonly property var loaded: isPicture ? Ferrix.picture("picture", file.link) : null
    readonly property bool shown: !!loaded && !loaded.problem

    signal pictureRequested(string link, string name)
    signal videoRequested(string link, string name)

    implicitWidth: shown ? image.width : file.kind === "audio" ? player.implicitWidth : box.implicitWidth
    implicitHeight: shown ? image.height : file.kind === "audio" ? player.implicitHeight : box.implicitHeight
    Layout.topMargin: 4

    onAllowedChanged: load()
    Component.onCompleted: load()
    function load() {
        if (allowed && !loaded)
            Ferrix.fetch("picture", file.link);
    }

    Image {
        id: image
        readonly property real fit: view.shown ? Math.min(1, 420 / view.loaded.width, 320 / view.loaded.height, view.parent ? view.parent.width / view.loaded.width : 1) : 1
        visible: view.shown
        source: view.shown ? view.loaded.source : ""
        width: view.shown ? view.loaded.width * fit : 0
        height: view.shown ? view.loaded.height * fit : 0
        smooth: true
        mipmap: Ferrix.shrinks
        asynchronous: true
        activeFocusOnTab: true
        Accessible.role: Accessible.Button
        Accessible.name: qsTr("Picture %1").arg(view.shown ? view.loaded.name : "")
        Accessible.onPressAction: view.pictureRequested(view.file.link, view.loaded.name)
        Keys.onReturnPressed: view.pictureRequested(view.file.link, view.loaded.name)
        Rectangle { anchors.fill: parent; color: "transparent"; border.width: image.activeFocus ? 2 : 0; border.color: Theme.secondary }
        TapHandler { onTapped: view.pictureRequested(view.file.link, view.loaded.name) }
        HoverHandler { cursorShape: Qt.PointingHandCursor }
    }

    SoundView {
        id: player
        visible: view.file.kind === "audio"
        file: view.file
        width: Math.min(implicitWidth, view.parent ? view.parent.width : implicitWidth)
    }

    Rectangle {
        id: box
        visible: !view.shown && view.file.kind !== "audio"
        implicitWidth: Math.min(line.implicitWidth + 20, view.parent ? view.parent.width : 400)
        implicitHeight: line.implicitHeight + 12
        radius: 10
        color: Theme.raised
        // With little room, the buttons are below the words.
        GridLayout {
            id: line
            readonly property bool tight: !!view.parent && view.parent.width < 440
            anchors.fill: parent
            anchors.leftMargin: 12
            anchors.rightMargin: 8
            columns: tight ? 2 : 3
            columnSpacing: 8
            rowSpacing: 2
            Icon { name: view.file.encrypted ? "lock" : "clip"; size: 16; color: Theme.muted }
            ColumnLayout {
                spacing: 0
                Layout.fillWidth: true
                Label {
                    Layout.fillWidth: true
                    wrapMode: Text.NoWrap
                    elide: Text.ElideMiddle
                    text: {
                        if (view.file.name)
                            return view.file.name;
                        switch (view.file.kind) {
                        case "image": return qsTr("Encrypted picture");
                        case "video": return qsTr("Encrypted video");
                        default: return qsTr("Encrypted file");
                        }
                    }
                }
                Label {
                    Layout.fillWidth: true
                    color: view.loaded && view.loaded.problem ? Theme.error : Theme.muted
                    font.pixelSize: Theme.small
                    text: {
                        if (view.loaded && view.loaded.problem)
                            return Ferrix.fileProblem(view.loaded.problem);
                        return view.allowed ? qsTr("Loading …") : Ferrix.hostOf(view.file.address);
                    }
                }
            }
            RowLayout {
                Layout.column: line.tight ? 1 : 2
                Layout.row: line.tight ? 1 : 0
                // The words of the buttons begin where those above begin.
                Layout.leftMargin: line.tight ? -12 : 0
                spacing: 8
                TextButton {
                    visible: view.isPicture && !view.allowed
                    text: Ferrix.mayLoad(view.file.address) ? qsTr("Show") : qsTr("Load from %1").arg(Ferrix.hostOf(view.file.address))
                    onClicked: view.asked = true
                }
                TextButton {
                    visible: !!view.loaded && !!view.loaded.problem && view.loaded.problem.why === "lost"
                    text: qsTr("Try again")
                    onClicked: Ferrix.fetch("picture", view.file.link)
                }
                TextButton {
                    visible: view.file.kind === "video"
                    text: Ferrix.mayLoad(view.file.address) ? qsTr("Play") : qsTr("Play from %1").arg(Ferrix.hostOf(view.file.address))
                    onClicked: view.videoRequested(view.file.link, view.file.name)
                }
                TextButton {
                    visible: !view.isPicture || !!view.loaded
                    text: qsTr("Save")
                    onClicked: Ferrix.fetch("save", view.file.link)
                }
            }
        }
    }
}
