//! The files of a data set: `zap.json` names the others. The answer of every query about the design that needs no
//! argument is one of them, so a query added to the registry is there without a change here.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde::Serialize;
use zap_base::num::{Angle, Nm};
use zap_base::units::DisplayOptions;
use zap_base::world::Date;
use zap_build::{Build, BuildOptions};
use zap_geom::layers::Side;
use zap_model::{Documents, Path, Translated};
use zap_protocol::Query;
use zap_protocol::query::{About, QUERIES, QueryResult};
use zap_protocol::registry::Args;
use zap_scene::board::BoardView;
use zap_scene::{Camera, LayerId, LayerRole};
use zap_solvers::supply::priced;

use crate::doc::draw::{self, Drawing};
use crate::doc::{DocError, picture};

/// Raised when a document written for the files of before cannot read those of now.
const FORMAT: u32 = 1;

/// The name of the context of a project that names none.
pub const UNNAMED: &str = "default";

/// The manifest of a data set.
pub const MANIFEST: &str = "zap.json";

/// The pictures of the board are this many pixels wide and high.
const PICTURE: (u32, u32) = (2400, 1600);

/// What a file is made from.
#[derive(Clone, Debug)]
enum Entry {
    Manifest,
    Query(&'static str),
    Findings,
    BomCsv,
    Designators,
    Quote,
    Spans,
    Anchors,
    Drawing(Drawn),
    Picture(Angle, Angle),
}

#[derive(Clone, Debug)]
enum Drawn {
    Sheet(Path),
    Layers(Vec<LayerId>),
    Assembly(Side),
    Outline,
    Drill,
    DrillSymbol(usize),
    Stated(usize),
}

/// The data of one context for documents.
#[derive(Debug)]
pub struct DataSet {
    build: Arc<Build>,
    context: String,
    date: Option<Date>,
    entries: OnceLock<BTreeMap<String, Entry>>,
    board: OnceLock<BoardView>,
    drawings: Mutex<BTreeMap<String, Arc<Drawing>>>,
    files: Mutex<BTreeMap<String, Arc<[u8]>>>,
}

#[derive(Serialize)]
struct Titles {
    en: String,
    zh: String,
}

#[derive(Serialize)]
struct SheetInfo {
    module: String,
    title: Titles,
    file: String,
    /// The instances of the module; the drawing has the designators of the first.
    instances: Vec<String>,
    width_mm: f64,
    height_mm: f64,
}

#[derive(Serialize)]
struct LayerInfo {
    name: String,
    kind: String,
    file: String,
}

#[derive(Serialize)]
struct StackInfo {
    name: String,
    kind: &'static str,
    material: String,
    thickness_mm: f64,
}

/// A size of holes.
#[derive(Serialize)]
struct DrillInfo {
    symbol: String,
    width_mm: f64,
    /// More than the width for a slot.
    length_mm: f64,
    plated: bool,
    count: usize,
}

#[derive(Serialize)]
struct BoardInfo {
    width_mm: f64,
    height_mm: f64,
    thickness_mm: f64,
    top: &'static str,
    bottom: &'static str,
    assembly_top: &'static str,
    assembly_bottom: &'static str,
    /// The outline with its dimensions.
    outline: &'static str,
    drill: &'static str,
    /// The tools in the order of the drill map's symbols.
    drills: Vec<DrillInfo>,
    /// The name of the fabricator's process the board is checked for.
    fab: Option<String>,
    /// Width and height of the drawings that are drawn to scale.
    sizes: BTreeMap<&'static str, (f64, f64)>,
    layers: Vec<LayerInfo>,
    stackup: Vec<StackInfo>,
    /// The pictures by view; none on a machine without a graphics adapter.
    views: BTreeMap<&'static str, String>,
}

#[derive(Serialize)]
struct DrawingInfo {
    name: String,
    /// The instance that states it, empty for the root.
    instance: String,
    file: String,
    width_mm: f64,
    height_mm: f64,
}

/// `section(..)`, its texts by language.
#[derive(Serialize)]
struct SectionInfo<'a> {
    instance: String,
    heading: &'a Translated,
    body: &'a Translated,
}

