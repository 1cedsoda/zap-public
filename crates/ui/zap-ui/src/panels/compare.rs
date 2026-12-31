//! Two states of the project compared, in the centre: which two, the picture of both in one or side by side, and the list
//! of what is different, which one steps through; the picture goes along.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement as _,
    Styled, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use zap_base::num::{Nm, Point2};
use zap_protocol::compare::{ChangePlace, ChangeSubject, DiffReport, Look, RevisionInfo, Side, Sides};
use zap_protocol::{Query, QueryResult, Reply, RequestId, ViewKey};
use zap_scene::{LayerId, LayerRole, PlanCamera};

use crate::canvas::{CanvasEvent, CanvasView};
use crate::i18n::{Text, said};
use crate::kit::{
    Axis, Button, ButtonSize, Column, EmptyState, IconButton, IconName, Label, LabelSize, LoadingState, Pane,
    RadioGroup, Select, SelectEvent, SelectOption, SplitSizes, SplitView, Switch, TableEvent, TableModel,
    TableView, color, px16, theme,
};
use crate::model::Selected;
use crate::model::compare::{Filter, Listed, legend, row, solved, states};
use crate::session::{Session, SessionEvent};

/// What the comparison asks the workspace to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareEvent {
    /// Run a command of one of its canvases.
    Run(zap_protocol::CommandId),
}

/// The choices above the pictures.
struct Choices {
    from: Entity<Select>,
    to: Entity<Select>,
    from_context: Entity<Select>,
    to_context: Entity<Select>,
    place: Entity<Select>,
    layer: Entity<Select>,
}

#[derive(Clone, Copy)]
enum Choice {
    From,
    To,
    FromContext,
    ToContext,
    Place,
    Layer,
}

pub struct CompareView {
    session: Entity<Session>,
    sides: Sides,
    commits: Vec<RevisionInfo>,
    listing: Option<RequestId>,
    /// The last answer, or why there is none.
    report: Option<Result<Rc<DiffReport>, SharedString>>,
    asked: Option<RequestId>,
    /// Something changed since the last question.
    outdated: bool,
    /// The sheet that is shown, or none for the board; nothing before the first answer.
    place: Option<Option<String>>,
    beside: bool,
    listed: Listed,
    /// The copper layer shown alone.
    layer: Option<LayerId>,
    /// The changes in the table, by their place in the report.
    rows: Vec<usize>,
    /// What the choices offer, as far as it is not in the replica.
    states: Vec<Option<String>>,
    places: Vec<Option<String>>,
    layers: Vec<(LayerId, String)>,
    choices: Choices,
    /// The overlay or the old state, and the new one beside it.
    canvases: [Entity<CanvasView>; 2],
    pictures: Entity<SplitView>,
    table: Entity<TableView>,
    split: Entity<SplitView>,
    /// The camera both canvases were drawn with last.
    camera: Option<PlanCamera>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CompareEvent> for CompareView {}

impl Focusable for CompareView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.table.read(cx).focus_handle(cx)
    }
}

