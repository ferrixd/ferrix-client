import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// The conversation that is open.
Rectangle {
    id: conversation

    readonly property var current: Ferrix.current
    readonly property var problem: current.network && current.network.problem ? current.network.problem : null
    property bool narrow: false
    property string side: ""
    /// The message to show as soon as the next conversation is there.
    property int next: 0

    signal backRequested
    signal sideRequested(string side)
    signal certificateRequested
    signal editRequested
    signal channelRequested
    signal pictureRequested(string link, string name)

    color: Theme.surface

    // Files can be dropped anywhere on the conversation.
    DropArea {
        id: drop
        anchors.fill: parent
        z: 5
        enabled: composer.canAttach
        onEntered: drag => drag.accepted = drag.hasUrls
        onDropped: drop => composer.attach(drop.urls.filter(url => url.toString().startsWith("file:")))
        Rectangle {
            anchors.fill: parent
            anchors.margins: 8
            visible: drop.containsDrag
            radius: 14
            color: Theme.tint(Theme.surface, 0.9)
            border.width: 2
            border.color: Theme.secondary
            Label {
                anchors.centerIn: parent
                text: qsTr("Share in %1").arg(conversation.current.name || "")
                font.pixelSize: Theme.large
            }
        }
    }

    /// Shows a message, and loads older ones until it is there.
    function jump(id) {
        const at = Ferrix.messages.find(String(id));
        if (at >= 0) {
            search.stop();
            list.stick = false;
            list.positionViewAtIndex(at, ListView.Center);
            const item = list.itemAtIndex(at);
            if (item) {
                item.marked = true;
                unmark.item = item;
                unmark.restart();
            }
        } else if (!search.running) {
            search.wanted = id;
            search.tries = 0;
            search.start();
        }
    }

    function focusInput() {
        composer.input.forceActiveFocus();
    }

    function saveDraft() {
        composer.saveDraft();
    }

    function scroll(pages) {
        list.stick = false;
        const end = Math.max(list.originY, list.originY + list.contentHeight - list.height);
        list.contentY = Math.max(list.originY, Math.min(end, list.contentY + pages * list.height * 0.9));
        list.userMoved();
    }

    Timer {
        id: unmark
        property var item: null
        interval: 1600
        onTriggered: if (item) item.marked = false
    }
    Timer {
        id: search
        property int wanted
        property int tries
        interval: 120
        repeat: true
        onTriggered: {
            if (Ferrix.messages.find(String(wanted)) >= 0) {
                conversation.jump(wanted);
            } else if (++tries > 50 || (conversation.current.complete && tries > 3)) {
                stop();
            } else {
                Ferrix.ask("load-older", {});
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        // --- header ---
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: conversation.narrow ? 4 : 16
            Layout.rightMargin: 8
            Layout.minimumHeight: 54
            spacing: 6
            IconButton {
                visible: conversation.narrow
                symbol: "back"
                text: qsTr("Back to the list")
                onClicked: conversation.backRequested()
            }
            ColumnLayout {
                spacing: 0
                Layout.topMargin: 6
                Layout.bottomMargin: 6
                Label {
                    Layout.fillWidth: true
                    text: conversation.current.kind === "server" ? qsTr("Server messages") : conversation.current.profile && conversation.current.profile["display-name"] ? conversation.current.profile["display-name"] + " (" + conversation.current.name + ")" : conversation.current.name
                    TapHandler {
                        enabled: conversation.current.kind === "direct"
                        onTapped: Ferrix.personWanted(conversation.current.name, null)
                    }
                    font.pixelSize: Theme.large
                    font.weight: Font.Bold
                    elide: Text.ElideRight
                    wrapMode: Text.NoWrap
                    Accessible.role: Accessible.Heading
                }
                Text {
                    visible: text !== ""
                    Layout.fillWidth: true
                    text: conversation.current.kind === "direct" && conversation.current.profile && conversation.current.profile.status ? Ferrix.escaped(conversation.current.profile.status) : conversation.current.topic
                    textFormat: Text.StyledText
                    linkColor: Theme.secondary
                    color: Theme.muted
                    font.pixelSize: Theme.small
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    onLinkActivated: link => Qt.openUrlExternally(link)
                }
            }
            IconButton {
                symbol: "search"
                text: qsTr("Search (Ctrl+F)")
                checked: conversation.side === "search"
                onClicked: conversation.sideRequested("search")
            }
            IconButton {
                visible: conversation.current.kind === "channel"
                enabled: conversation.current.canWrite === true
                symbol: "gear"
                text: qsTr("Channel settings")
                onClicked: conversation.channelRequested()
            }
            IconButton {
                visible: conversation.current.kind === "channel"
                symbol: "people"
                text: qsTr("Members")
                checked: conversation.side === "members"
                onClicked: conversation.sideRequested("members")
            }
        }
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border; opacity: 0.6 }

        // --- what is wrong with the connection ---
        Rectangle {
            id: banner
            readonly property var words: conversation.problem ? Ferrix.problem(conversation.problem) : { title: "", text: "", detail: "" }

            visible: !!conversation.problem
            Layout.fillWidth: true
            implicitHeight: bannerRow.implicitHeight + 20
            color: Theme.tint(Theme.warning, 0.14)
            RowLayout {
                id: bannerRow
                anchors.fill: parent
                anchors.margins: 10
                anchors.leftMargin: 16
                spacing: 12
                Icon { name: "warning"; color: Theme.warning; size: 22 }
                ColumnLayout {
                    spacing: 2
                    Label { text: banner.words.title; font.weight: Font.DemiBold; Layout.fillWidth: true; Accessible.role: Accessible.AlertMessage }
                    Label {
                        visible: text !== ""
                        Layout.fillWidth: true
                        text: [banner.words.text, banner.words.detail].filter(t => t).join(" – ")
                        color: Theme.muted
                        font.pixelSize: Theme.small
                    }
                }
                TextButton {
                    readonly property string kindOf: conversation.problem ? conversation.problem.kind : ""
                    readonly property bool settings: ["login-refused", "login-impossible", "account-required", "settings", "plaintext-forbidden"].includes(kindOf)
                    text: kindOf === "certificate" ? qsTr("Check…") : settings ? qsTr("Edit…") : qsTr("Connect now")
                    onClicked: {
                        if (kindOf === "certificate")
                            conversation.certificateRequested();
                        else if (settings)
                            conversation.editRequested();
                        else
                            Ferrix.ask("connect", { id: conversation.current.network.id });
                    }
                }
            }
        }

        // --- messages ---
        ListView {
            id: list
            /// Whether the newest message stays in view.
            property bool stick: true
            readonly property bool atEnd: atYEnd || contentHeight <= height

            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: Ferrix.messages
            topMargin: 8
            bottomMargin: 8
            cacheBuffer: 800
            reuseItems: false
            boundsBehavior: Flickable.StopAtBounds
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Messages")

            delegate: MessageRow {
                onReplyRequested: {
                    composer.answers = message;
                    composer.input.forceActiveFocus();
                }
                onRedactRequested: redact.ask(message)
                onPictureRequested: (link, name) => conversation.pictureRequested(link, name)
                onEditRequested: {
                    // What is already in the field is not lost.
                    const before = composer.input.text.trim();
                    composer.input.text = before ? before + "\n" + message.source : message.source;
                    composer.input.cursorPosition = composer.input.length;
                    composer.input.forceActiveFocus();
                    Ferrix.ask("discard", { message: message.id });
                }
                onJumpRequested: id => conversation.jump(id)
            }

            function toEnd() {
                stick = true;
                positionViewAtEnd();
                read();
            }
            /// Stays at the end, if that is still wanted by now.
            function follow() {
                if (stick)
                    toEnd();
            }
            function read() {
                if (stick && Window.active && conversation.visible)
                    Ferrix.ask("read", {});
            }
            /// After the person has scrolled.
            function userMoved() {
                stick = atEnd;
                if (stick)
                    read();
                more();
            }
            function more() {
                if (contentY - originY < height && conversation.current.complete === false && count > 0)
                    loading.start();
            }
            onMovementEnded: userMoved()
            onContentHeightChanged: if (stick) Qt.callLater(follow)
            onHeightChanged: if (stick) Qt.callLater(follow)
            onCountChanged: {
                if (stick)
                    Qt.callLater(follow);
                Qt.callLater(more);
            }

            ScrollBar.vertical: ScrollBar {
                onPressedChanged: if (!pressed) list.userMoved()
            }

            Timer {
                id: loading
                interval: 30
                onTriggered: Ferrix.ask("load-older", {})
            }
            Connections {
                target: Ferrix
                function onHappened(event) {
                    if (event.what === "opened") {
                        search.stop();
                        list.stick = true;
                        if (conversation.next) {
                            conversation.jump(conversation.next);
                            conversation.next = 0;
                        }
                    }
                }
            }
            Connections {
                target: list.Window.window
                function onActiveChanged() { list.read(); }
            }

            Label {
                anchors.centerIn: parent
                visible: list.count === 0 && conversation.current.kind !== "server" && conversation.current.id !== ""
                text: conversation.current.kind === "channel" && !conversation.current.joined ? qsTr("You are not in this channel now.") : qsTr("There are no messages yet.")
                color: Theme.muted
            }
            IconButton {
                visible: !list.stick
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 16
                symbol: "down"
                color: Theme.text
                text: qsTr("To the newest message")
                background: Rectangle { radius: 18; color: Theme.raised; border.color: Theme.border }
                onClicked: list.toEnd()
            }
        }

        // --- who is writing ---
        Label {
            Layout.fillWidth: true
            Layout.leftMargin: 20
            Layout.preferredHeight: Theme.small + 6
            readonly property var nicks: conversation.current.typing || []
            text: nicks.length === 0 ? "" : nicks.length === 1 ? qsTr("%1 is writing…").arg(nicks[0]) : nicks.length <= 3 ? qsTr("%1 are writing…").arg(nicks.join(", ")) : qsTr("Several people are writing…")
            color: Theme.muted
            font.pixelSize: Theme.small
            wrapMode: Text.NoWrap
            elide: Text.ElideRight
        }
        Composer {
            id: composer
            Layout.fillWidth: true
            onSent: list.toEnd()
        }
    }

    Dialog {
        id: redact
        property var message: null

        title: qsTr("Delete this message?")
        function ask(what) {
            message = what;
            open();
        }
        Label {
            Layout.fillWidth: true
            text: redact.message ? redact.message.nick + ": " + redact.message.text : ""
            maximumLineCount: 4
            elide: Text.ElideRight
        }
        Label {
            Layout.fillWidth: true
            color: Theme.muted
            text: qsTr("The server asks all clients to remove it. Somebody may have read or saved it already.")
        }
        buttons: [
            TextButton { text: qsTr("Cancel"); onClicked: redact.close() },
            TextButton {
                text: qsTr("Delete")
                kind: "danger"
                onClicked: {
                    Ferrix.ask("redact", { msgid: redact.message.msgid });
                    redact.close();
                }
            }
        ]
    }
}