#[derive(Serialize)]
struct Manifest<'a> {
    format: u32,
    project: &'a str,
    title: Titles,
    context: &'a str,
    /// The date of the build, `2026-12-24`.
    date: Option<String>,
    /// The file of each query, by its name in the registry.
    queries: BTreeMap<&'static str, String>,
    findings: &'static str,
    designators: &'static str,
    /// `None` where no parts were chosen.
    quote: Option<&'static str>,
    spans: &'static str,
    /// Where the nets and symbols of each canvas are.
    anchors: &'static str,
    schematics: Vec<SheetInfo>,
    board: Option<BoardInfo>,
    /// What the design states for its documents, in its order.
    drawings: Vec<DrawingInfo>,
    sections: Vec<SectionInfo<'a>>,
}

#[derive(Serialize)]
struct DesignatorInfo {
    path: String,
    board: Option<String>,
    print: String,
    assembly: String,
    component: String,
    /// Whether the part is on the board in this context.
    fitted: bool,
}

#[derive(Serialize)]
struct QuoteLine {
    manufacturer: String,
    mpn: String,
    distributor: String,
    sku: String,
    currency: String,
    references: Vec<String>,
    needed: u64,
    on_hand: u64,
    ordered: u64,
    unit_price: Option<String>,
    extended_price: Option<String>,
}

#[derive(Serialize)]
struct Quote {
    boards: u64,
    lines: Vec<QuoteLine>,
}

const TOP: &str = "board/top.svg";
const BOTTOM: &str = "board/bottom.svg";
const ASSEMBLY_TOP: &str = "board/assembly-top.svg";
const ASSEMBLY_BOTTOM: &str = "board/assembly-bottom.svg";
const OUTLINE: &str = "board/outline.svg";
const DRILL: &str = "board/drill.svg";
const FINDINGS: &str = "findings.json";
const DESIGNATORS: &str = "designators.json";
/// What the chosen parts cost; `quote.json` is the answer of the query `quote`.
const QUOTE: &str = "prices.json";
const SPANS: &str = "spans.json";
const ANCHORS: &str = "anchors.json";

/// Where the pictures are taken from: name, azimuth and elevation in microdegrees.
const VIEWS: [(&str, Angle, Angle); 3] = [
    ("iso", Angle(-65_000_000), Angle(40_000_000)),
    ("top", Angle(-90_000_000), Angle(90_000_000)),
    ("bottom", Angle(-90_000_000), Angle(-90_000_000)),
];

fn json<T: Serialize>(value: &T) -> Result<Vec<u8>, DocError> {
    let text = serde_json::to_string_pretty(value).map_err(|e| DocError::json(e))?;
    Ok(format!("{text}\n").into_bytes())
}

fn mm(length: Nm) -> f64 {
    length.0 as f64 / 1e6
}

/// `text` as a part of a file name.
fn file_name(text: &str) -> String {
    let keep = |c: char| match c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
        true => c,
        false => '_',
    };
    text.chars().map(keep).collect()
}

impl DataSet {
    /// The data of `build`, stated to be of `date`. A session is of today and an export of its commit; documents of
    /// both are of the same day only when they are told.
    pub fn new(build: Arc<Build>, date: Option<Date>) -> DataSet {
        DataSet {
            context: build.context_name().unwrap_or_else(|| UNNAMED.to_owned()),
            build,
            date,
            entries: OnceLock::new(),
            board: OnceLock::new(),
            drawings: Mutex::default(),
            files: Mutex::default(),
        }
    }

    pub fn context(&self) -> &str {
        &self.context
    }

    /// The context as the project names it; `None` for the unnamed one.
    pub fn named_context(&self) -> Option<String> {
        self.build.context_name()
    }

