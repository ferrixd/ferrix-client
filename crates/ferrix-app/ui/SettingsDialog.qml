import QtQuick
import QtQuick.Layouts
import "."

// The settings. Each change is saved at once.
Dialog {
    id: dialog

    readonly property var settings: Ferrix.settings

    title: qsTr("Settings")
    preferredWidth: 620

    onAboutToShow: autostart.start = Ferrix.autostart()

    component Heading: Label {
        Layout.topMargin: 8
        font.pixelSize: Theme.large
        font.weight: Font.DemiBold
        color: Theme.primary
        Accessible.role: Accessible.Heading
    }

    Heading { text: qsTr("Appearance"); Layout.topMargin: 0 }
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
    Choice {
        label: qsTr("Font size")
        value: dialog.settings.interface.font_size
        options: [12, 13, 15, 17, 20, 24].map(size => ({ value: size, name: String(size) }))
        onChosen: value => Ferrix.change({ interface: { font_size: value } })
    }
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
        text: qsTr("Show who comes and goes")
        checked: dialog.settings.interface.show_join_part
        onClicked: Ferrix.change({ interface: { show_join_part: checked } })
    }
    Toggle {
        text: qsTr("Animations")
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
        onClicked: Ferrix.change({ interface: { link_previews: checked } })
    }
    Choice {
        label: qsTr("Notifications")
        hint: qsTr("When somebody writes to you or names you, and you are not looking at Ferrix.")
        value: dialog.settings.general.notifications || "off"
        options: [{ value: "text", name: qsTr("With the text") }, { value: "sender", name: qsTr("Only who writes") }, { value: "off", name: qsTr("None") }]
        onChosen: value => Ferrix.change({ general: { notifications: value } })
    }

    Heading { text: qsTr("Privacy") }
    Toggle {
        text: qsTr("Show others that I am writing")
        checked: !!dialog.settings.privacy && dialog.settings.privacy.typing_indicators
        onClicked: Ferrix.change({ privacy: { typing_indicators: checked } })
    }
    Toggle {
        text: qsTr("Share what I have read with my other devices")
        hint: qsTr("The server then knows it as well.")
        checked: !!dialog.settings.privacy && dialog.settings.privacy.sync_read_markers
        onClicked: Ferrix.change({ privacy: { sync_read_markers: checked } })
    }
    Toggle {
        text: qsTr("Load pictures from other sites")
        hint: qsTr("Those sites then learn your IP address. Without this, Ferrix asks before each one.")
        checked: !!dialog.settings.privacy && dialog.settings.privacy.external_media === true
        onClicked: Ferrix.change({ privacy: { external_media: checked } })
    }
    Toggle {
        text: qsTr("Search only on this device")
        hint: qsTr("Otherwise the servers that can do it search as well, and learn what you look for.")
        checked: !!dialog.settings.privacy && dialog.settings.privacy.local_search === true
        onClicked: Ferrix.change({ privacy: { local_search: checked } })
    }
    Choice {
        label: qsTr("Keep messages on this device")
        hint: qsTr("Older ones are deleted from this device when Ferrix starts, except for bookmarks. The server has its own rules.")
        value: dialog.settings.storage ? dialog.settings.storage.history_retention_days : 90
        options: [{ value: 7, name: qsTr("7 days") }, { value: 30, name: qsTr("30 days") }, { value: 90, name: qsTr("90 days") }, { value: 365, name: qsTr("1 year") }, { value: 0, name: qsTr("Always") }]
        onChosen: value => Ferrix.change({ storage: { history_retention_days: value } })
    }

    Heading { text: qsTr("Calls") }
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

    Heading { text: qsTr("Security") }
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
