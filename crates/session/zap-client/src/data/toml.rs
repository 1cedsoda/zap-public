//! TOML through `toml_edit`, which keeps comments and layout.

use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

use super::{Data, DataError, Step, path_text};

fn parse(text: &str) -> Result<DocumentMut, DataError> {
    text.parse::<DocumentMut>()
        .map_err(|e| DataError::syntax(e.to_string()))
}

pub(super) fn read(text: &str) -> Result<Data, DataError> {
    Ok(table(parse(text)?.as_table()))
}

fn table(table: &Table) -> Data {
    Data::Table(
        table
            .iter()
            .filter(|(_, item)| !item.is_none())
            .map(|(key, item)| (key.to_owned(), from_item(item)))
            .collect(),
    )
}

fn from_item(item: &Item) -> Data {
    match item {
        Item::None => Data::Null,
        Item::Value(value) => from_value(value),
        Item::Table(t) => table(t),
        Item::ArrayOfTables(tables) => Data::List(tables.iter().map(table).collect()),
    }
}

fn from_value(value: &Value) -> Data {
    match value {
        Value::String(s) => Data::Text(s.value().clone()),
        Value::Integer(n) => Data::Number(n.display_repr().into_owned()),
        Value::Float(n) => Data::Number(n.display_repr().into_owned()),
        Value::Boolean(b) => Data::Bool(*b.value()),
        Value::Datetime(d) => Data::Date(d.value().to_string()),
        Value::Array(items) => Data::List(items.iter().map(from_value).collect()),
        Value::InlineTable(t) => Data::Table(t.iter().map(|(k, v)| (k.to_owned(), from_value(v))).collect()),
    }
}

fn to_value(data: &Data) -> Result<Value, DataError> {
    let unfit = || DataError::value(data.to_json());
    Ok(match data {
        Data::Null => return Err(unfit()),
        Data::Bool(b) => Value::from(*b),
        Data::Text(text) => Value::from(text.as_str()),
        Data::Number(text) | Data::Date(text) => {
            let value: Value = text.parse().map_err(|_| unfit())?;
            if matches!(value, Value::Integer(_) | Value::Float(_) | Value::Datetime(_)) {
                value
            } else {
                return Err(unfit());
            }
        }
        Data::List(items) => Value::Array(items.iter().map(to_value).collect::<Result<Array, _>>()?),
        Data::Table(entries) => {
            let mut table = InlineTable::new();
            for (key, value) in entries {
                table.insert(key, to_value(value)?);
            }
            Value::InlineTable(table)
        }
    })
}

/// `value` inside what the steps of `path` lead through.
fn nested(path: &[Step], value: Value) -> Result<Value, DataError> {
    path.iter().rev().try_fold(value, |value, step| match step {
        Step::Key(key) => {
            let mut table = InlineTable::new();
            table.insert(key, value);
            Ok(Value::InlineTable(table))
        }
        Step::Index(0) => Ok(Value::Array(Array::from_iter([value]))),
        Step::Index(_) => Err(DataError::path(path_text(path))),
    })
}

pub(super) fn set(text: &str, path: &[Step], data: &Data) -> Result<String, DataError> {
    let mut document = parse(text)?;
    let value = to_value(data)?;
    if path.is_empty() {
        return Err(DataError::path(String::new()));
    }
    let empty = document.as_table().is_empty();
    set_in_table(document.as_table_mut(), path, value, empty)?;
    Ok(document.to_string())
}

fn missing(path: &[Step]) -> DataError {
    DataError::path(path_text(path))
}

fn set_in_table(table: &mut Table, path: &[Step], value: Value, first: bool) -> Result<(), DataError> {
    let [Step::Key(key), rest @ ..] = path else {
        return Err(missing(path));
    };
    if let Some(item) = table.get_mut(key).filter(|i| !i.is_none()) {
        return set_in_item(item, rest, value);
    }
    let item = match rest {
        [Step::Key(_), deeper @ ..] => {
            let mut inner = Table::new();
            // `[a.b]` says all of a table that holds only tables.
            inner.set_implicit(matches!(deeper, [Step::Key(_), ..]));
            if first {
                inner.decor_mut().set_prefix("");
            }
            set_in_table(&mut inner, rest, value, first)?;
            Item::Table(inner)
        }
        rest => Item::Value(nested(rest, value)?),
    };
    table.insert(key, item);
    Ok(())
}

