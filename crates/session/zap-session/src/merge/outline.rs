//! What the merge sees of a syntax tree: nested, keyed parts with their byte ranges ([`Node`]). The [`Grammar`] of a
//! language version says which role each kind of node plays; the building of the outline is the same for all.

use std::ops::Range;

use super::cut::Mark;
use zap_syntax::rowan::{self, Language, NodeOrToken};

type Kind<G> = <<G as Grammar>::Tree as Language>::Kind;
type Tree<G> = rowan::SyntaxNode<<G as Grammar>::Tree>;
type Element<G> = rowan::SyntaxElement<<G as Grammar>::Tree>;

/// How the merge treats a kind of token or node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    // Tokens.
    Space,
    Comment,
    /// `,` and `;`.
    Separator,
    /// Brackets of a body or a list.
    Bracket,
    Colon,
    Equal,
    /// A name, a word of the grammar or a keyword.
    Word,
    /// `.`, `::`: the word behind it is a member, no reference of its own.
    Access,
    // Nodes.
    /// Statements in an order that carries no meaning.
    Body,
    /// Items between brackets.
    List,
    /// `name: value` of a list, or a value alone.
    Item,
    /// A call, a record value: its parts are properties of what holds it.
    Wrap,
    /// Its children count as its parent's.
    Clause,
    Statement(Key),
    /// Text the parser could not place.
    Error,
    /// Anything else: one value, never merged inside.
    Value,
}

/// What identifies a statement within its body (docs 12, "Statement keys").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// The first words of a declaration with a body: `module Main`.
    Container,
    /// The declared name: `let r1`, `port vin`, `track t1`.
    Name,
    /// The word of the statement and what it is about: `place@r1`, `override@led[2]`.
    Subject,
    /// All before the body: `when a > 3`.
    Header,
    /// The left side: `r1.value =`.
    Left,
    /// A call that states a fact by function and first argument, else the content.
    Fact,
    /// The whole content.
    Content,
}

/// A syntax tree the merge can read: one implementation per language version.
pub trait Grammar {
    type Tree: Language;

    /// The lossless tree of `text` and the number of its syntax errors.
    fn parse(text: &str) -> (rowan::SyntaxNode<Self::Tree>, usize);

    /// Every token of `text` with where it starts, in order, without parsing.
    fn marks(text: &str, token: &mut dyn FnMut(Mark, usize));
    fn role(kind: Kind<Self>) -> Role
    where
        Self: Sized;

    /// The property a node inside a statement is, when it is one of its own (`is`, `arguments`).
    fn label(node: &rowan::SyntaxNode<Self::Tree>) -> Option<String>
    where
        Self: Sized;

    /// Words that start a property of a statement (`at`, `width`).
    fn starts_property(word: &str) -> bool;

    /// What tells two statements about one subject apart (`zone(gnd, on: top)`, `.. on: bottom`).
    fn qualifier(node: &rowan::SyntaxNode<Self::Tree>) -> Option<String>
    where
        Self: Sized;

    /// The name an element of a list value has for good (`n1` of `node(id: "n1", ..)`).
    fn identity(_element: &rowan::SyntaxNode<Self::Tree>) -> Option<String>
    where
        Self: Sized,
    {
        None
    }

    /// Whether the node records a rename (`moved a -> b`).
    fn is_moved(kind: Kind<Self>) -> bool
    where
        Self: Sized;
}

/// A keyed part of a file: a statement, a property of one, or an item of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Identifies the part among its siblings.
    pub key: String,
    /// The key for people: `r1`, `at`, `package`.
    pub name: String,
    pub range: Range<usize>,
    /// The tokens without spaces: equal for texts that differ in layout only.
    pub canon: String,
    pub shape: Shape,
    pub parts: Option<Vec<Node>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A declaration with a body.
    Container,
    /// A statement that declares `name`.
    Declaration,
    /// `moved a -> b`.
    Moved,
    Statement,
    Property,
    /// A comment that stands alone or behind a part on its line.
    Comment,
}

impl Node {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        source.get(self.range.clone()).unwrap_or("")
    }

    pub fn is_statement(&self) -> bool {
        !matches!(self.shape, Shape::Property)
    }
}

/// The outline of `text`; `None` when it has syntax errors.
pub fn outline<G: Grammar>(text: &str) -> Option<Node> {
    let (tree, errors) = G::parse(text);
    (errors == 0).then(|| Node {
        key: String::new(),
        name: String::new(),
        range: 0..text.len(),
        canon: canon::<G>(&[NodeOrToken::Node(tree.clone())], true),
        shape: Shape::Container,
        parts: Some(list::<G>(&tree, true)),
    })
}

