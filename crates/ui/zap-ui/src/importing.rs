//! The dialog of `design.import_drawing`: a DXF or SVG file of the project or from elsewhere, the part of it, its size and
//! what it becomes, with a preview of what the server reads in it. A picture (PNG, JPEG) has settings how it is traced
//! instead of parts; the preview follows them. It writes the statement the command writes.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, AppContext as _, Bounds, Context, Entity, EventEmitter, ExternalPaths, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window, canvas, div, point,
    prelude::FluentBuilder as _, px,
};
use zap_client::drawing::{PITCH, SMALLEST, copy_path, drawing_query};
use zap_protocol::drawing::is_picture;
use zap_protocol::registry::Args;
use zap_protocol::{CommandId, DrawingInfo, QueryResult, Reply, RequestId};

use crate::editing::{CONTEXT, ConfirmDialog};
use crate::i18n::Text;
use crate::kit::{
    Announce, Button, CheckState, Checkbox, Dialog, IconName, InputEvent, Label, LabelSize, Range, Select,
    SelectEvent, SelectOption, SeverityBadge, Slider, SliderEvent, TextInput, announced, color, px16, theme,
};
use crate::model::command_error;
use crate::session::{Session, SessionEvent};
use crate::theme::{Rgba, Severity};

pub use zap_protocol::drawing::MAX_FILE;

/// How many remarks on the file the dialog lists.
const NOTES: usize = 3;

/// Whether `path` names a file the dialog reads.
pub fn is_drawing(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".dxf") || lower.ends_with(".svg") || is_picture(path)
}

/// Whether `path` names a board from mechanical design (IDX, or the board file of IDF).
pub fn is_board(path: &str) -> bool {
    let path = path.to_lowercase();
    path.ends_with(".idx") || path.ends_with(".emn")
}
/// What the dialog asks its owner for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportEvent {
    /// Let the person choose a file; it comes back through [`ImportDialog::take`].
    PickFile,
    /// Files of the desktop were dropped on the dialog.
    Dropped(Vec<PathBuf>),
    /// The statement is in the source; `on_board` unless it went into a symbol.
    Imported {
        on_board: bool,
    },
    Close,
}

/// Where the drawing is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    /// A document of the project.
    Project(String),
    /// A file from elsewhere, copied into the project by the import.
    Outside { name: String, data: Rc<Vec<u8>> },
}

impl Source {
    fn label(&self) -> String {
        match self {
            Source::Project(path) => path.clone(),
            Source::Outside { name, .. } => t!("import-copied", name = name).to_string(),
        }
    }

    fn name(&self) -> &str {
        let (Source::Project(name) | Source::Outside { name, .. }) = self;
        name
    }

    /// Whether it is painted, as a logo is, and no mechanical drawing.
    fn is_graphic(&self) -> bool {
        self.name().to_lowercase().ends_with(".svg") || is_picture(self.name())
    }
}

/// The part of the file that is imported.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    All,
    Layer(String),
    Block(String),
}

/// What the import waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sending {
    No,
    /// The file goes into the project under this path.
    File(RequestId, String),
    Statement(RequestId),
}

