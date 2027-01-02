import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import chat.ferrix.video
import "."

ApplicationWindow {
    id: window

    readonly property bool ready: Ferrix.overview.stage === "ready" && Ferrix.overview.networks > 0
    /// In a narrow window, only one pane is visible.
    readonly property bool narrow: width < 760
    readonly property bool roomy: width >= 1040
    /// The few views of a phone, one at a time.
    readonly property bool phone: narrow && Ferrix.touch
    /// Which of its main views a phone shows: `chats`, `servers`, `calls`, `me`.
    property string tab: "chats"
    /// Whether that is one of the others than the conversations.
    readonly property bool paged: atHome && tab !== "chats"
    /// Whether one of its main views is shown, and nothing above it.
    readonly property bool atHome: phone && showsList && side === ""
    property bool showsList: Ferrix.touch
    property bool quits: false
    /// A link that came before the networks were there.
    property var place: null
    /// What another app wants to send with Ferrix: `{text, files}`.
    property var shared: null
    readonly property bool watched: active && Ferrix.inFront
    /// Android shows only a small window, with the call.
    property bool small: false
    /// What the system covers of the window, unless the toolkit keeps its
    /// content away from there already.
    readonly property real coveredTop: Math.max(0, Ferrix.covered.top - contentItem.y)
    readonly property real coveredBottom: Math.max(0, Ferrix.covered.bottom - (height - contentItem.y - contentItem.height))
    readonly property real coveredLeft: Math.max(0, Ferrix.covered.left - contentItem.x)
    readonly property real coveredRight: Math.max(0, Ferrix.covered.right - (width - contentItem.x - contentItem.width))
    /// The pane on the right: `members`, `search`, `inbox` or nothing.
    property string side: roomy ? "members" : ""
    /// Whether the administration of the server is open.
    property bool staff: false

    /// While somebody drags them, they are not in the settings yet.
    property int listWidth: 248
    property int sideWidth: 280
    readonly property int savedList: Ferrix.settings.interface.list_width || 248
    readonly property int savedSide: Ferrix.settings.interface.side_width || 280
    onSavedListChanged: listWidth = savedList
    onSavedSideChanged: sideWidth = savedSide

    width: 1200
    height: 760
    minimumWidth: 340
    minimumHeight: 420
    // Seen behind the status line of a phone: as what is below it.
    color: !phone || !ready ? Theme.background : atHome || side !== "" ? Theme.sidebar : Theme.surface
    title: (Ferrix.overview.mentions > 0 ? "(" + Ferrix.overview.mentions + ") " : "") + (ready && Ferrix.current.name ? Ferrix.current.name + " – " : "") + "Ferrix"

    palette {
        window: Theme.surface
        windowText: Theme.text
        base: Theme.raised
        text: Theme.text
        button: Theme.raised
        buttonText: Theme.text
        highlight: Theme.secondary
        highlightedText: Theme.background
        light: Theme.tint(Theme.text, 0.14)
        midlight: Theme.tint(Theme.text, 0.08)
        mid: Theme.muted
        dark: Theme.muted
        toolTipBase: Theme.raised
        toolTipText: Theme.text
        placeholderText: Theme.muted
    }

    Item { id: hints }
    Component {
        id: tipGround
        Rectangle { radius: 7; color: Theme.raised; border.color: Theme.border }
    }
    Component {
        id: tipText
        Label {
            property var tip
            text: tip.text
            font.pixelSize: Theme.small
            padding: 2
            Accessible.ignored: true
        }
    }
    Component.onCompleted: {
        // Below the bars of Android as well, on every version of it, as
        // FerrixActivity wants it. Otherwise Qt changes that back later, and
        // the window keeps the wrong height.
        if (Qt.platform.os === "android")
            flags |= Qt.ExpandedClientAreaHint | Qt.NoTitleBarBackgroundHint;
        // All hints are this one.
        const tip = hints.ToolTip.toolTip;
        const ground = tipGround.createObject(hints), text = tipText.createObject(hints, { tip: tip });
        // It only takes in what is nowhere else.
        ground.parent = text.parent = null;
        tip.background = ground;
        tip.contentItem = text;
        tip.contentWidth = Qt.binding(() => Math.min(420, text.implicitWidth));
        // In the background, the icon is the only way to the window.
        if (!Ferrix.startsHidden || !Ferrix.tray)
            show();
        Ferrix.start();
        Ferrix.askDevice("bars", { light: lightBars });
        for (const link of desktop.waiting())
            follow(link);
    }
    onClosing: close => {
        conversation.saveDraft();
        // This is the button of Android to go back.
        if (Ferrix.touch && goBack()) {
            close.accepted = false;
            return;
        }
        if (quits || !Ferrix.tray || !Ferrix.settings.general.background)
            return;
        close.accepted = false;
        hide();
    }

    function lock() {
        conversation.saveDraft();
        Ferrix.ask("lock", {});
    }
    // Nobody is here any more. During a call, somebody is.
    // A network was chosen on a phone. It opens a conversation on its own, unless
    // it has none: so this does not wait for long.
    Timer {
        id: listing
        property int network: 0
        interval: 2000
        function begin(id) {
            network = id;
            restart();
            Ferrix.ask("show-network", { id: id });
        }
    }
    Timer {
        id: watch
        readonly property int minutes: Ferrix.settings.security ? Ferrix.settings.security.lock_after_minutes || 0 : 0
        interval: 5000
        repeat: true
        running: minutes > 0 && Ferrix.overview.protected === true && Ferrix.overview.stage === "ready"
        onTriggered: look()
        function look() {
            if (running && !Phone.active && !Ferrix.recording && desktop.idle() >= minutes * 60000)
                window.lock();
        }
    }

    // Who takes the phone again should not see anything before.
    Connections {
        target: Ferrix
        function onInFrontChanged() { watch.look(); }
    }

    // Whether there is a newer Ferrix, if the person wants to know.
    Timer {
        interval: 24 * 3600 * 1000
        repeat: true
        triggeredOnStart: true
        running: window.ready && Ferrix.settings.general.look_for_updates === true
        onTriggered: Ferrix.ask("newest", {})
    }

    function bring() {
        show();
        raise();
        requestActivate();
    }
    /// Goes where a link from outside leads, once there is a database.
    function follow(link) {
        if (!link)
            return;
        const found = Ferrix.readLink(link);
        if (!found) {
            toast.show(qsTr("This link leads nowhere that Ferrix knows."));
            return;
        }
        place = found;
        tryPlace();
    }
    function tryPlace() {
        if (!place || Ferrix.overview.stage !== "ready")
            return;
        if (Ferrix.networks.size() < Ferrix.overview.networks) {
            placeTimer.start();
            return;
        }
        const found = place;
        place = null;
        linkDialog.begin(found);
    }

    /// Asks where to what another app has shared, once there is a place.
    function takeShared() {
        if (!shared || !ready)
            return;
        if (Ferrix.networks.size() < Ferrix.overview.networks) {
            shareTimer.start();
            return;
        }
        const it = shared;
        shared = null;
        forwardDialog.share(it);
    }
    onReadyChanged: takeShared()
    readonly property bool lightBars: !Theme.dark
    onLightBarsChanged: Ferrix.askDevice("bars", { light: lightBars })
    Timer { id: shareTimer; interval: 50; onTriggered: window.takeShared() }

    Timer { id: placeTimer; interval: 50; onTriggered: window.tryPlace() }
    Desktop {
        id: desktop
        readonly property string talk: Phone.byKey ? Shortcuts.now["talk"][0] || "" : ""
        onTalkChanged: listen(talk)
        onHeld: down => Phone.talk(down)
        onAsked: (link, token) => { desktop.allow(token); window.bring(); window.follow(link); }
        onActivated: if (!window.visible) window.bring()
        onQuitting: window.quits = true
    }
    Connections {
        target: Ferrix
        function onOverviewChanged() {
            window.tryPlace();
            // Nothing goes on without the person then.
            if (!window.visible && !["starting", "ready", "locked"].includes(Ferrix.overview.stage))
                window.bring();
        }
    }
    Loader {
        id: tray
        // No phone has such a bar, and the app there not the module for it.
        source: ["android", "ios"].includes(Qt.platform.os) ? "" : "Tray.qml"
        onLoaded: Ferrix.tray = Qt.binding(() => item.available)
    }
    Connections {
        target: tray.item
        function onOpened() { window.bring(); }
        function onQuitRequested() { window.quits = true; window.close(); Qt.quit(); }
    }

    function toggleSide(which) {
        side = side === which ? "" : which;
        if (side === "search")
            search.begin(true);
    }

    /// Opens a conversation at a message.
    function showMessage(id, message) {
        if (narrow) {
            side = "";
            showsList = false;
        }
        if (id === Ferrix.current.id) {
            conversation.jump(message);
        } else {
            conversation.next = message;
            Ferrix.open(id);
        }
    }

    function begin(what) {
        side = "search";
        search.begin(what === "here");
    }

    Connections {
        target: Ferrix
        function onHappened(event) {
            switch (event.what) {
            case "opened":
                window.staff = false;
                window.tab = "chats";
                // Who has chosen another network wants to see its list.
                if (listing.running && event.id.startsWith(listing.network + "/"))
                    listing.stop();
                else if (window.narrow)
                    window.showsList = false;
                break;
            case "talk":
                Phone.talk(event.on);
                break;
            case "newest":
                if (event.newer && Ferrix.dialogs === 0)
                    toast.show(qsTr("There is a newer Ferrix: %1").arg(event.version), qsTr("Show"), () => Qt.openUrlExternally("https://github.com/ferrixd/ferrix-client/releases"));
                break;
            case "motion":
                Ferrix.motionless = event.reduced;
                break;
            case "refused":
                toast.show(event.detail);
                break;
            case "invited":
                toast.show(qsTr("%1 invites you to %2").arg(event.by).arg(event.channel), qsTr("Join"), () => Ferrix.ask("send", { id: event.network + "/", text: "/join " + event.channel }));
                break;
            case "reminder":
                if (!window.watched)
                    Ferrix.notify(event.conversation, qsTr("Reminder: %1 in %2").arg(event.nick).arg(event.name), Ferrix.settings.general.notifications === "text" ? event.text : "");
                window.alert(0);
                toast.show(qsTr("Reminder: %1: %2").arg(event.nick).arg(event.text), qsTr("Show"), () => window.showMessage(event.conversation, event.id));
                break;
            case "wallops":
                toast.show(qsTr("%1 to everybody: %2").arg(event.by).arg(event.text));
                break;
            case "key-wanted":
                if (Ferrix.network && event.network === Ferrix.network.id && Ferrix.dialogs === 0)
                    joinDialog.begin(event.channel);
                else
                    toast.show(qsTr("%1 needs a key.").arg(event.channel));
                break;
            case "not-banned":
                toast.show(event.mute ? qsTr("%1 is not muted in %2.").arg(event.who).arg(event.channel) : qsTr("%1 is not banned in %2.").arg(event.who).arg(event.channel));
                break;
            case "not-encrypted":
                toast.show(Ferrix.unsealed(event.code, event.who));
                break;
            case "device-waits":
                if (Ferrix.network && event.network === Ferrix.network.id)
                    toast.show(qsTr("A device of yours waits to read encrypted messages."), qsTr("Look"), () => accountDialog.begin());
                else
                    toast.show(qsTr("A device of yours waits to read encrypted messages."));
                break;
            case "ban-cannot-end":
                toast.show(qsTr("Nothing was done: bans cannot end by themselves on this server."));
                break;
            case "somebody-else":
                toast.show(qsTr("Nothing was done: somebody else is called %1 now.").arg(event.nick));
                break;
            case "ignoring":
                toast.show(event.on ? qsTr("You do not see any more what %1 writes.").arg(event.nick) : qsTr("You see again what %1 writes.").arg(event.nick), event.on ? qsTr("Undo") : "", () => Ferrix.question({ ask: "ignore", nick: event.nick, account: null, on: false }));
                break;
            case "bot":
                if (event.code === "requested")
                    toast.show(qsTr("%1 asks for the bot %2 in %3").arg(event.by || qsTr("Somebody")).arg(event.nick).arg(event.channel) + (event.text ? ": " + event.text : ""));
                else if (event.code === "denied")
                    toast.show(qsTr("The bot %1 was refused in %2.").arg(event.nick).arg(event.channel));
                break;
            case "show":
                if (event.pane === "channels")
                    channelsDialog.begin(event.text);
                else if (event.pane === "channel")
                    channelDialog.begin("bots");
                else if (event.pane === "ignored")
                    ignoredDialog.begin();
                else
                    helpDialog.open();
                break;
            case "recorded":
                if (event.problem)
                    toast.show(Ferrix.fileProblem(event.problem));
                break;
            case "nothing-to-attach":
                toast.show(qsTr("There is no file or picture to attach."));
                break;
            case "fetched":
                if (event.want !== "save")
                    break;
                if (event.problem)
                    toast.show(Ferrix.fileProblem(event.problem));
                else
                    toast.show(event.program ? qsTr("Saved: %1. This is a program: open it only if you trust whoever sent it.").arg(event.path) : qsTr("Saved: %1").arg(event.path), qsTr("Show"), () => Ferrix.show(event.folder));
                break;
            case "mentioned":
                if (window.watched || Ferrix.quiet())
                    break;
                window.alert(0);
                if (Ferrix.settings.general.notifications !== "off")
                    Ferrix.notify(event.id, event.direct ? event.nick : qsTr("%1 in %2").arg(event.nick).arg(event.conversation), Ferrix.settings.general.notifications === "text" ? event.text : qsTr("A new message"), event.direct === true);
                break;
            case "link":
                window.follow(event.link);
                break;
            case "shared":
                window.shared = event;
                window.takeShared();
                break;
            case "small":
                window.small = event.on;
                break;
            case "take-call":
                if (Phone.calls.ringing.length)
                    Phone.answer(Phone.calls.ringing[0], false);
                break;
            case "refuse-calls":
                for (const call of Ferrix.calls.ringing)
                    Ferrix.ask("call", { network: call.network, call: { call: "reject", id: call.id } });
                break;
            case "woke":
                if (event.slept && Ferrix.settings.security.lock_on_suspend && Ferrix.overview.protected === true && Ferrix.overview.stage === "ready")
                    window.lock();
                break;
            case "call-ended": {
                const words = Phone.ended(event.peer, event.reason);
                if (words)
                    toast.show(words);
                break;
            }
            case "call":
                toast.show(Phone.problem(event.code));
                break;
            case "device-trouble":
                // (The dialog before a call says it itself.)
                if (!callPreview.visible)
                    toast.show(Phone.trouble(event.device, event.detail));
                break;
            case "raise":
                desktop.allow(event.token);
                window.bring();
                break;
            case "safe":
                if (event.about === "lock" && event.problem)
                    toast.show(Ferrix.safeProblem(event.problem), qsTr("Set a passphrase"), () => passphraseDialog.begin("set"));
                else if (event.about === "protect" && !event.problem)
                    toast.show(Ferrix.overview.protected ? qsTr("The passphrase is set.") : qsTr("The passphrase is removed."));
                break;
            case "storage-failed":
                toast.show(qsTr("The database does not work. New messages may be lost: %1").arg(event.detail));
                break;
            case "settings-failed":
                toast.show(qsTr("The settings could not be saved: %1").arg(event.detail));
                break;
            }
        }
    }

    // Below the bar, where the system has its own.
    Rectangle {
        visible: phoneBar.visible
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: window.coveredBottom
        color: phoneBar.color
    }
    PhoneBar {
        id: phoneBar
        // A conversation and the keyboard need the room.
        visible: window.atHome && window.ready && !Ferrix.covered.typing
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.bottomMargin: window.coveredBottom
        tab: window.tab
        onChosen: tab => {
            conversation.saveDraft();
            window.tab = tab;
            window.side = "";
            window.staff = false;
            window.showsList = true;
        }
    }

    RowLayout {
        id: panes
        anchors.fill: parent
        anchors.topMargin: window.coveredTop
        anchors.leftMargin: window.coveredLeft
        anchors.rightMargin: window.coveredRight
        anchors.bottomMargin: window.coveredBottom + (phoneBar.visible ? phoneBar.height : 0)
        spacing: 0
        visible: window.ready

        // From one main view to the next.
        DragHandler {
            property real last: 0
            enabled: window.phone && (window.showsList || window.side !== "")
            target: null
            yAxis.enabled: false
            acceptedDevices: PointerDevice.AllDevices
            onActiveTranslationChanged: if (active) last = activeTranslation.x
            onActiveChanged: {
                if (active)
                    return;
                const by = last > 70 ? -1 : last < -70 ? 1 : 0;
                last = 0;
                if (by === 0)
                    return;
                if (!window.atHome) {
                    if (by < 0)
                        window.goBack();
                    return;
                }
                const tabs = phoneBar.tabs.map(tab => tab.key);
                window.tab = tabs[Math.max(0, Math.min(tabs.length - 1, tabs.indexOf(window.tab) + by))];
            }
        }
        ServerBar {
            visible: !window.narrow || (window.showsList && !window.phone)
            Layout.fillHeight: true
            onAddRequested: networkDialog.begin(null)
            onSettingsRequested: settingsDialog.open()
            onLockRequested: window.lock()
            inbox: window.side === "inbox"
            onInboxRequested: {
                window.toggleSide("inbox");
                window.showsList = false;
            }
        }
        Navigation {
            visible: window.narrow ? window.showsList && !window.phone : Ferrix.settings.interface.show_list !== false
            Layout.fillHeight: true
            Layout.fillWidth: window.narrow
            Layout.preferredWidth: window.listWidth
            onEditRequested: networkDialog.begin(Ferrix.network)
            onJoinRequested: joinDialog.begin()
            onSecurityRequested: securityDialog.open()
            onDiagnosisRequested: diagnosisDialog.begin(Ferrix.network)
            onChosen: window.showsList = false
            onProfileRequested: profileDialog.begin()
            onAwayRequested: awayDialog.begin()
            onAccountRequested: accountDialog.begin()
            onIgnoredRequested: ignoredDialog.begin()
            onChannelsRequested: channelsDialog.begin("")
            onFolderRequested: conversation => folderDialog.begin(conversation)
            staff: window.staff
            onStaffRequested: window.showStaff()
        }
        ChatList {
            visible: window.atHome && !window.paged
            Layout.fillHeight: true
            Layout.fillWidth: true
            onAddRequested: networkDialog.begin(null)
            onEditRequested: networkDialog.begin(Ferrix.network)
            onJoinRequested: joinDialog.begin()
            onSecurityRequested: securityDialog.open()
            onDiagnosisRequested: diagnosisDialog.begin(Ferrix.network)
            onChannelsRequested: channelsDialog.begin("")
            onFolderRequested: conversation => folderDialog.begin(conversation)
            onStaffRequested: window.showStaff()
            onSearchRequested: text => {
                window.side = "search";
                search.look(text);
            }
            onNetworkChosen: id => listing.begin(id)
            onChosen: {
                listing.stop();
                window.showsList = false;
            }
        }
        PhonePages {
            visible: window.paged
            Layout.fillHeight: true
            Layout.fillWidth: true
            tab: window.tab
            onNetworkChosen: id => {
                listing.begin(id);
                window.tab = "chats";
            }
            onConversationChosen: window.showsList = false
            onAddRequested: networkDialog.begin(null)
            onEditRequested: networkDialog.begin(Ferrix.network)
            onInboxRequested: window.side = "inbox"
            onProfileRequested: profileDialog.begin()
            onAwayRequested: awayDialog.begin()
            onAccountRequested: accountDialog.begin()
            onIgnoredRequested: ignoredDialog.begin()
            onSecurityRequested: securityDialog.open()
            onSettingsRequested: settingsDialog.open()
            onLockRequested: window.lock()
        }
        Divider {
            visible: !window.narrow && Ferrix.settings.interface.show_list !== false
            Layout.fillHeight: true
            Layout.leftMargin: -3
            Layout.rightMargin: -3
            value: window.listWidth
            onMoved: value => window.listWidth = value
            onReleased: value => Ferrix.change({ interface: { list_width: value } })
        }
        StaffPage {
            id: staffPage
            visible: window.staff && (!window.narrow || (!window.showsList && window.side === ""))
            Layout.fillWidth: true
            Layout.fillHeight: true
            narrow: window.narrow
            onBackRequested: {
                window.staff = false;
                window.showsList = window.narrow;
            }
            onTold: text => toast.show(text)
            onActionRequested: (what, about) => staffDialog.begin(what, about)
        }
        Conversation {
            id: conversation
            // On a phone, it comes in from the side.
            transform: Translate { id: slide }
            NumberAnimation { id: arrives; target: slide; property: "x"; from: 48; to: 0; duration: Theme.duration; easing.type: Easing.OutCubic }
            onVisibleChanged: if (visible && window.phone) arrives.restart()
            visible: !window.staff && (!window.narrow || (!window.showsList && window.side === ""))
            Layout.fillWidth: true
            Layout.fillHeight: true
            narrow: window.narrow
            phone: window.phone
            side: window.side
            onBackRequested: window.showsList = true
            onSideRequested: side => window.toggleSide(side)
            onDiagnosisRequested: diagnosisDialog.begin(Ferrix.network)
            onGalleryRequested: galleryDialog.begin()
            onInviteRequested: inviteDialog.begin()
            onCameraRequested: cameraDialog.begin(Ferrix.current.id)
            onForwardRequested: (message, secret) => forwardDialog.begin(message, secret)
            onCertificateRequested: certificateDialog.begin(Ferrix.network)
            onEditRequested: networkDialog.begin(Ferrix.network)
            onSettingsRequested: settingsDialog.open()
            onPictureRequested: (link, name) => pictureDialog.begin(link, name)
            onVideoRequested: (link, name) => videoDialog.begin(link, name)
            onEncryptionRequested: account => encryptionDialog.begin(account)
            onDevicesRequested: accountDialog.begin()
            onChannelRequested: channelDialog.begin("settings")
            onCallDevicesRequested: callDevices.open()
            onSurfacesRequested: surfaceDialog.begin()
            onCallInviteRequested: callInvite.begin()
        }
        Divider {
            visible: !window.narrow && sidePane.visible
            Layout.fillHeight: true
            Layout.leftMargin: -3
            Layout.rightMargin: -3
            direction: -1
            most: 600
            usual: 280
            value: window.sideWidth
            onMoved: value => window.sideWidth = value
            onReleased: value => Ferrix.change({ interface: { side_width: value } })
        }
        ColumnLayout {
            id: sidePane
            visible: window.side === "search" || window.side === "inbox" || (window.side === "members" && !window.staff && Ferrix.current.kind === "channel")
            Layout.fillHeight: true
            Layout.fillWidth: window.narrow
            Layout.preferredWidth: window.sideWidth
            spacing: 0
            Rectangle {
                visible: window.narrow
                Layout.fillWidth: true
                implicitHeight: way.implicitHeight + 12
                color: Theme.sidebar
                RowLayout {
                    id: way
                    anchors { fill: parent; leftMargin: 4; rightMargin: 12; topMargin: 8 }
                    spacing: 4
                    IconButton {
                        symbol: "back"
                        text: qsTr("Back")
                        onClicked: window.side = ""
                    }
                    Label {
                        Layout.fillWidth: true
                        text: window.side === "members" ? qsTr("Members") : window.side === "search" ? qsTr("Search") : qsTr("Inbox")
                        font.pixelSize: Theme.large
                        font.weight: Font.Bold
                        Accessible.role: Accessible.Heading
                    }
                }
            }
            Members {
                visible: window.side === "members"
                Layout.fillWidth: true
                Layout.fillHeight: true
            }
            SearchPane {
                id: search
                visible: window.side === "search"
                Layout.fillWidth: true
                Layout.fillHeight: true
                onHitChosen: (id, message) => window.showMessage(id, message)
            }
            InboxPane {
                visible: window.side === "inbox"
                Layout.fillWidth: true
                Layout.fillHeight: true
                onHitChosen: (id, message) => window.showMessage(id, message)
                headed: !window.narrow
                onConversationChosen: {
                    if (!window.narrow)
                        return;
                    window.side = "";
                    window.showsList = false;
                }
            }
        }
    }

    StartPage {
        anchors.fill: parent
        anchors.topMargin: window.coveredTop
        anchors.bottomMargin: window.coveredBottom
        visible: !window.ready
        // Once, before the first network.
        onAddRequested: Ferrix.settings.general.set_up ? networkDialog.begin(null) : setupDialog.begin()
        onRestoreRequested: restoreDialog.begin()
        onNetworksRequested: networksDialog.begin()
    }

    // The call, while something else is open.
    Loader {
        id: miniCall
        active: !!Phone.active && !(conversation.visible && conversation.hasCall)
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.topMargin: 64 + window.coveredTop
        anchors.rightMargin: 14
        z: 8
        width: Math.min(320, parent.width - 28)
        height: Phone.active && (Phone.active.video || Phone.active.participants.some(person => person.video || person.screen)) ? 270 : 170
        sourceComponent: CallStage {
            mini: true
            onOpenRequested: {
                if (window.narrow) {
                    window.showsList = false;
                    window.side = "";
                }
                if (Phone.active.buffer)
                    Ferrix.open(Phone.active.buffer);
            }
        }
    }

    // Who calls.
    Column {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        anchors.topMargin: 20 + window.coveredTop
        z: 20
        width: Math.min(440, parent.width - 24)
        spacing: 10
        Repeater {
            readonly property string names: Phone.calls.ringing.map(ring => ring.network + "/" + ring.id).join("\n")
            model: names ? names.split("\n") : []
            RingingCard { required property string modelData; key: modelData; width: parent.width }
        }
    }

    // One picture on the whole screen.
    Popup {
        id: large
        property int before: Window.Windowed
        parent: Overlay.overlay
        width: parent ? parent.width : 0
        height: parent ? parent.height : 0
        padding: 0
        modal: true
        focus: true
        visible: Phone.large !== ""
        closePolicy: Popup.CloseOnEscape
        onAboutToShow: { before = window.visibility; window.visibility = Window.FullScreen; }
        onClosed: { Phone.large = ""; window.visibility = before; }
        onVisibleChanged: Ferrix.dialogs += visible ? 1 : -1
        background: Rectangle { color: "#000000" }
        contentItem: CallTile {
            key: Phone.large || "me/camera"
            radius: 0
            TapHandler { onDoubleTapped: large.close() }
            IconButton {
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.margins: 12
                symbol: "minimize"
                color: "#F1F3F6"
                text: qsTr("Back to the window (Esc)")
                onClicked: large.close()
            }
        }
    }

    // Only the call, while Android makes the window small.
    Rectangle {
        anchors.fill: parent
        z: 50
        visible: window.small && !!Phone.active
        color: "#000000"
        Loader {
            anchors.fill: parent
            active: parent.visible
            sourceComponent: CallTile { key: Phone.main || "me/camera"; radius: 0; small: true }
        }
    }

    // One picture in a small window that stays in front, where the desktop
    // lets it.
    Window {
        id: apart
        visible: Phone.apart !== ""
        width: 400
        height: 225
        minimumWidth: 200
        minimumHeight: 112
        color: "#000000"
        title: "Ferrix – " + (tile.person.nick || "")
        flags: Qt.Window | Qt.WindowStaysOnTopHint
        onClosing: Phone.apart = ""
        CallTile {
            id: tile
            anchors.fill: parent
            key: Phone.apart || "me/camera"
            radius: 0
            apart: true
            DragHandler { target: null; onActiveChanged: if (active) apart.startSystemMove() }
        }
    }

    Toast {
        id: toast
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 96 + window.coveredBottom + (phoneBar.visible ? phoneBar.height : 0)
        z: 10
    }

    NetworkDialog { id: networkDialog }
    LinkDialog { id: linkDialog; onNetworkWanted: place => networkDialog.beginAt(place) }
    SetupDialog { id: setupDialog; onFinished: if (!Ferrix.overview.networks) networkDialog.begin(null) }
    JoinDialog { id: joinDialog; onLinkRequested: link => window.follow(link); onCameraRequested: cameraDialog.begin("") }
    CameraDialog { id: cameraDialog; onScanned: text => window.follow(text) }
    InviteDialog { id: inviteDialog }
    GalleryDialog {
        id: galleryDialog
        onPictureRequested: (link, name) => pictureDialog.begin(link, name)
        onVideoRequested: (link, name) => videoDialog.begin(link, name)
        onJumpRequested: id => conversation.jump(id)
    }
    CertificateDialog { id: certificateDialog }
    SecurityDialog { id: securityDialog }
    DiagnosisDialog { id: diagnosisDialog }
    ForwardDialog { id: forwardDialog; onTold: text => toast.show(text) }
    SettingsDialog { id: settingsDialog; onPassphraseRequested: goal => passphraseDialog.begin(goal); onDataRequested: dataDialog.begin() }
    PassphraseDialog { id: passphraseDialog }
    DataDialog { id: dataDialog; onNetworksWanted: networksDialog.begin() }
    NetworksDialog { id: networksDialog }
    RestoreDialog { id: restoreDialog }
    AccountDialog { id: accountDialog }
    AwayDialog { id: awayDialog }
    CallPreview { id: callPreview }
    CallInviteDialog { id: callInvite }
    SurfaceDialog { id: surfaceDialog }
    Dialog {
        id: callDevices
        title: qsTr("Microphone, camera and loudspeakers")
        CallDevices {}
    }
    Connections {
        target: Phone
        function onPreviewWanted(target) { callPreview.begin(target); }
    }
    ChannelDialog { id: channelDialog }
    ChannelsDialog { id: channelsDialog }
    EncryptionDialog { id: encryptionDialog; onDevicesRequested: accountDialog.begin() }
    HelpDialog { id: helpDialog; onKeysRequested: { close(); keysDialog.open(); } }
    KeysDialog { id: keysDialog }
    FolderDialog { id: folderDialog }
    IgnoredDialog { id: ignoredDialog }
    ModerationDialog { id: moderationDialog }
    ProfileDialog { id: profileDialog }
    PictureDialog { id: pictureDialog }
    StaffDialog {
        id: staffDialog
        onDone: {
            toast.show(qsTr("Done."));
            staffPage.load();
        }
    }
    VideoDialog { id: videoDialog }
    PersonDialog {
        id: personDialog
        onModerationRequested: (what, nick, member) => moderationDialog.begin(what, nick, member)
        onEditRequested: profileDialog.begin()
        onKeyRequested: account => encryptionDialog.begin(account)
    }
    Connections {
        target: Ferrix
        function onPersonWanted(nick, member) { personDialog.begin(nick, member); }
    }
    Switcher {
        id: switcher
        actions: [
            { name: qsTr("Add a network"), keys: Shortcuts.shown("add-network"), run: () => networkDialog.begin(null) },
            { name: qsTr("Join or write to somebody"), keys: Shortcuts.shown("join"), run: () => joinDialog.begin() },
            { name: qsTr("Pictures and files"), keys: "", run: () => { if (Ferrix.current.kind !== "server") galleryDialog.begin(); } },
            { name: qsTr("Invitation with a QR code"), keys: "", run: () => { if (Ferrix.current.kind === "channel") inviteDialog.begin(); } },
            { name: qsTr("Open an invitation"), keys: "", run: () => joinDialog.begin() },
            { name: qsTr("Find channels"), keys: "", run: () => channelsDialog.begin("") },
            { name: qsTr("Channel settings"), keys: "", run: () => { if (Ferrix.current.kind === "channel") channelDialog.begin("settings"); } },
            { name: qsTr("Message encryption"), keys: "", run: () => { if (Ferrix.current.kind !== "server") encryptionDialog.begin(""); } },
            { name: qsTr("Call"), keys: "", run: () => { if (!Phone.active) Phone.begin(false); } },
            { name: qsTr("Call with video"), keys: "", run: () => { if (!Phone.active) Phone.begin(true); } },
            { name: qsTr("My profile"), keys: "", run: () => profileDialog.begin() },
            { name: qsTr("Account and devices"), keys: "", run: () => accountDialog.begin() },
            { name: qsTr("Away"), keys: "", run: () => awayDialog.begin() },
            { name: qsTr("Ignored people"), keys: "", run: () => ignoredDialog.begin() },
            { name: qsTr("Keys and commands"), keys: Shortcuts.shown("help"), run: () => helpDialog.open() },
            { name: qsTr("Choose your own keys"), keys: "", run: () => keysDialog.open() },
            { name: qsTr("Edit network"), keys: "", run: () => networkDialog.begin(Ferrix.network) },
            { name: qsTr("Connect again"), keys: "", run: () => Ferrix.ask("connect", { id: Ferrix.network.id }) },
            { name: qsTr("Disconnect"), keys: "", run: () => Ferrix.ask("disconnect", { id: Ferrix.network.id }) },
            { name: qsTr("Search everywhere"), keys: Shortcuts.shown("find-everywhere"), run: () => window.begin("everywhere") },
            { name: qsTr("Search here"), keys: Shortcuts.shown("find"), run: () => window.begin("here") },
            { name: qsTr("Inbox"), keys: Shortcuts.shown("inbox"), run: () => { window.side = "inbox"; } },
            { name: qsTr("Favorite or not"), keys: "", run: () => window.arrangeCurrent(now => ({ favorite: !now.favorite })) },
            { name: qsTr("Silence or not"), keys: "", run: () => window.arrangeCurrent(now => ({ mute: now.muted ? 0 : -1 })) },
            { name: qsTr("Into the archive, or back"), keys: "", run: () => window.arrangeCurrent(now => ({ archived: !now.archived })) },
            { name: qsTr("Next unread conversation"), keys: Shortcuts.shown("next-unread"), run: () => Ferrix.ask("step", { by: 1, unread: true }) },
            { name: qsTr("Close conversation"), keys: Shortcuts.shown("close"), run: () => window.closeCurrent() },
            { name: qsTr("Members"), keys: "", run: () => window.toggleSide("members") },
            { name: qsTr("Security"), keys: "", run: () => securityDialog.open() },
            { name: qsTr("Administration of the server"), keys: "", run: () => window.showStaff() },
            { name: qsTr("Settings"), keys: Shortcuts.shown("settings"), run: () => settingsDialog.open() },
            { name: qsTr("Show or hide the list of conversations"), keys: Shortcuts.shown("list"), run: () => window.toggleList() },
            { name: qsTr("The first steps once more"), keys: "", run: () => setupDialog.begin() },
            { name: qsTr("Lock Ferrix"), keys: Shortcuts.shown("lock"), run: () => window.lock() },
            { name: qsTr("My data on this device"), keys: "", run: () => dataDialog.begin() },
            { name: qsTr("Dark theme"), keys: "", run: () => Ferrix.change({ interface: { theme: "dark" } }) },
            { name: qsTr("Light theme"), keys: "", run: () => Ferrix.change({ interface: { theme: "light" } }) }
        ]
    }

    function showStaff() {
        conversation.saveDraft();
        showsList = false;
        if (narrow)
            side = "";
        staff = true;
    }

    /// One step back, as the button or the gesture of a phone means it. False
    /// if there is nothing to go back to.
    function goBack() {
        if (!narrow || !ready)
            return false;
        if (side !== "") {
            side = "";
        } else if (staff) {
            staff = false;
            showsList = true;
        } else if (!showsList) {
            conversation.saveDraft();
            showsList = true;
            tab = "chats";
        } else if (tab !== "chats" && phone) {
            tab = "chats";
        } else {
            return false;
        }
        return true;
    }

    function closeCurrent() {
        if (Ferrix.current.kind !== "server")
            Ferrix.ask("close", { id: Ferrix.current.id });
    }

    function toggleList() {
        if (!narrow)
            Ferrix.change({ interface: { show_list: Ferrix.settings.interface.show_list === false } });
    }
    function arrangeCurrent(what) {
        const now = Ferrix.everywhere().find(c => c.id === Ferrix.current.id);
        if (now && now.kind !== "server")
            Ferrix.arrange(now.id, what(now));
    }

    component Key: Shortcut {
        /// One of those in `Shortcuts`.
        property string action
        sequences: action ? Shortcuts.now[action] : []
        enabled: window.ready && Ferrix.dialogs === 0
        context: Qt.ApplicationShortcut
    }
    Key { action: "switch"; onActivated: switcher.begin(false) }
    Key { action: "actions"; onActivated: switcher.begin(true) }
    Key { action: "find"; onActivated: window.begin("here") }
    Key { action: "find-everywhere"; onActivated: window.begin("everywhere") }
    Key { action: "list"; onActivated: window.toggleList() }
    Key { action: "inbox"; onActivated: window.toggleSide("inbox") }
    Key { action: "join"; onActivated: joinDialog.begin() }
    Key { action: "close"; onActivated: window.closeCurrent() }
    Key { action: "help"; onActivated: helpDialog.open() }
    Key { action: "settings"; onActivated: settingsDialog.open() }
    Key { action: "lock"; enabled: Ferrix.overview.stage === "ready"; onActivated: window.lock() }
    Key { action: "add-network"; enabled: Ferrix.overview.stage === "ready" && Ferrix.dialogs === 0; onActivated: networkDialog.begin(null) }
    Key { action: "next"; onActivated: Ferrix.ask("step", { by: 1, unread: false }) }
    Key { action: "previous"; onActivated: Ferrix.ask("step", { by: -1, unread: false }) }
    Key { action: "next-unread"; onActivated: Ferrix.ask("step", { by: 1, unread: true }) }
    Key { action: "previous-unread"; onActivated: Ferrix.ask("step", { by: -1, unread: true }) }
    Key { action: "microphone"; enabled: !!Phone.active; onActivated: Phone.toggleAudio() }
    Key { action: "camera"; enabled: !!Phone.active; onActivated: Phone.toggleVideo() }
    Key { action: "hand"; enabled: !!Phone.active && Phone.active.group; onActivated: Phone.toggleHand() }
    Key { sequences: ["PgUp"]; onActivated: conversation.scroll(-1) }
    Key { sequences: ["PgDown"]; onActivated: conversation.scroll(1) }
    Key {
        sequences: ["Esc"]
        enabled: window.ready && Ferrix.dialogs === 0 && (window.side === "search" || window.side === "inbox")
        onActivated: {
            window.side = window.roomy ? "members" : "";
            conversation.focusInput();
        }
    }
}
