//! Files on their way to a server and from there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ferrix_files::container::{self, ContainerError};
use ferrix_files::metadata;
use ferrix_files::{Link, MAX_BYTES, Opened, TransferError, Transport, picture, type_of};
use ferrix_irc::time;
use ferrix_network::{ConnectError, TlsPolicy};
use ferrix_storage::{Shelved, StorageError};
use serde::Serialize;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinHandle;

use super::cache::Shelf;
use super::{BufferId, Dirty, State, Update};

/// How many files are fetched at the same time.
const AT_ONCE: usize = 4;
/// How much of what was fetched is kept in memory.
const KEPT: usize = 96 * 1024 * 1024;
/// Faces are uploaded as squares of this size.
const FACE: u32 = 256;

/// Where a file comes from.
#[derive(Debug, Clone)]
pub enum Source {
    Path(PathBuf),
    Data { name: String, mime: String, data: Arc<Vec<u8>> },
}

impl Source {
    fn name(&self) -> String {
        match self {
            Self::Path(path) => {
                path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            }
            Self::Data { name, .. } => name.clone(),
        }
    }

    fn read(&self) -> Result<Opened, FileProblem> {
        match self {
            Self::Path(path) => {
                let unreadable = |error: std::io::Error| FileProblem::new("unreadable", &error.to_string());
                let about = std::fs::metadata(path).map_err(unreadable)?;
                if !about.is_file() {
                    return Err(FileProblem::new("unreadable", ""));
                }
                if about.len() > MAX_BYTES as u64 {
                    return Err(FileProblem::new("too-large", ""));
                }
                let name = self.name();
                let content = std::fs::read(path).map_err(unreadable)?;
                Ok(Opened { mime: type_of(&name).to_owned(), name, content })
            }
            Self::Data { name, mime, data } => {
                Ok(Opened { name: name.clone(), mime: mime.clone(), content: data.to_vec() })
            }
        }
    }
}

/// What an upload is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    /// The link goes into a conversation; `voice` is the length and the
    /// waveform of a voice message.
    Message { buffer: BufferId, voice: Option<String> },
    /// The picture of this person in a network.
    Face { network: i64 },
}

impl Purpose {
    const fn network(&self) -> i64 {
        match self {
            Self::Message { buffer, .. } => buffer.network,
            Self::Face { network } => *network,
        }
    }
}

/// An upload, for the interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadView {
    pub id: u64,
    #[serde(skip)]
    pub purpose: Purpose,
    pub name: String,
    /// Bytes that are gone, and all of them; 0 while it is encrypted.
    pub sent: usize,
    pub total: usize,
    pub problem: Option<FileProblem>,
}

/// What to do with a file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Want {
    /// A picture with sides of at most so many pixels.
    Picture(u32),
    /// A square picture of a person.
    Face(u32),
    /// The file, in this directory.
    Save(PathBuf),
    /// Everything that is in it, to play it.
    Content,
}

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    Picture { name: String, picture: picture::Picture },
    Saved(PathBuf),
    Content(Arc<Opened>),
}

/// Why it did not work: a short word, and what the server or system said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileProblem {
    pub why: &'static str,
    pub text: String,
}

impl FileProblem {
    fn new(why: &'static str, text: &str) -> Self {
        Self { why, text: text.to_owned() }
    }
}

impl From<TransferError> for FileProblem {
    fn from(error: TransferError) -> Self {
        let why = match &error {
            TransferError::Refused { status: 413, .. } | TransferError::TooLarge => "too-large",
            TransferError::Refused { status: 404 | 410, .. } => "gone",
            TransferError::Refused { text, .. } => return Self::new("refused", text),
            TransferError::Plaintext => "plaintext",
            TransferError::Address => "address",
            TransferError::Connect(ConnectError::Certificate { .. }) => "certificate",
            TransferError::Connect(_) | TransferError::Lost(_) | TransferError::Timeout => "lost",
        };
        Self::new(why, &error.to_string())
    }
}

