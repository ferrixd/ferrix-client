//! What the encryption of messages keeps, for one account on one network.

use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension as _, params};

use crate::{Result, locked};

/// Values by key. It can be used from another thread than the
/// [`Store`](crate::Store) that gave it.
#[derive(Debug, Clone)]
pub struct Keys {
    pub(crate) db: Arc<Mutex<Connection>>,
    pub(crate) network: i64,
    pub(crate) account: String,
}

impl Keys {
    /// # Errors
    ///
    /// SQLite fails; so for the methods below.
    pub fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let db = locked(&self.db);
        let mut statement =
            db.prepare_cached("SELECT value FROM keys WHERE network = ?1 AND account = ?2 AND key = ?3")?;
        Ok(statement.query_row(params![self.network, self.account, key], |row| row.get(0)).optional()?)
    }

    /// Everything whose key starts with `prefix`, which is ASCII.
    #[allow(clippy::missing_errors_doc)]
    pub fn list(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>> {
        let db = locked(&self.db);
        let mut statement = db.prepare_cached(
            "SELECT key, value FROM keys
             WHERE network = ?1 AND account = ?2 AND key >= ?3 AND substr(key, 1, length(?3)) = ?3",
        )?;
        let rows = statement
            .query_map(params![self.network, self.account, prefix], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Writes or deletes all of these, or nothing.
    #[allow(clippy::missing_errors_doc)]
    pub fn write(&self, changes: impl IntoIterator<Item = (String, Option<Vec<u8>>)>) -> Result<()> {
        let mut db = locked(&self.db);
        let tx = db.transaction()?;
        for (key, value) in changes {
            match value {
                Some(value) => tx
                    .prepare_cached("INSERT OR REPLACE INTO keys VALUES (?1, ?2, ?3, ?4)")?
                    .execute(params![self.network, self.account, key, value])?,
                None => tx
                    .prepare_cached("DELETE FROM keys WHERE network = ?1 AND account = ?2 AND key = ?3")?
                    .execute(params![self.network, self.account, key])?,
            };
        }
        tx.commit()?;
        Ok(())
    }
}
