import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import "."

// A window in the window, as wide as it needs to be and never too large.
Controls.Popup {
    id: dialog

    property string title
    property alias buttons: footer.data
    default property alias content: body.data
    property int preferredWidth: 520
    /// Above what scrolls, and at its side where there is room for it.
    property alias header: top.data
    property alias aside: side.data
    readonly property bool wide: width >= 640
    /// How high the part that scrolls is, if not as high as what is in it.
    property int bodyHeight: 0

    /// On a phone, it comes from below, and is as wide as the screen.
    readonly property bool low: Ferrix.touch && !!parent && parent.width < 760
    /// How far a finger has pushed it down there.
    property real pushed: 0

    parent: Controls.Overlay.overlay
    x: parent ? Math.round((parent.width - width) / 2) : 0
    y: parent ? (low ? parent.height - height + pushed : Math.round((parent.height - Ferrix.covered.bottom - height) / 2)) : 0
    width: low ? parent.width : Math.min(preferredWidth, parent ? parent.width - 24 : preferredWidth)
    height: Math.min(implicitHeight, parent ? parent.height - 24 - Ferrix.covered.top - (low ? 0 : Ferrix.covered.bottom) : implicitHeight)
    modal: true
    focus: true
    padding: 20
    topPadding: low ? 0 : 20
    bottomPadding: (low ? 16 : 20) + (low ? Ferrix.covered.bottom : 0)
    closePolicy: Controls.Popup.CloseOnEscape

    function toTop() {
        scroll.contentItem.contentY = 0;
    }

    // Otherwise Escape would go to whatever had the focus before.
    onAboutToShow: {
        pushed = 0;
        contentItem.forceActiveFocus();
    }
    onVisibleChanged: Ferrix.dialogs += visible ? 1 : -1

    Connections {
        target: Ferrix
        function onLocked() { dialog.close(); }
    }

    Controls.Overlay.modal: Rectangle { color: Theme.tint(Qt.rgba(0, 0, 0, 1), 0.55) }
    background: Rectangle {
        radius: dialog.low ? 24 : 14
        color: Theme.surface
        border.color: Theme.border
        border.width: dialog.low ? 0 : 1
        Rectangle { visible: dialog.low; anchors.bottom: parent.bottom; width: parent.width; height: 26; color: parent.color }
    }
    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.duration } }
    exit: Transition { NumberAnimation { property: "opacity"; from: 1; to: 0; duration: Theme.duration } }

    contentItem: ColumnLayout {
        spacing: 14
        Accessible.role: Accessible.Dialog
        Accessible.name: dialog.title

        SheetHandle { visible: dialog.low; Layout.bottomMargin: -14; sheet: dialog; closes: dialog.closePolicy !== Controls.Popup.NoAutoClose }
        RowLayout {
            Label {
                text: dialog.title
                font.pixelSize: Theme.large
                font.weight: Font.Bold
                Layout.fillWidth: true
                Accessible.role: Accessible.Heading
            }
            IconButton {
                symbol: "close"
                text: qsTr("Close")
                visible: dialog.closePolicy !== Controls.Popup.NoAutoClose
                onClicked: dialog.close()
            }
        }
        ColumnLayout {
            id: top
            visible: children.length > 0 && !(dialog.wide && side.children.length > 0)
            Layout.fillWidth: true
            // Up to the edge of a phone: so one sees that there is more.
            Layout.rightMargin: dialog.low ? -dialog.rightPadding : 0
        }
        RowLayout {
            spacing: 20
            ColumnLayout {
                id: side
                visible: children.length > 0 && dialog.wide
                Layout.preferredWidth: 180
                Layout.fillWidth: false
                Layout.fillHeight: true
            }
            Controls.ScrollView {
                id: scroll
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.preferredHeight: dialog.bodyHeight || body.implicitHeight
                // The bar is in the margin, so that everything ends at one line.
                Layout.rightMargin: -14
                contentWidth: availableWidth
                clip: true
                ColumnLayout {
                    id: body
                    width: scroll.availableWidth - 14
                    spacing: 14
                }
            }
        }
        // In one line where it fits, otherwise in several.
        Flow {
            id: footer
            readonly property real wanted: {
                const shown = Array.from(children).filter(child => child.visible);
                return shown.reduce((sum, child) => sum + child.implicitWidth, Math.max(0, shown.length - 1) * spacing);
            }
            visible: children.length > 0
            Layout.alignment: Qt.AlignRight
            Layout.fillWidth: true
            Layout.maximumWidth: Math.ceil(wanted)
            spacing: 8
        }
    }
}
