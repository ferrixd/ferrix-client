import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// One message, in any of the three layouts. With the keyboard, the arrows go
// from one to the next, and Tab goes to what can be done with it.
FocusScope {
    id: row

    required property string json
    required property int index
    readonly property var message: JSON.parse(json)
    readonly property bool event: message.kind === "event"
    readonly property bool speaks: message.kind === "text" || message.kind === "notice" || message.kind === "call"
    readonly property bool newDay: !message.previous || new Date(message.previous).toDateString() !== new Date(message.time).toDateString()
    readonly property bool starts: message.starts || newDay
    readonly property bool failed: ["failed", "unknown", "unsealed"].includes(message.state)
    /// Encrypted, but it cannot be read.
    readonly property string closed: Ferrix.sealedText(message.seal)
    readonly property bool plain: !message.seal && (speaks || message.kind === "action") && !["sending", "queued", "unsealed"].includes(message.state) && !!Ferrix.current.secrecy && Ferrix.current.secrecy.on
    readonly property bool canReact: !!message.msgid && Ferrix.current.canReact === true
    /// The own ones, and as an operator all of the channel.
    readonly property bool canRedact: !!message.msgid && Ferrix.current.canRedact === true && (message.own || Ferrix.current.operator === true)
    /// Shortly after somebody has jumped here.
    property bool marked: false
    /// A menu of this message is open. It has the focus then.
    property bool busy: false

    readonly property int gutter: Theme.modern ? 62 : Theme.classic ? 12 : 64

    /// What the person is called here.
    readonly property string name: message.profile && message.profile["display-name"] || message.nick

    /// How the HTML of `markdown.rs` looks.
    readonly property string style: "<style>a { color: " + Theme.secondary + "; } p, ul, ol, pre, blockquote, h3, h4, h5 { margin-top: 6px; margin-bottom: 0; } .first { margin-top: 0; } "
        + "code, pre { font-family: monospace; background-color: " + Theme.raised + "; } .plain { background-color: transparent; } .mark { background-color: #ffe066; color: #101216; } "
        + ".emoji { font-family: '" + Theme.emoji + "'; font-size: " + Math.round(Theme.fontSize * 1.15) + "px; } .large { font-size: " + Math.round(Theme.fontSize * 2.1) + "px; } "
        + ".bar { color: " + Theme.secondary + "; } .quote { color: " + Theme.muted + "; padding-left: 8px; } .note { color: " + Theme.muted + "; } th { font-weight: bold; } "
        + ".cc { color: " + Theme.muted + "; } .cs { color: " + Theme.ok + "; } .cn { color: " + Theme.warning + "; } .cw { color: " + Theme.secondary + "; }</style>"

    /// A finger has rested on it.
    signal held
    signal replyRequested
    signal quoteRequested
    signal forwardRequested
    signal editRequested
    signal pictureRequested(string link, string name)
    signal videoRequested(string link, string name)
    signal redactRequested
    /// Somebody's key is to be looked at.
    signal keyRequested(string account)
    signal jumpRequested(int id)
    /// To another message; 0 is back to the input.
    signal stepRequested(int by)

    Keys.onUpPressed: stepRequested(-1)
    Keys.onDownPressed: stepRequested(1)
    Keys.onEscapePressed: stepRequested(0)

    width: ListView.view ? ListView.view.width : 0
    height: column.height
    Accessible.role: Accessible.ListItem
    Accessible.name: event ? eventText(message) : qsTr("%1 at %2: %3").arg(row.name).arg(Ferrix.time(message.time)).arg(closed || message.text)

    function eventText(message) {
        const nick = message.nick;
        const text = message.text;
        switch (message.event) {
        case "join": return qsTr("%1 joined").arg(nick);
        case "part": return text ? qsTr("%1 left: %2").arg(nick).arg(text) : qsTr("%1 left").arg(nick);
        case "quit": return text ? qsTr("%1 went offline: %2").arg(nick).arg(text) : qsTr("%1 went offline").arg(nick);
        case "kick": return qsTr("%1 removed %2").arg(nick).arg(text);
        case "nick": return qsTr("%1 is now called %2").arg(nick).arg(text);
        case "topic": return text ? qsTr("%1 changed the topic to: %2").arg(nick).arg(text) : qsTr("%1 removed the topic").arg(nick);
        case "mode": return qsTr("%1 changed the modes: %2").arg(nick).arg(text);
        case "rename": return qsTr("%1 renamed the channel to %2").arg(nick).arg(text);
        case "invite": return qsTr("%1 invited %2").arg(nick).arg(text);
        case "wallops": return qsTr("%1 to everybody: %2").arg(nick).arg(text);
        default: return text;
        }
    }

    /// Makes it a bookmark, with a reminder at a time if there is one.
    function keep(remind) {
        Ferrix.bookmark(Ferrix.current.id, message.id, true, remind);
    }
    /// So many days from today on, in the morning.
    function morning(days) {
        const date = new Date();
        date.setDate(date.getDate() + days);
        date.setHours(9, 0, 0, 0);
        return date.getTime();
    }

    HoverHandler { id: hover }
    TapHandler {
        enabled: Ferrix.touch && !row.event
        // Otherwise the text in the row would keep it.
        grabPermissions: PointerHandler.CanTakeOverFromAnything | PointerHandler.ApprovesTakeOverByAnything
        onLongPressed: row.held()
    }
    Rectangle {
        visible: row.activeFocus
        anchors.fill: parent
        anchors.leftMargin: 4
        anchors.rightMargin: 4
        radius: 6
        color: "transparent"
        border.width: 2
        border.color: Theme.secondary
    }

    Column {
        id: column
        width: parent.width

        // --- a new day, or where the unread messages start ---
        Loader {
            active: row.newDay || row.message.firstUnread === true
            visible: active
            width: parent.width
            sourceComponent: Item {
                height: 34
                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    x: 16
                    width: parent.width - 32
                    height: 1
                    color: row.message.firstUnread ? Theme.primary : Theme.border
                }
                Rectangle {
                    anchors.centerIn: parent
                    width: separator.implicitWidth + 20
                    height: separator.implicitHeight + 4
                    color: Theme.surface
                    Text {
                        id: separator
                        anchors.centerIn: parent
                        text: [row.newDay ? Ferrix.day(row.message.time) : "", row.message.firstUnread ? qsTr("New") : ""].filter(t => t).join(" · ")
                        color: row.message.firstUnread ? Theme.primary : Theme.muted
                        font.pixelSize: Theme.small
                        font.weight: Font.DemiBold
                    }
                }
            }
        }

        Rectangle {
            id: area
            width: parent.width
            height: content.height + (Theme.modern ? (row.starts && row.speaks ? 12 : 4) : 3)
            color: row.marked ? Theme.tint(Theme.secondary, 0.2) : row.message.mentions ? Theme.tint(Theme.primary, 0.1) : hover.hovered && !Ferrix.touch && !row.event ? Theme.tint(Theme.text, 0.035) : "transparent"
            Behavior on color { ColorAnimation { duration: Theme.duration } }

            Rectangle {
                visible: row.message.mentions
                width: 3
                height: parent.height
                color: Theme.primary
            }

            // --- what is left of the text ---
            Loader {
                active: Theme.modern && row.starts && row.speaks
                visible: active
                x: 14
                y: 9
                sourceComponent: Avatar {
                    width: 36
                    name: row.name
                    colorIndex: row.message.color
                    accent: row.message.profile && row.message.profile.color || ""
                    picture: row.message.profile && row.message.profile.avatar || ""
                    TapHandler { onTapped: Ferrix.personWanted(row.message.nick, Ferrix.memberOf(row.message.nick)) }
                    HoverHandler { cursorShape: Qt.PointingHandCursor }
                }
            }
            Text {
                visible: !Theme.classic && (Theme.modern ? ((!row.starts || !row.speaks) && hover.hovered) || row.event : true)
                anchors.right: content.left
                anchors.rightMargin: 10
                y: content.y + (Theme.fontSize - Theme.small)
                text: Ferrix.time(row.message.time)
                color: Theme.muted
                font.pixelSize: Theme.small - 1
            }

            // --- whether the server could read it ---
            Loader {
                active: (!!row.message.seal || row.plain) && !row.failed
                visible: active
                anchors.right: parent.right
                anchors.rightMargin: 3
                y: content.y + 4
                sourceComponent: Icon {
                    size: 12
                    name: row.plain ? "unlock" : row.message.seal === "verified" ? "shield" : row.message.seal === "changed" ? "warning" : "lock"
                    color: row.plain || row.message.seal === "changed" ? Theme.warning : row.message.seal === "verified" ? Theme.ok : Theme.muted
                    Accessible.role: Accessible.StaticText
                    Accessible.name: row.plain ? qsTr("Not encrypted: the server can read this") : row.message.seal === "verified" ? qsTr("Encrypted, key compared") : row.message.seal === "changed" ? qsTr("Encrypted, but with another key or account than before") : qsTr("Encrypted")
                    HoverHandler { id: markHover; margin: 4 }
                    ToolTip.visible: markHover.hovered
                    ToolTip.text: Accessible.name
                }
            }

            ColumnLayout {
                id: content
                x: row.gutter
                y: Theme.modern && row.starts && row.speaks ? 8 : 2
                width: parent.width - x - 16
                spacing: 2

                // --- the message it answers ---
                Loader {
                    active: !!row.message.reply
                    visible: active
                    Layout.maximumWidth: content.width
                    sourceComponent: Pressable {
                        implicitHeight: quote.implicitHeight + 4
                        implicitWidth: quote.implicitWidth + 30
                        enabled: !!row.message.reply && row.message.reply.id !== undefined
                        Accessible.name: quote.text
                        onClicked: row.jumpRequested(row.message.reply.id)
                        contentItem: Item {
                            Icon { name: "reply"; size: 13; color: Theme.muted; anchors.verticalCenter: parent.verticalCenter }
                            Label {
                                id: quote
                                x: 20
                                width: parent.width - x
                                anchors.verticalCenter: parent.verticalCenter
                                text: !row.message.reply ? "" : row.message.reply.nick ? row.message.reply.nick + ": " + row.message.reply.text : qsTr("Answer to a message that is not here")
                                color: Theme.muted
                                font.pixelSize: Theme.small
                                elide: Text.ElideRight
                                wrapMode: Text.NoWrap
                                maximumLineCount: 1
                            }
                        }
                    }
                }

                // --- name and time ---
                Loader {
                    active: !Theme.classic && row.starts && row.speaks
                    visible: active
                    sourceComponent: RowLayout {
                        spacing: 8
                        Label {
                            text: row.name
                            color: Theme.nameColor(row.message.color)
                            font.weight: Font.Bold
                            TapHandler { onTapped: Ferrix.personWanted(row.message.nick, Ferrix.memberOf(row.message.nick)) }
                            HoverHandler { id: nameHover; cursorShape: Qt.PointingHandCursor }
                            font.underline: nameHover.hovered
                        }
                        Label {
                            // Anybody can choose any display name.
                            visible: row.name !== row.message.nick
                            text: row.message.nick
                            color: Theme.muted
                            font.pixelSize: Theme.small
                        }
                        Label {
                            visible: row.message.aside
                            text: qsTr("only for you")
                            color: Theme.warning
                            font.pixelSize: Theme.small
                        }
                        Label {
                            visible: row.message.bot || row.message.kind === "notice"
                            text: row.message.bot ? qsTr("Bot") : qsTr("Notice")
                            color: Theme.muted
                            font.pixelSize: Theme.small - 1
                            leftPadding: 5
                            rightPadding: 5
                            Rectangle { anchors.fill: parent; z: -1; radius: 4; color: Theme.raised }
                        }
                        Label {
                            visible: Theme.modern
                            text: Ferrix.time(row.message.time)
                            color: Theme.muted
                            font.pixelSize: Theme.small
                        }
                    }
                }

                // --- the text ---
                TextEdit {
                    id: body
                    // The address of an encrypted file alone says nothing.
                    visible: row.message.event !== "work" && !(row.message.files.length === 1 && row.message.files[0].encrypted && row.message.text.trim() === row.message.files[0].link)
                    Layout.fillWidth: true
                    readOnly: true
                    // A finger scrolls, and holds to see what can be done.
                    selectByMouse: !Ferrix.touch
                    // With the focus here, the shortcuts of the window would
                    // not work, and typing would go nowhere.
                    activeFocusOnPress: false
                    persistentSelection: true
                    onSelectedTextChanged: {
                        if (selectedText !== "" && Ferrix.selected !== body) {
                            if (Ferrix.selected)
                                Ferrix.selected.deselect();
                            Ferrix.selected = body;
                        }
                    }
                    textFormat: TextEdit.RichText
                    wrapMode: TextEdit.Wrap
                    font.pixelSize: row.event && !Theme.classic ? Theme.small : Theme.fontSize
                    font.family: Theme.classic ? "monospace" : Qt.application.font.family
                    color: row.event || row.closed || ["sending", "queued", "unknown"].includes(row.message.state) ? Theme.muted : Theme.text
                    selectionColor: Theme.secondary
                    selectedTextColor: Theme.background
                    // The HTML comes from Ferrix: everything from outside in
                    // it is escaped, and only http(s) addresses are links.
                    text: row.style + row.prefix() + (row.event && row.message.event !== "info" ? Ferrix.escaped(row.eventText(row.message)) : row.closed ? "<i>" + Ferrix.escaped(row.closed) + "</i>" : row.message.html)
                    onLinkActivated: link => Qt.openUrlExternally(link)
                    ToolTip.visible: hoveredLink !== ""
                    ToolTip.delay: 400
                    ToolTip.text: hoveredLink
                    HoverHandler {
                        enabled: body.hoveredLink !== ""
                        cursorShape: Qt.PointingHandCursor
                    }
                }

                // --- files ---
                Repeater {
                    model: row.message.files
                    FileView { onPictureRequested: (link, name) => row.pictureRequested(link, name); onVideoRequested: (link, name) => row.videoRequested(link, name) }
                }

                // --- what the server found out about a link ---
                Loader {
                    active: !!row.message.preview
                    visible: active
                    Layout.fillWidth: true
                    Layout.maximumWidth: 520
                    sourceComponent: Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: linked.implicitHeight + 18
                        radius: 8
                        color: Theme.raised
                        ColumnLayout {
                            id: linked
                            x: 12
                            y: 9
                            width: parent.width - 24
                            spacing: 2
                            FileView {
                                // Only from one's own server, whatever the settings say.
                                readonly property string image: row.message.preview && row.message.preview.image || ""
                                readonly property string address: Ferrix.network && Ferrix.network.files && Ferrix.origin(Ferrix.network.files) === Ferrix.origin(image) ? image : ""
                                modelData: ({ kind: "image", link: address, address: address, encrypted: false, name: "" })
                                visible: shown
                                onPictureRequested: (link, name) => row.pictureRequested(link, name)
                                onVideoRequested: (link, name) => row.videoRequested(link, name)
                            }
                            Label { Layout.fillWidth: true; text: row.message.preview ? row.message.preview.title : ""; font.weight: Font.DemiBold; maximumLineCount: 2; elide: Text.ElideRight }
                            Label { visible: text !== ""; Layout.fillWidth: true; text: row.message.preview ? row.message.preview.snippet : ""; color: Theme.muted; font.pixelSize: Theme.small; maximumLineCount: 3; elide: Text.ElideRight }
                        }
                    }
                }

                // --- what became of it ---
                Loader {
                    active: row.failed || ["sending", "queued", "sent"].includes(row.message.state)
                    visible: active
                    sourceComponent: RowLayout {
                        spacing: 8
                        Icon {
                            name: row.failed ? "warning" : row.message.state === "sent" ? "check" : "clock"
                            size: 14
                            color: row.failed ? Theme.error : Theme.muted
                        }
                        Label {
                            Layout.maximumWidth: content.width - 30
                            text: {
                                switch (row.message.state) {
                                case "sending": return qsTr("Sending…");
                                case "queued": return Ferrix.network && Ferrix.network.phase === "online" ? qsTr("Waits until you are in the channel again") : qsTr("Waits for the connection");
                                case "sent": return qsTr("Sent; this server does not confirm messages");
                                case "unsealed": return Ferrix.unsealed(row.message.code, row.message.reason);
                                case "unknown": return qsTr("The connection was lost. It is not known whether this arrived.");
                                default: return qsTr("Not sent: %1").arg(row.message.reason);
                                }
                            }
                            color: row.failed ? Theme.error : Theme.muted
                            font.pixelSize: Theme.small
                        }
                    }
                }
                Loader {
                    active: row.failed || row.message.state === "queued"
                    visible: active
                    Layout.leftMargin: 22
                    Layout.fillWidth: true
                    sourceComponent: Flow {
                        spacing: 14
                        Repeater {
                            model: [...(row.message.code === "changed" ? [{ name: qsTr("Compare keys"), ask: "key" }] : []), ...(row.failed ? [{ name: qsTr("Send again"), ask: "retry" }] : []), { name: qsTr("Edit"), ask: "edit" }, { name: qsTr("Discard"), ask: "discard" }]
                            Pressable {
                                id: choice
                                required property var modelData
                                text: modelData.name
                                Accessible.name: text
                                contentItem: Text {
                                    text: choice.text
                                    color: Theme.secondary
                                    font.pixelSize: Theme.small
                                    font.weight: Font.DemiBold
                                    font.underline: choice.hovered || choice.visualFocus
                                }
                                onClicked: modelData.ask === "key" ? row.keyRequested(row.message.reason) : modelData.ask === "edit" ? row.editRequested() : Ferrix.ask(modelData.ask, { message: row.message.id })
                            }
                        }
                    }
                }

                // --- what the person wants to find again ---
                Loader {
                    active: !!row.message.bookmark
                    visible: active
                    sourceComponent: RowLayout {
                        spacing: 6
                        Icon { name: row.message.bookmark && row.message.bookmark.remind ? "clock" : "bookmark"; size: 13; color: Theme.secondary }
                        Label {
                            text: row.message.bookmark && row.message.bookmark.remind ? qsTr("Reminder: %1").arg(Ferrix.dayTime(row.message.bookmark.remind)) : qsTr("Bookmark")
                            color: Theme.muted
                            font.pixelSize: Theme.small
                        }
                    }
                }

                // --- what a bot does because of it ---
                Repeater {
                    model: row.message.work
                    WorkView { Layout.fillWidth: true }
                }

                // --- reactions ---
                Loader {
                    active: row.message.reactions.length > 0
                    visible: active
                    Layout.fillWidth: true
                    sourceComponent: Flow {
                        spacing: 6
                        Repeater {
                            model: row.message.reactions
                            Pressable {
                                id: reaction
                                required property var modelData
                                enabled: row.canReact
                                Accessible.name: modelData.emoji + " " + modelData.nicks.join(", ")
                                ToolTip.visible: hovered
                                ToolTip.text: modelData.nicks.join(", ")
                                onClicked: Ferrix.ask("react", { msgid: row.message.msgid, emoji: modelData.emoji, on: !modelData.own })
                                background: Rectangle {
                                    radius: height / 2
                                    color: reaction.modelData.own ? Theme.tint(Theme.secondary, 0.25) : Theme.raised
                                    border.width: reaction.modelData.own || reaction.visualFocus ? 1 : 0
                                    border.color: Theme.secondary
                                }
                                padding: 3
                                leftPadding: 8
                                rightPadding: 8
                                contentItem: Row {
                                    spacing: 5
                                    Text {
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: reaction.modelData.emoji
                                        textFormat: Text.PlainText
                                        color: Theme.text
                                        font.family: Theme.emoji
                                        font.pixelSize: Theme.small
                                    }
                                    Text {
                                        text: reaction.modelData.count
                                        color: Theme.text
                                        font.pixelSize: Theme.small
                                        font.weight: Font.DemiBold
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // --- what can be done with it ---
            // Only made when it is needed: the menus in it take longer than everything else here.
            Loader {
                active: !Ferrix.touch && (hover.hovered || row.activeFocus || row.busy) && !row.event
                visible: active
                anchors.right: parent.right
                anchors.rightMargin: 14
                y: -12
                z: 2
                sourceComponent: Rectangle {
                    width: tools.width + 6
                    height: tools.height + 4
                    radius: 9
                    color: Theme.raised
                    border.color: Theme.border
                    TextEdit { id: clipboard; visible: false; textFormat: TextEdit.PlainText }
                    Row {
                        id: tools
                        anchors.centerIn: parent
                        IconButton {
                            visible: row.canReact
                            symbol: "smile"
                            size: 17
                            text: qsTr("React")
                            onClicked: emojis.open()
                            EmojiMenu {
                                id: emojis
                                onAboutToShow: row.busy = true
                                onClosed: row.busy = false
                                y: (parent ? parent.height : 0) + 4
                                x: (parent ? parent.width : 0) - width
                                onChosen: emoji => Ferrix.ask("react", { msgid: row.message.msgid, emoji: emoji, on: true })
                            }
                        }
                        IconButton {
                            visible: !!row.message.msgid && Ferrix.current.canWrite === true
                            symbol: "reply"
                            size: 17
                            text: qsTr("Answer")
                            onClicked: row.replyRequested()
                        }
                        IconButton {
                            visible: row.message.canBookmark
                            symbol: "bookmark"
                            size: 17
                            color: row.message.bookmark ? Theme.secondary : Theme.muted
                            text: qsTr("Bookmark and reminder")
                            onClicked: keeping.popup()
                            ActionMenu {
                                id: keeping
                                onAboutToShow: row.busy = true
                                onClosed: row.busy = false
                                ActionItem {
                                    text: row.message.bookmark ? qsTr("Remove the bookmark") : qsTr("Bookmark")
                                    onTriggered: row.message.bookmark ? Ferrix.bookmark(Ferrix.current.id, row.message.id, false, null) : row.keep(null)
                                }
                                MenuSeparator {}
                                ActionItem { text: qsTr("Remind me in 20 minutes"); onTriggered: row.keep(Date.now() + 20 * 60000) }
                                ActionItem { text: qsTr("Remind me in an hour"); onTriggered: row.keep(Date.now() + 3600000) }
                                ActionItem { text: qsTr("Remind me in three hours"); onTriggered: row.keep(Date.now() + 3 * 3600000) }
                                ActionItem { text: qsTr("Remind me tomorrow at 9"); onTriggered: row.keep(row.morning(1)) }
                                ActionItem { text: qsTr("Remind me in a week at 9"); onTriggered: row.keep(row.morning(7)) }
                                ActionItem {
                                    visible: !!row.message.bookmark && !!row.message.bookmark.remind
                                    height: visible ? implicitHeight : 0
                                    text: qsTr("No reminder")
                                    onTriggered: row.keep(null)
                                }
                            }
                        }
                        IconButton {
                            symbol: "copy"
                            size: 17
                            text: qsTr("Copy")
                            onClicked: {
                                clipboard.text = row.message.text;
                                clipboard.selectAll();
                                clipboard.copy();
                                clipboard.clear();
                            }
                        }
                        IconButton {
                            visible: !!row.message.text
                            symbol: "forward"
                            size: 17
                            text: qsTr("Quote or forward")
                            onClicked: passing.popup()
                            ActionMenu {
                                id: passing
                                onAboutToShow: row.busy = true
                                onClosed: row.busy = false
                                ActionItem { text: qsTr("Quote"); enabled: Ferrix.current.canWrite === true || Ferrix.current.canQueue === true; onTriggered: row.quoteRequested() }
                                ActionItem { text: qsTr("Forward…"); onTriggered: row.forwardRequested() }
                            }
                        }
                        IconButton {
                            visible: row.canRedact
                            symbol: "trash"
                            size: 17
                            text: qsTr("Delete")
                            onClicked: row.redactRequested()
                        }
                    }
                }
            }
        }
    }

    /// What stands before the text in the same line.
    function prefix() {
        const nick = "<font color=\"" + Theme.nameColor(message.color) + "\">" + Ferrix.escaped(name) + "</font>";
        if (Theme.classic) {
            const time = "<font color=\"" + Theme.muted + "\">[" + Ferrix.time(message.time) + "]</font> ";
            if (event)
                return time + "— ";
            return time + (message.kind === "action" || message.kind === "call" ? "* " + nick + " " : message.kind === "notice" ? "-" + nick + "- " : "&lt;" + nick + "&gt; ");
        }
        return message.kind === "action" ? "<i>* " + nick + "</i> " : "";
    }
}
