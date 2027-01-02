import QtQuick
import QtQuick.Layouts
import "."

// One of a few values, all of them visible: `options` is `[{ value, name }]`.
ColumnLayout {
    id: choice

    property string label
    property string hint
    property var options: []
    property var value
    signal chosen(var value)

    spacing: 6
    Layout.fillWidth: true

    Label { text: choice.label }
    Label {
        visible: text !== ""
        text: choice.hint
        color: Theme.muted
        font.pixelSize: Theme.small
        Layout.fillWidth: true
    }
    Flow {
        Layout.fillWidth: true
        spacing: 6
        Repeater {
            model: choice.options
            TextButton {
                width: Math.min(implicitWidth, choice.width)
                required property var modelData
                text: modelData.name
                kind: modelData.value === choice.value ? "primary" : "plain"
                checked: modelData.value === choice.value
                Accessible.role: Accessible.RadioButton
                Accessible.checked: checked
                onClicked: choice.chosen(modelData.value)
            }
        }
    }
}
