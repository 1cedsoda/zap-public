//! `zap diff --view`: two states of a project as pictures for a pull request, drawn as the editor draws them
//! ([`zap_session::editor::Comparison`]): every sheet that changed, the board, and the bill of materials and the nets as
//! tables. What is different is also written as text.

use std::io::Write;
use std::path::PathBuf;

use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_model::schematic::LIGHT_BACKGROUND;
use zap_protocol::ViewKey;
use zap_protocol::compare::{
    ChangeInfo, ChangeNature, ChangeSubject, DiffKind, DiffReport, Look, Marks, SideInfo, Sides,
};
use zap_scene::{HAlign, Item, Layer, LayerId, LayerRole, Polyline, Scene, Style, Text, VAlign};
use zap_session::editor::Comparison;

use crate::cli::Env;
use crate::cli::args::{DiffArgs, DiffView};
use crate::cli::commands::{open, out_dir};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::write_all;

const INK: Rgba = Rgba::opaque(40, 44, 52);
const RULE: Rgba = Rgba::opaque(214, 216, 220);

/// The layers of a caption and of a table, which no drawing has.
const CAPTION: LayerId = LayerId(u32::MAX - 1);
const TABLE: LayerId = LayerId(1);

/// The letters of a table and the height of its lines.
const LETTER: i64 = 2_500_000;
const LINE: i64 = 4_000_000;
/// The longest line of a cell, in letters.
const WIDEST: usize = 56;

pub fn view(
    args: &DiffArgs,
    wanted: DiffView,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let (from, to) = match args.files.as_slice() {
        [] => (None, None),
        [from] => (Some(from.as_str()), None),
        [from, to] => (Some(from.as_str()), Some(to.as_str())),
        more => return Err(CliError::arguments(more.len())),
    };
    let both = args.context.as_deref();
    let sides = Sides::of(
        from,
        to,
        args.from_context.as_deref().or(both),
        args.to_context.as_deref().or(both),
    );
    let project = project::open(env, args.project.as_deref())?;
    let run = open(project, env, both, crate::code::for_build([]))?;
    let made =
        Comparison::new(&run.build, &sides).map_err(|no| CliError::agent(no.code.to_owned(), no.message))?;
    let report = &made.report;
    write_all(out, &text(report))?;

    let title = format!("{} → {}", side(&report.from), side(&report.to));
    let mut pictures: Vec<(String, Scene)> = Vec::new();
    let is_wanted = |view| wanted == DiffView::All || wanted == view;
    let mut draw = |name: String, sheet: Option<&str>| {
        let look = |look| {
            let view = ViewKey::Diff {
                sides: sides.clone(),
                sheet: sheet.map(str::to_owned),
                look,
            };
            made.draw(&view).map(|drawn| drawn.scene.to_scene())
        };
        let scene = match args.side_by_side {
            true => look(Look::Before)
                .zip(look(Look::After))
                .map(|(before, after)| beside(before, after)),
            false => look(Look::Overlay),
        };
        if let Some(mut scene) = scene {
            caption(&mut scene, &title);
            pictures.push((name, scene));
        }
    };
    if is_wanted(DiffView::Schematic) {
        match &args.sheet {
            Some(sheet) if !made.sheets().any(|s| s == sheet) => {
                write_all(err, &format!("error: neither state has a sheet `{sheet}`\n"))?;
                return Ok(2);
            }
            Some(sheet) => draw(format!("schematic.{sheet}"), Some(sheet)),
            None if report.sheets.is_empty() => draw("schematic".to_owned(), Some("")),
            None => {
                for sheet in &report.sheets {
                    let name = if sheet.is_empty() {
                        String::new()
                    } else {
                        format!(".{sheet}")
                    };
                    draw(format!("schematic{name}"), Some(sheet));
                }
            }
        }
    }
    if is_wanted(DiffView::Board) && report.has_board {
        draw("board".to_owned(), None);
    }
    for (view, name, subject) in [
        (DiffView::Bom, "bom", ChangeSubject::Bom),
        (DiffView::Nets, "nets", ChangeSubject::Net),
    ] {
        if is_wanted(view) {
            let mut scene = table(report, subject);
            caption(&mut scene, &title);
            pictures.push((name.to_owned(), scene));
        }
    }

    let ending = if args.png { "png" } else { "svg" };
    let target = args.out.as_ref().map(|path| env.cwd.join(path));
    // A name with the ending is that of the picture, any other that of a directory.
    let is_file = |path: &PathBuf| path.extension().is_some_and(|e| e == "svg" || e == "png");
    let file = target.clone().filter(is_file);
    if file.is_some() && pictures.len() != 1 {
        let message = format!(
            "error: there are {} pictures: name a directory, or one with `--view=board`\n",
            pictures.len()
        );
        write_all(err, &message)?;
        return Ok(2);
    }
    let dir = target.unwrap_or_else(|| out_dir(&run.project.dir, None).join("diff"));
    for (name, scene) in &pictures {
        let path = match &file {
            Some(file) => file.clone(),
            None => dir.join(format!("{}.{}.{ending}", run.project.name(), file_name(name))),
        };
        let svg = zap_scene::to_svg(scene);
        let bytes = match path.extension().is_some_and(|e| e == "png") {
            true => {
                crate::api::render::png(&svg, args.width).map_err(|e| CliError::agent(e.code, e.message))?
            }
            false => svg.into_bytes(),
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| CliError::at(dir, e))?;
        }
        std::fs::write(&path, bytes).map_err(|e| CliError::at(&path, e))?;
        write_all(err, &format!("wrote {}\n", path.display()))?;
    }
    Ok(0)
}

