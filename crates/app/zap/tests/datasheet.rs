// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap datasheet` and the MCP tool with a PDF of our own: what is drafted from it is checked against its pages, shown
//! beside them, and confirmed by a person only.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use zap::cli::Env;
use zap::cli::args::{DatasheetConfirmArgs, DatasheetOf};
use zap::cli::datasheet::confirm;
use zap_base::world::ContentHash;

/// A PDF with a page for each list of cells: the place, and the words.
fn pdf(pages: &[&[(u32, u32, &str)]]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_owned(),
    ];
    for (i, cells) in pages.iter().enumerate() {
        let shown = cells.iter().map(|(x, y, text)| {
            let text = text.replace('(', "\\(").replace(')', "\\)");
            format!("BT /F1 10 Tf {x} {} Td ({text}) Tj ET\n", 800 - y)
        });
        let shown: String = shown.collect();
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
            5 + 2 * i
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{shown}endstream", shown.len()));
    }
    let mut out = "%PDF-1.4\n".to_owned();
    let mut places = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        places.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let start = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for place in places {
        out.push_str(&format!("{place:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

fn paper() -> Vec<u8> {
    pdf(&[
        &[
            (20, 40, "Orderable"),
            (200, 40, "R1-3.3TR"),
            (300, 40, "SOT-23"),
            (20, 60, "Pin"),
            (100, 60, "Name"),
            (20, 80, "1"),
            (100, 80, "GND"),
            (20, 100, "2"),
            (100, 100, "VOUT"),
            (20, 120, "3"),
            (100, 120, "VIN"),
        ],
        &[
            (20, 40, "Absolute Maximum Ratings"),
            (20, 60, "VIN Supply voltage"),
            (300, 60, "6.5"),
            (400, 60, "V"),
            (20, 80, "VOUT Output voltage"),
            (300, 80, "7"),
            (400, 80, "V"),
        ],
    ])
}

struct Desk {
    dir: PathBuf,
    hash: String,
}

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("zap-datasheet-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("board/src")).unwrap();
        fs::write(dir.join("r1.pdf"), paper()).unwrap();
        fs::write(dir.join("board/zap.toml"), "[package]\nname = \"board\"\n").unwrap();
        fs::write(dir.join("board/src/main.zap"), "module Main() {}\n").unwrap();
        let hash = ContentHash::of(&paper()).to_string();
        let desk = Desk { dir, hash };
        desk.write(&desk.part("6.5V"));
        desk
    }

    fn write(&self, part: &str) {
        fs::write(self.dir.join("board/src/ldo.zap"), part).unwrap();
    }

    fn part(&self, rated: &str) -> String {
        format!(
            "use std::units::*
use std::electrical::*
use std::design::*
use std::package::{{Package, PadId}}
use std::parts::PartId

component Ldo(
  /// ds page 1: R1-3.3TR
  part: PartId = PartId {{ manufacturer: \"Maker\", mpn: \"R1-3.3TR\", source: Datasheet }},
  /// ds page 1: SOT-23
  package: Package = Sot23(3),
  /// ds page 1: Pin Name
  pads: {{Pin: PadId}} = {{gnd: 1, vout: 2, vin: 3}},
) {{
  provenance(
    source: \"datasheet\", id: \"R1-3.3\", url: \"https://maker.example/r1.pdf\", licence: \"the maker's\",
    fetched: 2026-12-28, hash: \"sha256:{}\",
  )
  port vin: Net is SupplyIn
  port vout: Net is Supply
  port gnd: Net is Return
  require(vin, voltage: <= {rated}, level: abs_max, because: \"ds page 2: VIN Supply voltage\")
  require(vout, voltage: <= 7V, level: abs_max, because: \"ds page 2: VOUT Output voltage\")
}}
",
            self.hash
        )
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zap"));
        command
            .args(args)
            .current_dir(self.dir.join("board"))
            .env("ZAP_PACKAGES", self.dir.join("cache/packages"));
        command
    }

    fn zap(&self, args: &[&str]) -> (i32, String) {
        let out = self.command(args).stdin(Stdio::null()).output().unwrap();
        let said = [out.stdout, out.stderr].map(|t| String::from_utf8(t).unwrap());
        (out.status.code().unwrap(), said.concat())
    }

    /// A person who gives these answers. What was asked, and whether nothing is left.
    fn person(&self, answers: &[&str]) -> (Vec<String>, u8) {
        let mut answers: VecDeque<&str> = answers.iter().copied().collect();
        let mut asked = Vec::new();
        let args = DatasheetConfirmArgs {
            of: DatasheetOf {
                component: "Ldo".to_owned(),
                project: None,
                pdf: Some(self.dir.join("r1.pdf")),
                no_library: true,
                json: false,
            },
            by: Some("Ada".to_owned()),
        };
        let env = Env {
            cwd: self.dir.join("board"),
            zap_std: None,
            source_date: None,
        };
        let mut ask = |text: &str| {
            asked.push(text.to_owned());
            answers.pop_front().map(str::to_owned)
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = confirm(&args, &env, &mut ask, &mut out, &mut err).unwrap();
        (asked, code)
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_draft_is_checked_against_the_pages_and_shown_beside_them() {
    let desk = Desk::new("check");
    let (code, said) = desk.zap(&["datasheet", "check", "Ldo", "--no-library"]);
    assert_ne!(code, 0);
    assert!(
        said.contains("zap datasheet add"),
        "the PDF is not here yet: {said}"
    );

    let (code, said) = desk.zap(&["datasheet", "add", "../r1.pdf"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.starts_with(&format!("sha256:{}\n2 pages", desk.hash)),
        "{said}"
    );
    let (_, said) = desk.zap(&["datasheet", "text", &desk.hash, "--page", "2"]);
    assert!(said.contains("VIN Supply voltage   6.5   V"), "{said}");

    let (code, said) = desk.zap(&["datasheet", "check", "Ldo", "--no-library"]);
    assert_eq!(
        (code, said.as_str()),
        (
            0,
            "Ldo: 8 facts, 0 contradicted, 0 to look at closely, 8 confirmed by nobody\n"
        )
    );
    let (code, said) = desk.zap(&["datasheet", "view", "Ldo", "--no-library"]);
    assert_eq!(code, 0, "{said}");
    let html = fs::read_to_string(desk.dir.join("board/out/datasheet/Ldo.html")).unwrap();
    assert_eq!(html.matches("<img alt=\"page ").count(), 2);
    assert!(html.contains("class=\"mark\"") && html.contains("0 of 8 facts confirmed"));

    desk.write(&desk.part("5.6V").replace("Sot23(3)", "Sot23(5)"));
    let (code, said) = desk.zap(&["datasheet", "check", "Ldo", "--no-library"]);
    assert_eq!(code, 1);
    assert!(
        said.contains("error[value] `require(vin, .., abs_max)`: `5.6V`"),
        "{said}"
    );
    // The build of the part alone knows the pads of its package.
    assert!(said.contains("[package.pad_unnamed]"), "{said}");
}

#[test]
fn only_a_person_confirms_and_only_what_they_saw() {
    let desk = Desk::new("confirm");
    desk.zap(&["datasheet", "add", "../r1.pdf"]);
    let (code, said) = desk.zap(&["datasheet", "confirm", "Ldo", "--no-library", "--by", "Bot"]);
    assert_ne!(code, 0);
    assert!(said.contains("datasheet.nobody"), "{said}");
    let record = desk.dir.join("board/datasheets/ldo/Ldo.toml");
    assert!(!record.exists());

    let (asked, code) = desk.person(&["y", "n", "q"]);
    assert_eq!((asked.len(), code), (3, 1));
    let (asked, code) = desk.person(&["y"; 7]);
    assert_eq!((asked.len(), code), (7, 0), "one was confirmed before");
    let limit = asked.iter().find(|a| a.contains("<= 6.5V")).unwrap();
    assert!(limit.contains("page 2: VIN Supply voltage   6.5   V"), "{limit}");
    assert!(fs::read_to_string(&record).unwrap().contains("by = \"Ada\""));
    assert_eq!(desk.person(&[]).0.len(), 0);

    desk.write(&desk.part("6.6V"));
    let (asked, code) = desk.person(&["n"]);
    assert_eq!((asked.len(), code), (1, 1));
    assert!(asked[0].contains("error[value]"), "{}", asked[0]);
}

#[test]
fn an_agent_reads_the_pages_and_checks_a_draft_over_mcp() {
    let desk = Desk::new("mcp");
    desk.zap(&["datasheet", "add", "../r1.pdf"]);
    let mut server = desk
        .command(&["mcp", "--no-watch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut to = server.stdin.take().unwrap();
    let mut from = BufReader::new(server.stdout.take().unwrap()).lines();
    let mut ask = |id: u64, method: &str, params: Value| -> Value {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(to, "{request}").unwrap();
        loop {
            let answer: Value = serde_json::from_str(&from.next().unwrap().unwrap()).unwrap();
            if answer["id"] == id {
                if id == 1 {
                    let done = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
                    writeln!(to, "{done}").unwrap();
                }
                return answer["result"].clone();
            }
        }
    };
    let me = json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "reader", "version": "1"}});
    ask(1, "initialize", me);
    let mut call = |id: u64, arguments: Value| {
        ask(
            id,
            "tools/call",
            json!({"name": "datasheet", "arguments": arguments}),
        )
    };
    let guide = call(2, json!({"hash": desk.hash}));
    let text = guide["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("2 pages\n\nHow a component is drafted"),
        "{text}"
    );
    let page = call(3, json!({"hash": desk.hash, "pages": [2], "pictures": true}));
    assert!(
        page["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("VOUT Output voltage   7   V")
    );
    assert_eq!(page["content"][1]["mimeType"], "image/png");
    // A draft that is in no file yet.
    let draft = json!({"path": "src/new.zap", "component": "Ldo", "text": desk.part("65V")});
    let checked = call(4, json!({"hash": desk.hash, "check": draft}));
    let checked: Value = serde_json::from_str(checked["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(checked["findings"][0]["check"], "value", "{checked}");
    let missing = call(5, json!({"hash": "00"}));
    assert_eq!(missing["isError"], true);
    drop(to);
    server.wait().unwrap();
}
