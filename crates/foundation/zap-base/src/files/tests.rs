use super::{FileKind, Preference, Preferences, Renderer};

fn kind(path: &str) -> FileKind {
    FileKind::of(path, "src/main.zap", None)
}

#[test]
fn a_files_role_comes_before_its_extension() {
    assert_eq!(kind("zap.toml"), FileKind::Manifest);
    assert_eq!(kind("lib/zap.toml"), FileKind::Toml);
    assert_eq!(kind("src/main.zap"), FileKind::RootModule);
    assert_eq!(kind("src/led.zap"), FileKind::Module);
    assert_eq!(kind("src/main.sch.zap"), FileKind::Schematic);
    assert_eq!(kind("src/main.pcb.zap"), FileKind::Layout);
    assert_eq!(kind("zap.lock/parts.toml"), FileKind::Lock);
    assert_eq!(kind("zap.lock/select/Main.toml"), FileKind::Lock);
    assert_eq!(kind("zap.lock/route/Main.toml"), FileKind::Toml);
    assert_eq!(kind("supply/2026-12-16.json"), FileKind::Supply);
    assert_eq!(kind("data/2026-12-16.json"), FileKind::Json);
    assert_eq!(kind("out/fab/x-F_Cu.gbr"), FileKind::Gerber);
    assert_eq!(kind("out/fab/x.G2"), FileKind::Gerber);
    assert_eq!(kind("out/fab/x-PTH.drl"), FileKind::Drill);
    assert_eq!(kind("notes.txt"), FileKind::Text);
}

#[test]
fn content_tells_what_the_name_does_not() {
    let of = |path, text| FileKind::of(path, "src/main.zap", Some(text));
    assert_eq!(of("drill.txt", "M48\nMETRIC\n"), FileKind::Drill);
    assert_eq!(of("top.art", "G04 x*\n%FSLAX46Y46*%\n"), FileKind::Gerber);
    assert_eq!(of("odd.gbr", "hello\n"), FileKind::Text);
}

#[test]
fn every_kind_has_code_last_and_only_known_names() {
    for kind in FileKind::ALL {
        for schema in [false, true] {
            assert_eq!(kind.renderers(schema).last(), Some(&Renderer::Code), "{kind:?}");
        }
        // A kind with a choice can be named in the manifest.
        assert_eq!(kind.key().is_some(), kind.renderers(false).len() > 1, "{kind:?}");
    }
    for r in Renderer::ALL {
        assert_eq!(Renderer::parse(r.name()), Some(r));
    }
}

#[test]
fn preferences_go_from_the_kind_to_its_format_to_all_files() {
    let mut p = Preferences::default();
    assert_eq!(p.renderer(FileKind::Manifest, true), Renderer::Form);
    p.all = Some(Preference::Code);
    assert_eq!(p.renderer(FileKind::Manifest, true), Renderer::Code);
    p.kinds
        .insert("toml".to_owned(), Preference::Renderer(Renderer::Tree));
    assert_eq!(p.renderer(FileKind::Manifest, true), Renderer::Tree);
    p.kinds.insert("manifest".to_owned(), Preference::Preview);
    assert_eq!(p.renderer(FileKind::Manifest, true), Renderer::Form);
    // A renderer the kind does not have is passed over.
    p.kinds
        .insert("csv".to_owned(), Preference::Renderer(Renderer::Gerber));
    assert_eq!(p.renderer(FileKind::Csv, false), Renderer::Code);
}
