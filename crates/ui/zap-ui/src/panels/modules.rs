//! The WebAssembly modules of the project in the centre: what each may compute, where it comes from, and a person's
//! decision to let it run, for the project or for a preview.

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement as _, Styled, Subscription, Window, div,
    prelude::FluentBuilder as _,
};
use zap_protocol::{ModuleInfo, RequestId, Role, Standing, TrustScope};

use crate::kit::{
    Button, ButtonSize, EmptyState, IconName, Label, LabelSize, ScrollArea, SeverityBadge, color, px16,
    text_style, theme,
};
use crate::model::modules::{Group, groups, size, standing};
use crate::session::{Session, SessionEvent};
use crate::theme::Severity;

pub struct ModulesView {
    session: Entity<Session>,
    focus: FocusHandle,
    /// The request under way.
    asked: Option<RequestId>,
    _subscription: Subscription,
}

impl Focusable for ModulesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ModulesView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> ModulesView {
        let subscription = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::Modules | SessionEvent::Joined | SessionEvent::Closed | SessionEvent::Language => {
                cx.notify()
            }
            SessionEvent::Replied { id, .. } if this.asked == Some(*id) => {
                this.asked = None;
                cx.notify();
            }
            _ => {}
        });
        ModulesView {
            session,
            focus: cx.focus_handle().tab_stop(true),
            asked: None,
            _subscription: subscription,
        }
    }

    fn trust(&mut self, modules: Vec<String>, scope: TrustScope, cx: &mut Context<Self>) {
        if self.asked.is_none() {
            self.asked = self.session.update(cx, |s, cx| s.trust(modules, scope, cx));
            cx.notify();
        }
    }

    fn module(&self, module: &ModuleInfo, cx: &App) -> AnyElement {
        let t = theme(cx);
        let severity = match module.standing {
            Standing::Trusted => Severity::Success,
            Standing::Personal => Severity::Warning,
            Standing::Untrusted | Standing::Missing => Severity::Error,
        };
        let details = match &module.sha256 {
            Some(hash) => format!("{}, SHA-256 {hash}", size(module.bytes)),
            None => t!("modules-no-file").to_string(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xs))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px16(t.spacing.sm))
                    .child(Label::new(module.path.clone()))
                    .child(SeverityBadge::new(severity).label(standing(module))),
            )
            .child(Label::new(details).size(LabelSize::Small).muted())
            .children(module.declares.iter().map(|declared| {
                text_style(div(), t.text.mono)
                    .px(px16(t.spacing.sm))
                    .py(px16(t.spacing.xs))
                    .rounded(px16(t.radii.md))
                    .border_1()
                    .border_color(color(t.colors.border))
                    .bg(color(t.colors.sunken))
                    .font_family(t.text.mono_family)
                    .child(declared.clone())
            }))
            .into_any_element()
    }

    fn group(&self, at: usize, group: &Group, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let title = group.title();
        let may = self.session.read(cx).role() == Role::Writer && self.asked.is_none();
        let for_all = group.checksums(|s| matches!(s, Standing::Untrusted | Standing::Personal));
        let for_me = group.checksums(|s| s == Standing::Untrusted);
        let personal = (!for_me.is_empty()).then(|| {
            Button::new(("trust-personal", at), t!("modules-trust-personal"))
                .size(ButtonSize::Small)
                .name(t!("modules-trust-personal-name", title = title))
                .disabled(!may)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.trust(for_me.clone(), TrustScope::Personal, cx)
                }))
        });
        let project = (!for_all.is_empty()).then(|| {
            Button::new(("trust-project", at), t!("modules-trust-project"))
                .size(ButtonSize::Small)
                .primary()
                .name(t!("modules-trust-project-name", title = title))
                .disabled(!may)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.trust(for_all.clone(), TrustScope::Project, cx)
                }))
        });
        div()
            .id(("modules-of", at))
            .role(gpui::Role::Group)
            .aria_label(title.clone())
            .flex()
            .flex_col()
            .gap(px16(t.spacing.md))
            .px(px16(t.spacing.lg))
            .py(px16(t.spacing.md))
            .border_b_1()
            .border_color(color(t.colors.border))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px16(t.spacing.sm))
                    .child(Label::new(title).size(LabelSize::Strong))
                    .child(div().flex_1())
                    .children(personal)
                    .children(project),
            )
            .children(group.modules.iter().map(|m| self.module(m, cx)))
            .into_any_element()
    }
}

impl Render for ModulesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let groups = groups(&self.session.read(cx).client().replica().modules);
        let waits = groups.iter().any(|g| {
            !g.checksums(|s| matches!(s, Standing::Untrusted | Standing::Personal))
                .is_empty()
        });
        let content = if groups.is_empty() {
            EmptyState::new(IconName::CircleCheck, t!("modules-none"))
                .hint(t!("modules-none-hint"))
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = groups
                .iter()
                .enumerate()
                .map(|(at, group)| self.group(at, group, cx))
                .collect();
            ScrollArea::new("modules-scroll")
                .children(rows)
                .into_any_element()
        };
        let about = t!("modules-about");
        div()
            .id("modules")
            .role(gpui::Role::Group)
            .aria_label(t!("modules-title"))
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(t.colors.surface))
            .when(waits, |d| {
                d.child(
                    div()
                        .flex_none()
                        .px(px16(t.spacing.lg))
                        .py(px16(t.spacing.sm))
                        .border_b_1()
                        .border_color(color(t.colors.border))
                        .child(Label::new(about).muted()),
                )
            })
            .child(div().flex_1().min_h_0().child(content))
    }
}
