import QtQuick
import "."

// How many people were there, since this was opened. `samples` is
// `[{ at, count }]`, oldest first.
Item {
    id: chart

    property var samples: []
    readonly property int highest: {
        // A little room above, and whole numbers at the side.
        const most = Math.max(...samples.map(s => s.count), 1);
        const step = Math.pow(10, Math.floor(Math.log10(most)));
        return [1, 2, 4, 5, 10, 20].map(n => n * step).find(n => n > most) || most + 1;
    }
    readonly property real start: 44
    readonly property real floor: height - 22
    readonly property int near: {
        if (!mouse.hovered || samples.length < 2)
            return -1;
        let best = 0;
        for (let i = 1; i < samples.length; i++)
            if (Math.abs(across(i) - mouse.point.position.x) < Math.abs(across(best) - mouse.point.position.x))
                best = i;
        return best;
    }

    implicitHeight: 170
    Accessible.role: Accessible.Chart
    Accessible.name: samples.length ? qsTr("People online since %1: between %2 and %3").arg(Ferrix.time(samples[0].at)).arg(Math.min(...samples.map(s => s.count))).arg(Math.max(...samples.map(s => s.count))) : ""

    function across(i) {
        const from = samples[0].at;
        const span = Math.max(1, samples[samples.length - 1].at - from);
        return start + (samples[i].at - from) / span * (width - start - 8);
    }
    function up(count) {
        return floor - count / highest * (floor - 10);
    }

    onSamplesChanged: canvas.requestPaint()
    onWidthChanged: canvas.requestPaint()
    Connections {
        target: Theme
        function onNameChanged() { canvas.requestPaint(); }
    }

    Repeater {
        model: chart.samples.length > 1 ? [0, chart.highest] : []
        Item {
            id: line
            required property int modelData
            width: chart.width
            y: chart.up(modelData)
            Rectangle { x: chart.start; width: parent.width - chart.start; height: 1; color: Theme.border }
            Label { width: chart.start - 8; y: -height / 2; horizontalAlignment: Text.AlignRight; text: line.modelData; color: Theme.muted; font.pixelSize: Theme.small }
        }
    }
    Canvas {
        id: canvas
        anchors.fill: parent
        onPaint: {
            const pen = getContext("2d");
            pen.reset();
            if (chart.samples.length < 2)
                return;
            pen.lineWidth = 2;
            pen.lineJoin = "round";
            pen.strokeStyle = Theme.secondary;
            pen.beginPath();
            chart.samples.forEach((sample, i) => {
                // The number holds until the next one is known.
                if (i > 0)
                    pen.lineTo(chart.across(i), chart.up(chart.samples[i - 1].count));
                pen.lineTo(chart.across(i), chart.up(sample.count));
            });
            pen.stroke();
        }
    }
    Label { visible: chart.samples.length > 1; x: chart.start; y: chart.floor + 5; text: visible ? Ferrix.time(chart.samples[0].at) : ""; color: Theme.muted; font.pixelSize: Theme.small }
    Label { visible: chart.samples.length > 1; anchors.right: parent.right; anchors.rightMargin: 8; y: chart.floor + 5; text: qsTr("now"); color: Theme.muted; font.pixelSize: Theme.small }
    Label {
        visible: chart.samples.length < 2
        x: chart.start
        width: parent.width - x
        y: chart.height / 2 - height
        horizontalAlignment: Text.AlignHCenter
        text: qsTr("The line begins as soon as there are two measurements.")
        color: Theme.muted
        font.pixelSize: Theme.small
    }

    HoverHandler { id: mouse }
    Item {
        visible: chart.near >= 0
        x: visible ? chart.across(chart.near) : 0
        Rectangle { y: 10; width: 1; height: chart.floor - 10; color: Theme.muted }
        Rectangle { x: -5; y: parent.visible ? chart.up(chart.samples[chart.near].count) - 5 : 0; width: 10; height: 10; radius: 5; color: Theme.secondary; border.width: 2; border.color: Theme.surface }
        Rectangle {
            x: parent.x > chart.width / 2 ? -width - 8 : 8
            y: 12
            width: words.implicitWidth + 16
            height: words.implicitHeight + 10
            radius: 6
            color: Theme.raised
            Label { id: words; x: 8; y: 5; wrapMode: Text.NoWrap; font.pixelSize: Theme.small; text: chart.near >= 0 ? qsTr("%1: %2 online").arg(Ferrix.time(chart.samples[chart.near].at)).arg(chart.samples[chart.near].count) : "" }
        }
    }
}