impl From<ContainerError> for FileProblem {
    fn from(error: ContainerError) -> Self {
        Self::new("damaged", &error.to_string())
    }
}

pub(super) enum Event {
    Progress { id: u64, sent: usize, total: usize },
    Uploaded { id: u64, result: Result<String, FileProblem> },
    Fetched { link: String, opened: Arc<Opened> },
    Shelved { link: String, file: Shelved },
}

struct Upload {
    view: UploadView,
    source: Source,
    task: Option<JoinHandle<()>>,
}

/// What this part of the engine remembers.
pub(super) struct Files {
    events: mpsc::UnboundedSender<Event>,
    uploads: BTreeMap<u64, Upload>,
    next: u64,
    /// The latest at the end.
    kept: Vec<(String, Arc<Opened>)>,
    slots: Arc<Semaphore>,
    shelf: Option<Shelf>,
}

impl Files {
    pub(super) fn new(shelf: Option<Shelf>) -> (Self, mpsc::UnboundedReceiver<Event>) {
        let (events, receiver) = mpsc::unbounded_channel();
        let files = Self {
            events,
            uploads: BTreeMap::new(),
            next: 1,
            kept: Vec::new(),
            slots: Arc::new(Semaphore::new(AT_ONCE)),
            shelf,
        };
        (files, receiver)
    }

    fn keep(&mut self, link: String, opened: Arc<Opened>) {
        self.kept.retain(|(other, _)| *other != link);
        self.kept.push((link, opened));
        let mut size: usize = self.kept.iter().map(|(_, o)| o.content.len()).sum();
        while size > KEPT && self.kept.len() > 1 {
            size -= self.kept.remove(0).1.content.len();
        }
    }

    pub(super) fn views(&self) -> Vec<UploadView> {
        self.uploads.values().map(|upload| upload.view.clone()).collect()
    }
}

/// Where the newest release says what it is called.
const RELEASE: &str = "https://api.github.com/repos/ferrixd/ferrix-client/releases/latest";

/// The version in the answer of GitHub.
fn version_in(answer: &[u8]) -> Option<String> {
    let answer: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let version = answer.get("tag_name")?.as_str()?.trim_start_matches('v');
    let fine =
        version.len() < 40 && version.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b));
    (fine && version.starts_with(|c: char| c.is_ascii_digit())).then(|| version.to_owned())
}

impl State {
    pub(super) fn look_for_newest(&self) {
        let updates = self.updates.clone();
        let proxy = match self.global_way() {
            Ok(proxy) => proxy,
            Err(_) => {
                let _ = updates.send(Update::Newest(Err("the proxy is not set up".into())));
                return;
            }
        };
        let policy = TlsPolicy {
            minimum: self.settings.security.minimum_tls_version,
            post_quantum: self.settings.security.post_quantum,
            pin: None,
            ca_file: None,
            client_certificate: None,
        };
        let transport = Transport { policy, host: String::new(), limit: self.limit(proxy.as_ref()), proxy };
        tokio::spawn(async move {
            let newest = match transport.get(RELEASE, 1 << 20, true).await {
                Ok(answer) => version_in(&answer).map(Some).ok_or_else(|| "a strange answer".to_owned()),
                // There is no release yet.
                Err(TransferError::Refused { status: 404, .. }) => Ok(None),
                Err(error) => Err(error.to_string()),
            };
            let _ = updates.send(Update::Newest(newest));
        });
    }

    fn transport(&self, network: i64) -> Option<Transport> {
        // Without a way, nothing is fetched: never in the clear instead.
        let proxy = self.way(network, &self.networks.get(&network)?.config).ok()?;
        let network = self.networks.get(&network)?;
        let policy = TlsPolicy {
            minimum: self.settings.security.minimum_tls_version,
            post_quantum: self.settings.security.post_quantum,
            pin: network.config.pin,
            ca_file: network.config.ca_file.clone(),
            client_certificate: None,
        };
        let limit = self.limit(proxy.as_ref());
        Some(Transport { policy, host: network.config.host.clone(), proxy, limit })
    }

