//! The layers panel: the layers of the canvas used last from top to bottom, each shown or hidden in this window, the copper
//! layer worked on alone, and the named sets of layers.

use gpui::{
    App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement as _, Styled, Subscription,
    Window, div, prelude::FluentBuilder as _,
};
use zap_client::Canvas;
use zap_client::layers::canvas_of;
use zap_protocol::CommandId;
use zap_protocol::registry::Args;
use zap_scene::LayerId;

use super::PanelEvent;
use super::rows::{RowCursor, RowPanel, with_rows};
use crate::kit::{
    Button, ButtonSize, ColorSwatch, EmptyState, IconButton, IconName, Label, LabelSize, ScrollArea, Switch,
    color, px16, reveal, theme,
};
use crate::model::layer_word;
use crate::session::{Session, SessionEvent};

/// A layer with something on it.
struct Layer {
    z: i32,
    id: LayerId,
    name: String,
    color: zap_base::color::Rgba,
    shown: bool,
}

/// A named set.
struct Set {
    name: String,
    /// It is what the canvas shows now.
    shown: bool,
}

/// What the panel lists, in the order of its rows: the layers, then the sets.
struct Listed {
    canvas: Canvas,
    layers: Vec<Layer>,
    sets: Vec<Set>,
    single: bool,
}

impl Listed {
    fn of(session: &Session) -> Listed {
        let view = session.canvas();
        let canvas = canvas_of(view);
        let client = session.client();
        let scenes = &client.replica().scenes;
        // An open comparison may have layers that the board of now lacks. Images of files have nothing in common.
        let others = scenes
            .iter()
            .filter(|(of, _)| *of != view && canvas != Canvas::File && canvas_of(of) == canvas);
        let scenes = scenes.get(view).into_iter().chain(others.map(|(_, scene)| scene));
        let mut seen = std::collections::BTreeSet::new();
        let mut layers: Vec<Layer> = scenes
            .flat_map(|scene| &scene.layers)
            .filter(|l| l.info.visible && l.groups.iter().any(|g| !g.items.is_empty()))
            .filter(|l| seen.insert(l.id))
            .map(|l| Layer {
                z: l.info.z,
                id: l.id,
                name: l.info.name.clone(),
                color: l.info.color,
                shown: !client.view.layers.is_hidden(view, l.id),
            })
            .collect();
        layers.sort_by_key(|l| std::cmp::Reverse((l.z, l.id)));
        let now = client.layer_set_shown(view);
        let sets = client.view.layers.sets(view).iter().map(|set| Set {
            name: set.name.clone(),
            shown: now == Some(set.name.as_str()),
        });
        Listed {
            canvas,
            layers,
            sets: sets.collect(),
            single: client.view.layers.single,
        }
    }

    fn count(&self) -> usize {
        self.layers.len() + self.sets.len()
    }
}

/// The arguments of a command about the set `name`.
fn named(name: &str) -> Args {
    Args::from([("name".to_owned(), name.into())])
}

pub struct LayersPanel {
    session: Entity<Session>,
    focus: FocusHandle,
    cursor: RowCursor,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<PanelEvent> for LayersPanel {}

impl Focusable for LayersPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Where a row is among the others, and whether the keyboard is on it.
#[derive(Clone, Copy)]
struct Place {
    row: usize,
    count: usize,
    is_current: bool,
    moved: bool,
}

impl LayersPanel {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> LayersPanel {
        let subscriptions = [
            cx.subscribe(&session, |_, _, event: &SessionEvent, cx| {
                if matches!(
                    event,
                    SessionEvent::Synced | SessionEvent::Changed { scenes: true, .. }
                ) {
                    cx.notify();
                }
            }),
            // The canvas shows other layers, by a command or a key.
            cx.observe(&session, |_, _, cx| cx.notify()),
        ];
        LayersPanel {
            session,
            focus: cx.focus_handle().tab_stop(true),
            cursor: RowCursor::default(),
            _subscriptions: subscriptions,
        }
    }

