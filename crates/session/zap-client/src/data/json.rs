//! JSON with the place of every value in the text, so that a change replaces only what it changes. Reads what
//! RFC 8259 allows; objects keep their order.

use std::ops::Range;

use super::{Data, DataError, Step, path_text};

/// Deeper nesting is refused: the readers and views of the model recurse.
const MAX_DEPTH: usize = 200;

struct Node {
    span: Range<usize>,
    kind: Kind,
}

enum Kind {
    Scalar(Data),
    List(Vec<Node>),
    Table(Vec<Member>),
}

struct Member {
    key: String,
    /// Where the quoted key begins.
    start: usize,
    value: Node,
}

struct Parser<'t> {
    text: &'t str,
    at: usize,
}

impl Parser<'_> {
    fn error(&self, what: &str) -> DataError {
        let before = &self.text[..self.at.min(self.text.len())];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        DataError::syntax(format!("line {line}, column {column}: {what}"))
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        if found {
            self.at += 1;
        }
        found
    }

    fn string(&mut self) -> Result<String, DataError> {
        let start = self.at;
        if !self.eat(b'"') {
            return Err(self.error("expected a string"));
        }
        loop {
            match self.peek() {
                None => return Err(self.error("a string without an end")),
                Some(b'"') => break,
                Some(b'\\') => self.at += 2,
                Some(_) => self.at += 1,
            }
        }
        self.at += 1;
        let quoted = self.text.get(start..self.at).unwrap_or("");
        serde_json::from_str(quoted).map_err(|_| {
            self.at = start;
            self.error("a string that is not valid")
        })
    }

    fn value(&mut self, depth: usize) -> Result<Node, DataError> {
        if depth > MAX_DEPTH {
            return Err(self.error("nested too deeply"));
        }
        self.space();
        let start = self.at;
        let kind = match self.peek() {
            Some(b'{') => {
                self.at += 1;
                Kind::Table(self.members(depth)?)
            }
            Some(b'[') => {
                self.at += 1;
                Kind::List(self.items(depth)?)
            }
            Some(b'"') => Kind::Scalar(Data::Text(self.string()?)),
            _ => Kind::Scalar(self.word()?),
        };
        Ok(Node {
            span: start..self.at,
            kind,
        })
    }

    fn word(&mut self) -> Result<Data, DataError> {
        let start = self.at;
        while matches!(
            self.peek(),
            Some(b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'+' | b'-' | b'.')
        ) {
            self.at += 1;
        }
        let word = &self.text[start..self.at];
        match word {
            "null" => Ok(Data::Null),
            "true" => Ok(Data::Bool(true)),
            "false" => Ok(Data::Bool(false)),
            _ if serde_json::from_str::<serde_json::Number>(word).is_ok() => {
                Ok(Data::Number(word.to_owned()))
            }
            _ => {
                self.at = start;
                Err(self.error("expected a value"))
            }
        }
    }

    fn members(&mut self, depth: usize) -> Result<Vec<Member>, DataError> {
        let mut members = Vec::new();
        self.space();
        if self.eat(b'}') {
            return Ok(members);
        }
        loop {
            self.space();
            let start = self.at;
            let key = self.string()?;
            self.space();
            if !self.eat(b':') {
                return Err(self.error("expected `:`"));
            }
            let value = self.value(depth + 1)?;
            members.push(Member { key, start, value });
            self.space();
            if self.eat(b'}') {
                return Ok(members);
            }
            if !self.eat(b',') {
                return Err(self.error("expected `,` or `}`"));
            }
        }
    }

    fn items(&mut self, depth: usize) -> Result<Vec<Node>, DataError> {
        let mut items = Vec::new();
        self.space();
        if self.eat(b']') {
            return Ok(items);
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.space();
            if self.eat(b']') {
                return Ok(items);
            }
            if !self.eat(b',') {
                return Err(self.error("expected `,` or `]`"));
            }
        }
    }
}

fn parse(text: &str) -> Result<Node, DataError> {
    let mut parser = Parser { text, at: 0 };
    let node = parser.value(0)?;
    parser.space();
    if parser.at < text.len() {
        return Err(parser.error("text after the value"));
    }
    Ok(node)
}

pub(super) fn read(text: &str) -> Result<Data, DataError> {
    Ok(data(parse(text)?))
}

fn data(node: Node) -> Data {
    match node.kind {
        Kind::Scalar(data) => data,
        Kind::List(items) => Data::List(items.into_iter().map(data).collect()),
        Kind::Table(members) => Data::Table(members.into_iter().map(|m| (m.key, data(m.value))).collect()),
    }
}

