//! Tab panes split by dropping a tab on a pane's edge: the area holds one pane at first; a tab dropped
//! on the left, right, top or bottom quarter of a pane's content opens a new pane on that side, next to
//! it in the same row or column, or in a new nested split. A pane whose last tab leaves goes away, and a
//! split left with one pane becomes that pane. Every split is a [`SplitView`], so its separators drag and
//! take the keyboard like the dock's; [`TabArea::layout`] and [`TabArea::restore`] save and rebuild the
//! whole arrangement as data ([`AreaLayout`]).

use gpui::{
    AnyView, App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div,
};

use crate::kit::split::model::{Pane, SavedPane, SplitSizes};
use crate::kit::split::{Axis, SplitEvent, SplitView};
use crate::kit::tabs::{Edge, Tab, TabEvent, TabPane};

/// The smallest a pane of the area gets by dragging, in logical pixels.
const MIN_PANE: f32 = 80.0;

#[derive(Clone)]
enum Node {
    Pane(Entity<TabPane>),
    Split {
        row: bool,
        children: Vec<Node>,
        view: Entity<SplitView>,
    },
}

impl Node {
    fn view(&self) -> AnyView {
        match self {
            Node::Pane(p) => p.clone().into(),
            Node::Split { view, .. } => view.clone().into(),
        }
    }
}

/// The arrangement of a [`TabArea`] as data, for saving: panes with their tabs (by id) and splits with
/// their sizes, in reading order.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AreaLayout {
    Pane {
        tabs: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active: Option<String>,
    },
    Split {
        /// Side by side (`true`) or stacked.
        row: bool,
        sizes: Vec<SavedPane>,
        children: Vec<AreaLayout>,
    },
}

impl AreaLayout {
    /// Every tab id, in reading order.
    pub fn tab_ids(&self) -> Vec<String> {
        match self {
            AreaLayout::Pane { tabs, .. } => tabs.clone(),
            AreaLayout::Split { children, .. } => children.iter().flat_map(AreaLayout::tab_ids).collect(),
        }
    }
}

/// What the area tells its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabAreaEvent {
    /// A pane was added or removed ([`TabArea::panes`] changed) or a tab closed.
    Layout,
    /// A separator between panes moved.
    Resized,
    /// A tab of one of the panes was activated (also by a click).
    Activated(gpui::SharedString),
    /// Another pane became the active one ([`TabArea::active_pane`]) by a click into it.
    PaneChanged,
    /// A tab of the active pane was clicked: its content takes the keyboard.
    Clicked,
}

/// Panes of tabs that split where a tab is dropped on an edge; see the module docs.
pub struct TabArea {
    root: Node,
    /// The pane last used: a tab activated in it, or a click into it.
    active: Entity<TabPane>,
    subscriptions: Vec<(gpui::EntityId, Subscription)>,
}

impl EventEmitter<TabAreaEvent> for TabArea {}

impl TabArea {
    pub fn new(pane: Entity<TabPane>, cx: &mut Context<Self>) -> TabArea {
        let mut area = TabArea {
            root: Node::Pane(pane.clone()),
            active: pane.clone(),
            subscriptions: Vec::new(),
        };
        area.watch(&pane, cx);
        area
    }

