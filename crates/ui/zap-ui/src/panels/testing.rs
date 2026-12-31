//! The tests panel: the tests of the project with their runs, the curves of the chosen run with its assertions marked on
//! them, and the nets that are probed. Once the tests ran they follow every change of the design.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement as _,
    Styled, Subscription, Window, div,
};
use zap_base::diag::Location;
use zap_protocol::testing::{AssertionInfo, TestInfo, TestReport, TestRun};
use zap_protocol::{Query, QueryResult, Reply, RequestId};

use super::{PanelEvent, WaveView};
use crate::i18n::{Text, said};
use crate::kit::{
    Button, ButtonSize, ColorSwatch, EmptyState, IconButton, IconName, Label, LabelSize, LoadingState,
    ScrollArea, SeverityBadge, color, px16, theme,
};
use crate::model::findings::tested;
use crate::model::waves::{Plot, arguments, courses, first, named, nets, severity, title, word};
use crate::session::{Session, SessionEvent};

pub struct TestsPanel {
    session: Entity<Session>,
    focus: FocusHandle,
    waves: Entity<WaveView>,
    /// The last answer, or why there is none.
    report: Option<Result<Rc<TestReport>, SharedString>>,
    asked: Option<RequestId>,
    /// Something changed since they were asked for.
    outdated: bool,
    /// Somebody ran them: from then on they follow the design.
    follows: bool,
    /// The test by its name and the place of its run; the first that says something without one.
    chosen: Option<(String, usize)>,
    /// What to choose once they ran: a test and the number of its run.
    wanted: Option<(Option<String>, Option<usize>)>,
    /// Of a run that simulates several times, which.
    course: usize,
    /// The assertion that is picked out on the curves.
    picked: Option<usize>,
    are_notes_open: bool,
    _subscription: Subscription,
}

impl EventEmitter<PanelEvent> for TestsPanel {}

