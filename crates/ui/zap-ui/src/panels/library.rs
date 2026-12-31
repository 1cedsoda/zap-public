//! The parts view: a search over the components of the project, its packages and std, the libraries on this machine and
//! real parts, and the page of the one that is chosen: symbol, land pattern, body, pins, parameters and offers. "Use"
//! takes it into the hand; a part that the project does not have is taken into the project first. The server searches and
//! makes the page (`query.parts`, `query.part`), the same as for agents.

use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Image, ImageFormat,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div, img, px,
};
use zap_client::edit::{PlaceDraft, name_prefix};
use zap_protocol::command::CommandId;
use zap_protocol::parts::{PartHit, PartKind, PartPage};
use zap_protocol::registry::Args;
use zap_protocol::{Query, QueryResult, Reply, RequestId};

use super::PanelEvent;
use crate::i18n::Text;
use crate::kit::{
    Button, CheckState, Checkbox, IconName, InputEvent, Label, LabelSize, ListEvent, ListItem, Select,
    SelectEvent, SelectOption, TextInput, VirtualList, px16, theme,
};
use crate::model::findings::headed;
use crate::model::insert::{self, Filter};
use crate::session::{Session, SessionEvent};

/// How many pixels wide and high a drawing is painted, before it is scaled to the panel: at its own size a part would be a
/// few pixels.
const PAINTED: (f64, f64) = (720.0, 480.0);

/// `svg` in the middle of a sheet of the proportions of [`PAINTED`]. An image takes its height from its proportions, so
/// all of them are as high in the panel, and none is cut.
fn enlarged(svg: &str) -> String {
    let sized = || {
        let (head, rest) = svg.split_once(" viewBox=\"")?;
        let (view, rest) = rest.split_once('"')?;
        let (_, rest) = rest.split_once('>')?;
        let view: Option<Vec<f64>> = view.split(' ').map(|n| n.parse().ok()).collect();
        let [x, y, w, h] = view?[..] else { return None };
        let (wide, high) = PAINTED;
        // How much of the drawing a painted pixel shows.
        let pixel = (w / wide).max(h / high);
        let (w_all, h_all) = (wide * pixel, high * pixel);
        let (x, y) = (x - (w_all - w) / 2.0, y - (h_all - h) / 2.0);
        (pixel.is_normal() && !head.contains('>')).then(|| {
            format!("{head} viewBox=\"{x} {y} {w_all} {h_all}\" width=\"{wide}\" height=\"{high}\">{rest}")
        })
    };
    sized().unwrap_or_else(|| svg.to_owned())
}
struct Drawings {
    symbol: Option<Arc<Image>>,
    footprint: Option<Arc<Image>>,
    body: Option<Arc<Image>>,
}

impl Drawings {
    fn of(page: &PartPage, cx: &mut App) -> Drawings {
        let mut image = |svg: &Option<String>| {
            let svg = svg.as_ref()?;
            let image = Arc::new(Image::from_bytes(ImageFormat::SVG, enlarged(svg).into_bytes()));
            image.claim_asset(cx);
            Some(image)
        };
        Drawings {
            symbol: image(&page.symbol),
            footprint: image(&page.footprint),
            body: page.body.as_ref().and_then(|body| image(&body.drawing)),
        }
    }

    fn release(self, cx: &mut App) {
        for image in [self.symbol, self.footprint, self.body].into_iter().flatten() {
            image.release_asset(cx);
        }
    }
}

