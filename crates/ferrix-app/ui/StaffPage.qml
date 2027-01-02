import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "."

// For those who run the server of the network that is shown.
Rectangle {
    id: page

    property bool narrow: false
    readonly property var network: Ferrix.network
    readonly property int id: network ? network.id : 0
    readonly property bool online: !!network && network.phase === "online"
    readonly property bool staff: online && network.staff === true
    property string part: "overview"
    signal backRequested
    signal told(string text)
    signal actionRequested(string what, var about)

    // What the server said, as far as it is on the screen.
    property var counts: ({})
    property var uptime: null
    property string version: ""
    property var servers: []
    property var people: null
    property var bans: ({})
    property var channels: null
    property var account: null
    property string problem: ""
    property bool entering: false
    /// Whether the rights ran out by themselves.
    property bool idle: false

    /// Of each network since the start: how many people, and what happened.
    property var samples: ({})
    property var events: ({})
    readonly property var happened: events[id] || []
    /// Networks that send their events now.
    property var watched: ({})
    readonly property var topics: [
        { topic: "ban", name: qsTr("Bans") }, { topic: "kill", name: qsTr("Disconnected by operators") },
        { topic: "oper", name: qsTr("Operators") }, { topic: "override", name: qsTr("Rights used in channels") },
        { topic: "account", name: qsTr("Accounts") }, { topic: "flood", name: qsTr("Floods") },
        { topic: "link", name: qsTr("Links between servers") }, { topic: "connect", name: qsTr("Coming and going") },
        { topic: "plugin", name: qsTr("Plugins") }
    ]
    property var wanted: ["ban", "kill", "oper", "override", "account", "flood", "link"]

    color: Theme.background

    readonly property var parts: [
        { part: "overview", name: qsTr("Overview") },
        { part: "people", name: qsTr("People") },
        { part: "bans", name: qsTr("Bans") },
        { part: "accounts", name: qsTr("Accounts") },
        { part: "channels", name: qsTr("Channels") },
        { part: "server", name: qsTr("Server") },
        { part: "events", name: qsTr("Events") }
    ]

    function ask(what, details) {
        Ferrix.question(Object.assign({ ask: "staff", staff: what }, details));
    }
    function load() {
        if (!visible || !staff)
            return;
        if (!watched[id]) {
            watched[id] = true;
            watch();
        }
        switch (part) {
        case "overview":
        case "server": ask("overview", { all: true }); break;
        case "people": ask("users", { text: who.text }); break;
        case "bans": ask("bans"); break;
        case "channels": Ferrix.question({ ask: "channels", text: place.text.trim() }); break;
        case "accounts": if (account) ask("account", { name: account.name }); break;
        }
    }
    function watch() {
        ask("watch", { topics: wanted });
    }
    function forget() {
        counts = {};
        uptime = null;
        version = "";
        servers = [];
        people = null;
        bans = {};
        channels = null;
        account = null;
        problem = "";
        entering = false;
        password.text = "";
    }
    function enter() {
        if (!go.enabled)
            return;
        problem = "";
        entering = true;
        idle = false;
        ask("enter", { name: name.text, password: password.text });
        password.text = "";
    }
    function topicName(topic) {
        const found = topics.find(t => t.topic === topic);
        return found ? found.name : topic;
    }

    onVisibleChanged: {
        load();
        if (visible && !staff)
            name.input.forceActiveFocus();
    }
    onPartChanged: {
        load();
        const field = { people: who, accounts: lookup, channels: place }[part];
        if (visible && staff && field)
            field.input.forceActiveFocus();
    }
    onIdChanged: { idle = false; forget(); load(); }
    onStaffChanged: {
        forget();
        if (staff)
            load();
        else
            delete watched[id];
    }

    // Only while somebody looks at it.
    Timer {
        interval: 15000
        repeat: true
        running: page.visible && page.staff && page.part === "overview" && Qt.application.state === Qt.ApplicationActive
        onTriggered: page.ask("overview")
    }
    Timer { id: delay; interval: 400; onTriggered: page.load() }

    Connections {
        target: Ferrix
        function onLocked() {
            page.samples = {};
            page.events = {};
            page.watched = {};
            page.forget();
        }
        function onHappened(event) {
            if (event.what !== "answer")
                return;
            if (event.answer === "staff" && event.about === "event") {
                const all = Object.assign({}, page.events);
                all[event.network] = [event].concat(all[event.network] || []).slice(0, 500);
                page.events = all;
                return;
            }
            if (event.network !== page.id)
                return;
            if (event.answer === "channels" && page.part === "channels" && event.text === place.text.trim())
                page.channels = event.channels;
            if (event.answer === "done" && event.about === "staff-entered") {
                page.entering = false;
                page.problem = event.outcome === "done" ? "" : Ferrix.refusal(event);
            }
            if (event.answer === "done" && event.about === "staff-watched" && event.outcome !== "done")
                page.told(Ferrix.refusal(event));
            if (event.answer !== "staff")
                return;
            switch (event.about) {
            case "counts": {
                page.counts = event;
                if (typeof event.users !== "number")
                    break;
                const all = Object.assign({}, page.samples);
                all[page.id] = (all[page.id] || []).concat({ at: Date.now(), count: event.users }).slice(-240);
                page.samples = all;
                break;
            }
            case "uptime": page.uptime = event.seconds; break;
            case "version": page.version = event.version; break;
            case "servers": page.servers = event.servers; break;
            case "users": if (event.text === who.text.trim()) page.people = event; break;
            case "bans": page.bans = Object.assign({}, page.bans, { [event.kind]: event.bans === null ? "refused" : event.bans }); break;
            case "account": page.account = event; break;
            case "idle": page.idle = true; break;
            }
        }
    }

    component Head: Label {
        Layout.fillWidth: true
        font.weight: Font.DemiBold
        Accessible.role: Accessible.Heading
    }
    component Hint: Label {
        Layout.fillWidth: true
        color: Theme.muted
        font.pixelSize: Theme.small
    }
    component Card: Rectangle {
        default property alias content: inner.data
        Layout.fillWidth: true
        implicitHeight: inner.implicitHeight + 28
        radius: 12
        color: Theme.surface
        ColumnLayout { id: inner; x: 14; y: 14; width: parent.width - 28; spacing: 10 }
    }
    component Tile: Rectangle {
        property string name
        property var value
        property string more
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        implicitHeight: tile.implicitHeight + 24
        radius: 12
        color: Theme.surface
        ColumnLayout {
            id: tile
            x: 14
            y: 12
            width: parent.width - 28
            spacing: 2
            Label { text: name; color: Theme.muted; font.pixelSize: Theme.small; Layout.fillWidth: true; elide: Text.ElideRight; wrapMode: Text.NoWrap }
            Label { text: value === null || value === undefined ? "–" : value; font.pixelSize: Theme.title; font.weight: Font.Bold }
            Label { text: more; color: Theme.muted; font.pixelSize: Theme.small; Layout.fillWidth: true; elide: Text.ElideRight; wrapMode: Text.NoWrap }
        }
    }
    component Event: RowLayout {
        property var event
        spacing: 10
        Label { text: event ? Ferrix.dayTime(event.at) : ""; color: Theme.muted; font.pixelSize: Theme.small; Layout.alignment: Qt.AlignTop; wrapMode: Text.NoWrap }
        ColumnLayout {
            spacing: 0
            Label { text: event ? page.topicName(event.topic) : ""; color: Theme.muted; font.pixelSize: Theme.small }
            Label { Layout.fillWidth: true; text: event ? event.text : "" }
        }
    }
    component List: ListView {
        Layout.fillWidth: true
        Layout.fillHeight: true
        clip: true
        spacing: 4
        Accessible.role: Accessible.List
        ScrollBar.vertical: ScrollBar {}
    }
    component Scroll: ScrollView {
        id: scroll
        default property alias content: column.data
        Layout.fillWidth: true
        Layout.fillHeight: true
        contentWidth: availableWidth
        clip: true
        ColumnLayout { id: column; width: scroll.availableWidth - 10; spacing: 12 }
    }

    ActionMenu {
        id: does
        property var user: ({})
        readonly property string address: user.address || user.host || ""
        ActionItem { text: qsTr("Who is this?"); onTriggered: Ferrix.personWanted(does.user.nick, null) }
        ActionItem {
            text: qsTr("Account %1").arg(does.user.account || "")
            visible: !!does.user.account
            height: visible ? implicitHeight : 0
            onTriggered: { page.account = { name: does.user.account, found: false, waits: true }; lookup.text = does.user.account; page.part = "accounts"; }
        }
        MenuSeparator {}
        ActionItem { text: qsTr("Another host…"); enabled: Ferrix.may("chghost"); onTriggered: page.actionRequested("host", { nick: does.user.nick }) }
        ActionItem { text: qsTr("Disconnect…"); enabled: Ferrix.may("kill"); onTriggered: page.actionRequested("kill", { nick: does.user.nick }) }
        ActionItem { text: qsTr("Ban from the server…"); enabled: Ferrix.may("kline"); onTriggered: page.actionRequested("ban", { kind: "kline", mask: "*!*@" + does.address }) }
        ActionItem { text: qsTr("Ban the address…"); enabled: Ferrix.may("dline") && !!does.user.address; onTriggered: page.actionRequested("ban", { kind: "dline", mask: does.user.address }) }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        // Nobody should take this for a conversation.
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: top.implicitHeight + 20
            color: Theme.surface
            Rectangle { width: parent.width; height: 4; color: Theme.warning }
            RowLayout {
                id: top
                x: 14
                y: 12
                width: parent.width - 28
                spacing: 10
                IconButton { visible: page.narrow; symbol: "back"; text: qsTr("Back"); onClicked: page.backRequested() }
                Icon { name: "shield"; color: Theme.warning; size: 22 }
                ColumnLayout {
                    spacing: 0
                    Label { Layout.fillWidth: true; text: qsTr("Administration of %1").arg(page.network ? page.network.name : ""); font.pixelSize: Theme.large; font.weight: Font.Bold; elide: Text.ElideRight; wrapMode: Text.NoWrap; Accessible.role: Accessible.Heading }
                    Hint { visible: page.staff; text: qsTr("You have operator rights. They end after 15 minutes without use."); elide: Text.ElideRight; wrapMode: Text.NoWrap }
                }
                TextButton { visible: page.staff && !page.narrow; text: qsTr("Give rights back"); onClicked: page.ask("leave") }
                IconButton { visible: page.staff && page.narrow; symbol: "lock"; text: qsTr("Give rights back"); onClicked: page.ask("leave") }
                IconButton { visible: !page.narrow; symbol: "close"; text: qsTr("Close"); onClicked: page.backRequested() }
            }
        }
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }

        // --- the way in ---
        ColumnLayout {
            visible: !page.staff
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: 40
            Layout.leftMargin: 20
            Layout.rightMargin: 20
            Layout.maximumWidth: 400
            spacing: 14
            Label { visible: page.idle; Layout.fillWidth: true; color: Theme.warning; text: qsTr("Nobody used the rights for 15 minutes, so Ferrix gave them back.") }
            Label { Layout.fillWidth: true; color: Theme.muted; text: !page.online ? qsTr("There is no connection to the server now.") : qsTr("This is for those who run the server. The name and the password are those of the operator in its configuration, not of your account. Ferrix does not keep the password.") }
            Field { id: name; label: qsTr("Name of the operator"); onAccepted: password.input.forceActiveFocus() }
            Field { id: password; label: qsTr("Operator password"); secret: true; problem: page.problem; onAccepted: page.enter() }
            TextButton {
                id: go
                Layout.alignment: Qt.AlignRight
                kind: "primary"
                enabled: page.online && !page.entering && name.text.trim() !== "" && password.text !== ""
                text: qsTr("Log in")
                onClicked: page.enter()
            }
        }
        Item { visible: !page.staff; Layout.fillHeight: true }

        Flow {
            visible: page.staff
            Layout.fillWidth: true
            Layout.margins: 14
            Layout.bottomMargin: 4
            spacing: 6
            Repeater {
                model: page.parts
                Chip {
                    required property var modelData
                    text: modelData.name
                    checked: page.part === modelData.part
                    onClicked: page.part = modelData.part
                }
            }
        }

        StackLayout {
            visible: page.staff
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.margins: 14
            Layout.topMargin: 8
            currentIndex: page.parts.findIndex(p => p.part === page.part)

            Scroll {
                GridLayout {
                    Layout.fillWidth: true
                    columns: page.width < 620 ? 2 : 4
                    columnSpacing: 10
                    rowSpacing: 10
                    Tile { name: qsTr("People online"); value: page.counts.users; more: page.counts.most_users ? qsTr("highest so far: %1").arg(page.counts.most_users) : "" }
                    Tile { name: qsTr("Channels"); value: page.counts.channels }
                    Tile { name: qsTr("Servers"); value: page.counts.servers; more: typeof page.counts.local === "number" ? qsTr("on this one: %1").arg(page.counts.local) : "" }
                    Tile { name: qsTr("Operators online"); value: page.counts.operators }
                }
                Card {
                    Head { text: qsTr("People online since this was opened") }
                    StaffChart { Layout.fillWidth: true; samples: page.samples[page.id] || [] }
                }
                Card {
                    Head { text: qsTr("Latest events") }
                    Hint { visible: page.happened.length === 0; text: qsTr("Nothing has happened since you logged in.") }
                    Repeater {
                        model: page.happened.slice(0, 5)
                        Event { required property var modelData; event: modelData }
                    }
                }
            }

            ColumnLayout {
                spacing: 10
                Field { id: who; label: qsTr("Name, address, account or server"); onTextChanged: if (page.visible) delay.restart() }
                Hint { text: !page.people ? qsTr("Asking the server…") : page.people.large && !page.people.text ? qsTr("There are %1 people here. Enter a name or a mask to find somebody.").arg(page.people.total) : page.people.total > page.people.users.length ? qsTr("%1 found, the first %2:").arg(page.people.total).arg(page.people.users.length) : qsTr("%1 found").arg(page.people.total) }
                List {
                    model: page.people ? page.people.users : []
                    delegate: Pressable {
                        id: person
                        required property var modelData
                        width: ListView.view.width - 10
                        padding: 10
                        text: modelData.nick
                        Accessible.name: [modelData.nick, modelData.address || modelData.host, modelData.server].join(", ")
                        onClicked: { does.user = modelData; does.popup(); }
                        background: Rectangle { radius: 8; color: person.hovered || person.visualFocus ? Theme.raised : Theme.surface }
                        contentItem: RowLayout {
                            spacing: 10
                            ColumnLayout {
                                spacing: 1
                                RowLayout {
                                    spacing: 8
                                    Label { text: person.modelData.nick; font.weight: Font.DemiBold }
                                    Label { visible: text !== ""; color: Theme.muted; font.pixelSize: Theme.small; text: [person.modelData.operator ? qsTr("Operator of the server") : "", person.modelData.bot ? qsTr("Bot") : "", person.modelData.away ? qsTr("away") : ""].filter(t => t).join(", ") }
                                }
                                Hint { text: [person.modelData.account ? qsTr("Account %1").arg(person.modelData.account) : qsTr("Not logged in"), person.modelData.user + "@" + person.modelData.host, person.modelData.address || "", page.counts.servers > 1 ? person.modelData.server : "", person.modelData.idle !== null ? qsTr("inactive for %1").arg(Ferrix.span(person.modelData.idle)) : ""].filter(t => t).join(" · ") }
                            }
                            Icon { name: "more"; size: 18; color: Theme.muted }
                        }
                    }
                }
            }

            ColumnLayout {
                id: banPart
                spacing: 10
                readonly property var all: [].concat(...["kline", "gline", "dline"].map(kind => Array.isArray(page.bans[kind]) ? page.bans[kind].map(ban => Object.assign({ kind: kind }, ban)) : []))
                RowLayout {
                    Hint { text: Object.values(page.bans).includes("refused") ? qsTr("Your role does not include the list of bans.") : Object.keys(page.bans).length < 3 ? qsTr("Asking the server…") : banPart.all.length === 0 ? qsTr("There are no bans on this server.") : qsTr("Bans: %1").arg(banPart.all.length) }
                    TextButton { text: qsTr("New ban…"); kind: "primary"; enabled: ["kline", "gline", "dline"].some(kind => Ferrix.may(kind)); onClicked: page.actionRequested("ban", { kind: ["kline", "gline", "dline"].find(kind => Ferrix.may(kind)) }) }
                }
                List {
                    model: banPart.all
                    delegate: Rectangle {
                        id: ban
                        required property var modelData
                        width: ListView.view.width - 10
                        height: banned.implicitHeight + 18
                        radius: 8
                        color: Theme.surface
                        RowLayout {
                            id: banned
                            x: 12
                            y: 9
                            width: parent.width - 20
                            spacing: 10
                            ColumnLayout {
                                spacing: 1
                                Label { Layout.fillWidth: true; text: ban.modelData.mask; font.weight: Font.DemiBold; wrapMode: Text.WrapAnywhere }
                                Label { Layout.fillWidth: true; visible: text !== ""; text: ban.modelData.reason }
                                Hint { text: [ban.modelData.kind === "gline" ? qsTr("whole network") : ban.modelData.kind === "dline" ? qsTr("address") : qsTr("this server"), ban.modelData.by ? qsTr("by %1").arg(ban.modelData.by) : "", ban.modelData.ends !== null ? qsTr("ends in %1").arg(Ferrix.span(ban.modelData.ends)) : qsTr("until somebody lifts it")].filter(t => t).join(" · ") }
                            }
                            TextButton { text: qsTr("Lift…"); enabled: Ferrix.may("un" + ban.modelData.kind); onClicked: page.actionRequested("lift", { kind: ban.modelData.kind, mask: ban.modelData.mask }) }
                        }
                    }
                }
            }

            Scroll {
                id: accountPart
                readonly property var facts: page.account
                readonly property bool mine: !!facts && facts.found && facts.kind !== "configured"
                RowLayout {
                    spacing: 10
                    Field { id: lookup; label: qsTr("Name of the account"); onAccepted: look.clicked() }
                    TextButton { id: look; Layout.alignment: Qt.AlignBottom; text: qsTr("Look up"); enabled: lookup.text.trim() !== ""; onClicked: if (enabled) page.ask("account", { name: lookup.text }) }
                }
                Hint { text: !accountPart.facts ? qsTr("The server does not list its accounts here; enter a name.") : accountPart.facts.waits ? qsTr("Asking the server…") : accountPart.facts.refused ? qsTr("Your role does not include accounts.") : !accountPart.facts.found ? qsTr("There is no account %1.").arg(accountPart.facts.name) : ""; visible: text !== "" }
                Card {
                    visible: !!accountPart.facts && accountPart.facts.found
                    Head { text: accountPart.facts ? accountPart.facts.name : "" }
                    Label {
                        Layout.fillWidth: true
                        readonly property var facts: accountPart.facts && accountPart.facts.found ? accountPart.facts : ({ certificates: [] })
                        text: [facts.kind === "configured" ? qsTr("Stands in the configuration of the server. It can only be changed there.") : facts.kind === "central login" ? qsTr("Belongs to the central login. Its password, address and certificates are managed there.") : qsTr("The person made this account."), facts.since ? qsTr("Since: %1").arg(isNaN(Date.parse(facts.since)) ? facts.since : Ferrix.day(Date.parse(facts.since))) : "", facts.email ? qsTr("E-mail address: %1").arg(facts.email) : ""].filter(t => t).join("\n")
                    }
                    Repeater {
                        model: accountPart.facts && accountPart.facts.found ? accountPart.facts.certificates : []
                        RowLayout {
                            id: certificate
                            required property string modelData
                            Label { Layout.fillWidth: true; text: qsTr("Certificate %1").arg(certificate.modelData); wrapMode: Text.WrapAnywhere; font.pixelSize: Theme.small }
                            TextButton { visible: accountPart.mine; text: qsTr("Remove…"); onClicked: page.actionRequested("certificate", { name: accountPart.facts.name, fingerprint: certificate.modelData }) }
                        }
                    }
                    Flow {
                        visible: accountPart.mine
                        Layout.fillWidth: true
                        spacing: 8
                        TextButton { visible: accountPart.mine && accountPart.facts.kind !== "central login"; text: qsTr("New password…"); onClicked: page.actionRequested("password", { name: accountPart.facts.name }) }
                        TextButton { visible: accountPart.mine && accountPart.facts.kind !== "central login"; text: qsTr("E-mail address…"); onClicked: page.actionRequested("email", { name: accountPart.facts.name, email: accountPart.facts.email }) }
                        TextButton { text: qsTr("Confirm…"); onClicked: page.actionRequested("confirm", { name: accountPart.facts.name }) }
                        TextButton { text: qsTr("Delete…"); kind: "danger"; onClicked: page.actionRequested("delete", { name: accountPart.facts.name }) }
                    }
                }
            }

            ColumnLayout {
                spacing: 10
                Field { id: place; label: qsTr("Part of the name or the topic"); onTextChanged: if (page.visible) delay.restart() }
                RowLayout {
                    readonly property string hidden: /^#\S+$/.test(place.text.trim()) ? place.text.trim() : ""
                    Hint { text: !page.channels ? qsTr("Asking the server…") : qsTr("%1 found").arg(page.channels.length) }
                    TextButton { visible: parent.hidden !== ""; enabled: Ferrix.may("sajoin"); text: qsTr("Enter %1…").arg(parent.hidden); onClicked: page.actionRequested("take", { channel: parent.hidden }) }
                }
                List {
                    model: page.channels || []
                    delegate: Rectangle {
                        id: channel
                        required property var modelData
                        width: ListView.view.width - 10
                        height: listed.implicitHeight + 18
                        radius: 8
                        color: Theme.surface
                        RowLayout {
                            id: listed
                            x: 12
                            y: 9
                            width: parent.width - 20
                            spacing: 10
                            ColumnLayout {
                                spacing: 1
                                Label { Layout.fillWidth: true; text: channel.modelData.name; font.weight: Font.DemiBold; wrapMode: Text.WrapAnywhere }
                                Hint { text: [qsTr("Members: %1").arg(channel.modelData.people), channel.modelData.topic].filter(t => t).join(" · "); maximumLineCount: 2; elide: Text.ElideRight }
                            }
                            TextButton { text: qsTr("Enter…"); enabled: Ferrix.may("sajoin"); onClicked: page.actionRequested("take", { channel: channel.modelData.name }) }
                        }
                    }
                }
            }

            Scroll {
                Card {
                    Head { text: qsTr("This server") }
                    Label { Layout.fillWidth: true; text: [page.version, page.uptime !== null ? qsTr("Runs for %1").arg(Ferrix.span(page.uptime)) : ""].filter(t => t).join("\n") }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 8
                        TextButton { text: qsTr("Announcement…"); enabled: Ferrix.may("wallops"); onClicked: page.actionRequested("announce", {}) }
                        TextButton { text: qsTr("Read the configuration again…"); enabled: Ferrix.may("rehash"); onClicked: page.actionRequested("rehash", {}) }
                    }
                }
                Card {
                    Head { text: qsTr("Servers of the network") }
                    Repeater {
                        model: page.servers
                        RowLayout {
                            id: server
                            required property var modelData
                            spacing: 10
                            Icon { name: "grid"; size: 16; color: Theme.muted }
                            ColumnLayout {
                                spacing: 0
                                Label { Layout.fillWidth: true; text: server.modelData.name }
                                Hint { text: [server.modelData.about, server.modelData.uplink ? qsTr("linked to %1").arg(server.modelData.uplink) : qsTr("you are here")].filter(t => t).join(" · ") }
                            }
                            TextButton { visible: !!server.modelData.uplink; enabled: Ferrix.may("squit"); text: qsTr("Cut…"); kind: "danger"; onClicked: page.actionRequested("disconnect", { server: server.modelData.name }) }
                        }
                    }
                    TextButton { text: qsTr("Link a server…"); enabled: Ferrix.may("connect"); onClicked: page.actionRequested("connect", {}) }
                }
                Card {
                    Head { text: qsTr("Restart and shutdown") }
                    Hint { text: qsTr("Everybody is disconnected. Ferrix asks for your operator password once more.") }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 8
                        TextButton { text: qsTr("Restart…"); kind: "danger"; enabled: Ferrix.may("restart"); onClicked: page.actionRequested("restart", {}) }
                        TextButton { text: qsTr("Shut down…"); kind: "danger"; enabled: Ferrix.may("die"); onClicked: page.actionRequested("stop", {}) }
                    }
                }
            }

            ColumnLayout {
                spacing: 10
                Flow {
                    Layout.fillWidth: true
                    spacing: 6
                    Repeater {
                        model: page.topics
                        Chip {
                            required property var modelData
                            text: modelData.name
                            checked: page.wanted.includes(modelData.topic)
                            onClicked: {
                                page.wanted = checked ? page.wanted.filter(t => t !== modelData.topic) : page.wanted.concat(modelData.topic);
                                page.watch();
                            }
                        }
                    }
                }
                Hint { text: page.happened.length === 0 ? qsTr("Nothing has happened since you logged in. Your role needs the right to see events.") : qsTr("Only kept until Ferrix closes.") }
                List {
                    model: page.happened
                    delegate: Event { required property var modelData; event: modelData; width: ListView.view.width - 10 }
                }
            }
        }
    }
}
