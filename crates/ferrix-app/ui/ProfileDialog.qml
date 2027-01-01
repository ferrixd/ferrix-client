import QtQuick
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import "."

// What others see about this person.
Dialog {
    id: dialog

    property int network: 0
    property var before: ({})
    property bool saving: false
    property string problem
    readonly property var face: Ferrix.uploads.find(u => u.face && u.conversation === String(network)) || null
    readonly property var fields: [nameField, pronounsField, statusField, bioField, homepageField, locationField, zoneField, avatarField, colorField]
    readonly property bool valid: fields.every(field => !field.problem)
    readonly property bool possible: !!Ferrix.network && Ferrix.network.caps.some(cap => cap.startsWith("draft/metadata-"))

    title: qsTr("My profile on %1").arg(Ferrix.network ? Ferrix.network.name : "")

    function begin() {
        network = Ferrix.network.id;
        before = Ferrix.network.profile || {};
        problem = "";
        saving = false;
        for (const field of fields)
            field.text = before[field.key] || "";
        open();
        nameField.input.forceActiveFocus();
    }
    function save() {
        const changes = fields.map(field => [field.key, field.text.trim()]).filter(pair => pair[1] !== (before[pair[0]] || ""));
        if (!valid || saving)
            return;
        if (changes.length === 0) {
            close();
            return;
        }
        saving = true;
        problem = "";
        Ferrix.ask("ask", { network: network, question: { ask: "profile", fields: changes } });
    }

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what === "face-ready" && event.network === dialog.network)
                avatarField.text = event.link;
            if (event.what !== "answer" || event.answer !== "done" || event.about !== "profile")
                return;
            dialog.saving = false;
            if (event.outcome === "done")
                dialog.close();
            else
                dialog.problem = Ferrix.refusal(event);
        }
    }

    component Entry: Field {
        property string key
        problem: {
            switch (Ferrix.checkField(key, text.trim())) {
            case "": return "";
            case "too-long": return qsTr("This is too long.");
            case "https": return qsTr("The address has to start with https://.");
            case "url": return qsTr("The address has to start with http:// or https://.");
            case "color": return qsTr("Like #3366cc.");
            case "timezone": return qsTr("There is no such time zone.");
            default: return qsTr("This is not possible.");
            }
        }
    }

    Label {
        Layout.fillWidth: true
        color: dialog.possible ? Theme.muted : Theme.warning
        text: dialog.possible ? qsTr("Everybody on this server can see this. All of it is optional.") : qsTr("This server has no profiles.")
    }
    RowLayout {
        spacing: 14
        Avatar {
            Layout.preferredWidth: 56
            Layout.preferredHeight: 56
            name: nameField.text || (Ferrix.network ? Ferrix.network.nick : "?")
            accent: colorField.problem ? "" : colorField.text
            picture: avatarField.problem ? "" : avatarField.text.trim()
        }
        Entry { onAccepted: dialog.save(); id: nameField; key: "display-name"; label: qsTr("Display name") }
        Entry { onAccepted: dialog.save(); id: pronounsField; key: "pronouns"; label: qsTr("Pronouns"); Layout.maximumWidth: 140 }
    }
    Entry { onAccepted: dialog.save(); id: statusField; key: "status"; label: qsTr("Status"); placeholder: qsTr("What you are doing") }
    Entry { onAccepted: dialog.save(); id: bioField; key: "bio"; label: qsTr("About me") }
    Entry { onAccepted: dialog.save(); id: homepageField; key: "homepage"; label: qsTr("Web page"); placeholder: "https://" }
    RowLayout {
        spacing: 10
        Entry { onAccepted: dialog.save(); id: locationField; key: "location"; label: qsTr("Location") }
        Entry { onAccepted: dialog.save(); id: zoneField; key: "timezone"; label: qsTr("Time zone"); placeholder: "Europe/Berlin"; hint: qsTr("Others see your local time.") }
        TextButton {
            visible: !zoneField.text && Ferrix.timeZone() !== ""
            Layout.alignment: Qt.AlignVCenter
            text: Ferrix.timeZone()
            onClicked: zoneField.text = text
        }
    }
    RowLayout {
        spacing: 10
        Entry { onAccepted: dialog.save(); id: avatarField; key: "avatar"; label: qsTr("Address of a picture"); placeholder: "https://" }
        Entry { onAccepted: dialog.save(); id: colorField; key: "color"; label: qsTr("Color"); placeholder: "#3366cc"; Layout.maximumWidth: 120 }
    }
    RowLayout {
        visible: !!Ferrix.network && !!Ferrix.network.files
        spacing: 8
        TextButton {
            text: qsTr("Upload a picture …")
            enabled: !dialog.face || !!dialog.face.problem
            onClicked: {
                if (dialog.face)
                    Ferrix.ask("cancel-upload", { id: dialog.face.id });
                faceFile.open();
            }
        }
        Label {
            Layout.fillWidth: true
            color: dialog.face && dialog.face.problem ? Theme.error : Theme.muted
            text: !dialog.face ? "" : dialog.face.problem ? Ferrix.fileProblem(dialog.face.problem) : qsTr("Uploading …")
        }
    }
    Dialogs.FileDialog {
        id: faceFile
        title: qsTr("A picture of you")
        nameFilters: [qsTr("Pictures") + " (*.png *.jpg *.jpeg *.webp *.gif)"]
        onAccepted: Ferrix.ask("face", { network: dialog.network, file: selectedFile.toString() })
    }
    Flow {
        Layout.fillWidth: true
        spacing: 8
        Repeater {
            model: ["#e5484d", "#f76b15", "#ffc53d", "#46a758", "#12a594", "#0090ff", "#3e63dd", "#8e4ec6", "#d6409f"]
            Rectangle {
                id: swatch
                required property string modelData
                width: 26
                height: 26
                radius: 13
                color: modelData
                border.width: colorField.text.toLowerCase() === modelData ? 3 : activeFocus ? 2 : 0
                border.color: Theme.text
                activeFocusOnTab: true
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Color %1").arg(modelData)
                Accessible.onPressAction: pick()
                Keys.onSpacePressed: pick()
                TapHandler { onTapped: swatch.pick() }
                function pick() { colorField.text = modelData; }
            }
        }
    }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.problem; color: Theme.error; Accessible.role: Accessible.AlertMessage }

    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: dialog.saving ? qsTr("Saving…") : qsTr("Save"); kind: "primary"; enabled: dialog.possible && dialog.valid && !dialog.saving; onClicked: dialog.save() }
    ]
}
