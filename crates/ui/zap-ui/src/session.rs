//! The client core as a GPUI entity: it owns the [`zap_client::Client`], applies what the server sends,
//! keeps the selection the panels share, and a log. Views observe it (redraw on any change) or subscribe
//! to its [`SessionEvent`]s (rebuild what changed).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use futures_util::StreamExt as _;
use gpui::{Context, EventEmitter, SharedString, Task};
use zap_base::diag::Report;
use zap_client::{Client, ConnectionError, Event};
use zap_protocol::op::Operation;
use zap_protocol::{
    Change, CommandId, FileChange, Hello, MergeChoice, MergeId, ProposalId, Reply, RequestId, Role,
    SessionInfo, Subscription, TextRange, TrustScope, ViewKey,
};

use crate::i18n::{Language, language};
use crate::link::{Inbox, Incoming, Link};
use crate::model::Selected;
use crate::model::current::CurrentMap;
use crate::model::findings::{TextFix, headed, text_fix};
use crate::model::fit::Fit;
use crate::model::inspector::Headlines;
use crate::model::latency::{EditClock, Sample};
use crate::model::probe;
use crate::model::waves::{self, Net, Plot};
use crate::theme::{Appearance, Rgba};

/// Where the connection stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Connection {
    Connecting,
    Joined,
    Closed(String),
}

/// The meshes and bodies of the board: only a window that shows 3D gets them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Solids {
    Unasked,
    Asked,
    Here,
}
/// What changed, for views that rebuild selectively.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    Joined,
    /// A snapshot replaced everything.
    Synced,
    /// A delta: which files changed text, whether findings or scenes changed.
    Changed {
        files: Vec<String>,
        findings: bool,
        scenes: bool,
        /// The edits of each file whose text was edited (not created or deleted), against its text before.
        edits: Vec<(String, Vec<zap_protocol::TextRange>)>,
        /// The change is our own text edit coming back (`Cause::Text` by this participant).
        own_text: bool,
    },
    Replied {
        id: RequestId,
        reply: Reply,
    },
    /// The answer to a query this session sent ([`Session::query`]).
    Answered {
        id: RequestId,
        answer: Box<zap_protocol::Answer>,
    },
    /// The text of a document this session asked for is in the replica ([`Session::open_document`]).
    Opened {
        path: String,
    },
    /// A document cannot be shown, and why.
    OpenFailed {
        path: String,
        message: String,
    },
    /// Which documents the project has changed.
    Documents,
    /// What Git says of the files changed (`Replica::vcs`).
    Vcs,
    /// The contexts or what the session builds changed.
    Contexts,
    /// The WebAssembly modules, or whether they may run.
    Modules,
    Participants,
    /// The open proposals changed.
    Proposals,
    Selection,
    /// Which nets are probed changed ([`Session::probes`]).
    Probes,
    /// The UI is in another language: what a view made of texts must be made again.
    Language,
    /// The headlines of the findings arrived ([`Session::headlines`]).
    Headlines,
    /// Technical names alone are shown, or the words beside them again ([`Session::technical_names`]).
    TechnicalNames,
    /// A line was added to the log.
    Logged,
    Closed,
    /// Another participant runs a command of the registry in this window.
    Commanded {
        by: String,
        command: String,
        args: zap_protocol::registry::Args,
    },
    /// Edits reached the screen (edit-to-screen samples, [`Session::samples`]).
    Measured(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct LogLine {
    pub level: Level,
    pub text: SharedString,
}

/// What the status bar says of the connection's other end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// The URL where agents attach to this editor.
    Agents(String),
    /// The host of the editor server.
    Server(String),
}

impl Endpoint {
    pub fn text(&self) -> SharedString {
        match self {
            Endpoint::Agents(url) => t!("status-agents", url = url),
            Endpoint::Server(host) => t!("status-server", host = host),
        }
    }
}
/// Where probe lines go.
type ProbeSink = std::rc::Rc<dyn Fn(&str)>;
/// The views every workspace subscribes to.
pub fn views() -> Vec<ViewKey> {
    ViewKey::first()
}

