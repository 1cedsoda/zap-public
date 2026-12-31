pub mod filter;
#[cfg(test)]
mod tests;

use gpui::{
    App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    InteractiveElement, IntoElement, MouseDownEvent, ParentElement, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Subscription, UniformListScrollHandle, Window, anchored,
    deferred, div, point, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_base::FocusTrapElement as _;

use crate::i18n::Text;
use crate::kit::actions::{Cancel, Confirm, SelectNext, SelectPrev};
use crate::kit::input::{InputEvent, TextInput};
use crate::kit::style::{color, elevation, px16, text_style};
use crate::kit::{Announce, EmptyState, IconName, KeyHint, announced, theme};
use filter::{Command, Match, filter_commands};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteEvent {
    /// Run the command with this id; the palette should be closed.
    Run(SharedString),
    Dismissed,
}

/// The command palette: a search field over all commands with fuzzy matching, the matched characters
/// highlighted. Up/Down choose, Enter runs, Escape or a click outside closes. The owner renders it while
/// open and closes it on [`PaletteEvent`].
pub struct CommandPalette {
    commands: Vec<Command>,
    matches: Vec<Match>,
    highlighted: usize,
    input: Entity<TextInput>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<PaletteEvent> for CommandPalette {}

impl CommandPalette {
    pub fn new(commands: Vec<Command>, window: &mut Window, cx: &mut Context<Self>) -> CommandPalette {
        let input = cx.new(|cx| TextInput::new(window, cx).leading_icon(IconName::Search));
        input.update(cx, |i, cx| {
            i.state_placeholder(Text::of("palette-type"), window, cx)
        });
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if *event == InputEvent::Changed {
                this.refilter(cx);
            }
        });
        let matches = filter_commands(&commands, "");
        let focus = cx.focus_handle();
        crate::kit::focus_when_shown(&input.read(cx).focus_handle(cx), window, cx);
        CommandPalette {
            commands,
            matches,
            highlighted: 0,
            input,
            focus,
            scroll: UniformListScrollHandle::new(),
            _subscription: subscription,
        }
    }

    /// Types `query` (for tests and screenshots).
    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |i, cx| i.set_text(query.to_owned(), window, cx));
        self.refilter(cx);
    }

    pub fn matches(&self) -> &[Match] {
        &self.matches
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).text(cx);
        self.matches = filter_commands(&self.commands, &query);
        self.highlighted = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.matches.is_empty() {
            return;
        }
        let n = self.matches.len() as isize;
        self.highlighted = (self.highlighted as isize + delta).rem_euclid(n) as usize;
        self.scroll
            .scroll_to_item(self.highlighted, ScrollStrategy::Center);
        cx.notify();
    }

    fn run(&mut self, position: usize, cx: &mut Context<Self>) {
        if let Some(m) = self.matches.get(position) {
            cx.emit(PaletteEvent::Run(self.commands[m.index].id.clone()));
        }
    }

    fn render_rows(
        &mut self,
        range: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Stateful<gpui::Div>> {
        let t = theme(cx);
        let c = t.colors;
        let accent = color(c.accent_text);
        range
            .filter_map(|p| self.matches.get(p).cloned().map(|m| (p, m)))
            .map(|(position, m)| {
                let command = &self.commands[m.index];
                let title = command.title.clone();
                let highlights = byte_ranges(&title, &m.positions)
                    .into_iter()
                    .map(|r| {
                        (
                            r,
                            HighlightStyle {
                                color: Some(accent),
                                font_weight: Some(gpui::FontWeight::SEMIBOLD),
                                ..Default::default()
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                let highlighted = position == self.highlighted;
                text_style(div(), t.text.body)
                    .id(position)
                    .role(gpui::Role::ListBoxOption)
                    .aria_label(title.clone())
                    .aria_selected(highlighted)
                    .when_some(command.keys.clone(), |d, keys| d.aria_keyshortcuts(keys))
                    .h(px16(t.metrics.row_height + 4))
                    .w_full()
                    .px(px16(t.spacing.md))
                    .flex()
                    .items_center()
                    .gap(px16(t.spacing.md))
                    .rounded(px16(t.radii.sm))
                    .text_color(color(c.text))
                    .when(highlighted, |d| d.bg(color(c.selection)))
                    .when(!highlighted, |d| d.hover(|s| s.bg(color(c.hover))))
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(StyledText::new(title).with_highlights(highlights)),
                    )
                    .when_some(command.keys.clone(), |d, k| d.child(KeyHint::new(k)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.run(position, cx)))
            })
            .collect()
    }
}

/// Byte ranges of the characters at `positions` (char indices), merged where adjacent.
fn byte_ranges(text: &str, positions: &[usize]) -> Vec<std::ops::Range<usize>> {
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    for (ci, (bi, ch)) in text.char_indices().enumerate() {
        if positions.contains(&ci) {
            let end = bi + ch.len_utf8();
            match ranges.last_mut() {
                Some(last) if last.end == bi => last.end = end,
                _ => ranges.push(bi..end),
            }
        }
    }
    ranges
}

impl Focusable for CommandPalette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for CommandPalette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let c = t.colors;
        let viewport = window.viewport_size();
        let width = px(560.).min(viewport.width - px(32.));
        let rows = self.matches.len();
        self.input.update(cx, |input, cx| {
            input.expose_as(gpui::Role::ComboBox, Some(rows > 0), cx);
        });
        // The keyboard stays in the search field, so the highlighted command is announced.
        let announcement = match self.matches.get(self.highlighted) {
            Some(m) => format!(
                "{}, {} of {rows}",
                self.commands[m.index].title,
                self.highlighted + 1
            ),
            None => t!("palette-none").into(),
        };
        let list_height = px(f32::from(t.metrics.row_height + 4) * rows.clamp(1, 10) as f32 + 8.0);
        let panel = div()
            .key_context(crate::kit::actions::context::PALETTE)
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                let h = this.highlighted;
                this.run(h, cx)
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(PaletteEvent::Dismissed)))
            .on_mouse_down_out(cx.listener(|_, _: &MouseDownEvent, _, cx| cx.emit(PaletteEvent::Dismissed)))
            .w(width)
            .flex()
            .flex_col()
            .rounded(px16(t.radii.lg))
            .bg(color(c.elevated))
            .border_1()
            .border_color(color(c.border))
            .shadow(elevation(&t))
            .child(announced("palette-choice", announcement, Announce::Politely).absolute())
            .child(div().p(px16(t.spacing.sm)).child(self.input.clone()))
            .child(div().h(px(1.)).bg(color(c.border)))
            .child(if rows == 0 {
                EmptyState::new(IconName::Search, t!("palette-none")).into_any_element()
            } else {
                div()
                    .id("palette-list")
                    .role(gpui::Role::ListBox)
                    .aria_label(t!("palette-commands"))
                    .py(px16(t.spacing.xs))
                    .h(list_height)
                    .child(
                        uniform_list("palette-rows", rows, cx.processor(Self::render_rows))
                            .track_scroll(&self.scroll)
                            .size_full(),
                    )
                    .into_any_element()
            })
            .focus_trap("palette-trap", &self.focus)
            .role(gpui::Role::Dialog)
            .aria_label(t!("palette"));
        deferred(
            anchored()
                .position(point((viewport.width - width) / 2.0, px(72.)))
                .child(div().id("palette").occlude().child(panel)),
        )
        .with_priority(2)
    }
}
