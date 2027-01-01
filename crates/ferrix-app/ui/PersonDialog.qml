import QtQuick
import QtQuick.Layouts
import "."

// Who somebody is, and what can be done.
Dialog {
    id: dialog

    property string nick
    /// Which one in the channel it was: nicknames can change hands.
    property var member: null
    /// What the server says, or null while it is asked.
    property var person: null
    property int color: 0
    property var offset: null
    property int now: 0

    readonly property var profile: person ? person.profile : ({})
    readonly property bool found: !!person && person.found
    readonly property bool inChannel: Ferrix.current.kind === "channel" && member !== null
    readonly property bool canModerate: inChannel && Ferrix.current.operator === true && !!person && !person.me

    signal moderationRequested(string what, string nick, var member)
    signal editRequested
    signal keyRequested(string account)

    title: qsTr("Person")
    preferredWidth: 460

    function begin(who, which) {
        nick = who;
        member = which === undefined ? null : which;
        person = null;
        offset = null;
        open();
        Ferrix.question({ ask: "person", nick: who });
    }
    function rank(mode, on) {
        Ferrix.ask("channel", { id: Ferrix.current.id, act: { act: "rank", nicks: [dialog.nick], mode: mode, on: on, member: dialog.member.id } });
        close();
    }

    Connections {
        target: Ferrix
        function onHappened(event) {
            if (event.what !== "answer" || event.answer !== "person" || !Ferrix.network || event.network !== Ferrix.network.id)
                return;
            if (!dialog.visible) {
                // Asked with /whois.
                dialog.member = Ferrix.memberOf(event.nick);
                dialog.open();
            } else if (event.nick.toLowerCase() !== dialog.nick.toLowerCase()) {
                return;
            }
            dialog.nick = event.nick;
            dialog.color = event.color;
            dialog.offset = event.offset;
            dialog.person = event;
        }
    }
    // Profiles of strangers come a little later.
    Connections {
        target: Ferrix
        function onNetworkChanged() {
            if (dialog.visible && dialog.person && dialog.person.me && Ferrix.network && Ferrix.network.profile)
                dialog.person = Object.assign({}, dialog.person, { profile: Ferrix.network.profile });
        }
    }

    component Line: RowLayout {
        property string name
        property string value
        property bool link: false
        visible: value !== ""
        spacing: 12
        Label { text: name; color: Theme.muted; font.pixelSize: Theme.small; Layout.preferredWidth: 110; Layout.alignment: Qt.AlignTop }
        Text {
            Layout.fillWidth: true
            text: value
            textFormat: Text.PlainText
            color: link ? Theme.secondary : Theme.text
            font.pixelSize: Theme.fontSize
            font.underline: link
            wrapMode: Text.Wrap
            Accessible.role: link ? Accessible.Link : Accessible.StaticText
            Accessible.name: value
            TapHandler { enabled: link; onTapped: Qt.openUrlExternally(value) }
            HoverHandler { enabled: link; cursorShape: Qt.PointingHandCursor }
        }
    }

    RowLayout {
        spacing: 14
        Avatar {
            Layout.preferredWidth: 64
            Layout.preferredHeight: 64
            name: dialog.profile["display-name"] || dialog.nick
            colorIndex: dialog.color
            accent: dialog.profile.color || ""
            picture: dialog.profile.avatar || ""
        }
        ColumnLayout {
            spacing: 2
            Label {
                Layout.fillWidth: true
                text: dialog.profile["display-name"] || dialog.nick
                font.pixelSize: Theme.large
                font.weight: Font.Bold
            }
            Label {
                Layout.fillWidth: true
                color: Theme.muted
                font.pixelSize: Theme.small
                text: [dialog.profile["display-name"] ? dialog.nick : "", dialog.profile.pronouns || "", dialog.found && dialog.person.account ? qsTr("Account %1").arg(dialog.person.account) : dialog.found ? qsTr("Not logged in") : ""].filter(t => t).join(" · ")
            }
            Label {
                visible: text !== ""
                Layout.fillWidth: true
                text: dialog.profile.status || ""
                font.italic: true
            }
        }
    }
    Label {
        visible: !dialog.found
        Layout.fillWidth: true
        color: Theme.muted
        text: dialog.person ? qsTr("Nobody with this name is online now.") : qsTr("Asking the server…")
    }
    Label { visible: text !== ""; Layout.fillWidth: true; text: dialog.profile.bio || "" }
    ColumnLayout {
        visible: dialog.found
        spacing: 6
        Line { name: qsTr("Away"); value: dialog.found && dialog.person.away !== null ? dialog.person.away || qsTr("yes") : "" }
        Line {
            name: qsTr("Local time")
            value: {
                if (dialog.offset === null)
                    return "";
                // As if it were the time here.
                const there = new Date(Date.now() + (dialog.offset + new Date().getTimezoneOffset()) * 60000);
                return Ferrix.time(there.getTime()) + " (" + dialog.profile.timezone + ")";
            }
        }
        Line { name: qsTr("Location"); value: dialog.profile.location || "" }
        Line { name: qsTr("Web page"); value: dialog.profile.homepage || ""; link: true }
        Line { name: qsTr("Inactive for"); value: dialog.found && dialog.person.idle !== null ? Ferrix.span(dialog.person.idle) : "" }
        Line { name: qsTr("Online since"); value: dialog.found && dialog.person.since ? Ferrix.dayTime(dialog.person.since) : "" }
        Line { name: qsTr("Channels"); value: dialog.found ? dialog.person.channels.join("  ") : "" }
        Line { name: qsTr("Real name"); value: dialog.found && dialog.person.realname !== dialog.nick ? dialog.person.realname : "" }
        Line { name: qsTr("Address"); value: dialog.found ? dialog.person.user + "@" + dialog.person.host : "" }
        Line { name: qsTr("Connection"); value: dialog.found ? (dialog.person.secure ? qsTr("encrypted to the server") : qsTr("not known to be encrypted")) : "" }
        Line { name: qsTr("Role"); value: !dialog.found ? "" : [dialog.person.operator ? qsTr("Operator of the server") : "", dialog.person.bot ? qsTr("Bot") : ""].filter(t => t).join(", ") }
        Line { name: qsTr("More"); value: dialog.found ? dialog.person.more.join("\n") : "" }
    }

    Flow {
        visible: dialog.canModerate
        Layout.fillWidth: true
        spacing: 6
        readonly property string rank: dialog.member ? dialog.member.rank : ""
        TextButton { text: parent.rank === "@" ? qsTr("Take operator rights") : qsTr("Make operator"); onClicked: dialog.rank("o", parent.rank !== "@") }
        TextButton { text: parent.rank === "+" ? qsTr("Take voice") : qsTr("Give voice"); visible: parent.rank !== "@"; onClicked: dialog.rank("v", parent.rank !== "+") }
        Repeater {
            model: [{ what: "mute", name: qsTr("Mute…") }, { what: "kick", name: qsTr("Remove…") }, { what: "ban", name: qsTr("Ban…") }]
            TextButton {
                required property var modelData
                text: modelData.name
                kind: "danger"
                onClicked: {
                    dialog.close();
                    dialog.moderationRequested(modelData.what, dialog.nick, dialog.member);
                }
            }
        }
    }

    buttons: [
        TextButton {
            visible: dialog.found && !dialog.person.me && !!dialog.person.account && !!Ferrix.network && !!Ferrix.network.keys && Ferrix.network.keys.status === "ready"
            text: qsTr("Compare keys")
            onClicked: { dialog.close(); dialog.keyRequested(dialog.person.account); }
        },
        TextButton {
            visible: !!dialog.person && !dialog.person.me
            text: dialog.person && dialog.person.ignored ? qsTr("Stop ignoring") : qsTr("Ignore")
            onClicked: {
                Ferrix.question({ ask: "ignore", nick: dialog.nick, account: dialog.person.account, on: !dialog.person.ignored });
                dialog.close();
            }
        },
        TextButton {
            visible: !!dialog.person && dialog.person.me
            text: qsTr("Edit profile…")
            kind: "primary"
            onClicked: { dialog.close(); dialog.editRequested(); }
        },
        TextButton {
            visible: dialog.found && !dialog.person.me && !!Phone.here && !Phone.active
            text: qsTr("Call")
            onClicked: { dialog.close(); Phone.callPerson(dialog.nick, false); }
        },
        TextButton {
            visible: !dialog.person || !dialog.person.me
            text: qsTr("Write")
            kind: "primary"
            onClicked: {
                dialog.close();
                Ferrix.ask("send", { id: Ferrix.network.id + "/", text: "/msg " + dialog.nick });
            }
        }
    ]
}
