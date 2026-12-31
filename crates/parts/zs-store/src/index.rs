//! The search index over parts. It is part of the cache: one row per active part as lists show it, written
//! by whoever can read the part world as a whole, and deleted and filled again at any time.
//!
//! Words are found by their beginning, also behind a separator (`23-5` in `SOT-23-5`), the part number by
//! any piece of it, a single character only as a whole word. All of it is one list of tokens, so that the
//! words of a query are intersected by the full text index itself. Filters and facets are numbers in one narrow table, so a query that
//! matches a quarter of a million parts reads them once and nothing else.

use crate::cache::SqliteCache;
use crate::sqlite::Sqlite;
use crate::{Result, StoreError};
use rusqlite::{OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use zs_model::Id;

/// A part as the index holds it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PartDoc {
    pub id: String,
    /// The number as shown.
    pub number: String,
    /// Everything words are looked for in.
    pub text: String,
    pub maker: String,
    pub category: String,
    pub package: String,
    pub verification: String,
    pub licence: String,
    pub sources: Vec<String>,
    pub stock: Option<i64>,
    pub has_symbol: bool,
    pub has_footprint: bool,
    pub has_body: bool,
    /// What a list shows; returned as it is.
    pub hit: serde_json::Value,
}

/// All conditions hold together; values are those of the facets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndexQuery {
    pub text: String,
    pub maker: Option<String>,
    pub category: Option<String>,
    pub package: Option<String>,
    pub verification: Option<String>,
    pub licence: Option<String>,
    pub source: Option<String>,
    pub in_stock: bool,
    pub has_symbol: bool,
    pub has_footprint: bool,
    pub has_body: bool,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct IndexPage {
    /// The number asked for first, then numbers that start with it, then the rest by number.
    pub hits: Vec<serde_json::Value>,
    pub total: usize,
    /// Log entries and results the index does not have yet, because a sync is still writing them. Not shown;
    /// for whoever wonders about a page.
    pub behind: u64,
    /// `maker`, `category` and `package` with their counts under all other filters, most frequent first.
    pub facets: BTreeMap<String, Vec<(String, usize)>>,
}

/// What has to be indexed again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stale {
    /// The log is indexed up to here; 0 means that nothing is.
    pub head: u64,
    /// Subjects with new results in the cache, and the last mark among them.
    pub subjects: Vec<Id>,
    pub mark: i64,
    /// Somebody is at it and will index what is missing.
    pub announced: bool,
}

pub(crate) const TABLES: [&str; 6] = ["docs", "facets", "names", "sources", "words", "stale"];

/// `detail` and `content` keep only what the queries need: words are matched one by one, never as a phrase.
pub(crate) const CREATE: &str = "
CREATE TABLE docs (n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, hit TEXT NOT NULL);
CREATE TABLE facets (n INTEGER PRIMARY KEY, number TEXT NOT NULL, maker INTEGER NOT NULL, category INTEGER NOT NULL, package INTEGER NOT NULL,
  verification INTEGER NOT NULL, licence INTEGER NOT NULL, flags INTEGER NOT NULL);
CREATE TABLE names (n INTEGER PRIMARY KEY, text TEXT NOT NULL UNIQUE);
CREATE TABLE sources (source INTEGER NOT NULL, n INTEGER NOT NULL, PRIMARY KEY (source, n)) WITHOUT ROWID;
CREATE INDEX sources_n ON sources (n);
CREATE VIRTUAL TABLE words USING fts5(text, content='', contentless_delete=1, detail=none, prefix='2 3 4', tokenize=\"unicode61 tokenchars '_'\");
CREATE TABLE stale (mark INTEGER PRIMARY KEY AUTOINCREMENT, subject TEXT NOT NULL UNIQUE);
";

/// An announcement that is not renewed for this long is void.
const ANNOUNCED_SECS: i64 = 120;
const STOCK: i64 = 1;
const SYMBOL: i64 = 2;
const FOOTPRINT: i64 = 4;
const BODY: i64 = 8;

/// Search by facet needs their names; the longest list of them that anyone reads.
const FACET_VALUES: usize = 100;

/// A word as one token: what separates its pieces becomes `_`, which the tokenizer keeps.
fn token(word: &str) -> String {
    let t: String = word
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    t.trim_matches('_').to_lowercase()
}

/// Every token of a text, and its rest behind each separator.
fn tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for word in text.split_whitespace() {
        let whole = token(word);
        let mut rest = whole.as_str();
        while !rest.is_empty() {
            out.push_str(rest);
            out.push(' ');
            rest = match rest.split_once('_') {
                Some((_, r)) => r.trim_start_matches('_'),
                None => "",
            };
        }
    }
    out
}