    /// The files there are, by their path in the set.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries().keys().map(String::as_str)
    }

    /// The content of the file `name`; `None` when the set has no such file.
    pub fn file(&self, name: &str) -> Option<Result<Arc<[u8]>, DocError>> {
        let entry = self.entries().get(name)?;
        let held = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(bytes) = held.get(name) {
            return Some(Ok(Arc::clone(bytes)));
        }
        drop(held);
        Some(self.make(name, entry).map(|bytes| {
            let bytes: Arc<[u8]> = bytes.into();
            let mut held = self.files.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(held.entry(name.to_owned()).or_insert(bytes))
        }))
    }

    /// The drawing behind the file `name`; `None` when it is none.
    pub fn drawing(&self, name: &str) -> Option<Arc<Drawing>> {
        let Entry::Drawing(drawn) = self.entries().get(name)? else {
            return None;
        };
        let held = self.drawings.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(drawing) = held.get(name) {
            return Some(Arc::clone(drawing));
        }
        drop(held);
        let drawing = Arc::new(match drawn {
            Drawn::Sheet(key) => draw::sheet(&self.build, key),
            Drawn::Layers(shown) => draw::layers(&self.build, self.board(), shown),
            Drawn::Assembly(side) => draw::assembly(&self.build, *side),
            Drawn::Outline => draw::outline(&self.build, self.board()),
            Drawn::Drill => draw::drill(&self.build),
            Drawn::DrillSymbol(index) => draw::drill_symbol(&self.build, *index),
            Drawn::Stated(index) => draw::stated(&self.build, &self.documents().drawings[*index]),
        });
        let mut held = self.drawings.lock().unwrap_or_else(PoisonError::into_inner);
        Some(Arc::clone(held.entry(name.to_owned()).or_insert(drawing)))
    }

    fn board(&self) -> &BoardView {
        self.board.get_or_init(|| draw::board(&self.build))
    }

    /// A module that is no board has nothing on one.
    fn has_board(&self) -> bool {
        let design = &self.build.elaborated().design;
        let placements = &self.build.layout().board.placements;
        design
            .instances()
            .keys()
            .any(|path| placements.world(path).is_some())
    }

    /// One sheet per module, with the instances that have it; the first is drawn.
    fn sheets(&self) -> Vec<(String, Path, String, Vec<Path>)> {
        let design = &self.build.elaborated().design;
        let mut out: Vec<(String, Path, String, Vec<Path>)> = Vec::new();
        let mut taken = BTreeSet::new();
        for path in self.build.sheets() {
            let Some(instance) = design.instance(&path) else {
                continue;
            };
            let module = instance.type_name().to_owned();
            let same = out
                .iter_mut()
                .find(|(_, key, _, _)| design.instance(key).is_some_and(|i| i.def == instance.def));
            if let Some((.., instances)) = same {
                instances.push(path);
                continue;
            }
            let stem = file_name(&module);
            // Modules of two files may share a name.
            let mut file = format!("schematic/{stem}.svg");
            for n in 2.. {
                if taken.insert(file.clone()) {
                    break;
                }
                file = format!("schematic/{stem}-{n}.svg");
            }
            out.push((file, path.clone(), module, vec![path]));
        }
        out
    }

    /// The layers somebody may want to see one by one, from the top of the board to its bottom.
    fn board_layers(&self) -> Vec<(LayerId, LayerInfo)> {
        let mut order = self.board().scene.draw_order();
        order.reverse();
        let shown = order.into_iter().filter(|(_, layer)| {
            !layer.items.is_empty()
                && matches!(
                    layer.role,
                    LayerRole::Copper
                        | LayerRole::Mask
                        | LayerRole::Paste
                        | LayerRole::Silk
                        | LayerRole::Fab
                        | LayerRole::Courtyard
                )
        });
        shown
            .map(|(id, layer)| {
                let info = LayerInfo {
                    name: layer.name.clone(),
                    kind: format!("{:?}", layer.role).to_lowercase(),
                    file: format!("board/layers/{}.svg", file_name(&layer.name)),
                };
                (id, info)
            })
            .collect()
    }

    /// What the picture of one side shows: its copper and silkscreen.
    fn side_layers(&self, side: Side) -> Vec<LayerId> {
        let of_role = |role: LayerRole| {
            let mut ids: Vec<(LayerId, i32)> = self
                .board()
                .scene
                .layers
                .iter()
                .filter(|(_, layer)| layer.role == role)
                .map(|(id, layer)| (*id, layer.z))
                .collect();
            ids.sort_by_key(|(_, z)| *z);
            match side {
                Side::Top => ids.last().copied(),
                Side::Bottom => ids.first().copied(),
            }
        };
        let ids = [LayerRole::Copper, LayerRole::Silk]
            .into_iter()
            .filter_map(of_role);
        ids.map(|(id, _)| id).collect()
    }

    fn entries(&self) -> &BTreeMap<String, Entry> {
        self.entries.get_or_init(|| {
            let mut out = BTreeMap::new();
            let mut add = |name: &str, entry: Entry| {
                out.insert(name.to_owned(), entry);
            };
            add(MANIFEST, Entry::Manifest);
            for name in queries() {
                add(&format!("{name}.json"), Entry::Query(name));
            }
            add("bom.csv", Entry::BomCsv);
            add(FINDINGS, Entry::Findings);
            add(DESIGNATORS, Entry::Designators);
            add(SPANS, Entry::Spans);
            add(ANCHORS, Entry::Anchors);
            if self.has_quote() {
                add(QUOTE, Entry::Quote);
            }
            for (file, key, ..) in self.sheets() {
                add(&file, Entry::Drawing(Drawn::Sheet(key)));
            }
            for (index, file) in self.stated_files().into_iter().enumerate() {
                add(&file, Entry::Drawing(Drawn::Stated(index)));
            }
            if self.has_board() {
                let drawn = |drawn| Entry::Drawing(drawn);
                add(TOP, drawn(Drawn::Layers(self.side_layers(Side::Top))));
                add(BOTTOM, drawn(Drawn::Layers(self.side_layers(Side::Bottom))));
                add(ASSEMBLY_TOP, drawn(Drawn::Assembly(Side::Top)));
                add(ASSEMBLY_BOTTOM, drawn(Drawn::Assembly(Side::Bottom)));
                add(OUTLINE, drawn(Drawn::Outline));
                add(DRILL, drawn(Drawn::Drill));
                for index in 0..draw::tools(&self.build).len() {
                    add(&drill_file(index), drawn(Drawn::DrillSymbol(index)));
                }
                for (id, layer) in self.board_layers() {
                    add(&layer.file, drawn(Drawn::Layers(vec![id])));
                }
                if picture::is_available() {
                    for (view, azimuth, elevation) in VIEWS {
                        add(&view_file(view), Entry::Picture(azimuth, elevation));
                    }
                }
            }
            out
        })
    }

    fn documents(&self) -> &Documents {
        &self.build.elaborated().documents
    }

    /// The file of each `drawing(..)`: by its name, and by the instance too where the root does not state it.
    fn stated_files(&self) -> Vec<String> {
        let mut taken = BTreeSet::new();
        let file = |of: &zap_model::DocDrawing| {
            let stem = match of.instance.is_root() {
                true => file_name(&of.name),
                false => file_name(&format!("{}.{}", of.instance, of.name)),
            };
            let mut file = format!("drawings/{stem}.svg");
            for n in 2.. {
                if taken.insert(file.clone()) {
                    break;
                }
                file = format!("drawings/{stem}-{n}.svg");
            }
            file
        };
        self.documents().drawings.iter().map(file).collect()
    }

    fn stated_drawings(&self) -> Vec<DrawingInfo> {
        let files = self.stated_files().into_iter();
        let info = |(file, of): (String, &zap_model::DocDrawing)| {
            let (width, height) = self.drawing(&file).map_or((Nm::ZERO, Nm::ZERO), |d| d.size);
            DrawingInfo {
                name: of.name.clone(),
                instance: of.instance.to_string(),
                file,
                width_mm: mm(width),
                height_mm: mm(height),
            }
        };
        files.zip(&self.documents().drawings).map(info).collect()
    }

    fn stated_sections(&self) -> Vec<SectionInfo<'_>> {
        let sections = self.documents().sections.iter();
        sections
            .map(|s| SectionInfo {
                instance: s.instance.to_string(),
                heading: &s.heading,
                body: &s.body,
            })
            .collect()
    }
    fn has_quote(&self) -> bool {
        self.build.supplier().is_ok_and(|s| s.is_some())
    }

    fn make(&self, name: &str, entry: &Entry) -> Result<Vec<u8>, DocError> {
        match entry {
            Entry::Manifest => json(&self.manifest()),
            Entry::Query(name) => json(&self.answer(name)?),
            Entry::Findings => json(&self.answer("findings")?),
            Entry::BomCsv => {
                let lines = self.build.bom(&DisplayOptions::default());
                Ok(zap_io::gerber::bom::write_csv(&lines).into_bytes())
            }
            Entry::Designators => json(&self.designators()),
            Entry::Quote => json(&self.quote()?),
            Entry::Spans => {
                let drawings = self
                    .entries()
                    .iter()
                    .filter_map(|(name, entry)| matches!(entry, Entry::Drawing(_)).then_some(name.as_str()));
                let drawn: BTreeMap<&str, Arc<Drawing>> = drawings
                    .filter_map(|name| Some((name, self.drawing(name)?)))
                    .collect();
                let marks: BTreeMap<&str, &[draw::Mark]> =
                    drawn.iter().map(|(name, d)| (*name, &d.marks[..])).collect();
                // Thousands of marks: one line each would be larger than the drawings.
                serde_json::to_vec(&marks).map_err(|e| DocError::json(e))
            }
            Entry::Anchors => {
                let drawn: Vec<(String, Arc<Drawing>)> = (self.sheets().into_iter())
                    .filter_map(|(file, ..)| Some((file.clone(), self.drawing(&file)?)))
                    .collect();
                let anchors: BTreeMap<&str, _> = (drawn.iter())
                    .map(|(name, d)| (name.as_str(), &d.anchors))
                    .collect();
                serde_json::to_vec(&anchors).map_err(|e| DocError::json(e))
            }
            Entry::Drawing(_) => {
                let drawing = self.drawing(name).map(|d| d.svg.clone());
                Ok(drawing.unwrap_or_default().into_bytes())
            }
            Entry::Picture(azimuth, elevation) => self.picture(*azimuth, *elevation),
        }
    }

    fn answer(&self, name: &str) -> Result<QueryResult, DocError> {
        let query = Query::read(name, &Args::default())
            .map_err(|e| DocError::query(e.code().to_owned(), e.message().to_owned()))?;
        zap_session::editor::query::answer(&self.build, &query, None)
            .map_err(|no| DocError::query(no.code.to_owned(), no.message))
    }

    /// What the instance at `path` is called; for the root the title of the design.
    fn title(&self, path: &str) -> Titles {
        let label = |language: &str| {
            let query = Query::Inspect {
                path: path.to_owned(),
                language: Some(language.to_owned()),
            };
            match zap_session::editor::query::answer(&self.build, &query, None) {
                Ok(QueryResult::Inspect(found)) => found.label,
                _ => None,
            }
        };
        let en = label("en").unwrap_or_default();
        Titles {
            zh: label("zh").unwrap_or_else(|| en.clone()),
            en,
        }
    }

    fn manifest(&self) -> Manifest<'_> {
        let schematics = self.sheets().into_iter().map(|(file, path, module, instances)| {
            let size = self.drawing(&file).map_or((Nm::ZERO, Nm::ZERO), |d| d.size);
            SheetInfo {
                title: self.title(&path.to_string()),
                module,
                file,
                instances: instances.iter().map(ToString::to_string).collect(),
                width_mm: mm(size.0),
                height_mm: mm(size.1),
            }
        });
        Manifest {
            format: FORMAT,
            project: self.build.name(),
            title: self.title(""),
            context: &self.context,
            date: self.date.map(|d| d.to_string()),
            queries: queries().map(|name| (name, format!("{name}.json"))).collect(),
            findings: FINDINGS,
            designators: DESIGNATORS,
            quote: self.has_quote().then_some(QUOTE),
            spans: SPANS,
            anchors: ANCHORS,
            schematics: schematics.collect(),
            board: self.has_board().then(|| self.board_info()),
            drawings: self.stated_drawings(),
            sections: self.stated_sections(),
        }
    }

    fn board_info(&self) -> BoardInfo {
        let (width, height) = draw::outline_size(&self.build);
        let stackup = &self.build.layout().board.stackup;
        let stack = stackup.layers().iter().map(|layer| StackInfo {
            name: layer.name.clone(),
            kind: layer.kind.name(),
            material: layer.material.clone(),
            thickness_mm: mm(layer.thickness),
        });
        let to_scale = [OUTLINE, DRILL, ASSEMBLY_TOP, ASSEMBLY_BOTTOM].into_iter();
        let sizes = to_scale.filter_map(|file| {
            let (width, height) = self.drawing(file)?.size;
            Some((file, (mm(width), mm(height))))
        });
        let tools = draw::tools(&self.build).into_iter().enumerate();
        let drills = tools.map(|(index, (tool, count))| DrillInfo {
            symbol: drill_file(index),
            width_mm: mm(tool.size.0),
            length_mm: mm(tool.size.1),
            plated: !tool.unplated,
            count,
        });
        let views = VIEWS.iter().filter(|_| picture::is_available());
        BoardInfo {
            width_mm: mm(width),
            height_mm: mm(height),
            thickness_mm: mm(stackup.thickness()),
            top: TOP,
            bottom: BOTTOM,
            assembly_top: ASSEMBLY_TOP,
            assembly_bottom: ASSEMBLY_BOTTOM,
            outline: OUTLINE,
            drill: DRILL,
            drills: drills.collect(),
            fab: self.build.target().map(|t| t.name.to_string()),
            sizes: sizes.collect(),
            layers: self.board_layers().into_iter().map(|(_, info)| info).collect(),
            stackup: stack.collect(),
            views: views.map(|(view, ..)| (*view, view_file(view))).collect(),
        }
    }

    fn designators(&self) -> Vec<DesignatorInfo> {
        let design = &self.build.elaborated().design;
        let references = self.build.designators().references();
        references
            .map(|r| DesignatorInfo {
                path: r.path.to_string(),
                board: r.board.map(|b| b.path.to_string()),
                print: r.print.to_owned(),
                assembly: r.assembly.to_owned(),
                component: design
                    .instance(r.path)
                    .map_or_else(String::new, |i| i.type_name().to_owned()),
                fitted: design.is_fitted(r.path),
            })
            .collect()
    }

    /// What the chosen parts cost for the number of boards they were chosen for.
    fn quote(&self) -> Result<Quote, DocError> {
        let supplier = self
            .build
            .supplier()
            .map_err(|d| DocError::query(d.code.as_str().to_owned(), d.message))?;
        let Some(supplier) = supplier else {
            return Ok(Quote {
                boards: 0,
                lines: Vec::new(),
            });
        };
        let boards = supplier.lock.boards;
        let lines = priced(&supplier.lock, &supplier.supply, boards).into_iter();
        Ok(Quote {
            boards,
            lines: lines
                .map(|line| QuoteLine {
                    manufacturer: line.manufacturer,
                    mpn: line.mpn,
                    distributor: line.distributor,
                    sku: line.sku,
                    currency: line.currency,
                    references: line.references,
                    needed: line.needed,
                    on_hand: line.on_hand,
                    ordered: line.ordered,
                    unit_price: line.unit_price.map(|p| p.to_string()),
                    extended_price: line.extended_price.map(|p| p.to_string()),
                })
                .collect(),
        })
    }

    fn picture(&self, azimuth: Angle, elevation: Angle) -> Result<Vec<u8>, DocError> {
        let mut scene = self.board().scene.clone();
        for layer in scene.layers.values_mut() {
            if matches!(
                layer.role,
                LayerRole::Courtyard | LayerRole::Fab | LayerRole::Assembly | LayerRole::Outline
            ) {
                layer.visible = false;
            }
        }
        let (lo, hi) = scene.bounds_2d().unwrap_or_default();
        let mut camera = Camera::overview(lo, hi, PICTURE.0, PICTURE.1, true);
        if let Camera::Orbit(orbit) = &mut camera {
            orbit.azimuth = azimuth;
            orbit.elevation = elevation;
        }
        picture::png(&scene, &camera, PICTURE)
    }
}

