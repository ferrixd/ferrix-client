//! The settings file.
//!
//! It holds no passwords and no keys. Every setting in it has an effect; one
//! that is planned is not in it yet.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::{fs, io};

use ferrix_network::{MinimumTls, PostQuantum};
use serde::{Deserialize, Serialize};

/// All settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub general: General,
    pub interface: Interface,
    pub network: Network,
    pub security: Security,
    pub privacy: Privacy,
    pub calls: Calls,
    pub storage: Storage,
    pub mobile: Mobile,
    /// Other keys for an action, such as `switch = "Ctrl+G"`; empty for none.
    /// The interface knows the actions.
    pub keys: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// The language of the system.
    #[default]
    System,
    De,
    En,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
    Oled,
    HighContrast,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    #[default]
    Modern,
    Compact,
    Classic,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct General {
    pub language: Language,
    /// What the system shows when somebody writes to this person.
    pub notifications: Notifications,
    /// Play a tone with them.
    pub notification_sound: bool,
    pub quiet_hours: QuietHours,
    /// Go on without a window when it is closed.
    pub background: bool,
    /// Ask once a day whether there is a newer Ferrix.
    pub look_for_updates: bool,
    /// Whether the first steps have been shown.
    pub set_up: bool,
}

/// A part of each day without notifications, in the time of this device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QuietHours {
    pub on: bool,
    /// Such as `22:00`. It may end on the next day.
    pub from: String,
    pub until: String,
}

impl Default for QuietHours {
    fn default() -> Self {
        Self { on: false, from: "22:00".to_owned(), until: "07:00".to_owned() }
    }
}