pub struct LibraryPanel {
    session: Entity<Session>,
    input: Entity<TextInput>,
    source: Entity<Select>,
    package: Entity<TextInput>,
    price: Entity<TextInput>,
    in_stock: bool,
    /// The sources of the choice behind "everywhere".
    sources: Vec<String>,
    list: Entity<VirtualList>,
    hits: Vec<PartHit>,
    total: u32,
    missing: Vec<String>,
    /// What a real part is asked for, where the words are a part as a source has it.
    like: Option<String>,
    failed: Option<SharedString>,
    asked: Option<RequestId>,
    page: Option<(PartPage, Drawings)>,
    asked_page: Option<RequestId>,
    /// The part that is being taken into the project, to be placed when it is there.
    adding: Option<(RequestId, PlaceDraft)>,
    /// The last request that was refused: the panel says why, and nobody else has to.
    refused: Option<RequestId>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for LibraryPanel {}

impl Focusable for LibraryPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl LibraryPanel {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> LibraryPanel {
        let mut field =
            |hint: &'static str, label: &'static str, icon: Option<IconName>, cx: &mut Context<Self>| {
                cx.new(|cx| {
                    let input = TextInput::new(window, cx)
                        .placeholder(Text::of(hint), window, cx)
                        .label(Text::of(label), cx);
                    match icon {
                        Some(icon) => input.leading_icon(icon),
                        None => input,
                    }
                })
            };
        let input = field("library-hint", "library-filter", Some(IconName::Search), cx);
        let package = field("library-package-hint", "library-package", None, cx);
        let price = field("library-price-hint", "library-price", None, cx);
        let source = cx.new(|cx| Select::new(Vec::new(), None, cx).label(Text::of("library-source")));
        let list = cx.new(|cx| VirtualList::new("library", Vec::new(), cx).label(Text::of("library-list")));
        let mut subscriptions: Vec<Subscription> = [&input, &package, &price]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |this: &mut Self, _, event: &InputEvent, cx| {
                    if *event == InputEvent::Changed {
                        this.ask(cx);
                    }
                })
            })
            .collect();
        subscriptions.extend([
            cx.subscribe(&source, |this, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(_) = event;
                this.ask(cx);
            }),
            cx.subscribe(&list, |this, list, event: &ListEvent, cx| match event {
                ListEvent::Activated(i) => {
                    this.open(*i, cx);
                }
                _ => {
                    if let Some(i) = list.read(cx).selected() {
                        this.open(i, cx);
                    }
                }
            }),
            cx.subscribe(&session, Self::session_event),
        ]);
        let mut panel = LibraryPanel {
            session,
            input,
            source,
            package,
            price,
            in_stock: false,
            sources: Vec::new(),
            list,
            hits: Vec::new(),
            total: 0,
            missing: Vec::new(),
            like: None,
            failed: None,
            asked: None,
            page: None,
            asked_page: None,
            adding: None,
            refused: None,
            _subscriptions: subscriptions,
        };
        panel.set_sources(Vec::new(), cx);
        panel
    }

    fn session_event(&mut self, _: Entity<Session>, event: &SessionEvent, cx: &mut Context<Self>) {
        match event {
            SessionEvent::Synced => self.ask(cx),
            SessionEvent::Language => self.set_sources(self.sources.clone(), cx),
            SessionEvent::Answered { id, answer } if Some(*id) == self.asked => {
                self.asked = None;
                if let QueryResult::Parts(found) = &answer.result {
                    self.hits.clone_from(&found.hits);
                    self.total = found.total;
                    self.missing.clone_from(&found.missing);
                    self.refresh(cx);
                }
            }
            SessionEvent::Answered { id, answer } if Some(*id) == self.asked_page => {
                self.asked_page = None;
                if let QueryResult::Part(page) = &answer.result {
                    let drawings = Drawings::of(page, cx);
                    if let Some((_, old)) = self.page.replace(((**page).clone(), drawings)) {
                        old.release(cx);
                    }
                    cx.notify();
                }
            }
            SessionEvent::Replied { id, reply } => self.replied(*id, reply, cx),
            _ => {}
        }
    }

    fn replied(&mut self, id: RequestId, reply: &Reply, cx: &mut Context<Self>) {
        let failed = match reply {
            Reply::Failed { code, message, .. } => {
                Some(headed(self.session.read(cx).headlines(), code, message).into())
            }
            _ => None,
        };
        let adding = self.adding.as_ref().map(|(asked, _)| *asked);
        if failed.is_some() && [self.asked, self.asked_page, adding].contains(&Some(id)) {
            self.refused = Some(id);
        }
        if Some(id) == self.asked {
            // Half a price or half a part while somebody types.
            self.asked = None;
            self.hits.clear();
            self.total = 0;
            self.failed = failed;
            self.refresh(cx);
        } else if Some(id) == self.asked_page {
            self.asked_page = None;
            self.failed = failed;
            cx.notify();
        } else if let Some((_, draft)) = self.adding.take_if(|(asked, _)| *asked == id) {
            // As a proposal it is no part of the project yet.
            if matches!(reply, Reply::Done { .. }) {
                cx.emit(PanelEvent::Place(draft));
                // It is one of the project's now.
                self.ask(cx);
            }
            self.failed = failed;
            cx.notify();
        }
    }

    /// Whether the panel itself says why `id` was refused.
    pub fn has_told(&self, id: RequestId) -> bool {
        self.refused == Some(id)
    }

    /// Without a page there is nothing to use: what is shown is always what is chosen.
    fn close_page(&mut self, cx: &mut Context<Self>) {
        self.asked_page = None;
        if let Some((_, drawings)) = self.page.take() {
            drawings.release(cx);
        }
    }
    /// The choice of the source: everywhere, or one of `sources`.
    fn set_sources(&mut self, sources: Vec<String>, cx: &mut Context<Self>) {
        let chosen = self.chosen_source(cx);
        let all = SelectOption::new("", t!("library-everywhere"));
        let each = sources.iter().map(|s| SelectOption::new(s.clone(), s.clone()));
        let options = std::iter::once(all).chain(each).collect();
        let at = chosen.and_then(|c| sources.iter().position(|s| *s == c));
        self.sources = sources;
        let at = at.map_or(0, |at| at + 1);
        self.source
            .update(cx, |s, cx| s.set_options(options, Some(at), cx));
    }

    fn chosen_source(&self, cx: &App) -> Option<String> {
        let at = self.source.read(cx).selected()?.checked_sub(1)?;
        self.sources.get(at).cloned()
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let filter = Filter {
            words: self.input.read(cx).text(cx).to_string(),
            source: self.chosen_source(cx),
            package: self.package.read(cx).text(cx).to_string(),
            price: self.price.read(cx).text(cx).to_string(),
            in_stock: self.in_stock,
        };
        let query = filter.query();
        self.like = match &query {
            Query::Parts { like, .. } => like.clone(),
            _ => None,
        };
        self.failed = None;
        self.close_page(cx);
        self.asked = self.session.update(cx, |s, cx| s.query(query, cx));
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        // Sources stay in the choice once they were seen: a search in one of them finds no other.
        let mut sources = self.sources.clone();
        for hit in &self.hits {
            if !sources.contains(&hit.source) {
                sources.push(hit.source.clone());
            }
        }
        if sources != self.sources {
            self.set_sources(sources, cx);
        }
        let items = self.hits.iter().map(|hit| {
            let icon = match hit.kind {
                PartKind::Part => IconName::Cpu,
                PartKind::Package => IconName::Layers,
            };
            ListItem::new(format!("{} {}", hit.source, hit.id), hit.name.clone())
                .icon(icon)
                .detail(insert::detail(hit))
        });
        let items = items.collect();
        self.list.update(cx, |l, cx| {
            l.select(None, cx);
            l.set_items(items, cx);
        });
        cx.notify();
    }

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.hits.get(index) else {
            return;
        };
        let is_shown = |(page, _): &(PartPage, Drawings)| {
            (&page.hit.source, &page.hit.id) == (&hit.source, &hit.id) && page.hit.available == hit.available
        };
        if self.page.as_ref().is_some_and(is_shown) {
            return;
        }
        let query = Query::Part {
            source: hit.source.clone(),
            id: hit.id.clone(),
            like: self.like.clone(),
            quantity: None,
            drawings: Some(true),
        };
        self.failed = None;
        self.close_page(cx);
        self.asked_page = self.session.update(cx, |s, cx| s.query(query, cx));
        cx.notify();
    }

    /// Takes the part of the page into the hand; first into the project where it is not there yet.
    fn use_part(&mut self, cx: &mut Context<Self>) {
        let Some((page, _)) = &self.page else { return };
        let Some(component) = page.import.clone() else {
            return;
        };
        if page.hit.available
            && page.hit.arguments.is_empty()
            && let Some(entry) = page.hit.component().filter(insert::has_open_params)
        {
            cx.emit(PanelEvent::Insert(Box::new(entry)));
            return;
        }
        let name = self.session.read(cx).client().next_name(&name_prefix(&component));
        let args = page.hit.arguments.clone().into_iter().collect();
        let draft = PlaceDraft {
            component,
            name,
            args,
        };
        if page.hit.available {
            cx.emit(PanelEvent::Place(draft));
            return;
        }
        let args: Args = [
            ("source".to_owned(), page.hit.source.clone().into()),
            ("id".to_owned(), page.hit.id.clone().into()),
        ]
        .into();
        let asked = self
            .session
            .update(cx, |s, cx| s.perform(CommandId::AddPart, &args, cx));
        self.adding = asked.map(|id| (id, draft));
        cx.notify();
    }

    fn details(&self, page: &PartPage, drawings: &Drawings, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let small = |text: String| Label::new(text).size(LabelSize::Small);
        let title = |key: SharedString| Label::new(key).size(LabelSize::Small).muted();
        let drawing = |id: &'static str, name: SharedString, image: &Option<Arc<Image>>| {
            image.clone().map(|image| {
                div()
                    .id(id)
                    .role(gpui::Role::Image)
                    .aria_label(name)
                    .flex_none()
                    .w_full()
                    // Without a ratio of its own, an image as wide as its parent is as high as it was painted.
                    .child(img(image).w_full().aspect_ratio((PAINTED.0 / PAINTED.1) as f32))
            })
        };
        let hit = &page.hit;
        let writer = CommandId::InsertPart.allowed(self.session.read(cx).role());
        let use_label = match hit.available {
            true => t!("library-use"),
            false => t!("library-add-use"),
        };
        let bought = hit
            .manufacturer
            .iter()
            .zip(&hit.mpn)
            .map(|(m, n)| format!("{m} {n}"));
        let body = page.body.as_ref().map(|b| {
            let um = |nm: i64| (nm + 500).div_euclid(1000);
            let mm = |nm: i64| format!("{}.{:03} mm", um(nm) / 1000, um(nm) % 1000);
            let size = format!("{} × {} × {}", mm(b.width_nm), mm(b.depth_nm), mm(b.height_nm));
            match b.is_model {
                true => t!("library-body-model", size = size),
                false => t!("library-body", size = size),
            }
        });
        let pins = page
            .pins
            .iter()
            .map(|p| format!("{}  →  {}", p.name, p.pads.join(", ")));
        let notes = page.notes.iter().map(|note| crate::i18n::said(note).to_string());
        let values = page.values.iter().map(|(name, value)| format!("{name}: {value}"));
        let offers = hit.offers.iter().map(|o| {
            let price = o
                .price
                .as_ref()
                .map_or_else(|| "–".to_owned(), |p| format!("{p} {}", o.currency));
            t!(
                "library-offer",
                distributor = o.distributor,
                sku = o.sku,
                stock = o.stock,
                price = price
            )
        });
        let section =
            |id: &'static str, name: SharedString, lines: Vec<String>| {
                (!lines.is_empty()).then(|| {
                    let lines = lines.into_iter().enumerate();
                    div().flex().flex_col().child(title(name)).children(
                        lines.map(move |(i, line)| Label::new(line).id((id, i)).size(LabelSize::Small)),
                    )
                })
            };
        div()
            .id("library-page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .border_t_1()
            .border_color(crate::kit::color(t.colors.border))
            .flex()
            .flex_col()
            .gap(px16(t.spacing.sm))
            .p(px16(t.spacing.md))
            .child(Label::new(hit.name.clone()).id("library-name"))
            .child(small(hit.id.clone()).id("library-id").muted())
            .when(!hit.description.is_empty(), |d| {
                d.child(small(hit.description.clone()).id("library-doc"))
            })
            .children(bought.map(|b| small(b).id("library-bought")))
            .child(
                Button::new("library-use", use_label)
                    .name(t!("insert-named", name = hit.name))
                    .icon(IconName::Plus)
                    .primary()
                    .disabled(!writer || page.import.is_none() || self.adding.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.use_part(cx))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px16(t.spacing.sm))
                    .children(drawing("library-symbol", t!("library-symbol"), &drawings.symbol))
                    .children(drawing(
                        "library-footprint",
                        t!("library-footprint"),
                        &drawings.footprint,
                    ))
                    .children(drawing(
                        "library-body-drawing",
                        t!("library-body-drawing"),
                        &drawings.body,
                    )),
            )
            .when(!page.footprint_name.is_empty(), |d| {
                d.child(small(page.footprint_name.clone()).id("library-footprint-name"))
            })
            .children(body.map(|b| Label::new(b).id("library-body").size(LabelSize::Small)))
            .children(section("library-note", t!("library-notes"), notes.collect()))
            .children(section("library-pin", t!("library-pins"), pins.collect()))
            .when(!page.open_pads.is_empty(), |d| {
                let pads = page.open_pads.join(", ");
                let text = t!("library-open-pads", pads = pads);
                d.child(Label::new(text).id("library-open-pads").size(LabelSize::Small))
            })
            .children(section("library-param", t!("library-params"), values.collect()))
            .child(match hit.offers.is_empty() {
                true => title(t!("library-no-offers"))
                    .id("library-no-offers")
                    .into_any_element(),
                false => div()
                    .children(section(
                        "library-offer",
                        t!("library-offers"),
                        offers.map(String::from).collect(),
                    ))
                    .into_any_element(),
            })
            .when(!page.statement.is_empty(), |d| {
                let lines = page.statement.lines().map(str::to_owned).collect();
                d.children(section("library-statement", t!("library-statement"), lines))
            })
    }
}