/// The number from every character on: a query by prefix then finds any piece of it.
fn pieces(number: &str) -> String {
    let whole = token(number);
    let mut out = String::with_capacity(whole.len() * whole.len() / 2 + 1);
    for (i, c) in whole.char_indices() {
        if c != '_' {
            out.push_str(&whole[i..]);
            out.push(' ');
        }
    }
    out
}

fn number_of(db: &rusqlite::Connection, text: &str) -> rusqlite::Result<Option<i64>> {
    db.prepare_cached("SELECT n FROM names WHERE text = ?1")?
        .query_row([text], |r| r.get(0))
        .optional()
}

fn name(db: &rusqlite::Connection, text: &str) -> rusqlite::Result<i64> {
    if let Some(n) = number_of(db, text)? {
        return Ok(n);
    }
    db.prepare_cached("INSERT INTO names (text) VALUES (?1)")?
        .execute([text])?;
    Ok(db.last_insert_rowid())
}

fn remove(db: &rusqlite::Connection, id: &str) -> rusqlite::Result<()> {
    let known: Option<i64> = db
        .prepare_cached("SELECT n FROM docs WHERE id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()?;
    if let Some(n) = known {
        for sql in [
            "DELETE FROM docs WHERE n = ?1",
            "DELETE FROM facets WHERE n = ?1",
            "DELETE FROM sources WHERE n = ?1",
            "DELETE FROM words WHERE rowid = ?1",
        ] {
            db.prepare_cached(sql)?.execute([n])?;
        }
    }
    Ok(())
}

fn insert(db: &rusqlite::Connection, d: &PartDoc) -> Result<()> {
    let hit = serde_json::to_string(&d.hit).map_err(|e| StoreError::Invalid(e.to_string()))?;
    db.prepare_cached("INSERT INTO docs (id, hit) VALUES (?1, ?2)")?
        .execute(params![d.id, hit])?;
    let n = db.last_insert_rowid();
    let flag = |on: bool, bit: i64| if on { bit } else { 0 };
    let flags = flag(d.stock.unwrap_or(0) > 0, STOCK)
        | flag(d.has_symbol, SYMBOL)
        | flag(d.has_footprint, FOOTPRINT)
        | flag(d.has_body, BODY);
    let number = d.number.to_lowercase();
    db.prepare_cached(
        "INSERT INTO facets (n, number, maker, category, package, verification, licence, flags) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![
        n,
        number,
        name(db, &d.maker)?,
        name(db, &d.category)?,
        name(db, &d.package)?,
        name(db, &d.verification)?,
        name(db, &d.licence)?,
        flags
    ])?;
    for s in &d.sources {
        db.prepare_cached("INSERT OR IGNORE INTO sources (source, n) VALUES (?1, ?2)")?
            .execute([name(db, s)?, n])?;
    }
    db.prepare_cached("INSERT INTO words (rowid, text) VALUES (?1, ?2)")?
        .execute(params![n, tokens(&d.text) + &pieces(&d.number)])?;
    Ok(())
}

