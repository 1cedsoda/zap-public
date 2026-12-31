use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, AppContext as _, Bounds, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseDownEvent, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, deferred, div, prelude::FluentBuilder as _, px,
};

use crate::i18n::Text;
use crate::kit::actions::{Cancel, Confirm, OpenMenu, SelectNext, SelectPrev};
use crate::kit::input::{InputEvent, TextInput};
use crate::kit::menu::{Menu, MenuEvent, MenuItem};
use crate::kit::palette::filter::{Command, filter_commands};
use crate::kit::style::{FocusRing, beside, color, elevation, px16, text_style};
use crate::kit::{Announce, Icon, IconName, announced, theme};

/// A choice may be part of a dialog, which draws at 2; its list lies over it.
const ABOVE_DIALOGS: usize = 3;

/// A choice of a [`Select`] or [`Combobox`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub value: SharedString,
    pub label: SharedString,
    pub icon: Option<IconName>,
}

impl SelectOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> SelectOption {
        SelectOption {
            value: value.into(),
            label: label.into(),
            icon: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> SelectOption {
        self.icon = Some(icon);
        self
    }
}

impl<S: Into<SharedString>> From<S> for SelectOption {
    fn from(label: S) -> SelectOption {
        let label = label.into();
        SelectOption {
            value: label.clone(),
            label,
            icon: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectEvent {
    /// The index of the chosen option.
    Changed(usize),
}

/// A drop-down choice among fixed options. Enter, Space, Up or Down open it; the menu's keys choose.
pub struct Select {
    options: Vec<SelectOption>,
    selected: Option<usize>,
    placeholder: Text,
    label: Option<Text>,
    open: Option<(Entity<Menu>, Subscription)>,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
}

impl EventEmitter<SelectEvent> for Select {}

impl Select {
    pub fn new(options: Vec<SelectOption>, selected: Option<usize>, cx: &mut Context<Self>) -> Select {
        Select {
            selected: selected.filter(|&i| i < options.len()),
            options,
            placeholder: Text::of("kit-select"),
            label: None,
            open: None,
            anchor: Rc::new(Cell::new(Bounds::default())),
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    pub fn placeholder(mut self, text: impl Into<Text>) -> Select {
        self.placeholder = text.into();
        self
    }

    /// What screen readers call the choice; its value is the chosen option.
    pub fn label(mut self, label: impl Into<Text>) -> Select {
        self.label = Some(label.into());
        self
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn set_selected(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.selected = index.filter(|&i| i < self.options.len());
        cx.notify();
    }

    /// Replaces the options and selects `selected` among them.
    pub fn set_options(
        &mut self,
        options: Vec<SelectOption>,
        selected: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.selected = selected.filter(|&i| i < options.len());
        self.options = options;
        cx.notify();
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let items = self
            .options
            .iter()
            .enumerate()
            .map(|(i, option)| {
                let weak = weak.clone();
                let mut item = MenuItem::action(option.label.clone(), move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.selected = Some(i);
                        cx.emit(SelectEvent::Changed(i));
                        cx.notify();
                    });
                })
                .checked(self.selected == Some(i));
                if let Some(icon) = option.icon {
                    item = item.icon(icon);
                }
                item
            })
            .collect();
        let width = f32::from(self.anchor.get().size.width).max(120.0);
        let current = self
            .selected
            .and_then(|i| self.options.get(i))
            .map(|o| o.label.clone());
        let menu = cx.new(|cx| {
            let mut menu = Menu::new(items, cx).min_width(width);
            if let Some(label) = current {
                menu.highlight_label(&label);
            }
            menu
        });
        let subscription = cx.subscribe_in(&menu, window, |this, _, _: &MenuEvent, window, cx| {
            this.open = None;
            this.focus.focus(window, cx);
            cx.notify();
        });
        crate::kit::style::focus_when_shown(&menu.read(cx).focus_handle(cx), window, cx);
        self.open = Some((menu, subscription));
        cx.notify();
    }
}

impl Focusable for Select {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Select {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let c = t.colors;
        let anchor = self.anchor.clone();
        let current = self.selected.and_then(|i| self.options.get(i)).cloned();
        let is_open = self.open.is_some();
        div()
            .relative()
            .w_full()
            .child(
                text_style(div(), t.text.body)
                    .id("select")
                    .role(gpui::Role::ComboBox)
                    .aria_label(self.label.as_ref().unwrap_or(&self.placeholder).shown())
                    .when_some(current.as_ref().map(|o| o.label.clone()), |d, value| {
                        d.aria_value(value)
                    })
                    .aria_expanded(is_open)
                    .key_context(crate::kit::actions::context::SELECT)
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &OpenMenu, window, cx| this.open(window, cx)))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        if this.open.is_some() {
                            this.open = None;
                            cx.notify();
                        } else {
                            this.open(window, cx);
                        }
                    }))
                    .h(px16(t.metrics.control_height))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px16(t.spacing.sm))
                    .px(px16(t.spacing.sm))
                    .rounded(px16(t.radii.md))
                    .border_1()
                    .border_color(color(if is_open { c.focus_ring } else { c.border_strong }))
                    .bg(color(c.sunken))
                    .focus_ring(&t)
                    .cursor_pointer()
                    .hover(|s| s.border_color(color(c.focus_ring)))
                    .when_some(current.as_ref().and_then(|o| o.icon), |d, icon| {
                        d.child(Icon::new(icon).muted())
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(color(if current.is_some() { c.text } else { c.text_muted }))
                            .child(
                                current
                                    .map(|o| o.label)
                                    .unwrap_or_else(|| self.placeholder.shown()),
                            ),
                    )
                    .child(Icon::new(IconName::ChevronDown).size(12).muted()),
            )
            .child(crate::kit::style::track_bounds(anchor))
            .when_some(self.open.as_ref(), |d, (menu, _)| {
                d.child(
                    deferred(beside(self.anchor.get(), px(2.)).child(menu.clone()))
                        .with_priority(ABOVE_DIALOGS),
                )
            })
    }
}

