//! The search panel as data: lines of the project's files that contain a text.

/// A line that contains the text searched for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub file: String,
    /// Zero-based, like the column (in characters) of the first occurrence.
    pub line: u32,
    pub column: u32,
    /// The line without its indentation.
    pub text: String,
}

/// The first `limit` lines of `files` (path and text) that contain `query`, in the files' order. Letter case
/// counts only when `query` has an upper-case letter. A blank query finds nothing.
pub fn search<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a str)>,
    query: &str,
    limit: usize,
) -> Vec<Hit> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let exact = query.chars().any(char::is_uppercase);
    files
        .into_iter()
        .flat_map(|(file, text)| {
            text.lines().enumerate().filter_map(move |(line, content)| {
                let column = find(content, query, exact)?;
                Some(Hit {
                    file: file.to_owned(),
                    line: u32::try_from(line).ok()?,
                    column: u32::try_from(column).ok()?,
                    text: content.trim().to_owned(),
                })
            })
        })
        .take(limit)
        .collect()
}

/// The character position of the first occurrence of `query`.
fn find(line: &str, query: &str, exact: bool) -> Option<usize> {
    line.char_indices()
        .map(|(start, _)| line.get(start..).unwrap_or_default())
        .position(|rest| {
            if exact {
                return rest.starts_with(query);
            }
            let mut have = rest.chars().flat_map(char::to_lowercase);
            query
                .chars()
                .flat_map(char::to_lowercase)
                .all(|c| have.next() == Some(c))
        })
}
