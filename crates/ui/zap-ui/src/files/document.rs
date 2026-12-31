//! The pages of a Typst document. The editor server lays the document out and draws the pages; this view asks for the
//! ones in sight, again when something the document may show has changed, and leads from a place on a page to what made
//! it.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, Image,
    ImageFormat, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Point, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled, Subscription, Window, div, img,
    point, prelude::FluentBuilder as _, px,
};
use zap_base::diag::{LineCol, Location, Report};
use zap_protocol::document::{DocumentPages, DocumentPlace, TextPlace};
use zap_protocol::{FileData, Query, QueryResult, Reply, RequestId};

use crate::kit::{
    EmptyState, FocusRing as _, Icon, IconName, Label, LabelSize, LoadingState, ScrollArea, color, px16,
    severity_icon, theme, track_bounds,
};
use crate::model::document::{Sheets, next_picture, pdf_name, picture_width, zoomed};
use crate::model::{findings, names};
use crate::session::{Session, SessionEvent};

/// More problems than this are counted, not listed.
const PROBLEMS: usize = 6;

/// How far an arrow key scrolls.
const LINE: f32 = 60.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentEvent {
    /// Show the statement in the code: beside the document, or only where code is on screen already.
    Source { at: Location, beside: bool },
    /// Give the person this file.
    Save { name: String, data: FileData },
}

struct Picture {
    hash: String,
    width: i64,
    image: Arc<Image>,
}

pub struct DocumentView {
    session: Entity<Session>,
    path: String,
    laid: Option<DocumentPages>,
    /// Why the server gave no pages.
    failed: Option<SharedString>,
    asked: Option<RequestId>,
    /// Something changed after the question in flight was sent.
    stale: bool,
    pictures: BTreeMap<usize, Picture>,
    /// The page asked for, with the hash and width it will have.
    drawing: Option<(RequestId, usize)>,
    drawing_width: i64,
    /// A page the server could not draw is not asked for again until the document is laid out anew.
    undrawn: Option<SharedString>,
    /// The place asked for, and whether its source opens beside the document.
    placing: Option<(RequestId, bool)>,
    saving: Option<RequestId>,
    zoom: f32,
    /// The pages as they were laid out last.
    sheets: Sheets,
    /// The width of the window they were laid out for.
    shown_width: f32,
    scroll: ScrollHandle,
    view: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    _events: Subscription,
}

impl EventEmitter<DocumentEvent> for DocumentView {}

