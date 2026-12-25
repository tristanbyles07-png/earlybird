//! Who may leave what, how much, and who gets it. Written for SQLite, which is what both D1 and the one on this PC are.
//! Only text and whole numbers go in: D1 hands out bytes as long lists of numbers, which takes a Worker too long.

use anyhow::{Context, Result};
use data_encoding::{BASE64_NOPAD, HEXLOWER};

use crate::{
    Answer, Ask, DAY_MS, KEEP_MS, Key, LOCK, Left, MAX_CONTENTS, MAX_FILE, MAX_IDS, MAX_PEOPLE, PIECE, ParcelId,
    Signed, UNFINISHED_MS, Waiting,
};

/// Most parcels listed at once. The rest follow once these are collected.
const MAX_LISTED: i64 = 500;
/// Most parcels cleared away at once.
const MAX_CLEARED: i64 = 50;
/// The longest key, locked for one person.
const MAX_KEY: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Number(i64),
    Text(String),
}

impl Value {
    fn number(&self) -> Result<u64> {
        match self {
            Self::Number(number) => Ok(u64::try_from(*number)?),
            Self::Text(_) => anyhow::bail!("a number was expected"),
        }
    }

    fn text(&self) -> Result<&str> {
        match self {
            Self::Text(text) => Ok(text),
            Self::Number(_) => anyhow::bail!("a text was expected"),
        }
    }

    fn id<const N: usize>(&self) -> Result<[u8; N]> {
        let bytes = HEXLOWER.decode(self.text()?.as_bytes())?;
        bytes.try_into().ok().context("an id has another length")
    }

    fn bytes(&self) -> Result<Vec<u8>> {
        Ok(BASE64_NOPAD.decode(self.text()?.as_bytes())?)
    }
}

fn number(number: u64) -> Value {
    Value::Number(i64::try_from(number).unwrap_or(i64::MAX))
}

fn hex(bytes: &[u8]) -> Value {
    Value::Text(HEXLOWER.encode(bytes))
}

/// Several of them, for `json_each`.
fn list<const N: usize>(ids: &[[u8; N]]) -> Value {
    Value::Text(serde_json::Value::from(ids.iter().map(|id| HEXLOWER.encode(id)).collect::<Vec<_>>()).to_string())
}

/// The tables. A value goes where `?1`, `?2` and so on stand.
#[allow(async_fn_in_trait)] // A Worker has one thread, and what it waits for cannot go to another.
pub trait Table {
    async fn rows(&self, sql: &str, values: &[Value]) -> Result<Vec<Vec<Value>>>;
    /// Does all of it, or nothing.
    async fn change(&self, all: Vec<(&str, Vec<Value>)>) -> Result<()>;
}

/// The first half of a key, which is what the app shows of it. Nobody can make another key that starts the same.
pub type Fingerprint = [u8; 16];

/// Where the pieces of files are.
#[allow(async_fn_in_trait)]
pub trait Shelf {
    type Body;
    /// Says whether it was what it should be. If not, nothing is kept.
    async fn put(&self, name: &str, body: Self::Body, bytes: u32, sha256: [u8; 32]) -> Result<bool>;
    async fn get(&self, name: &str) -> Result<Option<Self::Body>>;
    async fn remove(&self, names: Vec<String>) -> Result<()>;
}