/// The value of a choice as the command takes it, and what the dialog calls it.
type Choice = (&'static str, Text);

const TARGETS: [Choice; 4] = [
    ("outline", Text::of("layer-outline")),
    ("silkscreen", Text::of("layer-silk")),
    ("copper", Text::of("layer-copper")),
    ("symbol", Text::of("import-as-symbol")),
];
const SIDES: [Choice; 2] = [
    ("top", Text::of("import-top")),
    ("bottom", Text::of("import-bottom")),
];
const DRAWS: [Choice; 3] = [
    ("painted", Text::of("import-draw-painted")),
    ("closed", Text::of("import-draw-closed")),
    ("lines", Text::of("import-draw-lines")),
];
const TRACES: [Choice; 3] = [
    ("outline", Text::of("import-trace-outline")),
    ("centerline", Text::of("import-trace-centerline")),
    ("halftone", Text::of("import-trace-halftone")),
];
/// How wide a picture is before somebody says it, and how bright its darkest ground, in percent.
const PICTURE_WIDTH: &str = "10mm";
const THRESHOLD: f64 = 50.0;
const SIZES: [Choice; 3] = [
    ("", Text::of("import-size-own")),
    ("unit", Text::of("import-size-unit")),
    ("fit", Text::of("import-size-fit")),
];

fn choices(of: &[Choice]) -> Vec<SelectOption> {
    of.iter()
        .map(|(value, label)| SelectOption::new(*value, label.shown()))
        .collect()
}

/// The parts of a drawing one may import, and how the dialog calls them.
fn parts_of(info: Option<&DrawingInfo>) -> (Vec<Part>, Vec<SelectOption>) {
    let mut parts = vec![Part::All];
    let mut options = vec![SelectOption::new("", t!("import-all"))];
    let Some(info) = info else {
        return (parts, options);
    };
    for layer in &info.layers {
        let name = layer.label.as_ref().unwrap_or(&layer.name);
        let label = match (info.format.as_str(), layer.group) {
            ("dxf", _) => t!("import-layer", name = name),
            (_, true) => t!("import-group", name = name),
            _ => t!("import-object", name = name),
        };
        let label = if layer.shown {
            label
        } else {
            t!("import-hidden", part = label)
        };
        options.push(SelectOption::new(layer.name.clone(), label));
        parts.push(Part::Layer(layer.name.clone()));
    }
    for block in &info.blocks {
        options.push(SelectOption::new(block.clone(), t!("import-block", name = block)));
        parts.push(Part::Block(block.clone()));
    }
    (parts, options)
}
/// The value `select` shows, among the `of` it was made with.
fn chosen(select: &Entity<Select>, of: &[Choice], cx: &App) -> &'static str {
    let index = select.read(cx).selected().unwrap_or(0);
    of.get(index).map_or("", |(value, _)| value)
}

/// How a picture is traced.
struct Tracing {
    width: Entity<TextInput>,
    trace: Entity<Select>,
    threshold: Entity<Slider>,
    invert: bool,
    tolerance: Entity<TextInput>,
    min_area: Entity<TextInput>,
    pitch: Entity<TextInput>,
    smallest: Entity<TextInput>,
    angle: Entity<TextInput>,
}