    /// How many bytes of files may stay on this device.
    fn shelf_limit(&self) -> i64 {
        i64::from(self.settings.storage.media_cache_mb) * 1024 * 1024
    }

    /// Deletes what is more than that.
    pub(super) fn trim_shelf(&mut self) -> Result<(), StorageError> {
        self.clear_shelf(self.shelf_limit())
    }

    pub(super) fn tidy_shelf(&mut self) -> Result<(), StorageError> {
        self.trim_shelf()?;
        if let Some(shelf) = self.files.shelf.clone() {
            let (known, _) = self.store.shelf()?;
            tokio::task::spawn_blocking(move || shelf.tidy(&known));
        }
        Ok(())
    }

    /// Deletes what was fetched, here and in memory.
    pub(super) fn forget_files(&mut self) -> Result<(), StorageError> {
        self.files.kept.clear();
        self.clear_shelf(-1)
    }

    fn clear_shelf(&mut self, limit: i64) -> Result<(), StorageError> {
        let gone = self.store.clear_shelf(limit)?;
        if let Some(shelf) = self.files.shelf.clone().filter(|_| !gone.is_empty()) {
            tokio::task::spawn_blocking(move || shelf.remove(&gone));
        }
        Ok(())
    }

    fn shelve(&mut self, link: &str, file: &Shelved) -> Result<(), StorageError> {
        // The same file may have been fetched twice at once.
        if let (Some(old), Some(shelf)) = (self.store.shelve(link, file, time::now())?, &self.files.shelf) {
            shelf.remove(&[old]);
        }
        self.trim_shelf()
    }

    pub(super) fn upload(&mut self, source: Source, purpose: Purpose) {
        let id = self.files.next;
        self.files.next += 1;
        let name = container::clean_name(&source.name());
        let view = UploadView { id, purpose, name, sent: 0, total: 0, problem: None };
        self.files.uploads.insert(id, Upload { view, source, task: None });
        self.start_upload(id);
    }

    /// Starts an upload, or tries it again.
    pub(super) fn start_upload(&mut self, id: u64) {
        self.touch(Dirty::Uploads);
        let Some(upload) = self.files.uploads.get_mut(&id).filter(|u| u.task.is_none()) else { return };
        (upload.view.problem, upload.view.sent, upload.view.total) = (None, 0, 0);
        let (source, purpose) = (upload.source.clone(), upload.view.purpose.clone());
        let task = match self.uploader(purpose.network()) {
            Err(problem) => {
                self.file_event(Event::Uploaded { id, result: Err(problem) });
                return;
            }
            Ok((transport, address, authorization)) => {
                let events = self.files.events.clone();
                let face = matches!(purpose, Purpose::Face { .. });
                let strip = self.settings.privacy.strip_metadata;
                tokio::spawn(async move {
                    let progress = events.clone();
                    let tell = move |sent, total| {
                        let _ = progress.send(Event::Progress { id, sent, total });
                    };
                    let result = send(transport, &address, &authorization, source, (face, strip), tell).await;
                    let _ = events.send(Event::Uploaded { id, result });
                })
            }
        };
        if let Some(upload) = self.files.uploads.get_mut(&id) {
            upload.task = Some(task);
        }
    }

    fn uploader(&self, network: i64) -> Result<(Transport, String, String), FileProblem> {
        let here = self.networks.get(&network).zip(self.transport(network));
        let (network, transport) = here.ok_or_else(|| FileProblem::new("offline", ""))?;
        let address = network.session.file_host().ok_or_else(|| FileProblem::new("offline", ""))?;
        let account = network.session.account.as_deref().unwrap_or_default();
        let password = network.password.expose();
        if account.is_empty() || password.is_empty() {
            return Err(FileProblem::new("no-account", ""));
        }
        let authorization = format!("Basic {}", STANDARD.encode(format!("{account}:{password}")));
        Ok((transport, address.to_owned(), authorization))
    }

