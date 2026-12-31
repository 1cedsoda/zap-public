//! The code view: one project file in GPUI Kit's code editor (`gpui-base` `EditorState`: selection,
//! IME, clipboard, undo, line numbers), coloured from the tokens of zap-syntax, with the findings of the
//! file as diagnostics; the editor server refines the colours of names. Edits go to the
//! editor server as `EditText`; `zap_client::text::TextSync` keeps the
//! buffer and the replica in step, merging changes of others under unsent typing.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use crate::kit::{color, theme};
use crate::theme::{CodeColors, Theme};
use gpui::{
    AppContext as _, Context, Entity, Focusable as _, HighlightStyle, Hsla, IntoElement, ParentElement,
    Render, SharedString, Styled, Subscription, Window, div,
};
use gpui_base::input::{
    Diagnostic, DiagnosticSeverity, Editor, EditorState, FoldRange, HighlightStyleResolver,
    InputAccessibility, InputEdit, InputEditorStyle, InputEvent, InputHighlighter, Position, Rope,
};
use zap_protocol::{Answer, Query, QueryResult, RequestId};

use crate::model::syntax::{self, Highlights};
use crate::session::{Level, Session, SessionEvent};
use zap_client::source::CodeCursor;
use zap_client::text::{Merge, TextSync, carried};

pub struct CodeView {
    session: Entity<Session>,
    path: String,
    editor: Entity<EditorState>,
    /// The buffer against the server's text of the file.
    sync: TextSync,
    pending: Option<RequestId>,
    /// Itself, while an edit is on its way: a tab closed in between must not take typing with it that waits for
    /// the answer.
    unsent: Option<Entity<CodeView>>,
    /// Shared with the editor's highlighter.
    highlights: Rc<RefCell<Highlights>>,
    /// The question for the classes of the names, and whether the files changed since it was asked.
    asked: Option<RequestId>,
    outdated: bool,
    /// Set while the view itself replaces the buffer, so that is not taken for a local edit.
    replacing: bool,
    _subscriptions: Vec<Subscription>,
}

