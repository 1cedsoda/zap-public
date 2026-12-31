//! Text input, number input and quantity field. Editing (selection, IME, clipboard, undo) is GPUI Kit's
//! `InputState`; the frame, states and value handling are ours.

use crate::theme::Theme;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_base::input::{Input, InputAccessibility, InputEvent as BaseEvent, InputState};
use zap_base::units::{DisplayOptions, UnitTable};

use crate::i18n::{Language, Text, language};
use crate::kit::actions::{Confirm, Decrement, DecrementLarge, Increment, IncrementLarge};
use crate::kit::quantity::parse::{ParsedQuantity, QuantitySpec, parse_quantity};
use crate::kit::slider::model::{Range, format_number, parse_number};
use crate::kit::style::{color, px16, text_style};
use crate::kit::{Announce, Icon, IconName, announced, theme};

/// Events of the text-like inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEvent {
    /// The text changed (every keystroke).
    Changed,
    /// Enter was pressed or focus left: the value is committed.
    Committed,
}

/// The frame every text-like control shares: border, background, focus ring, error state.
fn frame(t: &Theme, focused: bool, error: bool, disabled: bool) -> gpui::Div {
    let c = &t.colors;
    let border = if error {
        c.status.error.fg
    } else if focused {
        c.focus_ring
    } else {
        c.border_strong
    };
    text_style(div(), t.text.body)
        .h(px16(t.metrics.control_height))
        .w_full()
        .min_w(px(40.))
        .flex()
        .items_center()
        .gap(px16(t.spacing.xs))
        .px(px16(t.spacing.sm))
        .rounded(px16(t.radii.md))
        .border_1()
        .border_color(color(border))
        .bg(color(c.sunken))
        .text_color(color(if disabled { c.text_disabled } else { c.text }))
        .when(focused, |d| {
            let ring = color(if error { c.status.error.fg } else { c.focus_ring });
            d.shadow(vec![
                gpui::BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(1.)),
            ])
        })
}

fn error_line(t: &Theme, message: SharedString) -> impl IntoElement {
    text_style(
        announced("input-error", message.clone(), Announce::Politely),
        t.text.caption,
    )
    .flex()
    .items_center()
    .gap(px16(t.spacing.xs))
    .text_color(color(t.colors.status.error.fg))
    .child(
        Icon::new(IconName::CircleAlert)
            .size(12)
            .color(t.colors.status.error.fg),
    )
    .child(message)
}

/// A single-line text input.
pub struct TextInput {
    state: Entity<InputState>,
    error: Option<SharedString>,
    leading: Option<IconName>,
    label: Option<Text>,
    placeholder: Option<Text>,
    /// The language the text engine was last told the label and the placeholder in.
    told: Language,
    role: gpui::Role,
    expanded: Option<bool>,
    _subscription: Subscription,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> TextInput {
        let state = cx.new(|cx| InputState::new(window, cx));
        let subscription = cx.subscribe(&state, |_, _, event: &BaseEvent, cx| match event {
            BaseEvent::Change => cx.emit(InputEvent::Changed),
            BaseEvent::PressEnter { .. } | BaseEvent::Blur => cx.emit(InputEvent::Committed),
            BaseEvent::Focus => {}
        });
        let input = TextInput {
            state,
            error: None,
            leading: None,
            label: None,
            placeholder: None,
            told: language(),
            role: gpui::Role::TextInput,
            expanded: None,
            _subscription: subscription,
        };
        input.expose(cx);
        input
    }

    pub fn placeholder(mut self, text: impl Into<Text>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        self.state_placeholder(text.into(), window, cx);
        self
    }

    /// What screen readers call the field; without it they read the placeholder.
    pub fn label(mut self, label: impl Into<Text>, cx: &mut Context<Self>) -> Self {
        self.set_label(label, cx);
        self
    }

    /// See [`TextInput::label`].
    pub fn set_label(&mut self, label: impl Into<Text>, cx: &mut Context<Self>) {
        self.label = Some(label.into());
        self.expose(cx);
    }

    /// Makes it the text field of a composite (a combobox), with whether its list is open.
    pub(crate) fn expose_as(&mut self, role: gpui::Role, expanded: Option<bool>, cx: &mut Context<Self>) {
        if self.role != role || self.expanded != expanded {
            self.role = role;
            self.expanded = expanded;
            self.expose(cx);
        }
    }

    /// Tells the text engine, whose element has the focus, what to say to screen readers.
    pub(crate) fn expose(&self, cx: &mut Context<Self>) {
        let accessibility = InputAccessibility::new(Some(self.role))
            .with_label(self.label.as_ref().or(self.placeholder.as_ref()).map(Text::shown))
            .with_placeholder(self.placeholder.as_ref().map(Text::shown))
            .with_expanded(self.expanded);
        self.state.update(cx, |s, cx| {
            s.set_accessibility(accessibility);
            cx.notify();
        });
    }

