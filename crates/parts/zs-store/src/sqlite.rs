//! SQLite: the store of one installation.

use crate::sql::{Driver, Row, Val};
use crate::{Result, StoreError};
use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{Connection, ErrorCode, ToSql};
use std::path::Path;
use std::time::{Duration, Instant};

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> StoreError {
        StoreError::Database(e.to_string())
    }
}

impl ToSql for Val {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Borrowed(match self {
            Val::Null => ValueRef::Null,
            Val::Int(n) => ValueRef::Integer(*n),
            Val::Text(s) => ValueRef::Text(s.as_bytes()),
        }))
    }
}

/// How long a writer waits for its turn.
const BUSY: Duration = Duration::from_secs(60);
pub struct Sqlite {
    db: Connection,
}

/// How much a commit must survive.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Durability {
    /// A power loss: every commit reaches the disk.
    Full,
    /// A crash of the process: what a power loss takes can be computed again.
    Relaxed,
    /// Nothing. For homes that are thrown away after the run: there the wait for the disk is most of the
    /// time and protects nothing.
    Scratch,
}

impl Sqlite {
    pub(crate) fn open(path: &Path, durability: Durability) -> Result<Sqlite> {
        let s = Sqlite::over(Connection::open(path)?)?;
        s.write_ahead()?;
        let sync = match durability {
            Durability::Full => "FULL",
            Durability::Relaxed => "NORMAL",
            Durability::Scratch => "OFF",
        };
        // Ids are hashes, so a write lands anywhere in the indexes. SQLite's own 2 MB would read most pages
        // of a large store again for every part; mapped pages are shared by all handles.
        s.db.execute_batch(&format!(
            "PRAGMA synchronous = {sync}; PRAGMA cache_size = -32000; PRAGMA mmap_size = 2147418112"
        ))?;
        Ok(s)
    }

    /// Readers go on while a writer commits, in this process and in others. SQLite does not wait for the
    /// lock this switch needs, so processes that make a home at the same moment have to take turns here.
    fn write_ahead(&self) -> Result<()> {
        let start = Instant::now();
        loop {
            match self.db.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(())) {
                Err(e)
                    if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) && start.elapsed() < BUSY =>
                {
                    std::thread::sleep(Duration::from_millis(5));
                }
                r => return Ok(r?),
            }
        }
    }
    pub(crate) fn memory() -> Result<Sqlite> {
        Sqlite::over(Connection::open_in_memory()?)
    }

    /// For the search index, which is SQLite in every installation.
    pub(crate) fn connection(&self) -> &Connection {
        &self.db
    }
    fn over(db: Connection) -> Result<Sqlite> {
        db.busy_timeout(BUSY)?;
        db.set_prepared_statement_cache_capacity(128);
        Ok(Sqlite { db })
    }
}

impl Driver for Sqlite {
    const TEXT: &'static str = "TEXT";

    fn query(&self, sql: &str, params: &[Val]) -> Result<Vec<Row>> {
        let mut st = self.db.prepare_cached(sql)?;
        let n = st.column_count();
        let mut rows = st.query(rusqlite::params_from_iter(params))?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let mut row = Vec::with_capacity(n);
            for i in 0..n {
                row.push(match r.get_ref(i)? {
                    ValueRef::Integer(v) => Val::Int(v),
                    ValueRef::Text(t) => Val::Text(String::from_utf8_lossy(t).into_owned()),
                    _ => Val::Null,
                });
            }
            out.push(row);
        }
        Ok(out)
    }

    fn execute(&self, sql: &str, params: &[Val]) -> Result<()> {
        self.db
            .prepare_cached(sql)?
            .execute(rusqlite::params_from_iter(params))?;
        Ok(())
    }

    fn batch(&self, sql: &str) -> Result<()> {
        Ok(self.db.execute_batch(sql)?)
    }

    fn begin_setup(&self) -> Result<()> {
        self.begin_write()
    }

    fn begin_write(&self) -> Result<()> {
        self.batch("BEGIN IMMEDIATE")
    }
}
