pragma Singleton

import QtQuick
import chat.ferrix.core

// The rest of Ferrix as QML sees it. Nothing else uses `chat.ferrix.core`.
Item {
    id: ferrix

    readonly property var overview: core.overview ? JSON.parse(core.overview) : { stage: "starting", networks: 0, mentions: 0, detail: "" }
    readonly property var current: core.current ? JSON.parse(core.current) : { id: "", name: "", topic: "", kind: "server", network: null }
    readonly property var network: current.network
    readonly property var bothSettings: core.settings ? JSON.parse(core.settings) : { chosen: defaults, now: defaults }
    /// The settings as they work; the strict mode overrules some.
    readonly property var settings: bothSettings.now
    readonly property bool strict: !!settings.privacy && settings.privacy.strict === true
    // Until the settings are read. Only what the interface needs to draw.
    readonly property var defaults: ({
        general: { language: "system", notifications: "text", quiet_hours: { on: false, from: "22:00", until: "07:00" } },
        privacy: { strict: false, typing_indicators: true, sync_read_markers: true, external_media: false, local_search: false, load_pictures: true, strip_metadata: true },
        storage: { history_retention_days: 90, media_cache_mb: 500 },
        security: { lock_after_minutes: 0, lock_on_suspend: false, post_quantum: "prefer", minimum_tls_version: "1.3", allow_plaintext: false },
        mobile: { push: false, stay_connected: false, download_on_mobile_data: false, system_colors: false },
        interface: { theme: "system", layout: "modern", font_size: 15, animations: true, show_join_part: false, markdown: true, link_previews: true, show_list: true, list_width: 248, side_width: 280, colors: { background: "", accent: "", links: "" } }
    })

    /// Whether the system says that things should not move.
    property bool motionless: false
    readonly property bool lessMotion: motionless || device.saving || device.still

    /// What a phone says about itself: whether the connection costs something,
    /// whether it saves power, whether a finger opens Ferrix (`on`, `off` or
    /// `no`), its push services, and its colors. Elsewhere nothing of it.
    property var device: noDevice
    readonly property var noDevice: ({ phone: false, metered: false, saving: false, still: false, person: "no", push: [], pushed: "", accent: "", links: "" })
    function askDevice(what, details) {
        return core.device(what, JSON.stringify(details || {}));
    }
    /// The same where it may take a while, such as a question to the person.
    /// The answer comes as `answered`.
    function askPerson(what, details) {
        ask("device", { what: what, details: details || {} });
    }
    /// Whether the person can see Ferrix. On a phone, a window stays active when
    /// another app covers it.
    /// Whether large pictures get smaller ones to show. On some Android devices
    /// they have the wrong colors then.
    readonly property bool shrinks: Qt.platform.os !== "android"
    readonly property bool inFront: Qt.application.state === Qt.ApplicationActive
    /// What the bars of the system and the keyboard cover.
    property var covered: ({ left: 0, top: 0, right: 0, bottom: 0, typing: false })
    function readDevice() {
        const text = askDevice("device");
        device = text ? Object.assign({}, noDevice, JSON.parse(text), { phone: true }) : noDevice;
    }

    /// Whether there is an icon next to the clock.
    property bool tray: false
    readonly property bool startsHidden: core.startsHidden()
    /// Whether fingers use it and no mouse.
    readonly property bool touch: core.touch()

    /// The commands of the bots here.
    readonly property var bots: core.bots ? JSON.parse(core.bots) : []

    /// The files that are on their way.
    readonly property var uploads: core.uploads ? JSON.parse(core.uploads) : []

    /// All calls; `Phone` makes sense of them.
    readonly property var calls: core.calls ? JSON.parse(core.calls) : { active: null, ringing: [], networks: {} }

    readonly property RowModel networks: RowModel {}
    readonly property RowModel conversations: RowModel {}
    readonly property RowModel messages: RowModel {}
    readonly property RowModel members: RowModel {}
    readonly property RowModel hits: RowModel {}
    /// The mentions or bookmarks in the inbox.
    readonly property RowModel marks: RowModel {}

    /// How many dialogs are open. The shortcuts of the window wait for them.
    property int dialogs: 0

    /// Ferrix was locked: nothing of what was shown may stay.
    signal locked
    readonly property string stage: overview.stage
    onStageChanged: {
        if (stage !== "locked")
            return;
        pictures = {};
        pictureOrder = [];
        pictureCount += 1;
        selected = null;
        recording = null;
        sound = { link: "", state: "stopped", at: 0, of: null, problem: null };
        locked();
    }

    /// The message in which text is selected. The input keeps the focus then,
    /// and copies from here.
    property var selected: null

    readonly property string language: settings.general.language
    onLanguageChanged: core.useLanguage(language)

    /// Something happened; `event.what` says what.
    signal happened(var event)

    /// Somebody wants to know who this is; `member` is the one in the list of
    /// the channel, or null.
    signal personWanted(string nick, var member)

    Core {
        id: core
        onHappened: json => {
            const event = JSON.parse(json);
            if (event.what === "fetched" && event.want !== "save" && event.want !== "content")
                ferrix.keep(event);
            if (event.what === "device" || event.what === "answered")
                ferrix.readDevice();
            else if (event.what === "insets")
                ferrix.covered = event;
            ferrix.hear(event);
            ferrix.happened(event);
        }
    }

    function start() {
        networks.attach("networks");
        conversations.attach("conversations");
        messages.attach("messages");
        members.attach("members");
        hits.attach("hits");
        marks.attach("marks");
        core.useLanguage(language);
        readDevice();
        core.start();
    }

    /// A short shake, where the device can do that.
    function buzz() {
        core.buzz();
    }

    function ask(what, details) {
        core.request(JSON.stringify(Object.assign({ "do": what }, details)));
    }

    /// Asks the network that is shown.
    function question(what) {
        if (network)
            ask("ask", { network: network.id, question: what });
    }

    /// Whether the server lets this person use a command, as far as it tells.
    function may(command) {
        return !!network && (network.commands.length === 0 || network.commands.includes(command));
    }

    function memberOf(nick) {
        const at = current.kind === "channel" ? members.find(nick) : -1;
        return at < 0 ? null : row(members, at);
    }

    function checkField(key, value) {
        return core.checkField(key, value);
    }

    /// Whether nobody wants to be disturbed now.
    function quiet() {
        const hours = settings.general.quiet_hours;
        if (!hours.on)
            return false;
        const now = Qt.formatTime(new Date(), "HH:mm");
        return hours.from <= hours.until ? now >= hours.from && now < hours.until : now >= hours.from || now < hours.until;
    }
    property real chimed: 0
    function notify(conversation, title, body, direct) {
        if (quiet())
            return;
        core.notify(conversation, title, body, direct === true);
        // Not once per message when many come.
        if (settings.general.notification_sound && !device.phone && !Phone.active && Date.now() - chimed > 3000) {
            chimed = Date.now();
            ask("chime", {});
        }
    }

    // --- files ---

    /// Pictures that were fetched lately, by what was wanted and the link.
    property var pictures: ({})
    property var pictureOrder: []
    /// Changes when a picture is there.
    property int pictureCount: 0

    /// The sound that is played, loading or stopped: `{link, state, at, of,
    /// problem}` with the state "loading", "playing" or "stopped".
    property var sound: ({ link: "", state: "stopped", at: 0, of: null, problem: null })
    /// The voice message that is recorded: `{conversation, time, levels}`, or null.
    property var recording: null

    function play(link, at) {
        if (!network)
            return;
        sound = { link: link, state: "loading", at: at, of: sound.link === link ? sound.of : null, problem: null };
        ask("play", { network: network.id, link: link, at: Math.round(at) });
    }
    function stopSound() {
        // While it is loading, nobody would tell that it has stopped.
        if (sound.state === "loading")
            sound = Object.assign({}, sound, { state: "stopped" });
        ask("stop-sound", {});
    }
    function record(conversation) {
        recording = { conversation: conversation, time: 0, levels: [] };
        ask("record", { id: conversation });
    }
    function endRecording(send) {
        ask("end-recording", { send: send });
        recording = null;
    }
    /// What happens with the sound.
    function hear(event) {
        switch (event.what) {
        case "playing":
            if (event.link === sound.link)
                sound = { link: event.link, state: "playing", at: event.at, of: event.of || sound.of, problem: null };
            break;
        case "stopped":
            if (event.link === sound.link && sound.state === "playing" || event.problem)
                sound = { link: event.link, state: "stopped", at: event.at || 0, of: sound.of, problem: event.problem || null };
            break;
        case "fetched":
            if (event.want === "content" && event.link === sound.link)
                sound = { link: event.link, state: "stopped", at: sound.at, of: null, problem: event.problem };
            break;
        case "recording":
            if (recording)
                recording = { conversation: recording.conversation, time: event.time, levels: recording.levels.concat(event.level).slice(-60) };
            break;
        case "recorded":
            recording = null;
            break;
        }
    }
    /// A length as "m:ss".
    function clock(ms) {
        const total = Math.max(0, Math.round(ms / 1000));
        return Math.floor(total / 60) + ":" + String(total % 60).padStart(2, "0");
    }

    function origin(address) {
        const match = /^(https?:\/\/[^\/?#]+)/i.exec(address || "");
        return match ? match[1].toLowerCase().replace(/^(https:.*):443$/, "$1") : "";
    }
    function hostOf(address) {
        return origin(address).replace(/^https?:\/\//, "");
    }
    /// Whether a file may be fetched without asking. Any other server than
    /// one's own would learn the address of this device.
    function mayLoad(address, of) {
        const place = of || network;
        if (place && place.files && origin(place.files) === origin(address))
            return true;
        return !!settings.privacy && settings.privacy.external_media && /^https:/i.test(address);
    }
    /// Whether a picture in a message is loaded without asking.
    function mayShow(address) {
        if (device.metered && !settings.mobile.download_on_mobile_data)
            return false;
        return (!settings.privacy || settings.privacy.load_pictures !== false) && mayLoad(address);
    }
    function picture(want, link) {
        return pictureCount >= 0 ? pictures[want + " " + link] || null : null;
    }
    function fetch(want, link, of) {
        const place = of || network;
        if (place)
            ask("fetch", { network: place.id, link: link, want: want });
    }
    function keep(event) {
        const name = event.want + " " + event.link;
        if (!pictures[name])
            pictureOrder.push(name);
        pictures[name] = event;
        while (pictureOrder.length > 80)
            delete pictures[pictureOrder.shift()];
        pictureCount += 1;
    }
    function fileProblem(problem) {
        switch (problem.why) {
        case "too-large": return qsTr("The file is too large.");
        case "gone": return qsTr("The file is not there any more.");
        case "refused": return problem.text ? qsTr("The server refused it: %1").arg(problem.text) : qsTr("The server refused it.");
        case "plaintext": return qsTr("The connection to the files would not be encrypted.");
        case "certificate": return qsTr("The identity of the server with the files is not confirmed.");
        case "lost": return qsTr("There is no connection to the server with the files.");
        case "damaged": return qsTr("The file cannot be decrypted. It is damaged, or somebody changed it.");
        case "no-picture": return qsTr("This picture cannot be shown here.");
        case "no-account": return qsTr("Only people with an account can upload files.");
        case "offline": return qsTr("Files cannot be uploaded now.");
        case "unreadable": return qsTr("The file cannot be read. %1").arg(problem.text);
        case "no-microphone": return qsTr("There is no microphone.");
        case "no-loudspeaker": return qsTr("There are no loudspeakers.");
        case "format": return qsTr("This sound cannot be played here.");
        case "device": return qsTr("The sound device does not work: %1").arg(problem.text);
        case "not-saved": return qsTr("The file could not be saved: %1").arg(problem.text);
        default: return problem.text || problem.why;
        }
    }

    /// Why something with the data on this device was not done, in words.
    function safeProblem(problem) {
        switch (problem.why) {
        case "wrong": return qsTr("The passphrase is wrong.");
        case "short": return qsTr("The passphrase is too short.");
        case "no-key-store": return qsTr("This system has no key store that Ferrix can use. The passphrase stays.");
        case "no-passphrase": return qsTr("Ferrix can only be locked once it has a passphrase.");
        case "place": return qsTr("The file cannot be there. Choose another place.");
        case "foreign": return qsTr("This is no file with networks from Ferrix.");
        case "too-new": return qsTr("This file comes from a newer Ferrix.");
        case "invalid": return qsTr("There is something in this file that cannot be right. Nothing was taken from it.");
        case "no-certificate": return qsTr("There is no certificate in this file.");
        case "no-key": return qsTr("There is no key in this file that Ferrix can use. It has to be in the same file, without a password.");
        default: return problem.detail || problem.why;
        }
    }
    /// The path of a file as the person knows it.
    function localPath(address) {
        return decodeURIComponent(address.toString().replace(/^file:\/\/(\/(?=[A-Za-z]:))?/, ""));
    }

    /// Opens a file that was saved, or the folder with it.
    function show(address) {
        if (device.phone)
            askDevice("view", { address: address });
        else
            Qt.openUrlExternally(address);
    }

    function timeZone() {
        return core.timeZone();
    }

    function open(id) {
        ask("open", { id: id });
    }

    /// Puts a conversation somewhere else in the list, or silences it.
    function arrange(id, what) {
        ask("arrange", { id: id, arrange: what });
    }

    signal bookmarksChanged
    /// Keeps a message or not; `remind` is a time or null.
    function bookmark(conversation, message, on, remind) {
        ask("bookmark", { id: conversation, message: message, on: on, remind: remind });
        bookmarksChanged();
    }

    /// Where an `irc://` link leads, or null.
    function readLink(link) {
        return JSON.parse(core.readLink(link));
    }
    /// A QR code with this text, as the address of a picture.
    function drawCode(text) { return core.drawCode(text); }
    /// A password that is only written down, or nothing if that fails.
    function recoveryCode() { return core.recoveryCode(); }
    /// `on`, `off`, or `no` if the system cannot do it.
    function autostart() { return core.autostart(); }
    function setAutostart(on) { return core.setAutostart(on); }

    /// Changes some settings: `{ group: { name: value } }`.
    function change(changes) {
        const all = JSON.parse(core.settings).chosen;
        for (const group in changes)
            Object.assign(all[group], changes[group]);
        // What was chosen for some keys goes with a `null`.
        for (const action in all.keys) {
            if (all.keys[action] === null)
                delete all.keys[action];
        }
        ask("settings", { settings: all });
    }

    /// What is wrong with a text, in words; empty if it can be sent.
    function check(text) {
        const json = core.check(text);
        if (!json)
            return "";
        const problem = JSON.parse(json);
        const called = "/" + problem.name + ": ";
        switch (problem.why) {
        case "which":
            return qsTr("Several bots have this command: %1").arg(problem.detail);
        case "missing":
            return called + qsTr("%1 is missing.").arg(problem.option);
        case "too-many":
            return called + qsTr("There is no place for “%1”.").arg(problem.detail);
        case "choice":
            return called + qsTr("%1 can only be one of: %2").arg(problem.option).arg(problem.detail);
        case "number":
            return called + qsTr("%1 has to be a whole number.").arg(problem.option);
        case "yes-no":
            return called + qsTr("%1 has to be yes or no.").arg(problem.option);
        case "channel":
            return called + qsTr("%1 has to be a channel, such as #channel.").arg(problem.option);
        case "too-long":
            return called + qsTr("This is too long.");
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

    /// What a command does, in words.
    function about(command) {
        if (command.bot)
            return [command.about, qsTr("Bot %1").arg(command.bot)].filter(t => t).join(" · ");
        switch (command.name) {
        case "away": return qsTr("Say that you are away, or back again");
        case "ban": return qsTr("Keep somebody out, for some time or for good");
        case "bots": return qsTr("Show the bots and the settings of the channel");
        case "deop": return qsTr("Take operator rights");
        case "devoice": return qsTr("Take voice");
        case "help": return qsTr("Show this overview");
        case "ignore": return qsTr("Hide what somebody writes");
        case "invite": return qsTr("Invite somebody to this channel");
        case "join": return qsTr("Join a channel");
        case "kick": return qsTr("Remove somebody from this channel");
        case "list": return qsTr("Find public channels");
        case "me": return qsTr("Say what you do");
        case "mode": return qsTr("Change modes, for experts");
        case "msg": return qsTr("Write to somebody");
        case "mute": return qsTr("Let somebody only read");
        case "nick": return qsTr("Change your name");
        case "op": return qsTr("Make somebody an operator");
        case "part": return qsTr("Leave this channel");
        case "raw": return qsTr("Send a line to the server as it is");
        case "topic": return qsTr("Change the topic");
        case "unban": return qsTr("Let somebody in again");
        case "unignore": return qsTr("Show again what somebody writes");
        case "unmute": return qsTr("Let somebody write again");
        case "voice": return qsTr("Give somebody voice");
        case "whois": return qsTr("Show who somebody is");
        default: return "";
        }
    }

    /// Why a server refused a change, in words.
    function refusal(answer) {
        if (/origin not allowed/.test(answer.text))
            return qsTr("The server takes passkeys only from its web page so far. Its operator can change that: “https://” and the domain of the passkeys have to be among the “origins”.");
        switch (answer.code) {
        case "NO_ANSWER": return qsTr("The server did not answer.") + (answer.text ? " " + answer.text : "");
        case "UNSENDABLE": return qsTr("This cannot be sent. Passwords cannot have spaces here.");
        case "CLOSED": return qsTr("This server does not let anybody make an account here. Ask its operator.");
        case "IMPOSSIBLE": return qsTr("This server cannot do that.");
        case "INVALID_PASSWORD": return qsTr("The password is wrong.");
        case "WEAK_PASSWORD": return qsTr("The password is too easy to guess, or too short.") + " " + answer.text;
        case "INVALID_EMAIL": return qsTr("This e-mail address is not possible.");
        case "INVALID_CODE": return qsTr("The code is wrong or too old.");
        case "ACCOUNT_EXISTS": return qsTr("There is already an account with this name.");
        case "ACCOUNT_READONLY": return qsTr("The operator of the server manages this account. Only they can change it.");
        case "NO_CERTIFICATE": return qsTr("The server has not seen a certificate.");
        case "INVALID_CERT": return qsTr("The server does not accept this certificate.");
        case "CERT_IN_USE": return qsTr("This certificate belongs to another account already.");
        case "TOO_MANY_CERTS": return qsTr("The account has as many certificates as the server allows.");
        case "NO_SUCH_CERT": return qsTr("The account does not know this certificate any more.");
        case "NO_KEY": return qsTr("No security key was found. Plug it in and try again.");
        case "SEVERAL_KEYS": return qsTr("There are several security keys. Leave only one plugged in.");
        case "KEY_CLOSED": return qsTr("The security key cannot be opened. Perhaps another program uses it, or the system does not allow it.") + " " + answer.text;
        case "KEY_FAILED": return qsTr("The security key reports a problem.") + " " + answer.text;
        case "KEY_FULL": return qsTr("There is no room for another passkey on this key.");
        case "PIN_NEEDED": return qsTr("This key wants its PIN.");
        case "PIN_WRONG": return qsTr("The PIN is wrong. After a few wrong ones, the key locks itself.");
        case "PIN_PAUSED": return qsTr("There were too many wrong PINs. Pull out the key and plug it in again.");
        case "PIN_BLOCKED": return qsTr("The key is locked after too many wrong PINs.");
        case "PIN_NOT_SET": return qsTr("This key has no PIN yet. Set one first, with the program of its maker or in a browser.");
        case "NOT_TOUCHED": return qsTr("The key was not touched in time, or did not know the finger.");
        case "UNKNOWN_HERE": return qsTr("There is no passkey for this server.");
        case "ALREADY": return qsTr("There is already a passkey for your account.");
        case "NONE_HERE": return qsTr("There is no passkey for this server on this device.");
        case "KEY_BROKEN": return qsTr("The passkey on this device cannot be used.");
        case "NOT_SAVED": return qsTr("The passkey could not be saved.") + " " + answer.text;
        case "NO_PASSKEYS": return qsTr("This server has no passkeys.");
        case "UNPROTECTED": return qsTr("This needs an encrypted connection.");
        case "LOGIN_REFUSED": return qsTr("The server refused the login.") + (answer.text ? " " + answer.text : "");
        case "TOO_MANY_PASSKEYS": return qsTr("The account has as many passkeys as the server allows.");
        case "RESET_UNAVAILABLE": return qsTr("This server cannot send a new password. Ask its operator.");
        case "DELIVERY_FAILED": return qsTr("The mail could not be sent. Try again later.");
        case "464": return /incorrect/i.test(answer.text) ? qsTr("The name or the password is wrong.") : answer.text;
        case "491": return qsTr("This operator may not log in from your address.");
        case "481": return qsTr("This needs operator rights.");
        case "NO_PRIVILEGE": return qsTr("Your role does not include the right “%1”.").arg(answer.text);
        case "ENTER_FIRST": return qsTr("Log in as an operator here first.");
        case "TOO_WIDE": return qsTr("The server asks back: this would hit yourself, or a large part of the people here.");
        case "401": return qsTr("Nobody with this name is online now.");
        case "402": return qsTr("The server does not know this name.");
        default: return answer.text || answer.code;
        }
    }

    /// Why something was not sent encrypted, in words.
    function unsealed(code, who) {
        switch (code) {
        case "off": return qsTr("This server does not carry encrypted messages at the moment. Nothing is sent without encryption here.");
        case "guest": return qsTr("Encrypted messages need an account.");
        case "starting": return qsTr("The encryption is starting…");
        case "failed": return qsTr("This device cannot encrypt messages.");
        case "pending": return qsTr("This device cannot read encrypted messages yet: another device of yours has to approve it.");
        case "removed": return qsTr("This device was removed from the encrypted messages of your account.");
        case "stranger": return qsTr("%1 is now another account than before: %2. Nothing is sent until you accept that.").arg(current.name).arg(who);
        case "no-account": return qsTr("Encryption needs an account at the other end, and %1 has none that is known.").arg(who || current.name);
        case "changed": return qsTr("The key of %1 has changed: a new start on their side, or somebody who wants to read along. Compare it before you go on.").arg(who);
        case "nobody": return qsTr("%1 has no device that can read encrypted messages.").arg(who);
        case "too-many": return qsTr("There are too many devices here for encrypted messages.");
        case "raw": return qsTr("The messages there are encrypted; this one would not be.");
        case "undecided": return qsTr("The server did not say whether this conversation is encrypted. Try again.");
        case "offline": return qsTr("There is no connection to the server now.");
        case "late": return qsTr("This waited for a connection for more than a day. It was not sent by itself any more.");
        default: return qsTr("The message could not be encrypted, so it was not sent.");
        }
    }
    /// What stands in place of a message that cannot be read.
    function sealedText(seal) {
        switch (seal) {
        case "waiting": return qsTr("Decrypting…");
        case "unknown": return qsTr("Encrypted message this device has no key for");
        case "foreign": return qsTr("Message that does not belong here: not shown");
        case "replay": return qsTr("A copy of an earlier message: not shown");
        case "broken": return qsTr("Encrypted message that cannot be read");
        default: return "";
        }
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

    function escaped(text) {
        return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    }

    /// The day it is now, so that what is called "Yesterday" changes with it.
    property real today: new Date().setHours(0, 0, 0, 0)
    readonly property Timer midnight: Timer {
        interval: 30000
        repeat: true
        triggeredOnStart: true
        running: ferrix.inFront
        onTriggered: ferrix.today = new Date().setHours(0, 0, 0, 0)
    }

    /// When something was, in a few letters.
    function when(ms) {
        const date = new Date(ms), now = new Date(today);
        if (date.toDateString() === now.toDateString())
            return time(ms);
        now.setDate(now.getDate() - 1);
        if (date.toDateString() === now.toDateString())
            return qsTr("Yesterday");
        if (Math.abs(now - date) < 5 * 86400000)
            return date.toLocaleDateString(locale(), "ddd");
        return date.toLocaleDateString(locale(), Locale.ShortFormat);
    }

    function dayTime(ms) {
        const date = new Date(ms);
        return date.toDateString() === new Date().toDateString() ? time(ms) : date.toLocaleString(locale(), Locale.ShortFormat);
    }

    function span(seconds) {
        if (seconds < 60)
            return qsTr("less than a minute");
        if (seconds < 3600)
            return qsTr("%1 min").arg(Math.floor(seconds / 60));
        if (seconds < 172800)
            return qsTr("%1 h").arg(Math.floor(seconds / 3600));
        return qsTr("%1 days").arg(Math.floor(seconds / 86400));
    }

    function day(ms) {
        const date = new Date(ms), now = new Date(today);
        if (date.toDateString() === now.toDateString())
            return qsTr("Today");
        now.setDate(now.getDate() - 1);
        if (date.toDateString() === now.toDateString())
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
        case "proxy":
            return words(qsTr("The proxy does not work"), qsTr("Check in the settings whether it is right, and whether the proxy or Tor is running. Ferrix does not go around it."));
        case "needs-proxy":
            return words(qsTr("This network needs a proxy"), qsTr("Set up Tor or another proxy in the settings. Ferrix does not connect without it."));
        case "password-missing":
            return words(qsTr("The password is missing"), qsTr("Enter it in the settings of the network."));
        case "certificate-missing":
            return words(qsTr("The certificate is missing"), qsTr("Choose one in the settings of the network, or log in another way."));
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
                text: qsTr("Nobody on the way can read along, not even somebody who records everything today and has a quantum computer later. The operator of the server can read your messages, except in conversations with message encryption.") };
        case "tls":
            return { name: qsTr("Encrypted to the server"), short: qsTr("TLS"), color: Theme.ok, icon: "lock",
                text: qsTr("Nobody on the way can read along. Somebody who records everything today could do so later with a quantum computer. The operator of the server can read your messages, except in conversations with message encryption.") };
        case "none":
            return { name: qsTr("Not encrypted"), short: qsTr("Unprotected"), color: Theme.error, icon: "unlock",
                text: qsTr("Everybody on the way can read and change everything.") };
        default:
            return { name: qsTr("No connection"), short: "", color: Theme.muted, icon: "lock",
                text: qsTr("There is no connection to the server now.") };
        }
    }
}
