//! CSV files as tables: RFC 4180 with the separator found out.

/// The rows of a CSV file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Csv {
    /// The first row.
    pub header: Vec<String>,
    /// The other rows, as they are: a row may be shorter or longer than the header.
    pub rows: Vec<Vec<String>>,
}

/// Reads CSV text. Every text is some CSV file, so there is no error: a quote without an end goes to the end of
/// the text.
pub fn read(text: &str) -> Csv {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = rows(text, separator(text));
    if rows.is_empty() {
        return Csv::default();
    }
    let header = rows.remove(0);
    Csv { header, rows }
}

/// The separator found most often in the first line, outside quotes; a comma when there is none.
fn separator(text: &str) -> char {
    let mut quoted = false;
    let mut counts = [(',', 0usize), (';', 0), ('\t', 0)];
    for c in text.trim_start_matches(['\r', '\n']).chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => break,
            c if !quoted => {
                if let Some((_, n)) = counts.iter_mut().find(|(s, _)| *s == c) {
                    *n += 1;
                }
            }
            _ => {}
        }
    }
    let mut best = counts[0];
    for candidate in counts {
        if candidate.1 > best.1 {
            best = candidate;
        }
    }
    best.0
}

fn rows(text: &str, separator: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            }
            c if quoted => cell.push(c),
            // A quote inside a bare cell is a character (`3/4" pipe`).
            '"' if cell.is_empty() => quoted = true,
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c if c == separator => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    rows
}
