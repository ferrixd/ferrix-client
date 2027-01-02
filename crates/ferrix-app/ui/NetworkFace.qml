import QtQuick
import "."

// The picture of a network, or the start of its name.
Item {
    id: face

    property var network: null
    property int size: 44
    readonly property string address: network && network.icon || ""
    readonly property bool allowed: address !== "" && Ferrix.mayLoad(address, network)
    readonly property var loaded: allowed ? Ferrix.picture("face", address) : null

    function load() {
        if (allowed && !loaded)
            Ferrix.fetch("face", address, network);
    }
    onAllowedChanged: load()
    onAddressChanged: load()
    Component.onCompleted: load()

    implicitWidth: size
    implicitHeight: size
    Accessible.ignored: true

    Image {
        id: picture
        anchors.centerIn: parent
        width: Math.round(face.size * 0.77)
        height: width
        mipmap: Ferrix.shrinks
        visible: !!face.loaded && !!face.loaded.source
        source: visible ? face.loaded.source : ""
    }
    Text {
        visible: !picture.visible
        anchors.centerIn: parent
        text: Array.from(face.network ? face.network.name : "").slice(0, 2).join("").toUpperCase()
        color: Theme.text
        font.pixelSize: Math.round(face.size * 0.34)
        font.weight: Font.Bold
    }
}
