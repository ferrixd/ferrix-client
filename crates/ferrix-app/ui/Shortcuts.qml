pragma Singleton
import QtQuick
import "."

// The keys for what Ferrix does, as it comes or as the person has chosen.
QtObject {
    id: shortcuts

    /// Everything that can have a key of its own.
    readonly property var all: [
        { id: "switch", keys: ["Ctrl+K"], name: qsTr("Switch the conversation") },
        { id: "actions", keys: ["Ctrl+P"], name: qsTr("All actions") },
        { id: "find", keys: ["Ctrl+F"], name: qsTr("Search here") },
        { id: "find-everywhere", keys: ["Ctrl+Shift+F"], name: qsTr("Search everywhere") },
        { id: "inbox", keys: ["Ctrl+J"], name: qsTr("Inbox: unread, mentions, bookmarks") },
        { id: "list", keys: ["Ctrl+Shift+L"], name: qsTr("Show or hide the list of conversations") },
        { id: "previous", keys: ["Alt+Up", "Ctrl+Shift+Tab", "Ctrl+Backtab"], name: qsTr("Previous conversation") },
        { id: "next", keys: ["Alt+Down", "Ctrl+Tab"], name: qsTr("Next conversation") },
        { id: "previous-unread", keys: ["Alt+Shift+Up"], name: qsTr("Previous unread conversation") },
        { id: "next-unread", keys: ["Alt+Shift+Down"], name: qsTr("Next unread conversation") },
        { id: "join", keys: ["Ctrl+T"], name: qsTr("Join or write to somebody") },
        { id: "close", keys: ["Ctrl+W"], name: qsTr("Close conversation") },
        { id: "add-network", keys: ["Ctrl+N"], name: qsTr("Add a network") },
        { id: "settings", keys: ["Ctrl+,"], name: qsTr("Settings") },
        { id: "lock", keys: ["Ctrl+L"], name: qsTr("Lock Ferrix") },
        { id: "help", keys: ["Ctrl+/", "Ctrl+Shift+7"], name: qsTr("Keys and commands") },
        { id: "microphone", keys: ["Alt+M"], name: qsTr("In a call: microphone") },
        { id: "talk", keys: ["F9"], name: qsTr("In a call: hold to talk") },
        { id: "camera", keys: ["Alt+V"], name: qsTr("In a call: camera") },
        { id: "hand", keys: ["Alt+H"], name: qsTr("In a call: raise a hand") }
    ]
    readonly property var chosen: Ferrix.settings.keys || ({})
    /// The keys by the action. An action may have none.
    readonly property var now: {
        const now = {};
        for (const action of all)
            now[action.id] = typeof chosen[action.id] !== "string" ? action.keys : chosen[action.id] ? [chosen[action.id]] : [];
        return now;
    }

    // What writing texts needs, and what always means the same.
    readonly property var taken: ["Ctrl+A", "Ctrl+B", "Ctrl+C", "Ctrl+I", "Ctrl+V", "Ctrl+X", "Ctrl+Y", "Ctrl+Z", "Ctrl+Shift+Z", "Ctrl+Left", "Ctrl+Right", "Ctrl+Home", "Ctrl+End", "Alt+F4"]
    readonly property var names: {
        const names = {};
        names[Qt.Key_Up] = "Up";
        names[Qt.Key_Down] = "Down";
        names[Qt.Key_Left] = "Left";
        names[Qt.Key_Right] = "Right";
        names[Qt.Key_Home] = "Home";
        names[Qt.Key_End] = "End";
        names[Qt.Key_Insert] = "Ins";
        names[Qt.Key_Delete] = "Del";
        names[Qt.Key_Space] = "Space";
        names[Qt.Key_Return] = "Return";
        names[Qt.Key_Tab] = "Tab";
        names[Qt.Key_Backtab] = "Tab";
        return names;
    }

    /// What a key of the keyboard is called, or nothing for one that only goes
    /// with others.
    function read(event) {
        let name = names[event.key] || "";
        if (event.key >= Qt.Key_F1 && event.key <= Qt.Key_F24)
            name = "F" + (event.key - Qt.Key_F1 + 1);
        else if (!name && event.key > 0x20 && event.key < 0x100)
            name = String.fromCharCode(event.key);
        if (!name)
            return "";
        const held = [[Qt.ControlModifier, "Ctrl"], [Qt.MetaModifier, "Meta"], [Qt.AltModifier, "Alt"], [Qt.ShiftModifier, "Shift"]];
        return held.filter(one => event.modifiers & one[0]).map(one => one[1] + "+").join("") + name;
    }
    /// Why an action cannot have these keys, or nothing.
    function problem(id, keys) {
        if (!/^(F\d+|.*(Ctrl|Alt|Meta)\+.+)$/.test(keys))
            return qsTr("This would be in the way when you write. Hold Ctrl or Alt as well.");
        if (taken.includes(keys))
            return qsTr("These keys are for writing texts.");
        const other = all.find(action => action.id !== id && now[action.id].includes(keys));
        return other ? qsTr("These keys are already for: %1").arg(other.name) : "";
    }
    /// `null` is as it came; no keys turn it off.
    function choose(id, keys) {
        const change = {};
        change[id] = keys;
        Ferrix.change({ keys: change });
    }
    /// As it came, unless another action has the keys by now: then it says so.
    function back(id) {
        const trouble = all.find(action => action.id === id).keys.map(keys => problem(id, keys)).find(text => text !== "");
        if (!trouble)
            choose(id, null);
        return trouble || "";
    }
    function reset() {
        const change = {};
        for (const id in chosen)
            change[id] = null;
        Ferrix.change({ keys: change });
    }
    /// The first of its keys, as people write them.
    function shown(id) {
        const arrows = { Up: "↑", Down: "↓", Left: "←", Right: "→" };
        const keys = (now[id][0] || "").replace(/(Up|Down|Left|Right)$/, arrow => arrows[arrow]);
        // Qt means other keys on a Mac.
        if (Qt.platform.os === "osx")
            return keys.replace("Meta+", "⌃").replace("Ctrl+", "⌘").replace("Alt+", "⌥").replace("Shift+", "⇧");
        return keys.replace("Ctrl+", qsTr("Ctrl") + "+").replace("Shift+", qsTr("Shift") + "+");
    }
    /// A hint with the keys in it.
    function hint(text, id) {
        const keys = shown(id);
        return keys ? text + " (" + keys + ")" : text;
    }
}
