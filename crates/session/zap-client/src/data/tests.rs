use super::form::{Control, Open, Row, rows};
use super::schema::{Problem, Schema};
use super::{Data, Format, Step, change, csv, read, remove, set, tables};

fn key(path: &str) -> Vec<Step> {
    path.split('/')
        .map(|s| match s.parse() {
            Ok(i) => Step::Index(i),
            Err(_) => Step::Key(s.to_owned()),
        })
        .collect()
}

fn text(t: &str) -> Data {
    Data::Text(t.to_owned())
}

fn number(t: &str) -> Data {
    Data::Number(t.to_owned())
}

const MANIFEST: &str = "\
# The board
[package]
name = \"node\"   # shown in the title

[target]
fab = 'JlcpcbStandard2L'

[selection.profiles.eco]
distributors = [\"JLCPCB\", \"LCSC\"]
fees = { \"a=b\" = 3.07 }
";

#[test]
fn a_toml_edit_changes_one_value_and_keeps_the_rest() {
    let edit = |path: &str, value: &Data| set(Format::Toml, MANIFEST, &key(path), value).unwrap();
    assert_eq!(
        edit("package/name", &text("gate")),
        MANIFEST.replace("\"node\"", "\"gate\"")
    );
    assert_eq!(
        edit("selection/profiles/eco/fees/a=b", &number("2.5")),
        MANIFEST.replace("3.07", "2.5")
    );
    assert_eq!(
        edit("selection/profiles/eco/distributors/2", &text("DigiKey")),
        MANIFEST.replace("\"LCSC\"]", "\"LCSC\", \"DigiKey\"]")
    );
    assert_eq!(
        edit("target/fab", &text("OshParkStandard")),
        MANIFEST.replace("'JlcpcbStandard2L'", "\"OshParkStandard\"")
    );
}

#[test]
fn a_toml_edit_adds_what_is_missing() {
    let added = set(Format::Toml, MANIFEST, &key("style/spelling"), &text("ascii")).unwrap();
    assert_eq!(added, format!("{MANIFEST}\n[style]\nspelling = \"ascii\"\n"));
    let dotted = set(
        Format::Toml,
        "",
        &[Step::Key("lints".to_owned()), Step::Key("drc.via".to_owned())],
        &text("deny"),
    )
    .unwrap();
    assert_eq!(dotted, "[lints]\n\"drc.via\" = \"deny\"\n");
    let deep = set(Format::Toml, "", &key("selection/profiles/a/price"), &number("2")).unwrap();
    assert_eq!(deep, "[selection.profiles.a]\nprice = 2\n");
    let table = Data::Table(vec![("path".to_owned(), text("../x"))]);
    let dependency = set(Format::Toml, "", &key("dependencies/x"), &table).unwrap();
    assert_eq!(dependency, "[dependencies]\nx = { path = \"../x\" }\n");
}

#[test]
fn removing_from_toml_takes_an_empty_table_along_but_no_comment() {
    let gone = remove(Format::Toml, MANIFEST, &key("target/fab")).unwrap();
    assert_eq!(
        gone,
        MANIFEST.replace("\n[target]\nfab = 'JlcpcbStandard2L'\n", "")
    );
    let kept = remove(Format::Toml, "# why\n[a]\nb = 1\n", &key("a/b")).unwrap();
    assert_eq!(kept, "# why\n[a]\n");
    let first = remove(
        Format::Toml,
        MANIFEST,
        &key("selection/profiles/eco/distributors/0"),
    )
    .unwrap();
    assert_eq!(first, MANIFEST.replace("\"JLCPCB\", ", ""));
    assert_eq!(
        remove(Format::Toml, MANIFEST, &key("no/such"))
            .unwrap_err()
            .code(),
        "data.path"
    );
}

const JSON: &str = "{\n  \"a\": 1,\n  \"list\": [\n    \"x\",\n    \"y\"\n  ],\n  \"empty\": {}\n}\n";

#[test]
fn a_json_edit_touches_only_its_place() {
    let edit = |path: &str, value: &Data| set(Format::Json, JSON, &key(path), value).unwrap();
    assert_eq!(edit("a", &number("2")), JSON.replace('1', "2"));
    assert_eq!(
        edit("list/2", &text("z")),
        JSON.replace("\"y\"", "\"y\",\n    \"z\"")
    );
    assert_eq!(
        edit("b", &Data::Bool(true)),
        JSON.replace("{}", "{},\n  \"b\": true")
    );
    assert_eq!(
        edit("empty/k/deep", &text("v")),
        JSON.replace("{}", "{\n    \"k\": {\"deep\": \"v\"}\n  }")
    );
    let gone = |path: &str| remove(Format::Json, JSON, &key(path)).unwrap();
    assert_eq!(gone("a"), JSON.replace("\"a\": 1,\n  ", ""));
    assert_eq!(gone("list/1"), JSON.replace(",\n    \"y\"", ""));
    assert_eq!(gone("empty"), JSON.replace(",\n  \"empty\": {}", ""));
}

#[test]
fn json_errors_say_where() {
    let error = read(Format::Json, "{\n  \"a\": }\n").unwrap_err();
    assert_eq!(error.code(), "data.syntax");
    let shown = error.shown();
    assert!(shown.contains("line 2, column 8"), "{shown} / {error:?}");
    assert!(read(Format::Json, &"[".repeat(100_000)).is_err());
    assert_eq!(read(Format::Json, "\"\\u00e9\\n\""), Ok(text("é\n")));
    assert!(read(Format::Json, "\"abc\\").is_err());
}

#[test]
fn yaml_is_read_and_not_written() {
    let data = read(Format::Yaml, "a: 1\nb: [x, true]\nc:\n  d: null\n").unwrap();
    assert_eq!(data.find(&key("b/0")), Some(&text("x")));
    assert_eq!(data.find(&key("a")), Some(&number("1")));
    assert_eq!(data.find(&key("c/d")), Some(&Data::Null));
    assert_eq!(
        set(Format::Yaml, "a: 1", &key("a"), &number("2"))
            .unwrap_err()
            .code(),
        "data.read_only"
    );
}

#[test]
fn a_change_is_the_smallest_edit() {
    let edit = change("fab = \"é\"\n", "fab = \"è\"\n").unwrap();
    // Both letters begin with the same byte; the edit still cuts at characters.
    assert_eq!((edit.start, edit.end, edit.insert.as_str()), (7, 9, "è"));
    let edit = change("aa", "aaa").unwrap();
    assert_eq!((edit.start, edit.end, edit.insert.as_str()), (2, 2, "a"));
    assert_eq!(change("a", "a"), None);
}

#[test]
fn csv_with_quotes_and_other_separators() {
    let table = csv::read("a;\"b;c\"\r\n1;\"say \"\"hi\"\"\nthere\"\n\n2\n");
    assert_eq!(table.header, ["a", "b;c"]);
    assert_eq!(table.rows, [vec!["1", "say \"hi\"\nthere"], vec!["2"]]);
    assert_eq!(csv::read(""), csv::Csv::default());
    assert_eq!(csv::read("x\n1,5\n").header, ["x"]);
}

const SCHEMA: &str = r##"{
  "$defs": { "level": { "type": "string", "enum": ["warn", "deny"] } },
  "properties": {
    "name": { "type": "string", "description": "The name.", "default": "x" },
    "count": { "type": "integer" },
    "level": { "$ref": "#/$defs/level", "description": "How bad." },
    "a.b": { "type": "boolean" },
    "source": { "oneOf": [
      { "title": "Path", "type": "object", "required": ["path"], "additionalProperties": false,
        "properties": { "path": { "type": "string" } } },
      { "title": "Git", "type": "object", "required": ["git"], "additionalProperties": false,
        "properties": { "git": { "type": "string" }, "tag": { "type": "string" } } } ] },
    "tags": { "type": "array", "items": { "type": "string" } },
    "fees": { "type": "object", "additionalProperties": { "type": "number" } }
  },
  "additionalProperties": false
}"##;

fn form(toml: &str) -> Vec<Row> {
    let schema = Schema::parse(SCHEMA).unwrap();
    rows(&schema, &read(Format::Toml, toml).unwrap(), &Open::new())
}

fn row<'r>(rows: &'r [Row], label: &str) -> &'r Row {
    rows.iter().find(|r| r.label == label).unwrap()
}