/// A text field with suggestions: typing filters the options (subsequence match, like the command
/// palette); Up/Down move through them, Enter takes one, Escape closes the list. Free text is allowed.
pub struct Combobox {
    input: Entity<TextInput>,
    options: Vec<SelectOption>,
    matches: Vec<usize>,
    highlighted: usize,
    open: bool,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    _subscription: Subscription,
}

impl EventEmitter<SelectEvent> for Combobox {}

impl Combobox {
    pub fn new(options: Vec<SelectOption>, window: &mut Window, cx: &mut Context<Self>) -> Combobox {
        let input = cx.new(|cx| TextInput::new(window, cx));
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if *event == InputEvent::Changed {
                this.refilter(cx);
                this.open = true;
                cx.notify();
            }
        });
        let matches = (0..options.len()).collect();
        Combobox {
            input,
            options,
            matches,
            highlighted: 0,
            open: false,
            anchor: Rc::new(Cell::new(Bounds::default())),
            _subscription: subscription,
        }
    }

    pub fn placeholder(self, text: impl Into<Text>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = text.into();
        self.input
            .update(cx, |i, cx| i.state_placeholder(text, window, cx));
        self
    }

    pub fn text(&self, cx: &App) -> SharedString {
        self.input.read(cx).text(cx)
    }

    /// Opens the suggestion list without typing (for screenshots and a "show all" button).
    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.open = open;
        cx.notify();
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).text(cx);
        let commands: Vec<Command> = self
            .options
            .iter()
            .map(|o| Command::new(o.value.clone(), o.label.clone()))
            .collect();
        self.matches = filter_commands(&commands, &query)
            .into_iter()
            .map(|m| m.index)
            .collect();
        self.highlighted = 0;
    }

    fn choose(&mut self, position: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(&index) = self.matches.get(position) else {
            return;
        };
        let label = self.options[index].label.clone();
        self.input.update(cx, |i, cx| i.set_text(label, window, cx));
        self.open = false;
        self.refilter(cx);
        cx.emit(SelectEvent::Changed(index));
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if !self.open {
            self.open = true;
        } else if !self.matches.is_empty() {
            let n = self.matches.len() as isize;
            self.highlighted = (self.highlighted as isize + delta).rem_euclid(n) as usize;
        }
        cx.notify();
    }
}

impl Focusable for Combobox {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for Combobox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let c = t.colors;
        let anchor = self.anchor.clone();
        let target = self.anchor.get();
        let width = target.size.width.max(px(120.));
        let open = self.open && !self.matches.is_empty();
        self.input.update(cx, |input, cx| {
            input.expose_as(gpui::Role::ComboBox, Some(open), cx);
        });
        let announcement = self.matches.get(self.highlighted).filter(|_| open).map(|&index| {
            let label = &self.options[index].label;
            format!("{label}, {} of {}", self.highlighted + 1, self.matches.len())
        });
        div()
            .key_context(crate::kit::actions::context::COMBOBOX)
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                if this.open {
                    let h = this.highlighted;
                    this.choose(h, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Cancel, _, cx| this.set_open(false, cx)))
            .relative()
            .w_full()
            .when_some(announcement, |d, text| {
                d.child(announced("combobox-choice", text, Announce::Politely).absolute())
            })
            // The list hangs below the input itself, not below whatever height a parent stretches this
            // element to: the bounds are tracked on a wrapper of the input alone.
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_none()
                    .child(self.input.clone())
                    .child(crate::kit::style::track_bounds(anchor)),
            )
            .when(open, |d| {
                let rows = self
                    .matches
                    .iter()
                    .enumerate()
                    .take(50)
                    .map(|(position, &index)| {
                        let option = &self.options[index];
                        let highlighted = position == self.highlighted;
                        text_style(div(), t.text.body)
                            .id(position)
                            .role(gpui::Role::ListBoxOption)
                            .aria_label(option.label.clone())
                            .aria_selected(highlighted)
                            .h(px16(t.metrics.row_height + 2))
                            .mx(px16(t.spacing.xs))
                            .px(px16(t.spacing.sm))
                            .flex()
                            .items_center()
                            .gap(px16(t.spacing.sm))
                            .rounded(px16(t.radii.sm))
                            .text_color(color(c.text))
                            .when(highlighted, |d| d.bg(color(c.selection)))
                            .when(!highlighted, |d| d.hover(|s| s.bg(color(c.hover))))
                            .cursor_pointer()
                            .when_some(option.icon, |d, icon| d.child(Icon::new(icon).muted()))
                            .child(option.label.clone())
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.choose(position, window, cx)
                            }))
                    });
                d.child(
                    deferred(
                        beside(target, px(2.)).child(
                            div()
                                .id("combobox-list")
                                .role(gpui::Role::ListBox)
                                .aria_label(t!("kit-suggestions"))
                                .occlude()
                                .on_mouse_down_out(cx.listener(|this, e: &MouseDownEvent, _, cx| {
                                    if !this.anchor.get().contains(&e.position) {
                                        this.set_open(false, cx);
                                    }
                                }))
                                .w(width)
                                .max_h(px(240.))
                                .overflow_y_scroll()
                                .py(px16(t.spacing.xs))
                                .rounded(px16(t.radii.lg))
                                .bg(color(c.elevated))
                                .border_1()
                                .border_color(color(c.border))
                                .shadow(elevation(&t))
                                .children(rows),
                        ),
                    )
                    .with_priority(ABOVE_DIALOGS),
                )
            })
    }
}
