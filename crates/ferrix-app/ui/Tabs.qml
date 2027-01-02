import QtQuick
import QtQuick.Layouts
import "."

// The parts of a dialog, `[{ page, name }]`: above it, or `upright` at its side.
// On a phone they are one line that can be pushed. Those at the side can be
// pushed if the window is too low for all.
Flickable {
    id: tabs

    property var tabs: []
    property string page
    property bool upright: false
    signal chosen(string page)

    readonly property bool pushed: Ferrix.touch && !upright
    implicitHeight: flow.implicitHeight
    contentWidth: pushed ? flow.childrenRect.width : width
    contentHeight: flow.implicitHeight
    readonly property bool cut: upright && height < contentHeight - 1
    interactive: pushed || cut
    boundsBehavior: Flickable.StopAtBounds
    clip: pushed || cut
    Accessible.role: Accessible.PageTabList

    Flow {
        id: flow
        width: tabs.pushed ? 10000 : tabs.width
        spacing: tabs.upright ? 2 : 6
        Repeater {
            model: tabs.tabs
            Pressable {
                id: tab
                required property var modelData
                readonly property bool current: modelData.page === tabs.page
                text: modelData.name
                width: tabs.upright ? tabs.width : tabs.pushed ? implicitWidth : Math.min(implicitWidth, tabs.width)
                implicitWidth: label.implicitWidth
                implicitHeight: label.implicitHeight + (Ferrix.touch ? 22 : 16)
                focusPolicy: Qt.TabFocus
                Accessible.role: Accessible.PageTab
                Accessible.name: text
                Accessible.selected: current
                onVisualFocusChanged: {
                    if (visualFocus && tabs.cut)
                        tabs.contentY = Math.max(0, Math.min(y - (tabs.height - height) / 2, tabs.contentHeight - tabs.height));
                }
                onClicked: {
                    tabs.chosen(modelData.page);
                    // The next ones are to be seen as well.
                    if (tabs.pushed)
                        tabs.contentX = Math.max(0, Math.min(x - (tabs.width - width) / 2, tabs.contentWidth - tabs.width));
                }
                background: Rectangle {
                    radius: Ferrix.touch ? height / 2 : 8
                    color: tab.current ? Theme.raised : tab.hovered || tab.down ? Theme.tint(Theme.text, 0.06) : "transparent"
                    border.width: tab.visualFocus ? 2 : 0
                    border.color: Theme.secondary
                }
                contentItem: Text {
                    id: label
                    text: tab.text
                    color: tab.current ? Theme.text : Theme.muted
                    font.pixelSize: Theme.fontSize
                    font.weight: tab.current ? Font.DemiBold : Font.Normal
                    leftPadding: 12
                    rightPadding: 12
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                }
                HoverHandler { cursorShape: Qt.PointingHandCursor }
            }
        }
    }
}
