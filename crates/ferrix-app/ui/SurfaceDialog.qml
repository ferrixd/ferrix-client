import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import chat.ferrix.video
import "."

// Which screen or window to show in a call.
Dialog {
    id: dialog

    property var surfaces: null
    property string chosen
    property bool sound: false

    title: qsTr("Show your screen")
    preferredWidth: 640

    function begin() {
        surfaces = null;
        chosen = "";
        sound = false;
        open();
        Ferrix.ask("surfaces", {});
    }
    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "surfaces")
                return;
            dialog.surfaces = event.surfaces;
            if (event.surfaces.length > 0)
                dialog.chosen = event.surfaces[0].id;
        }
    }
    Label {
        visible: !dialog.surfaces || dialog.surfaces.length === 0
        Layout.fillWidth: true
        color: Theme.muted
        text: dialog.surfaces ? qsTr("There is nothing that can be shown.") : qsTr("Looking for screens and windows…")
    }
    Flow {
        id: flow
        Layout.fillWidth: true
        spacing: 10
        Repeater {
            model: dialog.surfaces || []
            AbstractButton {
                id: surface
                required property var modelData
                width: (flow.width - 20) / (flow.width > 500 ? 3 : 2) - 1
                implicitHeight: column.implicitHeight + 16
                checked: modelData.id === dialog.chosen
                text: modelData.name || (modelData.window ? qsTr("Window") : qsTr("Screen"))
                Accessible.role: Accessible.RadioButton
                Accessible.name: text
                Accessible.checked: checked
                onClicked: dialog.chosen = modelData.id
                background: Rectangle {
                    radius: 10
                    color: surface.checked ? Theme.tint(Theme.primary, 0.14) : surface.hovered ? Theme.raised : "transparent"
                    border.width: surface.checked || surface.visualFocus ? 2 : 1
                    border.color: surface.visualFocus ? Theme.secondary : surface.checked ? Theme.primary : Theme.border
                }
                contentItem: Item {
                    Column {
                        id: column
                        width: parent.width
                        padding: 8
                        spacing: 6
                        Rectangle {
                            width: parent.width - 16
                            height: width * 9 / 16
                            radius: 6
                            color: "#000000"
                            Video { anchors.fill: parent; source: "surface/" + surface.modelData.id; visible: surface.modelData.picture }
                            Icon { anchors.centerIn: parent; visible: !surface.modelData.picture; name: "screen"; size: 32; color: "#C8CDD8" }
                        }
                        Label { width: parent.width - 16; text: surface.text; font.pixelSize: Theme.small; wrapMode: Text.NoWrap; elide: Text.ElideRight }
                    }
                }
            }
        }
    }
    Toggle {
        text: qsTr("With the sound of the computer")
        hint: qsTr("Others hear everything that is played here, but not themselves.")
        checked: dialog.sound
        onClicked: dialog.sound = checked
    }
    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton {
            text: qsTr("Show")
            kind: "primary"
            enabled: dialog.chosen !== ""
            onClicked: {
                Phone.act({ call: "screen", surface: dialog.chosen, sound: dialog.sound });
                dialog.close();
            }
        }
    ]
}