impl DocumentView {
    pub fn new(session: Entity<Session>, path: String, cx: &mut Context<Self>) -> DocumentView {
        let events = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| {
            this.session_event(event, cx);
        });
        cx.on_release(|this, cx| {
            for picture in std::mem::take(&mut this.pictures).into_values() {
                picture.image.release_asset(cx);
            }
        })
        .detach();
        let mut view = DocumentView {
            session,
            path,
            laid: None,
            failed: None,
            asked: None,
            stale: false,
            pictures: BTreeMap::new(),
            drawing: None,
            drawing_width: 0,
            undrawn: None,
            placing: None,
            saving: None,
            zoom: 1.0,
            sheets: Sheets::default(),
            shown_width: 0.0,
            scroll: ScrollHandle::new(),
            view: Rc::new(Cell::new(Bounds::default())),
            focus: cx.focus_handle(),
            _events: events,
        };
        view.ask(cx);
        view
    }

    /// Whether the pages are as wide as the window lets them.
    pub fn fits(&self) -> bool {
        (self.zoom - 1.0).abs() < f32::EPSILON
    }

    /// Whether there are pages, which a PDF can be made of.
    pub fn has_pages(&self) -> bool {
        self.laid.as_ref().is_some_and(|laid| !laid.pages.is_empty())
    }

    pub fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    /// Asks for the PDF, which comes as [`DocumentEvent::Save`].
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        self.saving = self.query(Query::DocumentPdf { path }, cx);
        cx.notify();
    }

    /// Zooms by `step` steps; 0 fits the pages into the window again.
    pub fn zoom_by(&mut self, step: isize, cx: &mut Context<Self>) {
        self.zoom = if step == 0 { 1.0 } else { zoomed(self.zoom, step) };
        cx.notify();
    }

    /// Lays the pages out for the window as it is; the middle of what is seen stays in the middle.
    fn arrange(&mut self) -> Sheets {
        let pages = self.laid.as_ref().map_or(&[][..], |laid| laid.pages.as_slice());
        let view = self.view.get().size;
        let (width, half_height) = (f32::from(view.width), f32::from(view.height) / 2.0);
        let sheets = Sheets::new(pages, width, self.zoom);
        let offset = self.scroll.offset();
        let (left, top) = (-f32::from(offset.x), -f32::from(offset.y));
        // At the very top a document stays at its top.
        if self.sheets != sheets {
            let half_width = self.shown_width / 2.0;
            let (x, y) = self.sheets.moved(left + half_width, top + half_height, &sheets);
            let y = if top <= 0.0 {
                0.0
            } else {
                (y - half_height).max(0.0)
            };
            let x = (x - width / 2.0).clamp(0.0, (sheets.width - width).max(0.0));
            self.scroll.set_offset(point(px(-x), px(-y)));
        }
        self.shown_width = width;
        self.sheets = sheets.clone();
        sheets
    }

    fn query(&self, query: Query, cx: &mut Context<Self>) -> Option<RequestId> {
        self.session.update(cx, |s, cx| s.query(query, cx))
    }

    /// Asks how the document is laid out; once more after the answer when the question is on its way already.
    fn ask(&mut self, cx: &mut Context<Self>) {
        self.stale = self.asked.is_some();
        if !self.stale {
            let path = self.path.clone();
            self.asked = self.query(Query::Document { path }, cx);
        }
    }

    fn session_event(&mut self, event: &SessionEvent, cx: &mut Context<Self>) {
        match event {
            SessionEvent::Synced => {
                // The answers to a connection that is gone never come.
                (self.asked, self.drawing, self.placing, self.saving) = (None, None, None, None);
                self.ask(cx);
            }
            SessionEvent::Changed { files, scenes, .. } if *scenes || !files.is_empty() => self.ask(cx),
            // A picture or a table it shows may be another one now.
            SessionEvent::Documents | SessionEvent::Contexts => self.ask(cx),
            SessionEvent::Answered { id, answer } => self.answered(*id, &answer.result, cx),
            SessionEvent::Replied {
                id,
                reply: Reply::Failed { message, .. },
            } => self.refused(*id, message, cx),
            _ => {}
        }
    }

    fn answered(&mut self, id: RequestId, result: &QueryResult, cx: &mut Context<Self>) {
        match result {
            QueryResult::Document(laid) if self.asked == Some(id) => {
                self.asked = None;
                self.failed = None;
                self.undrawn = None;
                // While somebody types, a document is wrong more often than not: its last pages stay.
                let kept = self
                    .laid
                    .take()
                    .map(|l| l.pages)
                    .filter(|_| laid.pages.is_empty());
                self.laid = Some(DocumentPages {
                    pages: kept.unwrap_or_else(|| laid.pages.clone()),
                    problems: laid.problems.clone(),
                });
                if self.stale {
                    self.ask(cx);
                }
            }
            QueryResult::DocumentPage(page) if self.drawing.is_some_and(|(asked, _)| asked == id) => {
                let Some((_, index)) = self.drawing.take() else {
                    return;
                };
                let image = Arc::new(Image::from_bytes(ImageFormat::PNG, page.png.0.clone()));
                image.claim_asset(cx);
                let picture = Picture {
                    hash: page.hash.clone(),
                    width: self.drawing_width,
                    image,
                };
                if let Some(old) = self.pictures.insert(index, picture) {
                    old.image.release_asset(cx);
                }
            }
            QueryResult::DocumentPlace(place) if self.placing.is_some_and(|(asked, _)| asked == id) => {
                let beside = self.placing.take().is_some_and(|(_, beside)| beside);
                self.show_place(place, beside, cx);
            }
            QueryResult::DocumentPdf(data) if self.saving == Some(id) => {
                self.saving = None;
                cx.emit(DocumentEvent::Save {
                    name: pdf_name(&self.path),
                    data: data.clone(),
                });
            }
            _ => return,
        }
        cx.notify();
    }

    /// The workspace says it in a toast too.
    fn refused(&mut self, id: RequestId, message: &str, cx: &mut Context<Self>) {
        if self.asked == Some(id) {
            self.asked = None;
            self.failed = Some(message.to_owned().into());
            if self.stale {
                self.ask(cx);
            }
        } else if self.drawing.is_some_and(|(asked, _)| asked == id) {
            self.drawing = None;
            self.undrawn = Some(message.to_owned().into());
        } else if self.placing.is_some_and(|(asked, _)| asked == id) {
            self.placing = None;
        } else if self.saving == Some(id) {
            self.saving = None;
        } else {
            return;
        }
        cx.notify();
    }

    /// Selects what lies at a place that was clicked and leads to the statement behind it.
    fn show_place(&mut self, place: &DocumentPlace, beside: bool, cx: &mut Context<Self>) {
        if let Some(path) = &place.path {
            let found = names::find(self.session.read(cx).client().replica(), path);
            if found.is_some() {
                self.session.update(cx, |s, cx| s.select(found, cx));
            }
        }
        if let Some(at) = place.statement.as_ref().or(place.document.as_ref()) {
            let at = location(at);
            cx.emit(DocumentEvent::Source { at, beside });
        }
    }

    fn clicked(&mut self, event: &ClickEvent, sheets: &Sheets, cx: &mut Context<Self>) {
        let at: Point<Pixels> = event.position() - self.scroll.bounds().origin - self.scroll.offset();
        let Some((index, x_um, y_um)) = sheets.at(at.x.into(), at.y.into()) else {
            return;
        };
        let beside = event.modifiers().alt || event.click_count() == 2;
        let query = Query::DocumentPlace {
            path: self.path.clone(),
            page: index as i64 + 1,
            x_um,
            y_um,
        };
        self.placing = self.query(query, cx).map(|id| (id, beside));
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        if !self.focus.is_focused(window) || modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        let (offset, end) = (self.scroll.offset(), self.scroll.max_offset().y);
        let page = self.view.get().size.height * 0.9;
        let y = match key.key.as_str() {
            "up" => offset.y + px(LINE),
            "down" => offset.y - px(LINE),
            "pageup" => offset.y + page,
            "pagedown" | "space" => offset.y - page,
            "home" => px(0.),
            "end" => -end,
            "+" | "=" => return self.zoom_by(1, cx),
            "-" => return self.zoom_by(-1, cx),
            "0" => return self.zoom_by(0, cx),
            _ => return,
        };
        self.scroll.set_offset(point(offset.x, y.clamp(-end, px(0.))));
        cx.stop_propagation();
        cx.notify();
    }

    /// Asks for the picture most needed, one at a time: the next is chosen where the person is by then.
    fn draw_next(&mut self, sheets: &Sheets, scale_factor: f32, cx: &mut Context<Self>) {
        let Some(laid) = &self.laid else { return };
        if self.drawing.is_some() || self.undrawn.is_some() || self.view.get().size.width <= px(0.) {
            return;
        }
        let sight = sheets.in_sight(
            (-self.scroll.offset().y).into(),
            self.view.get().size.height.into(),
        );
        let wanted = |index: usize| {
            let shown = sheets.slots.get(index).map_or(0.0, |slot| slot.width);
            picture_width(shown, scale_factor)
        };
        let has = |index: usize| {
            let picture = self.pictures.get(&index)?;
            Some((picture.hash.clone(), picture.width))
        };
        let next = next_picture(&laid.pages, sight.clone(), wanted, has);
        // Pictures are large: those far from the window go.
        let near = sight.start.saturating_sub(3)..sight.end.saturating_add(3).min(laid.pages.len());
        let far: Vec<usize> = self
            .pictures
            .keys()
            .copied()
            .filter(|i| !near.contains(i))
            .collect();
        let Some(index) = next else {
            return self.forget(&far, cx);
        };
        let width = wanted(index);
        let query = Query::DocumentPage {
            path: self.path.clone(),
            page: index as i64 + 1,
            width: Some(width),
        };
        self.drawing = self.query(query, cx).map(|id| (id, index));
        self.drawing_width = width;
        self.forget(&far, cx);
    }

    fn forget(&mut self, pages: &[usize], cx: &mut Context<Self>) {
        for picture in pages.iter().filter_map(|index| self.pictures.remove(index)) {
            picture.image.release_asset(cx);
        }
    }

    fn page(&self, index: usize, sheets: &Sheets, cx: &App) -> Option<AnyElement> {
        let t = theme(cx);
        let slot = sheets.slots.get(index)?;
        let picture = self.pictures.get(&index).map(|p| p.image.clone());
        let name = t!("document-page", page = index + 1, count = sheets.slots.len());
        Some(
            div()
                .id(("page", index))
                .role(gpui::Role::Image)
                .aria_label(name)
                .absolute()
                .top(px(slot.top))
                .left(px(sheets.left(slot)))
                .w(px(slot.width))
                .h(px(slot.height))
                // Paper is white in a dark window too.
                .bg(gpui::white())
                .border_1()
                .border_color(color(t.colors.border))
                .when_some(picture, |d, picture| d.child(img(picture).size_full()))
                .into_any_element(),
        )
    }

    fn problem(&self, index: usize, report: &Report, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let severity = findings::severity(report.severity);
        let at = report.location.clone().filter(|at| at.start.is_some());
        let place = at.as_ref().and_then(|at| {
            let start = at.start.as_ref()?;
            Some(format!("{}:{}", at.file, start.line + 1))
        });
        let mut words = report.message.clone();
        for hint in &report.hints {
            words.push_str(" · ");
            words.push_str(hint);
        }
        let row = div()
            .id(("problem", index))
            .flex()
            .items_center()
            .gap(px16(t.spacing.sm))
            .aria_label(format!("{}: {words}", severity.label()))
            .child(
                Icon::new(severity_icon(severity))
                    .size(14)
                    .color(t.severity(severity).fg),
            )
            .child(div().min_w_0().child(Label::new(words).size(LabelSize::Small)))
            .children(place.map(|place| Label::new(place).size(LabelSize::Small).muted()));
        match at {
            Some(at) => row
                .role(gpui::Role::Button)
                .tab_index(0)
                .focus_ring(&t)
                .cursor_pointer()
                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    let at = at.clone();
                    cx.emit(DocumentEvent::Source { at, beside: true });
                }))
                .into_any_element(),
            None => row.role(gpui::Role::Label).into_any_element(),
        }
    }
}

