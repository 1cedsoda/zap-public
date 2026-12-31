//! The material of generated documents (spec section 14.5).

use std::collections::BTreeSet;

use zap_base::num::Point2;
use zap_model::{DocDrawing, DocSection, Translated};

use super::super::query::facts::Fact;
use super::super::text::{STD_LANGUAGES, Texts};
use super::read::Read;
use super::shape::given;
use super::{Lowered, model};

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let program = read.w.program;
    let texts = Texts::of(program, read.w.types);
    for (at, fact) in stated(read, "Drawing") {
        // Geometry without a value has a finding of its own.
        let Some(lines) = lines(read, at, fact) else {
            continue;
        };
        out.documents.drawings.push(DocDrawing {
            name: fact.value.field("name").and_then(model::text).unwrap_or_default(),
            instance: read.path_of(at),
            lines,
            span: fact.loc.span(program),
        });
    }
    for (at, fact) in stated(read, "Section") {
        let text = |name| -> Translated {
            let text = given(fact.value.field(name)).and_then(|v| read.design.text(read.w, at, v));
            let Some(text) = text else {
                return Translated::new();
            };
            let mut languages: BTreeSet<&str> = STD_LANGUAGES.into();
            languages.extend(texts.languages());
            languages.extend(text.inline.keys().map(String::as_str));
            languages.insert(texts.source_language(fact.loc.file));
            let shown = |l: &str| texts.show(&text, fact.loc.file, &[l, "en"]).text;
            languages.into_iter().map(|l| (l.to_owned(), shown(l))).collect()
        };
        out.documents.sections.push(DocSection {
            instance: read.path_of(at),
            heading: text("heading"),
            body: text("body"),
            span: fact.loc.span(program),
        });
    }
}

/// The facts of `std::doc` as a reader finds them in the text; the design has them by name.
fn stated<'r>(read: &Read<'r, '_>, name: &str) -> Vec<(usize, &'r Fact)> {
    let mut out: Vec<_> = read.facts("doc", name).collect();
    out.sort_by_key(|(at, fact)| (*at, fact.loc));
    out
}

fn lines(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Option<Vec<Vec<Point2>>> {
    let content = given(fact.value.field("content"))?;
    read.chains(at, content)
}
