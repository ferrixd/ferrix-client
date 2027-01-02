import QtQuick
import QtQuick.Layouts
import "."

// The settings. Each change is saved at once.
Dialog {
    id: dialog

    readonly property var settings: Ferrix.settings

    title: qsTr("Settings")
    preferredWidth: 810
    // The same on each page, so that nothing jumps.
    bodyHeight: 540

    readonly property string home: "https://github.com/ferrixd/ferrix-client"
    property string page: "look"
    readonly property var pages: [
        { page: "look", name: qsTr("Appearance") },
        { page: "general", name: qsTr("General") },
        { page: "notify", name: qsTr("Notifications") },
        { page: "privacy", name: qsTr("Privacy") },
        { page: "calls", name: qsTr("Calls") },
        { page: "net", name: qsTr("Connections") },
        { page: "security", name: qsTr("Security") },
        { page: "about", name: qsTr("About Ferrix") }
    ]
    onPageChanged: toTop()

    readonly property bool isProtected: Ferrix.overview.protected === true
    signal passphraseRequested(string goal)
    signal dataRequested

    readonly property var proxyNow: settings.network ? settings.network.proxy : { kind: "none", address: "", user: "", all: true }
    /// What is chosen here. It is used only once the address is there.
    property string proxyKind: "none"
    readonly property bool proxyFits: /^(\[[0-9a-fA-F:.]+\]|[^\s:\/@\[\]]+):\d{1,5}$/.test(proxyAddress.text.trim()) && Number(proxyAddress.text.trim().replace(/^.*:/, "")) > 0 && Number(proxyAddress.text.trim().replace(/^.*:/, "")) < 65536
    readonly property bool proxyChanged: proxyKind !== proxyNow.kind || proxyAddress.text.trim() !== proxyNow.address || proxyAll.checked !== proxyNow.all || proxyPassword.text !== "" || (proxyKind === "socks5" && proxyUser.text.trim() !== proxyNow.user)

    function useProxy(kind) {
        proxyKind = kind;
        if (kind === "none")
            Ferrix.change({ network: { proxy: Object.assign({}, proxyNow, { kind: "none" }) } });
        else if (!proxyAddress.text && kind === "tor")
            proxyAddress.text = "127.0.0.1:9050";
    }
    function saveProxy() {
        if (!proxyFits || !proxyChanged)
            return;
        // First the password, so that the first try has it already.
        if (proxyPassword.text || !proxyUser.text.trim())
            Ferrix.ask("proxy-password", { password: proxyPassword.text });
        proxyPassword.text = "";
        Ferrix.change({ network: { proxy: { kind: proxyKind, address: proxyAddress.text.trim(), user: proxyKind === "socks5" ? proxyUser.text.trim() : "", all: proxyAll.checked } } });
    }

    function paint(which, value) {
        const colors = Object.assign({}, settings.interface.colors);
        colors[which] = value;
        Ferrix.change({ interface: { colors: colors } });
    }
    function isClock(text) {
        return /^([01]\d|2[0-3]):[0-5]\d$/.test(text);
    }
    function saveQuiet(on) {
        const old = settings.general.quiet_hours;
        Ferrix.change({ general: { quiet_hours: { on: on, from: isClock(quietFrom.text) ? quietFrom.text : old.from, until: isClock(quietUntil.text) ? quietUntil.text : old.until } } });
    }

    onAboutToShow: {
        quietFrom.text = settings.general.quiet_hours.from;
        quietUntil.text = settings.general.quiet_hours.until;
        autostart.start = Ferrix.autostart();
        proxyKind = proxyNow.kind;
        proxyAddress.text = proxyNow.address;
        proxyUser.text = proxyNow.user;
        proxyPassword.text = "";
        proxyAll.checked = proxyNow.all;
    }
    onClosed: proxyPassword.text = ""

    component Page: ColumnLayout {
        property string page
        visible: dialog.page === page
        spacing: 14
        Layout.fillWidth: true
    }

    aside: Tabs { Layout.fillWidth: true; Layout.fillHeight: true; upright: true; tabs: dialog.pages; page: dialog.page; onChosen: page => dialog.page = page }
    header: Tabs { Layout.fillWidth: true; tabs: dialog.pages; page: dialog.page; onChosen: page => dialog.page = page }

    Page {
        page: "look"
        Choice {
            label: qsTr("Theme")
            value: dialog.settings.interface.theme
            options: [{ value: "system", name: qsTr("System") }, { value: "dark", name: qsTr("Dark") }, { value: "light", name: qsTr("Light") }, { value: "oled", name: qsTr("Black") }, { value: "high-contrast", name: qsTr("High contrast") }]
            onChosen: value => Ferrix.change({ interface: { theme: value } })
        }
        Choice {
            label: qsTr("Messages")
            value: dialog.settings.interface.layout
            options: [{ value: "modern", name: qsTr("Modern") }, { value: "compact", name: qsTr("Compact") }, { value: "classic", name: qsTr("Classic") }]
            onChosen: value => Ferrix.change({ interface: { layout: value } })
        }
        Toggle {
            visible: Ferrix.device.accent !== ""
            text: qsTr("Colors of the system")
            hint: qsTr("Buttons, headings and links look like the rest of this phone.")
            enabled: dialog.settings.interface.theme !== "high-contrast"
            checked: dialog.settings.mobile.system_colors
            onClicked: Ferrix.change({ mobile: { system_colors: checked } })
        }
        ColorField {
            label: qsTr("Color of buttons and headings")
            value: dialog.settings.interface.colors.accent
            suggestions: ["#FF8044", "#E0527A", "#9B7BFF", "#3E8EF7", "#1FA38A", "#C98A1B"]
            enabled: dialog.settings.interface.theme !== "high-contrast"
            onChosen: value => dialog.paint("accent", value)
        }
        ColorField {
            label: qsTr("Color of links")
            value: dialog.settings.interface.colors.links
            suggestions: ["#779CFF", "#5CD6C0", "#EE9BE3", "#FFB066"]
            enabled: dialog.settings.interface.theme !== "high-contrast"
            onChosen: value => dialog.paint("links", value)
        }
        ColorField {
            label: qsTr("Background")
            value: dialog.settings.interface.colors.background
            suggestions: ["#1B1F27", "#1A2431", "#241C2C", "#1B2620", "#FFFFFF", "#FBF6EC", "#EDF3F8"]
            enabled: dialog.settings.interface.theme !== "high-contrast"
            onChosen: value => dialog.paint("background", value)
        }
        Label {
            Layout.fillWidth: true
            text: qsTr("Ferrix makes your colors lighter or darker where they could not be read otherwise.")
            color: Theme.muted
            font.pixelSize: Theme.small
        }
        Choice {
            label: qsTr("Font size")
            value: dialog.settings.interface.font_size
            options: [12, 13, 15, 17, 20, 24].map(size => ({ value: size, name: String(size) }))
            onChosen: value => Ferrix.change({ interface: { font_size: value } })
        }
        Toggle {
            text: qsTr("Show who comes and goes")
            checked: dialog.settings.interface.show_join_part
            onClicked: Ferrix.change({ interface: { show_join_part: checked } })
        }
        Toggle {
            text: qsTr("Animations")
            hint: Ferrix.lessMotion ? qsTr("Your system asks for less motion, and so there are none now.") : ""
            checked: dialog.settings.interface.animations
            onClicked: Ferrix.change({ interface: { animations: checked } })
        }
        Toggle {
            text: qsTr("Show formatting (Markdown)")
            hint: qsTr("**bold**, _italic_, `code`, lists, tables and more.")
            checked: dialog.settings.interface.markdown === true
            onClicked: Ferrix.change({ interface: { markdown: checked } })
        }
        Toggle {
            text: qsTr("Show previews of links")
            hint: qsTr("They come from the server. Ferrix itself does not ask other sites.")
            checked: dialog.settings.interface.link_previews === true
            enabled: !Ferrix.strict
            onClicked: Ferrix.change({ interface: { link_previews: checked } })
        }
    }
    Page {
        page: "general"
        Choice {
            label: qsTr("Language")
            value: dialog.settings.general.language
            options: [{ value: "system", name: qsTr("System") }, { value: "de", name: "Deutsch" }, { value: "en", name: "English" }]
            onChosen: value => Ferrix.change({ general: { language: value } })
        }
        Toggle {
            visible: Ferrix.tray
            text: qsTr("Stay in the background when the window is closed")
            hint: qsTr("Ferrix goes on receiving messages then. The icon next to the clock brings it back, and ends it.")
            checked: dialog.settings.general.background === true
            onClicked: Ferrix.change({ general: { background: checked } })
        }
        Toggle {
            id: autostart
            property string start: "no"
            visible: start !== "no"
            text: qsTr("Start together with the computer")
            hint: Ferrix.tray ? qsTr("Without a window, only with the icon next to the clock.") : ""
            checked: start === "on"
            onClicked: start = Ferrix.setAutostart(checked)
        }
        Toggle {
            visible: Ferrix.device.phone
            text: qsTr("Load pictures on mobile data")
            hint: qsTr("Otherwise a picture is loaded when you tap it, unless there is a network without a limit.")
            checked: dialog.settings.mobile.download_on_mobile_data
            onClicked: Ferrix.change({ mobile: { download_on_mobile_data: checked } })
        }
        Choice {
            label: qsTr("Keep messages on this device")
            hint: qsTr("Older ones are deleted from this device when Ferrix starts, except for bookmarks. The server has its own rules.")
            value: dialog.settings.storage ? dialog.settings.storage.history_retention_days : 90
            options: [{ value: 7, name: qsTr("7 days") }, { value: 30, name: qsTr("30 days") }, { value: 90, name: qsTr("90 days") }, { value: 365, name: qsTr("1 year") }, { value: 0, name: qsTr("Always") }]
            onChosen: value => Ferrix.change({ storage: { history_retention_days: value } })
        }
        Choice {
            label: qsTr("Keep fetched pictures and files")
            hint: shelf < 0 ? qsTr("Encrypted, so that they need not be fetched again. What was not used for longest goes first.") : qsTr("Encrypted, so that they need not be fetched again. What was not used for longest goes first. Now there are %1 MB.").arg(Math.ceil(shelf / 1048576))
            property real shelf: -1
            readonly property bool wanted: dialog.visible
            onWantedChanged: if (wanted) Ferrix.ask("shelf", { clear: false })
            value: dialog.settings.storage.media_cache_mb
            options: [{ value: 0, name: qsTr("Never") }, { value: 100, name: "100 MB" }, { value: 500, name: "500 MB" }, { value: 2000, name: "2 GB" }, { value: 10000, name: "10 GB" }]
            onChosen: value => { Ferrix.change({ storage: { media_cache_mb: value } }); Ferrix.ask("shelf", { clear: false }); }
            id: shelves
        }
        Connections {
            target: Ferrix
            enabled: dialog.visible
            function onHappened(event) {
                if (event.what === "shelf")
                    shelves.shelf = event.bytes;
            }
        }
        TextButton { visible: shelves.shelf > 0; text: qsTr("Delete fetched files"); onClicked: Ferrix.ask("shelf", { clear: true }) }
        TextButton { text: qsTr("My data on this device…"); onClicked: { dialog.close(); dialog.dataRequested(); } }
    }
    Page {
        page: "notify"
        Choice {
            label: qsTr("Notifications")
            hint: qsTr("When somebody writes to you or names you, and you are not looking at Ferrix.")
            value: dialog.settings.general.notifications || "off"
            options: [{ value: "text", name: qsTr("With the text") }, { value: "sender", name: qsTr("Only who writes") }, { value: "off", name: qsTr("None") }]
            onChosen: value => Ferrix.change({ general: { notifications: value } })
        }
        Toggle {
            text: qsTr("With a tone")
            checked: dialog.settings.general.notification_sound === true
            enabled: dialog.settings.general.notifications !== "off"
            onClicked: {
                Ferrix.change({ general: { notification_sound: checked } });
                if (checked)
                    Ferrix.ask("chime", {});
            }
        }
        Toggle {
            text: qsTr("Quiet hours")
            hint: qsTr("No notifications between these times. The messages are in the inbox afterwards.")
            checked: dialog.settings.general.quiet_hours.on === true
            onClicked: dialog.saveQuiet(checked)
        }
        RowLayout {
            visible: dialog.settings.general.quiet_hours.on === true
            spacing: 12
            Layout.fillWidth: true
            Field {
                id: quietFrom
                label: qsTr("From")
                problem: dialog.isClock(text) ? "" : qsTr("A time such as 22:00")
                input.onEditingFinished: dialog.saveQuiet(true)
            }
            Field {
                id: quietUntil
                label: qsTr("Until")
                problem: dialog.isClock(text) ? "" : qsTr("A time such as 22:00")
                input.onEditingFinished: dialog.saveQuiet(true)
            }
        }
        Toggle {
            visible: Ferrix.device.phone
            text: qsTr("Notify me through a push service")
            hint: Ferrix.device.push.length === 0 ? qsTr("This needs an app that receives pushes, such as ntfy from F-Droid or the Play Store. Ferrix does not use the service of Google.") : qsTr("The server sends messages for you through an app on this phone. They are encrypted: the service learns when something comes, and not what. Each server must be able to do it.")
            enabled: checked || (Ferrix.device.push.length > 0 && dialog.settings.privacy.strict !== true)
            checked: dialog.settings.mobile.push
            onClicked: {
                if (checked)
                    Ferrix.askPerson("may-notify");
                Ferrix.change({ mobile: { push: checked } });
            }
        }
        Choice {
            visible: Ferrix.device.phone && dialog.settings.mobile.push && Ferrix.device.push.length > 1
            label: qsTr("The app that receives them")
            value: Ferrix.device.pushed
            options: Ferrix.device.push.map(service => ({ value: service.name, name: service.title }))
            onChosen: value => {
                Ferrix.askDevice("push-service", { name: value });
                Ferrix.readDevice();
                Ferrix.ask("push-anew", {});
            }
        }
        Toggle {
            visible: Ferrix.device.phone
            text: qsTr("Stay connected")
            hint: qsTr("Android shows that Ferrix runs, and it needs more power. With pushes, this is not needed.")
            checked: dialog.settings.mobile.stay_connected
            onClicked: {
                if (checked)
                    Ferrix.askPerson("may-notify");
                Ferrix.change({ mobile: { stay_connected: checked } });
            }
        }
    }
    Page {
        page: "privacy"
        Toggle {
            text: qsTr("Tell others as little as possible")
            hint: qsTr("Nobody sees that you write or what you have read, no picture in a message loads by itself, the search stays here, and notifications do not show the text. This does not make you anonymous: the server still knows your address, unless you use Tor.")
            checked: Ferrix.strict
            onClicked: Ferrix.change({ privacy: { strict: checked } })
        }
        Toggle {
            text: qsTr("Load pictures in messages by itself")
            hint: qsTr("From your own server. Otherwise each one waits for a click.")
            checked: !!dialog.settings.privacy && dialog.settings.privacy.load_pictures === true
            enabled: !Ferrix.strict
            onClicked: Ferrix.change({ privacy: { load_pictures: checked } })
        }
        Toggle {
            text: qsTr("Remove hidden details from pictures and videos that I share")
            hint: qsTr("Such as the place, the time and the camera. The picture itself stays as it is.")
            checked: dialog.settings.privacy.strip_metadata === true
            enabled: !Ferrix.strict
            onClicked: Ferrix.change({ privacy: { strip_metadata: checked } })
        }
        Toggle {
            text: qsTr("Show others that I am writing")
            checked: !!dialog.settings.privacy && dialog.settings.privacy.typing_indicators
            enabled: !Ferrix.strict
            onClicked: Ferrix.change({ privacy: { typing_indicators: checked } })
        }
        Toggle {
            text: qsTr("Share what I have read with my other devices")
            hint: qsTr("The server then knows it as well.")
            checked: !!dialog.settings.privacy && dialog.settings.privacy.sync_read_markers
            enabled: !Ferrix.strict
            onClicked: Ferrix.change({ privacy: { sync_read_markers: checked } })
        }
        Toggle {
            text: qsTr("Load pictures from other sites")
            hint: qsTr("Those sites then learn your IP address. Without this, Ferrix asks before each one.")
            checked: !!dialog.settings.privacy && dialog.settings.privacy.external_media === true
            enabled: !Ferrix.strict
            onClicked: Ferrix.change({ privacy: { external_media: checked } })
        }
        Toggle {
            text: qsTr("Search only on this device")
            hint: qsTr("Otherwise the servers that can do it search as well, and learn what you look for.")
            checked: !!dialog.settings.privacy && dialog.settings.privacy.local_search === true
            enabled: !Ferrix.strict
            onClicked: Ferrix.change({ privacy: { local_search: checked } })
        }
    }
    Page {
        page: "calls"
        Choice {
            label: qsTr("Who may call you")
            value: dialog.settings.calls ? dialog.settings.calls.from : "all"
            options: [{ value: "all", name: qsTr("Everybody") }, { value: "accounts", name: qsTr("People with an account") }, { value: "channels", name: qsTr("People from my channels") }, { value: "nobody", name: qsTr("Nobody") }]
            onChosen: value => Ferrix.change({ calls: { from: value } })
        }
        Toggle {
            text: qsTr("Play a tone when somebody calls")
            checked: !!dialog.settings.calls && dialog.settings.calls.ring
            onClicked: Ferrix.change({ calls: { ring: checked } })
        }
        Toggle {
            text: qsTr("Encrypt calls in channels from one end to the other")
            hint: qsTr("Calls between two people always are, if both programs can do it.")
            checked: !!dialog.settings.calls && dialog.settings.calls.encrypted
            onClicked: Ferrix.change({ calls: { encrypted: checked } })
        }
        CallDevices {}
    }
    Page {
        page: "net"
        Choice {
            label: qsTr("Proxy")
            hint: qsTr("Behind it, servers see its address and not yours. The names of the servers are looked up there as well. Calls are off on such a network, because they would show your address.")
            value: dialog.proxyKind
            options: [{ value: "none", name: qsTr("No proxy") }, { value: "tor", name: "Tor" }, { value: "socks5", name: "SOCKS5" }]
            onChosen: value => dialog.useProxy(value)
        }
        ColumnLayout {
            visible: dialog.proxyKind !== "none"
            spacing: 10
            Field {
                id: proxyAddress
                label: qsTr("Address of the proxy")
                placeholder: "127.0.0.1:9050"
                hint: dialog.proxyKind === "tor" ? qsTr("Tor has to run on this computer. The Tor Browser listens at 127.0.0.1:9150, the service at 127.0.0.1:9050. Each network gets its own way through Tor.") : ""
                problem: dialog.proxyFits || !text ? "" : qsTr("A host and a port, such as 127.0.0.1:9050")
                onAccepted: dialog.saveProxy()
            }
            RowLayout {
                visible: dialog.proxyKind === "socks5"
                spacing: 10
                Field { id: proxyUser; label: qsTr("User"); hint: qsTr("Empty if it wants none."); onAccepted: dialog.saveProxy() }
                Field { id: proxyPassword; label: qsTr("Password"); secret: true; placeholder: dialog.proxyNow.user ? qsTr("unchanged") : ""; onAccepted: dialog.saveProxy() }
            }
            Toggle {
                id: proxyAll
                text: qsTr("For all networks")
                hint: qsTr("Otherwise only for those that say so in their own settings.")
            }
            RowLayout {
                spacing: 10
                TextButton { text: qsTr("Use this proxy"); kind: "primary"; enabled: dialog.proxyFits && dialog.proxyChanged; onClicked: dialog.saveProxy() }
                Label { Layout.fillWidth: true; color: dialog.proxyChanged ? Theme.warning : Theme.ok; text: dialog.proxyChanged ? qsTr("Not in use yet.") : qsTr("In use.") }
            }
        }
        Label {
            Layout.fillWidth: true
            text: qsTr("These apply from the next connection on.")
            color: Theme.muted
            font.pixelSize: Theme.small
        }
        Toggle {
            text: qsTr("Connect only with protection against quantum computers")
            hint: qsTr("Servers that cannot do this cannot be used then. Otherwise it is used wherever the server can do it.")
            checked: !!dialog.settings.security && dialog.settings.security.post_quantum === "require"
            onClicked: Ferrix.change({ security: { post_quantum: checked ? "require" : "prefer" } })
        }
        Toggle {
            text: qsTr("Allow TLS 1.2 for old servers")
            checked: !!dialog.settings.security && dialog.settings.security.minimum_tls_version === "1.2"
            onClicked: Ferrix.change({ security: { minimum_tls_version: checked ? "1.2" : "1.3" } })
        }
        Toggle {
            text: qsTr("Allow connections without encryption")
            hint: qsTr("Only for networks that are set up without TLS. Everybody on the way can read and change everything there, also your password.")
            checked: !!dialog.settings.security && dialog.settings.security.allow_plaintext
            onClicked: Ferrix.change({ security: { allow_plaintext: checked } })
        }
    }
    Page {
        page: "security"
        Flow {
            Layout.fillWidth: true
            spacing: 8
            TextButton { text: dialog.isProtected ? qsTr("Change the passphrase…") : qsTr("Set a passphrase…"); onClicked: dialog.passphraseRequested("set") }
            TextButton { visible: dialog.isProtected; text: qsTr("Remove the passphrase…"); onClicked: dialog.passphraseRequested("remove") }
        }
        Toggle {
            visible: Ferrix.device.person !== "no"
            text: qsTr("Unlock with finger or face")
            hint: dialog.isProtected ? "" : qsTr("This needs a passphrase.")
            enabled: dialog.isProtected
            checked: Ferrix.device.person === "on"
            onClicked: {
                const on = checked;
                checked = Qt.binding(() => Ferrix.device.person === "on");
                if (on)
                    dialog.passphraseRequested("person");
                else
                    Ferrix.askPerson("person-off");
            }
        }
        Choice {
            label: qsTr("Lock Ferrix when nobody uses it")
            hint: dialog.isProtected ? qsTr("While it is locked, Ferrix is not connected, and its database is closed. This never happens during a call.") : qsTr("This needs a passphrase.")
            enabled: dialog.isProtected
            opacity: enabled ? 1 : 0.5
            value: dialog.settings.security ? dialog.settings.security.lock_after_minutes : 0
            options: [{ value: 0, name: qsTr("Never") }, { value: 5, name: qsTr("5 minutes") }, { value: 15, name: qsTr("15 minutes") }, { value: 60, name: qsTr("1 hour") }]
            onChosen: value => Ferrix.change({ security: { lock_after_minutes: value } })
        }
        Toggle {
            text: qsTr("Lock Ferrix after the device slept")
            enabled: dialog.isProtected
            checked: dialog.settings.security.lock_on_suspend === true
            onClicked: Ferrix.change({ security: { lock_on_suspend: checked } })
        }
    }
    Page {
        page: "about"
        RowLayout {
            Layout.fillWidth: true
            spacing: 18
            Logo { Layout.preferredWidth: size; Layout.preferredHeight: size }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                Label { Layout.fillWidth: true; text: "Ferrix " + Qt.application.version; font.pixelSize: Theme.title; font.weight: Font.Bold; Accessible.role: Accessible.Heading }
                Label { Layout.fillWidth: true; text: qsTr("IRC, at home on your device") }
                Label { Layout.fillWidth: true; text: qsTr("Free software under the MIT license or the Apache License 2.0"); color: Theme.muted; font.pixelSize: Theme.small }
            }
        }
        Flow {
            Layout.fillWidth: true
            spacing: 8
            TextButton { text: qsTr("What is new"); onClicked: Qt.openUrlExternally(dialog.home + "/releases") }
            TextButton { text: qsTr("Source code"); onClicked: Qt.openUrlExternally(dialog.home) }
            TextButton { text: qsTr("Report a problem"); onClicked: Qt.openUrlExternally(dialog.home + "/issues") }
        }
        Toggle {
            text: qsTr("Look for newer versions")
            hint: qsTr("Asks GitHub once a day, where Ferrix is made. It learns your address, unless you use a proxy, and nothing else. Ferrix never installs anything by itself.")
            checked: dialog.settings.general.look_for_updates === true
            onClicked: Ferrix.change({ general: { look_for_updates: checked } })
        }
        Flow {
            Layout.fillWidth: true
            spacing: 10
            TextButton {
                text: qsTr("Look now")
                onClicked: { news.text = qsTr("Looking …"); Ferrix.ask("newest", {}); }
            }
            Label { id: news; height: 36; verticalAlignment: Text.AlignVCenter }
        }
        Connections {
            target: Ferrix
            enabled: dialog.visible
            function onHappened(event) {
                if (event.what === "newest")
                    news.text = event.why ? qsTr("That did not work: %1").arg(event.why) : event.newer ? qsTr("There is a newer Ferrix: %1").arg(event.version) : event.version ? qsTr("You have the newest version, %1.").arg(event.mine) : qsTr("Nothing has been released yet. You have %1.").arg(event.mine);
            }
        }
    }
}
