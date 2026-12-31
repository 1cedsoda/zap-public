//! What completion writes beyond a name, in the snippet syntax of the language server protocol: `${1:name}` is a place
//! to fill in, `$0` where the cursor ends. With every place left at its proposal the text still parses.

use zap_syntax::SyntaxKind;

use super::super::program::DefId;
use super::super::{Checked, DefKind, ParamSig, Ty};
use super::ItemKind;
use super::{Completion, candidate, tokens};

/// An instance with more ports gets an empty port block.
const PORTS: usize = 8;

/// Where in a file the word at the cursor stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Spot {
    /// The first word of a line between the declarations of a file.
    Declaration,
    /// The first word of a line in a module, or in a facet file.
    Statement,
    /// Behind the `=` of a `let`.
    Value,
    Other,
}

impl Spot {
    /// `before` ends where the word starts, `after` starts where it ends.
    pub fn of(before: &str, after: &str, in_module: bool) -> Spot {
        // The arguments are there already.
        if after
            .trim_start_matches(super::is_word)
            .starts_with(['(', '{', '.', ':'])
        {
            return Spot::Other;
        }
        let line = before.rsplit('\n').next().unwrap_or("");
        let words = line.trim();
        if words.is_empty() {
            return match in_module {
                true => Spot::Statement,
                false => Spot::Declaration,
            };
        }
        match words.starts_with("let ") && words.ends_with('=') && !words.ends_with("==") {
            true => Spot::Value,
            false => Spot::Other,
        }
    }
}

const DECLARATIONS: [(&str, &str); 6] = [
    (
        "module Name() { }",
        "module ${1:Name}() {\n  port ${2:a}: ${3:Net}\n  $0\n}",
    ),
    (
        "component Name() { }",
        "component ${1:Name}() {\n  port ${2:a}: ${3:Net}\n  $0\n}",
    ),
    ("board Main() { }", "board ${1:Main}() {\n  $0\n}"),
    (
        "interface Name { }",
        "interface ${1:Name} {\n  ${2:signal}: ${3:Net}\n}",
    ),
    (
        "context Default { }",
        "context ${1:Default} {\n  root: ${2:Main}()\n  $0\n}",
    ),
    (
        "context Series extends Default { }",
        "context ${1:Series} extends ${2:Default} {\n  $0\n}",
    ),
];

const STATEMENTS: [(&str, &str); 3] = [
    ("let name = Module()", "let ${1:name} = ${2:Module}($3) { $0 }"),
    ("port name: Net", "port ${1:name}: ${2:Net}"),
    ("connect a, b", "connect ${1:a}, ${2:b}"),
];

/// The forms that start with a keyword.
pub(super) fn forms(spot: Spot) -> impl Iterator<Item = Completion> {
    let forms: &[(&str, &str)] = match spot {
        Spot::Declaration => &DECLARATIONS,
        Spot::Statement => &STATEMENTS,
        Spot::Value | Spot::Other => &[],
    };
    forms.iter().map(|(label, snippet)| Completion {
        snippet: Some((*snippet).to_owned()),
        ..candidate(label, ItemKind::Form, None)
    })
}

/// The call that makes sense of a declaration at `spot`: a module behind `let x =`, a function that states a fact as a
/// statement of its own.
pub(super) fn call(checked: &Checked, def: DefId, spot: Spot) -> Option<String> {
    let d = checked.program.def(def);
    let signatures = &checked.signatures;
    match (d.kind, spot) {
        (DefKind::Module, Spot::Value) => {
            let sig = signatures.modules.get(&def)?;
            let mut places = Places::default();
            let fixed = |p: &&ParamSig| p.name.as_ref().is_some_and(|n| sig.presets.contains(n));
            // A quantity may stay open. The first one is what a part is chosen by.
            let mut quantities = 0;
            let given = sig
                .params
                .iter()
                .filter(|p| is_required(p) && !fixed(p))
                .filter(|p| {
                    let is_open = matches!(tokens::plain(&p.ty), Ty::Quantity(_));
                    quantities += usize::from(is_open);
                    !is_open || quantities == 1
                });
            let args: Vec<String> = given
                .filter_map(|p| p.name.as_deref())
                .map(|name| places.named(name))
                .collect();
            let ports = match sig.ports.len() {
                0 if !sig.open => String::new(),
                1..=PORTS if !sig.open => {
                    let ports: Vec<String> = sig.ports.iter().map(|p| places.named(&p.name)).collect();
                    format!(" {{ {} }}", ports.join(", "))
                }
                _ => " { $0 }".to_owned(),
            };
            Some(format!("{}({}){ports}", d.name, args.join(", ")))
        }
        (DefKind::Fn, Spot::Statement) => {
            let sig = signatures.functions.get(&def)?;
            let Ty::Struct(result, _) = tokens::plain(&sig.result) else {
                return None;
            };
            signatures.structs.get(result)?.fact.as_ref()?;
            let mut places = Places::default();
            let open = sig.params.iter().filter(|p| !p.ambient && !p.resolved);
            // The first is what the fact is about, the second what it says, even where that has a default.
            let given = open.enumerate().filter(|(i, p)| *i < 2 || is_required(p));
            let args = given.filter_map(|(i, p)| {
                let name = p.name.as_deref()?;
                Some(match i {
                    0 => places.next(name),
                    _ => places.named(name),
                })
            });
            let args: Vec<String> = args.collect();
            Some(format!("{}({})", d.name, args.join(", ")))
        }
        _ => None,
    }
}

fn is_required(param: &ParamSig) -> bool {
    param.default.is_none() && !param.ambient && !param.resolved && !param.rest
}

#[derive(Default)]
struct Places(usize);

impl Places {
    fn next(&mut self, proposal: &str) -> String {
        self.0 += 1;
        // `net` can be the name of a parameter, but no value.
        let one = if SyntaxKind::keyword(proposal).is_some() {
            "1"
        } else {
            ""
        };
        format!("${{{}:{proposal}{one}}}", self.0)
    }

    fn named(&mut self, name: &str) -> String {
        format!("{name}: {}", self.next(name))
    }
}
