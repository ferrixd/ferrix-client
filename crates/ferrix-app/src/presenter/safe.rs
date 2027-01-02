//! The database as a whole: its lock, its passphrase, backups, and what goes
//! into files for other programs.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::{fs, mem};

use ferrix_core::profiles::{self, ProfileError};
use ferrix_core::vault::{self, Vault, VaultError};
use ferrix_core::{BufferKind, Certify, ClientCertificate, Command, Form, Safe};
use ferrix_settings::Settings;
use ferrix_storage::StorageError;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::{List, Presenter, Screen, Stage, calls};
use crate::files;
use crate::request::{Certificate, Id, Password, Written};

/// A file with networks is much smaller.
const MOST: u64 = 1024 * 1024;

fn phrase(password: Password) -> Zeroizing<String> {
    Zeroizing::new(password.0)
}

/// Why something was not done. The interface has words for it.
fn reason(error: &VaultError) -> Value {
    let why = match error {
        VaultError::TooShort => "short",
        VaultError::NoKeyStore => "no-key-store",
        VaultError::Storage(StorageError::WrongKey) => "wrong",
        VaultError::Storage(StorageError::Path) => "place",
        _ => return json!({ "why": "other", "detail": error.to_string() }),
    };
    json!({ "why": why })
}

fn other(error: &impl ToString) -> Value {
    json!({ "why": "other", "detail": error.to_string() })
}

/// The report on `about`; without a problem, it is done.
fn report(about: &str, result: Result<usize, Value>) -> Value {
    let (count, problem) = match result {
        Ok(count) => (count, Value::Null),
        Err(problem) => (0, problem),
    };
    json!({ "what": "safe", "about": about, "count": count, "problem": problem })
}

impl<S: Screen> Presenter<S> {
    fn tell(&mut self, about: &str, result: Result<usize, Value>) {
        self.screen.event(report(about, result).to_string());
    }

    /// Says where something was written.
    fn written(about: &str, path: &Path, count: usize) -> Value {
        let mut value = report(about, Ok(count));
        value["path"] = json!(path.display().to_string());
        let folder = path.parent().and_then(|folder| url::Url::from_file_path(folder).ok());
        value["folder"] = json!(folder.map(String::from).unwrap_or_default());
        value
    }

    /// Where to write to: a new file with the day in its name.
    fn target(&self, name: &str, end: &str) -> std::io::Result<PathBuf> {
        fs::create_dir_all(&self.paths.downloads)?;
        let now = ferrix_irc::time::render(ferrix_irc::time::now());
        let day = now.split('T').next().unwrap_or_default();
        let name = |number: &str| self.paths.downloads.join(format!("{name} {day}{number}.{end}"));
        let numbered = (2..).map(|number| name(&format!(" ({number})")));
        let free = std::iter::once(name("")).chain(numbered).find(|path| !path.exists());
        free.ok_or_else(|| std::io::ErrorKind::AlreadyExists.into())
    }

    /// Does something with the database without holding up the messages, one
    /// after the other.
    fn with_safe(
        &mut self,
        about: &'static str,
        end: &str,
        work: impl FnOnce(&Safe, &Path) -> Result<usize, StorageError> + Send + 'static,
    ) {
        let path = match self.target("Ferrix", end) {
            Ok(path) => path,
            Err(error) => return self.tell(about, Err(other(&error))),
        };
        let Some(safe) = self.safe.clone() else { return };
        self.finish_work();
        let found = self.found.clone();
        self.work = Some(std::thread::spawn(move || {
            let event = match work(&safe, &path) {
                Ok(count) => Self::written(about, &path, count),
                Err(error) => report(about, Err(reason(&error.into()))),
            };
            let _ = found.send(event);
        }));
    }

    pub(super) fn finish_work(&mut self) {
        if let Some(work) = self.work.take() {
            let _ = work.join();
        }
    }

    pub(super) fn back_up(&mut self, passphrase: Password) {
        if passphrase.0.chars().count() < vault::MIN_PASSPHRASE {
            return self.tell("back-up", Err(json!({ "why": "short" })));
        }
        let passphrase = phrase(passphrase);
        self.with_safe("back-up", "ferrix-backup", move |safe, path| {
            safe.back_up(path, &passphrase)?;
            Ok(0)
        });
    }

