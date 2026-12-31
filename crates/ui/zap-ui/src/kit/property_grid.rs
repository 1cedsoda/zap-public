use gpui::{
    AnyElement, App, ClickEvent, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};

use crate::kit::style::{color, px16, text_style};
use crate::kit::{Icon, IconName, Tooltip, theme};

type Toggle = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
/// One row of a property grid: a name and an editor or value.
pub struct Property {
    name: SharedString,
    value: AnyElement,
    hint: Option<SharedString>,
    modified: bool,
    /// The value as screen readers say it, after the name.
    said: Option<SharedString>,
    /// The element's id, for a row that others can come before.
    id: Option<SharedString>,
    /// What the source calls it, before the name.
    technical: Option<SharedString>,
    depth: usize,
    /// Whether the rows below it are shown; `None` for a row without any.
    open: Option<bool>,
    on_toggle: Option<Toggle>,
    /// There is no value: the name has the row for itself.
    wide: bool,
}

impl Property {
    pub fn new(name: impl Into<SharedString>, value: impl IntoElement) -> Property {
        Property {
            name: name.into(),
            value: value.into_any_element(),
            hint: None,
            modified: false,
            said: None,
            id: None,
            technical: None,
            depth: 0,
            open: None,
            on_toggle: None,
            wide: false,
        }
    }

    /// An object: a name without a value, whose own rows follow.
    pub fn object(name: impl Into<SharedString>) -> Property {
        Property {
            wide: true,
            ..Property::new(name, div())
        }
    }

    /// Unique in the grid; needed where rows come and go.
    pub fn id(mut self, id: impl Into<SharedString>) -> Property {
        self.id = Some(id.into());
        self
    }

    /// The name in the source, shown in the code font before the name.
    pub fn technical(mut self, name: Option<SharedString>) -> Property {
        self.technical = name;
        self
    }

    /// Below `depth` other rows of a tree. `open` says whether its own rows are shown, `None` that it has none.
    pub fn level(mut self, depth: usize, open: Option<bool>) -> Property {
        self.depth = depth;
        self.open = open;
        self
    }

    /// Called for a click on the row's chevron or name.
    pub fn on_toggle(mut self, toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Property {
        self.on_toggle = Some(Box::new(toggle));
        self
    }

    /// A read-only value.
    pub fn text(name: impl Into<SharedString>, value: impl Into<SharedString>) -> Property {
        {
            let value = value.into();
            Property::new(name, ReadOnly(value.clone())).said(value)
        }
    }

    /// The value as text, for screen readers; [`Property::text`] knows it.
    pub fn said(mut self, value: impl Into<SharedString>) -> Property {
        self.said = Some(value.into());
        self
    }

    /// Help text, shown as a tooltip on the name.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Property {
        self.hint = Some(hint.into());
        self
    }

    /// Marks a value that differs from its default (a dot before the name).
    pub fn modified(mut self) -> Property {
        self.modified = true;
        self
    }
}

impl std::fmt::Debug for Property {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Property").field("name", &self.name).finish()
    }
}

#[derive(IntoElement)]
struct ReadOnly(SharedString);

impl RenderOnce for ReadOnly {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        text_style(div(), t.text.body)
            .text_color(color(t.colors.text))
            .truncate()
            .child(self.0)
    }
}

/// A titled group of properties.
#[derive(Debug)]
pub struct PropertyGroup {
    title: SharedString,
    properties: Vec<Property>,
}

impl PropertyGroup {
    pub fn new(title: impl Into<SharedString>) -> PropertyGroup {
        PropertyGroup {
            title: title.into(),
            properties: Vec::new(),
        }
    }

    pub fn property(mut self, property: Property) -> PropertyGroup {
        self.properties.push(property);
        self
    }
}

/// The inspector: groups of name/value rows with aligned columns.
#[derive(IntoElement)]
pub struct PropertyGrid {
    groups: Vec<PropertyGroup>,
    name_width: f32,
    cursor: Option<usize>,
    reveal: Option<gpui::ScrollHandle>,
    tree: bool,
}

impl PropertyGrid {
    pub fn new() -> PropertyGrid {
        PropertyGrid {
            groups: Vec::new(),
            name_width: 110.0,
            cursor: None,
            reveal: None,
            tree: false,
        }
    }

    /// The rows are a tree: the element around has the role of one.
    pub fn tree(mut self) -> PropertyGrid {
        self.tree = true;
        self
    }

    pub fn group(mut self, group: PropertyGroup) -> PropertyGrid {
        self.groups.push(group);
        self
    }

    /// The row (counted through all groups) the keyboard is on. The element that has the focus must be
    /// around the grid; it moves the row.
    pub fn cursor(mut self, row: Option<usize>) -> PropertyGrid {
        self.cursor = row;
        self
    }

    /// Scrolls the area of `handle` around the grid to the keyboard's row, on this frame.
    pub fn reveal(mut self, handle: &gpui::ScrollHandle) -> PropertyGrid {
        self.reveal = Some(handle.clone());
        self
    }