/// Whether this is a time such as `07:30`.
fn is_clock(text: &str) -> bool {
    let fits = |part: &str, below: u8| {
        part.len() == 2
            && part.bytes().all(|b| b.is_ascii_digit())
            && part.parse::<u8>().is_ok_and(|number| number < below)
    };
    text.split_once(':').is_some_and(|(hour, minute)| fits(hour, 24) && fits(minute, 60))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Notifications {
    Off,
    /// Who writes, but not what.
    Sender,
    #[default]
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Interface {
    pub theme: Theme,
    pub layout: Layout,
    /// In pixels, from 10 to 32.
    pub font_size: u8,
    pub animations: bool,
    /// Show who joins, leaves and renames.
    pub show_join_part: bool,
    /// Show Markdown in messages as it is meant.
    pub markdown: bool,
    /// Show what the server found out about links.
    pub link_previews: bool,
    /// Whether the list of conversations is there, in a window with room.
    pub show_list: bool,
    /// How wide the list of conversations is, and what is at the other side.
    pub list_width: u16,
    pub side_width: u16,
    pub colors: Colors,
}

/// Colors in the place of those of the theme, as `#rrggbb`; empty for those
/// of the theme. What is written with them or on them is changed as far as
/// needed to be read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    pub background: String,
    /// For buttons and headings.
    pub accent: String,
    /// For links and what is chosen.
    pub links: String,
}

fn is_color(text: &str) -> bool {
    text.is_empty()
        || text
            .strip_prefix('#')
            .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

impl Default for Interface {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            layout: Layout::Modern,
            font_size: 15,
            animations: true,
            show_join_part: false,
            markdown: true,
            link_previews: true,
            show_list: true,
            list_width: 248,
            side_width: 280,
            colors: Colors::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Network {
    pub connection_timeout_seconds: u64,
    pub reconnect_max_delay_seconds: u64,
    pub proxy: Proxy,
}

/// What kind of proxy there is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyKind {
    #[default]
    None,
    Socks5,
    /// A SOCKS5 proxy that takes each network another way.
    Tor,
}

/// The way to the servers. Its password is with the other passwords, in the
/// database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Proxy {
    pub kind: ProxyKind,
    /// Such as `127.0.0.1:9050`.
    pub address: String,
    /// Empty if it wants none; not for Tor.
    pub user: String,
    /// Use it for every network that does not say otherwise.
    pub all: bool,
}

impl Default for Proxy {
    fn default() -> Self {
        Self { kind: ProxyKind::None, address: String::new(), user: String::new(), all: true }
    }
}

impl Proxy {
    /// Host and port, if the address makes sense.
    #[must_use]
    pub fn place(&self) -> Option<(&str, u16)> {
        let (host, port) = self.address.rsplit_once(':')?;
        let port = port.parse().ok().filter(|port| *port > 0)?;
        let strange = |c: char| c.is_whitespace() || c.is_control() || "/@".contains(c);
        let fits =
            !host.is_empty() && !host.contains(strange) && (host.starts_with('[') || !host.contains(':'));
        fits.then_some((host, port))
    }
}

impl Default for Network {
    fn default() -> Self {
        Self { connection_timeout_seconds: 15, reconnect_max_delay_seconds: 120, proxy: Proxy::default() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Security {
    pub minimum_tls_version: MinimumTls,
    pub post_quantum: PostQuantum,
    /// Whether a network may be set up without TLS at all.
    pub allow_plaintext: bool,
    /// Lock Ferrix when nobody has used it for so long; 0 never does. This
    /// needs a passphrase.
    pub lock_after_minutes: u32,
    /// Lock Ferrix when the device slept.
    pub lock_on_suspend: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Privacy {
    /// Do nothing that tells others more than it has to. See
    /// [`Settings::effective`].
    pub strict: bool,
    /// Tell others that you are writing.
    pub typing_indicators: bool,
    /// Tell the server what you have read, for your other devices.
    pub sync_read_markers: bool,
    /// Load pictures from other sites without asking. They then learn the
    /// address of this device.
    pub external_media: bool,
    /// Never let a server search: it would learn what is looked for.
    pub local_search: bool,
    /// Load the pictures in messages by itself, from wherever that is allowed.
    pub load_pictures: bool,
    /// Take out what pictures and videos tell about their making, such as the
    /// place, before they are shared.
    pub strip_metadata: bool,
}

impl Default for Privacy {
    fn default() -> Self {
        Self {
            strict: false,
            typing_indicators: true,
            sync_read_markers: true,
            external_media: false,
            local_search: false,
            load_pictures: true,
            strip_metadata: true,
        }
    }
}

/// Who one may be called by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Callers {
    #[default]
    All,
    /// Who is logged in.
    Accounts,
    /// Who shares a channel with this person.
    Channels,
    Nobody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Calls {
    /// Who may call.
    pub from: Callers,
    /// Start the calls of channels encrypted from one end to the other.
    /// Calls between two always are, if both can.
    pub encrypted: bool,
    /// Play a tone when somebody calls.
    pub ring: bool,
    /// The names of the devices; empty for those of the system.
    pub microphone: String,
    pub speaker: String,
    pub camera: String,
    /// When the microphone sends, while it is on.
    pub talk: Talk,
    /// How loud a voice has to be for `voice`, in percent.
    pub sensitivity: u8,
    /// How loud calls are, in percent.
    pub volume: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Talk {
    #[default]
    Always,
    /// While somebody speaks.
    Voice,
    /// While a key is held.
    Key,
}

impl Default for Calls {
    fn default() -> Self {
        Self {
            from: Callers::All,
            encrypted: true,
            ring: true,
            microphone: String::new(),
            speaker: String::new(),
            camera: String::new(),
            talk: Talk::Always,
            sensitivity: 8,
            volume: 100,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Storage {
    /// Days to keep messages on this device; 0 keeps them all.
    pub history_retention_days: u32,
    /// How many megabytes of fetched pictures and other files may stay on
    /// this device, encrypted; 0 keeps none.
    pub media_cache_mb: u32,
}

impl Default for Storage {
    fn default() -> Self {
        Self { history_retention_days: 90, media_cache_mb: 500 }
    }
}

/// What matters only on a phone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mobile {
    /// Let the servers send messages through a push service while Ferrix is
    /// not connected. The service learns when there is something, and not what.
    pub push: bool,
    /// Keep the connections while nobody looks at Ferrix.
    pub stay_connected: bool,
    /// Load pictures by itself also where the connection may cost something.
    pub download_on_mobile_data: bool,
    /// Take the colors of the system in place of those of the theme.
    pub system_colors: bool,
}

/// Why the settings could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the settings file is invalid: {0}")]
    Invalid(String),
}

impl Settings {
    /// Reads the file. One that does not exist gives the defaults.
    ///
    /// # Errors
    ///
    /// The file cannot be read or is invalid. The defaults are not used in
    /// that case: a typing error must not loosen `security`.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    /// Reads settings from TOML.
    ///
    /// # Errors
    ///
    /// The text is not valid TOML, or a setting has no such value.
    pub fn parse(text: &str) -> Result<Self, SettingsError> {
        let settings: Self = toml::from_str(text).map_err(|e| SettingsError::Invalid(e.to_string()))?;
        let Self { general, interface, network, security, calls, .. } = &settings;
        let (quiet, colors) = (&general.quiet_hours, &interface.colors);
        let in_range = [
            ("general.quiet_hours", is_clock(&quiet.from) && is_clock(&quiet.until), "times such as 22:00"),
            ("calls.sensitivity", (1..=100).contains(&calls.sensitivity), "1 to 100"),
            ("calls.volume", calls.volume <= 200, "0 to 200"),
            ("interface.list_width", (180..=480).contains(&interface.list_width), "180 to 480"),
            ("interface.side_width", (180..=600).contains(&interface.side_width), "180 to 600"),
            (
                "interface.colors",
                [&colors.background, &colors.accent, &colors.links].iter().all(|color| is_color(color)),
                "such as #3366cc",
            ),
            ("interface.font_size", (10..=32).contains(&interface.font_size), "10 to 32"),
            (
                "network.connection_timeout_seconds",
                (1..=300).contains(&network.connection_timeout_seconds),
                "1 to 300",
            ),
            (
                "network.reconnect_max_delay_seconds",
                (5..=3600).contains(&network.reconnect_max_delay_seconds),
                "5 to 3600",
            ),
            ("security.lock_after_minutes", security.lock_after_minutes <= 1440, "0 to 1440"),
            (
                "network.proxy.address",
                network.proxy.kind == ProxyKind::None || network.proxy.place().is_some(),
                "a host and a port, such as 127.0.0.1:9050",
            ),
        ];
        match in_range.iter().find(|(_, ok, _)| !ok) {
            Some((name, _, range)) => Err(SettingsError::Invalid(format!("{name} must be {range}"))),
            None => Ok(settings),
        }
    }

    /// The settings as they work. Those that the strict mode rules out are off,
    /// and are as before once it ends.
    #[must_use]
    pub fn effective(&self) -> Self {
        let mut all = self.clone();
        if all.privacy.strict {
            all.privacy = Privacy {
                strict: true,
                typing_indicators: false,
                sync_read_markers: false,
                external_media: false,
                local_search: true,
                load_pictures: false,
                strip_metadata: true,
            };
            all.interface.link_previews = false;
            all.mobile.push = false;
            if all.general.notifications == Notifications::Text {
                all.general.notifications = Notifications::Sender;
            }
        }
        all
    }

    /// The settings as TOML.
    ///
    /// # Errors
    ///
    /// Never for settings that can be read.
    pub fn to_toml(&self) -> Result<String, SettingsError> {
        toml::to_string_pretty(self).map_err(|e| SettingsError::Invalid(e.to_string()))
    }

    /// Writes the file. It is replaced as a whole, so that a crash cannot
    /// leave half of it.
    ///
    /// # Errors
    ///
    /// The file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        let text = self.to_toml()?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let new = path.with_extension("toml.new");
        let mut file = fs::File::create(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_strict() {
        let settings = Settings::parse("").unwrap();
        assert_eq!(settings.security.minimum_tls_version, MinimumTls::Tls13);
        assert!(!settings.security.allow_plaintext);
    }

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new").join("ferrix.toml");
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());
        let mut settings = Settings::default();
        settings.interface.theme = Theme::HighContrast;
        settings.security.minimum_tls_version = MinimumTls::Tls12;
        settings.keys.insert("find".into(), "Ctrl+Shift+,".into());
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
    }

    #[test]
    fn the_strict_mode_changes_nothing_for_good() {
        let mut settings = Settings::default();
        assert_eq!(settings.effective(), settings);
        settings.privacy.strict = true;
        settings.privacy.external_media = true;
        let now = settings.effective();
        assert!(!now.privacy.typing_indicators && !now.privacy.external_media && now.privacy.local_search);
        assert_eq!(now.general.notifications, Notifications::Sender);
        assert!(settings.privacy.external_media && settings.privacy.typing_indicators);
    }

    #[test]
    fn reads_the_address_of_a_proxy() {
        let place = |address: &str| {
            let proxy = Proxy { address: address.to_owned(), ..Proxy::default() };
            proxy.place().map(|(host, port)| (host.to_owned(), port))
        };
        assert_eq!(place("127.0.0.1:9050"), Some(("127.0.0.1".into(), 9050)));
        assert_eq!(place("[::1]:9050"), Some(("[::1]".into(), 9050)));
        for wrong in ["", "localhost", ":9050", "::1:9050", "a:0", "a:99999", "u@a:1"] {
            assert_eq!(place(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn mistakes_are_reported() {
        for text in [
            "[security]\nminimum_tls_version = \"1.1\"",
            "[security]\nminimum_tls = \"1.3\"",
            "[interface]\nfont_size = 200",
            "[network]\nreconnect_max_delay_seconds = 0",
            "[network.proxy]\nkind = \"tor\"",
            "[network.proxy]\nkind = \"socks5\"\naddress = \"socks5://127.0.0.1:1080\"",
            "[security]\nlock_after_minutes = 100000",
            "[general.quiet_hours]\nfrom = \"24:00\"",
            "[general.quiet_hours]\nuntil = \"7:+1\"",
            "[interface.colors]\naccent = \"red\"",
            "[interface]\nlist_width = 20",
        ] {
            assert!(Settings::parse(text).is_err(), "{text}");
        }
    }
}
