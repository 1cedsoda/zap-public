use crate::lint::{Level, registry};
use zap_base::diag::{Code, Diagnostic, FileId, Severity};
use zap_base::files::{FileKind, Renderer};
use zap_base::world::ContentHash;
use zap_syntax::spelling::Spelling;

use crate::code::CodeLimits;
use crate::query::eval::Steps;

use super::{DEFAULT_MAIN, MANIFEST_PROBLEM, MANIFEST_SYNTAX, Manifest, UNKNOWN_KEY};

fn parse(text: &str) -> (Manifest, Vec<Diagnostic>) {
    Manifest::parse(FileId(3), text)
}

fn codes(problems: &[Diagnostic]) -> Vec<&str> {
    problems.iter().map(|d| d.code.as_str()).collect()
}

#[test]
fn reads_package_std_style_and_lints() {
    let (manifest, problems) = parse(
        "# a board\n[package]\nname = \"divider\"  # the name\nmain = 'src/top.zap'\nversion = \"0.1.0\"\n\n\
         [std]\npath = \"../std\"\n\n[style]\nspelling = \"ascii\"\n\n[lints]\nunused_let = \"deny\"\n",
    );
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(manifest.name.as_deref(), Some("divider"));
    assert_eq!(manifest.main(), "src/top.zap");
    assert_eq!(manifest.std_path.as_deref(), Some("../std"));
    assert_eq!(manifest.spelling(), Spelling::Ascii);
    assert_eq!(manifest.lints.level(&registry::UNUSED_LET), Level::Deny);
}

/// How many keys are unknown, and how many entries are not understood.
fn told(problems: &[Diagnostic]) -> (usize, usize) {
    let of = |code: Code| problems.iter().filter(|d| d.code == code).count();
    assert_eq!(of(UNKNOWN_KEY) + of(MANIFEST_PROBLEM), problems.len());
    (of(UNKNOWN_KEY), of(MANIFEST_PROBLEM))
}

/// Also what a context states: a table that has no effect must not look as if it had one.
#[test]
fn a_key_nothing_reads_is_an_error() {
    let text = "colour = 1\n[package]\nname = \"a\"\nlanguage = \"0.4\"\n[target]\nfab = \"JlcpcbStandard2L\"\n\
                [selection]\nprofile = \"proto\"\n[std]\ndir = \"x\"\n[limits]\nfuel = 1\n[style]\nspellin = \"ascii\"\n";
    let (manifest, problems) = parse(text);
    assert_eq!(manifest.name.as_deref(), Some("a"));
    assert_eq!(codes(&problems), [UNKNOWN_KEY.as_str(); 7]);
    assert!(problems.iter().all(|d| d.severity == Severity::Error));
    let said: Vec<&str> = problems.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(
        said,
        [
            "unknown key `colour` in `zap.toml`",
            "unknown key `language` in `[package]`",
            "unknown key `target` in `zap.toml`",
            "unknown key `selection` in `zap.toml`",
            "unknown key `dir` in `[std]`",
            "unknown key `fuel` in `[limits]`",
            "unknown key `spellin` in `[style]`",
        ]
    );
}
#[test]
fn the_default_context_is_a_key_of_its_own() {
    let text = "default_context = \"Proto\"\n[package]\nname = \"a\"\n";
    let (manifest, problems) = parse(text);
    assert!(problems.is_empty(), "{problems:?}");
    let (name, span) = manifest.default_context.unwrap();
    assert_eq!(
        (name.as_str(), &text[span.start as usize..span.end as usize]),
        ("Proto", "\"Proto\"")
    );
    for (text, code) in [
        ("default_context = 3\n", MANIFEST_PROBLEM),
        ("[package]\ndefault_context = \"Proto\"\n", UNKNOWN_KEY),
    ] {
        let (manifest, problems) = parse(text);
        assert_eq!(manifest.default_context, None);
        assert_eq!(codes(&problems), [code.as_str()]);
    }
}