pub struct Session {
    client: Client<Link>,
    connection: Connection,
    /// Whether a snapshot arrived.
    synced: bool,
    solids: Solids,
    /// The sheet shown besides the root sheet (`""`: none).
    sheet: String,
    /// The view of the canvas used last.
    canvas: ViewKey,
    /// The fabrication files whose images are shown.
    images: BTreeSet<String>,
    /// The pictures of the comparison that is open ([`ViewKey::Diff`]).
    compared: Vec<ViewKey>,
    /// The image being subscribed to. One at a time: a subscription is refused as a whole, and this is then
    /// the one to blame.
    imaging: Option<(RequestId, String)>,
    /// Images to subscribe to after it.
    next_images: VecDeque<String>,
    /// Documents whose text was asked for.
    opening: BTreeMap<RequestId, String>,
    headlines: Headlines,
    /// The codes whose headlines were asked for in the current language: not every code has one, and those are not
    /// asked for again.
    headed: BTreeSet<String>,
    heading: Option<RequestId>,
    technical_names: bool,
    selected: Option<Selected>,
    /// What the window has in front, as the others are told: a view, or the file of a text.
    place: (Option<ViewKey>, Option<String>),
    /// The model tried on a part, shown on the 3D board.
    fit: Option<Fit>,
    /// Drop or density over the copper of the board.
    currents: Option<CurrentMap>,
    /// The nets whose voltages over time are wanted from the tests, in the order they were chosen.
    probes: Vec<String>,
    /// What the waveform viewers show.
    plot: Option<Rc<Plot>>,
    /// The nets with a curve or a probe; the place of one gives its color.
    drawn_nets: Vec<Net>,
    log: Vec<LogLine>,
    /// Shown in the status bar: where agents can attach (desktop), or the server (web).
    endpoint: Option<Endpoint>,
    clock: EditClock,
    epoch: web_time::Instant,
    /// Where probe lines go (`?probe=1`, `--probe`), for end-to-end tests.
    probe: Option<ProbeSink>,
    _receive: Task<()>,
}

impl EventEmitter<SessionEvent> for Session {}

const LOG_LIMIT: usize = 500;

impl Session {
    /// Joins the editor server behind `link` with `hello` (`Hello::new(name, Role::Writer)`) and subscribes
    /// to files, findings and [`views`]; `inbox` carries what the server sends.
    pub fn new(link: Link, mut inbox: Inbox, hello: Hello, cx: &mut Context<Self>) -> Session {
        let receive = cx.spawn(async move |this, cx| {
            while let Some(incoming) = inbox.next().await {
                let alive = this.update(cx, |session, cx| session.incoming(incoming, cx));
                if alive.is_err() {
                    break;
                }
            }
        });
        let mut session = Session {
            client: Client::new(link),
            connection: Connection::Connecting,
            synced: false,
            solids: Solids::Unasked,
            sheet: String::new(),
            canvas: ViewKey::Schematic { sheet: String::new() },
            images: BTreeSet::new(),
            compared: Vec::new(),
            imaging: None,
            next_images: VecDeque::new(),
            opening: BTreeMap::new(),
            headlines: Headlines::new(),
            headed: BTreeSet::new(),
            heading: None,
            technical_names: false,
            selected: None,
            place: (None, None),
            fit: None,
            currents: None,
            probes: Vec::new(),
            plot: None,
            drawn_nets: Vec::new(),
            log: Vec::new(),
            endpoint: None,
            clock: EditClock::default(),
            epoch: web_time::Instant::now(),
            probe: None,
            _receive: receive,
        };
        let hello = session.client.hello(hello);
        let subscribe = session.client.subscribe(Subscription::all(views()));
        if let Err(error) = hello.and(subscribe) {
            session.closed(error.to_string(), cx);
        }
        session
    }

    pub fn client(&self) -> &Client<Link> {
        &self.client
    }

    /// The client for local view state (cameras, drag); callers notify if the change should redraw
    /// other views.
    pub fn client_mut(&mut self) -> &mut Client<Link> {
        &mut self.client
    }

    pub fn info(&self) -> Option<&SessionInfo> {
        self.client.info()
    }

    pub fn role(&self) -> Role {
        self.info().map_or(Role::Viewer, |i| i.you.role)
    }