/// "Import drawing".
pub struct ImportDialog {
    session: Entity<Session>,
    focus: FocusHandle,
    sources: Vec<Source>,
    file: Entity<Select>,
    parts: Vec<Part>,
    part: Entity<Select>,
    size: Entity<Select>,
    /// The unit or the box, as `size` says.
    length: Entity<TextInput>,
    tracing: Tracing,
    target: Entity<Select>,
    side: Entity<Select>,
    draw: Entity<Select>,
    at: Entity<TextInput>,
    width: Entity<TextInput>,
    net: Entity<TextInput>,
    symbol: Entity<TextInput>,
    info: Option<Box<DrawingInfo>>,
    asked: Option<RequestId>,
    /// The form changed since `asked`: a slider moves faster than a picture is traced.
    is_stale: bool,
    error: Option<SharedString>,
    sending: Sending,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ImportEvent> for ImportDialog {}

impl ImportDialog {
    /// Starts with the first drawing of the project.
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> ImportDialog {
        let select = |options, label: Text, cx: &mut Context<Self>| {
            cx.new(|cx| Select::new(options, Some(0), cx).label(label))
        };
        let file = cx.new(|cx| {
            Select::new(Vec::new(), None, cx)
                .label(Text::of("import-file"))
                .placeholder(Text::of("import-none"))
        });
        let part = select(parts_of(None).1, Text::of("import-part-of"), cx);
        let size = select(choices(&SIZES), Text::of("import-size"), cx);
        let target = select(choices(&TARGETS), Text::of("import-as"), cx);
        let side = select(choices(&SIDES), Text::of("import-side"), cx);
        let draw = select(choices(&DRAWS), Text::of("import-draw"), cx);
        let trace = select(choices(&TRACES), Text::of("import-trace"), cx);
        let threshold = cx.new(|cx| {
            Slider::new(THRESHOLD, Range::new(1.0, 99.0, 1.0), cx)
                .name(Text::of("import-threshold"))
                .decimals(0)
        });
        let mut input = |label: Text, hint: Text| {
            cx.new(|cx| {
                TextInput::new(window, cx)
                    .placeholder(hint, window, cx)
                    .label(label, cx)
            })
        };
        let length = input(Text::of("import-length"), Text::of("import-length-hint"));
        let at = input(Text::of("import-at"), "0mm 0mm".into());
        let width = input(Text::of("import-width"), Text::of("import-width-hint"));
        let net = input(Text::of("import-net"), Text::of("import-net-hint"));
        let symbol = input(Text::of("import-symbol"), Text::of("import-symbol-hint"));
        let tracing = Tracing {
            width: input(Text::of("import-picture-width"), "15mm".into()),
            trace,
            threshold,
            invert: false,
            tolerance: input(Text::of("import-tolerance"), Text::of("import-tolerance-hint")),
            min_area: input(Text::of("import-min-area"), Text::of("import-min-area-hint")),
            pitch: input(Text::of("import-pitch"), PITCH.into()),
            smallest: input(Text::of("import-smallest"), SMALLEST.into()),
            angle: input(Text::of("import-angle"), "45".into()),
        };
        tracing
            .width
            .update(cx, |w, cx| w.set_text(PICTURE_WIDTH, window, cx));
        let mut subscriptions = vec![
            cx.subscribe(&file, |this, _, _: &SelectEvent, cx| this.file_changed(cx)),
            cx.subscribe(&session, Self::session_event),
        ];
        for choice in [&part, &size, &tracing.trace] {
            subscriptions.push(cx.subscribe(choice, |this, _, _: &SelectEvent, cx| this.ask(cx)));
        }
        subscriptions.push(cx.subscribe(&tracing.threshold, |this, _, _: &SliderEvent, cx| this.ask(cx)));
        let Tracing {
            width: across,
            tolerance,
            min_area,
            pitch,
            smallest,
            angle,
            ..
        } = &tracing;
        for field in [across, tolerance, min_area, pitch, smallest, angle] {
            subscriptions.push(cx.subscribe(field, |this, _, event: &InputEvent, cx| {
                if *event == InputEvent::Changed {
                    this.ask(cx);
                }
            }));
        }
        for choice in [&target, &side, &draw] {
            subscriptions.push(cx.subscribe(choice, |_, _, _: &SelectEvent, cx| cx.notify()));
        }
        for field in [&length, &at, &width, &net, &symbol] {
            subscriptions.push(cx.subscribe(field, |this, field, event: &InputEvent, cx| {
                if *event == InputEvent::Changed {
                    if field == this.length {
                        this.ask(cx);
                    }
                    cx.notify();
                }
            }));
        }
        file.read(cx).focus_handle(cx).focus(window, cx);
        let mut dialog = ImportDialog {
            session,
            focus: cx.focus_handle(),
            sources: Vec::new(),
            file,
            parts: vec![Part::All],
            part,
            size,
            length,
            tracing,
            target,
            side,
            draw,
            at,
            width,
            net,
            symbol,
            info: None,
            asked: None,
            is_stale: false,
            error: None,
            sending: Sending::No,
            _subscriptions: subscriptions,
        };
        dialog.list(None, cx);
        dialog.file_changed(cx);
        dialog
    }

    /// Takes a file from elsewhere and shows it.
    pub fn take(&mut self, name: &str, data: Vec<u8>, cx: &mut Context<Self>) {
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if !is_drawing(name) {
            return self.fail(t!("import-no-drawing", name = name), cx);
        }
        if data.len() > MAX_FILE {
            let most = MAX_FILE >> 20;
            let message = t!("import-too-large", name = name, most = most);
            return self.fail(message, cx);
        }
        let source = Source::Outside {
            name: name.to_owned(),
            data: Rc::new(data),
        };
        self.sources.retain(|s| matches!(s, Source::Project(_)));
        self.list(Some(source), cx);
        self.file_changed(cx);
    }

    /// Takes a drawing of the project.
    pub fn choose(&mut self, path: &str, cx: &mut Context<Self>) {
        self.list(Some(Source::Project(path.to_owned())), cx);
        self.file_changed(cx);
    }
    /// Says why something did not work.
    pub fn fail(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error = Some(message.into());
        cx.notify();
    }