#[test]
fn toml_forms_mean_what_toml_says() {
    let (manifest, problems) = parse(
        "package = { name = \"a\\u00e9\" }\nlints.unused_let = \"allow\"\n[style]\n\"spelling\" = \"unicode\"\n",
    );
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(manifest.name.as_deref(), Some("aé"));
    assert_eq!(manifest.lints.level(&registry::UNUSED_LET), Level::Allow);
    assert_eq!(manifest.spelling(), Spelling::Unicode);
}

#[test]
fn wrong_values_and_unknown_lints_are_warnings_at_the_text() {
    let text = "[package]\nname = 3\nmain = \"../x.zap\"\n[style]\nspelling = \"loud\"\n\
                [lints]\nno_such_lint = \"warn\"\nunused_let = \"maybe\"\n";
    let (manifest, problems) = parse(text);
    assert_eq!(manifest.name, None);
    assert_eq!(manifest.main(), DEFAULT_MAIN);
    assert!(problems.iter().all(|d| d.severity == Severity::Warning));
    assert_eq!(
        codes(&problems),
        [
            MANIFEST_PROBLEM.as_str(),
            MANIFEST_PROBLEM.as_str(),
            "lint.config",
            "lint.config",
            "lint.config"
        ]
    );
    let name = &problems[0];
    assert_eq!(name.span.file, FileId(3));
    assert_eq!(&text[name.span.start as usize..name.span.end as usize], "3");
}

#[test]
fn syntax_errors_are_errors_and_the_rest_is_still_read() {
    let (manifest, problems) = parse("[package]\nname = \"ok\"\n[lints\n");
    assert_eq!(manifest.name.as_deref(), Some("ok"));
    assert!(
        codes(&problems).contains(&MANIFEST_SYNTAX.as_str()),
        "{problems:?}"
    );
    assert!(problems.iter().any(|d| d.severity == Severity::Error));
}

#[test]
fn duplicate_tables_are_syntax_errors() {
    let (_, problems) = parse("[lints]\na = \"warn\"\n[lints]\n");
    assert!(
        codes(&problems).contains(&MANIFEST_SYNTAX.as_str()),
        "{problems:?}"
    );
}

#[test]
fn defaults() {
    let (manifest, problems) = parse("");
    assert!(problems.is_empty());
    assert_eq!(manifest.main(), DEFAULT_MAIN);
    assert_eq!(manifest.name_or("dir"), "dir");
    assert_eq!(manifest.spelling(), Spelling::Keep);
}

#[test]
fn levels_of_elaboration_findings() {
    let (manifest, problems) = parse(
        "[lints]\n\"assert.undecided\" = { level = \"allow\", reason = \"selection decides\" }\n\
         guard.undecided = \"deny\"\nunused_let = \"warn\"\n",
    );
    assert!(problems.is_empty(), "{problems:?}");
    let allow = &manifest.codes["assert.undecided"];
    assert_eq!(
        (allow.level, allow.reason.as_deref()),
        (Level::Allow, Some("selection decides"))
    );
    assert_eq!(manifest.codes["guard.undecided"].level, Level::Deny);
    assert_eq!(manifest.lints.level(&registry::UNUSED_LET), Level::Warn);

    let (manifest, problems) = parse(
        "[lints]\n\"assert.undecided\" = \"allow\"\nassert.bogus = \"deny\"\n\
         \"field.prefer_outside\" = { level = \"allow\", reason = \" \" }\n\"net.merged\" = { level = \"loud\" }\n",
    );
    assert!(manifest.codes.is_empty(), "{:?}", manifest.codes);
    assert_eq!(codes(&problems), ["lint.config"; 4]);
    assert!(problems[0].message.contains("needs a reason"), "{problems:?}");
}

