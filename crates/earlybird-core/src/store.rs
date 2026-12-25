use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};

use crate::node::{Friend, Handed, Held, KeptShare, Left};
use crate::{EventId, Invite, Key, ParcelId, PictureId, ServerId, ShareId, SignedEvent};

/// How the tables are laid out, as a number kept in the file: 0 is what 0.1.0 made. New tables only need the number. To
/// change one that is out there, add a step here that runs once, in a transaction, after copying the file.
const LAYOUT: u32 = 2;

/// This computer's copy, in one SQLite file. Only the identity key in it is
/// encrypted; messages are not.
pub(crate) struct Store {
    db: Connection,
    /// What `meta_kept` has read, as the screen asks for the same few at every draw.
    kept: RefCell<HashMap<String, Option<Vec<u8>>>>,
    /// Held while open so two copies never share one identity and database.
    _lock: std::fs::File,
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let lock = std::fs::File::create(dir.join("lock"))?;
        lock.try_lock().context("Earlybird is already running with this data folder")?;
        let db = Connection::open(dir.join("earlybird.db"))?;
        let layout: u32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        ensure!(layout <= LAYOUT, "a newer version of Earlybird was used here. Get that one to open it");
        db.pragma_update(None, "journal_mode", "WAL")?;
        // Overwrite what is deleted or replaced.
        db.pragma_update(None, "secure_delete", "ON")?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS events(server BLOB NOT NULL, id BLOB NOT NULL,
                 bytes BLOB NOT NULL, sig BLOB NOT NULL, PRIMARY KEY(server, id));
             CREATE TABLE IF NOT EXISTS pending(server BLOB PRIMARY KEY, invite BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS peers(key BLOB PRIMARY KEY, hint BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS talks(id BLOB PRIMARY KEY, bytes BLOB NOT NULL, sig BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS held(id BLOB PRIMARY KEY, sender BLOB NOT NULL, bytes BLOB NOT NULL,
                 sig BLOB NOT NULL, since INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS owed(id BLOB NOT NULL, person BLOB NOT NULL, since INTEGER NOT NULL,
                 PRIMARY KEY(id, person));
             CREATE TABLE IF NOT EXISTS shares(id BLOB PRIMARY KEY, place BLOB NOT NULL, message BLOB NOT NULL,
                 root TEXT NOT NULL, contents BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS friends(key BLOB PRIMARY KEY, friend BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS pictures(id BLOB PRIMARY KEY, data BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS mail_known(server BLOB NOT NULL, person BLOB NOT NULL,
                 number INTEGER NOT NULL, PRIMARY KEY(server, person));
             CREATE TABLE IF NOT EXISTS mail_left(parcel BLOB PRIMARY KEY, what BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS mail_files(share BLOB PRIMARY KEY, handed BLOB NOT NULL);",
        )?;
        if layout < LAYOUT {
            db.pragma_update(None, "user_version", LAYOUT)?;
        }
        Ok(Self { db, kept: RefCell::default(), _lock: lock })
    }

    pub fn meta(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn add_share(&self, id: &ShareId, kept: &KeptShare, contents: &[u8]) -> Result<()> {
        let root = kept.root.to_str().context("that folder has a name Earlybird cannot write down")?;
        self.db.execute(
            "INSERT OR REPLACE INTO shares VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, kept.place, kept.message, root, contents],
        )?;
        Ok(())
    }

    pub fn share(&self, id: &ShareId) -> Result<Option<KeptShare>> {
        let read = |r: &rusqlite::Row| {
            Ok(KeptShare { place: r.get(0)?, message: r.get(1)?, root: r.get::<_, String>(2)?.into() })
        };
        Ok(self.db.query_row("SELECT place, message, root FROM shares WHERE id = ?1", [id], read).optional()?)
    }

    pub fn share_contents(&self, id: &ShareId) -> Result<Vec<u8>> {
        Ok(self.db.query_row("SELECT contents FROM shares WHERE id = ?1", [id], |r| r.get(0))?)
    }

    pub fn shares(&self) -> Result<Vec<(ShareId, KeptShare)>> {
        let mut ids = self.db.prepare("SELECT id FROM shares")?;
        let ids: Vec<ShareId> = ids.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(ids.into_iter().filter_map(|id| Some((id, self.share(&id).ok()??))).collect())
    }

    pub fn remove_share(&self, id: &ShareId) -> Result<()> {
        self.db.execute("DELETE FROM shares WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The same, but read from the file only once. Not for secrets: it stays in memory.
    pub fn meta_kept(&self, key: &str) -> Result<Option<Vec<u8>>> {
        if let Some(value) = self.kept.borrow().get(key) {
            return Ok(value.clone());
        }
        let value = self.meta(key)?;
        self.kept.borrow_mut().insert(key.to_owned(), value.clone());
        Ok(value)
    }

    /// Does `work` without waiting for the disk after it. A power cut may undo it, but never leaves it half done or
    /// out of order. Only for what can be had again.
    fn unhurried<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        self.db.pragma_update(None, "synchronous", "NORMAL")?;
        let result = work();
        self.db.pragma_update(None, "synchronous", "FULL")?;
        result
    }

    /// For what is no loss if the power goes out, such as how far we have read.
    pub fn set_meta_unhurried(&self, key: &str, value: &[u8]) -> Result<()> {
        self.unhurried(|| self.set_meta(key, value))
    }

    pub fn set_meta(&self, key: &str, value: &[u8]) -> Result<()> {
        self.kept.borrow_mut().remove(key);
        self.db.execute("INSERT OR REPLACE INTO meta VALUES (?1, ?2)", params![key, value])?;
        Ok(())
    }

    pub fn remove_meta(&self, key: &str) -> Result<()> {
        self.kept.borrow_mut().remove(key);
        self.db.execute("DELETE FROM meta WHERE key = ?1", [key])?;
        Ok(())
    }

    /// The same, for what was stored with `set_meta_unhurried`.
    pub fn remove_meta_unhurried(&self, key: &str) -> Result<()> {
        self.unhurried(|| self.remove_meta(key))
    }

    /// Writes the file anew and empties its log, so nothing replaced earlier is left in either.
    pub fn scrub(&self) -> Result<()> {
        Ok(self.db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?)
    }

    pub fn add_event(&self, server: &ServerId, id: &[u8; 32], event: &SignedEvent) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO events VALUES (?1, ?2, ?3, ?4)",
            params![server, id, event.bytes, event.sig],
        )?;
        Ok(())
    }

    /// Stores what others sent, all of it or none. They still have it, should the power go out.
    pub fn add_events<'a>(
        &self,
        server: &ServerId,
        events: impl Iterator<Item = (&'a [u8; 32], &'a SignedEvent)>,
    ) -> Result<()> {
        self.unhurried(|| {
            let all = self.db.unchecked_transaction()?;
            {
                let mut add = all.prepare_cached("INSERT OR IGNORE INTO events VALUES (?1, ?2, ?3, ?4)")?;
                for (id, event) in events {
                    add.execute(params![server, id, event.bytes, event.sig])?;
                }
            }
            Ok(all.commit()?)
        })
    }

    pub fn events(&self) -> Result<Vec<(ServerId, SignedEvent)>> {
        let mut query = self.db.prepare("SELECT server, bytes, sig FROM events")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, SignedEvent { bytes: r.get(1)?, sig: r.get(2)? })))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn forget_events(&self, server: &ServerId) -> Result<()> {
        self.db.execute("DELETE FROM events WHERE server = ?1", [server])?;
        Ok(())
    }

    pub fn add_talk_events<'a>(&self, events: impl Iterator<Item = (&'a EventId, &'a SignedEvent)>) -> Result<()> {
        let all = self.db.unchecked_transaction()?;
        for (id, event) in events {
            all.execute("INSERT OR IGNORE INTO talks VALUES (?1, ?2, ?3)", params![id, event.bytes, event.sig])?;
        }
        Ok(all.commit()?)
    }

    pub fn talk_events(&self) -> Result<Vec<SignedEvent>> {
        let mut query = self.db.prepare("SELECT bytes, sig FROM talks")?;
        let rows = query.query_map([], |r| Ok(SignedEvent { bytes: r.get(0)?, sig: r.get(1)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Remembers who has yet to get which events of talks.
    pub fn owe(&self, owed: &[(EventId, Key)], since: u64) -> Result<()> {
        let all = self.db.unchecked_transaction()?;
        for (id, person) in owed {
            all.execute("INSERT OR IGNORE INTO owed VALUES (?1, ?2, ?3)", params![id, person, since as i64])?;
        }
        Ok(all.commit()?)
    }

    pub fn owe_no_more(&self, person: &Key, ids: &[EventId]) -> Result<()> {
        let all = self.db.unchecked_transaction()?;
        for id in ids {
            all.execute("DELETE FROM owed WHERE id = ?1 AND person = ?2", params![id, person])?;
        }
        Ok(all.commit()?)
    }

    pub fn owed(&self) -> Result<Vec<(EventId, Key)>> {
        let mut query = self.db.prepare("SELECT id, person FROM owed")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// How many of our events on a server someone has. They say so again each time we meet.
    pub fn set_known(&self, server: &ServerId, person: &Key, number: u64) -> Result<()> {
        self.unhurried(|| {
            let row = params![server, person, number as i64];
            self.db.execute("INSERT OR REPLACE INTO mail_known VALUES (?1, ?2, ?3)", row)?;
            Ok(())
        })
    }

    pub fn known(&self) -> Result<Vec<(ServerId, Key, u64)>> {
        let mut query = self.db.prepare("SELECT server, person, number FROM mail_known")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Who has something we share.
    pub fn set_handed(&self, id: &ShareId, handed: &Handed) -> Result<()> {
        let handed = postcard::to_stdvec(handed)?;
        self.unhurried(|| {
            self.db.execute("INSERT OR REPLACE INTO mail_files VALUES (?1, ?2)", params![id, handed])?;
            Ok(())
        })
    }

    pub fn remove_handed(&self, id: &ShareId) -> Result<()> {
        self.unhurried(|| {
            self.db.execute("DELETE FROM mail_files WHERE share = ?1", [id])?;
            Ok(())
        })
    }

    pub fn handed(&self) -> Result<BTreeMap<ShareId, Handed>> {
        let mut query = self.db.prepare("SELECT share, handed FROM mail_files")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        rows.map(|row| row.map_err(Into::into).and_then(|(id, handed)| Ok((id, postcard::from_bytes(&handed)?))))
            .collect()
    }

    /// Notes a parcel of ours. Should the power go out, it is left once more, which does no harm.
    pub fn set_left(&self, id: &ParcelId, left: &Left) -> Result<()> {
        let left = postcard::to_stdvec(left)?;
        self.unhurried(|| {
            self.db.execute("INSERT OR REPLACE INTO mail_left VALUES (?1, ?2)", params![id, left])?;
            Ok(())
        })
    }

    pub fn remove_left(&self, id: &ParcelId) -> Result<()> {
        self.unhurried(|| {
            self.db.execute("DELETE FROM mail_left WHERE parcel = ?1", [id])?;
            Ok(())
        })
    }

    pub fn left(&self) -> Result<Vec<(ParcelId, Left)>> {
        let mut query = self.db.prepare("SELECT parcel, what FROM mail_left")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().filter_map(|(id, left)| Some((id, postcard::from_bytes(&left).ok()?))).collect())
    }

    pub fn hold(&self, id: &EventId, held: &Held) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO held VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, held.from, held.event.bytes, held.event.sig, held.since as i64],
        )?;
        Ok(())
    }

    pub fn let_go(&self, id: &EventId) -> Result<()> {
        self.db.execute("DELETE FROM held WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Drops what was held since before `before`, and what is owed of it.
    pub fn forget_held(&self, before: u64) -> Result<()> {
        self.db.execute("DELETE FROM owed WHERE id IN (SELECT id FROM held WHERE since < ?1)", [before as i64])?;
        self.db.execute("DELETE FROM held WHERE since < ?1", [before as i64])?;
        Ok(())
    }

    pub fn held(&self) -> Result<BTreeMap<EventId, Held>> {
        let mut query = self.db.prepare("SELECT id, sender, bytes, sig, since FROM held")?;
        let rows = query.query_map([], |r| {
            let event = SignedEvent { bytes: r.get(2)?, sig: r.get(3)? };
            Ok((r.get(0)?, Held { from: r.get(1)?, event, since: r.get::<_, i64>(4)? as u64 }))
        })?;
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

    pub fn set_friend(&self, friend: &Friend) -> Result<()> {
        let bytes = postcard::to_stdvec(friend)?;
        self.db.execute("INSERT OR REPLACE INTO friends VALUES (?1, ?2)", params![friend.key, bytes])?;
        Ok(())
    }

    pub fn remove_friend(&self, key: &Key) -> Result<()> {
        self.db.execute("DELETE FROM friends WHERE key = ?1", [key])?;
        Ok(())
    }

    pub fn friends(&self) -> Result<Vec<Friend>> {
        let mut query = self.db.prepare("SELECT friend FROM friends")?;
        let rows = query.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
        rows.map(|bytes| Ok(postcard::from_bytes(&bytes?)?)).collect()
    }

    pub fn picture_sizes(&self) -> Result<BTreeMap<PictureId, u64>> {
        let mut query = self.db.prepare("SELECT id, length(data) FROM pictures")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)?.unsigned_abs())))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn picture(&self, id: &PictureId) -> Result<Option<Vec<u8>>> {
        Ok(self.db.query_row("SELECT data FROM pictures WHERE id = ?1", [id], |r| r.get(0)).optional()?)
    }

    pub fn add_picture(&self, id: &PictureId, data: &[u8]) -> Result<()> {
        self.db.execute("INSERT OR IGNORE INTO pictures VALUES (?1, ?2)", params![id, data])?;
        Ok(())
    }

    pub fn remove_picture(&self, id: &PictureId) -> Result<()> {
        self.db.execute("DELETE FROM pictures WHERE id = ?1", [id])?;
        Ok(())
    }
}