/// `value` inside what the steps of `path` lead through.
fn nested(path: &[Step], value: &Data) -> Result<Data, DataError> {
    path.iter()
        .rev()
        .try_fold(value.clone(), |value, step| match step {
            Step::Key(key) => Ok(Data::Table(vec![(key.clone(), value)])),
            Step::Index(0) => Ok(Data::List(vec![value])),
            Step::Index(_) => Err(DataError::path(path_text(path))),
        })
}

pub(super) fn set(text: &str, path: &[Step], value: &Data) -> Result<String, DataError> {
    let root = parse(text)?;
    let mut node = &root;
    let mut rest = path;
    let splice = |range: Range<usize>, with: &str| {
        let mut out = text.to_owned();
        out.replace_range(range, with);
        out
    };
    while let [step, deeper @ ..] = rest {
        // What a new entry goes after: the last one, or the opening bracket.
        let last = match (&node.kind, step) {
            (Kind::Table(members), Step::Key(key)) => {
                if let Some(member) = members.iter().find(|m| m.key == *key) {
                    node = &member.value;
                    rest = deeper;
                    continue;
                }
                members.last().map(|m| (m.start, m.value.span.end))
            }
            (Kind::List(items), Step::Index(i)) => {
                if let Some(item) = items.get(*i) {
                    node = item;
                    rest = deeper;
                    continue;
                }
                if *i != items.len() {
                    return Err(DataError::path(path_text(path)));
                }
                items.last().map(|n| (n.span.start, n.span.end))
            }
            _ => return Err(DataError::path(path_text(path))),
        };
        let mut entry = nested(deeper, value)?.to_json();
        if let Step::Key(key) = step {
            entry = format!("{}: {entry}", serde_json::Value::from(key.as_str()));
        }
        return Ok(match last {
            Some((start, end)) => {
                let between = gap(text, start);
                let space = if between.is_empty() { " " } else { between };
                splice(end..end, &format!(",{space}{entry}"))
            }
            None => {
                let open = node.span.start + 1;
                let outer = indent(text, node.span.start);
                splice(open..node.span.end - 1, &format!("\n{outer}  {entry}\n{outer}"))
            }
        });
    }
    Ok(splice(node.span.clone(), &value.to_json()))
}

/// The line break and indentation before `at`; empty when something else is before it on its line.
fn gap(text: &str, at: usize) -> &str {
    let before = &text[..at];
    let start = before.trim_end_matches([' ', '\t', '\r', '\n']).len();
    let space = &before[start..];
    match space.rfind('\n') {
        Some(line) => &space[line..],
        None => "",
    }
}

/// The indentation of the line `at` is on.
fn indent(text: &str, at: usize) -> &str {
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let rest = &text[line..];
    &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
}

pub(super) fn remove(text: &str, path: &[Step]) -> Result<String, DataError> {
    let missing = || DataError::path(path_text(path));
    let root = parse(text)?;
    let (last, parents) = path.split_last().ok_or_else(missing)?;
    let mut node = &root;
    for step in parents {
        node = match (&node.kind, step) {
            (Kind::Table(members), Step::Key(key)) => members
                .iter()
                .find(|m| m.key == *key)
                .map(|m| &m.value)
                .ok_or_else(missing)?,
            (Kind::List(items), Step::Index(i)) => items.get(*i).ok_or_else(missing)?,
            _ => return Err(missing()),
        };
    }
    let (spans, at): (Vec<Range<usize>>, Option<usize>) = match (&node.kind, last) {
        (Kind::Table(members), Step::Key(key)) => (
            members.iter().map(|m| m.start..m.value.span.end).collect(),
            members.iter().position(|m| m.key == *key),
        ),
        (Kind::List(items), Step::Index(i)) => (items.iter().map(|n| n.span.clone()).collect(), Some(*i)),
        _ => return Err(missing()),
    };
    let at = at.filter(|i| *i < spans.len()).ok_or_else(missing)?;
    // With one neighbour's comma: up to the next entry, or from the end of the one before.
    let range = match (at.checked_sub(1).and_then(|i| spans.get(i)), spans.get(at + 1)) {
        (_, Some(next)) => spans[at].start..next.start,
        (Some(before), None) => before.end..spans[at].end,
        (None, None) => node.span.start + 1..node.span.end - 1,
    };
    let mut out = text.to_owned();
    out.replace_range(range, "");
    Ok(out)
}
