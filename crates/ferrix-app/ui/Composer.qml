import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import "."

// Where messages are written.
ColumnLayout {
    id: composer

    /// Where the keyboard goes back to from here.
    property Item before: null

    /// The conversation the text belongs to.
    property string conversation: ""
    /// The message that is answered, or null.
    property var answers: null
    property string problem: ""
    /// What was sent last from here.
    property string last: ""
    readonly property alias input: input
    readonly property var suggestions: input.text.match(/^\/[^\s\/]*$/) ? Ferrix.commands(input.text.slice(1)) : []
    property int suggestion: 0
    /// The command of a bot that is being written, for its options.
    readonly property var calling: {
        const word = input.text.match(/^\/([^\s\/]+)\s/);
        return word ? Ferrix.commands(word[1]).find(c => c.bot && c.name.toLowerCase() === word[1].toLowerCase()) || null : null;
    }

    /// With a round button at the side, and everything larger.
    property bool phone: false

    signal sent
    signal cameraRequested

    spacing: 0
    onSuggestionsChanged: suggestion = 0

    Connections {
        target: Ferrix
        function onLocked() { input.text = ""; }
        function onHappened(event) {
            if (event.what !== "opened" || event.id === composer.conversation)
                return;
            composer.saveDraft();
            // Nobody should be recorded without seeing it.
            if (composer.recording)
                Ferrix.endRecording(false);
            composer.conversation = event.id;
            composer.answers = null;
            composer.problem = "";
            composer.last = "";
            input.text = event.draft;
            draftTimer.stop();
            input.cursorPosition = input.length;
            // On a phone, the keyboard would cover half of it.
            if (!Ferrix.touch)
                input.forceActiveFocus();
        }
    }

    /// Whether files can be shared here.
    readonly property bool canAttach: !!Ferrix.network && !!Ferrix.network.files && Ferrix.current.canWrite && Ferrix.current.kind !== "server"

    readonly property var recording: Ferrix.recording && Ferrix.recording.conversation === conversation ? Ferrix.recording : null

    function attach(files) {
        for (const file of files)
            Ferrix.ask("attach", { id: conversation, file: file.toString() });
    }

    FileDialog {
        id: fileDialog
        title: qsTr("Share files")
        fileMode: FileDialog.OpenFiles
        onAccepted: composer.attach(selectedFiles)
    }

    function saveDraft() {
        if (conversation)
            Ferrix.ask("draft", { id: conversation, text: input.text });
    }

    /// Puts the text of somebody into the field, marked as such.
    function quote(text) {
        insert((input.cursorPosition > 0 ? "\n" : "") + text.split("\n").map(line => "> " + line).join("\n") + "\n");
    }
    function insert(text) {
        input.forceActiveFocus();
        input.insert(input.cursorPosition, text);
    }

    /// Whether what stands here came from elsewhere, and begins with a
    /// command. Then nobody may have seen what it does.
    property bool foreign: false

    function send() {
        // The word that is being written belongs to it, also after the key Enter.
        Qt.inputMethod.commit();
        if (!input.text.trim())
            return;
        if (foreign && /^\/(?!\/)/.test(input.text) && !input.text.startsWith("/me ")) {
            foreign = false;
            problem = qsTr("This was pasted, and it is a command. Press Enter once more to run it.");
            return;
        }
        problem = Ferrix.check(input.text);
        if (problem)
            return;
        const isCommand = input.text.startsWith("/") && !input.text.startsWith("//") && !input.text.startsWith("/me ");
        if (isCommand && Ferrix.network && Ferrix.network.phase !== "online") {
            problem = qsTr("Commands need a connection. Your text stays here.");
            return;
        }
        if (calling && !Ferrix.current.canWrite) {
            problem = qsTr("You cannot write here now. Your text stays here.");
            return;
        }
        if (!isCommand && !Ferrix.current.canWrite && !Ferrix.current.canQueue) {
            problem = Ferrix.current.kind === "server" ? qsTr("Only commands can be sent here, such as /join.") : qsTr("You cannot write here now. Your text stays here.");
            return;
        }
        Ferrix.ask("send", { id: conversation, text: input.text, reply: answers ? answers.msgid : null });
        last = input.text;
        input.clear();
        answers = null;
        draftTimer.stop();
        saveDraft();
        sent();
    }

    /// Completes the command or the name before the cursor. False if there is
    /// nothing to complete.
    function complete() {
        if (suggestions.length > 0) {
            input.text = "/" + suggestions[suggestion].name + " ";
            input.cursorPosition = input.length;
            return true;
        }
        const before = input.text.slice(0, input.cursorPosition);
        const word = before.match(/\S+$/);
        if (!word)
            return false;
        const start = word[0].toLowerCase();
        for (let i = 0; i < Ferrix.members.size(); i++) {
            const nick = Ferrix.row(Ferrix.members, i).nick;
            if (nick.toLowerCase().startsWith(start)) {
                const from = before.length - start.length;
                input.remove(from, before.length);
                input.insert(from, nick + (from === 0 ? ": " : " "));
                return true;
            }
        }
        return false;
    }

    Timer {
        id: draftTimer
        interval: 1500
        onTriggered: composer.saveDraft()
    }
    Timer {
        id: typingTimer
        interval: 5000
        onTriggered: Ferrix.ask("typing", { active: false })
    }

    // --- commands that fit ---
    Rectangle {
        visible: composer.suggestions.length > 0
        Layout.fillWidth: true
        Layout.leftMargin: 14
        Layout.rightMargin: 14
        implicitHeight: Math.min(6, composer.suggestions.length) * 32 + 8
        radius: 10
        color: Theme.raised
        ListView {
            id: commands
            anchors.fill: parent
            anchors.margins: 4
            clip: true
            model: composer.suggestions
            currentIndex: composer.suggestion
            delegate: Pressable {
                id: command
                required property var modelData
                required property int index
                width: ListView.view.width
                height: 32
                Accessible.name: "/" + modelData.name
                background: Rectangle { radius: 7; color: command.index === composer.suggestion ? Theme.tint(Theme.secondary, 0.25) : "transparent" }
                contentItem: RowLayout {
                    spacing: 8
                    Label { text: "/" + command.modelData.name; font.weight: Font.DemiBold; leftPadding: 8 }
                    Label { text: command.modelData.usage; color: Theme.muted; font.pixelSize: Theme.small }
                    Label { text: Ferrix.about(command.modelData); color: Theme.muted; Layout.fillWidth: true; horizontalAlignment: Text.AlignRight; rightPadding: 8; font.pixelSize: Theme.small; elide: Text.ElideRight; wrapMode: Text.NoWrap }
                }
                onClicked: {
                    composer.suggestion = index;
                    composer.complete();
                    input.forceActiveFocus();
                }
            }
        }
    }

    // --- what the command of a bot needs ---
    Label {
        visible: !!composer.calling
        Layout.fillWidth: true
        Layout.leftMargin: 20
        Layout.rightMargin: 20
        color: Theme.muted
        font.pixelSize: Theme.small
        text: {
            if (!composer.calling)
                return "";
            const options = composer.calling.options.map(o => o.name + (o.required ? "*" : "") + (o.description ? " – " + o.description : "") + (o.choices.length ? " (" + o.choices.join(", ") + ")" : ""));
            return [qsTr("To the bot %1").arg(composer.calling.bot) + (composer.calling.private ? ", " + qsTr("only for you") : ""), ...options].join("\n");
        }
    }

    // --- the message that is answered ---
    RowLayout {
        visible: !!composer.answers
        Layout.fillWidth: true
        Layout.leftMargin: 20
        Layout.rightMargin: 14
        Icon { name: "reply"; size: 15; color: Theme.secondary }
        Label {
            Layout.fillWidth: true
            text: composer.answers ? qsTr("Answer to %1: %2").arg(composer.answers.nick).arg(composer.answers.text.replace(/\n/g, " ")) : ""
            color: Theme.muted
            font.pixelSize: Theme.small
            elide: Text.ElideRight
            wrapMode: Text.NoWrap
        }
        IconButton { symbol: "close"; size: 14; text: qsTr("Do not answer"); onClicked: composer.answers = null }
    }

    // --- files on their way ---
    Repeater {
        model: Ferrix.uploads.filter(u => u.conversation === composer.conversation)
        RowLayout {
            id: upload
            required property var modelData
            Layout.fillWidth: true
            Layout.leftMargin: 20
            Layout.rightMargin: 14
            spacing: 8
            Icon { name: "lock"; size: 14; color: Theme.muted }
            Label {
                Layout.fillWidth: true
                // What went wrong is there to be read.
                wrapMode: upload.modelData.problem ? Text.Wrap : Text.NoWrap
                elide: upload.modelData.problem ? Text.ElideNone : Text.ElideMiddle
                font.pixelSize: Theme.small
                color: upload.modelData.problem ? Theme.error : Theme.text
                text: upload.modelData.name + (upload.modelData.problem ? " – " + Ferrix.fileProblem(upload.modelData.problem) : "")
            }
            ProgressBar {
                visible: !upload.modelData.problem
                indeterminate: upload.modelData.total === 0
                to: Math.max(1, upload.modelData.total)
                value: upload.modelData.sent
                Layout.preferredWidth: 140
                Accessible.name: qsTr("Upload of %1").arg(upload.modelData.name)
            }
            TextButton {
                visible: !!upload.modelData.problem
                text: qsTr("Try again")
                onClicked: Ferrix.ask("retry-upload", { id: upload.modelData.id })
            }
            IconButton {
                symbol: "close"
                size: 14
                text: upload.modelData.problem ? qsTr("Discard") : qsTr("Cancel")
                onClicked: Ferrix.ask("cancel-upload", { id: upload.modelData.id })
            }
        }
    }

    Label {
        visible: text !== ""
        Layout.fillWidth: true
        Layout.leftMargin: 20
        Layout.rightMargin: 20
        text: composer.problem
        color: Theme.error
        font.pixelSize: Theme.small
        Accessible.role: Accessible.AlertMessage
    }

    Rectangle {
        id: field
        /// Buttons stand in the middle of the last line.
        function gap(height) {
            const line = input.contentHeight / Math.max(1, input.lineCount) + input.topPadding + input.bottomPadding + 12;
            return Math.round((Math.max(line, composer.phone ? mainButton.height : 0) - height) / 2);
        }
        Layout.fillWidth: true
        Layout.margins: composer.phone ? 8 : 14
        Layout.topMargin: 6
        Layout.rightMargin: composer.phone ? mainButton.width + 16 : 14
        implicitHeight: Math.max(composer.phone ? mainButton.height : 0, Math.min(scroll.contentHeight + 12, 200))
        radius: composer.phone ? 24 : 12
        color: Theme.raised
        border.width: input.activeFocus ? 1 : 0
        border.color: Theme.secondary

        ScrollView {
            id: scroll
            visible: !composer.recording
            anchors.left: attachButton.visible ? attachButton.right : parent.left
            anchors.right: smile.left
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            anchors.margins: 6
            anchors.leftMargin: composer.phone && attachButton.visible ? -4 : 6
            contentWidth: availableWidth
            TextArea {
                id: input
                wrapMode: TextArea.Wrap
                color: Theme.text
                placeholderTextColor: Theme.muted
                selectionColor: Theme.secondary
                selectedTextColor: Theme.background
                font.pixelSize: Theme.fontSize
                font.family: Theme.classic ? "monospace" : Qt.application.font.family
                textFormat: TextArea.PlainText
                background: null
                placeholderText: Ferrix.current.kind === "server" ? qsTr("Command, such as /join #channel") : (Ferrix.current.canQueue ? qsTr("Message to %1 (sent once there is a connection)") : Ferrix.current.secrecy && Ferrix.current.secrecy.on ? qsTr("Message to %1 (encrypted)") : qsTr("Message to %1")).arg(Ferrix.current.name)
                Accessible.name: placeholderText
                onTextChanged: {
                    composer.problem = "";
                    if (text === "")
                        composer.foreign = false;
                    if (!activeFocus)
                        return;
                    draftTimer.restart();
                    if (text === "/")
                        Ferrix.ask("want-commands", {});
                    // Commands are nobody else's business.
                    if (text && !text.startsWith("/")) {
                        Ferrix.ask("typing", { active: true });
                        typingTimer.restart();
                    } else if (typingTimer.running) {
                        typingTimer.stop();
                        Ferrix.ask("typing", { active: false });
                    }
                }
                Keys.onPressed: event => {
                    if (event.matches(StandardKey.Copy) && selectedText === "" && Ferrix.selected && Ferrix.selected.selectedText !== "") {
                        Ferrix.selected.copy();
                        event.accepted = true;
                        return;
                    }
                    // Text goes into the field, and a picture on its way.
                    if (event.matches(StandardKey.Paste) && !input.canPaste && composer.canAttach) {
                        Ferrix.ask("attach", { id: composer.conversation, file: null });
                        event.accepted = true;
                        return;
                    }
                    if (event.matches(StandardKey.Paste) && input.canPaste && (input.cursorPosition === 0 || input.selectedText === input.text))
                        composer.foreign = true;
                    const list = composer.suggestions.length;
                    if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                        if (event.modifiers & Qt.ShiftModifier)
                            return;
                        composer.send();
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Backtab || event.key === Qt.Key_Tab) {
                        // Without anything to complete it goes on, so that
                        // nobody with only a keyboard has to stay here.
                        const on = event.key === Qt.Key_Tab;
                        if (!on || !composer.complete())
                            (on ? smile : attachButton.visible ? attachButton : composer.before).forceActiveFocus(on ? Qt.TabFocusReason : Qt.BacktabFocusReason);
                        event.accepted = true;
                    } else if (list && (event.key === Qt.Key_Down || event.key === Qt.Key_Up) && !event.modifiers) {
                        composer.suggestion = (composer.suggestion + (event.key === Qt.Key_Down ? 1 : list - 1)) % list;
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Up && !event.modifiers && input.text === "" && composer.last) {
                        input.text = composer.last;
                        input.cursorPosition = input.length;
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Escape && composer.answers) {
                        composer.answers = null;
                        event.accepted = true;
                    }
                }
            }
        }
        // --- a voice message ---
        RowLayout {
            visible: !!composer.recording
            anchors.left: parent.left
            anchors.right: sendButton.visible ? sendButton.left : parent.right
            anchors.verticalCenter: parent.verticalCenter
            anchors.margins: 6
            spacing: 10
            IconButton { symbol: "trash"; text: qsTr("Discard the recording"); onClicked: Ferrix.endRecording(false) }
            Rectangle {
                implicitWidth: 10
                implicitHeight: 10
                radius: 5
                color: Theme.error
                Accessible.role: Accessible.StaticText
                Accessible.name: qsTr("Recording")
            }
            Label { text: composer.recording ? Ferrix.clock(composer.recording.time) : ""; Layout.preferredWidth: 42 }
            Row {
                Layout.fillWidth: true
                Layout.preferredHeight: 28
                spacing: 2
                clip: true
                Repeater {
                    model: composer.recording ? composer.recording.levels : []
                    Rectangle {
                        required property real modelData
                        width: 3
                        height: Math.max(3, modelData * 28)
                        y: (28 - height) / 2
                        radius: 1.5
                        color: Theme.secondary
                    }
                }
            }
        }
        IconButton {
            id: attachButton
            Keys.onBacktabPressed: composer.before.forceActiveFocus(Qt.BacktabFocusReason)
            Keys.onTabPressed: input.forceActiveFocus(Qt.TabFocusReason)
            visible: composer.canAttach && !composer.recording
            anchors.left: parent.left
            anchors.bottom: parent.bottom
            anchors.margins: 4
            anchors.bottomMargin: field.gap(height)
            symbol: "clip"
            text: qsTr("Share files")
            onClicked: composer.phone ? attachSheet.open() : attachments.popup(attachButton, 0, -attachments.height - 4)
            ActionMenu {
                id: attachments
                ActionItem { text: qsTr("Files…"); onTriggered: fileDialog.open() }
                ActionItem { text: qsTr("Photo from the camera…"); onTriggered: composer.cameraRequested() }
            }
        }
        IconButton {
            id: smile
            visible: !composer.recording
            anchors.right: sendButton.visible ? sendButton.left : parent.right
            anchors.rightMargin: sendButton.visible ? 0 : 4
            anchors.bottom: parent.bottom
            anchors.bottomMargin: field.gap(height)
            symbol: "smile"
            text: qsTr("Emoji")
            onClicked: emojis.open()
            EmojiMenu {
                id: emojis
                y: -height - 6
                x: parent.width - width
                onChosen: emoji => composer.insert(emoji)
            }
        }
        // An empty field has nothing to send, but room for a voice message.
        readonly property bool empty: input.text.trim() === "" && !input.inputMethodComposing
        readonly property bool voice: !composer.recording && composer.canAttach && input.text === "" && empty
        readonly property string go: voice ? qsTr("Record a voice message") : qsTr("Send")
        readonly property bool ready: voice || !!composer.recording || !empty
        function run() {
            if (composer.recording)
                Ferrix.endRecording(true);
            else if (voice)
                Ferrix.record(composer.conversation);
            else
                composer.send();
        }
        IconButton {
            id: sendButton
            visible: !composer.phone
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.margins: 4
            anchors.bottomMargin: field.gap(height)
            symbol: field.voice ? "microphone" : "send"
            text: field.go
            color: field.voice ? Theme.muted : Theme.primary
            enabled: field.ready
            onClicked: field.run()
        }
        // Beside the field. It never takes the focus: the keyboard stays.
        RoundButton {
            id: mainButton
            visible: composer.phone
            anchors.left: parent.right
            anchors.leftMargin: 8
            anchors.bottom: parent.bottom
            size: 48
            focusPolicy: Qt.TabFocus
            symbol: field.voice ? "microphone" : "send"
            text: field.go
            ground: field.voice || !field.ready ? Theme.raised : Theme.primary
            color: field.voice || !field.ready ? Theme.muted : Theme.primaryText
            enabled: field.ready
            onClicked: field.run()
        }
    }

    Sheet {
        id: attachSheet
        title: qsTr("Share files")
        SheetItem { tiled: true; symbol: "folder"; text: qsTr("Files…"); onClicked: { attachSheet.close(); fileDialog.open(); } }
        SheetItem { tiled: true; tone: Theme.primary; symbol: "video"; text: qsTr("Photo from the camera…"); onClicked: { attachSheet.close(); composer.cameraRequested(); } }
    }
}
