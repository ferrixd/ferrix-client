//! The passkeys that Ferrix keeps itself.

use std::sync::{Arc, Mutex};

use rusqlite::{Connection, params};
use zeroize::Zeroizing;

use crate::{Result, locked};

/// A passkey with its private key.
#[derive(Clone)]
pub struct SavedPasskey {
    pub id: Vec<u8>,
    /// The domain that it is for.
    pub rp: String,
    /// How the server calls the account.
    pub user_id: Vec<u8>,
    pub key: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for SavedPasskey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedPasskey").field("rp", &self.rp).finish_non_exhaustive()
    }
}

/// It can be used from another thread than the [`Store`](crate::Store) that
/// gave it.
#[derive(Debug, Clone)]
pub struct Passkeys {
    pub(crate) db: Arc<Mutex<Connection>>,
}

impl Passkeys {
    /// Those for a domain, the newest first.
    ///
    /// # Errors
    ///
    /// SQLite fails; so for the methods below.
    pub fn of(&self, rp: &str) -> Result<Vec<SavedPasskey>> {
        let db = locked(&self.db);
        let mut statement =
            db.prepare("SELECT id, rp, user_id, key FROM passkeys WHERE rp = ?1 ORDER BY number DESC")?;
        let rows = statement.query_map([rp], |row| {
            Ok(SavedPasskey {
                id: row.get(0)?,
                rp: row.get(1)?,
                user_id: row.get(2)?,
                key: Zeroizing::new(row.get(3)?),
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn has(&self, id: &[u8]) -> Result<bool> {
        let db = locked(&self.db);
        Ok(db.query_row("SELECT EXISTS (SELECT 1 FROM passkeys WHERE id = ?1)", [id], |row| row.get(0))?)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn add(&self, passkey: &SavedPasskey) -> Result<()> {
        let SavedPasskey { id, rp, user_id, key } = passkey;
        locked(&self.db).execute(
            "INSERT INTO passkeys (id, rp, user_id, key) VALUES (?1, ?2, ?3, ?4)",
            params![id, rp, user_id, key.as_slice()],
        )?;
        Ok(())
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn remove(&self, id: &[u8]) -> Result<()> {
        locked(&self.db).execute("DELETE FROM passkeys WHERE id = ?1", [id])?;
        Ok(())
    }
}