impl CodeView {
    pub fn new(
        session: Entity<Session>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CodeView {
        let text = session
            .read(cx)
            .client()
            .replica()
            .text(&path)
            .unwrap_or("")
            .to_owned();
        let read_only = session.read(cx).client().replica().is_read_only(&path);
        let mut highlights = Highlights::default();
        highlights.set_text(&text);
        let highlights = Rc::new(RefCell::new(highlights));
        let t = theme(cx);
        let zap = path.ends_with(".zap");
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(if zap { "zap" } else { "text" })
                .line_number(true)
                .soft_wrap(false);
            if zap {
                let shared = Rc::clone(&highlights);
                state.set_highlighter_factory(
                    Rc::new(move |_| {
                        let highlighter = ZapHighlighter {
                            highlights: Rc::clone(&shared),
                        };
                        Some(Box::new(highlighter) as Box<dyn InputHighlighter>)
                    }),
                    cx,
                );
            }
            state.set_readonly(read_only, cx);
            state.set_editor_style(editor_style(&t));
            state.set_value(text.clone(), window, cx);
            state.set_accessibility(
                InputAccessibility::new(Some(gpui::Role::MultilineTextInput))
                    .with_label(Some(path.clone().into())),
            );
            state
        });
        let edits = cx.subscribe_in(&editor, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) && !this.replacing {
                this.local_change(cx);
            }
        });
        let cursor = cx.observe_in(&editor, window, |this, _, window, cx| {
            this.cursor_moved(window, cx)
        });
        let events = cx.subscribe_in(&session, window, |this, _, event: &SessionEvent, window, cx| {
            this.session_event(event, window, cx);
        });
        let mut view = CodeView {
            session,
            path,
            editor,
            sync: TextSync::new(&text),
            pending: None,
            unsent: None,
            highlights,
            asked: None,
            outdated: false,
            replacing: false,
            _subscriptions: vec![edits, cursor, events],
        };
        view.update_diagnostics(cx);
        view.ask_names(cx);
        view
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// Puts the cursor at a zero-based line and column and focuses the editor.
    pub fn go_to(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| {
            e.set_cursor_position(Position::new(line, column), window, cx)
        });
    }

    /// The same without taking the keyboard from what has it.
    pub fn show(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.focused(cx);
        self.go_to(line, column, window, cx);
        if let Some(focused) = focused {
            focused.focus(window, cx);
        }
    }

    /// Lights in every view what the statement at the cursor made, while the editor is in use.
    fn cursor_moved(&mut self, window: &Window, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        if !editor.focus_handle(cx).is_focused(window) {
            return;
        }
        let cursor = CodeCursor {
            file: self.path.clone(),
            byte: u32::try_from(editor.cursor()).unwrap_or(u32::MAX),
        };
        self.session.update(cx, |s, cx| {
            let view = &mut s.client_mut().view;
            if view.code.as_ref() == Some(&cursor) {
                return;
            }
            view.code = Some(cursor);
            s.refresh_stated(cx);
        });
    }

    /// Re-applies the theme's colours (after a theme switch).
    pub fn restyle(&mut self, cx: &mut Context<Self>) {
        let t = theme(cx);
        self.editor.update(cx, |e, cx| {
            e.set_editor_style(editor_style(&t));
            cx.notify();
        });
    }

    fn replica_text(&self, cx: &Context<Self>) -> String {
        self.session
            .read(cx)
            .client()
            .replica()
            .text(&self.path)
            .unwrap_or("")
            .to_owned()
    }

    fn buffer(&self, cx: &Context<Self>) -> String {
        self.editor.read(cx).value().to_string()
    }

    fn local_change(&mut self, cx: &mut Context<Self>) {
        let change = self.sync.local(&self.buffer(cx));
        self.send(change, cx);
    }

    fn send(&mut self, change: Option<zap_protocol::TextRange>, cx: &mut Context<Self>) {
        let Some(range) = change else { return };
        let path = self.path.clone();
        self.pending = self.session.update(cx, |s, cx| s.edit_text(&path, range, cx));
        if self.pending.is_none() {
            // Not sent (the connection is gone): nothing is in flight.
            self.sync = TextSync::new(self.sync.server());
        }
        self.unsent = self.pending.is_some().then(|| cx.entity());
    }

    /// Puts another text in the editor; the cursor stays at its text, the view where it is.
    fn replace(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.replacing = true;
        self.editor.update(cx, |e, cx| {
            let old = e.value();
            let selected = e.selected_range();
            let kept = carried(&old, &text, selected.start)..carried(&old, &text, selected.end);
            let scroll = e.scroll_offset();
            e.set_value(text, window, cx);
            e.set_selected_range(kept, cx);
            e.set_scroll_offset(scroll, cx);
        });
        self.replacing = false;
    }

    fn merged(&mut self, merge: Merge, window: &mut Window, cx: &mut Context<Self>) {
        match merge {
            Merge::Same => {}
            Merge::Merged(text) => self.replace(text, window, cx),
            Merge::Overlapped(text) => {
                self.replace(text, window, cx);
                let path = self.path.clone();
                self.session.update(cx, |s, cx| {
                    s.push_log(Level::Warning, t!("log-text-merged", path = path), cx)
                });
            }
            Merge::OutOfStep => {
                let merge = self.sync.synced(&self.replica_text(cx), &self.buffer(cx));
                self.merged(merge, window, cx);
                let change = self.sync.local(&self.buffer(cx));
                self.send(change, cx);
            }
        }
    }

    /// Asks the server what the names of the file are; one question at a time.
    fn ask_names(&mut self, cx: &mut Context<Self>) {
        if !self.path.ends_with(".zap") {
            return;
        }
        self.outdated = self.asked.is_some();
        if !self.outdated {
            let query = Query::Tokens {
                path: self.path.clone(),
            };
            self.asked = self.session.update(cx, |s, cx| s.query(query, cx));
        }
    }

    fn names_answered(&mut self, answer: &Answer, cx: &mut Context<Self>) {
        self.asked = None;
        let current = answer.revision == self.session.read(cx).client().replica().revision;
        if let (true, QueryResult::Tokens(tokens)) = (current, &answer.result) {
            let source = self.replica_text(cx);
            self.highlights.borrow_mut().set_names(&source, tokens);
            self.editor.update(cx, |_, cx| cx.notify());
        }
        if self.outdated || !current {
            self.ask_names(cx);
        }
    }

    fn session_event(&mut self, event: &SessionEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            SessionEvent::Replied { id, reply } if Some(*id) == self.pending => {
                self.pending = None;
                let refused = !reply.is_done();
                let buffer = self.buffer(cx);
                let next = self.sync.reply(refused, &buffer);
                if refused && next.is_none() && buffer != self.sync.server() {
                    // Refused for good (not stale): the replica is the truth.
                    let text = self.sync.server().to_owned();
                    self.replace(text, window, cx);
                }
                self.unsent = None;
                self.send(next, cx);
            }
            SessionEvent::Replied { id, .. } if Some(*id) == self.asked => self.asked = None,
            SessionEvent::Answered { id, answer } if Some(*id) == self.asked => {
                self.names_answered(answer, cx);
            }
            SessionEvent::Changed {
                files,
                findings,
                edits,
                own_text,
                ..
            } => {
                if files.contains(&self.path) {
                    let merge = match edits.iter().find(|(path, _)| *path == self.path) {
                        Some((_, edits)) => self.sync.remote(edits, *own_text, &self.buffer(cx)),
                        None => Merge::OutOfStep,
                    };
                    self.merged(merge, window, cx);
                }
                if *findings || files.contains(&self.path) {
                    self.update_diagnostics(cx);
                }
                // A name may be declared in any file.
                if !files.is_empty() {
                    self.ask_names(cx);
                }
            }
            SessionEvent::Synced => {
                self.merged(Merge::OutOfStep, window, cx);
                self.update_diagnostics(cx);
                self.ask_names(cx);
            }
            _ => {}
        }
    }

    /// The findings located in this file, as the editor's diagnostics.
    fn update_diagnostics(&mut self, cx: &mut Context<Self>) {
        let diagnostics: Vec<Diagnostic> = self
            .session
            .read(cx)
            .client()
            .replica()
            .findings
            .iter()
            .filter_map(|report| {
                let location = report.location.as_ref().filter(|l| l.file == self.path)?;
                let start = location.start?;
                let end = location.end.unwrap_or(start);
                let end = if end == start {
                    Position::new(start.line, start.column + 1)
                } else {
                    Position::new(end.line, end.column)
                };
                let severity = match report.severity {
                    zap_base::diag::Severity::Error => DiagnosticSeverity::Error,
                    zap_base::diag::Severity::Warning => DiagnosticSeverity::Warning,
                    zap_base::diag::Severity::Info => DiagnosticSeverity::Info,
                    zap_base::diag::Severity::Hint => DiagnosticSeverity::Hint,
                };
                Some(
                    Diagnostic::new(
                        Position::new(start.line, start.column)..end,
                        report.message.clone(),
                    )
                    .with_severity(severity)
                    .with_code(report.code.clone()),
                )
            })
            .collect();
        self.editor.update(cx, |e, cx| {
            let text = e.text().clone();
            if let Some(set) = e.diagnostics_mut() {
                set.reset(&text);
                set.extend(diagnostics);
            }
            cx.notify();
        });
    }
}

