//! Compiling documents from files in memory: what they see, what they give, and what is embedded.

// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::diag::Severity;
use zap_base::world::Date;
use zap_typst::{Compiled, Files, TEMPLATES, Template, compile, package_files};

struct Memory(BTreeMap<String, Vec<u8>>);

impl Files for Memory {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0.get(path).cloned().ok_or_else(|| "no such file".to_owned())
    }

    fn package(&self, spec: &str, _: &str) -> Result<Vec<u8>, String> {
        Err(format!("{spec} is not here"))
    }
}

const SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#c00"/></svg>"##;

fn made(files: &[(&str, &str)]) -> Compiled {
    let files = files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), text.as_bytes().to_vec()));
    let date = Date::from_unix_seconds(1_798_070_400).unwrap();
    compile(Arc::new(Memory(files.collect())), "docs/a.typ", Some(date))
}

#[test]
fn the_same_files_give_the_same_pages_and_the_same_pdf() {
    let files = [
        (
            "docs/a.typ",
            "= Title\n#datetime.today().display()\n$ x^2 $ `raw` 中文\n#image(\"b.svg\")\n#pagebreak()\nend",
        ),
        ("docs/b.svg", SQUARE),
    ];
    let (one, two) = (made(&files), made(&files));
    assert_eq!(one.problems, Vec::new());
    let (one, two) = (one.document.unwrap(), two.document.unwrap());
    assert_eq!(one.page_count(), 2);
    assert_eq!(one.page_hash(0), two.page_hash(0));
    assert_ne!(one.page_hash(0), one.page_hash(1));
    assert_eq!(one.page_hash(2), None);
    let pdf = one.pdf().unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pdf == two.pdf().unwrap(), "two runs differ");
    let png = one.png(0, 1.0).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
}

/// The editor keeps the picture of a page while its hash stays.
fn first_hash(text: &str) -> String {
    let document = made(&[("docs/a.typ", text), ("docs/b.svg", SQUARE)]).document;
    document.unwrap().page_hash(0).unwrap()
}

#[test]
fn a_page_is_named_by_what_is_seen_on_it() {
    let hash = first_hash("= Title\nText #box(image(\"b.svg\"))");
    let same = "// Why.\n#let unused = 1\n= Title\nText #box(image(\"b.svg\"))";
    assert_eq!(hash, first_hash(same));
    for other in [
        "= Title\nTest #box(image(\"b.svg\"))",
        "= Title\n#text(red)[Text] #box(image(\"b.svg\"))",
        "= Title\nText #box(image(\"b.svg\", width: 20pt))",
    ] {
        assert_ne!(hash, first_hash(other), "{other}");
    }
}

#[test]
fn a_place_on_a_page_leads_to_the_picture_and_to_the_source() {
    let text = "#set page(width: 200pt, height: 200pt, margin: 0pt)\n#image(\"b.svg\", width: 100pt)\n#scale(x: -100%, image(\"c.svg\", width: 100pt))\nHello";
    let other = SQUARE.replace("#c00", "#0c0");
    let found = made(&[
        ("docs/a.typ", text),
        ("docs/b.svg", SQUARE),
        ("docs/c.svg", &other),
    ]);
    assert_eq!(found.problems, Vec::new());
    let document = found.document.unwrap();
    let (file, x, y) = document.at(0, 25.0, 75.0).picture.unwrap();
    assert_eq!(file, "docs/b.svg");
    assert!((x - 0.25).abs() < 1e-6 && (y - 0.75).abs() < 1e-6, "{x} {y}");
    assert_eq!(document.at(0, 150.0, 50.0).picture, None);
    assert_eq!(document.at(7, 1.0, 1.0), zap_typst::Hit::default());

    let page = made(&[(
        "docs/a.typ",
        "#set page(width: 200pt, height: 50pt, margin: 10pt)\n\nHello",
    )]);
    let hit = page.document.unwrap().at(0, 15.0, 16.0);
    let place = hit.source.unwrap();
    assert_eq!(
        (place.file.as_str(), place.start.unwrap().line),
        ("docs/a.typ", 2)
    );
}

#[test]
fn a_mirrored_picture_is_read_backwards() {
    let text = "#set page(width: 100pt, height: 100pt, margin: 0pt)\n#scale(x: -100%, image(\"b.svg\", width: 100pt))";
    let document = made(&[("docs/a.typ", text), ("docs/b.svg", SQUARE)])
        .document
        .unwrap();
    let (_, x, y) = document.at(0, 20.0, 30.0).picture.unwrap();
    assert!((x - 0.8).abs() < 1e-6 && (y - 0.3).abs() < 1e-6, "{x} {y}");
}

#[test]
fn problems_name_their_place_in_the_document() {
    let found = made(&[("docs/a.typ", "text\n#image(\"none.svg\")")]);
    assert!(found.document.is_none());
    let problem = &found.problems[0];
    assert_eq!(
        (problem.severity, problem.code.as_str()),
        (Severity::Error, "typst.error")
    );
    assert!(problem.message.contains("docs/none.svg"), "{}", problem.message);
    let place = problem.location.as_ref().unwrap();
    assert_eq!(
        (place.file.as_str(), place.start.unwrap().line),
        ("docs/a.typ", 1)
    );
    assert!(made(&[]).document.is_none());
    let found = made(&[("docs/a.typ", "#import \"@preview/x:1.0.0\": *")]);
    assert!(
        found.problems[0].message.contains("@preview/x:1.0.0"),
        "{}",
        found.problems[0].message
    );
}

#[test]
fn templates_are_documents_of_a_project_and_a_context() {
    assert_eq!(Template::find("zap-doc:review"), Template::find("review"));
    assert_eq!(Template::find("nothing"), None);
    for template in TEMPLATES {
        let text = template.document("sensor \"node\"\nx", "Pro\"to");
        assert!(!text.contains("{{"), "{}", template.name);
        assert!(text.contains(r#"path("/out/typst/Pro\"to/" + file)"#), "{text}");
        assert!(text.contains("#import \"@zap/doc:0.1.0\": *"));
    }
    let (_, manifest) = package_files()
        .iter()
        .find(|(name, _)| *name == "typst.toml")
        .unwrap();
    assert!(manifest.contains("version = \"0.1.0\""));
}

/// `typst-assets` with its feature `fonts` brings NewCM10-Regular, which is under the GPL.
#[test]
fn the_fonts_of_typst_assets_are_not_compiled_in() {
    assert_eq!(typst_assets::fonts().count(), 0);
}