fn view_file(view: &str) -> String {
    format!("board/3d-{view}.png")
}

fn drill_file(index: usize) -> String {
    format!("board/drills/{}.svg", index + 1)
}
/// The queries whose answers are files: those about the design that need no argument.
fn queries() -> impl Iterator<Item = &'static str> {
    let open = QUERIES
        .iter()
        .filter(|q| q.about == About::Design && !q.args.iter().any(|a| a.required));
    open.map(|q| q.name)
}

/// The data sets of a project: that of what is built, and of its other contexts when a document asks for them.
#[derive(Debug)]
pub struct Sets {
    own: Arc<DataSet>,
    others: Mutex<BTreeMap<String, Option<Arc<DataSet>>>>,
}

impl Sets {
    pub fn new(build: Arc<Build>, date: Option<Date>) -> Sets {
        Sets {
            own: Arc::new(DataSet::new(build, date)),
            others: Mutex::default(),
        }
    }

    pub fn own(&self) -> &Arc<DataSet> {
        &self.own
    }

    /// Whether these are the data of `build`.
    pub fn is_of(&self, build: &Arc<Build>, date: Option<Date>) -> bool {
        Arc::ptr_eq(&self.own.build, build) && self.own.date == date
    }

    /// The data of `context`; `None` when the project has no such context or it does not elaborate.
    pub fn of(&self, context: &str) -> Option<Arc<DataSet>> {
        if context == self.own.context {
            return Some(Arc::clone(&self.own));
        }
        let mut others = self.others.lock().unwrap_or_else(PoisonError::into_inner);
        let made = others.entry(context.to_owned()).or_insert_with(|| {
            let base = &self.own.build;
            if !base.context_names().iter().any(|name| name == context) {
                return None;
            }
            let options = BuildOptions {
                context: Some(context.to_owned()),
                module: None,
                solve: Default::default(),
                ..base.options().clone()
            };
            let build = Build::new(base.files().clone(), base.root(), options);
            build
                .elaborated()
                .elaborated
                .then(|| Arc::new(DataSet::new(Arc::new(build), self.own.date)))
        });
        made.clone()
    }
}
