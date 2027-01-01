import QtQuick
import QtQuick.Layouts
import "."

// A video, as large as the window allows.
Dialog {
    id: dialog

    property string link
    property string problem: ""
    /// The decrypted file, as long as the dialog is open.
    property string source: ""

    preferredWidth: Math.max(420, (loader.item ? loader.item.natural.width * loader.item.fit : 420) + 50)

    function begin(link, name) {
        dialog.link = link;
        title = name || qsTr("Video");
        problem = source = "";
        open();
        if (Ferrix.network)
            Ferrix.ask("watch", { network: Ferrix.network.id, link: link });
    }
    onClosed: {
        source = "";
        Ferrix.ask("stop-watching", {});
    }

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what === "film" && event.link === dialog.link) {
                dialog.problem = event.problem ? event.problem.why === "format" ? qsTr("This video cannot be played here.") : Ferrix.fileProblem(event.problem) : "";
                dialog.source = event.source || "";
                if (dialog.source)
                    loader.setSource("VideoPlayer.qml", { source: dialog.source, room: Qt.binding(() => Qt.size(dialog.parent.width - 90, dialog.parent.height - 250)) });
            }
        }
    }

    Loader {
        id: loader
        active: dialog.source !== ""
        Layout.fillWidth: true
    }
    Label {
        visible: text !== ""
        Layout.fillWidth: true
        color: dialog.problem || loader.status === Loader.Error ? Theme.error : Theme.muted
        text: dialog.problem ? dialog.problem : loader.status === Loader.Error ? qsTr("The multimedia part of Qt is missing, so videos cannot be played. You can save the video instead.") : dialog.source ? "" : qsTr("Loading …")
    }

    buttons: [
        TextButton { text: qsTr("Save"); onClicked: Ferrix.fetch("save", dialog.link) }
    ]
}
