//! Networks in a file, to take them to another device or to give them to
//! somebody. Passwords, keys and messages are never in it.

use serde::{Deserialize, Serialize};

use crate::NetworkConfig;

const KIND: &str = "ferrix-networks";
const VERSION: u32 = 1;

/// Nobody has more.
const MOST: usize = 200;

/// A network with its channels.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    #[serde(flatten)]
    pub config: NetworkConfig,
    pub channels: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct File {
    kind: String,
    version: u32,
    networks: Vec<Profile>,
}

/// Why a file has no networks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileError {
    /// It is something else.
    Foreign,
    TooNew,
    /// A network in it makes no sense.
    Invalid,
}

/// The text of a file with these networks.
#[must_use]
pub fn write(networks: Vec<Profile>) -> String {
    let networks = networks.into_iter().map(|mut profile| {
        // A file of this device means nothing elsewhere.
        profile.config.ca_file = None;
        profile
    });
    let file = File { kind: KIND.to_owned(), version: VERSION, networks: networks.collect() };
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// Reads such a file. It may come from somebody else.
///
/// # Errors
///
/// See [`ProfileError`].
pub fn read(text: &str) -> Result<Vec<Profile>, ProfileError> {
    #[derive(Deserialize)]
    struct Head {
        kind: String,
        version: u32,
    }
    let head: Head = serde_json::from_str(text).map_err(|_| ProfileError::Foreign)?;
    if head.kind != KIND {
        return Err(ProfileError::Foreign);
    }
    if head.version > VERSION {
        return Err(ProfileError::TooNew);
    }
    let mut file: File = serde_json::from_str(text).map_err(|_| ProfileError::Invalid)?;
    let one_word =
        |text: &str| !text.is_empty() && !text.contains(|c: char| c.is_whitespace() || c.is_control());
    let sane = |profile: &Profile| {
        let config = &profile.config;
        let texts = [&config.name, &config.realname, &config.account];
        one_word(&config.host)
            && config.port > 0
            && one_word(&config.nick)
            && texts.iter().all(|text| !text.contains(char::is_control))
            && profile.channels.iter().all(|name| one_word(name) && !name.contains(','))
    };
    if file.networks.len() > MOST || !file.networks.iter().all(sane) {
        return Err(ProfileError::Invalid);
    }
    for profile in &mut file.networks {
        // Nor may it name a file here.
        profile.config.ca_file = None;
    }
    Ok(file.networks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn networks_survive_without_what_is_private() {
        let config = NetworkConfig {
            host: "irc.example".into(),
            nick: "me".into(),
            ca_file: Some("/home/me/ca.pem".into()),
            ..NetworkConfig::default()
        };
        let text = write(vec![Profile { config: config.clone(), channels: vec!["#a".into()] }]);
        assert!(!text.contains("/home/me"));
        let read = read(&text).unwrap();
        assert_eq!(read[0].channels, ["#a"]);
        assert_eq!(read[0].config, NetworkConfig { ca_file: None, ..config });
    }

    #[test]
    fn strange_files_are_refused() {
        let file = |network: &str| {
            read(&format!(r#"{{"kind":"ferrix-networks","version":1,"networks":[{network}]}}"#))
        };
        assert!(file(r##"{"host":"h","nick":"n","channels":["#a"]}"##).is_ok());
        for wrong in [
            r#"{"host":"","nick":"n"}"#,
            r#"{"host":"h","nick":"a b"}"#,
            r#"{"host":"h\r\nQUIT","nick":"n"}"#,
            r##"{"host":"h","nick":"n","channels":["#a,#b"]}"##,
            r#"{"host":"h","nick":"n","port":"x"}"#,
        ] {
            assert_eq!(file(wrong), Err(ProfileError::Invalid), "{wrong}");
        }
        assert_eq!(read("{}"), Err(ProfileError::Foreign));
        assert_eq!(
            read(r#"{"kind":"ferrix-networks","version":9,"networks":[{"new":1}]}"#),
            Err(ProfileError::TooNew)
        );
        let sly = file(r#"{"host":"h","nick":"n","ca_file":"/etc/passwd"}"#).unwrap();
        assert_eq!(sly[0].config.ca_file, None);
    }
}