pub(crate) fn stale(db: &Sqlite) -> Result<Stale> {
    let c = db.connection();
    let head: Option<i64> = c
        .prepare_cached("SELECT v FROM meta WHERE k = 'indexed'")?
        .query_row([], |r| r.get(0))
        .optional()?;
    let mut out = Stale {
        head: head.unwrap_or(0) as u64,
        ..Stale::default()
    };
    let since: Option<i64> = c
        .prepare_cached("SELECT v FROM meta WHERE k = 'indexing'")?
        .query_row([], |r| r.get(0))
        .optional()?;
    // A process that died in the middle must not hold the index back for good.
    out.announced = since.is_some_and(|t| chrono::Utc::now().timestamp() - t < ANNOUNCED_SECS);
    let mut st = c.prepare_cached("SELECT mark, subject FROM stale ORDER BY mark")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        out.mark = r.get(0)?;
        out.subjects.push(Id(r.get(1)?));
    }
    Ok(out)
}

/// Marks a subject whose result changed. A subject marked again gets a new mark, so one that changes while
/// it is being indexed stays marked.
pub(crate) fn mark(db: &Sqlite, subject: &Id) -> Result<()> {
    db.connection()
        .prepare_cached("INSERT OR REPLACE INTO stale (subject) VALUES (?1)")?
        .execute([subject.as_str()])?;
    Ok(())
}

pub(crate) fn put(db: &Sqlite, docs: &[PartDoc], gone: &[Id]) -> Result<()> {
    let c = db.connection();
    for id in gone {
        remove(c, id.as_str())?;
    }
    for d in docs {
        remove(c, &d.id)?;
        insert(c, d)?;
    }
    Ok(())
}

pub(crate) fn done(db: &Sqlite, head: u64, mark: i64) -> Result<()> {
    let c = db.connection();
    c.execute(
        "INSERT INTO meta (k, v) VALUES ('indexed', ?1) ON CONFLICT (k) DO UPDATE SET v = excluded.v",
        [head as i64],
    )?;
    c.execute("DELETE FROM stale WHERE mark <= ?1", [mark])?;
    Ok(())
}

/// The words of a query as one full text expression; `None` when there is nothing to look for.
fn expression(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split_whitespace()
        .map(token)
        .filter(|t| !t.is_empty())
        // A quote cannot occur in a token. As a beginning, one character would be nearly every part.
        .map(|t| format!("\"{t}\"{}", if t.chars().count() > 1 { "*" } else { "" }))
        .collect();
    (!words.is_empty()).then(|| words.join(" AND "))
}

/// A row of the page, ordered as the page is; the heap drops its largest.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Place(u8, String, i64);

