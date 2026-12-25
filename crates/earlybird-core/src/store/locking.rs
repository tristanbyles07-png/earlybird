//! Locks what is stored, so that a copy of the data folder shows nobody what was said, or by what name. The key for it is
//! made on this PC, and stored locked by Windows like the identity key: see `key_lock`.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};

use crate::node::{SECRET_KEY, TRACES};
use crate::share::free_space;
use crate::{EventId, SignedEvent, key_lock, talk};

/// Where the key for everything else is stored.
pub(crate) const STORAGE_KEY: &str = "storage_key";
/// Set until nothing of what was once in the clear is left in the file.
pub(crate) const TO_SCRUB: &str = "storage_key_traces";
/// These are read before there is a key, or are locked in a way of their own.
pub(super) const IN_THE_CLEAR: [&str; 4] = [STORAGE_KEY, TO_SCRUB, SECRET_KEY, TRACES];
/// By how much something grows when it is locked.
pub(super) const OVERHEAD: u64 = 40;
/// The first layout in which everything is locked.
const LOCKED: u32 = 3;
/// What the file was before it was locked, until that has worked.
pub(crate) const BEFORE: &str = "earlybird-before.db";
const SIGNATURE: usize = 64;

pub(super) struct Lock([u8; 32]);

impl Lock {
    #[cfg(test)]
    pub fn key(&self) -> &[u8] {
        &self.0
    }

    /// Locks a value for one place only: moved to another, it does not open.
    pub fn lock(&self, table: &str, id: &[u8], value: &[u8]) -> Result<Vec<u8>> {
        talk::lock(&self.0, value, &about(table, id))
    }

    pub fn open(&self, table: &str, id: &[u8], locked: Vec<u8>) -> Result<Vec<u8>> {
        talk::unlock(&self.0, &locked, &about(table, id)).context("something in this data folder is damaged")
    }

    /// The signature goes in with it: it would tell whether a guess at the words is right.
    pub fn lock_event(&self, table: &str, id: &EventId, event: &SignedEvent) -> Result<Vec<u8>> {
        ensure!(event.sig.len() == SIGNATURE, "that is not a proper signature");
        self.lock(table, id, &[&event.sig[..], &event.bytes].concat())
    }

    pub fn open_event(&self, table: &str, id: &EventId, locked: Vec<u8>) -> Result<SignedEvent> {
        let both = self.open(table, id, locked)?;
        let (sig, bytes) = both.split_at_checked(SIGNATURE).context("too short")?;
        Ok(SignedEvent { bytes: bytes.to_vec(), sig: sig.to_vec() })
    }
}

fn about(table: &str, id: &[u8]) -> Vec<u8> {
    [table.as_bytes(), b":", id].concat()
}

/// The key of the file in `dir`. What an earlier version left there in the clear is locked first.
pub(super) fn open(db: &Connection, dir: &Path, layout: u32) -> Result<Lock> {
    let stored = raw(db, STORAGE_KEY)?;
    let lock = match stored.as_deref().map(<[u8; 32]>::try_from) {
        // As the samples of old versions have it, to open on any computer.
        Some(Ok(clear)) => {
            set_raw(db, TO_SCRUB, &[])?;
            set_raw(db, STORAGE_KEY, &key_lock::lock(&clear)?)?;
            Lock(clear)
        }
        Some(Err(_)) => Lock(key_lock::unlock(&stored.unwrap_or_default())?),
        None => {
            ensure!(layout < LOCKED, "the key to this data folder is missing");
            let lock = Lock(talk::random()?);
            // Somebody with nothing stored yet has nothing to keep a copy of.
            let anything = raw(db, SECRET_KEY)?.is_some();
            if anything {
                keep_copy(db, dir)?;
            }
            lock_all(db, &lock, anything)?;
            lock
        }
    };
    if raw(db, TO_SCRUB)?.is_some() {
        scrub(db)?;
        let before = dir.join(BEFORE);
        if before.exists() {
            fs::remove_file(before).context("cannot remove the copy from before your messages were locked")?;
        }
        db.execute("DELETE FROM meta WHERE key = ?1", [TO_SCRUB])?;
    }
    Ok(lock)
}

/// Writes the file anew and empties its log, so nothing replaced earlier is left in either.
pub(super) fn scrub(db: &Connection) -> Result<()> {
    Ok(db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?)
}

