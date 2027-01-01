import QtQuick
import QtQuick.Layouts
import "."

// Which microphone, loudspeakers and camera calls use.
ColumnLayout {
    id: devices

    property var found: null
    readonly property var chosen: Ferrix.settings.calls || ({ microphone: "", speaker: "", camera: "" })

    spacing: 14
    Layout.fillWidth: true
    onVisibleChanged: look()
    Component.onCompleted: look()
    function look() {
        if (visible)
            Ferrix.ask("devices", {});
    }
    Connections {
        target: Ferrix
        function onHappened(event) {
            if (event.what === "devices")
                devices.found = event;
        }
    }

    component Device: Choice {
        property string setting
        property var names: []
        readonly property string now: devices.chosen[setting] || ""
        value: now
        options: [{ value: "", name: qsTr("Of the system") }].concat(names.map(name => ({ value: name, name: name })), now && !names.includes(now) ? [{ value: now, name: qsTr("%1 (not connected)").arg(now) }] : [])
        onChosen: value => {
            const change = {};
            change[setting] = value;
            Ferrix.change({ calls: change });
        }
    }
    Device { label: qsTr("Microphone"); setting: "microphone"; names: devices.found ? devices.found.microphones : [] }
    Device { label: qsTr("Loudspeakers"); setting: "speaker"; names: devices.found ? devices.found.speakers : [] }
    Device { label: qsTr("Camera"); setting: "camera"; names: devices.found ? devices.found.cameras : [] }
}