pub(crate) fn search(db: &Sqlite, q: &IndexQuery) -> Result<IndexPage> {
    let c = db.connection();

    let mut params: Vec<Value> = Vec::new();
    // The words drive; left to itself SQLite may walk all parts and look each of them up.
    let mut sql = "SELECT f.n, f.number, f.maker, f.category, f.package FROM ".to_owned();
    let mut wheres: Vec<String> = Vec::new();
    match expression(&q.text) {
        Some(words) => {
            sql.push_str(
                "(SELECT rowid AS n FROM words WHERE words MATCH ?) w CROSS JOIN facets f ON f.n = w.n",
            );
            params.push(Value::Text(words));
        }
        None => sql.push_str("facets f"),
    }
    // A facet counts what the other filters leave, so its own filter is applied after counting.
    let mut own: [Option<i64>; 3] = [None; 3];
    for (i, value) in [&q.maker, &q.category, &q.package].into_iter().enumerate() {
        let Some(value) = value else { continue };
        // No part has the number 0: an unknown value matches nothing and the other facets show that.
        own[i] = Some(number_of(c, value)?.unwrap_or(0));
    }
    for (column, value) in [
        ("verification", &q.verification),
        ("licence", &q.licence),
        ("source", &q.source),
    ] {
        let Some(value) = value else { continue };
        let Some(n) = number_of(c, value)? else {
            return Ok(IndexPage::default());
        };
        wheres.push(match column {
            "source" => "EXISTS (SELECT 1 FROM sources s WHERE s.source = ? AND s.n = f.n)".into(),
            _ => format!("f.{column} = ?"),
        });
        params.push(Value::Integer(n));
    }
    let flags = [
        (q.in_stock, STOCK),
        (q.has_symbol, SYMBOL),
        (q.has_footprint, FOOTPRINT),
        (q.has_body, BODY),
    ];
    let flags: i64 = flags.iter().filter(|(on, _)| *on).map(|(_, bit)| bit).sum();
    if flags != 0 {
        wheres.push(format!("f.flags & {flags} = {flags}"));
    }
    if !wheres.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&wheres.join(" AND "));
    }

    let asked = q.text.trim().to_lowercase();
    let wanted = q.offset.saturating_add(q.limit);
    let mut page: BinaryHeap<Place> = BinaryHeap::new();
    let mut counts: [HashMap<i64, usize>; 3] = Default::default();
    let mut total = 0;
    let mut st = c.prepare_cached(&sql)?;
    let mut rows = st.query(params_from_iter(params))?;
    while let Some(r) = rows.next()? {
        let values: [i64; 3] = [r.get(2)?, r.get(3)?, r.get(4)?];
        let fails = |i: usize| own[i].is_some_and(|n| n != values[i]);
        let failed = (0..3).filter(|i| fails(*i)).count();
        for (i, count) in counts.iter_mut().enumerate() {
            if failed == usize::from(fails(i)) {
                *count.entry(values[i]).or_default() += 1;
            }
        }
        if failed > 0 {
            continue;
        }
        total += 1;
        let number = r.get_ref(1)?.as_str().unwrap_or_default();
        let class = match () {
            () if asked.is_empty() => 2,
            () if number == asked => 0,
            () if number.starts_with(&asked) => 1,
            () => 2,
        };
        // Most rows of a broad query are not on the page, so they are compared before they are copied.
        let on_page = page.len() < wanted
            || page
                .peek()
                .is_some_and(|last| (class, number) < (last.0, last.1.as_str()));
        if on_page {
            page.push(Place(class, number.to_owned(), r.get(0)?));
            if page.len() > wanted {
                page.pop();
            }
        }
    }
    drop(rows);

    let mut hits = Vec::new();
    for Place(_, _, n) in page.into_sorted_vec().into_iter().skip(q.offset) {
        let hit: String = c
            .prepare_cached("SELECT hit FROM docs WHERE n = ?1")?
            .query_row([n], |r| r.get(0))?;
        hits.push(serde_json::from_str(&hit).map_err(|e| StoreError::Corrupt(e.to_string()))?);
    }
    let mut facets = BTreeMap::new();
    for (facet, count) in ["maker", "category", "package"].into_iter().zip(counts) {
        let mut count: Vec<(i64, usize)> = count.into_iter().collect();
        count.sort_unstable_by_key(|(n, times)| (std::cmp::Reverse(*times), *n));
        count.truncate(FACET_VALUES);
        let mut named = Vec::with_capacity(count.len());
        for (n, times) in count {
            let text: String = c
                .prepare_cached("SELECT text FROM names WHERE n = ?1")?
                .query_row([n], |r| r.get(0))?;
            if !text.is_empty() {
                named.push((text, times));
            }
        }
        facets.insert(facet.to_owned(), named);
    }
    Ok(IndexPage {
        hits,
        total,
        behind: 0,
        facets,
    })
}