fn raw(db: &Connection, key: &str) -> Result<Option<Vec<u8>>> {
    Ok(db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

fn set_raw(db: &Connection, key: &str, value: &[u8]) -> Result<()> {
    db.execute("INSERT OR REPLACE INTO meta VALUES (?1, ?2)", params![key, value])?;
    Ok(())
}

/// A whole copy of the file, should anything go wrong while it is changed.
fn keep_copy(db: &Connection, dir: &Path) -> Result<()> {
    let pages: i64 = db.pragma_query_value(None, "page_count", |r| r.get(0))?;
    let size: i64 = db.pragma_query_value(None, "page_size", |r| r.get(0))?;
    // The copy, the log of the change, and the file written anew.
    let needed = pages.unsigned_abs() * size.unsigned_abs() * 4;
    let free = free_space(dir).unwrap_or(u64::MAX);
    ensure!(
        free > needed,
        "This version locks your messages on disk, and needs {} MB of room for a moment. Make some room and start \
         Earlybird again",
        needed / 1_000_000 + 1
    );
    let copy = dir.join(BEFORE);
    if copy.exists() {
        // From a time when this did not finish. The file itself is as it was.
        fs::remove_file(&copy)?;
    }
    let path = copy.to_str().context("the data folder has a name Earlybird cannot write down")?;
    db.execute("VACUUM INTO ?1", [path]).context("cannot copy your messages before locking them")?;
    Ok(())
}

/// Locks everything there is: all of it or none.
fn lock_all(db: &Connection, lock: &Lock, anything: bool) -> Result<()> {
    let all = db.unchecked_transaction()?;
    if anything {
        let names = {
            let mut query = all.prepare("SELECT key FROM meta")?;
            query.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?
        };
        for name in names.iter().filter(|name| !IN_THE_CLEAR.contains(&name.as_str())) {
            let value = raw(&all, name)?.unwrap_or_default();
            set_raw(&all, name, &lock.lock("meta", name.as_bytes(), &value)?)?;
        }
        for table in ["events", "talks", "held"] {
            each(&all, table, "id", |row, id| {
                let read = |r: &rusqlite::Row| Ok(SignedEvent { bytes: r.get(0)?, sig: r.get(1)? });
                let event = all.query_row(&format!("SELECT bytes, sig FROM {table} WHERE rowid = ?1"), [row], read)?;
                if event.sig.len() != SIGNATURE {
                    // Damaged, and never shown.
                    all.execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [row])?;
                    return Ok(());
                }
                let locked = lock.lock_event(table, &id.try_into()?, &event)?;
                all.execute(
                    &format!("UPDATE {table} SET bytes = ?2, sig = x'' WHERE rowid = ?1"),
                    params![row, locked],
                )?;
                Ok(())
            })?;
        }
        // Table, its id, the column to lock, and what it is locked as.
        for (table, key, column, name) in [
            ("shares", "id", "root", "shares/root"),
            ("shares", "id", "contents", "shares"),
            ("friends", "key", "friend", "friends"),
            ("pictures", "id", "data", "pictures"),
            ("pending", "server", "invite", "pending"),
            ("peers", "key", "hint", "peers"),
            ("mail_left", "parcel", "what", "mail_left"),
            ("mail_files", "share", "handed", "mail_files"),
        ] {
            each(&all, table, key, |row, id| {
                let query = format!("SELECT CAST({column} AS BLOB) FROM {table} WHERE rowid = ?1");
                let value: Vec<u8> = all.query_row(&query, [row], |r| r.get(0))?;
                let locked = lock.lock(name, id, &value)?;
                all.execute(&format!("UPDATE {table} SET {column} = ?2 WHERE rowid = ?1"), params![row, locked])?;
                Ok(())
            })?;
        }
        set_raw(&all, TO_SCRUB, &[])?;
    }
    // From here on it is locked, and only this opens it.
    set_raw(&all, STORAGE_KEY, &key_lock::lock(&lock.0)?)?;
    all.pragma_update(None, "user_version", super::LAYOUT)?;
    Ok(all.commit()?)
}

/// Does `work` for each row, one at a time: some of them are large.
fn each(db: &Connection, table: &str, key: &str, mut work: impl FnMut(i64, &[u8]) -> Result<()>) -> Result<()> {
    let mut query = db.prepare(&format!("SELECT rowid, {key} FROM {table}"))?;
    let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let rows: Vec<(i64, Vec<u8>)> = rows.collect::<rusqlite::Result<_>>()?;
    rows.iter().try_for_each(|(row, id)| work(*row, id))
}