fn set_in_item(item: &mut Item, path: &[Step], value: Value) -> Result<(), DataError> {
    match item {
        Item::Value(old) => set_in_value(old, path, value),
        _ if path.is_empty() => {
            *item = Item::Value(value);
            Ok(())
        }
        Item::Table(table) => set_in_table(table, path, value, false),
        Item::ArrayOfTables(tables) => {
            let [Step::Index(i), rest @ ..] = path else {
                return Err(missing(path));
            };
            let table = tables.get_mut(*i).ok_or_else(|| missing(path))?;
            set_in_table(table, rest, value, false)
        }
        Item::None => Err(missing(path)),
    }
}

fn set_in_value(old: &mut Value, path: &[Step], mut value: Value) -> Result<(), DataError> {
    match (path, &mut *old) {
        ([], _) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
            Ok(())
        }
        ([Step::Key(key), rest @ ..], Value::InlineTable(table)) => {
            if let Some(inner) = table.get_mut(key) {
                return set_in_value(inner, rest, value);
            }
            table.insert(key, nested(rest, value)?);
            Ok(())
        }
        ([Step::Index(i), rest @ ..], Value::Array(items)) => {
            if let Some(inner) = items.get_mut(*i) {
                return set_in_value(inner, rest, value);
            }
            if *i != items.len() {
                return Err(missing(path));
            }
            // An array of one item a line goes on like that.
            match items.iter().last().map(|v| v.decor().prefix().cloned()) {
                Some(Some(prefix)) => {
                    let mut value = nested(rest, value)?;
                    value.decor_mut().set_prefix(prefix);
                    items.push_formatted(value);
                }
                _ => items.push(nested(rest, value)?),
            }
            Ok(())
        }
        _ => Err(missing(path)),
    }
}

pub(super) fn remove(text: &str, path: &[Step]) -> Result<String, DataError> {
    let mut document = parse(text)?;
    remove_in_table(document.as_table_mut(), path)?;
    Ok(document.to_string())
}

fn remove_in_table(table: &mut Table, path: &[Step]) -> Result<(), DataError> {
    match path {
        [Step::Key(key)] => table.remove(key).map(|_| ()).ok_or_else(|| missing(path)),
        [Step::Key(key), rest @ ..] => {
            let item = table.get_mut(key).ok_or_else(|| missing(path))?;
            remove_in_item(item, rest)?;
            let bare = match item {
                // A comment above the header may be about more than the table.
                Item::Table(t) => {
                    t.is_empty()
                        && t.decor()
                            .prefix()
                            .and_then(|p| p.as_str())
                            .is_none_or(|p| !p.contains('#'))
                }
                _ => false,
            };
            if bare {
                table.remove(key);
            }
            Ok(())
        }
        _ => Err(missing(path)),
    }
}

fn remove_in_item(item: &mut Item, path: &[Step]) -> Result<(), DataError> {
    match (item, path) {
        (Item::Table(table), _) => remove_in_table(table, path),
        (Item::Value(value), _) => remove_in_value(value, path),
        (Item::ArrayOfTables(tables), [Step::Index(i)]) if *i < tables.len() => {
            tables.remove(*i);
            Ok(())
        }
        (Item::ArrayOfTables(tables), [Step::Index(i), rest @ ..]) => {
            remove_in_table(tables.get_mut(*i).ok_or_else(|| missing(path))?, rest)
        }
        _ => Err(missing(path)),
    }
}

fn remove_in_value(value: &mut Value, path: &[Step]) -> Result<(), DataError> {
    match (value, path) {
        (Value::InlineTable(table), [Step::Key(key)]) => {
            table.remove(key).map(|_| ()).ok_or_else(|| missing(path))
        }
        (Value::InlineTable(table), [Step::Key(key), rest @ ..]) => {
            remove_in_value(table.get_mut(key).ok_or_else(|| missing(path))?, rest)
        }
        (Value::Array(items), [Step::Index(i)]) if *i < items.len() => {
            items.remove(*i);
            // The new first item would keep the space after the comma before it.
            if *i == 0
                && let Some(first) = items.get_mut(0)
                && first.decor().prefix().and_then(|p| p.as_str()) == Some(" ")
            {
                first.decor_mut().set_prefix("");
            }
            Ok(())
        }
        (Value::Array(items), [Step::Index(i), rest @ ..]) => {
            remove_in_value(items.get_mut(*i).ok_or_else(|| missing(path))?, rest)
        }
        _ => Err(missing(path)),
    }
}
