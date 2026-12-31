//! What the code view colours: the classes of the tokens of a file from zap-syntax, and the finer classes
//! the editor server knows from names and types ([`zap_protocol::query::SourceTokens`]).

use std::collections::BTreeMap;
use std::ops::Range;

use zap_base::diag::FileId;
use zap_client::text::diff;
use zap_protocol::query::SourceTokens;
use zap_syntax::highlight::Class;

/// The class names the code view's style resolver knows.
pub fn class_names() -> impl Iterator<Item = &'static str> {
    Class::ALL.iter().map(|c| c.name())
}

/// The highlighted byte ranges of `text`, in order and non-overlapping; text in no class is left out.
pub fn classes(text: &str) -> Vec<(Range<usize>, &'static str)> {
    let found = zap_syntax::highlight::classes(&zap_syntax::parse(FileId(0), text));
    let found = found
        .iter()
        .map(|t| (t.start as usize..t.end as usize, t.class.name()));
    found.collect()
}

/// The colours of one buffer: those of its text at once, with those of the server's last answer for every name that was
/// not touched since.
#[derive(Debug, Default)]
pub struct Highlights {
    text: String,
    /// What the server knows of the names, moved along with every edit of the buffer.
    names: Vec<(Range<usize>, &'static str)>,
    classes: Vec<(Range<usize>, &'static str)>,
}

impl Highlights {
    /// In order and non-overlapping.
    pub fn classes(&self) -> &[(Range<usize>, &'static str)] {
        &self.classes
    }

    /// The buffer changed to `text`.
    pub fn set_text(&mut self, text: &str) {
        self.names = moved(std::mem::take(&mut self.names), &self.text, text);
        text.clone_into(&mut self.text);
        self.merge();
    }

    /// The server classed the names of `source`, its text of the file; the buffer may be ahead of it.
    pub fn set_names(&mut self, source: &str, tokens: &SourceTokens) {
        let classes: Vec<Option<Class>> = tokens.classes.iter().map(|c| Class::from_name(c)).collect();
        let names = tokens
            .tokens
            .iter()
            .filter_map(|(start, end, class)| {
                let class = (*classes.get(*class as usize)?)?;
                Some((*start as usize..*end as usize, class.name()))
            })
            .collect();
        self.names = moved(names, source, &self.text);
        self.merge();
    }

    /// The text decides what is a name: a server's class never replaces that of a keyword, a literal or a comment.
    fn merge(&mut self) {
        let mut all: BTreeMap<usize, (usize, &'static str)> = classes(&self.text)
            .into_iter()
            .map(|(range, class)| (range.start, (range.end, class)))
            .collect();
        for (range, class) in &self.names {
            let before = all.range(..range.end).next_back();
            let free = match before {
                Some((start, (end, old))) if *end > range.start => {
                    *start == range.start && *end == range.end && is_name(old)
                }
                _ => true,
            };
            if free {
                all.insert(range.start, (range.end, class));
            }
        }
        self.classes = all
            .into_iter()
            .map(|(start, (end, class))| (start..end, class))
            .collect();
    }
}

fn is_name(class: &str) -> bool {
    !matches!(
        class,
        "comment" | "doc_comment" | "keyword" | "string" | "date" | "number" | "quantity" | "operator"
    )
}

/// `tokens` of the text `old` in the text `new`, without those the change touches.
fn moved(
    tokens: Vec<(Range<usize>, &'static str)>,
    old: &str,
    new: &str,
) -> Vec<(Range<usize>, &'static str)> {
    let Some(change) = diff(old, new) else {
        return tokens;
    };
    let (start, end) = (change.start as usize, change.end as usize);
    let behind = start + change.insert.len();
    tokens
        .into_iter()
        .filter_map(|(range, class)| {
            if range.end < start {
                Some((range, class))
            } else if range.start > end {
                Some((range.start - end + behind..range.end - end + behind, class))
            } else {
                None
            }
        })
        .collect()
}
