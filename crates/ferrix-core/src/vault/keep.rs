//! The key store of the system.

#[cfg(target_os = "android")]
pub(super) use android::Keep;
#[cfg(not(target_os = "android"))]
pub(super) use system::Keep;

#[cfg(not(target_os = "android"))]
mod system {
    use std::path::Path;

    use zeroize::Zeroizing;

    const SERVICE: &str = "chat.ferrix.client";

    /// The place for the key of one database.
    pub(crate) struct Keep(keyring::Result<keyring::Entry>);

    impl Keep {
        pub(crate) fn of(path: &Path) -> Self {
            Self(keyring::Entry::new(SERVICE, &path.to_string_lossy()))
        }

        fn entry(&self) -> Result<&keyring::Entry, String> {
            self.0.as_ref().map_err(ToString::to_string)
        }

        /// What is there; `None` if nothing was ever put there.
        pub(crate) fn get(&self) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
            match self.entry()?.get_secret() {
                Ok(secret) => Ok(Some(Zeroizing::new(secret))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        }

        pub(crate) fn set(&self, secret: &[u8]) -> Result<(), String> {
            self.entry()?.set_secret(secret).map_err(|error| error.to_string())
        }

        pub(crate) fn forget(&self) {
            if let Ok(entry) = self.entry() {
                let _ = entry.delete_credential();
            }
        }
    }
}

/// Android keeps a key that never leaves it, and seals ours with it. The
/// sealed one is a file next to the database.
#[cfg(target_os = "android")]
mod android {
    use std::path::{Path, PathBuf};
    use std::{fs, io};

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::json;
    use zeroize::Zeroizing;

    pub(crate) struct Keep(PathBuf);

    /// Asks Java to seal or to open something.
    fn ask(what: &str, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        let data = Zeroizing::new(STANDARD.encode(data));
        let answer = ferrix_android::ask(what, &json!({ "data": *data })).map(Zeroizing::new);
        let answer = answer.and_then(|answer| STANDARD.decode(&*answer).ok());
        answer.map(Zeroizing::new).ok_or_else(|| "Android did not do it".to_owned())
    }

    impl Keep {
        pub(crate) fn of(path: &Path) -> Self {
            Self(path.with_extension("key"))
        }

        pub(crate) fn get(&self) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
            match fs::read(&self.0) {
                Ok(sealed) => ask("open-sealed", &sealed).map(Some),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        }

        pub(crate) fn set(&self, secret: &[u8]) -> Result<(), String> {
            let sealed = ask("seal", secret)?;
            let new = self.0.with_extension("key.new");
            fs::write(&new, &*sealed)
                .and_then(|()| fs::File::open(&new)?.sync_all())
                .and_then(|()| fs::rename(&new, &self.0))
                .map_err(|error| error.to_string())
        }

        pub(crate) fn forget(&self) {
            let _ = fs::remove_file(&self.0);
        }
    }
}