    pub(super) fn cancel_upload(&mut self, id: u64) {
        if let Some(upload) = self.files.uploads.remove(&id)
            && let Some(task) = upload.task
        {
            // An incomplete upload is nothing to the server.
            task.abort();
        }
        self.touch(Dirty::Uploads);
    }

    pub(super) fn file_event(&mut self, event: Event) {
        match event {
            Event::Progress { id, sent, total } => {
                if let Some(upload) = self.files.uploads.get_mut(&id) {
                    (upload.view.sent, upload.view.total) = (sent, total);
                    self.touch(Dirty::Uploads);
                }
            }
            Event::Uploaded { id, result } => {
                self.touch(Dirty::Uploads);
                match result {
                    Err(problem) => {
                        if let Some(upload) = self.files.uploads.get_mut(&id) {
                            upload.view.problem = Some(problem);
                            upload.task = None;
                        }
                    }
                    Ok(link) => {
                        let Some(upload) = self.files.uploads.remove(&id) else { return };
                        match upload.view.purpose {
                            Purpose::Message { buffer, voice } => {
                                if let Some(session) = self.session(&buffer) {
                                    session.send_file(&buffer.key, &link, voice);
                                }
                                self.collect(buffer.network);
                            }
                            Purpose::Face { network } => {
                                let _ = self.updates.send(Update::FaceReady { network, link });
                            }
                        }
                    }
                }
            }
            Event::Fetched { link, opened } => self.files.keep(link, opened),
            Event::Shelved { link, file } => {
                if let Err(error) = self.shelve(&link, &file) {
                    tracing::warn!("a file is not remembered: {error}");
                }
            }
        }
    }

    /// Fetches what a link leads to. The interface decides whether a server
    /// may learn of it.
    pub(super) fn fetch(&mut self, network: i64, link: String, want: Want) {
        let updates = self.updates.clone();
        let known = self.files.kept.iter().position(|(other, _)| *other == link);
        // What is used stays longest.
        let known = known.map(|at| {
            let entry = self.files.kept.remove(at);
            let opened = Arc::clone(&entry.1);
            self.files.kept.push(entry);
            opened
        });
        let Some(transport) = self.transport(network) else { return };
        let limit = usize::try_from(self.shelf_limit()).unwrap_or(0);
        let shelf = self.files.shelf.clone().filter(|_| limit > 0);
        let shelved = if known.is_none() && shelf.is_some() {
            self.store.shelved(&link, time::now()).unwrap_or_default()
        } else {
            None
        };
        let (events, slots) = (self.files.events.clone(), Arc::clone(&self.files.slots));
        tokio::spawn(async move {
            let _slot = slots.acquire().await;
            let opened = match known {
                Some(opened) => Ok(opened),
                None => bring(&transport, &link, shelf.zip(Some((shelved, limit))), &events).await,
            };
            if let Ok(opened) = &opened {
                let _ = events.send(Event::Fetched { link: link.clone(), opened: Arc::clone(opened) });
            }
            let result = match opened {
                Ok(opened) => {
                    let want = want.clone();
                    let work = tokio::task::spawn_blocking(move || prepare(&opened, &want));
                    work.await.unwrap_or_else(|_| Err(FileProblem::new("damaged", "")))
                }
                Err(problem) => Err(problem),
            };
            let _ = updates.send(Update::Fetched { link, want, result });
        });
    }
}

/// Takes a file from this device, or else from its server and keeps it.
async fn bring(
    transport: &Transport,
    link: &str,
    shelf: Option<(Shelf, (Option<Shelved>, usize))>,
    events: &mpsc::UnboundedSender<Event>,
) -> Result<Arc<Opened>, FileProblem> {
    let Some((shelf, (shelved, limit))) = shelf else { return get(transport, link).await.map(Arc::new) };
    if let Some(shelved) = shelved {
        let shelf = shelf.clone();
        let read = tokio::task::spawn_blocking(move || shelf.read(&shelved));
        if let Ok(Some(opened)) = read.await {
            return Ok(Arc::new(opened));
        }
    }
    let opened = Arc::new(get(transport, link).await?);
    // One large file must not push out all others.
    if opened.content.len() <= limit / 4 {
        let (link, events, opened) = (link.to_owned(), events.clone(), Arc::clone(&opened));
        tokio::task::spawn_blocking(move || {
            if let Some(file) = shelf.write(&opened) {
                let _ = events.send(Event::Shelved { link, file });
            }
        });
    }
    Ok(opened)
}