impl Render for LibraryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let gap = px16(t.spacing.xs);
        let this = cx.entity().downgrade();
        let in_stock = Checkbox::new("library-in-stock", self.in_stock)
            .label(t!("library-in-stock"))
            .on_change(move |state, _, cx| {
                let on = *state == CheckState::Checked;
                let _ = this.update(cx, |this, cx| {
                    this.in_stock = on;
                    this.ask(cx);
                });
            });
        let shown = u32::try_from(self.hits.len()).unwrap_or(u32::MAX);
        let count = t!("library-count", shown = shown, total = self.total);
        let status = match (&self.failed, self.adding.is_some() || self.asked_page.is_some()) {
            (Some(why), _) => why.clone(),
            (None, true) => t!("library-working"),
            (None, false) => count,
        };
        let page = self.page.take();
        let details = page
            .as_ref()
            .map(|(p, d)| self.details(p, d, cx).into_any_element());
        self.page = page;
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(gap)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(gap)
                    .px(px16(t.spacing.sm))
                    .pt(px16(t.spacing.sm))
                    .child(self.input.clone())
                    .child(
                        div()
                            .flex()
                            .gap(gap)
                            .child(div().flex_1().child(self.source.clone()))
                            .child(div().flex_1().child(self.package.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(gap)
                            .child(div().flex_1().child(self.price.clone()))
                            .child(in_stock),
                    )
                    .child(
                        Label::new(status)
                            .id("library-status")
                            .size(LabelSize::Small)
                            .muted(),
                    )
                    .children((!self.missing.is_empty()).then(|| {
                        let text = t!("library-missing", names = self.missing.join(", "));
                        Label::new(text)
                            .id("library-missing")
                            .size(LabelSize::Small)
                            .muted()
                    })),
            )
            .child(div().flex_1().min_h(px(120.0)).child(self.list.clone()))
            .children(details)
    }
}

#[cfg(test)]
mod tests {
    use super::enlarged;

    #[test]
    fn a_drawing_is_painted_large_and_keeps_its_proportions() {
        // Twice as high as wide: the sheet is widened on both sides.
        let svg =
            "<svg xmlns=\"x\" viewBox=\"0 0 2 4\" width=\"2mm\" height=\"4mm\">\n<rect width=\"1mm\"/></svg>";
        assert_eq!(
            enlarged(svg),
            "<svg xmlns=\"x\" viewBox=\"-2 0 6 4\" width=\"720\" height=\"480\">\n<rect width=\"1mm\"/></svg>"
        );
        assert_eq!(enlarged("<svg></svg>"), "<svg></svg>");
    }
}