/// `bar.led[0]` as part of a file name.
fn file_name(name: &str) -> String {
    let keep = |c: char| {
        if c.is_alphanumeric() || ".-_".contains(c) {
            c
        } else {
            '-'
        }
    };
    name.chars()
        .map(keep)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

fn side(info: &SideInfo) -> String {
    let mut text = match (&info.revision, &info.commit) {
        (Some(name), Some(commit)) => {
            let id = commit.id.get(..8).unwrap_or(&commit.id);
            match id.starts_with(name.as_str()) || name.starts_with(id) {
                true => format!("{id} ({})", commit.date),
                false => format!("{name} ({id}, {})", commit.date),
            }
        }
        _ => "working tree".to_owned(),
    };
    if let Some(context) = &info.context {
        text.push_str(&format!(" in {context}"));
    }
    text
}

fn mark(change: &ChangeInfo) -> &'static str {
    match change.kind {
        DiffKind::Added => "+",
        DiffKind::Removed => "-",
        DiffKind::Moved => ">",
        DiffKind::Changed => "~",
    }
}

fn subject(subject: ChangeSubject) -> &'static str {
    match subject {
        ChangeSubject::Part => "Parts",
        ChangeSubject::Net => "Nets",
        ChangeSubject::Bom => "BOM",
        ChangeSubject::Board => "Board",
        ChangeSubject::Placement => "Places on the board",
        ChangeSubject::Copper => "Copper",
        ChangeSubject::Symbol => "Places on the sheets",
    }
}

/// The name now, and the one before where that is another one.
fn name(change: &ChangeInfo) -> String {
    let name = match (&change.was, &change.is) {
        (Some(was), Some(is)) if was != is => format!("{was} → {is}"),
        _ => change.name().to_owned(),
    };
    match &change.designator {
        Some(designator) => format!("{name} ({designator})"),
        None => name,
    }
}

/// The list for people. What only a tool did anew is counted, not listed.
fn text(report: &DiffReport) -> String {
    let mut out = format!("{} → {}\n", side(&report.from), side(&report.to));
    let mut last = None;
    let mut solved = 0usize;
    for change in &report.changes {
        if change.nature == ChangeNature::Solved {
            solved += 1;
            continue;
        }
        if last.replace(change.subject) != Some(change.subject) {
            out.push_str(&format!("{}\n", subject(change.subject)));
        }
        out.push_str(&format!("  {} {}\n", mark(change), name(change)));
        for detail in &change.details {
            let what = detail.what.replace('_', " ");
            let line = match (&detail.was, &detail.is) {
                (Some(was), Some(is)) => format!("{was} becomes {is}"),
                (Some(one), None) | (None, Some(one)) => one.clone(),
                (None, None) => continue,
            };
            out.push_str(&format!("      {what}: {line}\n"));
        }
    }
    if solved > 0 {
        out.push_str(&format!(
            "{solved} more only because a tool arranged, placed or routed it anew\n"
        ));
    } else if report.changes.is_empty() {
        out.push_str("no difference\n");
    }
    out
}

fn letters(at: Point2, text: impl Into<String>, height: i64, color: Rgba) -> Item {
    Item::new(zap_scene::Shape::Text(Text {
        anchor: at,
        text: text.into(),
        height: Nm(height),
        rotation: zap_base::num::Angle(0),
        h_align: HAlign::Left,
        v_align: VAlign::Middle,
        mirrored: false,
        italic: false,
    }))
    .with_style(Style {
        color: Some(color),
        ..Style::default()
    })
}

fn width(text: &str, height: i64) -> i64 {
    height * i64::try_from(text.chars().count()).unwrap_or(0) * 62 / 100
}

fn is_dark(scene: &Scene) -> bool {
    let c = scene.background;
    u32::from(c.r) + u32::from(c.g) + u32::from(c.b) < 384
}

/// Both states and what the colours mean, above the drawing.
fn caption(scene: &mut Scene, title: &str) {
    let (min, max) = scene.bounds_2d().unwrap_or_default();
    let wide = (max.x.0 - min.x.0).max(max.y.0 - min.y.0);
    let height = (wide / 70).max(600_000);
    let ink = if is_dark(scene) {
        Rgba::opaque(226, 230, 236)
    } else {
        INK
    };
    let marks = if is_dark(scene) {
        Marks::BOARD
    } else {
        Marks::SHEET
    };
    let legend = [
        ("added", marks.added),
        ("removed", marks.removed),
        ("changed", marks.changed),
        ("only solved anew", marks.solved),
    ];
    let top = max.y.0.saturating_add(height * 2);
    let mut layer = Layer::new("Caption", LayerRole::Notes, ink, i32::MAX);
    let at = |x: i64, y: i64| Point2::new(Nm(x), Nm(y));
    layer
        .items
        .push(letters(at(min.x.0, top + height * 2), title, height, ink));
    let mut x = min.x.0;
    for (word, color) in legend {
        layer
            .items
            .push(letters(at(x, top), format!("■ {word}"), height, color));
        x += width(word, height) + height * 3;
    }
    scene.layers.insert(CAPTION, layer);
}

