//! Opening the database.
//!
//! Its key is random and kept in the key store of the system. Where there is
//! none, the person chooses a passphrase.

use std::path::{Path, PathBuf};
use std::{fs, io};

use ferrix_storage::{Key, Safe, StorageError, Store};
use zeroize::Zeroizing;

const SERVICE: &str = "chat.ferrix.client";

/// What opening led to.
#[derive(Debug)]
pub enum Vault {
    Open(Box<Store>),
    /// The person has to type a passphrase; for a `new` database, to choose
    /// one.
    Locked {
        new: bool,
    },
}

/// Why the database stays closed.
#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("the passphrase needs at least {MIN_PASSPHRASE} characters")]
    TooShort,
    #[error("the system has no key store that can be used")]
    NoKeyStore,
}

/// The shortest passphrase for a new database.
pub const MIN_PASSPHRASE: usize = 10;

fn database(dir: &Path) -> io::Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    Ok(dir.join("ferrix.db"))
}

fn entry(path: &Path) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &path.to_string_lossy())
}

/// Makes a key and puts it into the key store.
fn new_key(entry: &keyring::Entry) -> Option<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0u8; 32]);
    aws_lc_rs::rand::fill(&mut *key).ok()?;
    entry.set_secret(&*key).ok()?;
    // A key that does not come back would lock the database forever.
    let saved = entry.get_secret().map(Zeroizing::new).ok()?;
    (saved.as_slice() == key.as_slice()).then_some(key)
}

/// The files that belong to a database.
fn files(path: &Path) -> [PathBuf; 4] {
    ["", "-wal", "-shm", "-journal"].map(|end| {
        let mut name = path.as_os_str().to_owned();
        name.push(end);
        name.into()
    })
}

