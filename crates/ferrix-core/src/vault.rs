//! Opening the database.
//!
//! Its key is random and kept in the key store of the system. Where there is
//! none, the person chooses a passphrase.

use std::path::{Path, PathBuf};
use std::{fs, io};

use ferrix_storage::{Key, StorageError, Store};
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
    let Ok(entry) = keyring::Entry::new(SERVICE, &path.to_string_lossy()) else {
        return Ok(locked);
    };
    let key = match entry.get_secret().map(Zeroizing::new) {
        Ok(secret) => match <[u8; 32]>::try_from(secret.as_slice()) {
            Ok(key) => Zeroizing::new(key),
            Err(_) => return Ok(locked),
        },
        Err(keyring::Error::NoEntry) if !exists => {
            let mut key = Zeroizing::new([0u8; 32]);
            if aws_lc_rs::rand::fill(&mut *key).is_err() || entry.set_secret(&*key).is_err() {
                return Ok(locked);
            }
            // A key that does not come back would lock the database forever.
            match entry.get_secret().map(Zeroizing::new) {
                Ok(saved) if saved.as_slice() == key.as_slice() => key,
                _ => return Ok(locked),
            }
        }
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