    /// The root file, where declarations are searched first.
    pub fn root_file(&self) -> &str {
        self.info().map_or("", |i| i.root.as_str())
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    pub fn log(&self) -> &[LogLine] {
        &self.log
    }

    pub fn endpoint(&self) -> Option<&Endpoint> {
        self.endpoint.as_ref()
    }

    pub fn set_endpoint(&mut self, endpoint: Endpoint, cx: &mut Context<Self>) {
        self.endpoint = Some(endpoint);
        cx.notify();
    }

    pub fn fit(&self) -> Option<&Fit> {
        self.fit.as_ref()
    }

    /// Shows a model on a part of the 3D board, in this window only.
    pub fn set_fit(&mut self, fit: Option<Fit>, cx: &mut Context<Self>) {
        self.fit = fit;
        cx.notify();
    }
    pub fn currents(&self) -> Option<&CurrentMap> {
        self.currents.as_ref()
    }

    /// Colors the copper of the board, in this window only.
    pub fn set_currents(&mut self, map: Option<CurrentMap>, cx: &mut Context<Self>) {
        if self.currents != map {
            self.currents = map;
            cx.notify();
        }
    }
    pub fn probes(&self) -> &[String] {
        &self.probes
    }

    /// Puts a probe on a net or takes it off, whichever it is not without `on`; in this window only. Whether it has one
    /// now.
    pub fn probe_net(&mut self, net: &str, on: Option<bool>, cx: &mut Context<Self>) -> bool {
        let known = self.drawn_net(net).cloned().unwrap_or(Net::probed(net));
        let at = self.probes.iter().position(|n| known.is(n));
        let on = on.unwrap_or(at.is_none());
        match at {
            Some(at) if !on => {
                self.probes.remove(at);
            }
            None if on => {
                self.probes.push(net.to_owned());
                if self.drawn_net(net).is_none() {
                    self.drawn_nets.push(known);
                }
            }
            _ => return on,
        }
        cx.emit(SessionEvent::Probes);
        cx.notify();
        on
    }

    pub fn clear_probes(&mut self, cx: &mut Context<Self>) {
        if !self.probes.is_empty() {
            self.probes.clear();
            cx.emit(SessionEvent::Probes);
            cx.notify();
        }
    }

    pub fn plot(&self) -> Option<&Rc<Plot>> {
        self.plot.as_ref()
    }

    /// Shows the curves of a test run; `nets` in the order of their colors.
    pub fn show_plot(&mut self, plot: Option<Rc<Plot>>, nets: Vec<Net>, cx: &mut Context<Self>) {
        if self.plot != plot || self.drawn_nets != nets {
            self.plot = plot;
            self.drawn_nets = nets;
            cx.notify();
        }
    }

    /// A net with a curve or a probe, by one of its names.
    pub fn drawn_net(&self, name: &str) -> Option<&Net> {
        self.drawn_nets.iter().find(|n| n.is(name))
    }
    /// The color of a net in the waveforms, and of its probe.
    pub fn net_color(&self, net: &str, appearance: Appearance) -> Option<Rgba> {
        let at = self.drawn_nets.iter().position(|n| n.is(net))?;
        Some(waves::color(at, appearance))
    }
    /// Shows the model `step` placements further.
    pub fn turn_fit(&mut self, step: isize, cx: &mut Context<Self>) {
        self.fit = self.fit.as_ref().map(|f| f.turned(step));
        cx.notify();
    }
    pub fn selected(&self) -> Option<&Selected> {
        self.selected.as_ref()
    }

    /// The view of the canvas used last, whose layers the layers panel lists.
    pub fn canvas(&self) -> &ViewKey {
        &self.canvas
    }

    pub fn set_canvas(&mut self, view: ViewKey, cx: &mut Context<Self>) {
        if self.canvas != view {
            self.canvas = view;
            cx.notify();
        }
    }

    /// Asks what the edit in hand would break ([`Client::ask_rules`]). It changes nothing that is drawn, so nobody is
    /// told.
    pub fn ask_rules(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.client.ask_rules() {
            self.push_log(Level::Error, error.to_string(), cx);
        }
    }

    /// Shows the schematic sheet `sheet` (`""` the root): subscribes to it besides the root sheet and the
    /// board.
    pub fn show_sheet(&mut self, sheet: &str, cx: &mut Context<Self>) {
        self.sheet = sheet.to_owned();
        self.resubscribe(cx);
    }

    /// Chooses what the session builds, for everybody in it.
    pub fn show_build(&mut self, build: zap_protocol::Shown, cx: &mut Context<Self>) {
        let result = self.client.show(build);
        self.check(result, cx);
    }

    /// Chooses whose designators the views show, for everybody in the session.
    pub fn show_designators(&mut self, choice: zap_protocol::DesignatorChoice, cx: &mut Context<Self>) {
        let result = self.client.show_designators(choice);
        self.check(result, cx);
    }
    /// Subscribes to everything this window shows.
    fn resubscribe(&mut self, cx: &mut Context<Self>) -> Option<RequestId> {
        let mut views = views();
        if !self.sheet.is_empty() {
            views.push(ViewKey::Schematic {
                sheet: self.sheet.clone(),
            });
        }
        views.extend(
            self.images
                .iter()
                .map(|path| ViewKey::File { path: path.clone() }),
        );
        views.extend(self.compared.iter().cloned());
        let result = self.client.subscribe(Subscription::all(views));
        self.check(result, cx)
    }

    /// Subscribes to these pictures of a comparison instead of those before.
    pub fn show_comparison(&mut self, views: Vec<ViewKey>, cx: &mut Context<Self>) {
        if self.compared != views {
            self.compared = views;
            self.resubscribe(cx);
        }
    }
    /// Whether the replica holds the project (a snapshot arrived).
    pub fn synced(&self) -> bool {
        self.synced
    }

    /// A 3D view is shown: from now on the board has its bodies. They are not asked for twice.
    pub fn want_solids(&mut self, cx: &mut Context<Self>) {
        if self.solids == Solids::Unasked {
            let result = self.client.solids();
            if self.check(result, cx).is_some() {
                self.solids = Solids::Asked;
            }
        }
    }

    /// Whether the board has its bodies.
    pub fn has_solids(&self) -> bool {
        self.solids == Solids::Here
    }
    /// Asks for the text of a document; [`SessionEvent::Opened`] or [`SessionEvent::OpenFailed`] follows.
    pub fn open_document(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.opening.values().any(|p| p == path) {
            return;
        }
        let result = self.client.open(path);
        if let Some(id) = self.check(result, cx) {
            self.opening.insert(id, path.to_owned());
        }
    }

    /// Subscribes to the image of an opened fabrication file; [`SessionEvent::OpenFailed`] when it has none.
    pub fn show_image(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.images.contains(path) && !self.next_images.iter().any(|p| p == path) {
            self.next_images.push_back(path.to_owned());
            self.next_image(cx);
        }
    }

    pub fn hide_image(&mut self, path: &str, cx: &mut Context<Self>) {
        self.next_images.retain(|p| p != path);
        if self.images.remove(path) {
            self.resubscribe(cx);
        }
    }

    fn next_image(&mut self, cx: &mut Context<Self>) {
        if self.imaging.is_none()
            && let Some(path) = self.next_images.pop_front()
        {
            self.images.insert(path.clone());
            self.imaging = self.resubscribe(cx).map(|id| (id, path));
        }
    }

    fn image_refused(&mut self, id: RequestId) -> Option<String> {
        let (_, path) = self.imaging.take_if(|(asked, _)| *asked == id)?;
        Some(path)
    }
    /// The request to open or draw `path` was refused.
    fn open_failed(&mut self, path: String, message: String, cx: &mut Context<Self>) {
        if self.images.remove(&path) {
            self.resubscribe(cx);
        }
        self.next_image(cx);
        self.push_log(Level::Warning, message.clone(), cx);
        cx.emit(SessionEvent::OpenFailed { path, message });
    }
    /// Selects `selected` everywhere and tells the other participants.
    pub fn select(&mut self, selected: Option<Selected>, cx: &mut Context<Self>) {
        if self.selected == selected {
            return;
        }
        self.selected = selected;
        let name = self
            .selected
            .as_ref()
            .and_then(|s| s.design_name())
            .map(str::to_owned);
        self.client.view.select(name);
        // What was asked for last is lit: this, and no longer what the statement at the code's cursor made.
        self.client.view.forget_code();
        self.tell_presence(cx);
        cx.emit(SessionEvent::Selection);
        cx.notify();
    }

    /// Tells the other participants what this window has in front: `view`, or the text of `file`.
    pub fn look_at(&mut self, view: Option<ViewKey>, file: Option<String>, cx: &mut Context<Self>) {
        if self.place != (view.clone(), file.clone()) {
            self.place = (view, file);
            self.tell_presence(cx);
        }
    }

    fn tell_presence(&mut self, cx: &mut Context<Self>) {
        // Whoever joined says it then.
        if self.info().is_some() {
            let (view, file) = self.place.clone();
            let result = self.client.send_presence(view, file);
            self.check(result, cx);
        }
    }
    /// Puts the net or instance `target` in focus on every canvas until the focus is ended.
    pub fn focus_on(&mut self, target: &str, cx: &mut Context<Self>) -> bool {
        let found = self.client.focus_on(target);
        if !found {
            self.push_log(Level::Warning, t!("log-no-focus", target = target), cx);
        }
        cx.notify();
        found
    }

    /// Adds the instance or net `selected` to the selection, or takes it out if it is in (shift-click).
    pub fn toggle(&mut self, selected: Selected, cx: &mut Context<Self>) {
        let Some(name) = selected.design_name().map(str::to_owned) else {
            return;
        };
        let selection = &mut self.client.view.selection;
        if selection.remove(&name) {
            if self.selected.as_ref() == Some(&selected) {
                self.selected = None;
            }
        } else {
            selection.insert(name);
            self.selected = Some(selected);
        }
        self.tell_presence(cx);
        cx.emit(SessionEvent::Selection);
        cx.notify();
    }

    /// Takes the selection over from the client's view state after it changed it (placing a part selects
    /// it, deleting clears it, renaming follows the name).
    pub fn sync_selection(&mut self, cx: &mut Context<Self>) {
        let selection = &self.client.view.selection;
        let keep = self
            .selected
            .as_ref()
            .and_then(|s| s.design_name())
            .is_some_and(|n| selection.contains(n));
        if !keep {
            self.selected = selection.iter().next_back().cloned().map(Selected::Instance);
        }
        self.tell_presence(cx);
        cx.emit(SessionEvent::Selection);
        cx.notify();
    }

    /// Runs `f` on the client (an editing gesture); a failed send goes to the log.
    pub fn edit<T>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Client<Link>) -> Result<T, ConnectionError>,
    ) -> Option<T> {
        let result = f(&mut self.client);
        match result {
            Ok(value) => {
                cx.notify();
                Some(value)
            }
            Err(error) => {
                self.push_log(Level::Error, error.to_string(), cx);
                None
            }
        }
    }

    /// Asks the server; the answer comes as [`SessionEvent::Answered`].
    pub fn query(&mut self, query: zap_protocol::Query, cx: &mut Context<Self>) -> Option<RequestId> {
        let result = self.client.query(query);
        self.check(result, cx)
    }

    /// Asks what made something in `view`; the answer comes as [`SessionEvent::Answered`].
    pub fn ask_source(
        &mut self,
        view: &ViewKey,
        made: zap_client::source::Made,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        let asked = self.client.ask_source(view, made).transpose()?;
        self.check(asked, cx)
    }
    /// Asks what the statement at the code's cursor made, where that is not known.
    pub fn refresh_stated(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.client.refresh_stated() {
            self.push_log(Level::Error, error.to_string(), cx);
        }
    }
    /// Tells the views that the UI's language changed.
    pub fn language_changed(&mut self, cx: &mut Context<Self>) {
        self.headlines.clear();
        self.headed.clear();
        self.heading = None;
        cx.emit(SessionEvent::Language);
        self.ask_headlines(cx);
    }

    /// What the codes of the findings mean in the UI's language. Empty in English, the language of the messages
    /// themselves.
    pub fn headlines(&self) -> &Headlines {
        &self.headlines
    }

    fn ask_headlines(&mut self, cx: &mut Context<Self>) {
        // Before the session is joined nothing is answered; joining asks again.
        if language() == Language::English || self.client.info().is_none() {
            return;
        }
        // A refusal is told at once, so what it may say is here before it.
        let refusals = ["ops.*", "session.*", "server.*", "typst.*"].map(str::to_owned);
        let findings = self.client.replica().findings.iter();
        let codes: BTreeSet<String> = findings.map(|f| f.code.clone()).chain(refusals).collect();
        if codes.is_subset(&self.headed) {
            return;
        }
        let query = zap_protocol::Query::Headlines {
            codes: codes.iter().cloned().collect(),
            language: language().tag().to_owned(),
        };
        self.heading = self.query(query, cx);
        if self.heading.is_some() {
            self.headed = codes;
        }
    }

    /// Whether names show as in the source, without the words of the vocabulary.
    pub fn technical_names(&self) -> bool {
        self.technical_names
    }

    pub fn set_technical_names(&mut self, technical: bool, cx: &mut Context<Self>) {
        if self.technical_names != technical {
            self.technical_names = technical;
            cx.emit(SessionEvent::TechnicalNames);
        }
    }
    pub fn push_log(&mut self, level: Level, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.log.push(LogLine {
            level,
            text: text.into(),
        });
        if self.log.len() > LOG_LIMIT {
            self.log.drain(..self.log.len() - LOG_LIMIT);
        }
        cx.emit(SessionEvent::Logged);
    }

    fn check(
        &mut self,
        result: Result<RequestId, ConnectionError>,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        match result {
            Ok(id) => Some(id),
            Err(error) => {
                self.push_log(Level::Error, error.to_string(), cx);
                None
            }
        }
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) -> Option<RequestId> {
        let result = self.client.undo();
        self.timed(result, "undo", cx)
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) -> Option<RequestId> {
        let result = self.client.redo();
        self.timed(result, "redo", cx)
    }

    /// Milliseconds since the session started, on a monotonic clock (also in the browser).
    pub fn now_ms(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64() * 1000.0
    }

    /// A change request sent now, measured until its result is on screen.
    fn timed(
        &mut self,
        result: Result<RequestId, ConnectionError>,
        what: &str,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        let id = self.check(result, cx)?;
        let now = self.now_ms();
        self.clock.sent(id, what, now);
        Some(id)
    }

    /// The edit-to-screen samples so far (the last thousand).
    pub fn samples(&self) -> &[Sample] {
        self.clock.samples()
    }

    /// Whether a frame drawn now would complete an edit-to-screen sample.
    pub fn awaiting_frame(&self) -> bool {
        self.clock.waiting()
    }

    /// A canvas drew a frame of the replica at `revision`: completes the samples waiting for it. Emits
    /// [`SessionEvent::Measured`] without notifying, so the canvases do not redraw for it.
    pub fn frame_drawn(&mut self, revision: zap_protocol::Revision, cx: &mut Context<Self>) {
        let now = self.now_ms();
        let done = self.clock.frame(revision, now);
        if done.is_empty() {
            return;
        }
        for sample in &done {
            self.log.push(LogLine {
                level: Level::Info,
                text: t!(
                    "log-latency",
                    what = sample.what,
                    revision = sample.revision,
                    total = format!("{:.1}", sample.total_ms),
                    reply = format!("{:.1}", sample.reply_ms)
                ),
            });
            self.probe(&format!("{{\"sample\":{}}}", probe::sample_json(sample)));
        }
        cx.emit(SessionEvent::Measured(done.len()));
    }

    /// Sends probe lines to `sink` from now on.
    pub fn set_probe(&mut self, sink: impl Fn(&str) + 'static) {
        self.probe = Some(std::rc::Rc::new(sink));
    }

    pub fn probing(&self) -> bool {
        self.probe.is_some()
    }

    /// Writes one probe line (nothing without a probe sink).
    pub fn probe(&self, line: &str) {
        if let Some(sink) = &self.probe {
            sink(line);
        }
    }

    /// Commits a proposal, or drops it.
    pub fn decide(
        &mut self,
        proposal: ProposalId,
        accept: bool,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        let result = if accept {
            self.client.accept(proposal)
        } else {
            self.client.reject(proposal)
        };
        self.check(result, cx)
    }

    /// Settles the merge Git left open, with one choice for each conflict.
    pub fn resolve(
        &mut self,
        merge: MergeId,
        choices: Vec<MergeChoice>,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        let result = self.client.resolve(merge, choices);
        self.check(result, cx)
    }

    /// Lets the WebAssembly modules with these checksums run.
    pub fn trust(
        &mut self,
        modules: Vec<String>,
        scope: TrustScope,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        let result = self.client.trust(modules, scope);
        self.check(result, cx)
    }

    /// Has a new quote made and pinned, for everybody in the session.
    pub fn quote(&mut self, cx: &mut Context<Self>) -> Option<RequestId> {
        let result = self.client.quote();
        self.check(result, cx)
    }

    /// Asks the server for the findings of the current state (a dry run of nothing).
    pub fn check_design(&mut self, cx: &mut Context<Self>) -> Option<RequestId> {
        let result = self.client.dry_run(Vec::new());
        self.check(result, cx)
    }

    pub fn apply(&mut self, ops: Vec<Operation>, cx: &mut Context<Self>) -> Option<RequestId> {
        let what = ops.iter().map(Operation::name).collect::<Vec<_>>().join(", ");
        let result = self.client.apply(ops);
        self.timed(result, &what, cx)
    }

    /// Sends the change of a command with arguments ([`zap_client::command`]); why it sent nothing goes to the log.
    pub fn perform(
        &mut self,
        command: CommandId,
        args: &zap_protocol::registry::Args,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        match zap_client::command::perform(&mut self.client, command, args) {
            Ok(id) => self.timed(Ok(id), command.id(), cx),
            Err(error) => {
                self.push_log(Level::Warning, crate::model::command_error(&error), cx);
                None
            }
        }
    }

    /// Proposes what a file from mechanical design changes: `data`, or the file `name` of the project.
    pub fn exchange(
        &mut self,
        name: &str,
        data: Option<Vec<u8>>,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        let result = self.client.exchange(name, data);
        self.check(result, cx)
    }
    /// Puts a file into the project; [`SessionEvent::Replied`] says whether it is there.
    pub fn add_file(&mut self, path: &str, data: Vec<u8>, cx: &mut Context<Self>) -> Option<RequestId> {
        let result = self.client.add_file(path, data);
        self.check(result, cx)
    }

    /// Writes the change a finding brings along.
    pub fn take_fix(&mut self, files: Vec<FileChange>, cx: &mut Context<Self>) -> Option<RequestId> {
        let result = self.client.edit_text(files);
        self.timed(result, "take_fix", cx)
    }

    /// The change that settles `report`; none while the rules run, for a finding may then be about an older text.
    pub fn text_fix(&self, report: &Report) -> Option<TextFix> {
        let replica = self.client.replica();
        if replica.checking {
            return None;
        }
        text_fix(report, |file| replica.files.contains_key(file))
    }
    /// Replaces `range` of `path` (against the replica's revision).
    pub fn edit_text(&mut self, path: &str, range: TextRange, cx: &mut Context<Self>) -> Option<RequestId> {
        let result = self.client.edit_text(vec![FileChange {
            path: path.to_owned(),
            change: Change::Edit { edits: vec![range] },
        }]);
        self.timed(result, "edit_text", cx)
    }

    /// Ends a part drag (sends the move); the preview stays until the reply.
    pub fn end_drag(&mut self, cx: &mut Context<Self>) -> Option<RequestId> {
        match self.client.end_drag() {
            Ok(Some(id)) => {
                let now = self.now_ms();
                self.clock.sent(id, "place (drag)", now);
                Some(id)
            }
            Ok(None) => None,
            Err(error) => {
                self.push_log(Level::Error, error.to_string(), cx);
                None
            }
        }
    }

    fn closed(&mut self, reason: String, cx: &mut Context<Self>) {
        self.push_log(Level::Error, t!("log-disconnected", reason = reason), cx);
        self.connection = Connection::Closed(reason);
        cx.emit(SessionEvent::Closed);
        cx.notify();
    }

    fn incoming(&mut self, incoming: Incoming, cx: &mut Context<Self>) {
        let message = match incoming {
            Incoming::Message(message) => *message,
            Incoming::Closed(reason) => return self.closed(reason, cx),
        };
        let events = self.client.receive(message);
        if events.is_empty() {
            return;
        }
        for event in events {
            match event {
                // The canvases look again when notified below.
                Event::Lit | Event::Judged => {}
                Event::Joined(info) => {
                    self.connection = Connection::Joined;
                    let role = match info.you.role {
                        Role::Writer => t!("log-writer"),
                        Role::Viewer => t!("log-viewer"),
                    };
                    self.push_log(
                        Level::Info,
                        t!(
                            "log-joined",
                            project = info.project,
                            name = info.you.name,
                            role = role
                        ),
                        cx,
                    );
                    self.tell_presence(cx);
                    cx.emit(SessionEvent::Joined);
                }
                Event::Synced(revision) => {
                    self.synced = true;
                    let scenes = &self.client.replica().scenes;
                    let drawn = |path: &String| scenes.contains_key(&ViewKey::File { path: path.clone() });
                    if self.imaging.as_ref().is_some_and(|(_, path)| drawn(path)) {
                        self.imaging = None;
                        self.next_image(cx);
                    }
                    self.push_log(Level::Info, t!("log-synced", revision = revision.0), cx);
                    cx.emit(SessionEvent::Synced);
                    self.ask_headlines(cx);
                }
                Event::Solids => self.solids = Solids::Here,
                Event::Changed(delta) => {
                    if self.probe.is_some() {
                        let line = format!(
                            "{{\"delta\":{{\"revision\":{},\"at_ms\":{:.1}}}}}",
                            delta.revision.0,
                            self.now_ms()
                        );
                        self.probe(&line);
                    }
                    let by = match &delta.cause {
                        zap_protocol::Cause::Text { by } => t!("cause-text", by = by),
                        zap_protocol::Cause::Operation { by, names } => {
                            t!("cause-operation", names = names.join(", "), by = by)
                        }
                        zap_protocol::Cause::Undo { by } => t!("cause-undo", by = by),
                        zap_protocol::Cause::Redo { by } => t!("cause-redo", by = by),
                        zap_protocol::Cause::Accept { by, author } => {
                            t!("cause-accept", author = author, by = by)
                        }
                        zap_protocol::Cause::Proposals => {
                            t!("cause-proposals", count = self.client.replica().proposals.len())
                        }
                        zap_protocol::Cause::Disk => t!("cause-disk"),
                        zap_protocol::Cause::Git => t!("cause-git"),
                        zap_protocol::Cause::Build { by } => t!("cause-build", by = by),
                        zap_protocol::Cause::Designators { by } => t!("cause-designators", by = by),
                        zap_protocol::Cause::Views => t!("cause-views"),
                        zap_protocol::Cause::Board => t!("cause-board"),
                        zap_protocol::Cause::Rules => t!("cause-rules"),
                        zap_protocol::Cause::Tests => t!("cause-tests"),
                        zap_protocol::Cause::Asset => t!("cause-asset"),
                        zap_protocol::Cause::Date => t!("cause-date"),
                        zap_protocol::Cause::Modules => t!("cause-modules"),
                    };
                    self.push_log(
                        Level::Info,
                        t!("log-revision", revision = delta.revision.0, by = by),
                        cx,
                    );
                    if delta.proposals.is_some() {
                        cx.emit(SessionEvent::Proposals);
                    }
                    cx.emit(SessionEvent::Changed {
                        files: delta.files.iter().map(|f| f.path.clone()).collect(),
                        findings: delta.findings.is_some(),
                        scenes: !delta.scenes.is_empty(),
                        edits: delta
                            .files
                            .iter()
                            .filter_map(|f| match &f.change {
                                zap_protocol::Change::Edit { edits } => Some((f.path.clone(), edits.clone())),
                                _ => None,
                            })
                            .collect(),
                        own_text: matches!(&delta.cause, zap_protocol::Cause::Text { by }
                            if self.client.info().is_some_and(|i| &i.you.name == by)),
                    });
                    if delta.findings.is_some() {
                        self.ask_headlines(cx);
                    }
                }
                Event::Opened { id, path } => {
                    self.opening.remove(&id);
                    cx.emit(SessionEvent::Opened { path });
                }
                Event::Documents => cx.emit(SessionEvent::Documents),
                Event::Vcs => cx.emit(SessionEvent::Vcs),
                Event::Contexts => cx.emit(SessionEvent::Contexts),
                Event::Modules => cx.emit(SessionEvent::Modules),
                Event::Command { by, command, args } => {
                    cx.emit(SessionEvent::Commanded { by, command, args });
                }
                Event::Replied {
                    id,
                    reply: Reply::Failed { message, .. },
                } if self.opening.contains_key(&id)
                    || self.imaging.as_ref().is_some_and(|(asked, _)| *asked == id) =>
                {
                    if let Some(path) = self.opening.remove(&id).or_else(|| self.image_refused(id)) {
                        self.open_failed(path, message, cx);
                    }
                }
                Event::Replied { id, reply } => {
                    let revision = match &reply {
                        Reply::Done { revision, .. } => Some(*revision),
                        Reply::Proposed { .. } | Reply::Failed { .. } => None,
                    };
                    let now = self.now_ms();
                    self.clock.replied(id, revision, now);
                    if let Some(r) = revision.filter(|_| self.probe.is_some()) {
                        self.probe(&format!(
                            "{{\"reply\":{{\"revision\":{},\"at_ms\":{now:.1}}}}}",
                            r.0
                        ));
                    }
                    if let Reply::Failed { code, message, .. } = &reply {
                        let message = headed(&self.headlines, code, message);
                        self.push_log(
                            Level::Warning,
                            t!("log-refused", code = code, message = message),
                            cx,
                        );
                    }
                    cx.emit(SessionEvent::Replied { id, reply });
                }
                Event::Answered { id, answer } if self.heading == Some(id) => {
                    self.heading = None;
                    if let zap_protocol::QueryResult::Headlines(headlines) = answer.result {
                        self.headlines = headlines;
                        cx.emit(SessionEvent::Headlines);
                    }
                }
                Event::Answered { id, answer } => cx.emit(SessionEvent::Answered { id, answer }),
                Event::Participants => cx.emit(SessionEvent::Participants),
                Event::Fault { code, message } => {
                    self.push_log(Level::Error, t!("log-fault", code = code, message = message), cx);
                }
                Event::Resync => self.push_log(Level::Warning, t!("log-resync"), cx),
            }
        }
        // The layout tools follow the board: ask for its statements and tracks again when it changed.
        if let Err(error) = self.client.refresh_layout() {
            self.push_log(Level::Error, error.to_string(), cx);
        }
        // So does what the statement at the code's cursor made.
        self.refresh_stated(cx);
        cx.notify();
    }
}