#[test]
fn a_form_has_a_row_for_every_key_with_its_description_and_default() {
    let rows = form("");
    let name = row(&rows, "name");
    assert_eq!(
        (name.description.as_str(), &name.control),
        ("The name.", &Control::Text)
    );
    assert_eq!(
        (name.value.as_ref(), name.default.as_ref()),
        (None, Some(&text("x")))
    );
    let level = row(&rows, "level");
    assert_eq!(level.description, "How bad.");
    assert_eq!(level.control, Control::Choice(vec![text("warn"), text("deny")]));
}

#[test]
fn a_form_shows_the_variant_a_value_has() {
    let rows = form("source = { git = \"u\", tag = \"v1\" }\n");
    let Control::Variants {
        titles,
        starts,
        selected,
    } = &row(&rows, "source").control
    else {
        panic!("{rows:?}");
    };
    assert_eq!(
        (titles.as_slice(), *selected),
        (&["Path".to_owned(), "Git".to_owned()][..], Some(1))
    );
    assert_eq!(starts[0], Data::Table(vec![("path".to_owned(), text(""))]));
    let tag = row(&rows, "tag");
    assert_eq!(tag.path, key("source/tag"));
    assert_eq!(tag.value, Some(text("v1")));
}

#[test]
fn a_form_says_what_does_not_fit() {
    let rows = form("count = 1.5\nlevel = \"loud\"\nsource = 3\nodd = 1\n");
    let problem = |label: &str| row(&rows, label).problem.clone();
    assert_eq!(problem("count"), Some(Problem::NotWhole));
    assert_eq!(
        problem("level"),
        Some(Problem::NotOneOf(vec!["warn".to_owned(), "deny".to_owned()]))
    );
    assert_eq!(problem("source"), Some(Problem::NoVariant));
    assert_eq!(problem("odd"), Some(Problem::UnknownKey));
}