async fn get(transport: &Transport, address: &str) -> Result<Opened, FileProblem> {
    if let Some(link) = Link::parse(address) {
        let data = transport.get(&link.address, MAX_BYTES, false).await?;
        let open = tokio::task::spawn_blocking(move || container::open(data, &link));
        return Ok(open.await.map_err(|_| FileProblem::new("damaged", ""))??);
    }
    let content = transport.get(address, MAX_BYTES, true).await?;
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let name = container::clean_name(path);
    Ok(Opened { mime: type_of(&name).to_owned(), name, content })
}

fn prepare(opened: &Arc<Opened>, want: &Want) -> Result<Fetched, FileProblem> {
    let picture = |picture: Option<picture::Picture>| {
        let picture = picture.ok_or_else(|| FileProblem::new("no-picture", ""))?;
        Ok(Fetched::Picture { name: opened.name.clone(), picture })
    };
    match want {
        Want::Picture(side) => picture(picture::shrink(&opened.content, *side)),
        Want::Face(side) => picture(picture::avatar(&opened.content, *side)),
        Want::Content => Ok(Fetched::Content(Arc::clone(opened))),
        Want::Save(directory) => save(directory, opened)
            .map(Fetched::Saved)
            .map_err(|error| FileProblem::new("not-saved", &error.to_string())),
    }
}

/// Saves a file under a name that is not taken yet.
fn save(directory: &Path, opened: &Opened) -> std::io::Result<PathBuf> {
    use std::io::{ErrorKind, Write as _};
    std::fs::create_dir_all(directory)?;
    let (stem, extension) = match opened.name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (opened.name.as_str(), String::new()),
    };
    for number in 0..1000 {
        let name = if number == 0 { opened.name.clone() } else { format!("{stem} ({number}){extension}") };
        let path = directory.join(name);
        match std::fs::File::options().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(&opened.content)?;
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

async fn send(
    transport: Transport,
    address: &str,
    authorization: &str,
    source: Source,
    (face, strip): (bool, bool),
    tell: impl Fn(usize, usize) + Send + Sync + Unpin + 'static,
) -> Result<String, FileProblem> {
    let seal = tokio::task::spawn_blocking(move || {
        let mut file = source.read()?;
        if face {
            let small =
                picture::avatar(&file.content, FACE).ok_or_else(|| FileProblem::new("no-picture", ""))?;
            let name = if small.mime == "image/png" { "avatar.png" } else { "avatar.jpg" };
            file = Opened { name: name.into(), mime: small.mime.into(), content: small.data };
        } else if strip && let Some(clean) = metadata::strip(&file.content) {
            file.content = clean;
        }
        Ok::<_, FileProblem>(container::seal(&file.content, &file.name, &file.mime)?)
    });
    let mut sealed = seal.await.map_err(|_| FileProblem::new("unreadable", ""))??;
    let body = std::mem::take(&mut sealed.body);
    let total = body.len();
    if total > MAX_BYTES {
        return Err(FileProblem::new("too-large", ""));
    }
    let place =
        transport.post(address, authorization, container::MIME, body, move |sent| tell(sent, total)).await?;
    Ok(sealed.link(&place).text())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_nothing_over_something() {
        let dir = tempfile::tempdir().unwrap();
        let file =
            |content: &[u8]| Opened { name: "a.txt".into(), mime: String::new(), content: content.into() };
        assert_eq!(save(dir.path(), &file(b"1")).unwrap(), dir.path().join("a.txt"));
        assert_eq!(save(dir.path(), &file(b"2")).unwrap(), dir.path().join("a (1).txt"));
        assert_eq!(std::fs::read(dir.path().join("a.txt")).unwrap(), b"1");
    }
}
