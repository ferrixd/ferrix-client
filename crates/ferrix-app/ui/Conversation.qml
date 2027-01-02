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
    /// With the gestures and the few buttons of a phone.
    property bool phone: false
    property string side: ""
    /// The message to show as soon as the next conversation is there.
    property int next: 0

    signal backRequested
    signal sideRequested(string side)
    signal certificateRequested
    signal diagnosisRequested
    signal galleryRequested
    signal inviteRequested
    signal cameraRequested
    signal forwardRequested(var message, bool secret)
    signal editRequested
    signal settingsRequested
    signal channelRequested
    signal encryptionRequested(string account)
    signal devicesRequested
    signal pictureRequested(string link, string name)
    signal videoRequested(string link, string name)
    signal callDevicesRequested
    signal surfacesRequested
    signal callInviteRequested

    /// Whether the call of this person is shown here.
    readonly property bool hasCall: !!Phone.active && Phone.size !== "mini" && Phone.active.buffer === current.id
    readonly property bool onlyCall: hasCall && Phone.size === "full"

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
            Layout.minimumHeight: conversation.phone ? 60 : 54
            spacing: 6
            IconButton {
                visible: conversation.narrow
                symbol: "back"
                text: qsTr("Back to the list")
                onClicked: conversation.backRequested()
            }
            Item {
                visible: conversation.phone
                implicitWidth: 40
                implicitHeight: 40
                Avatar {
                    visible: conversation.current.kind === "direct"
                    anchors.fill: parent
                    name: conversation.current.name || ""
                    colorIndex: conversation.current.color || 0
                    accent: conversation.current.profile && conversation.current.profile.color || ""
                    picture: conversation.current.profile && conversation.current.profile.avatar || ""
                }
                Rectangle {
                    readonly property color tone: conversation.current.kind === "channel" ? Theme.nameColor(conversation.current.color || 0) : Theme.muted
                    visible: conversation.current.kind !== "direct"
                    anchors.fill: parent
                    radius: width * 0.32
                    color: Theme.tint(tone, Theme.dark ? 0.2 : 0.14)
                    Icon { anchors.centerIn: parent; name: conversation.current.kind === "channel" ? "hash" : "grid"; size: 19; color: parent.tone }
                }
                TapHandler { onTapped: about.show() }
            }
            ColumnLayout {
                id: about
                function show() {
                    if (conversation.current.kind === "direct")
                        Ferrix.personWanted(conversation.current.name, null);
                    else if (conversation.phone)
                        moreSheet.open();
                }
                spacing: 0
                Layout.leftMargin: conversation.phone ? 6 : 0
                Layout.topMargin: 6
                Layout.bottomMargin: 6
                Label {
                    Layout.fillWidth: true
                    text: conversation.current.kind === "server" ? qsTr("Server messages") : conversation.current.profile && conversation.current.profile["display-name"] ? conversation.current.profile["display-name"] + " (" + conversation.current.name + ")" : conversation.phone ? (conversation.current.name || "").replace(/^#/, "") : conversation.current.name
                    TapHandler {
                        enabled: conversation.phone || conversation.current.kind === "direct"
                        onTapped: about.show()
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
                    text: conversation.current.kind === "direct" && conversation.current.profile && conversation.current.profile.status ? Ferrix.escaped(conversation.current.profile.status) : conversation.current.topic || (conversation.phone && conversation.current.network ? Ferrix.escaped(conversation.current.network.name) : "")
                    textFormat: Text.StyledText
                    linkColor: Theme.secondary
                    color: Theme.muted
                    font.pixelSize: Theme.small
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    onLinkActivated: link => Qt.openUrlExternally(link)
                }
            }
            TextButton {
                visible: !!Phone.inChannel && !(Phone.active && Phone.active.buffer === conversation.current.id)
                text: Phone.inChannel ? qsTr("Join the call (%1)").arg(Phone.inChannel.count) : ""
                kind: "primary"
                onClicked: Phone.begin(Phone.inChannel.video)
            }
            Repeater {
                model: conversation.phone ? [{ video: false, symbol: "phone" }] : [{ video: false, symbol: "phone" }, { video: true, symbol: "video" }]
                IconButton {
                    required property var modelData
                    visible: !!Phone.here && !Phone.inChannel && !Phone.active && conversation.current.canWrite === true && (conversation.current.kind === "direct" || (conversation.current.kind === "channel" && Phone.here.group))
                    symbol: modelData.symbol
                    text: modelData.video ? qsTr("Call with video…") : qsTr("Call…")
                    onClicked: Phone.begin(modelData.video)
                }
            }
            IconButton {
                visible: !conversation.phone
                symbol: "search"
                text: Shortcuts.hint(qsTr("Search"), "find")
                checked: conversation.side === "search"
                onClicked: conversation.sideRequested("search")
            }
            IconButton {
                readonly property var secrecy: conversation.current.secrecy || ({})
                visible: secrecy.on === true || (secrecy.available === true && !conversation.phone)
                symbol: secrecy.on ? "lock" : "unlock"
                color: secrecy.on ? Theme.ok : Theme.muted
                text: secrecy.on ? qsTr("Encrypted. Details") : qsTr("Not encrypted. Details")
                onClicked: conversation.encryptionRequested("")
            }
            IconButton {
                visible: conversation.current.kind === "channel" && !conversation.phone
                enabled: conversation.current.canWrite === true
                symbol: "gear"
                text: qsTr("Channel settings")
                onClicked: conversation.channelRequested()
            }
            IconButton {
                visible: conversation.current.kind === "channel" && !conversation.phone
                symbol: "people"
                text: qsTr("Members")
                checked: conversation.side === "members"
                onClicked: conversation.sideRequested("members")
            }
            IconButton {
                visible: conversation.current.kind !== "server" || conversation.phone
                symbol: "more"
                text: qsTr("More")
                onClicked: conversation.phone ? moreSheet.open() : others.popup()
                ActionMenu {
                    id: others
                    ActionItem { text: qsTr("Pictures and files…"); onTriggered: conversation.galleryRequested() }
                    ActionItem {
                        visible: conversation.current.kind === "channel"
                        height: visible ? implicitHeight : 0
                        text: qsTr("Invitation with a QR code…")
                        onTriggered: conversation.inviteRequested()
                    }
                }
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
            // On a phone, the buttons are below the words.
            GridLayout {
                id: bannerRow
                columns: conversation.narrow ? 2 : 3
                anchors.fill: parent
                anchors.margins: 10
                anchors.leftMargin: 16
                columnSpacing: 12
                rowSpacing: 8
                Icon { name: "warning"; color: Theme.warning; size: 22 }
                ColumnLayout {
                    spacing: 2
                    Label { text: banner.words.title; font.weight: Font.DemiBold; wrapMode: Text.Wrap; Layout.fillWidth: true; Accessible.role: Accessible.AlertMessage }
                    Label {
                        visible: text !== ""
                        Layout.fillWidth: true
                        text: [banner.words.text, banner.words.detail].filter(t => t).join(" – ")
                        color: Theme.muted
                        font.pixelSize: Theme.small
                    }
                }
                RowLayout {
                    Layout.column: conversation.narrow ? 1 : 2
                    Layout.row: conversation.narrow ? 1 : 0
                    spacing: 8
                    TextButton {
                        visible: !!conversation.problem && ["host-not-found", "unreachable", "timeout", "tls", "proxy", "lost"].includes(conversation.problem.kind)
                        text: qsTr("Find out why…")
                        onClicked: conversation.diagnosisRequested()
                    }
                    TextButton {
                        readonly property string kindOf: conversation.problem ? conversation.problem.kind : ""
                        readonly property bool settings: ["login-refused", "login-impossible", "account-required", "settings", "plaintext-forbidden", "password-missing", "certificate-missing"].includes(kindOf)
                        readonly property bool proxy: kindOf === "proxy" || kindOf === "needs-proxy"
                        text: proxy ? qsTr("Settings") : kindOf === "certificate" ? qsTr("Check…") : settings ? qsTr("Edit…") : qsTr("Connect now")
                        onClicked: {
                            if (kindOf === "certificate")
                                conversation.certificateRequested();
                            else if (settings)
                                conversation.editRequested();
                            else if (proxy)
                                conversation.settingsRequested();
                            else
                                Ferrix.ask("connect", { id: conversation.current.network.id });
                        }
                    }
                }
            }
        }

        // --- call ---
        Loader {
            id: stage
            active: conversation.hasCall
            visible: active
            Layout.fillWidth: true
            Layout.fillHeight: conversation.onlyCall
            Layout.preferredHeight: {
                const call = Phone.active;
                const pictures = !!call && (call.video || call.screen || call.participants.some(person => person.video || person.screen));
                return Math.round(Math.min(conversation.height * 0.62, Math.max(210, conversation.height * (pictures ? 0.52 : 0.34))));
            }
            sourceComponent: CallStage {
                onDevicesRequested: conversation.callDevicesRequested()
                onSurfacesRequested: conversation.surfacesRequested()
                onInviteRequested: conversation.callInviteRequested()
            }
        }

        // --- messages ---
        ListView {
            id: list
            visible: !conversation.onlyCall
            /// Whether the newest message stays in view.
            property bool stick: true
            readonly property bool atEnd: atYEnd || contentHeight <= height

            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: Ferrix.messages
            topMargin: 8
            bottomMargin: 8
            cacheBuffer: 200
            reuseItems: false
            boundsBehavior: Flickable.StopAtBounds
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Messages")

            activeFocusOnTab: true
            onActiveFocusChanged: if (activeFocus && !currentItem?.activeFocus) go(count - 1)
            /// Gives a message the focus of the keyboard.
            function go(index) {
                if (index < 0 || index >= count)
                    return;
                stick = index === count - 1;
                positionViewAtIndex(index, ListView.Contain);
                currentIndex = index;
                if (currentItem)
                    currentItem.forceActiveFocus(Qt.TabFocusReason);
                more();
            }
            highlightFollowsCurrentItem: false

            // To the left answers a message, to the right leads back.
            DragHandler {
                id: swipe
                property var row: null
                enabled: conversation.phone
                target: null
                yAxis.enabled: false
                acceptedDevices: PointerDevice.AllDevices
                onActiveChanged: {
                    if (active) {
                        const at = centroid.scenePressPosition;
                        const point = list.contentItem.mapFromItem(null, at.x, at.y);
                        row = list.itemAt(point.x, point.y);
                        return;
                    }
                    const of = row;
                    row = null;
                    if (of)
                        of.x = 0;
                    if (last > 70)
                        conversation.backRequested();
                    else if (last < -70 && of && of.message.msgid && conversation.current.canWrite === true) {
                        Ferrix.buzz();
                        of.replyRequested();
                    }
                    last = 0;
                }
                property real last: 0
                onActiveTranslationChanged: {
                    if (!active)
                        return;
                    last = activeTranslation.x;
                    if (row && row.message.msgid)
                        row.x = Math.max(-80, Math.min(0, last));
                }
            }
            delegate: MessageRow {
                id: messageRow
                Keys.onBacktabPressed: list.nextItemInFocusChain(false).forceActiveFocus(Qt.BacktabFocusReason)
                onStepRequested: by => {
                    if (by === 0 || index + by >= list.count)
                        conversation.focusInput();
                    else
                        list.go(index + by);
                }
                onHeld: {
                    Ferrix.buzz();
                    messageSheet.begin(messageRow);
                }
                onReplyRequested: {
                    composer.answers = message;
                    composer.input.forceActiveFocus();
                }
                onQuoteRequested: composer.quote(message.text)
                onForwardRequested: conversation.forwardRequested(message, !!message.seal)
                onKeyRequested: account => conversation.encryptionRequested(account)
                onRedactRequested: redact.ask(message)
                onPictureRequested: (link, name) => conversation.pictureRequested(link, name)
                onVideoRequested: (link, name) => conversation.videoRequested(link, name)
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
                if (stick && Window.active && Ferrix.inFront && conversation.visible)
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
                function onInFrontChanged() { list.read(); }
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
            visible: !conversation.onlyCall
            readonly property var nicks: conversation.current.typing || []
            text: nicks.length === 0 ? "" : nicks.length === 1 ? qsTr("%1 is writing…").arg(nicks[0]) : nicks.length <= 3 ? qsTr("%1 are writing…").arg(nicks.join(", ")) : qsTr("Several people are writing…")
            color: Theme.muted
            font.pixelSize: Theme.small
            wrapMode: Text.NoWrap
            elide: Text.ElideRight
        }
        // --- why nothing can be sent encrypted now ---
        Rectangle {
            id: barrier
            readonly property var secrecy: conversation.current.secrecy || ({})
            readonly property string status: conversation.current.network && conversation.current.network.keys ? conversation.current.network.keys.status : "off"
            readonly property bool online: !!conversation.current.network && conversation.current.network.phase === "online"
            readonly property string why: !secrecy.on || !online ? "" : secrecy.stranger ? "stranger" : status !== "ready" && status !== "starting" ? status : ""

            visible: why !== ""
            Layout.fillWidth: true
            Layout.leftMargin: 14
            Layout.rightMargin: 14
            implicitHeight: barrierRow.implicitHeight + 16
            radius: 10
            color: Theme.tint(Theme.warning, 0.14)
            RowLayout {
                id: barrierRow
                anchors.fill: parent
                anchors.margins: 8
                anchors.leftMargin: 12
                spacing: 10
                Icon { name: "lock"; color: Theme.warning; size: 18 }
                Label { Layout.fillWidth: true; font.pixelSize: Theme.small; text: Ferrix.unsealed(barrier.why, barrier.secrecy.stranger || ""); Accessible.role: Accessible.AlertMessage }
                TextButton {
                    visible: barrier.why !== "off" && barrier.why !== "guest"
                    text: barrier.why === "stranger" ? qsTr("Go on with %1").arg(barrier.secrecy.stranger) : qsTr("Your devices…")
                    onClicked: barrier.why === "stranger" ? Ferrix.question({ ask: "accept-stranger", conversation: conversation.current.name }) : conversation.devicesRequested()
                }
            }
        }
        Composer {
            onCameraRequested: conversation.cameraRequested()
            before: list
            id: composer
            phone: conversation.phone
            visible: !conversation.onlyCall
            Layout.fillWidth: true
            onSent: list.toEnd()
        }
    }

    MessageSheet { id: messageSheet }
    Sheet {
        id: moreSheet
        title: qsTr("More")
        readonly property var secrecy: conversation.current.secrecy || ({})
        readonly property bool channel: conversation.current.kind === "channel"
        function run(what) {
            close();
            what();
        }
        SheetItem { symbol: "search"; text: qsTr("Search"); onClicked: moreSheet.run(() => conversation.sideRequested("search")) }
        SheetItem { visible: moreSheet.channel; symbol: "people"; text: qsTr("Members"); onClicked: moreSheet.run(() => conversation.sideRequested("members")) }
        SheetItem { visible: !!Phone.here && !Phone.active && !Phone.inChannel && conversation.current.canWrite === true && conversation.current.kind !== "server"; symbol: "video"; text: qsTr("Call with video…"); onClicked: moreSheet.run(() => Phone.begin(true)) }
        SheetItem { visible: conversation.current.kind !== "server"; symbol: "folder"; text: qsTr("Pictures and files…"); onClicked: moreSheet.run(() => conversation.galleryRequested()) }
        SheetItem { visible: moreSheet.channel; symbol: "grid"; text: qsTr("Invitation with a QR code…"); onClicked: moreSheet.run(() => conversation.inviteRequested()) }
        SheetItem { visible: moreSheet.secrecy.on === true || moreSheet.secrecy.available === true; symbol: moreSheet.secrecy.on ? "lock" : "unlock"; text: moreSheet.secrecy.on ? qsTr("Encrypted. Details") : qsTr("Not encrypted. Details"); onClicked: moreSheet.run(() => conversation.encryptionRequested("")) }
        SheetItem { visible: moreSheet.channel; enabled: conversation.current.canWrite === true; symbol: "gear"; text: qsTr("Channel settings"); onClicked: moreSheet.run(() => conversation.channelRequested()) }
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