impl Render for CodeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .size_full()
            .bg(color(t.colors.surface))
            .font_family(t.text.mono_family)
            .text_size(gpui::px(f32::from(t.text.mono.size)))
            .child(Editor::new(&self.editor))
    }
}

/// The colours of the highlight classes, from the theme.
struct ZapStyles {
    styles: Vec<(&'static str, Hsla)>,
}

impl HighlightStyleResolver for ZapStyles {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let (_, c) = self.styles.iter().find(|(n, _)| *n == name)?;
        Some(HighlightStyle {
            color: Some(*c),
            ..HighlightStyle::default()
        })
    }
}

fn editor_style(t: &Theme) -> InputEditorStyle {
    let c = &t.colors;
    let code = CodeColors::of(t.appearance);
    InputEditorStyle {
        highlight_styles: Arc::new(ZapStyles {
            styles: syntax::class_names()
                .map(|name| (name, color(code.class(name).unwrap_or(c.text))))
                .collect(),
        }),
        background: color(c.surface),
        ..InputEditorStyle::default()
    }
}

/// Highlights Zap by reading the whole text on every change (lexer and parser are linear and source files are small).
struct ZapHighlighter {
    highlights: Rc<RefCell<Highlights>>,
}

impl InputHighlighter for ZapHighlighter {
    fn language(&self) -> SharedString {
        "zap".into()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.highlights.borrow_mut().set_text(&text.to_string());
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut out = Vec::new();
        let mut at = range.start;
        let highlights = self.highlights.borrow();
        let classes = highlights.classes();
        let first = classes.partition_point(|(r, _)| r.end <= range.start);
        for (r, class) in &classes[first..] {
            if r.start >= range.end {
                break;
            }
            let start = r.start.max(range.start);
            let end = r.end.min(range.end);
            if start > at {
                out.push((at..start, HighlightStyle::default()));
            }
            out.push((start..end, resolver.style(class).unwrap_or_default()));
            at = end;
        }
        if at < range.end {
            out.push((at..range.end, HighlightStyle::default()));
        }
        out
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}