/// The two states next to each other.
fn beside(mut before: Scene, after: Scene) -> Scene {
    let (min, max) = before.bounds_2d().unwrap_or_default();
    let (start, end) = after.bounds_2d().unwrap_or_default();
    let gap = (max.x.0 - min.x.0).max(end.x.0 - start.x.0) / 20;
    let by = Nm(max.x.0 - start.x.0 + gap);
    for (id, mut layer) in after.layers {
        layer
            .items
            .change(|_| Some(()), |(), shape, _| shape.translate(by, Nm::ZERO));
        match before.layers.get_mut(&id) {
            Some(own) => layer
                .items
                .into_runs()
                .into_iter()
                .for_each(|run| own.items.push_run(run)),
            None => {
                before.layers.insert(id, layer);
            }
        }
    }
    before
}

/// `text` in lines of at most [`WIDEST`] letters, broken at spaces.
fn wrapped(text: &str) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let is_full = lines
            .last()
            .is_some_and(|l| !l.is_empty() && l.chars().count() + 1 + word.chars().count() > WIDEST);
        if is_full {
            lines.push(String::new());
        }
        if let Some(line) = lines.last_mut() {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

/// The changes of `of` as a table: a row for each, a line for each property.
fn table(report: &DiffReport, of: ChangeSubject) -> Scene {
    let heads = ["", subject(of), "Property", "Was", "Is"];
    let mut rows: Vec<(Rgba, bool, [String; 5])> = Vec::new();
    for change in report.changes.iter().filter(|c| c.subject == of) {
        let color = match (change.kind, change.nature) {
            (_, ChangeNature::Solved) => Marks::SHEET.solved,
            (_, ChangeNature::Naming) => INK,
            (DiffKind::Added, _) => Marks::SHEET.added,
            (DiffKind::Removed, _) => Marks::SHEET.removed,
            _ => Marks::SHEET.changed,
        };
        let names = wrapped(&name(change));
        let mut lines: Vec<[String; 3]> = Vec::new();
        for detail in &change.details {
            let was = wrapped(detail.was.as_deref().unwrap_or("–"));
            let is = wrapped(detail.is.as_deref().unwrap_or("–"));
            for at in 0..was.len().max(is.len()) {
                let what = if at == 0 {
                    detail.what.replace('_', " ")
                } else {
                    String::new()
                };
                let line = |of: &[String]| of.get(at).cloned().unwrap_or_default();
                lines.push([what, line(&was), line(&is)]);
            }
        }
        for at in 0..names.len().max(lines.len()) {
            let [what, was, is] = lines.get(at).cloned().unwrap_or_default();
            let sign = if at == 0 { mark(change) } else { "" };
            let name = names.get(at).cloned().unwrap_or_default();
            rows.push((color, at == 0, [sign.to_owned(), name, what, was, is]));
        }
    }
    if rows.is_empty() {
        rows.push((INK, true, ["", "no difference", "", "", ""].map(str::to_owned)));
    }
    let mut starts = [0i64; 6];
    for column in 0..5 {
        let cells = rows.iter().map(|(_, _, cells)| cells[column].as_str());
        let widest = cells
            .chain([heads[column]])
            .map(|t| width(t, LETTER))
            .max()
            .unwrap_or(0);
        starts[column + 1] = starts[column] + widest + LETTER * 2;
    }
    let mut scene = Scene::new(LIGHT_BACKGROUND);
    let mut layer = Layer::new("Table", LayerRole::Drawing, INK, 0);
    let rule = |y: i64| {
        Item::new(Polyline {
            points: vec![Point2::new(Nm(0), Nm(y)), Point2::new(Nm(starts[5]), Nm(y))],
            width: Nm(150_000),
            cap: Default::default(),
            closed: false,
        })
        .with_style(Style {
            color: Some(RULE),
            ..Style::default()
        })
    };
    let mut y = 0i64;
    for (at, head) in heads.iter().enumerate() {
        layer
            .items
            .push(letters(Point2::new(Nm(starts[at]), Nm(y)), *head, LETTER, INK));
    }
    for (color, is_first, cells) in rows {
        y -= LINE;
        if is_first {
            layer.items.push(rule(y + LINE / 2));
        }
        for (at, cell) in cells.into_iter().enumerate().filter(|(_, c)| !c.is_empty()) {
            let color = if at < 2 { color } else { INK };
            layer
                .items
                .push(letters(Point2::new(Nm(starts[at]), Nm(y)), cell, LETTER, color));
        }
    }
    scene.layers.insert(TABLE, layer);
    scene
}