    /// Offers the drawings of the project and the file from elsewhere, with `chosen` taken.
    fn list(&mut self, chosen: Option<Source>, cx: &mut Context<Self>) {
        let outside = self.sources.iter().find(|s| matches!(s, Source::Outside { .. }));
        let documents = &self.session.read(cx).client().replica().documents;
        let drawings = documents.keys().filter(|p| is_drawing(p));
        let mut sources: Vec<Source> = drawings.cloned().map(Source::Project).collect();
        // A project has more pictures that are only looked at.
        sources.sort_by_key(|s| is_picture(s.name()));
        sources.extend(outside.cloned());
        if let Some(chosen) = &chosen
            && !sources.contains(chosen)
        {
            // Just added: the list of the server follows.
            sources.push(chosen.clone());
        }
        let selected = match &chosen {
            Some(chosen) => sources.iter().position(|s| s == chosen),
            None => (!sources.is_empty()).then_some(0),
        };
        let options = sources.iter().map(|s| s.label().into()).collect();
        self.sources = sources;
        self.file.update(cx, |f, cx| f.set_options(options, selected, cx));
        cx.notify();
    }

    fn source<'a>(&'a self, cx: &App) -> Option<&'a Source> {
        self.sources.get(self.file.read(cx).selected()?)
    }

    fn target(&self, cx: &App) -> &'static str {
        chosen(&self.target, &TARGETS, cx)
    }

    fn draw(&self, cx: &App) -> &'static str {
        chosen(&self.draw, &DRAWS, cx)
    }

    /// Another file: its parts are others, and what it likely becomes too.
    fn file_changed(&mut self, cx: &mut Context<Self>) {
        let Some(graphic) = self.source(cx).map(Source::is_graphic) else {
            return;
        };
        self.info = None;
        self.asked = None;
        let (parts, options) = parts_of(None);
        self.parts = parts;
        self.part.update(cx, |p, cx| p.set_options(options, Some(0), cx));
        // A mechanical drawing is mostly the board, a graphic a logo.
        self.target
            .update(cx, |t, cx| t.set_selected(Some(usize::from(graphic)), cx));
        self.draw
            .update(cx, |d, cx| d.set_selected(Some(if graphic { 0 } else { 2 }), cx));
        self.ask(cx);
    }

    fn is_picture(&self, cx: &App) -> bool {
        self.source(cx).is_some_and(|s| is_picture(s.name()))
    }

    fn is_halftone(&self, cx: &App) -> bool {
        chosen(&self.tracing.trace, &TRACES, cx) == "halftone"
    }

    /// The path the drawing has in the project once it is imported.
    fn path(&self, cx: &App) -> Option<String> {
        match self.source(cx)? {
            Source::Project(path) => Some(path.clone()),
            Source::Outside { name, .. } => {
                let path = copy_path(name);
                let documents = &self.session.read(cx).client().replica().documents;
                let (stem, ending) = path.rsplit_once('.').unwrap_or((&path, ""));
                let numbered = (2u32..).map(|n| format!("{stem}-{n}.{ending}"));
                std::iter::once(path.clone())
                    .chain(numbered)
                    .find(|p| !documents.contains_key(p))
            }
        }
    }

    /// The arguments of the command as the form states them.
    fn args(&self, cx: &App) -> Option<Args> {
        let mut args = Args::new();
        let mut put = |name: &str, value: &str| {
            if !value.trim().is_empty() {
                args.insert(name.to_owned(), value.trim().into());
            }
        };
        put("path", &self.path(cx)?);
        let target = self.target(cx);
        put("as", target);
        if self.is_picture(cx) {
            let how = &self.tracing;
            put("picture_width", &how.width.read(cx).text(cx));
            put("trace", chosen(&how.trace, &TRACES, cx));
            if self.is_halftone(cx) {
                put("pitch", &how.pitch.read(cx).text(cx));
                put("smallest", &how.smallest.read(cx).text(cx));
                put("angle", &how.angle.read(cx).text(cx));
            } else {
                let threshold = how.threshold.read(cx).value();
                if (threshold - THRESHOLD).abs() >= 0.5 {
                    put("threshold", &format!("{threshold:.0}"));
                }
                put("tolerance", &how.tolerance.read(cx).text(cx));
                put("min_area", &how.min_area.read(cx).text(cx));
            }
        } else {
            match self.part.read(cx).selected().and_then(|i| self.parts.get(i)) {
                Some(Part::Layer(name)) => put("layer", name),
                Some(Part::Block(name)) => put("block", name),
                Some(Part::All) | None => {}
            }
            let size = chosen(&self.size, &SIZES, cx);
            if !size.is_empty() {
                put(size, &self.length.read(cx).text(cx));
            }
        }
        put("at", &self.at.read(cx).text(cx));
        if matches!(target, "silkscreen" | "copper") {
            put("side", chosen(&self.side, &SIDES, cx));
            put("draw", self.draw(cx));
        }
        if self.has_width(cx) {
            put("width", &self.width.read(cx).text(cx));
        }
        if self.has_net(cx) {
            put("net", &self.net.read(cx).text(cx));
        }
        if target == "symbol" {
            put("in", &self.symbol.read(cx).text(cx));
        }
        if self.is_picture(cx) && self.tracing.invert {
            args.insert("invert".to_owned(), true.into());
        }
        Some(args)
    }

    /// Whether lines are drawn, with a width.
    fn has_width(&self, cx: &App) -> bool {
        match self.target(cx) {
            "outline" => false,
            "symbol" => true,
            _ => self.draw(cx) == "lines",
        }
    }

    /// Whether it is an area of copper, which a net may own.
    fn has_net(&self, cx: &App) -> bool {
        self.target(cx) == "copper" && self.draw(cx) != "lines"
    }

    /// Asks the server what the picked part looks like.
    fn ask(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        if self.asked.is_some() && self.is_picture(cx) {
            self.is_stale = true;
            return cx.notify();
        }
        self.asked = None;
        self.is_stale = false;
        let Some(args) = self.args(cx) else { return };
        let data = match self.source(cx) {
            Some(Source::Outside { data, .. }) => Some(data.to_vec()),
            _ => None,
        };
        match drawing_query(&args, data) {
            Ok(query) => self.asked = self.session.update(cx, |s, cx| s.query(query, cx)),
            Err(error) => self.error = Some(command_error(&error)),
        }
        cx.notify();
    }

    fn session_event(&mut self, _: Entity<Session>, event: &SessionEvent, cx: &mut Context<Self>) {
        match event {
            SessionEvent::Answered { id, answer } if Some(*id) == self.asked => {
                self.asked = None;
                if let QueryResult::Drawing(info) = &answer.result {
                    self.show(info.clone(), cx);
                }
                if self.is_stale {
                    self.ask(cx);
                }
            }
            SessionEvent::Replied { id, reply } => self.replied(*id, reply, cx),
            SessionEvent::Documents => {
                let chosen = self.source(cx).cloned();
                let is_first = chosen.is_none();
                self.list(chosen, cx);
                if is_first {
                    self.file_changed(cx);
                }
            }
            SessionEvent::Language => self.relabel(cx),
            SessionEvent::Closed => {
                self.sending = Sending::No;
                cx.notify();
            }
            _ => {}
        }
    }

    /// The choices keep their texts, so another language needs them made again.
    fn relabel(&mut self, cx: &mut Context<Self>) {
        let parts = parts_of(self.info.as_deref()).1;
        for (select, options) in [
            (&self.size, choices(&SIZES)),
            (&self.target, choices(&TARGETS)),
            (&self.side, choices(&SIDES)),
            (&self.draw, choices(&DRAWS)),
            (&self.tracing.trace, choices(&TRACES)),
            (&self.part, parts),
        ] {
            select.update(cx, |s, cx| s.set_options(options, s.selected(), cx));
        }
        self.list(self.source(cx).cloned(), cx);
    }
    fn show(&mut self, info: Box<DrawingInfo>, cx: &mut Context<Self>) {
        let picked = self
            .part
            .read(cx)
            .selected()
            .and_then(|i| self.parts.get(i))
            .cloned();
        let (parts, options) = parts_of(Some(&info));
        let selected = picked
            .and_then(|p| parts.iter().position(|q| *q == p))
            .unwrap_or(0);
        self.parts = parts;
        self.part
            .update(cx, |p, cx| p.set_options(options, Some(selected), cx));
        self.info = Some(info);
        cx.notify();
    }

    fn replied(&mut self, id: RequestId, reply: &Reply, cx: &mut Context<Self>) {
        let failure = match reply {
            Reply::Failed {
                message, findings, ..
            } => {
                let more = findings.first().map(|f| format!(": {}", f.message));
                Some(format!("{message}{}", more.unwrap_or_default()))
            }
            Reply::Done { .. } | Reply::Proposed { .. } => None,
        };
        if self.asked == Some(id) {
            self.asked = None;
            self.info = None;
            if self.is_stale {
                return self.ask(cx);
            }
            if let Some(message) = failure {
                self.fail(crate::i18n::said(&message), cx);
            }
            return;
        }
        match self.sending.clone() {
            Sending::File(sent, path) if sent == id => {
                self.sending = Sending::No;
                match failure {
                    Some(message) => self.fail(message, cx),
                    None => {
                        // It is a document now: whatever becomes of the statement, the file is not copied twice.
                        self.sources.retain(|s| matches!(s, Source::Project(_)));
                        self.list(Some(Source::Project(path)), cx);
                        self.write(cx);
                    }
                }
            }
            Sending::Statement(sent) if sent == id => {
                self.sending = Sending::No;
                match failure {
                    Some(message) => self.fail(message, cx),
                    None => cx.emit(ImportEvent::Imported {
                        on_board: self.target(cx) != "symbol",
                    }),
                }
            }
            _ => {}
        }
    }

    /// Why the form cannot be imported as it is.
    fn hindrance(&self, cx: &App) -> Option<SharedString> {
        let info = self.info.as_ref()?;
        let area = match (self.target(cx), self.draw(cx)) {
            ("symbol", _) => {
                let symbol = self.symbol.read(cx).text(cx);
                let is_missing = symbol.trim().is_empty();
                return is_missing.then(|| t!("import-name-symbol"));
            }
            ("outline", _) | (_, "closed") => &info.not_closed,
            (_, "painted") => &info.not_painted,
            _ => &None,
        };
        area.clone().map(SharedString::from)
    }

    /// The statement the import writes, or what is wrong with the form.
    fn statement(&self, cx: &App) -> Option<Result<String, SharedString>> {
        let args = self.args(cx)?;
        let statement = self.session.read(cx).client().drawing_statement(&args);
        Some(statement.map_err(|e| command_error(&e)))
    }

    fn is_ready(&self, cx: &App) -> bool {
        self.sending == Sending::No
            && self.asked.is_none()
            && self.info.is_some()
            && self.hindrance(cx).is_none()
            && matches!(self.statement(cx), Some(Ok(_)))
    }

    /// Copies the file into the project if it is not there, then writes the statement.
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        self.error = None;
        let (Some(path), Some(source)) = (self.path(cx), self.source(cx).cloned()) else {
            return;
        };
        match source {
            Source::Project(_) => self.write(cx),
            Source::Outside { data, .. } => {
                let sent = self
                    .session
                    .update(cx, |s, cx| s.add_file(&path, data.to_vec(), cx));
                match sent {
                    Some(id) => self.sending = Sending::File(id, path),
                    None => self.fail(t!("import-file-unsent"), cx),
                }
            }
        }
        cx.notify();
    }

    fn write(&mut self, cx: &mut Context<Self>) {
        let Some(args) = self.args(cx) else { return };
        let sent = self
            .session
            .update(cx, |s, cx| s.perform(CommandId::ImportDrawing, &args, cx));
        match sent {
            Some(id) => self.sending = Sending::Statement(id),
            None => {
                // The session logs why.
                let why = self.session.read(cx).log().last().map(|line| line.text.clone());
                self.fail(why.unwrap_or_else(|| t!("import-unsent")), cx);
            }
        }
    }

    fn preview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let areas = matches!(self.target(cx), "silkscreen" | "copper") && self.draw(cx) == "painted";
        let (ink, info) = (t.colors.text, self.info.clone());
        let name = match &self.info {
            Some(info) => t!("import-preview", size = size_of(info)),
            None => t!("import-preview-none"),
        };
        div()
            .id("import-preview")
            .role(gpui::Role::Image)
            .aria_label(name)
            .w_full()
            .h(px(240.))
            .rounded(px16(t.radii.md))
            .bg(color(t.colors.sunken))
            .border_1()
            .border_color(color(t.colors.border))
            .on_drop(cx.listener(|_, paths: &ExternalPaths, _, cx| {
                cx.emit(ImportEvent::Dropped(paths.paths().to_vec()));
            }))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        if let Some(info) = &info {
                            paint(info, areas, ink, bounds, window);
                        }
                    },
                )
                .size_full(),
            )
    }

    /// Which part of a drawing, and its size.
    fn part_rows(&self, cx: &App) -> Vec<gpui::Div> {
        let size = chosen(&self.size, &SIZES, cx);
        let mut rows = vec![
            row(t!("import-part"), self.part.clone(), cx),
            row(t!("import-size"), self.size.clone(), cx),
        ];
        if !size.is_empty() {
            let name = if size == "fit" {
                t!("import-box")
            } else {
                t!("import-unit")
            };
            rows.push(row(name, self.length.clone(), cx));
        }
        rows
    }

    /// The width of a picture and how it is traced.
    fn tracing_rows(&self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let how = &self.tracing;
        let invert = Checkbox::new("import-invert", how.invert)
            .label(t!("import-invert"))
            .on_change(cx.listener(|this, state: &CheckState, _, cx| {
                this.tracing.invert = *state == CheckState::Checked;
                this.ask(cx);
            }));
        let mut rows = vec![
            row(t!("import-picture-width"), how.width.clone(), cx),
            row(t!("import-trace"), how.trace.clone(), cx),
        ];
        if self.is_halftone(cx) {
            rows.push(row(t!("import-pitch"), how.pitch.clone(), cx));
            rows.push(row(t!("import-smallest"), how.smallest.clone(), cx));
            rows.push(row(t!("import-angle"), how.angle.clone(), cx));
        } else {
            rows.push(row(t!("import-threshold"), how.threshold.clone(), cx));
            rows.push(row(t!("import-tolerance"), how.tolerance.clone(), cx));
            rows.push(row(t!("import-min-area"), how.min_area.clone(), cx));
        }
        rows.push(row("".into(), invert, cx));
        rows
    }

    /// What the file holds, as short lines.
    fn remarks(&self) -> Vec<SharedString> {
        let Some(info) = &self.info else {
            return Vec::new();
        };
        let size = size_of(info);
        let mut remarks = vec![match info.format.as_str() {
            "png" | "jpeg" => t!("import-extent-picture", size = size, unit = info.unit),
            _ => t!("import-extent", size = size, unit = info.unit),
        }];
        remarks.extend(info.unit_note.as_deref().map(crate::i18n::said));
        remarks.extend(info.notes.iter().take(NOTES).map(|note| crate::i18n::said(note)));
        if info.notes.len() > NOTES {
            remarks.push(t!("import-more", count = info.notes.len() - NOTES));
        }
        if info.cut {
            remarks.push(t!("import-cut"));
        }
        remarks
    }
}

