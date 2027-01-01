import QtQuick
import QtQuick.Layouts
import QtMultimedia
import "."

// Plays a video. In a file of its own, because the multimedia part of Qt may
// be missing: then only this fails to load.
ColumnLayout {
    id: player

    property url source
    /// What is left for the picture.
    property size room
    property string problem: ""
    readonly property size natural: output.sourceRect.width > 0 ? Qt.size(output.sourceRect.width, output.sourceRect.height) : Qt.size(640, 360)
    readonly property real fit: Math.min(1, room.width / natural.width, room.height / natural.height)
    readonly property bool playing: media.playbackState === MediaPlayer.PlayingState

    function toggle() { playing ? media.pause() : media.play(); }
    function seek(ms) { media.position = Math.max(0, Math.min(media.duration, ms)); }

    spacing: 6

    MediaPlayer {
        id: media
        source: player.source
        videoOutput: output
        audioOutput: AudioOutput { muted: mute.silent }
        onErrorOccurred: (error, text) => player.problem = text || qsTr("This video cannot be played here.")
        Component.onCompleted: play()
    }
    VideoOutput {
        id: output
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: player.natural.width * player.fit
        Layout.preferredHeight: player.natural.height * player.fit
        activeFocusOnTab: true
        Accessible.role: Accessible.Graphic
        Accessible.name: qsTr("Video")
        Keys.onSpacePressed: player.toggle()
        Keys.onLeftPressed: player.seek(media.position - 5000)
        Keys.onRightPressed: player.seek(media.position + 5000)
        TapHandler { onTapped: player.toggle() }
    }
    RowLayout {
        spacing: 8
        IconButton { symbol: player.playing ? "pause" : "play"; color: Theme.secondary; text: player.playing ? qsTr("Pause") : qsTr("Play"); onClicked: player.toggle() }
        Rectangle {
            id: bar
            Layout.fillWidth: true
            implicitHeight: 6
            radius: 3
            color: Theme.raised
            border.width: activeFocus ? 1 : 0
            border.color: Theme.secondary
            activeFocusOnTab: true
            Accessible.role: Accessible.Slider
            Accessible.name: qsTr("Position in the video")
            Keys.onLeftPressed: player.seek(media.position - 5000)
            Keys.onRightPressed: player.seek(media.position + 5000)
            Rectangle { height: parent.height; radius: 3; color: Theme.secondary; width: media.duration > 0 ? parent.width * media.position / media.duration : 0 }
            TapHandler { margin: 8; onTapped: event => player.seek(Math.max(0, Math.min(1, event.position.x / bar.width)) * media.duration) }
        }
        Label { text: Ferrix.clock(media.position) + " / " + Ferrix.clock(media.duration); color: Theme.muted; font.pixelSize: Theme.small }
        IconButton { id: mute; property bool silent: false; symbol: silent ? "speaker-off" : "speaker"; text: silent ? qsTr("Sound on") : qsTr("Sound off"); onClicked: silent = !silent }
    }
    Label { visible: text !== ""; Layout.fillWidth: true; text: player.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }
}