    pub(crate) fn state_placeholder(&mut self, text: Text, window: &mut Window, cx: &mut Context<Self>) {
        let shown = text.shown();
        self.placeholder = Some(text);
        self.told = language();
        self.expose(cx);
        self.state
            .update(cx, |s, cx| s.set_placeholder(shown, window, cx));
    }
    /// An icon at the start (search fields).
    pub fn leading_icon(mut self, icon: IconName) -> Self {
        self.leading = Some(icon);
        self
    }

    pub fn text(&self, cx: &App) -> SharedString {
        self.state.read(cx).value()
    }

    /// Replaces the text without emitting [`InputEvent::Changed`].
    pub fn set_text(&mut self, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let text: SharedString = text.into();
        self.state.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    /// Shows the error state with `message` under the field; `None` clears it.
    pub fn set_error(&mut self, message: Option<SharedString>, cx: &mut Context<Self>) {
        self.error = message;
        cx.notify();
    }

    pub fn input_state(&self) -> &Entity<InputState> {
        &self.state
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle(cx)
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.told != language() {
            match self.placeholder.clone() {
                Some(text) => self.state_placeholder(text, window, cx),
                None => self.expose(cx),
            }
            self.told = language();
        }
        let t = theme(cx);
        let focused = self.state.read(cx).focus_handle(cx).is_focused(window);
        div()
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xxs))
            .w_full()
            .child(
                frame(&t, focused, self.error.is_some(), false)
                    .when_some(self.leading, |d, icon| d.child(Icon::new(icon).muted()))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.state))),
            )
            .when_some(self.error.clone(), |d, e| d.child(error_line(&t, e)))
    }
}

/// A number input: typed text, Up/Down (Shift for ten steps) and the step buttons change the value
/// within its range. Invalid text shows the error state and keeps the last valid value.
pub struct NumberInput {
    input: Entity<TextInput>,
    range: Range,
    value: f64,
    decimals: usize,
    unit: Option<SharedString>,
    _subscription: Subscription,
}

impl EventEmitter<InputEvent> for NumberInput {}

impl NumberInput {
    pub fn new(value: f64, range: Range, window: &mut Window, cx: &mut Context<Self>) -> NumberInput {
        let input = cx.new(|cx| TextInput::new(window, cx));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Changed => this.validate(cx),
                    InputEvent::Committed => this.commit(window, cx),
                },
            );
        let mut this = NumberInput {
            input,
            range,
            value: range.snap(value),
            decimals: 3,
            unit: None,
            _subscription: subscription,
        };
        this.show(window, cx);
        this
    }

    /// Decimals printed (trailing zeros dropped).
    pub fn decimals(mut self, decimals: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        self.decimals = decimals;
        self.show(window, cx);
        self
    }

    /// What screen readers call the field.
    pub fn label(self, label: impl Into<Text>, cx: &mut Context<Self>) -> Self {
        self.input.update(cx, |i, cx| i.set_label(label, cx));
        self
    }

    /// A unit label after the number (`mm`).
    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn set_value(&mut self, value: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.value = self.range.snap(value);
        self.show(window, cx);
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = format_number(self.value, self.decimals);
        self.input.update(cx, |i, cx| {
            i.set_text(text, window, cx);
            i.set_error(None, cx);
        });
    }

    fn validate(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text(cx);
        let error = match parse_number(&text) {
            None => Some(t!("number-not")),
            Some(v) if v < self.range.min || v > self.range.max => Some(t!(
                "number-between",
                min = format_number(self.range.min, self.decimals),
                max = format_number(self.range.max, self.decimals)
            )),
            Some(_) => None,
        };
        self.input.update(cx, |i, cx| i.set_error(error, cx));
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text(cx);
        if let Some(v) = parse_number(&text).filter(|v| *v >= self.range.min && *v <= self.range.max) {
            self.value = self.range.snap(v);
            self.show(window, cx);
            cx.emit(InputEvent::Committed);
        }
    }

    fn step(&mut self, steps: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.value = self.range.step_by(self.value, steps);
        self.show(window, cx);
        cx.emit(InputEvent::Committed);
    }
}

