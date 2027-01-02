import QtQuick
import QtQuick.Layouts
import "."

// A color to choose: one of a few, or any as `#rrggbb`. Empty is that of the theme.
ColumnLayout {
    id: field

    property string label
    property string value
    property var suggestions: []
    signal chosen(string value)

    spacing: 6
    Layout.fillWidth: true
    opacity: enabled ? 1 : 0.5

    Label { text: field.label }
    Flow {
        Layout.fillWidth: true
        spacing: 6
        TextButton {
            text: qsTr("As in the theme")
            kind: field.value === "" ? "primary" : "plain"
            opacity: 1
            onClicked: field.chosen("")
        }
        Repeater {
            model: field.suggestions
            Pressable {
                id: dot
                required property string modelData
                readonly property bool taken: field.value.toLowerCase() === modelData.toLowerCase()
                width: 36
                height: 36
                Accessible.role: Accessible.RadioButton
                Accessible.name: modelData
                Accessible.checked: taken
                onClicked: field.chosen(modelData)
                background: Rectangle {
                    radius: 10
                    color: dot.modelData
                    border.width: dot.taken || dot.visualFocus ? 3 : 1
                    border.color: dot.taken || dot.visualFocus ? Theme.text : Theme.border
                }
            }
        }
        Field {
            id: own
            width: 130
            label: ""
            text: field.value
            placeholder: "#3366cc"
            input.Accessible.name: field.label
            input.onEditingFinished: {
                const text = own.text.trim();
                if (/^(#[0-9a-f]{6})?$/i.test(text) && text !== field.value)
                    field.chosen(text);
            }
        }
    }
}
