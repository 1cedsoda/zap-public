//! The part of CSS that programs write into SVG files: rules by element, class and id.

use roxmltree::Node;

use super::super::Notes;

/// The rules of all `style` elements.
#[derive(Debug, Default)]
pub(super) struct Sheet {
    rules: Vec<Rule>,
}

#[derive(Debug)]
struct Rule {
    element: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    declarations: Vec<(String, String)>,
}

impl Rule {
    fn weight(&self) -> (usize, usize, usize) {
        (
            usize::from(self.id.is_some()),
            self.classes.len(),
            usize::from(self.element.is_some()),
        )
    }

    fn fits(&self, node: &Node<'_, '_>) -> bool {
        let mut classes = node.attribute("class").unwrap_or("").split_whitespace();
        self.element
            .as_deref()
            .is_none_or(|e| e == node.tag_name().name())
            && self
                .id
                .as_deref()
                .is_none_or(|id| node.attribute("id") == Some(id))
            && self
                .classes
                .iter()
                .all(|c| classes.clone().any(|k| k == c) || classes.any(|k| k == c))
    }
}

pub(super) fn declarations(text: &str) -> Vec<(String, String)> {
    let one = |part: &str| {
        let (name, value) = part.split_once(':')?;
        let value = value.trim().trim_end_matches("!important").trim();
        Some((name.trim().to_ascii_lowercase(), value.to_owned()))
    };
    text.split(';').filter_map(one).collect()
}

impl Sheet {
    pub fn add(&mut self, text: &str, notes: &mut Notes) {
        let mut plain = String::with_capacity(text.len());
        let mut rest = text;
        while let Some((before, after)) = rest.split_once("/*") {
            plain.push_str(before);
            rest = after.split_once("*/").map_or("", |(_, after)| after);
        }
        plain.push_str(rest);
        let mut rest = plain.as_str();
        while let Some((head, after)) = rest.split_once('{') {
            // `@import ..;` before the first rule.
            let head = head.rsplit(';').next().unwrap_or("").trim();
            if head.starts_with('@') {
                // Fonts, media and animations: the block with what is inside of it.
                rest = after_block(after);
                continue;
            }
            let (body, after) = after.split_once('}').unwrap_or((after, ""));
            rest = after;
            for selector in head.split(',') {
                match parsed(selector.trim(), body) {
                    Some(rule) => self.rules.push(rule),
                    None => notes.add("style rules other than by element, class and id are not applied"),
                }
            }
        }
    }

    /// What the rules say about an element, the strongest last.
    pub fn declarations(&self, node: &Node<'_, '_>) -> Vec<&(String, String)> {
        let mut found: Vec<&Rule> = self.rules.iter().filter(|r| r.fits(node)).collect();
        found.sort_by_key(|r| r.weight());
        found.iter().flat_map(|r| &r.declarations).collect()
    }
}

fn after_block(text: &str) -> &str {
    let mut depth = 1usize;
    for (at, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &text[at + 1..];
        }
    }
    ""
}

fn parsed(selector: &str, body: &str) -> Option<Rule> {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let mut rule = Rule {
        element: None,
        id: None,
        classes: Vec::new(),
        declarations: declarations(body),
    };
    let mut rest = selector;
    if let Some(after) = rest.strip_prefix('*') {
        rest = after;
    } else {
        let end = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
        if end > 0 {
            rule.element = Some(rest[..end].to_owned());
        }
        rest = &rest[end..];
    }
    while let Some(kind) = rest.chars().next() {
        rest = &rest[kind.len_utf8()..];
        let end = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
        let name = rest.get(..end).filter(|n| !n.is_empty())?.to_owned();
        match kind {
            '.' => rule.classes.push(name),
            '#' => rule.id = Some(name),
            _ => return None,
        }
        rest = &rest[end..];
    }
    (!selector.is_empty()).then_some(rule)
}
