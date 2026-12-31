//! The search panel: a text in the project's files.

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, ParentElement,
    Render, Styled, Subscription, Window, div,
};

use super::PanelEvent;
use crate::i18n::Text;
use crate::kit::{
    Announce, IconName, InputEvent, Label, LabelSize, ListEvent, ListItem, TextInput, VirtualList, announced,
    px16, theme,
};
use crate::model::search::{Hit, search};
use crate::session::{Session, SessionEvent};

/// How many lines the panel lists.
const LIMIT: usize = 1000;

pub struct SearchPanel {
    session: Entity<Session>,
    input: Entity<TextInput>,
    list: Entity<VirtualList>,
    hits: Vec<Hit>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for SearchPanel {}

impl Focusable for SearchPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl SearchPanel {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> SearchPanel {
        let input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder(Text::of("search-in-files"), window, cx)
                .leading_icon(IconName::Search)
                .label(Text::of("search-in-files"), cx)
        });
        let list =
            cx.new(|cx| VirtualList::new("search-hits", Vec::new(), cx).label(Text::of("search-lines")));
        let subscriptions = vec![
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if *event == InputEvent::Changed {
                    this.refresh(cx);
                }
            }),
            cx.subscribe(&list, |this, _, event: &ListEvent, cx| {
                if let ListEvent::Clicked(i) | ListEvent::Activated(i) = event
                    && let Some(hit) = this.hits.get(*i)
                {
                    cx.emit(PanelEvent::Reveal {
                        file: hit.file.clone(),
                        line: hit.line,
                        column: hit.column,
                    });
                }
            }),
            cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
                SessionEvent::Synced => this.refresh(cx),
                SessionEvent::Changed { files, .. } if !files.is_empty() => this.refresh(cx),
                _ => {}
            }),
        ];
        SearchPanel {
            session,
            input,
            list,
            hits: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).text(cx);
        let replica = self.session.read(cx).client().replica();
        let files = replica
            .files
            .keys()
            .filter_map(|path| Some((path.as_str(), replica.text(path)?)));
        self.hits = search(files, &query, LIMIT);
        let items = self
            .hits
            .iter()
            .enumerate()
            .map(|(i, hit)| {
                let name = hit.file.rsplit('/').next().unwrap_or(&hit.file);
                ListItem::new(i.to_string(), hit.text.clone()).detail(format!("{name}:{}", hit.line + 1))
            })
            .collect();
        self.list.update(cx, |l, cx| l.set_items(items, cx));
        cx.notify();
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let summary = match self.hits.len() {
            0 if self.input.read(cx).text(cx).trim().is_empty() => Default::default(),
            0 => t!("search-none"),
            LIMIT => t!("search-first", count = LIMIT),
            n => t!("search-count", count = n),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xs))
            .child(
                div()
                    .px(px16(t.spacing.sm))
                    .pt(px16(t.spacing.sm))
                    .child(self.input.clone()),
            )
            .child(
                announced("search-summary", summary.clone(), Announce::Politely)
                    .px(px16(t.spacing.md))
                    .child(Label::new(summary).size(LabelSize::Small).muted()),
            )
            .child(div().flex_1().min_h_0().child(self.list.clone()))
    }
}
