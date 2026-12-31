//! Postgres: the shared store. The client blocks, so inside an async runtime it belongs on a blocking thread.

use crate::sql::{Driver, Row, Val};
use crate::{Result, StoreError};
use postgres::types::{IsNull, ToSql, Type, private::BytesMut, to_sql_checked};
use postgres::{Client, NoTls, Statement};
use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;

impl From<postgres::Error> for StoreError {
    fn from(e: postgres::Error) -> StoreError {
        // The driver's own text is only "db error"; the server's message is the source.
        let detail = e.source().map(|s| format!(": {s}")).unwrap_or_default();
        StoreError::Database(format!("{e}{detail}"))
    }
}

impl ToSql for Val {
    fn to_sql(
        &self,
        ty: &Type,
        out: &mut BytesMut,
    ) -> std::result::Result<IsNull, Box<dyn Error + Sync + Send>> {
        match self {
            Val::Null => Ok(IsNull::Yes),
            Val::Int(n) => n.to_sql(ty, out),
            Val::Text(s) => s.to_sql(ty, out),
        }
    }
    fn accepts(ty: &Type) -> bool {
        <i64 as ToSql>::accepts(ty) || <String as ToSql>::accepts(ty)
    }
    to_sql_checked!();
}

struct Session {
    client: Client,
    statements: HashMap<String, Statement>,
    /// Between `BEGIN` and its end: a new connection would continue the statements without the transaction.
    in_transaction: bool,
}

pub struct Postgres {
    url: String,
    schema: String,
    session: RefCell<Session>,
}

impl Postgres {
    /// `schema` separates stores in one database; it is created when missing.
    pub fn connect(url: &str, schema: &str) -> Result<Postgres> {
        if schema.is_empty()
            || !schema
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(StoreError::Invalid(format!("schema name `{schema}`")));
        }
        let session = RefCell::new(Postgres::session(url, schema)?);
        Ok(Postgres {
            url: url.to_owned(),
            schema: schema.to_owned(),
            session,
        })
    }

    fn session(url: &str, schema: &str) -> Result<Session> {
        let mut client = Client::connect(url, NoTls)?;
        // Without the schema, `search_path` would silently fall through to nothing.
        client.batch_execute(&format!(
            "SET client_min_messages = warning; SET search_path = {schema}"
        ))?;
        Ok(Session {
            client,
            statements: HashMap::new(),
            in_transaction: false,
        })
    }

    fn with<T>(&self, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let mut s = self.session.borrow_mut();
        // A restarted server ends the connection, not the process that holds it.
        if s.client.is_closed() && !s.in_transaction {
            *s = Postgres::session(&self.url, &self.schema)?;
        }
        f(&mut s)
    }
}

impl Session {
    fn prepare(&mut self, sql: &str) -> Result<Statement> {
        if let Some(st) = self.statements.get(sql) {
            return Ok(st.clone());
        }
        let st = self.client.prepare(&sql.replace('?', "$"))?;
        self.statements.insert(sql.to_owned(), st.clone());
        Ok(st)
    }
}

fn params(vals: &[Val]) -> Vec<&(dyn ToSql + Sync)> {
    vals.iter().map(|v| v as &(dyn ToSql + Sync)).collect()
}

impl Driver for Postgres {
    const TEXT: &'static str = "TEXT COLLATE \"C\"";

    fn query(&self, sql: &str, vals: &[Val]) -> Result<Vec<Row>> {
        self.with(|s| {
            let st = s.prepare(sql)?;
            let rows = s.client.query(&st, &params(vals))?;
            rows.iter()
                .map(|r| {
                    (0..r.len())
                        .map(|i| {
                            Ok(if *r.columns()[i].type_() == Type::INT8 {
                                r.try_get::<_, Option<i64>>(i)?.map_or(Val::Null, Val::Int)
                            } else {
                                r.try_get::<_, Option<String>>(i)?.map_or(Val::Null, Val::Text)
                            })
                        })
                        .collect()
                })
                .collect()
        })
    }

    fn execute(&self, sql: &str, vals: &[Val]) -> Result<()> {
        self.with(|s| {
            let st = s.prepare(sql)?;
            s.client.execute(&st, &params(vals))?;
            Ok(())
        })
    }

    fn batch(&self, sql: &str) -> Result<()> {
        self.with(|s| {
            let begins = sql.starts_with("BEGIN");
            s.in_transaction = begins;
            let done = s.client.batch_execute(sql);
            s.in_transaction = begins && done.is_ok();
            Ok(done?)
        })
    }

    fn begin_setup(&self) -> Result<()> {
        // `CREATE .. IF NOT EXISTS` still fails when two sessions create the same thing at once.
        self.batch(&format!(
            "BEGIN; SELECT pg_advisory_xact_lock(hashtext('zapsourcing.{0}')); CREATE SCHEMA IF NOT EXISTS {0}",
            self.schema
        ))
    }

    fn begin_write(&self) -> Result<()> {
        self.batch("BEGIN; LOCK TABLE log IN EXCLUSIVE MODE")
    }
}