impl Focusable for NumberInput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for NumberInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let weak = cx.entity().downgrade();
        let stepper = |id: &'static str, icon: IconName, steps: f64| {
            let weak = weak.clone();
            crate::kit::IconButton::new(
                id,
                icon,
                if steps > 0.0 {
                    t!("number-increase")
                } else {
                    t!("number-decrease")
                },
            )
            .size(crate::kit::ButtonSize::Small)
            .on_click(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| this.step(steps, window, cx));
            })
        };
        div()
            .key_context(crate::kit::actions::context::NUMBER)
            .on_action(cx.listener(|this, _: &Increment, w, cx| this.step(1.0, w, cx)))
            .on_action(cx.listener(|this, _: &Decrement, w, cx| this.step(-1.0, w, cx)))
            .on_action(cx.listener(|this, _: &IncrementLarge, w, cx| this.step(10.0, w, cx)))
            .on_action(cx.listener(|this, _: &DecrementLarge, w, cx| this.step(-10.0, w, cx)))
            .on_action(cx.listener(|this, _: &Confirm, w, cx| this.commit(w, cx)))
            .flex()
            .items_start()
            .gap(px16(t.spacing.xxs))
            .w_full()
            .child(div().flex_1().child(self.input.clone()))
            .when_some(self.unit.clone(), |d, unit| {
                d.child(
                    text_style(div(), t.text.small)
                        .h(px16(t.metrics.control_height))
                        .flex()
                        .items_center()
                        .text_color(color(t.colors.text_muted))
                        .child(unit),
                )
            })
            .child(stepper("dec", IconName::Minus, -1.0))
            .child(stepper("inc", IconName::Plus, 1.0))
    }
}

/// Events of a [`QuantityField`].
#[derive(Clone, Debug)]
pub enum QuantityFieldEvent {
    /// A valid value was committed (Enter or focus left); the field shows its canonical text.
    Committed(ParsedQuantity),
}

/// A value with unit and range (`10kΩ ± 1%`), read and printed through `zap_base::units`. While the text does
/// not parse the field shows the error state with the reason; on commit a valid value is reprinted in
/// canonical form.
pub struct QuantityField {
    input: Entity<TextInput>,
    spec: QuantitySpec,
    table: UnitTable,
    value: Option<ParsedQuantity>,
    /// An empty field shows the error state only after it was committed empty: a fresh blank field (an
    /// argument not given yet) is not an error before anyone typed into it.
    blank_committed: bool,
    _subscription: Subscription,
}

impl EventEmitter<QuantityFieldEvent> for QuantityField {}

impl QuantityField {
    pub fn new(
        spec: QuantitySpec,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> QuantityField {
        let input = cx.new(|cx| TextInput::new(window, cx));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Changed => {
                        this.reparse(cx);
                    }
                    InputEvent::Committed => this.commit(window, cx),
                },
            );
        let mut this = QuantityField {
            input,
            spec,
            table: UnitTable::standard(),
            value: None,
            blank_committed: false,
            _subscription: subscription,
        };
        this.input
            .update(cx, |i, cx| i.set_text(initial.to_owned(), window, cx));
        this.reparse(cx);
        if !initial.trim().is_empty() {
            this.commit(window, cx);
        }
        this
    }

    /// What screen readers call the field.
    pub fn label(self, label: impl Into<Text>, cx: &mut Context<Self>) -> Self {
        self.input.update(cx, |i, cx| i.set_label(label, cx));
        self
    }

    /// Uses a project's unit table instead of the standard one.
    pub fn with_table(mut self, table: UnitTable, cx: &mut Context<Self>) -> Self {
        self.table = table;
        self.reparse(cx);
        self
    }

    /// The last valid value.
    pub fn value(&self) -> Option<&ParsedQuantity> {
        self.value.as_ref()
    }

    pub fn text(&self, cx: &App) -> SharedString {
        self.input.read(cx).text(cx)
    }

    /// Sets the text as if typed and committed.
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |i, cx| i.set_text(text.to_owned(), window, cx));
        self.reparse(cx);
    }

    /// Whether the current text parses.
    pub fn is_valid(&self, cx: &App) -> bool {
        parse_quantity(&self.text(cx), &self.table, &self.spec).is_ok()
    }

    fn reparse(&mut self, cx: &mut Context<Self>) -> Option<ParsedQuantity> {
        let text = self.input.read(cx).text(cx);
        let blank = text.trim().is_empty();
        if !blank {
            self.blank_committed = false;
        }
        let result = parse_quantity(&text, &self.table, &self.spec);
        let error = result
            .as_ref()
            .err()
            .filter(|_| !blank || self.blank_committed)
            .map(|e| e.message());
        self.input.update(cx, |i, cx| i.set_error(error, cx));
        result.ok()
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blank_committed = self.text(cx).trim().is_empty();
        let Some(parsed) = self.reparse(cx) else {
            return;
        };
        let canonical = parsed.display(&self.table, &DisplayOptions::default());
        self.input.update(cx, |i, cx| i.set_text(canonical, window, cx));
        self.value = Some(parsed.clone());
        cx.emit(QuantityFieldEvent::Committed(parsed));
    }
}

impl Focusable for QuantityField {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for QuantityField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("ZapQuantity")
            .on_action(cx.listener(|this, _: &Confirm, w, cx| this.commit(w, cx)))
            .w_full()
            .child(self.input.clone())
    }
}
