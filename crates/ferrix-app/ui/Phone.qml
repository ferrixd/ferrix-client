pragma Singleton

import QtQuick
import "."

// The calls: what goes on, and how it is shown.
Item {
    id: phone

    readonly property var calls: Ferrix.calls
    /// The call of this person, or null.
    readonly property var active: calls.active || null
    /// Changes only when another call begins or this one ends.
    readonly property string which: active ? active.network + "/" + active.peer : ""
    /// What the server of the open conversation can do with calls, or null.
    readonly property var here: Ferrix.network && Ferrix.network.phase === "online" ? calls.networks[Ferrix.network.id] || null : null
    /// The call that goes on in the open channel, or null.
    readonly property var inChannel: here && Ferrix.current.kind === "channel" ? here.channels.find(call => call.buffer === Ferrix.current.id) || null : null

    /// `top` above the messages, `full` instead of them, or `mini`.
    property string size: "top"
    /// `grid`, or `speaker` for whoever speaks.
    property string layout: "grid"
    /// The picture that stays large.
    property string pinned
    /// The picture that fills the screen.
    property string large
    property string speaker
    property int corner: 3
    property bool hidesMe: false
    property var hushed: ({})
    /// How loud somebody is, if not as they are.
    property var volumes: ({})
    /// The microphone only sends while a key is held.
    readonly property bool byKey: !!active && !!Ferrix.settings.calls && Ferrix.settings.calls.talk === "key"
    property bool talking: false
    /// The picture that has a window of its own, or nothing.
    property string apart
    property int seconds: 0

    /// Somebody wants to begin a call, after a look.
    signal previewWanted(var target)

    onWhichChanged: {
        size = "top";
        pinned = "";
        large = "";
        speaker = "";
        hidesMe = false;
        hushed = {};
        volumes = {};
        talking = false;
        apart = "";
    }
    onActiveChanged: {
        if (!active)
            return;
        const gone = key => key !== "" && !keys.includes(key) && !key.startsWith("me/");
        if (gone(pinned))
            pinned = "";
        if (gone(large))
            large = "";
        if (gone(apart))
            apart = "";
        const speaks = active.participants.find(person => person.speaking);
        if (speaks)
            speaker = speaks.sid;
        else if (!active.participants.some(person => person.sid === speaker))
            speaker = "";
        tick();
    }

    function tick() {
        seconds = active && active.since ? Math.max(0, Math.round((Date.now() - active.since) / 1000)) : 0;
    }
    Timer { running: !!phone.active && phone.active.since > 0; interval: 1000; repeat: true; onTriggered: phone.tick() }

    /// The names of all pictures of others, screens first.
    readonly property string names: {
        if (!active)
            return "";
        const people = active.participants;
        const screens = people.filter(person => person.screen).map(person => person.sid + "/screen");
        return screens.concat(people.map(person => person.sid + "/camera")).join("\n");
    }
    readonly property var keys: names ? names.split("\n") : []
    /// The one that is large, or nothing.
    readonly property string main: {
        if (pinned)
            return pinned;
        if (keys.length > 0 && keys[0].endsWith("/screen"))
            return keys[0];
        if (layout === "speaker" && keys.length > 1)
            return speaker && keys.includes(speaker + "/camera") ? speaker + "/camera" : keys[0];
        return "";
    }

    function person(sid) {
        if (!active)
            return {};
        if (sid === "me")
            return { nick: active.nick || "", audio: active.audio, video: active.video, screen: active.screen, muted: active.muted, hand: active.hand, speaking: active.speaking };
        return active.participants.find(person => person.sid === sid) || {};
    }
    function color(nick) {
        const member = Ferrix.memberOf(nick);
        if (member && member.color !== undefined)
            return member.color;
        const person = active && active.participants.find(person => person.nick === nick);
        const ring = calls.ringing.find(ring => ring.from === nick);
        return person ? person.color : ring ? ring.color : 0;
    }

    function act(call) {
        if (active)
            Ferrix.ask("call", { network: active.network, call: call });
    }
    function hush(sid, on) {
        const all = Object.assign({}, hushed);
        all[sid] = on;
        hushed = all;
        act({ call: "hush", sid: sid, on: on });
    }
    function volume(sid, volume) {
        const all = Object.assign({}, volumes);
        all[sid] = volume;
        volumes = all;
        act({ call: "volume", sid: sid, volume: volume });
    }
    function talk(on) {
        if (!byKey || on === talking)
            return;
        talking = on;
        act({ call: "talk", on: on });
    }
    function toggleAudio() {
        if (active && !active.muted)
            act({ call: "audio", on: !active.audio });
    }
    function toggleVideo() {
        act({ call: "video", on: !active.video });
    }
    function toggleHand() {
        act({ call: "hand", up: !active.hand });
    }

    /// Begins or joins a call in the open conversation.
    function callPerson(nick, video) {
        if (here)
            previewWanted({ network: Ferrix.network.id, kind: "place", nick: nick, name: nick, video: video });
    }
    /// Takes a call that rings.
    function answer(ring, video) {
        Ferrix.ask("call", { network: ring.network, call: { call: "accept", id: ring.id, audio: true, video: video } });
        // Where the call will be shown.
        if (ring.buffer)
            Ferrix.open(ring.buffer);
        else if (!ring.channel)
            Ferrix.ask("send", { id: ring.network + "/", text: "/msg " + ring.from, reply: null });
    }
    function begin(video) {
        const current = Ferrix.current;
        if (!here)
            return;
        if (inChannel)
            previewWanted({ network: Ferrix.network.id, kind: "join", id: inChannel.id, name: inChannel.channel, video: video });
        else if (current.kind === "channel")
            previewWanted({ network: Ferrix.network.id, kind: "start", channel: current.name, name: current.name, video: video });
        else if (current.kind === "direct")
            previewWanted({ network: Ferrix.network.id, kind: "place", nick: current.name, name: current.name, video: video });
    }

    function length(seconds) {
        const two = number => String(number).padStart(2, "0");
        const hours = Math.floor(seconds / 3600);
        return (hours ? hours + ":" + two(Math.floor(seconds / 60) % 60) : Math.floor(seconds / 60)) + ":" + two(seconds % 60);
    }
    readonly property string status: {
        if (!active)
            return "";
        switch (active.status) {
        case "outgoing": return active.rings ? qsTr("It rings…") : qsTr("Calling…");
        case "connecting": return qsTr("Connecting…");
        case "reconnecting": return qsTr("Connecting again…");
        default: return active.group && active.participants.length === 0 ? qsTr("Nobody else is here yet") : length(seconds);
        }
    }

    /// Why a call is over, in words; empty if that is clear.
    function ended(peer, reason) {
        switch (reason) {
        case "hangup": return qsTr("The call with %1 is over.").arg(peer);
        case "left": return "";
        case "rejected": return qsTr("%1 declined the call.").arg(peer);
        case "busy": return qsTr("%1 is in another call.").arg(peer);
        case "unavailable": return qsTr("%1 cannot be reached now.").arg(peer);
        case "unanswered": return qsTr("%1 does not answer.").arg(peer);
        case "cancelled": return qsTr("%1 hung up.").arg(peer);
        case "answered-elsewhere": return qsTr("Answered on another device.");
        case "rejected-elsewhere": return qsTr("Declined on another device.");
        case "timeout": return qsTr("The call has reached its time limit.");
        case "lost": return qsTr("The connection to the call was lost.");
        case "gone": return qsTr("%1 went offline.").arg(peer);
        case "kicked": case "banned": return qsTr("You were removed from the call.");
        case "ended": case "empty": return qsTr("The call in %1 is over.").arg(peer);
        case "moved": return qsTr("The call goes on on another device.");
        case "disabled": return qsTr("Calls were turned off on this server.");
        case "parted": case "not-on-channel": return qsTr("You left the channel and its call.");
        case "e2ee": return qsTr("The call could not be encrypted and has ended.");
        case "replaced": return qsTr("The call in %1 goes on in another call.").arg(peer);
        case "split": return qsTr("The server with the call in %1 cannot be reached.").arg(peer);
        default: return qsTr("The call has failed.");
        }
    }
    /// What went wrong with a call, in words.
    function problem(code) {
        switch (code) {
        case "account-required": return qsTr("Calls need an account. Log in first.");
        case "not-permitted": case "not-allowed": return qsTr("You may not do that here.");
        case "full": return qsTr("The call is full.");
        case "banned": return qsTr("You were removed from this call.");
        case "server-unavailable": return qsTr("The media server cannot be reached. Try again later.");
        case "rate-limited": return qsTr("Too many calls. Try again in a minute.");
        case "no-such-call": return qsTr("This call is over.");
        case "not-on-channel": return qsTr("Join the channel first.");
        case "unavailable": return qsTr("This person cannot be called now.");
        case "user-not-on-channel": return qsTr("They have to join the channel first.");
        case "muted": return qsTr("A moderator has muted you.");
        case "unmuted": return qsTr("You may speak again. Turn on your microphone when you want to.");
        case "invited": return qsTr("The invitation was sent.");
        case "limit": return qsTr("The server cannot have more calls now.");
        case "relay-unavailable": return qsTr("There is no relay for this call now. Try again later.");
        case "encryption-required": return qsTr("Calls have to be encrypted on this server.");
        case "encryption-failed": return qsTr("The encryption of the call has failed.");
        case "peer-cannot-encrypt": return qsTr("The other side cannot encrypt calls, and this server wants that.");
        case "too-large": return qsTr("The data for the call is too large to send.");
        default: return qsTr("The call could not be set up.");
        }
    }
    function trouble(device, detail) {
        switch (device) {
        case "camera": return qsTr("The camera does not work: %1").arg(detail);
        case "screen": return qsTr("The screen cannot be shown any more: %1").arg(detail);
        default: return qsTr("The sound device does not work: %1").arg(detail);
        }
    }
}
