pragma Singleton

import QtQuick
import chat.ferrix.core

// The rest of Ferrix as QML sees it. Nothing else uses `chat.ferrix.core`.
Item {
    id: ferrix

    readonly property var overview: core.overview ? JSON.parse(core.overview) : { stage: "starting", networks: 0, mentions: 0, detail: "" }
    readonly property var current: core.current ? JSON.parse(core.current) : { id: "", name: "", topic: "", kind: "server", network: null }
    readonly property var network: current.network
    readonly property var settings: core.settings ? JSON.parse(core.settings) : defaults
    // Until the settings are read. Only what the interface needs to draw.
    readonly property var defaults: ({
        general: { language: "system" },
        interface: { theme: "system", layout: "modern", font_size: 15, animations: true, show_join_part: false }
    })

    readonly property RowModel networks: RowModel {}
    readonly property RowModel conversations: RowModel {}
    readonly property RowModel messages: RowModel {}
    readonly property RowModel members: RowModel {}
    readonly property RowModel hits: RowModel {}

    /// How many dialogs are open. The shortcuts of the window wait for them.
    property int dialogs: 0

    /// The message in which text is selected. The input keeps the focus then,
    /// and copies from here.
    property var selected: null

    readonly property string language: settings.general.language
    onLanguageChanged: core.useLanguage(language)

    /// Something happened; `event.what` says what.
    signal happened(var event)

    Core {
        id: core
        onHappened: json => ferrix.happened(JSON.parse(json))
    }

    function start() {
        networks.attach("networks");
        conversations.attach("conversations");
        messages.attach("messages");
        members.attach("members");
        hits.attach("hits");
        core.useLanguage(language);
        core.start();
    }

    function ask(what, details) {
        core.request(JSON.stringify(Object.assign({ "do": what }, details)));
    }

    function open(id) {
        ask("open", { id: id });
    }

    /// Changes some settings: `{ group: { name: value } }`.
    function change(changes) {
        const all = JSON.parse(core.settings);
        for (const group in changes)
            Object.assign(all[group], changes[group]);
        ask("settings", { settings: all });
    }

    /// What is wrong with a text, in words; empty if it can be sent.
    function check(text) {
        const json = core.check(text);
        if (!json)
            return "";
        const problem = JSON.parse(json);
        switch (problem.why) {
        case "unknown":
            return qsTr("There is no command /%1. Write // for a message that starts with a slash.").arg(problem.name);
        case "lines":
            return qsTr("A command has only one line.");
        default:
            return qsTr("/%1 needs more than that.").arg(problem.name);
        }
    }

    function commands(start) {
        return JSON.parse(core.commands(start));
    }

    function everywhere() {
        return core.everywhere ? JSON.parse(core.everywhere) : [];
    }

    function row(model, index) {
        const json = model.get(index);
        return json ? JSON.parse(json) : null;
    }

    function locale() {
        return language === "system" ? Qt.locale() : Qt.locale(language);
    }

    function time(ms) {
        return new Date(ms).toLocaleTimeString(locale(), Locale.ShortFormat);
    }

    function day(ms) {
        const date = new Date(ms);
        const today = new Date();
        if (date.toDateString() === today.toDateString())
            return qsTr("Today");
        today.setDate(today.getDate() - 1);
        if (date.toDateString() === today.toDateString())
            return qsTr("Yesterday");
        return date.toLocaleDateString(locale(), Locale.LongFormat);
    }

    function phase(phase) {
        switch (phase) {
        case "offline": return qsTr("Offline");
        case "connecting": return qsTr("Connecting…");
        case "negotiating": return qsTr("Agreeing on features…");
        case "authenticating": return qsTr("Logging in…");
        case "registering": return qsTr("Registering…");
        case "online": return qsTr("Connected");
        default: return qsTr("Trying again soon…");
        }
    }

    /// The account; before the login the one that will be used.
    function account(network) {
        return !network ? "" : network.phase === "online" ? network.account || "" : network.config.account;
    }

    function phaseColor(phase) {
        return phase === "online" ? Theme.ok : phase === "offline" ? Theme.muted : Theme.warning;
    }

    /// A problem in words: `{ title, text, detail }`.
    function problem(problem) {
        const detail = problem.detail || "";
        const words = (title, text) => ({ title: title, text: text, detail: detail });
        switch (problem.kind) {
        case "host-not-found":
            return words(qsTr("The server was not found"), qsTr("Check the address, and whether you are online."));
        case "unreachable":
            return words(qsTr("The server cannot be reached"), qsTr("It may be down, or the port may be wrong."));
        case "timeout":
            return words(qsTr("The server does not answer"), qsTr("It may be down or overloaded."));
        case "certificate":
            return words(qsTr("The identity of the server is not confirmed"), certificateReason(problem.reason));
        case "tls":
            return words(qsTr("No secure connection is possible"), qsTr("The server does not offer encryption that is good enough for your settings."));
        case "plaintext-forbidden":
            return words(qsTr("Connections without encryption are off"), qsTr("Use the TLS port of the server. The security settings can allow connections without encryption."));
        case "settings":
            return words(qsTr("The settings of this network do not work"), "");
        case "login-refused":
            return words(qsTr("The server refused the login"), qsTr("Check the account and the password. Ferrix does not try again by itself, so that your account is not locked."));
        case "login-impossible":
            return words(qsTr("Logging in is not possible here"), qsTr("The server does not offer a way to log in that fits your settings."));
        case "account-required":
            return words(qsTr("This server needs an account"), qsTr("Enter your account and password in the settings of the network."));
        case "refused":
            return words(qsTr("The server does not let you in"), "");
        default:
            return words(qsTr("The connection was lost"), "");
        }
    }

    function certificateReason(reason) {
        switch (reason) {
        case "changed": return qsTr("The certificate is not the one you confirmed before. Somebody may be in between, or the operator has replaced it.");
        case "unknown-issuer": return qsTr("No trusted authority has issued the certificate. That is normal for servers that make their own.");
        case "expired": return qsTr("The certificate has expired.");
        case "not-yet-valid": return qsTr("The certificate is not valid yet. Check the clock of this device.");
        case "wrong-host": return qsTr("The certificate belongs to another server.");
        default: return qsTr("The certificate is not valid.");
        }
    }

    /// How the way to the server is protected: `{ name, text, color, icon }`.
    function security(network) {
        switch (network ? network.security : "unknown") {
        case "hybrid":
            return { name: qsTr("Encrypted to the server, also against quantum computers"), short: qsTr("TLS + PQ"), color: Theme.ok, icon: "shield",
                text: qsTr("Nobody on the way can read along, not even somebody who records everything today and has a quantum computer later. The operator of the server can read your messages: they are not end-to-end encrypted.") };
        case "tls":
            return { name: qsTr("Encrypted to the server"), short: qsTr("TLS"), color: Theme.ok, icon: "lock",
                text: qsTr("Nobody on the way can read along. Somebody who records everything today could do so later with a quantum computer. The operator of the server can read your messages: they are not end-to-end encrypted.") };
        case "none":
            return { name: qsTr("Not encrypted"), short: qsTr("Unprotected"), color: Theme.error, icon: "unlock",
                text: qsTr("Everybody on the way can read and change everything.") };
        default:
            return { name: qsTr("No connection"), short: "", color: Theme.muted, icon: "lock",
                text: qsTr("There is no connection to the server now.") };
        }
    }
}
