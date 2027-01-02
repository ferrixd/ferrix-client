import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// An input field with its name above, and a hint or problem below.
ColumnLayout {
    id: field

    property string label
    property string hint
    property string problem
    property alias text: input.text
    property alias input: input
    property alias placeholder: input.placeholderText
    property bool secret: false
    signal accepted

    spacing: 4
    Layout.fillWidth: true
    // Fields side by side get the same width, whatever is in them.
    Layout.preferredWidth: 1
    Layout.alignment: Qt.AlignTop

    Label {
        visible: text !== ""
        text: field.label
        color: Theme.muted
        font.pixelSize: Theme.small
        font.weight: Font.DemiBold
    }
    Item {
        Layout.fillWidth: true
        implicitHeight: input.implicitHeight
        TextField {
            id: input
            anchors.fill: parent
            color: Theme.text
            placeholderTextColor: Theme.muted
            selectionColor: Theme.secondary
            selectedTextColor: Theme.background
            font.pixelSize: Theme.fontSize
            padding: Ferrix.touch ? 13 : 9
            selectByMouse: true
            echoMode: field.secret && !reveal.checked ? TextInput.Password : TextInput.Normal
            // With suggestions, the text would only be there after the word.
            inputMethodHints: field.secret ? Qt.ImhSensitiveData | Qt.ImhNoPredictiveText | Qt.ImhNoAutoUppercase : Ferrix.touch ? Qt.ImhNoPredictiveText : Qt.ImhNone
            rightPadding: field.secret ? 48 : padding
            Accessible.name: field.label
            Accessible.description: field.problem || field.hint
            background: Rectangle {
                radius: Ferrix.touch ? 12 : 8
                color: Theme.background
                border.width: input.activeFocus ? 2 : 1
                border.color: field.problem ? Theme.error : input.activeFocus ? Theme.secondary : Theme.border
            }
            onAccepted: field.accepted()
        }
        // Not inside the input field: that would get the keys pressed here.
        IconButton {
            id: reveal
            visible: field.secret
            checkable: true
            anchors.right: parent.right
            anchors.rightMargin: 4
            anchors.verticalCenter: parent.verticalCenter
            size: 16
            symbol: checked ? "unlock" : "lock"
            text: checked ? qsTr("Hide") : qsTr("Show")
        }
    }
    Label {
        visible: text !== ""
        Layout.fillWidth: true
        text: field.problem || field.hint
        color: field.problem ? Theme.error : Theme.muted
        font.pixelSize: Theme.small
    }
}
