import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import "."

// One picture, as large as the window allows.
Dialog {
    id: dialog

    property string link
    readonly property var small: link ? Ferrix.picture("picture", link) : null
    readonly property var large: link ? Ferrix.picture("large", link) : null
    readonly property var best: large && !large.problem ? large : small
    readonly property real fit: best && best.width ? Math.min(1, (parent.width - 90) / best.width, (parent.height - 190) / best.height) : 1

    preferredWidth: Math.max(360, (best && best.width ? best.width * fit : 300) + 50)

    function begin(link, name) {
        dialog.link = link;
        title = name || qsTr("Picture");
        if (!large)
            Ferrix.fetch("large", link);
        open();
    }

    Image {
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: dialog.best && dialog.best.width ? dialog.best.width * dialog.fit : 0
        Layout.preferredHeight: dialog.best && dialog.best.height ? dialog.best.height * dialog.fit : 0
        source: dialog.best && dialog.best.source || ""
        smooth: true
        mipmap: Ferrix.shrinks
        Accessible.role: Accessible.Graphic
        Accessible.name: dialog.title
    }

    buttons: [
        TextButton {
            text: qsTr("Save")
            onClicked: Ferrix.fetch("save", dialog.link)
        }
    ]
}
