//! The sessions in SQLite. The file has the owner tokens of the editors, so only its user reads it.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension as _, Row, params};

use crate::error::{ControlError, Result};
use crate::session::{Person, Session, SessionId, SessionState};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
  id TEXT PRIMARY KEY,
  repo TEXT NOT NULL,
  reference TEXT,
  dir TEXT NOT NULL,
  owner TEXT NOT NULL,
  full_name TEXT NOT NULL,
  email TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('starting', 'running', 'paused')),
  created INTEGER NOT NULL,
  last_active INTEGER NOT NULL,
  base TEXT,
  pushed TEXT,
  trouble TEXT,
  backend TEXT NOT NULL,
  place TEXT,
  token TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS participants (
  session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  full_name TEXT NOT NULL,
  email TEXT NOT NULL,
  token TEXT,
  PRIMARY KEY (session, name)
) STRICT;
CREATE TABLE IF NOT EXISTS revoked (
  session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  PRIMARY KEY (session, name)
) STRICT;
CREATE TABLE IF NOT EXISTS agents (
  session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  token_sha256 TEXT NOT NULL,
  expires INTEGER,
  PRIMARY KEY (session, name)
) STRICT;
";

/// A session with what only this service knows.
#[derive(Clone)]
pub struct Entry {
    pub session: Session,
    /// The commit it started from.
    pub base: Option<String>,
    /// What the backend calls its place; `None` before it made one.
    pub place: Option<String>,
    /// The owner token of its editor.
    pub token: String,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("session", &self.session)
            .field("base", &self.base)
            .field("place", &self.place)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct Store {
    db: Mutex<Connection>,
    /// The backend whose sessions these are.
    backend: &'static str,
}

const COLUMNS: &str = "id, repo, reference, dir, owner, full_name, email, state, created, last_active, base, pushed, \
                       trouble, place, token";

fn state_name(state: SessionState) -> &'static str {
    match state {
        SessionState::Starting => "starting",
        SessionState::Running => "running",
        SessionState::Paused => "paused",
    }
}

fn entry(row: &Row<'_>) -> rusqlite::Result<Entry> {
    let bad =
        |i: usize| rusqlite::Error::InvalidColumnType(i, "text".to_owned(), rusqlite::types::Type::Text);
    let state = match row.get::<_, String>(7)?.as_str() {
        "starting" => SessionState::Starting,
        "running" => SessionState::Running,
        "paused" => SessionState::Paused,
        _ => return Err(bad(7)),
    };
    Ok(Entry {
        session: Session {
            id: SessionId::parse(&row.get::<_, String>(0)?).ok_or_else(|| bad(0))?,
            repo: row.get(1)?,
            reference: row.get(2)?,
            dir: row.get(3)?,
            owner: Person {
                name: row.get(4)?,
                full_name: row.get(5)?,
                email: row.get(6)?,
            },
            state,
            created: row.get(8)?,
            last_active: row.get(9)?,
            pushed: row.get(11)?,
            trouble: row.get(12)?,
        },
        base: row.get(10)?,
        place: row.get(13)?,
        token: row.get(14)?,
    })
}

impl Store {
    /// Opens the database `file`, which is made if it is not there.
    pub fn open(file: &Path, backend: &'static str) -> Result<Store> {
        // Before SQLite does, with the mode it would not set.
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(file).map_err(|e| ControlError::at(file, e))?;
        let db = Connection::open(file).map_err(|e| ControlError::store(e))?;
        // With a log a commit waits for the disk once, or not at all in `note`; with a journal a few times.
        db.pragma_update(None, "journal_mode", "WAL")
            .and_then(|()| db.pragma_update(None, "synchronous", "FULL"))
            .and_then(|()| db.pragma_update(None, "foreign_keys", true))
            .and_then(|()| db.execute_batch(SCHEMA))
            .map_err(|e| ControlError::store(e))?;
        Ok(Store {
            db: Mutex::new(db),
            backend,
        })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, sql: &str, values: impl rusqlite::Params) -> Result<usize> {
        self.db().execute(sql, values).map_err(|e| ControlError::store(e))
    }

    /// A change nobody waits for the disk for. A crash of this process does not lose it; one of the machine may, up to the
    /// next [`Store::change`]. So only for what is no harm to lose: never for who may do what.
    fn note(&self, sql: &str, values: impl rusqlite::Params) -> Result<()> {
        let db = self.db();
        let noted = db
            .pragma_update(None, "synchronous", "NORMAL")
            .and_then(|()| db.execute(sql, values));
        let restored = db.pragma_update(None, "synchronous", "FULL");
        noted.and(restored).map_err(|e| ControlError::store(e))
    }
    /// Adds a session, unless there are `limit` already.
    pub fn add_within(&self, entry: &Entry, limit: usize) -> Result<()> {
        let s = &entry.session;
        let added = self.change(
            &format!(
                "INSERT INTO sessions ({COLUMNS}, backend) SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16
                 WHERE (SELECT count(*) FROM sessions WHERE backend = ?16) < ?17"
            ),
            params![
                s.id.as_str(),
                s.repo,
                s.reference,
                s.dir,
                s.owner.name,
                s.owner.full_name,
                s.owner.email,
                state_name(s.state),
                s.created,
                s.last_active,
                entry.base,
                s.pushed,
                s.trouble,
                entry.place,
                entry.token,
                self.backend,
                i64::try_from(limit).unwrap_or(i64::MAX),
            ],
        )?;
        if added == 0 {
            return Err(ControlError::too_many_sessions(limit));
        }
        self.add_member(&s.id, &s.owner)
    }