pub(super) fn role<G: Grammar>(element: &Element<G>) -> Role {
    G::role(element.kind())
}

fn range<G: Grammar>(element: &Element<G>) -> Range<usize> {
    let r = element.text_range();
    usize::from(r.start())..usize::from(r.end())
}

/// The token texts joined by single spaces; comments only when asked for.
pub(super) fn canon<G: Grammar>(elements: &[Element<G>], comments: bool) -> String {
    let mut out = String::new();
    let mut push = |token: &rowan::SyntaxToken<G::Tree>| {
        let role = G::role(token.kind());
        if role == Role::Space || (role == Role::Comment && !comments) {
            return;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(token.text().trim_end());
    };
    for element in elements {
        match element {
            NodeOrToken::Token(t) => push(t),
            NodeOrToken::Node(n) => n
                .descendants_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .for_each(|t| push(&t)),
        }
    }
    out
}

/// The children that carry something, clauses spliced in.
fn children<G: Grammar>(node: &Tree<G>) -> Vec<Element<G>> {
    let mut out = Vec::new();
    for child in node.children_with_tokens() {
        match (&child, role::<G>(&child)) {
            (_, Role::Space) => {}
            (NodeOrToken::Node(n), Role::Clause) => out.extend(children::<G>(n)),
            _ => out.push(child),
        }
    }
    out
}

/// The entries of a body or a list: statements or items, and the comments between them.
fn list<G: Grammar>(node: &Tree<G>, body: bool) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    let mut positional = 0usize;
    let text = node.text().to_string();
    let base = usize::from(node.text_range().start());
    for child in children::<G>(node) {
        let r = range::<G>(&child);
        match role::<G>(&child) {
            Role::Separator | Role::Bracket => {}
            Role::Comment => {
                let content = canon::<G>(std::slice::from_ref(&child), true);
                let owner = out.last().filter(|p| {
                    p.shape != Shape::Comment
                        && !text
                            .get(p.range.end - base..r.start - base)
                            .is_some_and(|gap| gap.contains('\n'))
                });
                let key = match owner {
                    Some(owner) => format!("{}\u{1}//", owner.key),
                    None => content.clone(),
                };
                out.push(Node {
                    key,
                    name: "comment".to_owned(),
                    range: r,
                    canon: content,
                    shape: Shape::Comment,
                    parts: None,
                });
            }
            _ if body => out.push(statement::<G>(&child)),
            _ => out.push(item::<G>(&child, &mut positional)),
        }
    }
    out
}

fn item<G: Grammar>(element: &Element<G>, positional: &mut usize) -> Node {
    let content = canon::<G>(std::slice::from_ref(element), true);
    let mut node = Node {
        key: canon::<G>(std::slice::from_ref(element), false),
        name: String::new(),
        range: range::<G>(element),
        canon: content,
        shape: Shape::Property,
        parts: None,
    };
    if let NodeOrToken::Node(n) = element {
        match G::role(n.kind()) {
            Role::Item => {
                let parts = children::<G>(n);
                let colon = parts
                    .iter()
                    .position(|p| matches!(role::<G>(p), Role::Colon | Role::Equal));
                match colon {
                    Some(at) => node.key = canon::<G>(&parts[..at], false),
                    None if G::label(n).is_none() => {
                        node.key = format!("#{positional}");
                        *positional += 1;
                    }
                    None => {}
                }
                if let Some(NodeOrToken::Node(value)) = parts.last() {
                    if G::role(value.kind()) == Role::Wrap {
                        node.parts = Some(wrapped::<G>(value));
                    } else if identified::<G>(value) {
                        node.parts = Some(list::<G>(value, false));
                    }
                }
            }
            Role::Wrap => {
                if let Some(id) = G::identity(n) {
                    node.key = id;
                    node.parts = Some(wrapped::<G>(n));
                }
            }
            Role::Statement(Key::Name) => {
                node = statement::<G>(element);
                node.shape = Shape::Property;
            }
            _ => {}
        }
    }
    if node.name.is_empty() {
        node.name = match node.key.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()) {
            Some(n) => format!("argument {}", n + 1),
            None => tidy(&node.key),
        };
    }
    node
}

/// The properties of a call or a record value: what is called, its arguments, its fields.
fn wrapped<G: Grammar>(node: &Tree<G>) -> Vec<Node> {
    let mut out = Vec::new();
    let mut head: Vec<Element<G>> = Vec::new();
    for child in children::<G>(node) {
        match (&child, role::<G>(&child)) {
            (NodeOrToken::Node(n), Role::Wrap) if head.is_empty() && out.is_empty() => {
                out.extend(wrapped::<G>(n));
            }
            (NodeOrToken::Node(n), Role::List | Role::Body) => {
                close::<G>(&mut out, "component", &mut head);
                out.push(bracketed::<G>(n));
            }
            _ => head.push(child),
        }
    }
    close::<G>(&mut out, "component", &mut head);
    unique(&mut out);
    out
}