/// Each is run by itself.
pub const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS parcels(id TEXT PRIMARY KEY, sender TEXT NOT NULL, contents TEXT NOT NULL,
        pieces INTEGER NOT NULL, bytes INTEGER NOT NULL, left_ms INTEGER NOT NULL, whole INTEGER NOT NULL)",
    "CREATE INDEX IF NOT EXISTS parcels_by_age ON parcels(left_ms)",
    "CREATE TABLE IF NOT EXISTS people(person TEXT NOT NULL, parcel TEXT NOT NULL, key TEXT NOT NULL,
        PRIMARY KEY(person, parcel)) WITHOUT ROWID",
    "CREATE INDEX IF NOT EXISTS people_by_parcel ON people(parcel)",
    "CREATE TABLE IF NOT EXISTS pieces(parcel TEXT NOT NULL, piece INTEGER NOT NULL, bytes INTEGER NOT NULL,
        PRIMARY KEY(parcel, piece)) WITHOUT ROWID",
    // How much waits: of each sender, and of all, who go by an empty name.
    "CREATE TABLE IF NOT EXISTS used(who TEXT NOT NULL, files INTEGER NOT NULL, bytes INTEGER NOT NULL,
        PRIMARY KEY(who, files)) WITHOUT ROWID",
    "CREATE TRIGGER IF NOT EXISTS more AFTER INSERT ON parcels BEGIN
        INSERT INTO used VALUES (new.sender, new.pieces > 0, new.bytes), ('', new.pieces > 0, new.bytes)
            ON CONFLICT DO UPDATE SET bytes = bytes + excluded.bytes; END",
    "CREATE TRIGGER IF NOT EXISTS less AFTER DELETE ON parcels BEGIN
        UPDATE used SET bytes = bytes - old.bytes WHERE who IN (old.sender, '') AND files = (old.pieces > 0); END",
    "CREATE TABLE IF NOT EXISTS let_in(person TEXT PRIMARY KEY, by TEXT NOT NULL) WITHOUT ROWID",
    "CREATE INDEX IF NOT EXISTS let_in_by ON let_in(by)",
    // Who has looked for parcels, and on which day last.
    "CREATE TABLE IF NOT EXISTS seen(person TEXT PRIMARY KEY, day INTEGER NOT NULL) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS kept_out(person TEXT PRIMARY KEY) WITHOUT ROWID",
];

/// How much may wait here, in bytes.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub files: u64,
    pub files_each: u64,
    pub letters: u64,
    pub letters_each: u64,
    /// How many people one can vouch for.
    pub vouches: u64,
}

impl Default for Limits {
    fn default() -> Self {
        const MB: u64 = 1024 * 1024;
        // Of the 10 GB and the 500 MB that are free, as counted by Cloudflare in thousands.
        Self { files: 9_000_000_000, files_each: 1024 * MB, letters: 400_000_000, letters_each: 20 * MB, vouches: 200 }
    }
}

pub struct Rules<T, S> {
    pub table: T,
    pub shelf: S,
    pub limits: Limits,
    /// The fingerprint of who is let in without anyone vouching for them. Without one, everybody is.
    pub owner: Option<Fingerprint>,
}

fn piece_name(parcel: &str, piece: u64) -> String {
    format!("{parcel}/{piece}")
}

impl<T: Table, S: Shelf> Rules<T, S> {
    /// Answers whatever was asked by whoever signed it.
    pub async fn ask(&self, signed: &Signed, now_ms: u64) -> Result<Answer> {
        match signed.check(now_ms) {
            Ok(ask) => self.answer(&signed.key, ask, now_ms).await,
            Err(answer) => Ok(answer),
        }
    }

    /// The same, for a piece that is brought.
    pub async fn take(&self, signed: &Signed, body: S::Body, now_ms: u64) -> Result<Answer> {
        match signed.check(now_ms) {
            Ok(Ask::Put { id, piece, bytes, sha256 }) => self.put(&signed.key, id, piece, bytes, sha256, body).await,
            Ok(_) => Ok(Answer::Refused("that comes without a piece".into())),
            Err(answer) => Ok(answer),
        }
    }

    /// The same, for a piece that is fetched.
    pub async fn hand_out(&self, signed: &Signed, now_ms: u64) -> Result<Result<S::Body, Answer>> {
        match signed.check(now_ms) {
            Ok(Ask::Get { id, piece }) => Ok(self.get(&signed.key, id, piece).await?.ok_or(Answer::Gone)),
            Ok(_) => Ok(Err(Answer::Refused("that is no piece".into()))),
            Err(answer) => Ok(Err(answer)),
        }
    }