#[test]
fn a_form_finds_dotted_keys_and_offers_entries() {
    let rows = form("a.b = true\ntags = [\"x\"]\nfees = { k = 1.5 }\n");
    let dotted = row(&rows, "a.b");
    assert_eq!(
        (dotted.path.clone(), dotted.value.clone()),
        (key("a/b"), Some(Data::Bool(true)))
    );
    assert!(rows.iter().all(|r| r.label != "a"));
    let adds: Vec<&Row> = rows.iter().filter(|r| r.label.is_empty()).collect();
    assert_eq!(adds[0].path, key("tags/1"));
    assert_eq!(adds[0].control, Control::AddItem { start: text("") });
    assert_eq!(adds[1].control, Control::AddNamed { start: number("0") });
    assert_eq!(row(&rows, "k").value, Some(number("1.5")));
}

#[test]
fn a_schema_that_contains_itself_ends() {
    let schema = Schema::parse(
        r##"{"properties": {"next": {"$ref": "#"}, "loop": {"$ref": "#/properties/loop"}}, "required": ["next"]}"##,
    )
    .unwrap();
    let data = read(Format::Json, "{}").unwrap();
    assert!(!rows(&schema, &data, &Open::new()).is_empty());
}

#[test]
fn the_text_of_a_field_becomes_a_value() {
    use super::form::parse;
    let number_field = Control::Number { integer: false };
    assert_eq!(parse(&number_field, " .5 "), Ok(number("0.5")));
    assert_eq!(parse(&number_field, "-2."), Ok(number("-2.0")));
    assert!(parse(&number_field, "nan").is_err());
    assert!(parse(&Control::Number { integer: true }, "1.5").is_err());
    assert_eq!(parse(&Control::Text, "1.5"), Ok(text("1.5")));
}

