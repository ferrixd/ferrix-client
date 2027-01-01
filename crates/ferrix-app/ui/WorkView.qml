import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// What a bot does before it answers, step by step.
Rectangle {
    id: view

    /// See `Workflow` in `bots.rs`.
    required property var modelData
    readonly property var work: modelData
    readonly property bool over: ["complete", "failed", "cancelled", "silent"].includes(work.state)
    /// What the person chose, or null: open while there is something to do.
    property var chosen: null
    readonly property bool waits: work.steps.some(step => step.state === "pending-approval")
    readonly property bool unfolded: chosen !== null ? chosen : !over

    width: parent ? Math.min(parent.width, 640) : 0
    implicitHeight: content.implicitHeight + 16
    radius: 10
    color: Theme.raised

    function tell(action, step, text) {
        Ferrix.ask("tell-bot", { workflow: work.key, action: action, step: step || null, text: text || null });
    }
    function stateName(state) {
        switch (state) {
        case "start": return qsTr("begins");
        case "reasoning": return qsTr("thinks");
        case "running": return qsTr("works");
        case "pending-approval": return qsTr("asks for your permission");
        case "complete": return qsTr("done");
        case "failed": return qsTr("failed");
        case "cancelled": return qsTr("cancelled");
        default: return qsTr("does not answer any more");
        }
    }
    function stateColor(state) {
        return state === "complete" ? Theme.ok : state === "failed" ? Theme.error : state === "pending-approval" ? Theme.warning : Theme.muted;
    }

    ColumnLayout {
        id: content
        x: 10
        y: 8
        width: parent.width - 20
        spacing: 6

        AbstractButton {
            Layout.fillWidth: true
            Accessible.name: title.text
            Accessible.description: view.unfolded ? qsTr("Hide the steps") : qsTr("Show the steps")
            onClicked: view.chosen = !view.unfolded
            contentItem: RowLayout {
                spacing: 8
                Icon { name: "down"; size: 14; color: Theme.muted; rotation: view.unfolded ? 0 : -90 }
                Label { id: title; Layout.fillWidth: true; text: view.work.nick + (view.work.name ? ": " + view.work.name : ""); font.weight: Font.DemiBold; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                Label { text: view.stateName(view.work.state) + (view.work.by ? " (" + view.work.by + ")" : ""); color: view.stateColor(view.work.state); font.pixelSize: Theme.small }
                BusyIndicator { running: !view.over && Theme.duration > 0; visible: running; implicitWidth: 18; implicitHeight: 18; padding: 0 }
            }
        }
        Repeater {
            model: view.unfolded ? view.work.steps : []
            ColumnLayout {
                id: step
                required property var modelData
                spacing: 2
                RowLayout {
                    spacing: 8
                    Label {
                        Layout.fillWidth: true
                        text: {
                            const names = { "reasoning": qsTr("Thoughts"), "tool-call": qsTr("Tool"), "tool-result": qsTr("Result"), "text": qsTr("Text") };
                            return [step.modelData.label || names[step.modelData.kind], step.modelData.tool].filter(t => t).join(" · ");
                        }
                        font.pixelSize: Theme.small
                        font.weight: Font.DemiBold
                    }
                    Label { text: view.stateName(step.modelData.state); color: view.stateColor(step.modelData.state); font.pixelSize: Theme.small }
                }
                Label {
                    visible: text !== ""
                    Layout.fillWidth: true
                    text: step.modelData.content + (step.modelData.truncated ? "\n…" : "")
                    color: Theme.muted
                    font.pixelSize: Theme.small
                    font.family: step.modelData.kind === "tool-call" || step.modelData.kind === "tool-result" ? "monospace" : Qt.application.font.family
                    wrapMode: Text.Wrap
                    maximumLineCount: 24
                    elide: Text.ElideRight
                }
                RowLayout {
                    visible: step.modelData.state === "pending-approval" && !view.over
                    spacing: 8
                    TextButton { text: qsTr("Allow"); kind: "primary"; onClicked: view.tell("approve", step.modelData.id) }
                    TextButton { text: qsTr("Refuse"); kind: "danger"; onClicked: view.tell("reject", step.modelData.id) }
                }
            }
        }
        RowLayout {
            visible: view.unfolded && !view.over
            spacing: 8
            Field { id: more; visible: view.work.interactive; label: qsTr("Tell the bot something"); input.maximumLength: 300; onAccepted: if (text.trim()) { view.tell("input", null, text.trim()); text = ""; } }
            Item { visible: !view.work.interactive; Layout.fillWidth: true }
            TextButton { text: qsTr("Stop"); Layout.alignment: Qt.AlignBottom; onClicked: view.tell("cancel") }
        }
    }
}