    /// Answers all but `Put` and `Get`, which come with a piece: see `put` and `get`.
    pub async fn answer(&self, who: &Key, ask: Ask, now_ms: u64) -> Result<Answer> {
        match ask {
            Ask::Leave { id, to, contents } => self.leave(who, id, to, contents, 0, 0, now_ms).await,
            Ask::LeaveFile { id, to, contents, pieces, bytes } => {
                if pieces == 0 || bytes == 0 || bytes > MAX_FILE || u64::from(pieces) > bytes {
                    return Ok(Answer::Refused("that is too large, or nothing at all".into()));
                }
                self.leave(who, id, to, contents, pieces, bytes, now_ms).await
            }
            Ask::Finish { id } => {
                let sql = "SELECT pieces, (SELECT count(*) FROM pieces WHERE parcel = id) FROM parcels
                    WHERE id = ?1 AND sender = ?2";
                let found = self.table.rows(sql, &[hex(&id), hex(who)]).await?;
                let Some(row) = found.first() else { return Ok(Answer::Gone) };
                if row[0] != row[1] {
                    return Ok(Answer::Refused("not all of it is here".into()));
                }
                self.table.change(vec![("UPDATE parcels SET whole = 1 WHERE id = ?1", vec![hex(&id)])]).await?;
                Ok(Answer::Done)
            }
            Ask::AlsoFor { id, to } => {
                let Some(to) = people(&to) else { return Ok(Answer::Refused("that is for nobody".into())) };
                if !self.is_let_in(who).await? {
                    return Ok(Answer::NotLetIn);
                }
                if self.sender(&id).await? != Some(*who) {
                    return Ok(Answer::Gone);
                }
                self.table.change(vec![(ADD_PEOPLE, vec![hex(&id), to])]).await?;
                Ok(Answer::Done)
            }
            Ask::Waiting => {
                let sql = "SELECT id, sender, key, pieces, bytes, left_ms FROM people JOIN parcels ON id = parcel
                    WHERE person = ?1 AND whole = 1 AND left_ms > ?2 ORDER BY left_ms, id LIMIT ?3";
                let since = number(now_ms.saturating_sub(KEEP_MS));
                let found = self.table.rows(sql, &[hex(who), since, Value::Number(MAX_LISTED)]).await?;
                let read = |row: Vec<Value>| {
                    Ok(Waiting {
                        id: row[0].id()?,
                        from: row[1].id()?,
                        key: row[2].bytes()?,
                        pieces: row[3].number()? as u32,
                        bytes: row[4].number()?,
                        left_ms: row[5].number()?,
                    })
                };
                let parcels = found.into_iter().map(read).collect::<Result<_>>()?;
                let let_in = self.is_let_in(who).await?;
                if let_in {
                    self.note_seen(who, now_ms / DAY_MS).await?;
                }
                Ok(Answer::Waiting { parcels, let_in })
            }
            Ask::Open { id } => {
                let sql = "SELECT contents FROM people JOIN parcels ON id = parcel
                    WHERE person = ?1 AND parcel = ?2 AND whole = 1";
                let found = self.table.rows(sql, &[hex(who), hex(&id)]).await?;
                Ok(match found.first() {
                    Some(row) => Answer::Contents(row[0].bytes()?),
                    None => Answer::Gone,
                })
            }
            Ask::Collected { ids } => {
                if ids.len() > MAX_IDS {
                    return Ok(Answer::Refused("that is too many at once".into()));
                }
                let theirs = "DELETE FROM people WHERE person = ?1 AND parcel IN (SELECT value FROM json_each(?2))";
                self.table.change(vec![(theirs, vec![hex(who), list(&ids)])]).await?;
                let done = "SELECT id FROM parcels WHERE id IN (SELECT value FROM json_each(?1)) AND whole = 1
                    AND NOT EXISTS (SELECT 1 FROM people WHERE parcel = id)";
                self.remove(self.table.rows(done, &[list(&ids)]).await?).await?;
                Ok(Answer::Done)
            }
            Ask::TakeBack { ids } => {
                if ids.len() > MAX_IDS {
                    return Ok(Answer::Refused("that is too many at once".into()));
                }
                let ours = "SELECT id FROM parcels WHERE id IN (SELECT value FROM json_each(?1)) AND sender = ?2";
                self.remove(self.table.rows(ours, &[list(&ids), hex(who)]).await?).await?;
                Ok(Answer::Done)
            }
            Ask::StillThere { ids } => {
                if ids.len() > MAX_IDS {
                    return Ok(Answer::Refused("that is too many at once".into()));
                }
                let sql = "SELECT id, whole, (SELECT group_concat(person) FROM people WHERE parcel = id),
                    (SELECT group_concat(piece) FROM pieces WHERE parcel = id) FROM parcels
                    WHERE id IN (SELECT value FROM json_each(?1)) AND sender = ?2 AND left_ms > ?3";
                let since = number(now_ms.saturating_sub(KEEP_MS));
                let found = self.table.rows(sql, &[list(&ids), hex(who), since]).await?;
                let read = |row: Vec<Value>| {
                    let parts =
                        |at: usize| row[at].text().unwrap_or_default().split(',').filter(|part| !part.is_empty());
                    let waiting = parts(2).map(|key| Value::Text(key.into()).id()).collect::<Result<_>>()?;
                    let pieces = parts(3).map(|piece| Ok(piece.parse()?)).collect::<Result<_>>()?;
                    Ok(Left { id: row[0].id()?, waiting, whole: row[1].number()? == 1, pieces })
                };
                Ok(Answer::StillThere(found.into_iter().map(read).collect::<Result<_>>()?))
            }
            Ask::Vouch { people } => self.vouch(who, &people).await,
            Ask::Known { people } => {
                if people.len() > MAX_PEOPLE {
                    return Ok(Answer::Refused("that is too many at once".into()));
                }
                if !self.is_let_in(who).await? {
                    return Ok(Answer::NotLetIn);
                }
                let sql = "SELECT person FROM seen WHERE person IN (SELECT value FROM json_each(?1))";
                let found = self.table.rows(sql, &[list(&people)]).await?;
                Ok(Answer::Known(found.iter().map(|row| row[0].id()).collect::<Result<_>>()?))
            }
            Ask::Put { .. } | Ask::Get { .. } => Ok(Answer::Refused("that comes with a piece".into())),
        }
    }