#[test]
fn reads_design_rule_levels() {
    let text = "[lints]\n\"drc.unrouted\" = \"deny\"\n\
drc.dangling = { level = \"allow\", reason = \"routing is open\" }\n\
                assembly.tombstone = \"deny\"\n";
    let (manifest, problems) = parse(text);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(manifest.drc["drc.unrouted"].level, Level::Deny);
    assert_eq!(manifest.drc["drc.dangling"].level, Level::Allow);
    assert_eq!(manifest.drc["assembly.tombstone"].level, Level::Deny);
    assert!(manifest.codes.is_empty());
}
#[test]
fn reads_what_a_click_on_a_file_opens() {
    let (manifest, problems) = parse("[editor]\nopen = \"code\"\n");
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(manifest.open.renderer(FileKind::Csv, false), Renderer::Code);

    let (manifest, problems) = parse("[editor.open]\nzap = \"board\"\ntoml = \"code\"\n");
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        manifest.open.renderer(FileKind::RootModule, false),
        Renderer::Board
    );
    assert_eq!(manifest.open.renderer(FileKind::Manifest, true), Renderer::Code);
    assert_eq!(manifest.open.renderer(FileKind::Csv, false), Renderer::Table);
}

#[test]
fn a_renderer_a_kind_does_not_have_is_a_warning_and_changes_nothing() {
    let (manifest, problems) = parse(
        "[editor]\ntheme = \"dark\"\n[editor.open]\ncsv = \"gerber\"\nword = \"code\"\ndefault = \"tree\"\njson = 3\n",
    );
    assert_eq!(told(&problems), (1, 4), "{problems:?}");
    assert_eq!(manifest.open, zap_base::files::Preferences::default());
    let (_, problems) = parse("[editor]\nopen = \"tree\"\n");
    assert_eq!(codes(&problems), ["project.manifest"]);
}

#[test]
fn reads_the_grids_of_the_editor() {
    use zap_base::grid::{GridStyle, LengthUnit};
    use zap_base::num::Nm;

    let (manifest, problems) = parse(
        "[editor]\nopen = \"code\"\n[editor.grid]\nschematic = { step = \"100mil\", snap = \"50mil\" }\n\
         [editor.grid.board]\nsnap = \"0.25mm\"\nstyle = \"lines\"\nunit = \"mil\"\nvisible = false\n",
    );
    assert!(problems.is_empty(), "{problems:?}");
    let (sheet, board) = (manifest.grids.schematic, manifest.grids.board);
    assert_eq!(
        (sheet.step, sheet.snap),
        (Some(Nm(2_540_000)), Some(Nm(1_270_000)))
    );
    assert_eq!((board.step, board.snap), (None, Some(Nm(250_000))));
    assert_eq!(
        (board.style, board.unit, board.visible),
        (Some(GridStyle::Lines), Some(LengthUnit::Mil), Some(false))
    );

    let (manifest, problems) = parse(
        "[editor.grid]\nlayout = {}\nschematic = { snap = \"1mm\", step = \"wide\" }\n\
         board = { snap = 1, colour = \"red\", style = \"dashes\", unit = \"cm\", visible = \"yes\" }\n",
    );
    assert!(manifest.grids.is_empty(), "{:?}", manifest.grids);
    assert_eq!(told(&problems), (2, 6), "{problems:?}");
    let (_, problems) = parse("editor.grid = 3\n");
    assert_eq!(codes(&problems), ["project.manifest"]);
}

