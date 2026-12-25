//! A mailbox in a folder on this PC, for tests. Several programs can use the same one at once.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use anyhow::Result;
use rusqlite::types::{Assign, ValueRef};
use rusqlite::{Connection, ToSql, TransactionBehavior, params_from_iter};
use sha2::{Digest, Sha256};

use crate::{Key, Limits, Rules, SCHEMA, Shelf, Table, Value};

pub type Mailbox = Rules<Tables, Folder>;

pub struct Tables(Mutex<Connection>);
pub struct Folder(PathBuf);

/// Opens the mailbox in `folder`, or makes one. Without an `owner`, everybody may leave things in it.
pub fn open(folder: &Path, owner: Option<Key>) -> Result<Mailbox> {
    let pieces = folder.join("pieces");
    std::fs::create_dir_all(&pieces)?;
    let db = Connection::open(folder.join("mailbox.db"))?;
    db.busy_timeout(Duration::from_secs(10))?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "OFF")?;
    for sql in SCHEMA {
        db.execute_batch(sql)?;
    }
    let owner = owner.and_then(|key| key.first_chunk().copied());
    Ok(Rules { table: Tables(Mutex::new(db)), shelf: Folder(pieces), limits: Limits::default(), owner })
}

impl ToSql for Value {
    fn to_sql(&self, a: Assign) -> rusqlite::Result<()> {
        match self {
            Self::Number(number) => number.to_sql(a),
            Self::Text(text) => text.to_sql(a),
        }
    }
}

impl Table for Tables {
    async fn rows(&self, sql: &str, values: &[Value]) -> Result<Vec<Vec<Value>>> {
        let db = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut query = db.prepare_cached(sql)?;
        let columns = query.column_count();
        let read = |row: &rusqlite::Row| {
            let read = |at| {
                Ok(match row.get_ref(at)? {
                    ValueRef::Integer(number) => Value::Number(number),
                    ValueRef::Text(text) => Value::Text(String::from_utf8_lossy(text).into_owned()),
                    _ => Value::Text(String::new()),
                })
            };
            (0..columns).map(read).collect()
        };
        let rows = query.query_map(params_from_iter(values), read)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    async fn change(&self, all: Vec<(&str, Vec<Value>)>) -> Result<()> {
        let mut db = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let work = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for (sql, values) in all {
            work.execute(sql, params_from_iter(&values))?;
        }
        Ok(work.commit()?)
    }
}

impl Folder {
    fn place(&self, name: &str) -> PathBuf {
        self.0.join(name.replace('/', "-"))
    }
}

impl Shelf for Folder {
    type Body = Vec<u8>;

    async fn put(&self, name: &str, body: Vec<u8>, bytes: u32, sha256: [u8; 32]) -> Result<bool> {
        let good = body.len() == bytes as usize && Sha256::digest(&body)[..] == sha256;
        if good {
            std::fs::write(self.place(name), body)?;
        }
        Ok(good)
    }

    async fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        Ok(std::fs::read(self.place(name)).ok())
    }

    async fn remove(&self, names: Vec<String>) -> Result<()> {
        for name in names {
            let _ = std::fs::remove_file(self.place(&name));
        }
        Ok(())
    }
}
