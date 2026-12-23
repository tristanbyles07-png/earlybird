use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{Invite, Key, ServerId, SignedEvent};

/// This computer's copy, in one SQLite file. It is not encrypted on disk.
pub(crate) struct Store {
    db: Connection,
    /// Held while open so two copies never share one identity and database.
    _lock: std::fs::File,
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let lock = std::fs::File::create(dir.join("lock"))?;
        lock.try_lock().context("Earlybird is already running with this data folder")?;
        let db = Connection::open(dir.join("earlybird.db"))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS events(server BLOB NOT NULL, id BLOB NOT NULL,
                 bytes BLOB NOT NULL, sig BLOB NOT NULL, PRIMARY KEY(server, id));
             CREATE TABLE IF NOT EXISTS pending(server BLOB PRIMARY KEY, invite BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS peers(key BLOB PRIMARY KEY, hint BLOB NOT NULL);",
        )?;
        Ok(Self { db, _lock: lock })
    }

    pub fn meta(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &[u8]) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO meta VALUES (?1, ?2)", params![key, value])?;
        Ok(())
    }

    pub fn add_event(&self, server: &ServerId, id: &[u8; 32], event: &SignedEvent) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO events VALUES (?1, ?2, ?3, ?4)",
            params![server, id, event.bytes, event.sig],
        )?;
        Ok(())
    }

    pub fn events(&self) -> Result<Vec<(ServerId, SignedEvent)>> {
        let mut query = self.db.prepare("SELECT server, bytes, sig FROM events")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, SignedEvent { bytes: r.get(1)?, sig: r.get(2)? })))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_pending(&self, server: &ServerId, invite: Option<&Invite>) -> Result<()> {
        match invite {
            Some(invite) => self.db.execute(
                "INSERT OR REPLACE INTO pending VALUES (?1, ?2)",
                params![server, postcard::to_stdvec(invite)?],
            )?,
            None => self.db.execute("DELETE FROM pending WHERE server = ?1", [server])?,
        };
        Ok(())
    }

    pub fn pending(&self) -> Result<Vec<Invite>> {
        let mut query = self.db.prepare("SELECT invite FROM pending")?;
        let rows = query.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
        rows.map(|bytes| Ok(postcard::from_bytes(&bytes?)?)).collect()
    }

    pub fn set_peer(&self, key: &Key, hint: &[u8]) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO peers VALUES (?1, ?2)", params![key, hint])?;
        Ok(())
    }

    pub fn peer(&self, key: &Key) -> Result<Option<Vec<u8>>> {
        Ok(self.db.query_row("SELECT hint FROM peers WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }
}
