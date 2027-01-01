import QtQuick
import QtQuick.Layouts
import "."

// Plays a voice message or another sound.
Rectangle {
    id: player

    property var file: ({})
    readonly property bool current: Ferrix.sound.link === file.link
    readonly property string state_: current ? Ferrix.sound.state : "stopped"
    readonly property real at: current ? Ferrix.sound.at : 0
    readonly property real length: file.voice ? file.voice.duration : current && Ferrix.sound.of || 0
    readonly property var bars: file.voice && file.voice.bars.length ? file.voice.bars : Array(48).fill(0.3)

    function toggle() {
        if (state_ !== "stopped")
            Ferrix.stopSound();
        else
            Ferrix.play(file.link, at);
    }
    function seek(part) {
        if (length > 0)
            Ferrix.play(file.link, Math.max(0, Math.min(1, part)) * length);
    }

    implicitWidth: 380
    implicitHeight: column.implicitHeight + 12
    radius: 10
    color: Theme.raised

    ColumnLayout {
        id: column
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: 6
        anchors.rightMargin: 6
        spacing: 2
        RowLayout {
            spacing: 8
            IconButton {
                symbol: player.state_ === "stopped" ? "play" : "pause"
                color: Theme.secondary
                text: player.state_ !== "stopped" ? qsTr("Pause") : Ferrix.mayLoad(player.file.address) ? qsTr("Play") : qsTr("Play from %1").arg(Ferrix.hostOf(player.file.address))
                onClicked: player.toggle()
            }
            Row {
                id: wave
                Layout.fillWidth: true
                Layout.preferredHeight: 30
                spacing: 2
                Accessible.role: Accessible.Slider
                Accessible.name: player.file.voice ? qsTr("Voice message") : qsTr("Sound")
                activeFocusOnTab: player.length > 0
                Keys.onLeftPressed: player.seek((player.at - 5000) / player.length)
                Keys.onRightPressed: player.seek((player.at + 5000) / player.length)
                Repeater {
                    model: player.bars
                    Rectangle {
                        required property real modelData
                        required property int index
                        readonly property bool heard: player.length > 0 && (index + 0.5) / player.bars.length <= player.at / player.length
                        width: Math.max(1, (wave.width - 2 * (player.bars.length - 1)) / player.bars.length)
                        height: Math.max(3, modelData * 30)
                        y: (30 - height) / 2
                        radius: width / 2
                        color: heard ? Theme.secondary : wave.activeFocus ? Theme.text : Theme.muted
                    }
                }
                TapHandler { onTapped: event => player.seek(event.position.x / wave.width) }
            }
            Label {
                text: player.state_ === "loading" ? "…" : player.at > 0 ? Ferrix.clock(player.at) : player.length > 0 ? Ferrix.clock(player.length) : ""
                color: Theme.muted
                font.pixelSize: Theme.small
                Layout.minimumWidth: 30
                horizontalAlignment: Text.AlignRight
            }
            IconButton {
                symbol: "save"
                text: qsTr("Save")
                size: 16
                onClicked: Ferrix.fetch("save", player.file.link)
            }
        }
        Label {
            visible: text !== ""
            Layout.fillWidth: true
            Layout.leftMargin: 8
            font.pixelSize: Theme.small
            color: player.current && Ferrix.sound.problem ? Theme.error : Theme.muted
            text: player.current && Ferrix.sound.problem ? Ferrix.fileProblem(Ferrix.sound.problem) : player.file.name || (Ferrix.mayLoad(player.file.address) ? "" : Ferrix.hostOf(player.file.address))
        }
    }
}