fn location(place: &TextPlace) -> Location {
    let start = LineCol {
        line: place.line,
        column: place.column,
    };
    Location {
        file: place.file.clone(),
        start: Some(start),
        end: None,
        start_byte: 0,
        end_byte: 0,
    }
}

impl Focusable for DocumentView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DocumentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let sheets = self.arrange();
        self.draw_next(&sheets, window.scale_factor(), cx);
        let problems = self
            .laid
            .as_ref()
            .map_or(&[][..], |laid| laid.problems.as_slice());
        let more = problems.len().saturating_sub(PROBLEMS);
        let problems: Vec<Report> = problems.iter().take(PROBLEMS).cloned().collect();
        let problems: Vec<AnyElement> = problems
            .iter()
            .enumerate()
            .map(|(i, report)| self.problem(i, report, cx))
            .collect();
        let why = self.failed.clone().or_else(|| self.undrawn.clone());
        let content = if sheets.slots.is_empty() {
            let state = match (&why, &self.laid) {
                (Some(why), _) => EmptyState::new(IconName::CircleAlert, t!("document-not-shown"))
                    .hint(why.clone())
                    .into_any_element(),
                (None, Some(_)) => {
                    EmptyState::new(IconName::CircleAlert, t!("document-errors")).into_any_element()
                }
                (None, None) => LoadingState::new(t!("document-laying-out")).into_any_element(),
            };
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(state)
                .into_any_element()
        } else {
            let shown: Vec<AnyElement> = (0..sheets.slots.len())
                .filter_map(|index| self.page(index, &sheets, cx))
                .collect();
            let area = div()
                .id("pages")
                .relative()
                .flex_none()
                .w(px(sheets.width))
                .h(px(sheets.height))
                .children(shown)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.focus.focus(window, cx);
                    this.clicked(event, &sheets, cx);
                }));
            ScrollArea::new("document-scroll")
                .both_ways()
                .track_scroll(&self.scroll)
                .child(area)
                .into_any_element()
        };
        div()
            .id("document")
            .role(gpui::Role::Document)
            .aria_label(self.path.clone())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.key(event, window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(color(t.colors.background))
            .when(!problems.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px16(t.spacing.xs))
                        .px(px16(t.spacing.md))
                        .py(px16(t.spacing.sm))
                        .bg(color(t.colors.surface))
                        .border_b_1()
                        .border_color(color(t.colors.border))
                        .children(problems)
                        .when(more > 0, |d| {
                            let text = t!("document-more-problems", count = more);
                            d.child(Label::new(text).size(LabelSize::Small).muted())
                        }),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(track_bounds(self.view.clone()).absolute().size_full())
                    .child(content),
            )
    }
}
