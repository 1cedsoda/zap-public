//! Changes and conflicts in words, as `zap diff` and `zap merge` print them.

use zap_base::num::{Decimal, Nm, math};

use super::{Change, Conflict};

#[cfg(test)]
mod tests;

/// `change` for a person, without the file: `~ Main.r_hi.value: 24kΩ becomes 27kΩ`, `~ c3 moved by 1.2mm: ..`,
/// `+ Main.r3: let r3 = ..`. What is there twice as text is shown whole, over several lines when it has several.
pub fn describe(change: &Change) -> String {
    let subject = subject(&change.path, &change.property);
    let shown = |text: &str| value(text, &change.property);
    // Lines only one version has are an empty text in the other.
    let present = |text: &'_ Option<String>| text.clone().filter(|t| !t.is_empty());
    match (&present(&change.before), &present(&change.after)) {
        (None, None) => format!("~ {subject} changed"),
        (Some(old), Some(new)) => {
            let (old, new) = (shown(old), shown(new));
            if let Some((object, distance)) = moved(change, &old, &new) {
                return format!("~ {object} moved by {distance}: {old} becomes {new}");
            }
            if old.contains('\n') || new.contains('\n') {
                return format!("~ {subject}{}{}", block('-', &old), block('+', &new));
            }
            format!("~ {subject}: {old} becomes {new}")
        }
        (None, Some(new)) => one_sided('+', &subject, &shown(new)),
        (Some(old), None) => one_sided('-', &subject, &shown(old)),
    }
}

impl Conflict {
    /// `Main.r1.value: ours 12kΩ, theirs 15kΩ, before 10kΩ`; for a whole statement or file, without its text.
    pub fn describe(&self) -> String {
        let subject = subject(&self.path, &self.property);
        let side = |text: &Option<String>| match text {
            None => "removed".to_owned(),
            Some(text) => {
                let text = value(text, &self.property);
                if text.contains('\n') || self.property.is_empty() {
                    "changed".to_owned()
                } else {
                    text
                }
            }
        };
        let before = match &self.base {
            None => String::new(),
            Some(_) if self.property.is_empty() => String::new(),
            Some(_) => format!(", before {}", side(&self.base)),
        };
        if self.base.is_none() {
            return format!("{subject}: added by both, differently");
        }
        format!(
            "{subject}: ours {}, theirs {}{before}",
            side(&self.ours),
            side(&self.theirs)
        )
    }
}

fn one_sided(sign: char, subject: &str, text: &str) -> String {
    if text.contains('\n') {
        format!("{sign} {subject}{}", block(sign, text))
    } else {
        format!("{sign} {subject}: {text}")
    }
}

/// The lines of `text`, without the indentation they share, each behind `sign` on a line of its own.
fn block(sign: char, text: &str) -> String {
    let indent = |line: &str| line.len() - line.trim_start().len();
    // The first line of a statement starts at its first token.
    let shared = text
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(indent)
        .min()
        .unwrap_or(0);
    text.lines()
        .enumerate()
        .map(|(i, line)| {
            let line = line.get(if i == 0 { 0 } else { shared }..).unwrap_or("");
            format!("\n    {sign} {line}")
        })
        .collect()
}

/// Steps of a property that are only how the statement is written: the value of `let r = R(value: 1)` is `r.value`.
const STRUCTURE: &[&str] = &["head", "value", "rest", "body", "arguments", "fields"];

/// What changed, by the object and its property.
fn subject(path: &str, property: &str) -> String {
    let bare = matches!(property, "head" | "value");
    let mut property = property;
    while let Some((first, rest)) = property.split_once('.')
        && STRUCTURE.contains(&first)
    {
        property = rest;
    }
    if path.is_empty() {
        return if property.is_empty() { "the file" } else { property }.to_owned();
    }
    if bare || property.is_empty() {
        return path.to_owned();
    }
    let words = property.contains(' ') || path.contains(' ');
    format!("{path}{}{property}", if words { " " } else { "." })
}

/// The text of a property without the words that name it (`= 1`, `at (1mm, 2mm)`, `power: 1W`).
fn value(text: &str, property: &str) -> String {
    let text = text.trim();
    let name = property.rsplit('.').next().unwrap_or("");
    let bare = text
        .strip_prefix(name)
        .filter(|rest| !name.is_empty() && rest.starts_with([' ', ':', '=']))
        .unwrap_or(text)
        .trim_start();
    let bare = bare
        .strip_prefix([':', '='])
        .filter(|rest| !rest.starts_with([':', '=']))
        .unwrap_or(bare);
    match bare.trim() {
        "" => text.to_owned(),
        bare => bare.to_owned(),
    }
}

/// The object a placement places and how far it moved, when both places are written as plain lengths.
fn moved(change: &Change, old: &str, new: &str) -> Option<(String, String)> {
    if change.property.rsplit('.').next() != Some("at") {
        return None;
    }
    let object = change.path.rsplit_once("place ")?.1;
    let ((ax, ay), (bx, by)) = (point(old)?, point(new)?);
    let (dx, dy) = (bx.checked_sub(ax)?, by.checked_sub(ay)?);
    let distance = math::sqrt(dx.to_mm_f64() * dx.to_mm_f64() + dy.to_mm_f64() * dy.to_mm_f64());
    let shown = format!("{distance:.3}");
    let shown = shown.trim_end_matches('0').trim_end_matches('.');
    Some((object.to_owned(), format!("{shown}mm")))
}

fn point(text: &str) -> Option<(Nm, Nm)> {
    let (x, y) = text.strip_prefix('(')?.strip_suffix(')')?.split_once(',')?;
    Some((length(x)?, length(y)?))
}

/// A length as a layout writes it: `1.2mm`, `0`.
fn length(text: &str) -> Option<Nm> {
    let text = text.trim();
    if text == "0" {
        return Some(Nm::ZERO);
    }
    Nm::from_mm(Decimal::parse(text.strip_suffix("mm")?.trim_end()).ok()?)
}