    #[allow(clippy::too_many_arguments)] // What a parcel is.
    async fn leave(
        &self,
        who: &Key,
        id: ParcelId,
        to: Vec<(Key, Vec<u8>)>,
        contents: Vec<u8>,
        pieces: u32,
        bytes: u64,
        now_ms: u64,
    ) -> Result<Answer> {
        let Some(to) = people(&to) else { return Ok(Answer::Refused("that is for nobody".into())) };
        if contents.len() > MAX_CONTENTS {
            return Ok(Answer::Refused("that is too large".into()));
        }
        if !self.is_let_in(who).await? {
            return Ok(Answer::NotLetIn);
        }
        match self.sender(&id).await? {
            // The answer to the first time got lost.
            Some(sender) if sender == *who => return Ok(Answer::Done),
            Some(_) => return Ok(Answer::Refused("there is another parcel with that id".into())),
            None => {}
        }
        let contents = BASE64_NOPAD.encode(&contents);
        let is_file = pieces > 0;
        let bytes = if is_file { bytes } else { contents.len() as u64 };
        let used = "SELECT coalesce(sum(CASE who WHEN '' THEN bytes END), 0), coalesce(sum(CASE who WHEN ?1 THEN bytes
            END), 0) FROM used WHERE who IN ('', ?1) AND files = ?2";
        let used = self.table.rows(used, &[hex(who), number(is_file.into())]).await?;
        let row = used.first().context("a sum is always there")?;
        let (all, each) = match is_file {
            true => (self.limits.files, self.limits.files_each),
            false => (self.limits.letters, self.limits.letters_each),
        };
        if row[0].number()? + bytes > all || row[1].number()? + bytes > each {
            return Ok(Answer::Full);
        }
        let whole = number((!is_file).into());
        let parcel = vec![
            hex(&id),
            hex(who),
            Value::Text(contents),
            number(pieces.into()),
            number(bytes),
            number(now_ms),
            whole,
        ];
        let add = "INSERT INTO parcels VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
        self.table.change(vec![(add, parcel), (ADD_PEOPLE, vec![hex(&id), to])]).await?;
        Ok(Answer::Done)
    }

    /// Takes a piece of a file that was announced.
    pub async fn put(
        &self,
        who: &Key,
        id: ParcelId,
        piece: u32,
        bytes: u32,
        sha256: [u8; 32],
        body: S::Body,
    ) -> Result<Answer> {
        let sql = "SELECT pieces, bytes, whole, (SELECT coalesce(sum(bytes), 0) FROM pieces
            WHERE parcel = id AND piece != ?3) FROM parcels WHERE id = ?1 AND sender = ?2";
        let found = self.table.rows(sql, &[hex(&id), hex(who), number(piece.into())]).await?;
        let Some(row) = found.first() else { return Ok(Answer::Gone) };
        let (pieces, promised, whole, others) =
            (row[0].number()?, row[1].number()?, row[2].number()?, row[3].number()?);
        if whole == 1 && pieces > 0 {
            return Ok(Answer::Done);
        }
        let fits = u64::from(piece) < pieces && bytes as usize <= PIECE + LOCK && others + u64::from(bytes) <= promised;
        if !fits {
            return Ok(Answer::Refused("more than was announced".into()));
        }
        let name = piece_name(&HEXLOWER.encode(&id), piece.into());
        if !self.shelf.put(&name, body, bytes, sha256).await? {
            return Ok(Answer::Refused("it was damaged on the way".into()));
        }
        let note = "INSERT OR REPLACE INTO pieces SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM parcels WHERE id = ?1)";
        self.table.change(vec![(note, vec![hex(&id), number(piece.into()), number(bytes.into())])]).await?;
        Ok(Answer::Done)
    }

    /// Hands out a piece to someone it is for.
    pub async fn get(&self, who: &Key, id: ParcelId, piece: u32) -> Result<Option<S::Body>> {
        let sql = "SELECT 1 FROM people JOIN parcels ON id = parcel WHERE person = ?1 AND parcel = ?2 AND whole = 1";
        if self.table.rows(sql, &[hex(who), hex(&id)]).await?.is_empty() {
            return Ok(None);
        }
        self.shelf.get(&piece_name(&HEXLOWER.encode(&id), piece.into())).await
    }

    /// Clears away what has waited too long, and files that never arrived entirely. Says whether there may be more.
    pub async fn tidy(&self, now_ms: u64) -> Result<bool> {
        let sql = "SELECT id FROM parcels WHERE left_ms <= ?1 OR (whole = 0 AND left_ms <= ?2) LIMIT ?3";
        let before = |age: u64| number(now_ms.saturating_sub(age));
        let old = self.table.rows(sql, &[before(KEEP_MS), before(UNFINISHED_MS), Value::Number(MAX_CLEARED)]).await?;
        let more = old.len() as i64 == MAX_CLEARED;
        self.remove(old).await?;
        Ok(more)
    }

    /// Removes parcels, given as rows with an id.
    async fn remove(&self, parcels: Vec<Vec<Value>>) -> Result<()> {
        if parcels.is_empty() {
            return Ok(());
        }
        let ids = parcels.iter().map(|row| row[0].id::<16>()).collect::<Result<Vec<_>>>()?;
        let sql = "SELECT parcel, piece FROM pieces WHERE parcel IN (SELECT value FROM json_each(?1))";
        let pieces = self.table.rows(sql, &[list(&ids)]).await?;
        let names = pieces.iter().map(|row| Ok(piece_name(row[0].text()?, row[1].number()?)));
        let names = names.collect::<Result<Vec<_>>>()?;
        if !names.is_empty() {
            self.shelf.remove(names).await?;
        }
        let gone = |sql| (sql, vec![list(&ids)]);
        self.table
            .change(vec![
                gone("DELETE FROM pieces WHERE parcel IN (SELECT value FROM json_each(?1))"),
                gone("DELETE FROM people WHERE parcel IN (SELECT value FROM json_each(?1))"),
                gone("DELETE FROM parcels WHERE id IN (SELECT value FROM json_each(?1))"),
            ])
            .await
    }

    async fn sender(&self, id: &ParcelId) -> Result<Option<Key>> {
        let found = self.table.rows("SELECT sender FROM parcels WHERE id = ?1", &[hex(id)]).await?;
        found.first().map(|row| row[0].id()).transpose()
    }

    async fn is_let_in(&self, who: &Key) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM let_in WHERE person = ?1), EXISTS (SELECT 1 FROM kept_out WHERE
            person = ?1)";
        let found = self.table.rows(sql, &[hex(who)]).await?;
        let row = found.first().context("the answer is always there")?;
        let (let_in, kept_out) = (row[0].number()? == 1, row[1].number()? == 1);
        Ok(!kept_out && (let_in || self.owner.is_none_or(|owner| who.starts_with(&owner))))
    }

    /// Written down once a day at most: they ask every few minutes.
    async fn note_seen(&self, who: &Key, day: u64) -> Result<()> {
        let sql = "SELECT 1 FROM seen WHERE person = ?1 AND day = ?2";
        let row = vec![hex(who), number(day)];
        if self.table.rows(sql, &row).await?.is_empty() {
            self.table.change(vec![("INSERT OR REPLACE INTO seen VALUES (?1, ?2)", row)]).await?;
        }
        Ok(())
    }

    async fn vouch(&self, who: &Key, people: &[Key]) -> Result<Answer> {
        if people.len() > MAX_PEOPLE {
            return Ok(Answer::Refused("that is too many at once".into()));
        }
        if !self.is_let_in(who).await? {
            return Ok(Answer::NotLetIn);
        }
        let sql = "SELECT (SELECT count(*) FROM let_in WHERE by = ?1), (SELECT count(DISTINCT value) FROM json_each(?2)
            WHERE value NOT IN (SELECT person FROM let_in))";
        let found = self.table.rows(sql, &[hex(who), list(people)]).await?;
        let row = found.first().context("a count is always there")?;
        if row[0].number()? + row[1].number()? > self.limits.vouches {
            return Ok(Answer::Full);
        }
        let add = "INSERT OR IGNORE INTO let_in SELECT value, ?1 FROM json_each(?2)";
        self.table.change(vec![(add, vec![hex(who), list(people)])]).await?;
        Ok(Answer::Done)
    }

    /// Makes the tables.
    pub async fn set_up(&self) -> Result<()> {
        self.table.change(SCHEMA.iter().map(|sql| (*sql, Vec::new())).collect()).await
    }
}

const ADD_PEOPLE: &str = "INSERT OR IGNORE INTO people SELECT json_extract(value, '$[0]'), ?1,
    json_extract(value, '$[1]') FROM json_each(?2) WHERE true";

/// Who a parcel is for, with its key for each. Nothing if that makes no sense.
fn people(to: &[(Key, Vec<u8>)]) -> Option<Value> {
    let fine = (1..=MAX_PEOPLE).contains(&to.len()) && to.iter().all(|(_, key)| (1..=MAX_KEY).contains(&key.len()));
    let pairs = to.iter().map(|(who, key)| serde_json::json!([HEXLOWER.encode(who), BASE64_NOPAD.encode(key)]));
    fine.then(|| Value::Text(serde_json::Value::Array(pairs.collect()).to_string()))
}

#[cfg(all(test, feature = "local"))]
mod tests;