    pub(super) fn write_messages(&mut self, form: Written, only: Option<Id>) {
        let (form, end) = match form {
            Written::Text => (Form::Text, "txt"),
            Written::Json => (Form::Json, "jsonl"),
        };
        self.with_safe("messages", end, move |safe, path| {
            let only = only.as_ref().map(|Id(id)| (id.network, id.key.as_str()));
            safe.write_messages(path, form, only)
        });
    }

    /// Closes the database and forgets everything that was in it.
    pub(super) fn close(&mut self) {
        self.finish_work();
        self.audio.stop();
        self.audio.discard();
        self.studio = None;
        // It saves what it still has to, and ends the connections.
        self.engine = None;
        self.safe = None;
        self.updates = None;
        self.networks.clear();
        self.buffers.clear();
        self.network = None;
        self.adding = None;
        self.open = None;
        self.last.clear();
        self.turned.clear();
        self.messages.clear();
        self.drawn.clear();
        self.complete = false;
        self.members.clear();
        self.typing.clear();
        self.unread = 0;
        self.first_unread = None;
        self.hits.clear();
        self.profiles.clear();
        self.offers.clear();
        self.workflows.clear();
        self.uploads.clear();
        self.sound = None;
        self.film = None;
        self.recording = None;
        self.certificate = None;
        self.offered.clear();
        self.calls = calls::Calls::default();
        for list in
            [List::Networks, List::Conversations, List::Messages, List::Members, List::Hits, List::Marks]
        {
            self.show(list, Vec::new());
        }
        self.show_current();
        self.show_everywhere();
        self.show_bots();
        self.show_uploads();
        self.show_calls();
    }

    pub(super) fn lock(&mut self) {
        if self.stage != Stage::Ready {
            return;
        }
        // Without a passphrase, anybody could open it again.
        if !self.protected {
            return self.tell("lock", Err(json!({ "why": "no-passphrase" })));
        }
        self.close();
        self.stage = Stage::Locked { new: false };
        self.show_overview();
    }

    /// Sets a passphrase, or goes back to the key store of the system.
    pub(super) fn protect(&mut self, old: Option<Password>, new: Option<Password>) {
        let Some(safe) = self.safe.clone() else { return };
        self.finish_work();
        let dir = self.paths.data.clone();
        let result = (|| {
            if self.protected && !vault::is_passphrase(&dir, phrase(old.unwrap_or_default()))? {
                return Err(StorageError::WrongKey.into());
            }
            match new {
                Some(new) => vault::set_passphrase(&dir, &safe, phrase(new)).map(|()| true),
                None => vault::drop_passphrase(&dir, &safe).map(|()| false),
            }
        })();
        if let Ok(protected) = result {
            self.protected = protected;
            self.show_overview();
        }
        self.tell("protect", result.map(|_| 0).map_err(|error| reason(&error)));
    }

    /// Takes a backup in place of what is here, which has to be nothing.
    pub(super) fn restore(&mut self, address: &str, passphrase: Password) {
        let empty = match self.stage {
            Stage::Ready => self.networks.is_empty(),
            Stage::Locked { new } => new,
            _ => false,
        };
        let Some(path) = files::path(address).filter(|_| empty) else {
            return self.tell("restore", Err(json!({ "why": "place" })));
        };
        let was_open = self.stage == Stage::Ready;
        if was_open {
            self.close();
        }
        match vault::restore(&self.paths.data, &path, &phrase(passphrase)) {
            Ok((store, protected)) => {
                self.protected = protected;
                self.begin(store);
                self.tell("restore", Ok(0));
            }
            Err(error) => {
                if was_open {
                    self.open_vault();
                }
                self.tell("restore", Err(reason(&error)));
            }
        }
    }