    /// The sessions of this backend, newest first.
    pub fn all(&self) -> Result<Vec<Entry>> {
        let db = self.db();
        let sql = format!("SELECT {COLUMNS} FROM sessions WHERE backend = ?1 ORDER BY created DESC, id");
        let mut statement = db.prepare(&sql).map_err(|e| ControlError::store(e))?;
        let rows = statement
            .query_map([self.backend], entry)
            .and_then(Iterator::collect);
        rows.map_err(|e| ControlError::store(e))
    }

    pub fn get(&self, id: &SessionId) -> Result<Entry> {
        let sql = format!("SELECT {COLUMNS} FROM sessions WHERE id = ?1 AND backend = ?2");
        let found = self
            .db()
            .query_row(&sql, [id.as_str(), self.backend], entry)
            .optional();
        found
            .map_err(|e| ControlError::store(e))?
            .ok_or_else(|| ControlError::unknown_session(id.to_string()))
    }

    pub fn remove(&self, id: &SessionId) -> Result<()> {
        self.change("DELETE FROM sessions WHERE id = ?1", [id.as_str()])
            .map(drop)
    }

    pub fn set_state(&self, id: &SessionId, state: SessionState) -> Result<()> {
        self.change(
            "UPDATE sessions SET state = ?2 WHERE id = ?1",
            [id.as_str(), state_name(state)],
        )
        .map(drop)
    }

    pub fn set_place(&self, id: &SessionId, place: &str, base: &str) -> Result<()> {
        self.change(
            "UPDATE sessions SET place = ?2, base = ?3 WHERE id = ?1",
            [id.as_str(), place, base],
        )
        .map(drop)
    }

    /// Notes that somebody worked in the session.
    pub fn set_active(&self, id: &SessionId, at: u64) -> Result<()> {
        self.note(
            "UPDATE sessions SET last_active = ?2 WHERE id = ?1",
            params![id.as_str(), at],
        )
    }

    /// Notes that a paused session runs again. The first request after the pause goes through here, and two commits on a busy
    /// disk took up to 3 s of it. If it is lost, the sandbox service pauses the sandbox when its time is over.
    pub fn set_awake(&self, id: &SessionId) -> Result<()> {
        self.note(
            "UPDATE sessions SET state = ?2 WHERE id = ?1",
            [id.as_str(), state_name(SessionState::Running)],
        )
    }
    pub fn set_pushed(&self, id: &SessionId, commit: &str) -> Result<()> {
        self.change(
            "UPDATE sessions SET pushed = ?2 WHERE id = ?1",
            [id.as_str(), commit],
        )
        .map(drop)
    }

    pub fn set_trouble(&self, id: &SessionId, trouble: Option<&str>) -> Result<()> {
        self.change(
            "UPDATE sessions SET trouble = ?2 WHERE id = ?1",
            params![id.as_str(), trouble],
        )
        .map(drop)
    }

    // ---- people ----------------------------------------------------------------------------------------------------

    /// Lets `person` into the session; their name and address are the newest given.
    pub fn add_member(&self, id: &SessionId, person: &Person) -> Result<()> {
        self.change(
            "INSERT INTO participants (session, name, full_name, email) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (session, name) DO UPDATE SET full_name = excluded.full_name, email = excluded.email",
            [id.as_str(), &person.name, &person.full_name, &person.email],
        )
        .map(drop)
    }

    pub fn members(&self, id: &SessionId) -> Result<Vec<Person>> {
        let db = self.db();
        let sql = "SELECT name, full_name, email FROM participants WHERE session = ?1 ORDER BY name";
        let mut statement = db.prepare(sql).map_err(|e| ControlError::store(e))?;
        let rows = statement
            .query_map([id.as_str()], |row| {
                Ok(Person {
                    name: row.get(0)?,
                    full_name: row.get(1)?,
                    email: row.get(2)?,
                })
            })
            .and_then(Iterator::collect);
        rows.map_err(|e| ControlError::store(e))
    }

    /// The token of a member in the editor, once it has one.
    pub fn member_token(&self, id: &SessionId, name: &str) -> Result<Option<String>> {
        let sql = "SELECT token FROM participants WHERE session = ?1 AND name = ?2";
        let found = self
            .db()
            .query_row(sql, [id.as_str(), name], |row| row.get(0))
            .optional();
        found.map(Option::flatten).map_err(|e| ControlError::store(e))
    }

