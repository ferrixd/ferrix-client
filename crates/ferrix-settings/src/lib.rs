//! The settings file.
//!
//! It holds no passwords and no keys. Every setting in it has an effect; one
//! that is planned is not in it yet.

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
    /// Go on without a window when it is closed.
    pub background: bool,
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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Network {
    pub connection_timeout_seconds: u64,
    pub reconnect_max_delay_seconds: u64,
}

impl Default for Network {
    fn default() -> Self {
        Self { connection_timeout_seconds: 15, reconnect_max_delay_seconds: 120 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Security {
    pub minimum_tls_version: MinimumTls,
    pub post_quantum: PostQuantum,
    /// Whether a network may be set up without TLS at all.
    pub allow_plaintext: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Privacy {
    /// Tell others that you are writing.
    pub typing_indicators: bool,
    /// Tell the server what you have read, for your other devices.
    pub sync_read_markers: bool,
    /// Load pictures from other sites without asking. They then learn the
    /// address of this device.
    pub external_media: bool,
    /// Never let a server search: it would learn what is looked for.
    pub local_search: bool,
}

impl Default for Privacy {
    fn default() -> Self {
        Self { typing_indicators: true, sync_read_markers: true, external_media: false, local_search: false }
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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Storage {
    /// Days to keep messages on this device; 0 keeps them all.
    pub history_retention_days: u32,
}

impl Default for Storage {
    fn default() -> Self {
        Self { history_retention_days: 90 }
    }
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
        let Self { interface, network, .. } = &settings;
        let in_range = [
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
        ];
        match in_range.iter().find(|(_, ok, _)| !ok) {
            Some((name, _, range)) => Err(SettingsError::Invalid(format!("{name} must be {range}"))),
            None => Ok(settings),
        }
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
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
    }

    #[test]
    fn mistakes_are_reported() {
        for text in [
            "[security]\nminimum_tls_version = \"1.1\"",
            "[security]\nminimum_tls = \"1.3\"",
            "[interface]\nfont_size = 200",
            "[network]\nreconnect_max_delay_seconds = 0",
        ] {
            assert!(Settings::parse(text).is_err(), "{text}");
        }
    }
}