impl Focusable for TestsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TestsPanel {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> TestsPanel {
        let subscription = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::Synced | SessionEvent::Contexts | SessionEvent::Probes => this.follow(cx),
            SessionEvent::Changed { files, .. } if !files.is_empty() => this.follow(cx),
            SessionEvent::Answered { id, answer } if this.asked == Some(*id) => {
                this.asked = None;
                if let QueryResult::Tests(report) = &answer.result {
                    this.answered(report.clone(), cx);
                }
            }
            SessionEvent::Replied { id, reply } if this.asked == Some(*id) => {
                this.asked = None;
                if let Reply::Failed { message, .. } = reply {
                    this.report = Some(Err(said(message)));
                }
                cx.notify();
            }
            SessionEvent::Language | SessionEvent::Closed => cx.notify(),
            _ => {}
        });
        TestsPanel {
            waves: cx.new(|cx| WaveView::new(session.clone(), false, cx)),
            session,
            focus: cx.focus_handle().tab_stop(true),
            report: None,
            asked: None,
            outdated: false,
            follows: false,
            chosen: None,
            wanted: None,
            course: 0,
            picked: None,
            are_notes_open: false,
            _subscription: subscription,
        }
    }

    /// Runs the tests, and from then on after every change.
    pub fn run(&mut self, cx: &mut Context<Self>) {
        self.follows = true;
        self.follow(cx);
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        if !self.follows {
            return;
        }
        self.outdated = true;
        if self.asked.is_none() {
            let probes = self.session.read(cx).probes().to_vec();
            let query = Query::Tests {
                name: None,
                probes: (!probes.is_empty()).then_some(probes),
            };
            self.asked = self.session.update(cx, |s, cx| s.query(query, cx));
            self.outdated = self.asked.is_none();
        }
        cx.notify();
    }

    fn answered(&mut self, report: TestReport, cx: &mut Context<Self>) {
        self.report = Some(Ok(Rc::new(report)));
        if let Some((test, run)) = self.wanted.take() {
            self.choose(test.as_deref(), run, cx);
        }
        self.show(cx);
        if self.outdated {
            self.follow(cx);
        }
    }

    /// Shows the run of a test, the first of both that says something where they are not named; runs the tests first if
    /// nobody did.
    pub fn show_run(&mut self, test: Option<&str>, run: Option<usize>, cx: &mut Context<Self>) {
        if test.is_none() && run.is_none() && matches!(self.report, Some(Ok(_))) {
            return;
        }
        // Of the test that is shown, where only a run is named.
        let shown = self.chosen.as_ref().map(|c| c.0.clone());
        let test = test.map(str::to_owned).or(shown);
        self.choose(test.as_deref(), run, cx);
    }

    fn choose(&mut self, test: Option<&str>, run: Option<usize>, cx: &mut Context<Self>) {
        let Some(Ok(report)) = &self.report else {
            self.wanted = Some((test.map(str::to_owned), run));
            return self.run(cx);
        };
        if let Some((test, run)) = named(report, test, run) {
            let name = report.tests[test].name.clone();
            self.pick_run(name, run, cx);
        }
    }

    fn pick_run(&mut self, test: String, run: usize, cx: &mut Context<Self>) {
        self.chosen = Some((test, run));
        self.course = 0;
        self.picked = None;
        self.show(cx);
    }

    /// The places of the shown test and run.
    fn at(&self, report: &TestReport) -> (usize, usize) {
        let chosen = self.chosen.as_ref().and_then(|(name, run)| {
            let test = report.tests.iter().position(|t| t.name == *name)?;
            (*run < report.tests[test].runs.len()).then_some((test, *run))
        });
        chosen.unwrap_or_else(|| first(report))
    }

    /// Hands the curves of the chosen run to the viewers.
    fn show(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(report)) = &self.report else { return };
        let at = self.at(report);
        let run = report.tests.get(at.0).and_then(|t| t.runs.get(at.1));
        let plot = run.map(|run| {
            let all = courses(run);
            let course = all.get(self.course).or(all.first()).copied().unwrap_or(0);
            let mut plot = Plot::new(title(report, at), run, course);
            plot.picked = self.picked;
            Rc::new(plot)
        });
        let nets = nets(Some(report), self.session.read(cx).probes());
        self.session.update(cx, |s, cx| s.show_plot(plot, nets, cx));
        cx.notify();
    }

    fn reveal(location: &Location) -> PanelEvent {
        let (line, column) = location.start.map_or((0, 0), |s| (s.line, s.column));
        PanelEvent::Reveal {
            file: location.file.clone(),
            line,
            column,
        }
    }

    fn head(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let summary = match &self.report {
            _ if self.asked.is_some() => Some(t!("tests-running")),
            Some(Ok(report)) => Some(tested(report).2),
            _ => None,
        };
        div()
            .flex()
            .items_center()
            .gap(px16(t.spacing.sm))
            .child(
                Button::new("tests-run", t!("tests-run"))
                    .icon(IconName::Play)
                    .size(ButtonSize::Small)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.run(cx))),
            )
            .children(summary.map(|s| Label::new(s).size(LabelSize::Small).muted()))
            .into_any_element()
    }

    /// The probed nets, each with its color and a way to take the probe off.
    fn probes(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme(cx);
        let session = self.session.read(cx);
        let probed: Vec<_> = session
            .probes()
            .iter()
            .map(|net| {
                let name = session.drawn_net(net).map_or(net, |n| &n.name);
                (net.clone(), name.clone(), session.net_color(net, t.appearance))
            })
            .collect();
        if probed.is_empty() {
            return None;
        }
        let chips = probed.into_iter().enumerate().map(|(i, (net, name, c))| {
            let remove = t!("probe-remove", net = name);
            div()
                .flex()
                .items_center()
                .gap(px16(t.spacing.xxs))
                .children(c.map(|c| ColorSwatch::new(c).size(10)))
                .child(Label::new(name).size(LabelSize::Small))
                .child(
                    IconButton::new(("probe-remove", i), IconName::X, remove)
                        .size(ButtonSize::Small)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.session
                                .update(cx, |s, cx| s.probe_net(&net, Some(false), cx));
                        })),
                )
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px16(t.spacing.sm))
                .child(Label::new(t!("probes")).size(LabelSize::Small).muted())
                .children(chips)
                .into_any_element(),
        )
    }

    fn test(
        &self,
        index: usize,
        test: &TestInfo,
        shown: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = theme(cx);
        let name = test.name.clone();
        let is_open = shown.is_some();
        let mut rows =
            vec![
                div()
                    .flex()
                    .items_center()
                    .gap(px16(t.spacing.sm))
                    .child(
                        Button::new(("test", index), test.name.clone())
                            .size(ButtonSize::Small)
                            .selected(is_open)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.pick_run(name.clone(), 0, cx)
                            })),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            Label::new(t!("tests-for", module = test.subject))
                                .size(LabelSize::Small)
                                .muted(),
                        ),
                    )
                    .child(SeverityBadge::new(severity(test.outcome)).label(word(test.outcome)))
                    .children(
                        test.location
                            .clone()
                            .map(|at| self.code(("test-code", index), at, cx)),
                    )
                    .into_any_element(),
            ];
        if is_open && test.runs.len() > 1 {
            let runs = test.runs.iter().enumerate().map(|(i, run)| {
                let name = test.name.clone();
                let icon = crate::kit::severity_icon(severity(run.outcome));
                Button::new(("test-run", i), arguments(run, i))
                    .icon(icon)
                    .size(ButtonSize::Small)
                    .selected(shown == Some(i))
                    .name(format!("{}, {}", arguments(run, i), word(run.outcome)))
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_run(name.clone(), i, cx)),
                    )
            });
            rows.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px16(t.spacing.xxs))
                    .children(runs)
                    .into_any_element(),
            );
        }
        if let Some(run) = shown.and_then(|i| test.runs.get(i)) {
            rows.extend(self.shown_run(run, cx));
        }
        rows
    }

    fn code(&self, id: impl Into<gpui::ElementId>, at: Location, cx: &mut Context<Self>) -> IconButton {
        IconButton::new(id, IconName::CodeXml, t!("tests-code"))
            .size(ButtonSize::Small)
            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(Self::reveal(&at))))
    }

    fn shown_run(&self, run: &TestRun, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme(cx);
        let mut rows = Vec::new();
        let all = courses(run);
        if all.len() > 1 {
            let buttons = (0..all.len()).map(|i| {
                Button::new(("test-course", i), t!("tests-course", number = i + 1))
                    .size(ButtonSize::Small)
                    .selected(self.course == i)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.course = i;
                        this.show(cx);
                    }))
            });
            rows.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px16(t.spacing.xxs))
                    .children(buttons)
                    .into_any_element(),
            );
        }
        if !all.is_empty() {
            rows.push(self.waves.clone().into_any_element());
            rows.push(
                div()
                    .flex()
                    .child(
                        Button::new("waves-larger", t!("waves-larger"))
                            .icon(IconName::Waveform)
                            .size(ButtonSize::Small)
                            .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::Waves))),
                    )
                    .into_any_element(),
            );
        }
        let unseen = run.unseen.iter().map(|why| {
            Label::new(said(why))
                .size(LabelSize::Small)
                .color(t.severity(crate::theme::Severity::Warning).fg)
                .into_any_element()
        });
        rows.extend(unseen);
        let assertions = run.assertions.iter().enumerate();
        rows.extend(assertions.map(|(i, a)| self.assertion(i, a, cx)));
        if !run.notes.is_empty() {
            rows.push(
                Button::new("test-notes", t!("tests-notes", count = run.notes.len()))
                    .ghost()
                    .size(ButtonSize::Small)
                    .expanded(self.are_notes_open)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.are_notes_open = !this.are_notes_open;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if self.are_notes_open {
            let notes = run.notes.iter();
            rows.extend(notes.map(|n| {
                Label::new(said(n))
                    .size(LabelSize::Small)
                    .muted()
                    .into_any_element()
            }));
        }
        rows
    }

    fn assertion(&self, index: usize, assertion: &AssertionInfo, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let is_picked = self.picked == Some(index);
        // One line of the engine joins several.
        let measured = assertion.measured.iter().flat_map(|m| m.split("; "));
        let lines = measured.map(|line| Label::new(said(line)).size(LabelSize::Small).muted());
        let causes = assertion.causes.iter();
        let causes = causes.map(|why| Label::new(said(why)).size(LabelSize::Small));
        div()
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xxs))
            .pt(px16(t.spacing.xs))
            .border_t_1()
            .border_color(color(t.colors.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px16(t.spacing.xs))
                    .child(SeverityBadge::new(severity(assertion.outcome)).label(word(assertion.outcome)))
                    .child(div().flex_1())
                    .when(!assertion.marks.is_empty(), |d| {
                        d.child(
                            IconButton::new(("assertion-mark", index), IconName::Eye, t!("tests-mark"))
                                .size(ButtonSize::Small)
                                .selected(is_picked)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.picked = (this.picked != Some(index)).then_some(index);
                                    this.show(cx);
                                })),
                        )
                    })
                    .children(
                        assertion
                            .location
                            .clone()
                            .map(|at| self.code(("assertion-code", index), at, cx)),
                    ),
            )
            .child(
                div()
                    .font_family(t.text.mono_family)
                    .child(Label::new(assertion.text.clone()).size(LabelSize::Small)),
            )
            .children(lines)
            .children(causes)
            .into_any_element()
    }

    fn list(&self, report: &TestReport, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if report.tests.is_empty() || report.tests.iter().all(|t| t.runs.is_empty()) {
            let (severity, title, body) = tested(report);
            let empty = EmptyState::new(crate::kit::severity_icon(severity), title).hint(body);
            return vec![empty.into_any_element()];
        }
        let shown = self.at(report);
        let tests = report.tests.iter().enumerate();
        tests
            .flat_map(|(i, test)| self.test(i, test, (i == shown.0).then_some(shown.1), cx))
            .collect()
    }
}

impl Render for TestsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let mut content = vec![self.head(cx)];
        content.extend(self.probes(cx));
        match self.report.clone() {
            None if self.asked.is_some() => {
                content.push(LoadingState::new(t!("tests-running")).into_any_element());
            }
            None => content.push(
                EmptyState::new(IconName::Waveform, t!("tests-not-yet"))
                    .hint(t!("tests-not-yet-hint"))
                    .into_any_element(),
            ),
            Some(Err(why)) => content.push(
                EmptyState::new(IconName::CircleAlert, t!("tests-none-ran"))
                    .hint(why)
                    .into_any_element(),
            ),
            Some(Ok(report)) => content.extend(self.list(&report, cx)),
        }
        let rows = content.into_iter().map(|part| {
            div()
                .px(px16(t.spacing.md))
                .py(px16(t.spacing.xs))
                .child(part)
                .into_any_element()
        });
        div()
            .id("tests")
            .role(gpui::Role::Group)
            .aria_label(Text::of("panel-tests").shown())
            .track_focus(&self.focus)
            .size_full()
            .child(ScrollArea::new("tests-scroll").children(rows))
    }
}