#[test]
fn the_pinned_parts_of_the_example_are_the_table_of_its_lock() {
    let lock = include_str!("../../../../../examples/sensor-node/zap.lock/select/Main.toml");
    let overview = tables::lock(&read(Format::Toml, lock).unwrap());
    assert!(
        overview
            .facts
            .contains(&("table-boards", "10, 500, 1".to_owned()))
    );
    let mut dates = overview
        .facts
        .iter()
        .filter(|(title, _)| *title == "table-prices-of");
    assert!(dates.any(|(_, text)| text.starts_with("jlcpcb 2026-12-16, ")));
    let parts = &overview.sheets[0];
    let at = |title: &str| parts.columns.iter().position(|c| c.title == title).unwrap();
    let row = |r: &&Vec<String>| r[at("table-instance")] == "bar.led[0]" && r[at("context")] == "Proto";
    let led = parts.rows.iter().find(row).unwrap();
    assert_eq!(led[at("table-part-number")], "LTST-C191KGKT");
    assert_eq!(led[at("table-layer")], "jlcpcb");
    let alternates = &overview.sheets[1];
    let at = |title: &str| alternates.columns.iter().position(|c| c.title == title).unwrap();
    let mut rows = alternates.rows.iter();
    assert!(rows.any(|r| r[at("table-instance")] == "c_a" && !r[at("table-part-number")].is_empty()));
    for sheet in &overview.sheets {
        assert!(sheet.rows.iter().all(|r| r.len() == sheet.columns.len()));
    }
}

#[test]
fn the_snapshot_of_the_example_is_a_table_of_its_offers() {
    let snapshot = include_str!("../../../../../examples/sensor-node/supply/jlcpcb/2026-12-16.json");
    let overview = tables::offers(&read(Format::Json, snapshot).unwrap());
    assert!(overview.facts.contains(&("table-date", "2026-12-16".to_owned())));
    let offers = &overview.sheets[0];
    let first = &offers.rows[0];
    assert_eq!(first.len(), offers.columns.len());
    assert_eq!(
        (first[4].as_str(), first[5].as_str(), first[7].as_str()),
        ("C1557", "40000", "0.0020")
    );
}

#[test]
fn a_lock_with_supply_layers_says_where_each_part_is_from() {
    let lock = "solver = \"select\"
version = 1
[[pinned]]
used_by = [\"Default\"]
inputs = \"0\"
[pinned.from]
\"layer jlcpcb\" = \"supply/jlcpcb/2026-12-16.json 2026-12-16 fnv1a64:0\"
[pinned.items.r1.result]
mpn = \"X\"
[pinned.items.r1.result.shelves]
\"shelf/lab\" = 2
[pinned.items.r1.result.offer]
layer = \"jlcpcb\"
sku = \"C1\"
[[pinned.items.r1.result.alternates]]
mpn = \"Y\"
[pinned.items.r1.result.alternates.offer]
layer = \"jlcpcb\"
";
    let overview = tables::lock(&read(Format::Toml, lock).unwrap());
    let shown = overview.sheets.iter().map(|sheet| {
        let at = sheet
            .columns
            .iter()
            .position(|c| c.title == "table-layer")
            .unwrap();
        assert_eq!(sheet.rows[0].len(), sheet.columns.len());
        sheet.rows[0][at].as_str()
    });
    assert_eq!(shown.collect::<Vec<_>>(), ["shelf/lab: 2, jlcpcb", "jlcpcb"]);
    assert!(
        overview
            .facts
            .contains(&("table-prices-of", "jlcpcb 2026-12-16".to_owned()))
    );
}