    pub fn name_width(mut self, width: f32) -> PropertyGrid {
        self.name_width = width;
        self
    }
}

impl Default for PropertyGrid {
    fn default() -> PropertyGrid {
        PropertyGrid::new()
    }
}

impl RenderOnce for PropertyGrid {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let c = t.colors;
        let name_width = px(self.name_width);
        let (cursor, reveal, tree) = (self.cursor, self.reveal, self.tree);
        let indent = f32::from(t.metrics.indent);
        let mut first = 0;
        div()
            .w_full()
            .flex()
            .flex_col()
            .children(self.groups.into_iter().enumerate().map(|(g, group)| {
                let start = first;
                first += group.properties.len();
                let reveal = reveal.clone();
                div()
                    .id(("group", g))
                    .role(gpui::Role::Group)
                    .aria_label(group.title.clone())
                    .flex()
                    .flex_col()
                    .child(
                        text_style(div(), t.text.caption)
                            .flex()
                            .items_center()
                            .gap(px16(t.spacing.xs))
                            .px(px16(t.spacing.md))
                            .h(px16(t.metrics.row_height))
                            .bg(color(c.sunken))
                            .border_b_1()
                            .border_color(color(c.border))
                            .text_color(color(c.text_muted))
                            .child(Icon::new(IconName::ChevronDown).size(12).muted())
                            .child(group.title.to_uppercase()),
                    )
                    .children(group.properties.into_iter().enumerate().map({
                        let t = t.clone();
                        move |(i, p)| {
                            let called = match &p.technical {
                                Some(technical) if p.name.is_empty() => technical.to_string(),
                                Some(technical) => format!("{technical}, {}", p.name),
                                None => p.name.to_string(),
                            };
                            let said = match &p.said {
                                Some(value) => format!("{called}: {value}"),
                                None => called,
                            };
                            // With the value, which the narrow column cuts off.
                            let tip = match &p.hint {
                                Some(hint) => format!("{said}\n{hint}"),
                                None => said.clone(),
                            };
                            let name = text_style(div(), t.text.body)
                                .id(("property", g * 1000 + i))
                                .map(|d| {
                                    if p.wide {
                                        d.flex_1().min_w_0()
                                    } else {
                                        d.w(name_width).flex_none()
                                    }
                                })
                                .pl(px(indent * p.depth as f32))
                                .flex()
                                .items_center()
                                .gap(px16(t.spacing.xs))
                                .text_color(color(c.text_muted))
                                .child(match p.open {
                                    Some(open) => Icon::new(if open {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(12)
                                    .muted()
                                    .into_any_element(),
                                    None => div()
                                        .size(px(if tree { 12. } else { 5. }))
                                        .flex_none()
                                        .rounded(px16(t.radii.full))
                                        .when(p.modified, |d| d.bg(color(c.accent_text)))
                                        .into_any_element(),
                                })
                                .when_some(p.technical.clone(), |d, technical| {
                                    d.child(
                                        text_style(div(), t.text.mono)
                                            .font_family(t.text.mono_family)
                                            .text_color(color(c.text))
                                            .flex_none()
                                            .max_w_full()
                                            .truncate()
                                            .child(technical),
                                    )
                                })
                                .when(!p.name.is_empty(), |d| {
                                    d.child(div().min_w_0().truncate().child(p.name.clone()))
                                })
                                .when(tree || p.hint.is_some(), |d| d.tooltip(Tooltip::text(tip)))
                                .when_some(p.on_toggle, |d, toggle| d.cursor_pointer().on_click(toggle));
                            let on_row = cursor == Some(start + i);
                            let id = match p.id {
                                Some(id) => ElementId::Name(id),
                                None => ("row", i).into(),
                            };
                            div()
                                .id(id)
                                .map(|d| {
                                    if tree {
                                        d.role(gpui::Role::TreeItem).aria_level(p.depth + 1)
                                    } else {
                                        d.role(gpui::Role::ListItem)
                                    }
                                })
                                .when_some(p.open, |d, open| d.aria_expanded(open))
                                .aria_label(said)
                                .when_some(p.hint, |d, hint| d.aria_description(hint))
                                .when(on_row, |d| {
                                    d.aria_active_descendant().bg(color(c.selection)).relative()
                                })
                                .when_some(reveal.clone().filter(|_| on_row), |d, area| {
                                    d.child(crate::kit::scroll::reveal(area))
                                })
                                .min_h(px16(t.metrics.control_height + 4))
                                .flex()
                                .items_center()
                                .gap(px16(t.spacing.sm))
                                .px(px16(t.spacing.md))
                                .py(px(2.))
                                .border_b_1()
                                .border_color(color(c.border))
                                .child(name)
                                .when(!p.wide, |d| d.child(div().flex_1().min_w_0().child(p.value)))
                        }
                    }))
            }))
    }
}

use gpui::InteractiveElement as _;
use gpui::StatefulInteractiveElement as _;
