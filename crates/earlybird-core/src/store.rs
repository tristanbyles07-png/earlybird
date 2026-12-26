use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};

pub(crate) mod locking;

use locking::{IN_THE_CLEAR, Lock, OVERHEAD};

use crate::event::side_by_side;
use crate::node::{Friend, Handed, Held, KeptShare, Left};
use crate::{EventId, Invite, Key, ParcelId, PictureId, ServerId, ShareId, SignedEvent};

/// How the tables are laid out, as a number kept in the file: 0 is what 0.1.0 made. New tables only need the number. To
/// change one that is out there, add a step here that runs once, in a transaction, after copying the file.
const LAYOUT: u32 = 3;

/// This computer's copy, in one SQLite file. What is in it is locked with a key of its own, see `locking`. What it is
/// filed under is not: the ids of servers, messages and people, and the names of settings.
pub(crate) struct Store {
    db: Connection,
    lock: Lock,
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
        let key = locking::open(&db, dir, layout)?;
        if layout < LAYOUT {
            db.pragma_update(None, "user_version", LAYOUT)?;
        }
        Ok(Self { db, lock: key, kept: RefCell::default(), _lock: lock })
    }

    /// Stores our key in the clear, for a sample that opens on any computer.
    #[cfg(test)]
    pub fn show_key(&self) -> Result<()> {
        self.set_meta(locking::STORAGE_KEY, self.lock.key())
    }

    pub fn meta(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let value = self.db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?;
        let clear = |value| {
            if IN_THE_CLEAR.contains(&key) { Ok(value) } else { self.lock.open("meta", key.as_bytes(), value) }
        };
        value.map(clear).transpose()
    }

    /// The keys that start with this, of ones that have no signs in them that mean something else there.
    pub fn meta_keys(&self, start: &str) -> Result<Vec<String>> {
        let mut all = self.db.prepare("SELECT key FROM meta WHERE key GLOB ?1")?;
        let keys = all.query_map([format!("{start}*")], |row| row.get(0))?;
        Ok(keys.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_share(&self, id: &ShareId, kept: &KeptShare, contents: &[u8]) -> Result<()> {
        let root = kept.root.to_str().context("that folder has a name Earlybird cannot write down")?;
        let (root, contents) =
            (self.lock.lock("shares/root", id, root.as_bytes())?, self.lock.lock("shares", id, contents)?);
        self.db.execute(
            "INSERT OR REPLACE INTO shares VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, kept.place, kept.message, root, contents],
        )?;
        Ok(())
    }

    pub fn share(&self, id: &ShareId) -> Result<Option<KeptShare>> {
        let read = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?, r.get::<_, Vec<u8>>(2)?));
        let found =
            self.db.query_row("SELECT place, message, root FROM shares WHERE id = ?1", [id], read).optional()?;
        let clear = |(place, message, root)| {
            let root = String::from_utf8(self.lock.open("shares/root", id, root)?)?;
            Ok(KeptShare { place, message, root: root.into() })
        };
        found.map(clear).transpose()
    }

    pub fn share_contents(&self, id: &ShareId) -> Result<Vec<u8>> {
        let contents = self.db.query_row("SELECT contents FROM shares WHERE id = ?1", [id], |r| r.get(0))?;
        self.lock.open("shares", id, contents)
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
        let locked =
            if IN_THE_CLEAR.contains(&key) { value.to_vec() } else { self.lock.lock("meta", key.as_bytes(), value)? };
        self.db.execute("INSERT OR REPLACE INTO meta VALUES (?1, ?2)", params![key, locked])?;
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
        locking::scrub(&self.db)
    }

    pub fn add_event(&self, server: &ServerId, id: &[u8; 32], event: &SignedEvent) -> Result<()> {
        let locked = self.lock.lock_event("events", id, event)?;
        self.db.execute("INSERT OR IGNORE INTO events VALUES (?1, ?2, ?3, x'')", params![server, id, locked])?;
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
                let mut add = all.prepare_cached("INSERT OR IGNORE INTO events VALUES (?1, ?2, ?3, x'')")?;
                for (id, event) in events {
                    add.execute(params![server, id, self.lock.lock_event("events", id, event)?])?;
                }
            }
            Ok(all.commit()?)
        })
    }

    pub fn events(&self) -> Result<Vec<(ServerId, SignedEvent)>> {
        let mut query = self.db.prepare("SELECT server, id, bytes FROM events")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let rows: Vec<(ServerId, EventId, Vec<u8>)> = rows.collect::<rusqlite::Result<_>>()?;
        let (count, lock) = (rows.len(), &self.lock);
        let events =
            side_by_side(rows, |(server, id, locked)| Some((server, lock.open_event("events", &id, locked).ok()?)));
        // One that is damaged can be had from the others. All of them would mean something else.
        ensure!(count == 0 || !events.is_empty(), "the messages in this data folder do not open");
        Ok(events)
    }

    pub fn remove_events(&self, server: &ServerId, ids: &[EventId]) -> Result<()> {
        let all = self.db.unchecked_transaction()?;
        {
            let mut remove = all.prepare_cached("DELETE FROM events WHERE server = ?1 AND id = ?2")?;
            for id in ids {
                remove.execute(params![server, id])?;
            }
        }
        Ok(all.commit()?)
    }

    pub fn forget_events(&self, server: &ServerId) -> Result<()> {
        self.db.execute("DELETE FROM events WHERE server = ?1", [server])?;
        Ok(())
    }

    pub fn add_talk_events<'a>(&self, events: impl Iterator<Item = (&'a EventId, &'a SignedEvent)>) -> Result<()> {
        let all = self.db.unchecked_transaction()?;
        for (id, event) in events {
            let locked = self.lock.lock_event("talks", id, event)?;
            all.execute("INSERT OR IGNORE INTO talks VALUES (?1, ?2, x'')", params![id, locked])?;
        }
        Ok(all.commit()?)
    }

    /// Removes events of talks, and what is noted about handing them over.
    pub fn remove_talk_events(&self, ids: &[EventId]) -> Result<()> {
        let all = self.db.unchecked_transaction()?;
        for id in ids {
            all.execute("DELETE FROM talks WHERE id = ?1", [id])?;
            all.execute("DELETE FROM owed WHERE id = ?1", [id])?;
        }
        Ok(all.commit()?)
    }

    pub fn talk_events(&self) -> Result<Vec<SignedEvent>> {
        let mut query = self.db.prepare("SELECT id, bytes FROM talks")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let rows: Vec<(EventId, Vec<u8>)> = rows.collect::<rusqlite::Result<_>>()?;
        let lock = &self.lock;
        Ok(side_by_side(rows, |(id, locked)| lock.open_event("talks", &id, locked).ok()))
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
        let handed = self.lock.lock("mail_files", id, &postcard::to_stdvec(handed)?)?;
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
        let clear =
            |(id, handed): (ShareId, _)| Ok((id, postcard::from_bytes(&self.lock.open("mail_files", &id, handed)?)?));
        rows.map(|row| row.map_err(Into::into).and_then(clear)).collect()
    }

    /// Notes a parcel of ours. Should the power go out, it is left once more, which does no harm.
    pub fn set_left(&self, id: &ParcelId, left: &Left) -> Result<()> {
        let left = self.lock.lock("mail_left", id, &postcard::to_stdvec(left)?)?;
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
        let rows = rows.collect::<rusqlite::Result<Vec<(ParcelId, _)>>>()?;
        let clear = |(id, left): (ParcelId, _)| {
            Some((id, postcard::from_bytes(&self.lock.open("mail_left", &id, left).ok()?).ok()?))
        };
        Ok(rows.into_iter().filter_map(clear).collect())
    }

    pub fn hold(&self, id: &EventId, held: &Held) -> Result<()> {
        let locked = self.lock.lock_event("held", id, &held.event)?;
        let row = params![id, held.from, locked, held.since as i64];
        self.db.execute("INSERT OR IGNORE INTO held VALUES (?1, ?2, ?3, x'', ?4)", row)?;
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
        let mut query = self.db.prepare("SELECT id, sender, bytes, since FROM held")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? as u64)))?;
        let rows: Vec<(EventId, Key, Vec<u8>, u64)> = rows.collect::<rusqlite::Result<_>>()?;
        let clear = |(id, from, locked, since)| {
            Some((id, Held { from, event: self.lock.open_event("held", &id, locked).ok()?, since }))
        };
        Ok(rows.into_iter().filter_map(clear).collect())
    }

    pub fn set_pending(&self, server: &ServerId, invite: Option<&Invite>) -> Result<()> {
        match invite {
            Some(invite) => self.db.execute(
                "INSERT OR REPLACE INTO pending VALUES (?1, ?2)",
                params![server, self.lock.lock("pending", server, &postcard::to_stdvec(invite)?)?],
            )?,
            None => self.db.execute("DELETE FROM pending WHERE server = ?1", [server])?,
        };
        Ok(())
    }

    pub fn pending(&self) -> Result<Vec<Invite>> {
        self.all("SELECT server, invite FROM pending", "pending")
    }

    pub fn set_peer(&self, key: &Key, hint: &[u8]) -> Result<()> {
        let hint = self.lock.lock("peers", key, hint)?;
        self.db.execute("INSERT OR REPLACE INTO peers VALUES (?1, ?2)", params![key, hint])?;
        Ok(())
    }

    pub fn peer(&self, key: &Key) -> Result<Option<Vec<u8>>> {
        let hint = self.db.query_row("SELECT hint FROM peers WHERE key = ?1", [key], |r| r.get(0)).optional()?;
        hint.map(|hint| self.lock.open("peers", key, hint)).transpose()
    }

    pub fn set_friend(&self, friend: &Friend) -> Result<()> {
        let bytes = self.lock.lock("friends", &friend.key, &postcard::to_stdvec(friend)?)?;
        self.db.execute("INSERT OR REPLACE INTO friends VALUES (?1, ?2)", params![friend.key, bytes])?;
        Ok(())
    }

    pub fn remove_friend(&self, key: &Key) -> Result<()> {
        self.db.execute("DELETE FROM friends WHERE key = ?1", [key])?;
        Ok(())
    }

    pub fn friends(&self) -> Result<Vec<Friend>> {
        self.all("SELECT key, friend FROM friends", "friends")
    }

    /// Everything in a table whose rows have an id and something locked.
    fn all<T: serde::de::DeserializeOwned>(&self, query: &str, table: &str) -> Result<Vec<T>> {
        let mut query = self.db.prepare(query)?;
        let rows = query.query_map([], |r| Ok((r.get::<_, [u8; 32]>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        rows.map(|row| {
            let (id, locked) = row?;
            Ok(postcard::from_bytes(&self.lock.open(table, &id, locked)?)?)
        })
        .collect()
    }

    pub fn picture_sizes(&self) -> Result<BTreeMap<PictureId, u64>> {
        let mut query = self.db.prepare("SELECT id, length(data) FROM pictures")?;
        let rows =
            query.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)?.unsigned_abs().saturating_sub(OVERHEAD))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn picture(&self, id: &PictureId) -> Result<Option<Vec<u8>>> {
        let data = self.db.query_row("SELECT data FROM pictures WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        data.map(|data| self.lock.open("pictures", id, data)).transpose()
    }

    pub fn add_picture(&self, id: &PictureId, data: &[u8]) -> Result<()> {
        let data = self.lock.lock("pictures", id, data)?;
        self.db.execute("INSERT OR IGNORE INTO pictures VALUES (?1, ?2)", params![id, data])?;
        Ok(())
    }

    pub fn remove_picture(&self, id: &PictureId) -> Result<()> {
        self.db.execute("DELETE FROM pictures WHERE id = ?1", [id])?;
        Ok(())
    }
}