    fn toggle(&mut self, layer: LayerId, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            let view = s.canvas().clone();
            let layers = &mut s.client_mut().view.layers;
            let is_hidden = layers.is_hidden(&view, layer);
            layers.hide(&view, layer, !is_hidden);
            cx.notify();
        });
        cx.notify();
    }

    fn show_all(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            let view = s.canvas().clone();
            s.client_mut().view.layers.show_all(&view);
            cx.notify();
        });
        cx.notify();
    }

    /// The frame of a row, called `label` by a screen reader.
    fn row(
        &self,
        id: impl Into<gpui::ElementId>,
        label: String,
        place: Place,
        cx: &App,
    ) -> Stateful<gpui::Div> {
        let t = theme(cx);
        div()
            .id(id)
            .role(gpui::Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(place.is_current)
            .aria_position_in_set(place.row + 1)
            .aria_size_of_set(place.count)
            .relative()
            .when(place.is_current, |d| {
                d.aria_active_descendant().bg(color(t.colors.selection))
            })
            .when(place.is_current && place.moved, |d| {
                d.child(reveal(self.cursor.scroll.clone()))
            })
            .flex()
            .items_center()
            .gap(px16(t.spacing.sm))
            .h(px16(t.metrics.row_height))
            .px(px16(t.spacing.md))
    }

    fn layer_row(&self, layer: &Layer, place: Place, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let gap = px16(theme(cx).spacing.sm);
        let Layer { id, name, color, .. } = layer;
        let (id, shown) = (*id, layer.shown);
        let swatch = crate::theme::Rgba {
            r: color.r,
            g: color.g,
            b: color.b,
            a: color.a,
        };
        // English calls most layers of a sheet by their names.
        let word = layer_word(name).filter(|word| !word.eq_ignore_ascii_case(name));
        let called = match &word {
            Some(word) => format!("{name}, {word}"),
            None => name.clone(),
        };
        let state = if shown {
            t!("layer-shown")
        } else {
            t!("layer-hidden")
        };
        let label = Label::new(name.clone());
        self.row(
            ("layer-row", u64::from(id.0)),
            format!("{called}, {state}"),
            place,
            cx,
        )
        .child(ColorSwatch::new(swatch).size(10))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(gap)
                .child(if shown { label } else { label.muted() })
                .children(word.map(|word| {
                    div()
                        .min_w_0()
                        .child(Label::new(word).size(LabelSize::Small).muted().truncate())
                })),
        )
        .child(
            IconButton::new(
                ("layer", u64::from(id.0)),
                if shown { IconName::Eye } else { IconName::EyeOff },
                if shown {
                    t!("layers-hide", name = name.as_str())
                } else {
                    t!("layers-show", name = name.as_str())
                },
            )
            .size(ButtonSize::Small)
            // Enter on the row does the same.
            .skip_tab()
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle(id, cx))),
        )
    }

    fn set_row(&self, i: usize, set: &Set, place: Place, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let label = if set.shown {
            format!("{}, {}", set.name, t!("layer-shown"))
        } else {
            set.name.clone()
        };
        let args = named(&set.name);
        let run = |command: CommandId| {
            let args = args.clone();
            cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::Run(command, args.clone())))
        };
        let (show, remove) = (run(CommandId::LayerSet), run(CommandId::RemoveLayerSet));
        let name = Label::new(set.name.clone()).truncate();
        self.row(("layer-set-row", i), label, place, cx)
            .child(div().flex_1().min_w_0().child(name))
            .child(
                IconButton::new(
                    ("layer-set", i),
                    if set.shown { IconName::Check } else { IconName::Eye },
                    t!("layer-set-show", name = set.name.as_str()),
                )
                .size(ButtonSize::Small)
                .skip_tab()
                .on_click(show),
            )
            .child(
                IconButton::new(
                    ("layer-set-remove", i),
                    IconName::Trash,
                    t!("layer-set-remove", name = set.name.as_str()),
                )
                .size(ButtonSize::Small)
                .on_click(remove),
            )
    }
}