    pub fn set_member_token(&self, id: &SessionId, name: &str, token: &str) -> Result<()> {
        self.change(
            "UPDATE participants SET token = ?3 WHERE session = ?1 AND name = ?2",
            [id.as_str(), name, token],
        )
        .map(drop)
    }

    // ---- agents ----------------------------------------------------------------------------------------------------

    pub fn add_agent(&self, id: &SessionId, name: &str, hash: &str, expires: u64) -> Result<()> {
        self.change(
            "INSERT OR REPLACE INTO agents (session, name, token_sha256, expires) VALUES (?1, ?2, ?3, ?4)",
            params![id.as_str(), name, hash, expires],
        )
        .map(drop)
    }

    /// Whether there is an agent of the name, also one whose rights ended.
    pub fn has_agent(&self, id: &SessionId, name: &str) -> Result<bool> {
        let sql = "SELECT 1 FROM agents WHERE session = ?1 AND name = ?2";
        let found = self
            .db()
            .query_row(sql, [id.as_str(), name], |_| Ok(()))
            .optional();
        found.map(|f| f.is_some()).map_err(|e| ControlError::store(e))
    }

    pub fn remove_member(&self, id: &SessionId, name: &str) -> Result<bool> {
        let sql = "DELETE FROM participants WHERE session = ?1 AND name = ?2";
        self.change(sql, [id.as_str(), name]).map(|n| n > 0)
    }

    /// Forgets the tokens of `name` and notes that the editor still knows them.
    pub fn revoke(&self, id: &SessionId, name: &str) -> Result<()> {
        // The note first: without it a crash in between would leave the token in the editor.
        let who = [id.as_str(), name];
        self.change(
            "INSERT OR IGNORE INTO revoked (session, name) VALUES (?1, ?2)",
            who,
        )?;
        self.change("DELETE FROM agents WHERE session = ?1 AND name = ?2", who)?;
        self.change(
            "UPDATE participants SET token = NULL WHERE session = ?1 AND name = ?2",
            who,
        )
        .map(drop)
    }

    /// Whose tokens the editor of the session still has to forget.
    pub fn revoked(&self, id: &SessionId) -> Result<Vec<String>> {
        let db = self.db();
        let sql = "SELECT name FROM revoked WHERE session = ?1 ORDER BY name";
        let mut statement = db.prepare(sql).map_err(|e| ControlError::store(e))?;
        let rows = statement
            .query_map([id.as_str()], |row| row.get(0))
            .and_then(Iterator::collect);
        rows.map_err(|e| ControlError::store(e))
    }

    pub fn settled(&self, id: &SessionId, name: &str) -> Result<()> {
        self.change(
            "DELETE FROM revoked WHERE session = ?1 AND name = ?2",
            [id.as_str(), name],
        )
        .map(drop)
    }
    /// The names of the agents whose tokens have not ended, with the hashes of these.
    pub fn agents(&self, id: &SessionId, now: u64) -> Result<Vec<(String, String)>> {
        let db = self.db();
        let sql =
            "SELECT name, token_sha256 FROM agents WHERE session = ?1 AND (expires IS NULL OR expires > ?2)";
        let mut statement = db.prepare(sql).map_err(|e| ControlError::store(e))?;
        let rows = statement
            .query_map(params![id.as_str(), now], |row| Ok((row.get(0)?, row.get(1)?)))
            .and_then(Iterator::collect);
        rows.map_err(|e| ControlError::store(e))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn a_note_is_there_for_the_next_process_and_only_for_its_user() {
        let dir = std::env::temp_dir().join(format!("zap-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sessions.db");
        let id = SessionId::parse("abcdefghijklmnopqrst").unwrap();
        let entry = Entry {
            session: Session {
                id: id.clone(),
                repo: String::new(),
                reference: None,
                dir: String::new(),
                owner: Person {
                    name: "ada".to_owned(),
                    full_name: String::new(),
                    email: String::new(),
                },
                state: SessionState::Paused,
                created: 0,
                last_active: 0,
                pushed: None,
                trouble: None,
            },
            base: None,
            place: None,
            token: "token".to_owned(),
        };
        let store = Store::open(&file, "test").unwrap();
        store.add_within(&entry, 1).unwrap();
        store.set_awake(&id).unwrap();
        store.set_active(&id, 7).unwrap();
        // What counts waits for the disk again.
        let level = store
            .db()
            .pragma_query_value(None, "synchronous", |row| row.get::<_, i64>(0));
        assert_eq!(level.unwrap(), 2);

        // The first is not closed: as after a crash.
        let session = Store::open(&file, "test").unwrap().get(&id).unwrap().session;
        assert_eq!((session.state, session.last_active), (SessionState::Running, 7));
        for entry in std::fs::read_dir(&dir).unwrap() {
            let mode = entry.unwrap().metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