/// Whether the elements of a list value can be merged one by one: each has an identity or is a call without arguments
/// (`auto()`). Of anything else, such as a point, two changes would both stay instead of being a conflict.
fn identified<G: Grammar>(value: &Tree<G>) -> bool {
    let bare = |n: &Tree<G>| canon::<G>(&[NodeOrToken::Node(n.clone())], false).ends_with("( )");
    value.children().any(|n| G::identity(&n).is_some())
        && value.children().all(|n| G::identity(&n).is_some() || bare(&n))
}

fn bracketed<G: Grammar>(node: &Tree<G>) -> Node {
    let element = NodeOrToken::Node(node.clone());
    let name = G::label(node).unwrap_or_else(|| "body".to_owned());
    Node {
        key: name.clone(),
        name,
        range: range::<G>(&element),
        canon: canon::<G>(&[element], true),
        shape: Shape::Property,
        parts: Some(list::<G>(node, G::role(node.kind()) == Role::Body)),
    }
}

/// Ends the property `name` made of `elements`.
fn close<G: Grammar>(out: &mut Vec<Node>, name: &str, elements: &mut Vec<Element<G>>) {
    let (Some(first), Some(last)) = (elements.first(), elements.last()) else {
        return;
    };
    // `= Call(..)`: the parts of the call are what can change; the words before it stay as they are.
    let parts = match last {
        NodeOrToken::Node(n)
            if G::role(n.kind()) == Role::Wrap
                && elements[..elements.len() - 1]
                    .iter()
                    .all(|e| e.as_token().is_some()) =>
        {
            Some(wrapped::<G>(n))
        }
        _ => None,
    };
    out.push(Node {
        key: name.to_owned(),
        name: name.to_owned(),
        range: range::<G>(first).start..range::<G>(last).end,
        canon: canon::<G>(elements, true),
        shape: Shape::Property,
        parts,
    });
    elements.clear();
}

fn statement<G: Grammar>(element: &Element<G>) -> Node {
    let content = canon::<G>(std::slice::from_ref(element), false);
    let mut node = Node {
        key: content.clone(),
        name: tidy(&content),
        range: range::<G>(element),
        canon: canon::<G>(std::slice::from_ref(element), true),
        shape: Shape::Statement,
        parts: None,
    };
    let NodeOrToken::Node(tree) = element else {
        return node;
    };
    if G::is_moved(tree.kind()) {
        node.shape = Shape::Moved;
        return node;
    }
    let Role::Statement(key) = G::role(tree.kind()) else {
        return node;
    };
    let parts = children::<G>(tree);
    let code: Vec<&Element<G>> = parts.iter().filter(|p| role::<G>(p) != Role::Comment).collect();
    let text = |e: &Element<G>| canon::<G>(std::slice::from_ref(e), false);
    let one = |i: usize| code.get(i).map(|e| text(e)).unwrap_or_default();
    match key {
        Key::Container => {
            // `extern` stands around the declaration it belongs to.
            if let Some(inner @ NodeOrToken::Node(n)) = code.get(1)
                && G::role(n.kind()) == Role::Statement(Key::Container)
            {
                let inner = statement::<G>(inner);
                node.key = format!("{} {}", one(0), inner.key);
                node.name = inner.name;
                node.shape = Shape::Container;
                node.parts = inner.parts;
                return node;
            }
            let mut words: Vec<String> = code
                .iter()
                .skip_while(|e| role::<G>(e) != Role::Word)
                .take_while(|e| role::<G>(e) == Role::Word)
                .map(|e| text(e))
                .collect();
            if words.len() < 2 {
                words.push(one(1));
            }
            node.key = words.join(" ");
            node.name = words.pop().unwrap_or_default();
            node.shape = Shape::Container;
        }
        Key::Name => {
            // A parameter or a variant begins with its name; a statement with its word.
            let words: Vec<String> = code
                .iter()
                .take_while(|e| !matches!(role::<G>(e), Role::Colon | Role::Equal | Role::List | Role::Body))
                .filter(|e| !matches!(role::<G>(e), Role::Separator))
                .filter(|e| e.as_node().is_none_or(|n| G::label(n).is_none()))
                .map(|e| text(e))
                .collect();
            let names = if words.len() > 1 { &words[1..] } else { &words[..] };
            node.key = names.join(" ");
            node.name = names.join(", ");
            if names.len() == 1 {
                node.shape = Shape::Declaration;
            }
        }
        Key::Subject => {
            let subject = match code.get(1) {
                Some(NodeOrToken::Node(n)) if G::role(n.kind()) == Role::Wrap => wrapped::<G>(n)
                    .first()
                    .map(|p| p.canon.clone())
                    .unwrap_or_default(),
                Some(e) => text(e),
                None => String::new(),
            };
            let qualifier = G::qualifier(tree).map(|q| format!(" {q}")).unwrap_or_default();
            node.key = format!("{}@{subject}{qualifier}", one(0));
            node.name = format!("{} {}{qualifier}", one(0), tidy(&subject));
        }
        Key::Header => {
            let header: Vec<Element<G>> = code
                .iter()
                .take_while(|e| role::<G>(e) != Role::Body)
                .map(|e| (*e).clone())
                .collect();
            node.key = canon::<G>(&header, false);
            node.name = tidy(&node.key);
        }
        Key::Left => {
            node.key = format!("{} =", one(0));
            node.name = tidy(&one(0));
        }
        Key::Fact => match fact::<G>(tree) {
            Some((key, name)) => {
                node.key = key;
                node.name = name;
            }
            None => return node,
        },
        Key::Content => return node,
    }
    node.parts = Some(properties::<G>(&parts));
    node
}