impl RowPanel for LayersPanel {
    fn cursor(&mut self) -> &mut RowCursor {
        &mut self.cursor
    }

    fn count(&self, cx: &App) -> usize {
        Listed::of(self.session.read(cx)).count()
    }

    /// Shows or hides the layer, or shows the set.
    fn act(&mut self, row: usize, _: &mut Window, cx: &mut Context<Self>) {
        let listed = Listed::of(self.session.read(cx));
        if let Some(layer) = listed.layers.get(row) {
            self.toggle(layer.id, cx);
        } else if let Some(set) = listed.sets.get(row - listed.layers.len()) {
            cx.emit(PanelEvent::Run(CommandId::LayerSet, named(&set.name)));
        } else {
            return;
        }
        self.cursor.take(row);
    }
}

impl Render for LayersPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (md, sm) = {
            let t = theme(cx);
            (px16(t.spacing.md), px16(t.spacing.sm))
        };
        let listed = Listed::of(self.session.read(cx));
        let count = listed.count();
        let (cursor, moved) = self.cursor.shown(count);
        let cursor = cursor.filter(|_| self.focus.is_focused(window));
        let place = |row: usize| Place {
            row,
            count,
            is_current: cursor == Some(row),
            moved,
        };
        let content = if listed.layers.is_empty() {
            EmptyState::new(IconName::Layers, t!("layers-none"))
                .hint(t!("layers-none-hint"))
                .into_any_element()
        } else {
            let first_set = listed.layers.len();
            let mut rows = Vec::new();
            for (i, layer) in listed.layers.iter().enumerate() {
                rows.push(self.layer_row(layer, place(i), cx).into_any_element());
            }
            if !listed.sets.is_empty() {
                let title = Label::new(t!("layer-sets")).size(LabelSize::Small).muted();
                rows.push(div().px(md).pt(md).pb(sm).child(title).into_any_element());
            }
            for (i, set) in listed.sets.iter().enumerate() {
                let row = self.set_row(i, set, place(first_set + i), cx);
                rows.push(row.into_any_element());
            }
            ScrollArea::new("layers-scroll")
                .track_scroll(&self.cursor.scroll)
                .children(rows)
                .into_any_element()
        };
        let single = (listed.canvas == Canvas::Board).then(|| {
            Switch::new("layers-single", listed.single)
                .label(t!("layers-single"))
                .on_change(cx.listener(|_, on: &bool, _, cx| {
                    let args = Args::from([("on".to_owned(), (*on).into())]);
                    cx.emit(PanelEvent::Run(CommandId::SingleLayer, args));
                }))
        });
        let any_hidden = listed.layers.iter().any(|l| !l.shown);
        let has_sets = listed.canvas != Canvas::File && !listed.layers.is_empty();
        let show_all = any_hidden.then(|| {
            Button::new("layers-show-all", t!("layers-show-all"))
                .icon(IconName::Eye)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_all(cx)))
        });
        let save = has_sets.then(|| {
            Button::new("layers-save", t!("layer-set-save"))
                .icon(IconName::Plus)
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                    cx.emit(PanelEvent::Run(CommandId::SaveLayerSet, Args::new()));
                }))
        });
        let called: SharedString = match listed.canvas {
            Canvas::Schematic => t!("layers-of-sheet"),
            Canvas::Board => t!("layers-of-board"),
            Canvas::File => t!("layers-of-file"),
        };
        let heading = Label::new(called.clone()).size(LabelSize::Small).muted();
        let panel = div()
            .id("layers")
            .role(gpui::Role::ListBox)
            .aria_label(called)
            .aria_description(t!("layers-help"));
        with_rows(self, panel, window, cx)
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(sm)
                    .p(md)
                    .child(heading)
                    .children(single),
            )
            .child(div().flex_1().min_h_0().child(content))
            .when(any_hidden || has_sets, |d| {
                let buttons = div().flex_none().flex().flex_wrap().gap(sm).p(md);
                d.child(buttons.children(show_all).children(save))
            })
    }
}