    /// Deletes everything on this device, and begins anew.
    pub(super) fn wipe(&mut self) {
        if !matches!(self.stage, Stage::Ready | Stage::Locked { .. }) {
            return;
        }
        // So that nobody encrypts for this device any more.
        for network in &self.networks {
            self.send(Command::RemoveNetwork(network.id));
        }
        self.close();
        if let Err(error) = vault::wipe(&self.paths.data) {
            return self.fail(&error.to_string());
        }
        match fs::remove_file(&self.paths.settings) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return self.fail(&error.to_string());
            }
            _ => {}
        }
        self.stage = Stage::Starting;
        self.settings = Settings::default();
        self.start();
        self.tell("wipe", Ok(0));
    }

    /// Opens the database with the key of the system, or asks for the
    /// passphrase.
    pub(super) fn open_vault(&mut self) {
        self.protected = false;
        match vault::open(&self.paths.data) {
            Ok(Vault::Open(store)) => self.begin(*store),
            Ok(Vault::Locked { new }) => {
                self.stage = Stage::Locked { new };
                self.show_overview();
            }
            Err(error) => self.fail(&error.to_string()),
        }
    }

    // --- networks in files ---

    pub(super) fn write_networks(&mut self) {
        let all = self.networks.iter().map(|network| {
            let of = self.buffers.iter().filter(|b| b.id.network == network.id);
            let joined = of.filter(|b| b.kind == BufferKind::Channel && b.joined);
            profiles::Profile {
                config: network.config.clone(),
                channels: joined.map(|b| b.name.clone()).collect(),
            }
        });
        let all: Vec<_> = all.collect();
        let count = all.len();
        let result = self.target("Ferrix-Networks", "json").and_then(|path| {
            fs::write(&path, profiles::write(all))?;
            Ok(Self::written("networks", &path, count))
        });
        match result {
            Ok(event) => self.screen.event(event.to_string()),
            Err(error) => self.tell("networks", Err(other(&error))),
        }
    }

    /// Reads networks, for the person to choose from.
    pub(super) fn read_networks(&mut self, address: &str) {
        self.offered.clear();
        let text = files::path(address).ok_or_else(|| json!({ "why": "place" })).and_then(|path| {
            let mut text = String::new();
            let file = fs::File::open(path).map_err(|error| other(&error))?;
            // What is no text is no such file either.
            let read = file.take(MOST).read_to_string(&mut text);
            read.map_err(|_| json!({ "why": "foreign" }))?;
            Ok(text)
        });
        let read = text.and_then(|text| {
            profiles::read(&text).map_err(|error| {
                let why = match error {
                    ProfileError::Foreign => "foreign",
                    ProfileError::TooNew => "too-new",
                    ProfileError::Invalid => "invalid",
                };
                json!({ "why": why })
            })
        });
        let problem = match read {
            Ok(networks) => {
                self.offered = networks;
                Value::Null
            }
            Err(problem) => problem,
        };
        let networks = self.offered.iter().map(|profile| {
            let config = &profile.config;
            let same = |here: &ferrix_core::NetworkConfig| {
                (&here.host, here.port, &here.account) == (&config.host, config.port, &config.account)
            };
            json!({
                "name": config.name,
                "host": config.host,
                "port": config.port,
                "tls": config.tls,
                "nick": config.nick,
                "account": config.account,
                "channels": profile.channels,
                "known": self.networks.iter().any(|network| same(&network.config)),
            })
        });
        let networks: Vec<_> = networks.collect();
        let event = json!({ "what": "networks-read", "networks": networks, "problem": problem });
        self.screen.event(event.to_string());
    }

    /// Adds those of the networks that the person has chosen.
    pub(super) fn take_networks(&mut self, which: &[usize]) {
        for (at, profile) in mem::take(&mut self.offered).into_iter().enumerate() {
            if which.contains(&at) {
                self.adding.get_or_insert(self.latest_network());
                self.send(Command::AddNetwork {
                    config: profile.config,
                    password: Default::default(),
                    channels: profile.channels,
                    certificate: Certify::Keep,
                });
            }
        }
    }

    // --- client certificates ---

    /// Reads a certificate with its key, and keeps it until the network is
    /// saved.
    pub(super) fn read_certificate(&mut self, address: &str) {
        self.certificate = None;
        let read = files::path(address).ok_or_else(|| json!({ "why": "place" }));
        let read = read.and_then(|path| {
            ClientCertificate::read(&path).map_err(|error| {
                use ferrix_core::CertificateError;
                let why = match error {
                    CertificateError::NoCertificate => "no-certificate",
                    CertificateError::NoKey => "no-key",
                    _ => return other(&error),
                };
                json!({ "why": why })
            })
        });
        let (fingerprint, problem) = match read {
            Ok(certificate) => {
                let fingerprint = certificate.fingerprint().to_string();
                self.certificate = Some(certificate);
                (fingerprint, Value::Null)
            }
            Err(problem) => (String::new(), problem),
        };
        let event = json!({ "what": "certificate-read", "fingerprint": fingerprint, "problem": problem });
        self.screen.event(event.to_string());
    }

    pub(super) fn certify(&mut self, what: Certificate) -> Certify {
        match what {
            Certificate::Keep => Certify::Keep,
            Certificate::Make => Certify::Make,
            Certificate::Remove => Certify::Remove,
            Certificate::Chosen => self.certificate.take().map_or(Certify::Keep, Certify::Use),
        }
    }
}