/// `place(r1, ..)` as `place@r1`; a statement that is no call has no such key.
fn fact<G: Grammar>(statement: &Tree<G>) -> Option<(String, String)> {
    let only = statement.children().next()?;
    if G::role(only.kind()) != Role::Wrap {
        return None;
    }
    let parts = wrapped::<G>(&only);
    let function = parts.first().filter(|p| p.parts.is_none())?;
    let subject = parts
        .iter()
        .find_map(|p| p.parts.as_ref())
        .and_then(|args| args.first())
        .filter(|a| a.key.starts_with('#'))
        .map(|a| a.canon.clone());
    Some(match subject {
        Some(s) => (
            format!("{}@{s}", function.canon),
            format!("{} {}", function.canon, tidy(&s)),
        ),
        None => (function.canon.clone(), function.canon.clone()),
    })
}

/// A statement's properties: its head, its type, its value, its clauses, its lists and its body.
fn properties<G: Grammar>(elements: &[Element<G>]) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    let mut name = "head".to_owned();
    let mut open: Vec<Element<G>> = Vec::new();
    for (i, element) in elements.iter().enumerate() {
        let role = role::<G>(element);
        let starts = match (element, role) {
            (_, Role::Comment) => Some("comment".to_owned()),
            (NodeOrToken::Node(n), Role::List | Role::Body) => {
                close::<G>(&mut out, &name, &mut open);
                out.push(bracketed::<G>(n));
                "rest".clone_into(&mut name);
                continue;
            }
            (NodeOrToken::Node(n), _) => G::label(n),
            (_, Role::Colon) if name == "head" => Some("type".to_owned()),
            (_, Role::Equal) => Some("value".to_owned()),
            (NodeOrToken::Token(t), Role::Word) if i > 0 && G::starts_property(t.text()) => {
                Some(t.text().to_owned())
            }
            _ => None,
        };
        // The comment above a statement is one property, however many lines it has.
        let continues = role == Role::Comment && name == "comment" && !open.is_empty();
        if let Some(next) = starts.filter(|_| !continues) {
            close::<G>(&mut out, &name, &mut open);
            name = next;
        } else if name == "comment" && role != Role::Comment {
            close::<G>(&mut out, &name, &mut open);
            let head = out.iter().all(|p| p.key == "comment");
            if head { "head" } else { "rest" }.clone_into(&mut name);
        }
        open.push(element.clone());
    }
    close::<G>(&mut out, &name, &mut open);
    unique(&mut out);
    out
}

/// Numbers parts that share a key.
fn unique(parts: &mut [Node]) {
    let mut seen: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for part in parts {
        let n = seen.entry(part.key.clone()).or_default();
        *n += 1;
        if *n > 1 {
            part.key = format!("{}#{n}", part.key);
        }
    }
}

/// A canonical text for people: without the spaces that only separate tokens.
fn tidy(canon: &str) -> String {
    let mut out = String::with_capacity(canon.len());
    for word in canon.split(' ') {
        let glued = matches!(word, "." | "::" | "," | ")" | "]" | "(" | "[" | ":")
            || out.ends_with(['.', '(', '['])
            || out.ends_with("::")
            || out.is_empty();
        if !glued {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}
