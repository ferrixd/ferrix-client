import QtQuick
import QtQuick.Layouts
import "."

// The first start, in a few steps. Everything in it is in the settings, too.
Dialog {
    id: dialog

    property int step: 0
    readonly property var settings: Ferrix.bothSettings.chosen
    readonly property var steps: [qsTr("How Ferrix looks"), qsTr("What others learn"), qsTr("When Ferrix calls for you")]

    signal finished

    title: steps[step]
    preferredWidth: 520

    function begin() {
        step = 0;
        open();
    }
    // Who closes it has seen it.
    onClosed: Ferrix.change({ general: { set_up: true } })

    Label {
        Layout.fillWidth: true
        color: Theme.muted
        font.pixelSize: Theme.small
        text: qsTr("Step %1 of %2. You can change all of this later.").arg(dialog.step + 1).arg(dialog.steps.length)
    }

    ColumnLayout {
        visible: dialog.step === 0
        Layout.fillWidth: true
        spacing: 14
        Choice {
            label: qsTr("Theme")
            value: dialog.settings.interface.theme
            options: [{ value: "system", name: qsTr("System") }, { value: "dark", name: qsTr("Dark") }, { value: "light", name: qsTr("Light") }, { value: "oled", name: qsTr("Black") }, { value: "high-contrast", name: qsTr("High contrast") }]
            onChosen: value => Ferrix.change({ interface: { theme: value } })
        }
        Choice {
            label: qsTr("Messages")
            hint: qsTr("Modern has pictures and room, compact shows more at once, and classic looks like IRC always did.")
            value: dialog.settings.interface.layout
            options: [{ value: "modern", name: qsTr("Modern") }, { value: "compact", name: qsTr("Compact") }, { value: "classic", name: qsTr("Classic") }]
            onChosen: value => Ferrix.change({ interface: { layout: value } })
        }
        Choice {
            label: qsTr("Font size")
            value: dialog.settings.interface.font_size
            options: [13, 15, 17, 20, 24].map(size => ({ value: size, name: String(size) }))
            onChosen: value => Ferrix.change({ interface: { font_size: value } })
        }
    }
    ColumnLayout {
        visible: dialog.step === 1
        Layout.fillWidth: true
        spacing: 14
        Choice {
            label: qsTr("Privacy")
            hint: dialog.settings.privacy.strict ? qsTr("Nobody sees that you write or what you have read, no picture in a message loads by itself, the search stays here, and notifications do not show the text. This does not make you anonymous: the server still knows your address, unless you use Tor.") : qsTr("Others see that you write, your devices know what you have read, and pictures from your own server load by themselves. On its own, Ferrix never sends anything to its makers.")
            value: dialog.settings.privacy.strict
            options: [{ value: false, name: qsTr("Comfortable") }, { value: true, name: qsTr("Strict") }]
            onChosen: value => Ferrix.change({ privacy: { strict: value } })
        }
        Toggle {
            text: qsTr("Connect only with protection against quantum computers")
            hint: qsTr("Servers that cannot do this cannot be used then. Otherwise it is used wherever the server can do it.")
            checked: dialog.settings.security.post_quantum === "require"
            onClicked: Ferrix.change({ security: { post_quantum: checked ? "require" : "prefer" } })
        }
    }
    ColumnLayout {
        visible: dialog.step === 2
        Layout.fillWidth: true
        spacing: 14
        Choice {
            label: qsTr("Notifications")
            value: dialog.settings.general.notifications
            options: [{ value: "text", name: qsTr("With the text") }, { value: "sender", name: qsTr("Only who writes") }, { value: "off", name: qsTr("None") }]
            onChosen: value => Ferrix.change({ general: { notifications: value } })
        }
        Toggle {
            text: qsTr("Play a tone with notifications")
            enabled: dialog.settings.general.notifications !== "off"
            checked: dialog.settings.general.notification_sound === true
            onClicked: {
                Ferrix.change({ general: { notification_sound: checked } });
                if (checked)
                    Ferrix.ask("chime", {});
            }
        }
        Toggle {
            id: autostart
            property string start: "no"
            visible: start !== "no"
            text: qsTr("Start together with the computer")
            checked: start === "on"
            onClicked: start = Ferrix.setAutostart(checked)
            Component.onCompleted: start = Ferrix.autostart()
        }
    }

    buttons: [
        TextButton { text: dialog.step ? qsTr("Back") : qsTr("Skip"); onClicked: dialog.step ? dialog.step-- : dialog.close() },
        TextButton {
            text: dialog.step < dialog.steps.length - 1 ? qsTr("Continue") : Ferrix.overview.networks ? qsTr("Done") : qsTr("Add a network")
            kind: "primary"
            onClicked: {
                if (dialog.step < dialog.steps.length - 1) {
                    dialog.step++;
                    return;
                }
                dialog.close();
                dialog.finished();
            }
        }
    ]
}