    /// The panes, in reading order (left to right, top to bottom).
    pub fn panes(&self) -> Vec<Entity<TabPane>> {
        fn walk(node: &Node, out: &mut Vec<Entity<TabPane>>) {
            match node {
                Node::Pane(p) => out.push(p.clone()),
                Node::Split { children, .. } => children.iter().for_each(|c| walk(c, out)),
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }

    /// The pane last used, where new tabs open (the first pane at the start).
    pub fn active_pane(&self) -> &Entity<TabPane> {
        &self.active
    }

    /// Makes `pane` the active one.
    pub fn set_active(&mut self, pane: &Entity<TabPane>, cx: &mut Context<Self>) {
        self.active = pane.clone();
        for p in self.panes() {
            let current = p == *pane;
            p.update(cx, |p, cx| p.set_current(current, cx));
        }
    }

    /// Opens `tab` in a new pane on the `edge` side of `pane` (as dropping it there does): half of the
    /// space `pane` had.
    pub fn split(&mut self, pane: &Entity<TabPane>, tab: Tab, edge: Edge, cx: &mut Context<Self>) {
        let new = cx.new(|cx| TabPane::new(vec![tab], cx));
        self.watch(&new, cx);
        let row = matches!(edge, Edge::Left | Edge::Right);
        let before = matches!(edge, Edge::Left | Edge::Top);
        let mut root = self.root.clone();
        if insert_beside(&mut root, pane, Node::Pane(new.clone()), row, before, self, cx) {
            self.root = root;
        }
        self.set_active(&new, cx);
        cx.emit(TabAreaEvent::Layout);
        cx.notify();
    }

    /// The pane that holds the tab `id`, and the tab's index in it.
    pub fn find(&self, id: &str, cx: &App) -> Option<(Entity<TabPane>, usize)> {
        self.panes().into_iter().find_map(|pane| {
            let index = pane.read(cx).tabs().iter().position(|t| t.id.as_ref() == id)?;
            Some((pane, index))
        })
    }
    /// The arrangement as data: tab ids, the active tab of each pane, the sizes of every split.
    pub fn layout(&self, cx: &App) -> AreaLayout {
        fn walk(node: &Node, cx: &App) -> AreaLayout {
            match node {
                Node::Pane(p) => {
                    let pane = p.read(cx);
                    AreaLayout::Pane {
                        tabs: pane.tabs().iter().map(|t| t.id.to_string()).collect(),
                        active: pane.active().map(|t| t.id.to_string()),
                    }
                }
                Node::Split { row, children, view } => AreaLayout::Split {
                    row: *row,
                    sizes: view.read(cx).sizes().saved(),
                    children: children.iter().map(|c| walk(c, cx)).collect(),
                },
            }
        }
        walk(&self.root, cx)
    }

    /// Rebuilds the arrangement from `layout`; `tab` gives the tab for an id (each id once), `None` for one
    /// that no longer exists: it is left out, and panes and splits left empty go. Returns `false` and keeps
    /// the area as it is when nothing of `layout` is left. Tabs the old panes held that `layout` does not
    /// name are gone with them: the owner adds them again.
    pub fn restore(
        &mut self,
        layout: &AreaLayout,
        tab: &mut dyn FnMut(&str) -> Option<Tab>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut active = None;
        let Some(root) = self.build(layout, tab, &mut active, cx) else {
            return false;
        };
        self.root = root;
        let panes = self.panes();
        self.subscriptions.clear();
        for pane in &panes {
            self.watch(pane, cx);
        }
        if let Some(first) = active.or_else(|| panes.first().cloned()) {
            self.set_active(&first, cx);
        }
        cx.emit(TabAreaEvent::Layout);
        cx.notify();
        true
    }

    fn build(
        &mut self,
        layout: &AreaLayout,
        tab: &mut dyn FnMut(&str) -> Option<Tab>,
        first: &mut Option<Entity<TabPane>>,
        cx: &mut Context<Self>,
    ) -> Option<Node> {
        match layout {
            AreaLayout::Pane { tabs, active } => {
                let tabs: Vec<Tab> = tabs.iter().filter_map(|id| tab(id)).collect();
                if tabs.is_empty() {
                    return None;
                }
                let index = active
                    .as_deref()
                    .and_then(|a| tabs.iter().position(|t| t.id.as_ref() == a));
                let pane = cx.new(|cx| {
                    let mut pane = TabPane::new(tabs, cx);
                    if let Some(index) = index {
                        pane.activate(index, cx);
                    }
                    pane
                });
                first.get_or_insert_with(|| pane.clone());
                Some(Node::Pane(pane))
            }
            AreaLayout::Split { row, sizes, children } => {
                let mut kept = Vec::new();
                let mut kept_sizes = Vec::new();
                for (i, child) in children.iter().enumerate() {
                    if let Some(node) = self.build(child, tab, first, cx) {
                        kept.push(node);
                        kept_sizes.extend(sizes.get(i).copied());
                    }
                }
                match kept.len() {
                    0 => None,
                    1 => kept.pop(),
                    _ => {
                        let view = self.split_view(*row, &kept, cx);
                        view.update(cx, |v, cx| v.restore(&kept_sizes, cx));
                        Some(Node::Split {
                            row: *row,
                            children: kept,
                            view,
                        })
                    }
                }
            }
        }
    }

    fn split_view(&mut self, row: bool, children: &[Node], cx: &mut Context<Self>) -> Entity<SplitView> {
        let axis = if row { Axis::Horizontal } else { Axis::Vertical };
        let panes = children.iter().map(Node::view).collect();
        let view = cx.new(|cx| SplitView::new(axis, panes, even(children.len()), cx));
        let subscription = cx.subscribe(&view, |_, _, _: &SplitEvent, cx| cx.emit(TabAreaEvent::Resized));
        self.subscriptions.push((view.entity_id(), subscription));
        view
    }

    fn watch(&mut self, pane: &Entity<TabPane>, cx: &mut Context<Self>) {
        pane.update(cx, |p, _| p.set_in_area());
        let subscription = cx.subscribe(pane, |this, pane, event: &TabEvent, cx| match event {
            TabEvent::Split(_) => {
                if let Some((tab, edge)) = pane.update(cx, |p, _| p.take_split()) {
                    this.split(&pane, tab, edge, cx);
                }
            }
            TabEvent::Emptied => this.remove(&pane, cx),
            TabEvent::Activated(id) | TabEvent::Received(id) => {
                this.set_active(&pane, cx);
                cx.emit(TabAreaEvent::Activated(id.clone()));
            }
            TabEvent::Pressed => {
                if this.active != pane {
                    this.set_active(&pane, cx);
                    cx.emit(TabAreaEvent::PaneChanged);
                }
            }
            TabEvent::Clicked => cx.emit(TabAreaEvent::Clicked),
            TabEvent::Closed(_) => cx.emit(TabAreaEvent::Layout),
        });
        self.subscriptions.push((pane.entity_id(), subscription));
    }

    /// Drops an emptied pane, unless it is the last one.
    fn remove(&mut self, pane: &Entity<TabPane>, cx: &mut Context<Self>) {
        if self.panes().len() < 2 {
            return;
        }
        let mut root = self.root.clone();
        remove_pane(&mut root, pane, cx);
        self.root = root;
        let id = pane.entity_id();
        self.subscriptions.retain(|(p, _)| *p != id);
        if self.active == *pane
            && let Some(first) = self.panes().into_iter().next()
        {
            self.set_active(&first, cx);
        }
        cx.emit(TabAreaEvent::Layout);
        cx.notify();
    }
}

/// `n` panes of equal size (the split fits them to its space).
fn even(n: usize) -> SplitSizes {
    SplitSizes::new((0..n).map(|_| Pane::new(300.0).min(MIN_PANE)).collect())
}

/// Shows `children` in `view`, with `saved` as their sizes when they fit.
fn show(view: &Entity<SplitView>, children: &[Node], saved: &[SavedPane], cx: &mut App) {
    let mut sizes = even(children.len());
    sizes.restore(saved);
    let panes = children.iter().map(Node::view).collect();
    view.update(cx, |v, cx| v.set_panes(panes, sizes, cx));
}

/// Puts `new` next to the pane `at`: into the split that holds it when that runs the same way (taking
/// half of `at`'s size), else into a new split in its place.
fn insert_beside(
    node: &mut Node,
    at: &Entity<TabPane>,
    new: Node,
    row: bool,
    before: bool,
    area: &mut TabArea,
    cx: &mut Context<TabArea>,
) -> bool {
    match node {
        Node::Pane(p) if p == at => {
            let old = node.clone();
            let children = if before { vec![new, old] } else { vec![old, new] };
            let view = area.split_view(row, &children, cx);
            *node = Node::Split { row, children, view };
            true
        }
        Node::Pane(_) => false,
        Node::Split {
            row: r,
            children,
            view,
        } => {
            let mut saved = view.read(cx).sizes().saved();
            let direct = children
                .iter()
                .position(|c| matches!(c, Node::Pane(p) if p == at));
            if let (Some(i), true) = (direct, *r == row) {
                let index = if before { i } else { i + 1 };
                children.insert(index, new);
                if let Some(s) = saved.get_mut(i) {
                    s.size /= 2.0;
                    let half = *s;
                    saved.insert(index, half);
                }
                show(view, children, &saved, cx);
                return true;
            }
            let done = children
                .iter_mut()
                .any(|child| insert_beside(child, at, new.clone(), row, before, area, cx));
            if done {
                // The child that took it may have become a split: show its view.
                show(view, children, &saved, cx);
            }
            done
        }
    }
}

/// Removes the pane `pane` from the tree; a split left with one child becomes that child.
fn remove_pane(node: &mut Node, pane: &Entity<TabPane>, cx: &mut App) {
    if let Node::Split { children, view, .. } = node {
        let mut saved = view.read(cx).sizes().saved();
        if let Some(i) = children
            .iter()
            .position(|c| matches!(c, Node::Pane(p) if p == pane))
        {
            children.remove(i);
            if i < saved.len() {
                saved.remove(i);
            }
        }
        for child in children.iter_mut() {
            remove_pane(child, pane, cx);
        }
        if children.len() == 1
            && let Some(only) = children.pop()
        {
            *node = only;
        } else {
            show(view, children, &saved, cx);
        }
    }
}

impl Render for TabArea {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().child(self.root.view())
    }
}
