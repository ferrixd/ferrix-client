import QtQuick
import QtQuick.Layouts
import "."

// Which microphone, loudspeakers and camera calls use.
ColumnLayout {
    id: devices

    property var found: null
    property real level: -1
    readonly property var chosen: Ferrix.settings.calls || ({ microphone: "", speaker: "", camera: "", talk: "always", sensitivity: 8, volume: 100 })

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
            else if (event.what === "level")
                devices.level = event.level;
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
    Choice {
        label: qsTr("The microphone sends")
        hint: value === "key" ? Shortcuts.shown("talk") ? qsTr("Hold %1 to talk, or the button in the call. Your desktop may ask for a key that also works while another program is in front.").arg(Shortcuts.shown("talk")) : qsTr("Hold the button in the call to talk. No key is chosen for it.") : ""
        value: devices.chosen.talk || "always"
        options: [{ value: "always", name: qsTr("Always") }, { value: "voice", name: qsTr("While I speak") }, { value: "key", name: qsTr("While I hold a key") }]
        onChosen: value => Ferrix.change({ calls: { talk: value } })
    }
    Label { visible: loudness.visible; text: loudness.label }
    Level {
        id: loudness
        visible: devices.chosen.talk === "voice"
        Layout.fillWidth: true
        label: qsTr("How loud you have to be")
        least: 1
        step: 1
        now: Phone.active ? Math.max(0, devices.level) : -1
        value: devices.chosen.sensitivity || 8
        onChosen: value => Ferrix.change({ calls: { sensitivity: value } })
    }
    Device { label: qsTr("Loudspeakers"); setting: "speaker"; names: devices.found ? devices.found.speakers : [] }
    Label { text: volume.label }
    Level {
        id: volume
        Layout.fillWidth: true
        label: qsTr("How loud calls are")
        most: 200
        value: devices.chosen.volume === undefined ? 100 : devices.chosen.volume
        onChosen: value => Ferrix.change({ calls: { volume: value } })
    }
    Device { label: qsTr("Camera"); setting: "camera"; names: devices.found ? devices.found.cameras : [] }
}