impl CompareView {
    pub fn new(session: Entity<Session>, sides: Sides, cx: &mut Context<Self>) -> CompareView {
        let columns = vec![
            Column::new(Text::of("diff-kind"), 110.0),
            Column::new(Text::of("diff-subject"), 130.0),
            Column::new(Text::of("diff-name"), 220.0),
            Column::new(Text::of("diff-details"), 460.0).min_width(120.0),
            Column::new(Text::of("diff-layers"), 140.0),
        ];
        let table = cx.new(|cx| {
            TableView::new(TableModel::new(columns, Vec::new()), cx).label(Text::of("diff-changes"))
        });
        let key = |look| ViewKey::Diff {
            sides: sides.clone(),
            sheet: Some(String::new()),
            look,
        };
        let canvases = [Look::Overlay, Look::After]
            .map(|look| cx.new(|cx| CanvasView::new(session.clone(), key(look), cx)));
        let pictures = cx.new(|cx| {
            SplitView::new(
                Axis::Horizontal,
                vec![canvases[0].clone().into()],
                SplitSizes::new(vec![Pane::new(400.0)]),
                cx,
            )
            .labels([Text::of("diff-separator")])
        });
        let split = cx.new(|cx| {
            let sizes = SplitSizes::new(vec![Pane::new(460.0).min(120.0), Pane::new(240.0).min(80.0)]);
            SplitView::new(
                Axis::Vertical,
                vec![pictures.clone().into(), table.clone().into()],
                sizes,
                cx,
            )
            .labels([Text::of("diff-list-height")])
        });
        let mut subscriptions = vec![
            cx.subscribe(&session, |this, _, event, cx| this.session_event(event, cx)),
            cx.subscribe(&table, |this, _, event: &TableEvent, cx| match event {
                TableEvent::SelectionChanged(rows) => {
                    if let [row] = rows.as_slice() {
                        this.show_change(*row, cx);
                    }
                }
                TableEvent::Activated(row) => this.show_change(*row, cx),
                _ => {}
            }),
        ];
        for canvas in &canvases {
            subscriptions.push(cx.observe(canvas, |this, _, cx| this.follow(cx)));
            subscriptions.push(cx.subscribe(canvas, |_, _, event: &CanvasEvent, cx| {
                if let CanvasEvent::Run(command) = event {
                    cx.emit(CompareEvent::Run(*command));
                }
            }));
        }
        let mut select = |label, choice| {
            let select = cx.new(|cx| Select::new(Vec::new(), None, cx).label(Text::of(label)));
            subscriptions.push(cx.subscribe(&select, move |this, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(at) = event;
                this.choose(choice, *at, cx);
            }));
            select
        };
        let choices = Choices {
            from: select("diff-from", Choice::From),
            to: select("diff-to", Choice::To),
            from_context: select("diff-from-context", Choice::FromContext),
            to_context: select("diff-to-context", Choice::ToContext),
            place: select("diff-place", Choice::Place),
            layer: select("diff-layer", Choice::Layer),
        };
        cx.on_release(|this, cx| {
            let alone = this.layer.is_some();
            this.session.update(cx, |s, cx| {
                s.show_comparison(Vec::new(), cx);
                if alone {
                    s.client_mut().view.layers.show_all(&ViewKey::Board);
                    cx.notify();
                }
            });
        })
        .detach();
        let mut view = CompareView {
            session,
            sides,
            commits: Vec::new(),
            listing: None,
            report: None,
            asked: None,
            outdated: true,
            place: None,
            beside: false,
            listed: Listed::default(),
            layer: None,
            rows: Vec::new(),
            states: Vec::new(),
            places: Vec::new(),
            layers: Vec::new(),
            choices,
            canvases,
            pictures,
            table,
            split,
            camera: None,
            _subscriptions: subscriptions,
        };
        view.offer(cx);
        view.list_commits(cx);
        view
    }

    /// The canvas that commands of the workspace go to.
    pub fn canvas(&self) -> &Entity<CanvasView> {
        &self.canvases[0]
    }

    /// Compares two other states.
    pub fn compare(&mut self, sides: Sides, cx: &mut Context<Self>) {
        if self.sides != sides {
            self.sides = sides;
            self.report = None;
            self.outdated = true;
            self.session.update(cx, |s, cx| s.show_comparison(Vec::new(), cx));
            self.fill(cx);
            self.offer(cx);
        }
    }

    fn session_event(&mut self, event: &SessionEvent, cx: &mut Context<Self>) {
        match event {
            SessionEvent::Answered { id, answer } if self.asked == Some(*id) => {
                self.asked = None;
                if let QueryResult::Diff(report) = &answer.result {
                    self.report = Some(Ok(Rc::new((**report).clone())));
                    self.answered(cx);
                }
            }
            SessionEvent::Answered { id, answer } if self.listing == Some(*id) => {
                self.listing = None;
                if let QueryResult::Revisions(commits) = &answer.result {
                    self.commits.clone_from(commits);
                    self.offer(cx);
                }
            }
            SessionEvent::Replied { id, reply } => {
                let Reply::Failed { message, .. } = reply else {
                    return;
                };
                if self.listing == Some(*id) {
                    self.listing = None;
                } else if self.asked == Some(*id) {
                    self.asked = None;
                    self.report = Some(Err(said(message)));
                    self.fill(cx);
                    cx.notify();
                }
            }
            SessionEvent::Changed { files, scenes, .. } => {
                if !files.is_empty() {
                    self.outdated = true;
                }
                if *scenes {
                    self.offer(cx);
                }
                cx.notify();
            }
            SessionEvent::Joined | SessionEvent::Synced | SessionEvent::Vcs => {
                self.outdated = true;
                self.list_commits(cx);
                cx.notify();
            }
            SessionEvent::Contexts => {
                self.outdated = true;
                self.offer(cx);
            }
            SessionEvent::Language => {
                self.offer(cx);
                self.fill(cx);
            }
            _ => {}
        }
    }

    fn list_commits(&mut self, cx: &mut Context<Self>) {
        if self.listing.is_none() {
            let query = Query::Revisions { count: None };
            self.listing = self.session.update(cx, |s, cx| s.query(query, cx));
        }
    }

    /// Asks for the comparison. Only while the view is seen: the server may have to lay out a board for it.
    fn ask(&mut self, cx: &mut Context<Self>) {
        if self.outdated && self.asked.is_none() {
            let Sides { from, to } = self.sides.clone();
            let query = Query::Diff {
                from: from.revision,
                to: to.revision,
                from_context: from.context,
                to_context: to.context,
            };
            self.asked = self.session.update(cx, |s, cx| s.query(query, cx));
            self.outdated = self.asked.is_none();
        }
    }

    fn answered(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(report)) = self.report.clone() else {
            return;
        };
        let is_there = |place: &Option<String>| match place {
            Some(sheet) => report.sheets.contains(sheet),
            None => report.has_board,
        };
        if !self.place.as_ref().is_some_and(is_there) {
            let first = report.sheets.first().cloned();
            self.place = Some(match (first, report.has_board) {
                (None, true) => None,
                (sheet, _) => Some(sheet.unwrap_or_default()),
            });
        }
        self.fill(cx);
        self.show(cx);
    }

    /// Shows the pictures of the place that is chosen.
    fn show(&mut self, cx: &mut Context<Self>) {
        let Some(sheet) = self.place.clone() else {
            return;
        };
        let look = if self.beside { Look::Before } else { Look::Overlay };
        let views: Vec<ViewKey> = [look, Look::After]
            .into_iter()
            .take(if self.beside { 2 } else { 1 })
            .map(|look| ViewKey::Diff {
                sides: self.sides.clone(),
                sheet: sheet.clone(),
                look,
            })
            .collect();
        for (canvas, view) in self.canvases.iter().zip(&views) {
            canvas.update(cx, |c, cx| c.set_view(view.clone(), cx));
        }
        self.session.update(cx, |s, cx| s.show_comparison(views, cx));
        self.offer(cx);
    }

    fn set_beside(&mut self, beside: bool, cx: &mut Context<Self>) {
        if self.beside == beside {
            return;
        }
        self.beside = beside;
        let shown = if beside { 2 } else { 1 };
        let panes = self.canvases.iter().take(shown).map(|c| c.clone().into());
        let panes = panes.collect::<Vec<_>>();
        let sizes = SplitSizes::new(vec![Pane::new(400.0).min(120.0); shown]);
        self.pictures.update(cx, |p, cx| p.set_panes(panes, sizes, cx));
        self.show(cx);
    }

    /// Draws the other canvas again when one of them moved the camera, which they share.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if !self.beside {
            return;
        }
        let session = self.session.read(cx);
        let camera = session.client().view.seen(self.canvases[0].read(cx).view());
        if camera != self.camera {
            self.camera = camera;
            for canvas in &self.canvases {
                canvas.update(cx, |_, cx| cx.notify());
            }
        }
    }

    /// Puts what there is to choose from into the choices.
    fn offer(&mut self, cx: &mut Context<Self>) {
        let Sides { from, to } = &self.sides;
        let states = states(&self.commits, [from.revision.as_deref(), to.revision.as_deref()]);
        let session = self.session.read(cx);
        let replica = session.client().replica();
        let mut contexts = vec![SelectOption::new("", t!("diff-shown-context"))];
        contexts.extend(replica.contexts.contexts.iter().map(|c| c.clone().into()));
        let context = |side: &Side| match &side.context {
            None => Some(0),
            Some(name) => replica
                .contexts
                .contexts
                .iter()
                .position(|c| c == name)
                .map(|i| i + 1),
        };
        let contexts_at = (context(from), context(to));
        let state = |side: &Side| states.iter().position(|(name, _)| *name == side.revision);
        let states_at = (state(from), state(to));

        let report = self.report.as_ref().and_then(|r| r.as_ref().ok());
        let mut places: Vec<Option<String>> = report
            .map(|r| r.sheets.iter().cloned().map(Some).collect())
            .unwrap_or_default();
        if report.is_some_and(|r| r.has_board) {
            places.push(None);
        }
        if let Some(place) = self.place.clone().filter(|place| !places.contains(place)) {
            places.push(place);
        }
        let place_at = places.iter().position(|p| self.place.as_ref() == Some(p));
        let names = places.iter().map(|place| match place {
            None => t!("board").into(),
            Some(sheet) if sheet.is_empty() => t!("schematic").into(),
            Some(sheet) => SelectOption::from(sheet.clone()),
        });
        let place_names: Vec<SelectOption> = names.collect();

        let board = replica.scenes.get(self.canvases[0].read(cx).view());
        let mut layers: Vec<(i32, LayerId, String)> = board
            .filter(|scene| scene.view.is_of_board())
            .into_iter()
            .flat_map(|scene| &scene.layers)
            .filter(|l| l.info.role == LayerRole::Copper)
            .map(|l| (l.info.z, l.id, l.info.name.clone()))
            .collect();
        layers.sort_by_key(|(z, id, _)| std::cmp::Reverse((*z, *id)));
        let layers: Vec<(LayerId, String)> = layers.into_iter().map(|(_, id, name)| (id, name)).collect();
        let layer_at = self
            .layer
            .and_then(|id| layers.iter().position(|(own, _)| *own == id))
            .map_or(0, |i| i + 1);
        let mut layer_names = vec![SelectOption::new("", t!("diff-every-layer"))];
        layer_names.extend(layers.iter().map(|(_, name)| name.clone().into()));

        let state_names: Vec<SelectOption> = states.iter().map(|(_, name)| name.clone().into()).collect();
        self.states = states.into_iter().map(|(name, _)| name).collect();
        self.places = places;
        self.layers = layers;
        let offer = |select: &Entity<Select>,
                     options: Vec<SelectOption>,
                     at: Option<usize>,
                     cx: &mut Context<Self>| {
            select.update(cx, |s, cx| s.set_options(options, at, cx));
        };
        offer(&self.choices.from, state_names.clone(), states_at.0, cx);
        offer(&self.choices.to, state_names, states_at.1, cx);
        offer(&self.choices.from_context, contexts.clone(), contexts_at.0, cx);
        offer(&self.choices.to_context, contexts, contexts_at.1, cx);
        offer(&self.choices.place, place_names, place_at, cx);
        offer(&self.choices.layer, layer_names, Some(layer_at), cx);
        cx.notify();
    }

    fn choose(&mut self, choice: Choice, at: usize, cx: &mut Context<Self>) {
        let mut sides = self.sides.clone();
        let context = || {
            let list = &self.session.read(cx).client().replica().contexts;
            at.checked_sub(1).and_then(|at| list.contexts.get(at).cloned())
        };
        match choice {
            Choice::From => sides.from.revision = self.states.get(at).cloned().flatten(),
            Choice::To => sides.to.revision = self.states.get(at).cloned().flatten(),
            Choice::FromContext => sides.from.context = context(),
            Choice::ToContext => sides.to.context = context(),
            Choice::Place => {
                if let Some(place) = self.places.get(at).cloned() {
                    self.place = Some(place);
                    self.show(cx);
                }
                return;
            }
            Choice::Layer => {
                let layer = at.checked_sub(1).and_then(|at| self.layers.get(at).cloned());
                return self.show_layer(layer, cx);
            }
        }
        self.compare(sides, cx);
    }

    /// Shows one copper layer of the board without the others, and lists what changed on it.
    fn show_layer(&mut self, layer: Option<(LayerId, String)>, cx: &mut Context<Self>) {
        self.layer = layer.as_ref().map(|(id, _)| *id);
        let others: Vec<LayerId> = self.layers.iter().map(|(id, _)| *id).collect();
        let alone = self.layer;
        self.session.update(cx, |s, cx| {
            let layers = &mut s.client_mut().view.layers;
            for id in others {
                layers.hide(&ViewKey::Board, id, alone.is_some_and(|alone| alone != id));
            }
            cx.notify();
        });
        self.listed.layer = layer.map(|(_, name)| name);
        self.fill(cx);
        cx.notify();
    }

    /// Puts the changes that are listed into the table.
    fn fill(&mut self, cx: &mut Context<Self>) {
        let report = self.report.as_ref().and_then(|r| r.as_ref().ok());
        self.rows = report.map(|r| self.listed.of(r)).unwrap_or_default();
        let appearance = theme(cx).appearance;
        let changes = self.rows.iter().filter_map(|at| report?.changes.get(*at));
        let cells = changes.map(|c| row(c, appearance)).collect();
        self.table.update(cx, |t, cx| t.model_mut(cx).set_rows(cells));
        cx.notify();
    }

    /// Goes to the change of a row: to the picture that shows it, with it in the middle.
    fn show_change(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(Ok(report)) = self.report.clone() else {
            return;
        };
        let Some(change) = self.rows.get(row).and_then(|at| report.changes.get(*at)) else {
            return;
        };
        // What is selected is lit in every view, as far as the design as it is now has it.
        let is_now = self.sides.to.revision.is_none();
        let selected = change.is.clone().filter(|_| is_now);
        let selected = selected.and_then(|name| match change.subject {
            ChangeSubject::Part | ChangeSubject::Placement | ChangeSubject::Symbol => {
                Some(Selected::Instance(name))
            }
            ChangeSubject::Net | ChangeSubject::Copper => Some(Selected::Net(name)),
            ChangeSubject::Bom | ChangeSubject::Board => None,
        });
        self.session.update(cx, |s, cx| s.select(selected, cx));
        let is_here = |place: &&ChangePlace| self.place.as_ref() == Some(&place.sheet);
        let place = change.places.iter().find(is_here).or(change.places.first());
        let Some(place) = place.cloned() else { return };
        if self.place.as_ref() != Some(&place.sheet) {
            self.place = Some(place.sheet.clone());
            self.show(cx);
        }
        let corner = |(x, y): (i64, i64)| Point2::new(Nm(x), Nm(y));
        let (min, max) = (corner(place.min_nm), corner(place.max_nm));
        for canvas in &self.canvases {
            canvas.update(cx, |c, cx| c.look_at(min, max, cx));
        }
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| t.step(by, cx));
    }

    fn sides_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let session = self.session.read(cx);
        let has_contexts = session.client().replica().contexts.contexts.len() > 1;
        let choice = |select: &Entity<Select>, wide: f32| div().w(px(wide)).child(select.clone());
        let looks = RadioGroup::new("diff-look", [t!("diff-overlay"), t!("diff-beside")])
            .horizontal()
            .selected(Some(usize::from(self.beside)))
            .on_change(cx.listener(|this, at: &usize, _, cx| this.set_beside(*at == 1, cx)));
        let is_board = self.place == Some(None);
        self.bar(cx)
            .child(choice(&self.choices.from, 230.))
            .when(has_contexts, |d| {
                d.child(choice(&self.choices.from_context, 130.))
            })
            .child(Label::new("→").muted())
            .child(choice(&self.choices.to, 230.))
            .when(has_contexts, |d| d.child(choice(&self.choices.to_context, 130.)))
            .child(div().w(px16(t.spacing.sm)))
            .child(looks)
            .child(choice(&self.choices.place, 150.))
            .when(is_board, |d| d.child(choice(&self.choices.layer, 130.)))
            .into_any_element()
    }

    fn bar(&self, cx: &App) -> gpui::Div {
        let t = theme(cx);
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px16(t.spacing.sm))
            .px(px16(t.spacing.md))
            .py(px16(t.spacing.xs))
            .border_b_1()
            .border_color(color(t.colors.border))
    }

    fn list_bar(&self, report: &DiffReport, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let count = self.rows.len();
        let at = self.table.read(cx).model().cursor();
        let place = match at {
            Some(at) if at < count => t!("diff-position", at = at + 1, count = count),
            _ => t!("diff-count", count = count),
        };
        let filters = Filter::ALL.map(|filter| {
            Button::new(filter.id(), filter.title())
                .ghost()
                .size(ButtonSize::Small)
                .selected(self.listed.filter == filter)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.listed.filter = filter;
                    this.fill(cx);
                }))
        });
        let step = |id, icon, title, by, cx: &mut Context<Self>| {
            IconButton::new(id, icon, title)
                .size(ButtonSize::Small)
                .disabled(count == 0)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.step(by, cx)))
        };
        let anew = solved(report);
        let legend = legend(t.appearance).map(|(word, tint)| {
            div()
                .flex()
                .items_center()
                .gap(px16(t.spacing.xs))
                .child(div().size(px(8.)).rounded(px(2.)).bg(color(tint)))
                .child(Label::new(word).size(LabelSize::Small).muted())
        });
        self.bar(cx)
            .child(step("diff-prev", IconName::ChevronUp, t!("diff-prev"), -1, cx))
            .child(step("diff-next", IconName::ChevronDown, t!("diff-next"), 1, cx))
            .child(Label::new(place).size(LabelSize::Small))
            .children(filters)
            .when(anew > 0, |d| {
                let switch = Switch::new("diff-anew", self.listed.solved)
                    .label(t!("diff-with-solved", count = anew))
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.listed.solved = *on;
                        this.fill(cx);
                    }));
                d.child(switch)
            })
            .child(div().flex_1())
            .children(legend)
            .into_any_element()
    }
}

impl Render for CompareView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.outdated && self.asked.is_none() {
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |this, cx| this.ask(cx)));
        }
        let t = theme(cx);
        let content = match self.report.clone() {
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(LoadingState::new(t!("diff-comparing")))
                .into_any_element(),
            Some(Err(why)) => EmptyState::new(IconName::GitBranch, t!("diff-none"))
                .hint(why)
                .into_any_element(),
            Some(Ok(report)) => div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.list_bar(&report, cx))
                .child(match report.changes.is_empty() {
                    true => EmptyState::new(IconName::CircleCheck, t!("diff-same")).into_any_element(),
                    false => div()
                        .flex_1()
                        .min_h_0()
                        .child(self.split.clone())
                        .into_any_element(),
                })
                .into_any_element(),
        };
        div()
            .id("compare")
            .role(gpui::Role::Group)
            .aria_label(Text::of("diff-title").shown())
            .size_full()
            .flex()
            .flex_col()
            .bg(color(t.colors.surface))
            .child(self.sides_bar(cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}
