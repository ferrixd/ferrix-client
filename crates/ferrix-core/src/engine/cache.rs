//! Files that were fetched, kept on this device so that nobody has to be
//! asked for them again.
//!
//! Each is encrypted with a key of its own. The keys are in the database, and
//! so nobody can read the files while it is closed.

use std::path::{Path, PathBuf};

use ferrix_files::{Link, Opened, container};
use ferrix_storage::{Shelved, Store};

const DIRECTORY: &str = "media";
/// The form of the key has an address in it.
const NOWHERE: &str = "https://media.invalid/";

/// Where the files are. Without a database that lasts there is no such place.
#[derive(Debug, Clone)]
pub(super) struct Shelf {
    directory: PathBuf,
}

impl Shelf {
    pub(super) fn new(store: &Store) -> Option<Self> {
        Some(Self { directory: directory(store.path()?.parent()?) })
    }

    /// The file, unless somebody has deleted or changed it.
    pub(super) fn read(&self, shelved: &Shelved) -> Option<Opened> {
        let link = Link::parse(&shelved.sealed)?;
        container::open(std::fs::read(self.directory.join(&shelved.file)).ok()?, &link).ok()
    }

    /// Writes a file under a name that says nothing.
    pub(super) fn write(&self, opened: &Opened) -> Option<Shelved> {
        let sealed = container::seal(&opened.content, &opened.name, &opened.mime).ok()?;
        let mut random = [0; 16];
        aws_lc_rs::rand::fill(&mut random).ok()?;
        let file: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let size = i64::try_from(sealed.body.len()).ok()?;
        let write = || {
            std::fs::create_dir_all(&self.directory)?;
            std::fs::write(self.directory.join(&file), &sealed.body)
        };
        if let Err(error) = write() {
            tracing::warn!("a file cannot be kept: {error}");
            let _ = std::fs::remove_file(self.directory.join(&file));
            return None;
        }
        Some(Shelved { file, sealed: sealed.link(NOWHERE).text(), size })
    }

    pub(super) fn remove(&self, files: &[String]) {
        for file in files {
            if let Err(error) = std::fs::remove_file(self.directory.join(file)) {
                tracing::debug!("a file is not there any more: {error}");
            }
        }
    }

    /// Deletes what the database does not know, such as after a crash.
    pub(super) fn tidy(&self, known: &[String]) {
        for entry in std::fs::read_dir(&self.directory).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if !known.iter().any(|known| name.to_str() == Some(known)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// The directory for the files of the database in `place`.
pub(crate) fn directory(place: &Path) -> PathBuf {
    place.join(DIRECTORY)
}

#[cfg(test)]
mod tests {
    use ferrix_storage::Key;
    use zeroize::Zeroizing;

    use super::*;

    #[test]
    fn nobody_can_read_what_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("ferrix.db"), &Key::Raw(Zeroizing::new([7; 32]))).unwrap();
        let shelf = Shelf::new(&store).unwrap();
        let opened = Opened { name: "a.txt".into(), mime: "text/plain".into(), content: b"secret".into() };
        let shelved = shelf.write(&opened).unwrap();
        let path = directory(dir.path()).join(&shelved.file);
        let stored = std::fs::read(&path).unwrap();
        assert!(!stored.windows(6).any(|part| part == b"secret"));
        assert_eq!(shelf.read(&shelved), Some(opened));

        shelf.tidy(std::slice::from_ref(&shelved.file));
        assert!(path.exists());
        std::fs::write(&path, b"something else").unwrap();
        assert_eq!(shelf.read(&shelved), None);
        shelf.tidy(&[]);
        assert!(!path.exists());
        assert!(Shelf::new(&Store::in_memory().unwrap()).is_none());
    }
}
