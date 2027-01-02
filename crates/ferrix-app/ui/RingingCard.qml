import QtQuick
import QtQuick.Layouts
import "."

// Somebody calls.
Rectangle {
    id: card

    property string key
    readonly property var ring: Phone.calls.ringing.find(ring => ring.network + "/" + ring.id === key) || ({ from: "" })
    readonly property string words: ring.channel ? qsTr("%1 invites you to the call in %2").arg(ring.from).arg(ring.channel) : ring.video ? qsTr("%1 calls you with video").arg(ring.from) : qsTr("%1 calls you").arg(ring.from)

    implicitHeight: body.implicitHeight + 28
    radius: 14
    color: Theme.surface
    border.color: Theme.primary
    border.width: 2
    Accessible.role: Accessible.AlertMessage
    Accessible.name: words

    function answer(video) {
        Ferrix.ask("call", { network: ring.network, call: { call: "accept", id: ring.id, audio: true, video: video } });
        // Where the call will be shown.
        if (ring.buffer)
            Ferrix.open(ring.buffer);
        else if (!ring.channel)
            Ferrix.ask("send", { id: ring.network + "/", text: "/msg " + ring.from, reply: null });
    }
    Component.onCompleted: {
        const window = card.Window.window;
        // A phone rings by itself.
        if (window && !window.active && !Ferrix.device.phone) {
            window.alert(0);
            Ferrix.notify(ring.buffer || ring.network + "/", words, ring.networkName || "");
        }
    }

    ColumnLayout {
        id: body
        anchors.fill: parent
        anchors.margins: 14
        spacing: 12
        RowLayout {
            spacing: 12
            Avatar { name: card.ring.from; colorIndex: Phone.color(card.ring.from) }
            ColumnLayout {
                spacing: 2
                Label { Layout.fillWidth: true; text: card.words; font.weight: Font.DemiBold }
                Label { visible: text !== ""; Layout.fillWidth: true; text: Phone.active ? qsTr("Your call with %1 ends then.").arg(Phone.active.peer) : card.ring.networkName || ""; color: Theme.muted; font.pixelSize: Theme.small }
            }
        }
        Flow {
            Layout.fillWidth: true
            spacing: 8
            TextButton { text: qsTr("Answer"); kind: "primary"; onClicked: card.answer(false) }
            TextButton { text: qsTr("With camera"); onClicked: card.answer(true) }
            TextButton { text: qsTr("Decline"); kind: "danger"; onClicked: Ferrix.ask("call", { network: card.ring.network, call: { call: "reject", id: card.ring.id } }) }
        }
    }
}
