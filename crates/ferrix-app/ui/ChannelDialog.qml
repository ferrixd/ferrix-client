import QtQuick
import QtQuick.Layouts
import "."

// The settings of a channel, its bans and its bots.
Dialog {
    id: dialog

    property string conversation
    property string page: "settings"
    /// What the server says, or null while it is asked.
    property var info: null
    property var bans: null
    property var bots: null
    /// Switches that were changed here: `{ mode: on }`.
    property var changed: ({})
    readonly property bool operator: !!info && info.operator
    readonly property bool dirty: !!info && (topic.text !== info.topic || key.text !== info.key || limit.text !== info.limit || Object.keys(changed).length > 0)
    readonly property bool valid: (key.text === "" || /^[^\s,:][^\s,]*$/.test(key.text)) && (limit.text === "" || /^[1-9]\d{0,8}$/.test(limit.text))

    title: info ? info.channel : Ferrix.current.name
    preferredWidth: 560

    function begin(which) {
        conversation = Ferrix.current.id;
        page = which || "settings";
        info = null;
        bans = null;
        bots = null;
        changed = {};
        who.text = "";
        bot.text = "";
        open();
        act({ act: "look" });
    }
    function act(what) {
        Ferrix.ask("channel", { id: conversation, act: what });
    }
    function save() {
        if (!dirty || !valid)
            return;
        const modes = Object.keys(changed).map(mode => ({ mode: mode, on: changed[mode], value: null }));
        if (key.text !== info.key)
            modes.push({ mode: "k", on: key.text !== "", value: key.text || null });
        if (limit.text !== info.limit)
            modes.push({ mode: "l", on: limit.text !== "", value: limit.text || null });
        act({ act: "change", topic: topic.text !== info.topic ? topic.text : null, modes: modes });
        close();
    }
    function modeName(name) {
        switch (name) {
        case "inviteonly": return [qsTr("Only with an invitation"), ""];
        case "moderated": return [qsTr("Only operators and people with voice may write"), ""];
        case "obsidianirc/regonlyspeak": return [qsTr("Only people with an account may write"), ""];
        case "noextmsg": return [qsTr("Only members may write"), ""];
        case "topiclock": return [qsTr("Only operators may change the topic"), ""];
        case "secret": return [qsTr("Secret"), qsTr("Not in the list of channels, and not in the profiles of its members.")];
        case "private": return [qsTr("Private"), qsTr("Not in the list of channels.")];
        case "noctcp": return [qsTr("No requests between programs (CTCP)"), ""];
        case "obsidianirc/nocolor": return [qsTr("No formatted messages"), qsTr("The server refuses messages with colors and other formatting.")];
        case "ferrix.chat/encrypted": return [qsTr("End-to-end encrypted messages only"), ""];
        case "ferrix.chat/nolinkpreviews": return [qsTr("No previews of links"), ""];
        default: return [name, qsTr("A setting of this server")];
        }
    }

    Connections {
        target: Ferrix
        enabled: dialog.visible
        function onHappened(event) {
            if (event.what !== "answer" || (event.network + "/") !== dialog.conversation.slice(0, String(event.network).length + 1))
                return;
            if (event.answer === "channel") {
                const first = !dialog.info;
                dialog.info = event;
                if (first) {
                    topic.text = event.topic;
                    key.text = event.key;
                    limit.text = event.limit;
                }
            } else if (event.answer === "bans") {
                dialog.bans = event.bans;
            } else if (event.answer === "bots") {
                dialog.bots = event.bots;
            }
        }
    }

    Flow {
        Layout.fillWidth: true
        spacing: 6
        Repeater {
            model: [{ page: "settings", name: qsTr("Settings") }, { page: "bans", name: qsTr("Bans") }, { page: "bots", name: qsTr("Bots") }].filter(tab => tab.page !== "bots" || (dialog.info && dialog.info.hasBots))
            TextButton {
                required property var modelData
                text: modelData.name
                kind: modelData.page === dialog.page ? "primary" : "plain"
                Accessible.role: Accessible.PageTab
                onClicked: dialog.page = modelData.page
            }
        }
    }
    Label { visible: !dialog.info; text: qsTr("Asking the server…"); color: Theme.muted }

    // --- settings ---
    ColumnLayout {
        visible: !!dialog.info && dialog.page === "settings"
        spacing: 10
        Label { visible: !dialog.operator; Layout.fillWidth: true; text: qsTr("Only operators can change something here."); color: Theme.muted }
        Field {
            id: topic
            label: qsTr("Topic")
            enabled: dialog.operator || (!!dialog.info && dialog.info.switches.some(s => s.name === "topiclock" && !s.on))
            input.maximumLength: dialog.info && dialog.info.topicLength ? dialog.info.topicLength : 1000
            onAccepted: dialog.save()
        }
        RowLayout {
            spacing: 10
            Field { id: key; label: qsTr("Key"); enabled: dialog.operator; hint: qsTr("Empty: nobody needs one."); problem: key.text === "" || /^[^\s,:][^\s,]*$/.test(key.text) ? "" : qsTr("No spaces or commas."); onAccepted: dialog.save() }
            Field { id: limit; label: qsTr("Most members"); enabled: dialog.operator; hint: qsTr("Empty: any number."); problem: limit.text === "" || /^[1-9]\d{0,8}$/.test(limit.text) ? "" : qsTr("Only a number."); onAccepted: dialog.save() }
        }
        Repeater {
            model: dialog.info ? dialog.info.switches : []
            Toggle {
                required property var modelData
                enabled: dialog.operator
                text: dialog.modeName(modelData.name)[0]
                hint: dialog.modeName(modelData.name)[1]
                checked: modelData.on
                onClicked: {
                    const next = Object.assign({}, dialog.changed);
                    if (checked === modelData.on)
                        delete next[modelData.mode];
                    else
                        next[modelData.mode] = checked;
                    dialog.changed = next;
                }
            }
        }
    }

    // --- bans ---
    ColumnLayout {
        visible: !!dialog.info && dialog.page === "bans"
        spacing: 8
        RowLayout {
            visible: dialog.operator
            spacing: 8
            Field { id: who; label: qsTr("Nickname, account or address"); placeholder: "*!*@example.org"; onAccepted: banButton.clicked() }
            TextButton {
                id: banButton
                Layout.alignment: Qt.AlignBottom
                text: qsTr("Ban")
                kind: "danger"
                enabled: who.text.trim() !== "" && !/\s/.test(who.text.trim())
                onClicked: if (enabled) { dialog.act({ act: "ban", who: who.text.trim(), mute: false, minutes: null, kick: false, member: null }); who.text = ""; }
            }
            TextButton {
                Layout.alignment: Qt.AlignBottom
                text: qsTr("Mute")
                enabled: banButton.enabled
                onClicked: { dialog.act({ act: "ban", who: who.text.trim(), mute: true, minutes: null, kick: false, member: null }); who.text = ""; }
            }
        }
        Label {
            visible: !dialog.bans || dialog.bans.length === 0
            text: dialog.bans ? qsTr("Nobody is banned or muted.") : qsTr("Asking the server…")
            color: Theme.muted
        }
        Repeater {
            model: dialog.bans || []
            RowLayout {
                required property var modelData
                spacing: 8
                ColumnLayout {
                    spacing: 0
                    Label { Layout.fillWidth: true; text: modelData.who; wrapMode: Text.WrapAnywhere }
                    Label {
                        Layout.fillWidth: true
                        color: Theme.muted
                        font.pixelSize: Theme.small
                        text: [modelData.mute ? qsTr("muted") : qsTr("banned"), modelData.by ? qsTr("by %1").arg(modelData.by) : "", modelData.at ? Ferrix.dayTime(modelData.at) : "", modelData.until ? qsTr("until %1").arg(Ferrix.dayTime(modelData.until)) : ""].filter(t => t).join(" · ")
                    }
                }
                TextButton { visible: dialog.operator; text: qsTr("Lift"); onClicked: dialog.act({ act: "lift", mask: modelData.mask }) }
            }
        }
    }

    // --- bots ---
    ColumnLayout {
        visible: !!dialog.info && dialog.page === "bots"
        spacing: 8
        Label {
            Layout.fillWidth: true
            color: Theme.muted
            font.pixelSize: Theme.small
            text: dialog.operator ? qsTr("Bots in this channel can read everything that is written here.") : qsTr("You can ask the operators for a bot.")
        }
        Label {
            visible: !dialog.bots || dialog.bots.length === 0
            text: dialog.bots ? qsTr("This server has no bots for channels.") : qsTr("Asking the server…")
            color: Theme.muted
        }
        Repeater {
            model: dialog.bots || []
            RowLayout {
                id: entry
                required property var modelData
                readonly property string state: modelData.state
                spacing: 8
                ColumnLayout {
                    spacing: 0
                    Label { Layout.fillWidth: true; text: entry.modelData.nick; font.weight: Font.DemiBold }
                    Label {
                        Layout.fillWidth: true
                        color: Theme.muted
                        font.pixelSize: Theme.small
                        text: {
                            const words = { present: qsTr("in the channel"), offered: qsTr("available"), requested: entry.modelData.by ? qsTr("%1 asks for it").arg(entry.modelData.by) : qsTr("asked for"), denied: qsTr("refused") };
                            return [words[entry.state], entry.modelData.text].filter(t => t).join(" · ");
                        }
                    }
                }
                TextButton { visible: dialog.operator && entry.state !== "present"; text: qsTr("Add"); kind: "primary"; onClicked: dialog.act({ act: "bot", verb: "add", nick: entry.modelData.nick }) }
                TextButton { visible: dialog.operator && entry.state === "requested"; text: qsTr("Refuse"); onClicked: dialog.act({ act: "bot", verb: "deny", nick: entry.modelData.nick }) }
                TextButton { visible: dialog.operator && entry.state === "present"; text: qsTr("Remove"); kind: "danger"; onClicked: dialog.act({ act: "bot", verb: "del", nick: entry.modelData.nick }) }
                TextButton { visible: !dialog.operator && entry.state === "offered"; text: qsTr("Ask for it"); onClicked: dialog.act({ act: "bot", verb: "ask", nick: entry.modelData.nick, text: bot.text.trim() }) }
            }
        }
        Field { id: bot; visible: !dialog.operator && !!dialog.bots && dialog.bots.some(b => b.state === "offered"); label: qsTr("Why, for the operators") }
    }

    buttons: [
        TextButton { text: dialog.page === "settings" && dialog.operator ? qsTr("Cancel") : qsTr("Close"); onClicked: dialog.close() },
        TextButton { visible: dialog.page === "settings" && !!dialog.info; text: qsTr("Save"); kind: "primary"; enabled: dialog.dirty && dialog.valid; onClicked: dialog.save() }
    ]
}
