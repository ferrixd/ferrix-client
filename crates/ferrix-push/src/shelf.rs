//! Where the subscriptions are kept.
//!
//! They are outside of the encrypted database, in a file that only Ferrix may
//! read: a push arrives while nobody is there to unlock anything. Who gets
//! the file can read later pushes, if they also get hold of those, and
//! nothing else.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::{fs, process};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Keys, News, PushError, read};

/// The subscription of one network.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// The name of the network, to say where a message is from.
    pub name: String,
    /// The key of the server that may push here.
    pub server_key: String,
    pub keys: Keys,
    /// Where the server sends to, once the push service has said so.
    #[serde(default)]
    pub endpoint: Option<String>,
}

/// The subscriptions of all networks, by the number of the network.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Shelf {
    #[serde(default)]
    entries: BTreeMap<i64, Entry>,
    /// Whether notifications may say who wrote, and what.
    #[serde(default)]
    pub show: bool,
}

fn place(dir: &Path) -> PathBuf {
    dir.join("push.json")
}

impl Shelf {
    /// What is there. A file that cannot be read counts as none: the next
    /// connection subscribes again.
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        fs::read(place(dir)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    /// Writes it in one piece.
    ///
    /// # Errors
    ///
    /// The directory cannot be written to.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let new = dir.join(format!("push.{}.new", process::id()));
        let _ = fs::remove_file(&new);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&new)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        fs::rename(&new, place(dir))
    }

    #[must_use]
    pub fn get(&self, network: i64) -> Option<&Entry> {
        self.entries.get(&network)
    }

    /// The networks with a subscription.
    pub fn networks(&self) -> impl Iterator<Item = i64> {
        self.entries.keys().copied()
    }

    /// Makes room for a network. With another key of the server, the old
    /// subscription is worth nothing, and begins anew.
    ///
    /// # Errors
    ///
    /// There is no randomness for keys.
    pub fn begin(&mut self, network: i64, name: &str, server_key: &str) -> Result<&Entry, PushError> {
        let same = self.entries.get(&network).is_some_and(|entry| entry.server_key == server_key);
        if !same {
            let keys = Keys::make()?;
            let entry =
                Entry { name: String::new(), server_key: server_key.to_owned(), keys, endpoint: None };
            self.entries.insert(network, entry);
        }
        let entry = self.entries.get_mut(&network).ok_or(PushError::Keys)?;
        name.clone_into(&mut entry.name);
        Ok(entry)
    }

    /// The push service says where it takes messages for a network. Returns
    /// whether that is one with a subscription, and an address that fits.
    pub fn set_endpoint(&mut self, network: i64, endpoint: Option<&str>) -> bool {
        let fits = endpoint.is_none_or(|endpoint| {
            endpoint.starts_with("https://")
                && endpoint.len() <= 400
                && endpoint.chars().all(|c| c.is_ascii_graphic())
        });
        match self.entries.get_mut(&network) {
            Some(entry) if fits => {
                entry.endpoint = endpoint.map(str::to_owned);
                true
            }
            _ => false,
        }
    }

    /// What the notification for a push says, as JSON: `{title, body, id,
    /// direct}` with the id of the conversation. `None` if it is not for this
    /// network, or nothing to tell about.
    #[must_use]
    pub fn notice(&self, network: i64, body: &[u8]) -> Option<String> {
        let entry = self.get(network)?;
        self.tell(network, entry, read(&entry.keys.open(body).ok()?)?)
    }

    fn tell(&self, network: i64, entry: &Entry, news: News) -> Option<String> {
        let direct = news.channel.is_none();
        let key = news.channel.as_ref().unwrap_or(&news.nick).to_lowercase();
        let (title, body) = if self.show {
            (
                news.channel.map_or(news.nick.clone(), |channel| format!("{} · {channel}", news.nick)),
                news.text,
            )
        } else {
            (entry.name.clone(), String::new())
        };
        let notice =
            json!({ "title": title, "body": body, "id": format!("{network}/{key}"), "direct": direct });
        Some(notice.to_string())
    }

    pub fn remove(&mut self, network: i64) -> Option<Entry> {
        self.entries.remove(&network)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_the_end_of_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::load(dir.path());
        let public = shelf.begin(3, "Example", "key").unwrap().keys.public().unwrap();
        assert!(shelf.set_endpoint(3, Some("https://push.example.org/abc")));
        assert!(!shelf.set_endpoint(4, Some("https://push.example.org/abc")));
        assert!(!shelf.set_endpoint(3, Some("http://push.example.org/abc")));
        assert!(!shelf.set_endpoint(3, Some("https://push.example.org/a b")));
        shelf.save(dir.path()).unwrap();

        let mut shelf = Shelf::load(dir.path());
        assert_eq!(shelf.get(3).unwrap().endpoint.as_deref(), Some("https://push.example.org/abc"));
        // The same server: nothing changes but the name.
        let entry = shelf.begin(3, "Other", "key").unwrap();
        assert_eq!((entry.keys.public().unwrap(), entry.name.as_str()), (public.clone(), "Other"));
        assert!(entry.endpoint.is_some());
        // Another key of the server needs another subscription.
        let entry = shelf.begin(3, "Other", "new key").unwrap();
        assert!(entry.endpoint.is_none());
        assert_ne!(entry.keys.public().unwrap(), public);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(place(dir.path())).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn says_only_what_the_person_allows() {
        let mut shelf = Shelf::default();
        shelf.begin(3, "Example", "key").unwrap();
        let tell = |shelf: &Shelf, line| {
            let notice = shelf.tell(3, shelf.get(3).unwrap(), read(line).unwrap()).unwrap();
            serde_json::from_str::<serde_json::Value>(&notice).unwrap()
        };
        let line = ":Bob!b@host PRIVMSG #Ferrix :hello";
        assert_eq!(
            tell(&shelf, line),
            json!({ "title": "Example", "body": "", "id": "3/#ferrix", "direct": false })
        );
        shelf.show = true;
        assert_eq!(
            tell(&shelf, line),
            json!({ "title": "Bob · #Ferrix", "body": "hello", "id": "3/#ferrix", "direct": false })
        );
        let notice = tell(&shelf, ":Bob!b@host PRIVMSG me :hello");
        assert_eq!(notice, json!({ "title": "Bob", "body": "hello", "id": "3/bob", "direct": true }));
        assert_eq!(shelf.notice(3, b"nothing"), None);
        assert_eq!(shelf.notice(4, b"nothing"), None);
    }

    #[test]
    fn a_damaged_file_is_like_none() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(place(dir.path()), b"{ nothing").unwrap();
        assert_eq!(Shelf::load(dir.path()).networks().count(), 0);
    }
}