/// A name and its control side by side.
fn row(name: SharedString, control: impl IntoElement, cx: &App) -> gpui::Div {
    let t = theme(cx);
    div()
        .flex()
        .items_center()
        .gap(px16(t.spacing.sm))
        .child(div().w(px(88.)).child(Label::new(name).size(LabelSize::Small)))
        .child(div().flex_1().min_w_0().child(control))
}

/// `12.5 × 6 mm`.
fn size_of(info: &DrawingInfo) -> String {
    let mm = |nm: i64| {
        let text = format!("{:.3}", nm as f64 / 1e6);
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    format!(
        "{} × {} mm",
        mm(info.max.0 - info.min.0),
        mm(info.max.1 - info.min.1)
    )
}

/// Draws the drawing as large as `bounds` allow, y up.
fn paint(info: &DrawingInfo, areas: bool, ink: Rgba, bounds: Bounds<Pixels>, window: &mut Window) {
    const MARGIN: f64 = 16.0;
    let width = f64::from(f32::from(bounds.size.width)) - 2.0 * MARGIN;
    let height = f64::from(f32::from(bounds.size.height)) - 2.0 * MARGIN;
    let extent = |from: i64, to: i64| ((to - from) as f64).max(1.0);
    let w = extent(info.min.0, info.max.0);
    let h = extent(info.min.1, info.max.1);
    let scale = (width / w).min(height / h);
    if scale <= 0.0 {
        return;
    }
    let left = MARGIN + (width - w * scale) / 2.0;
    let top = MARGIN + (height - h * scale) / 2.0;
    let at = |&(x, y): &(i64, i64)| -> Point<Pixels> {
        let (x, y) = ((x - info.min.0) as f64, (info.max.1 - y) as f64);
        bounds.origin + point(px((left + x * scale) as f32), px((top + y * scale) as f32))
    };
    let mut paths = Vec::new();
    if areas {
        for rings in &info.painted {
            let mut path = PathBuilder::fill();
            for ring in rings {
                path.add_polygon(&ring.iter().map(at).collect::<Vec<_>>(), true);
            }
            paths.push(path);
        }
    } else {
        for line in &info.lines {
            let mut path = PathBuilder::stroke(px(1.5));
            path.add_polygon(&line.points.iter().map(at).collect::<Vec<_>>(), line.closed);
            paths.push(path);
        }
    }
    for path in paths.into_iter().filter_map(|p| p.build().ok()) {
        window.paint_path(path, color(ink));
    }
}

impl Render for ImportDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let target = self.target(cx);
        let what = if self.is_picture(cx) {
            self.tracing_rows(cx)
        } else {
            self.part_rows(cx)
        };
        let row = |name: SharedString, control: gpui::AnyElement| row(name, control, cx);
        let form = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px16(t.spacing.sm))
            .children(what)
            .child(row(t!("import-as"), self.target.clone().into_any_element()))
            .when(matches!(target, "silkscreen" | "copper"), |d| {
                d.child(row(t!("import-side"), self.side.clone().into_any_element()))
                    .child(row(t!("import-draw"), self.draw.clone().into_any_element()))
            })
            .when(self.has_width(cx), |d| {
                d.child(row(t!("import-width"), self.width.clone().into_any_element()))
            })
            .when(self.has_net(cx), |d| {
                d.child(row(t!("import-net"), self.net.clone().into_any_element()))
            })
            .when(target == "symbol", |d| {
                d.child(row(t!("import-symbol"), self.symbol.clone().into_any_element()))
            })
            .child(row(t!("import-at"), self.at.clone().into_any_element()));

        let statement = self.statement(cx);
        let wrong = self.error.clone().or_else(|| match &statement {
            Some(Err(message)) => Some(message.clone()),
            _ => self.hindrance(cx),
        });
        let remarks = self.remarks().into_iter().enumerate().map(|(i, text)| {
            Label::new(text)
                .id(("import-remark", i))
                .size(LabelSize::Small)
                .muted()
        });
        let side = div()
            .w(px(340.))
            .flex()
            .flex_col()
            .gap(px16(t.spacing.sm))
            .child(self.preview(cx))
            .children(remarks);
        let file = div()
            .flex()
            .gap(px16(t.spacing.sm))
            .child(div().flex_1().min_w_0().child(self.file.clone()))
            .child(
                Button::new("import-file", t!("import-choose"))
                    .icon(IconName::FolderOpen)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ImportEvent::PickFile))),
            );
        let ready = self.is_ready(cx);
        let label = match self.sending {
            Sending::No => t!("import"),
            _ => t!("import-sending"),
        };
        let this = cx.entity().downgrade();
        let close = this.clone();
        let mut dialog = Dialog::new("import-drawing", t!("import-title"), &self.focus)
            .width(860.0)
            .description(t!("import-about"))
            .body(file)
            .body(div().flex().gap(px16(t.spacing.lg)).child(form).child(side));
        if let Some(Ok(text)) = statement {
            let text = Label::new(text)
                .id("import-statement")
                .size(LabelSize::Small)
                .muted();
            dialog = dialog.body(text);
        }
        if let Some(message) = wrong {
            dialog = dialog.body(
                announced("import-error", message.clone(), Announce::Politely)
                    .flex()
                    .items_center()
                    .gap(px16(t.spacing.sm))
                    .child(SeverityBadge::new(Severity::Error))
                    .child(div().flex_1().min_w_0().child(Label::new(message))),
            );
        }
        let dialog = dialog
            .button(
                Button::new("import-cancel", t!("cancel")).on_click(move |_, _, cx| {
                    let _ = close.update(cx, |_, cx| cx.emit(ImportEvent::Close));
                }),
            )
            .button(
                Button::new("import-ok", label)
                    .primary()
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
            )
            .on_close(move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(ImportEvent::Close));
            });
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &ConfirmDialog, _, cx| this.confirm(cx)))
            .child(dialog)
    }
}