fn remove(path: &Path) -> io::Result<()> {
    for file in files(path) {
        match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Opens the database in `dir` with the key store of the system.
///
/// # Errors
///
/// The directory or the database cannot be used. A key store that does not
/// work is no error: the vault is locked then.
pub fn open(dir: &Path) -> Result<Vault, VaultError> {
    let path = database(dir)?;
    let exists = path.exists();
    let locked = Vault::Locked { new: !exists };
    let Ok(entry) = entry(&path) else {
        return Ok(locked);
    };
    let key = match entry.get_secret().map(Zeroizing::new) {
        Ok(secret) => match <[u8; 32]>::try_from(secret.as_slice()) {
            Ok(key) => Zeroizing::new(key),
            Err(_) => return Ok(locked),
        },
        Err(keyring::Error::NoEntry) if !exists => match new_key(&entry) {
            Some(key) => key,
            None => return Ok(locked),
        },
        // It has a passphrase.
        Err(keyring::Error::NoEntry) => return Ok(locked),
        Err(error) => {
            tracing::warn!("the key store of the system cannot be used: {error}");
            return Ok(locked);
        }
    };
    match Store::open(&path, &Key::Raw(key)) {
        Ok(store) => Ok(Vault::Open(Box::new(store))),
        // It was made with a passphrase, before there was a key store.
        Err(StorageError::WrongKey) => Ok(Vault::Locked { new: false }),
        Err(error) => Err(error.into()),
    }
}

/// Opens the database in `dir` with a passphrase, or makes a new one with it.
///
/// # Errors
///
/// The passphrase is wrong, or too short for a new database.
pub fn open_with_passphrase(dir: &Path, passphrase: Zeroizing<String>) -> Result<Store, VaultError> {
    let path = database(dir)?;
    if !path.exists() && passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(VaultError::TooShort);
    }
    Ok(Store::open(&path, &Key::Passphrase(passphrase))?)
}

/// Whether this is the passphrase of the database in `dir`.
///
/// # Errors
///
/// The database cannot be read.
pub fn is_passphrase(dir: &Path, passphrase: Zeroizing<String>) -> Result<bool, VaultError> {
    match Store::open(&database(dir)?, &Key::Passphrase(passphrase)) {
        Ok(_) => Ok(true),
        Err(StorageError::WrongKey) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Encrypts the open database in `dir` with a passphrase. The key store
/// forgets its key.
///
/// # Errors
///
/// The passphrase is too short, or the database fails; it is as before then.
pub fn set_passphrase(dir: &Path, safe: &Safe, passphrase: Zeroizing<String>) -> Result<(), VaultError> {
    if passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(VaultError::TooShort);
    }
    safe.change_key(&Key::Passphrase(passphrase))?;
    // An old key that stays opens nothing any more.
    if let Ok(entry) = entry(&database(dir)?) {
        let _ = entry.delete_credential();
    }
    Ok(())
}

/// Goes back from a passphrase to the key store of the system.
///
/// # Errors
///
/// There is no key store, or the database fails; the passphrase stays then.
pub fn drop_passphrase(dir: &Path, safe: &Safe) -> Result<(), VaultError> {
    let entry = entry(&database(dir)?).map_err(|_| VaultError::NoKeyStore)?;
    // Whatever goes wrong from here on, the passphrase still opens it.
    let key = new_key(&entry).ok_or(VaultError::NoKeyStore)?;
    Ok(safe.change_key(&Key::Raw(key))?)
}

/// Puts a backup in the place of the database in `dir`, which nobody may have
/// open. Returns it, and whether it needs the passphrase from now on.
///
/// # Errors
///
/// The passphrase is wrong, or it is no backup. The database is as before
/// then.
pub fn restore(
    dir: &Path,
    backup: &Path,
    passphrase: &Zeroizing<String>,
) -> Result<(Store, bool), VaultError> {
    let path = database(dir)?;
    let new = dir.join("ferrix.restored");
    remove(&new)?;
    let key = || Key::Passphrase(passphrase.clone());
    let checked = fs::copy(backup, &new).map_err(VaultError::from).and_then(|size| {
        // An empty file would become a new database.
        if size == 0 { Err(StorageError::WrongKey.into()) } else { Ok(Store::open(&new, &key())?) }
    });
    match checked {
        Ok(store) => drop(store),
        Err(error) => {
            remove(&new)?;
            return Err(error);
        }
    }
    remove(&path)?;
    fs::rename(&new, &path)?;
    let store = Store::open(&path, &key())?;
    let protected = drop_passphrase(dir, &store.safe()).is_err();
    Ok((store, protected))
}

/// Deletes the database in `dir`, which nobody may have open, and its key.
/// Without the key, nobody can read what a disk may keep of it.
///
/// # Errors
///
/// A file cannot be deleted.
pub fn wipe(dir: &Path) -> Result<(), VaultError> {
    let path = database(dir)?;
    if let Ok(entry) = entry(&path) {
        let _ = entry.delete_credential();
    }
    let media = crate::engine::cache::directory(dir);
    if media.exists() {
        fs::remove_dir_all(media)?;
    }
    Ok(remove(&path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phrase(text: &str) -> Zeroizing<String> {
        Zeroizing::new(text.to_owned())
    }

    #[test]
    fn a_backup_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("one"), dir.path().join("two"));
        let store = open_with_passphrase(&one, phrase("the first one")).unwrap();
        store.add_network(&"x", "pw").unwrap();
        let file = dir.path().join("backup");
        store.safe().back_up(&file, "for the backup").unwrap();
        // What is there already is replaced only by a good one.
        let old = open_with_passphrase(&two, phrase("the second one")).unwrap();
        drop(old);
        let wrong = restore(&two, &file, &phrase("something else"));
        assert!(matches!(wrong, Err(VaultError::Storage(StorageError::WrongKey))));
        assert!(is_passphrase(&two, phrase("the second one")).unwrap());
        fs::write(dir.path().join("empty"), "").unwrap();
        assert!(restore(&two, &dir.path().join("empty"), &phrase("something else")).is_err());
        let (store, protected) = restore(&two, &file, &phrase("for the backup")).unwrap();
        assert_eq!(store.networks::<String>().unwrap()[0].1, "x");
        drop(store);
        assert_eq!(is_passphrase(&two, phrase("for the backup")).unwrap(), protected);
        assert!(!two.join("ferrix.restored").exists());
        wipe(&two).unwrap();
        assert!(!two.join("ferrix.db").exists());
    }

    #[test]
    fn the_passphrase_can_be_changed() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_with_passphrase(dir.path(), phrase("the first one")).unwrap();
        let short = set_passphrase(dir.path(), &store.safe(), phrase("short"));
        assert!(matches!(short, Err(VaultError::TooShort)));
        set_passphrase(dir.path(), &store.safe(), phrase("the second one")).unwrap();
        assert!(!is_passphrase(dir.path(), phrase("the first one")).unwrap());
        assert!(is_passphrase(dir.path(), phrase("the second one")).unwrap());
    }
}