impl SqliteCache {
    pub(crate) fn drop_index(db: &Sqlite) -> Result<()> {
        for t in TABLES {
            db.connection()
                .execute_batch(&format!("DROP TABLE IF EXISTS {t}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    fn doc(id: &str, number: &str, maker: &str, text: &str, package: &str) -> PartDoc {
        PartDoc {
            id: id.into(),
            number: number.into(),
            text: format!("{maker} {text} {package}"),
            maker: maker.into(),
            category: "ldo".into(),
            package: package.into(),
            sources: vec!["jlcpcb".into()],
            stock: Some(5),
            hit: serde_json::json!(id),
            ..PartDoc::default()
        }
    }

    fn ask(s: &Store, text: &str, change: impl FnOnce(&mut IndexQuery)) -> (Vec<String>, usize) {
        let mut q = IndexQuery {
            text: text.into(),
            limit: 10,
            ..IndexQuery::default()
        };
        change(&mut q);
        let page = s.cache().search(&q).unwrap();
        let ids = page.hits.iter().map(|h| h.as_str().unwrap().to_owned());
        (ids.collect(), page.total)
    }

    #[test]
    fn numbers_by_any_piece_and_words_by_their_beginning() {
        let s = Store::memory();
        let docs = [
            doc("a", "TPAP2112K-3.3", "Tech Public", "3.3V regulator", "SOT-23-5"),
            doc("b", "AP2112K-3.3TRG1", "Diodes", "LDO 3.3V C51118", "SOT-23-5"),
            doc("c", "AP2112K-3.3", "Diodes", "LDO \"fixed\"", "SOT-89-3"),
        ];
        s.cache().index_put(&docs, &[]).unwrap();
        let all = |t: &str| ask(&s, t, |_| {});
        // The number itself, numbers that start with it, then the rest.
        assert_eq!(all("AP2112K-3.3").0, ["c", "b", "a"]);
        assert_eq!(all("ap2112").0, ["c", "b", "a"]);
        assert_eq!(all("23-5 diodes").0, ["b"]);
        assert_eq!(all("regul").0, ["a"]);
        assert_eq!(all("egul").1, 0);
        assert_eq!(all("c51118").0, ["b"]);
        assert_eq!(all("112k-3").1, 3, "a piece out of the middle");
        assert_eq!(all("k-3.3t").0, ["b"]);
        assert_eq!(all("d").1, 0, "one character is a word or nothing");
        assert_eq!(all("\"fixed\"").0, ["c"]);
        assert_eq!(all("").1, 3);
        assert_eq!(all("  - ").1, 3);
    }

    #[test]
    fn filters_facets_pages_and_replacement() {
        let s = Store::memory();
        let docs = [
            doc("a", "AA1", "X", "", "SOT-23-5"),
            doc("b", "AA2", "X", "", "SOIC-8"),
            doc("c", "AA3", "Y", "", "SOIC-8"),
        ];
        s.cache().index_put(&docs, &[]).unwrap();
        let soic = |q: &mut IndexQuery| q.package = Some("SOIC-8".into());
        assert_eq!(ask(&s, "aa", soic), (vec!["b".into(), "c".into()], 2));
        let second = |q: &mut IndexQuery| (q.limit, q.offset) = (1, 1);
        assert_eq!(ask(&s, "", second), (vec!["b".into()], 3));
        let page = s.cache().search(&IndexQuery::default()).unwrap();
        assert_eq!(page.facets["maker"], [("X".into(), 2), ("Y".into(), 1)]);
        let narrowed = IndexQuery {
            maker: Some("Y".into()),
            ..IndexQuery::default()
        };
        let page = s.cache().search(&narrowed).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.facets["maker"].len(), 2, "the others stay to choose from");
        assert_eq!(page.facets["package"], [("SOIC-8".into(), 1)]);
        assert_eq!(ask(&s, "", |q| q.source = Some("digikey".into())).1, 0);
        assert_eq!(ask(&s, "", |q| q.has_symbol = true).1, 0);
        assert_eq!(ask(&s, "", |q| q.in_stock = true).1, 3);

        let mut moved = doc("a", "B1", "Z", "", "SOT-23-5");
        moved.has_symbol = true;
        s.cache().index_put(&[moved], &[Id("b".into())]).unwrap();
        assert_eq!(ask(&s, "aa", |_| {}), (vec!["c".into()], 1));
        assert_eq!(ask(&s, "b1", |q| q.has_symbol = true).0, ["a"]);
    }

    #[test]
    fn a_subject_that_changes_while_it_is_indexed_stays_marked() {
        let s = Store::memory();
        let id = Id("part_x".into());
        s.cache().touch(&id).unwrap();
        let first = s.cache().stale().unwrap();
        assert_eq!((first.head, first.subjects.len()), (0, 1));
        s.cache().touch(&id).unwrap();
        s.cache().index_done(7, first.mark).unwrap();
        let after = s.cache().stale().unwrap();
        assert_eq!((after.head, after.subjects), (7, vec![id]));
    }
}