#[test]
fn a_git_dependency_names_one_commit() {
    use super::{DependencySource, PackageKind};

    let (manifest, problems) = parse(
        "[package]\nkind = [\"library\", \"wasm\"]\n[dependencies]\n\
         a = { git = \"https://example.org/a.git\", rev = \"4F2c9e1\" }\n\
         b = { git = \"git@example.org:b\", tag = \"v1.4\" }\n",
    );
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(manifest.kinds, [PackageKind::Library, PackageKind::Wasm]);
    let request = |name: &str| match &manifest.dependencies[name].source {
        DependencySource::Git { url, request } => format!("{} {request}", url.key()),
        DependencySource::Path(path) => path.clone(),
    };
    assert_eq!(request("a"), "https://example.org/a rev 4f2c9e1");
    assert_eq!(request("b"), "ssh://git@example.org/b tag v1.4");

    let (manifest, problems) = parse(
        "[package]\nkind = \"tool\"\n[dependencies]\n\
         none = { git = \"https://example.org/a\" }\n\
         both = { git = \"https://example.org/a\", rev = \"4f2c9e1\", tag = \"v1\" }\n\
         name = { git = \"https://example.org/a\", rev = \"v1.4\" }\n\
         open = { git = \"http://example.org/a\", tag = \"v1\" }\n\
         secret = { git = \"https://me:token@example.org/a\", tag = \"v1\" }\n",
    );
    assert!(manifest.dependencies.is_empty() && manifest.kinds.is_empty());
    assert_eq!(codes(&problems), ["project.manifest"; 6], "{problems:?}");
    assert!(problems.iter().all(|p| !p.message.contains("token")));
}

#[test]
fn a_role_without_a_valid_key_is_still_asked_to_approve() {
    let (manifest, problems) = Manifest::parse(
        FileId(0),
        "[approvers]\nlayout = \"ssh-ed25519 AAAA anna@home\"\nboard = [\"sk-ssh-ed25519@openssh.com BBBB\", \"ssh-rsa CCCC\"]\nboss = \"anna\"\n",
    );
    assert_eq!(manifest.approvers["layout"], ["ssh-ed25519 AAAA"]);
    assert_eq!(
        manifest.approvers["board"],
        ["sk-ssh-ed25519@openssh.com BBBB", "ssh-rsa CCCC"]
    );
    assert!(manifest.approvers["boss"].is_empty());
    assert_eq!(codes(&problems), ["project.manifest"], "{problems:?}");
}

#[test]
fn sources_of_offers_that_may_be_committed() {
    let (manifest, problems) = Manifest::parse(FileId(0), "[supply]\ncommit = [\"mouser\"]\n");
    assert_eq!(manifest.supply_commit, ["mouser"]);
    assert!(problems.is_empty(), "{problems:?}");
    let (manifest, problems) = Manifest::parse(FileId(0), "[supply]\ncommit = [1]\nkeep = true\n");
    assert!(manifest.supply_commit.is_empty());
    assert_eq!(problems.len(), 2, "{problems:?}");
}

#[test]
fn limits_and_trust_of_modules() {
    let hash = ContentHash::of(b"module").to_string();
    let text = format!(
        "[limits]\nwasm_fuel = 5_000\nwasm_memory = 0x10000\n[trust]\n\"src/lib/a.wasm\" = \"{hash}\"\n\"b.wasm\" = \"9f2c\"\n"
    );
    let (manifest, problems) = Manifest::parse(FileId(0), &text);
    assert_eq!((manifest.limits.fuel(), manifest.limits.memory()), (5000, 65536));
    assert_eq!(manifest.trust.len(), 1);
    assert_eq!(manifest.trust["src/lib/a.wasm"].to_string(), hash);
    assert_eq!(
        problems.len(),
        1,
        "a shortened checksum trusts nothing: {problems:?}"
    );

    let (manifest, problems) = Manifest::parse(
        FileId(0),
        "[limits]\nwasm_fuel = 1_000_000_000_000\nwasm_memory = -1\nsteps = 1_000_000_000\n",
    );
    assert_eq!(manifest.limits.fuel(), CodeLimits::MAX_FUEL);
    assert_eq!(manifest.limits.memory(), CodeLimits::DEFAULT_MEMORY);
    assert_eq!(manifest.steps.get(), Steps::MAX);
    assert_eq!(problems.len(), 3);

    let (manifest, problems) = Manifest::parse(FileId(0), "[limits]\nsteps = 5_000_000\n");
    assert_eq!(manifest.steps.get(), 5_000_000);
    assert_eq!(problems, []);
    assert_eq!(Manifest::default().steps.get(), 1_000_000);
}
