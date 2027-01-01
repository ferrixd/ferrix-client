import QtQuick
import QtQuick.Layouts
import "."

// Tells everybody that this person is away.
Dialog {
    id: dialog

    readonly property bool away: !!Ferrix.network && Ferrix.network.away !== null && Ferrix.network.away !== undefined

    title: qsTr("Away")
    preferredWidth: 420

    function begin() {
        reason.text = away ? Ferrix.network.away : "";
        open();
        reason.input.forceActiveFocus();
    }
    function set(text) {
        Ferrix.question({ ask: "away", reason: text });
        close();
    }

    Field { id: reason; label: qsTr("Why, for everybody to read"); placeholder: qsTr("Back at 2 pm"); onAccepted: dialog.set(text.trim() || qsTr("Away")) }
    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { visible: dialog.away; text: qsTr("I am back"); onClicked: dialog.set(null) },
        TextButton { text: qsTr("Away"); kind: "primary"; onClicked: dialog.set(reason.text.trim() || qsTr("Away")) }
    ]
}
