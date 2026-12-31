//! `zap-desktop [PATH]`: the editor in a native window with the editor server in-process. Without a path
//! it shows the recent projects and an "open folder" dialog.
//!
//! Options (`--name value`): `listen` (the local endpoint for agents, default `127.0.0.1:7461`; a taken
//! port falls back to a free one), `no-listen`, `theme` (`light`, `dark`), `lang` (`en`, `zh`), `user` (the participant's
//! name), and the workspace's start-up options of `zap_ui::model::script` (`view`, `select`, `open`,
//! `renderer`, `panel`, `palette`). `ZAP_LOG=info` prints what GPUI and wgpu log, e.g. the GPU chosen.

// A console window beside the editor only helps while developing.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::path::PathBuf;

use gpui::{
    App, AppContext as _, Bounds, ClickEvent, Context, Entity, IntoElement, ParentElement, PathPromptOptions,
    Render, SharedString, Styled, TitlebarOptions, Window, WindowBounds, WindowOptions, div, point,
    prelude::FluentBuilder as _, px, size,
};
use zap_desktop::{Desktop, Recent, load_language, store_language, write_workbench};
use zap_protocol::{Hello, Role};
use zap_ui::i18n::{Language, Text};
use zap_ui::kit::{
    Announce, Button, EmptyState, Icon, IconName, Label, LabelSize, SeverityBadge, TextInput, announced,
    app_font, color, px16, theme,
};
use zap_ui::model::script::Script;
use zap_ui::model::workbench::Workbench;
use zap_ui::theme::{Appearance, Density, Severity, Theme};
use zap_ui::{Endpoint, Session, Workspace, WorkspaceEvent, t};

#[cfg(not(target_env = "msvc"))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;
const DEFAULT_LISTEN: &str = "127.0.0.1:7461";

/// `--name value` (or `--name` alone, as `""`).
fn option(name: &str) -> Option<String> {
    let flag = format!("--{name}");
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| *a == flag)?;
    Some(
        args.get(i + 1)
            .filter(|v| !v.starts_with("--"))
            .cloned()
            .unwrap_or_default(),
    )
}

/// The first argument that is not an option or an option's value.
fn path_argument() -> Option<PathBuf> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg.starts_with("--") {
            let takes_value = args.get(i + 1).is_some_and(|v| !v.starts_with("--")) && arg != "--no-listen";
            i += if takes_value { 2 } else { 1 };
            continue;
        }
        return Some(PathBuf::from(arg));
    }
    None
}

/// The window: the project picker until a project is open, then the workspace.
struct Shell {
    recent: Recent,
    path: Entity<TextInput>,
    error: Option<SharedString>,
    open: Option<(Desktop, Entity<Workspace>)>,
    /// Saves the open project's window arrangement when it changes.
    _layout: Option<gpui::Subscription>,
    /// Reads the drawings the workspace asks for.
    _drawings: Option<gpui::Subscription>,
}

impl Shell {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Shell {
        let path = cx.new(|cx| {
            TextInput::new(window, cx)
                .leading_icon(IconName::FolderOpen)
                .placeholder(Text::of("open-path"), window, cx)
                .label(Text::of("open-path"), cx)
        });
        let mut shell = Shell {
            recent: Recent::load(),
            path,
            error: None,
            open: None,
            _layout: None,
            _drawings: None,
        };
        gpui::Focusable::focus_handle(shell.path.read(cx), cx).focus(window, cx);
        if let Some(path) = path_argument() {
            shell.open(path, window, cx);
        }
        shell
    }

    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match self.try_open(&path, window, cx) {
            Ok(()) => self.error = None,
            Err(error) => self.error = Some(format!("{}: {error}", path.display()).into()),
        }
        cx.notify();
    }

    fn try_open(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let project = zap_desktop::open(path).map_err(|e| e.to_string())?;
        let zap_std = std::env::var_os("ZAP_STD")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let files = zap_desktop::files(&project, zap_std.as_deref()).map_err(|e| e.to_string())?;
        let listen = if option("no-listen").is_some() {
            None
        } else {
            let text = option("listen").unwrap_or_else(|| DEFAULT_LISTEN.to_owned());
            Some(
                text.parse::<SocketAddr>()
                    .map_err(|e| format!("--listen {text}: {e}"))?,
            )
        };
        // Replace a project that is open: its server stops with it.
        self.open = None;
        let desktop = Desktop::start(project.dir.clone(), files, listen).map_err(|e| e.to_string())?;
        let (outbox, inbox) = zap_ui::inbox();
        let link = desktop.connect(outbox);
        let user = option("user")
            .or_else(|| std::env::var("USER").or_else(|_| std::env::var("USERNAME")).ok())
            .unwrap_or_else(|| "you".to_owned());
        let hello = Hello::new(user, Role::Writer);
        let session = cx.new(|cx| Session::new(link, inbox, hello, cx));
        if option("probe").is_some() {
            // One line per frame and per edit-to-screen sample, for end-to-end and timing scripts.
            session.update(cx, |s, _| {
                s.set_probe(|line| {
                    use std::io::Write as _;
                    let mut out = std::io::stdout().lock();
                    let _ = writeln!(out, "[zap-probe] {line}");
                    let _ = out.flush();
                })
            });
        }
        if let Some(endpoint) = desktop.endpoint() {
            let url = endpoint.session_url();
            session.update(cx, |s, cx| s.set_endpoint(Endpoint::Agents(url), cx));
        }
        let workspace = cx.new(|cx| Workspace::new(session, window, cx));
        let script = Script::read(option);
        workspace.update(cx, |w, cx| w.set_script(script, window, cx));
        let workbench_file = zap_desktop::workbench_file(&project);
        if let Some(layout) = std::fs::read_to_string(&workbench_file)
            .ok()
            .and_then(|text| Workbench::from_json(&text))
        {
            workspace.update(cx, |w, cx| w.restore_layout(layout, window, cx));
        }
        self._layout = Some(
            cx.subscribe(&workspace, move |_, workspace, event: &WorkspaceEvent, cx| {
                let failed = match event {
                    WorkspaceEvent::LayoutChanged => {
                        let text = workspace.read(cx).layout(cx).to_json();
                        let written = write_workbench(&workbench_file, &text);
                        written
                            .err()
                            .map(|e| t!("log-layout-unsaved", error = e.to_string()))
                    }
                    WorkspaceEvent::LanguageChosen(language) => {
                        workspace.update(cx, |w, cx| w.set_language(*language, cx));
                        let stored = store_language(*language);
                        stored
                            .err()
                            .map(|e| t!("log-language-unsaved", error = e.to_string()))
                    }
                    WorkspaceEvent::PickDrawing
                    | WorkspaceEvent::PickBoard
                    | WorkspaceEvent::Dropped(_)
                    | WorkspaceEvent::SaveFile { .. } => None,
                };
                if let Some(line) = failed {
                    let session = workspace.read(cx).session().clone();
                    session.update(cx, |s, cx| s.push_log(zap_ui::Level::Warning, line, cx));
                }
            }),
        );
        let home = project.dir.clone();
        self._drawings = Some(cx.subscribe_in(
            &workspace,
            window,
            move |_, workspace, event: &WorkspaceEvent, window, cx| match event {
                WorkspaceEvent::LayoutChanged | WorkspaceEvent::LanguageChosen(_) => {}
                WorkspaceEvent::PickDrawing => pick_file(t!("import-title"), workspace, window, cx),
                WorkspaceEvent::PickBoard => pick_file(t!("import-board-title"), workspace, window, cx),
                WorkspaceEvent::SaveFile { name, data } => save_file(workspace, &home, name, &data.0, cx),
                WorkspaceEvent::Dropped(paths) => {
                    if let Some(path) = paths.first() {
                        import_drawing(workspace, path, window, cx);
                    }
                }
            },
        ));
        window.set_window_title(&format!("{} — ZapDesigner", project.name()));
        self.recent.touch(&project.dir);
        let _ = self.recent.store();
        self.open = Some((desktop, workspace));
        Ok(())
    }

    fn prompt(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("open-project")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |shell, window, cx| shell.open(path, window, cx));
        })
        .detach();
    }

    fn picker(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let recent = self.recent.dirs.iter().enumerate().map(|(i, dir)| {
            let dir = dir.clone();
            let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
            Button::new(("recent", i), format!("{name}   {}", dir.display()))
                .ghost()
                .icon(IconName::Folder)
                .full_width()
                .on_click(
                    cx.listener(move |shell, _: &ClickEvent, window, cx| shell.open(dir.clone(), window, cx)),
                )
        });
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .map(|d| app_font(d, &t))
            .bg(color(t.colors.background))
            .child(
                div()
                    .w(px(560.))
                    .flex()
                    .flex_col()
                    .gap(px16(t.spacing.md))
                    .p(px16(t.spacing.xl))
                    .rounded(px16(t.radii.lg))
                    .bg(color(t.colors.surface))
                    .border_1()
                    .border_color(color(t.colors.border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px16(t.spacing.sm))
                            .child(Icon::new(IconName::Zap).color(t.colors.accent_text))
                            .child(
                                Label::new(t!("open-title"))
                                    .id("open-title")
                                    .size(LabelSize::Title),
                            ),
                    )
                    .child(self.path.clone())
                    .child(
                        div()
                            .flex()
                            .gap(px16(t.spacing.sm))
                            .child(
                                Button::new("open-path", t!("open"))
                                    .primary()
                                    .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
                                        let path = PathBuf::from(shell.path.read(cx).text(cx).to_string());
                                        shell.open(path, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("open-dialog", t!("open-folder"))
                                    .icon(IconName::FolderOpen)
                                    .on_click(cx.listener(Self::prompt)),
                            ),
                    )
                    .when_some(self.error.clone(), |d, e| {
                        d.child(
                            announced("open-error", e.clone(), Announce::AtOnce)
                                .flex()
                                .gap(px16(t.spacing.sm))
                                .child(SeverityBadge::new(Severity::Error))
                                .child(Label::new(e)),
                        )
                    })
                    .child(
                        Label::new(t!("open-recent"))
                            .id("recent-title")
                            .size(LabelSize::Strong),
                    )
                    .when(self.recent.dirs.is_empty(), |d| {
                        d.child(EmptyState::new(IconName::Inbox, t!("open-recent-none")))
                    })
                    .children(recent),
            )
    }
}

/// Shows the system's file dialog and hands the chosen file to the workspace.
fn pick_file(
    title: gpui::SharedString,
    workspace: &Entity<Workspace>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(title),
    });
    let workspace = workspace.clone();
    cx.spawn_in(window, async move |this, cx| {
        let chosen = match paths.await {
            Ok(Ok(Some(paths))) => Ok(paths.into_iter().next()),
            Ok(Err(error)) => Err(error.to_string()),
            Ok(Ok(None)) | Err(_) => Ok(None),
        };
        let _ = this.update_in(cx, |_, window, cx| match chosen {
            Ok(Some(path)) => import_drawing(&workspace, &path, window, cx),
            Ok(None) => {}
            Err(error) => workspace.update(cx, |w, cx| {
                w.import_file(&t!("import-chooser"), Err(error), window, cx)
            }),
        });
    })
    .detach();
}

/// Asks where to put a file the workspace made and writes it there.
fn save_file(
    workspace: &Entity<Workspace>,
    home: &std::path::Path,
    name: &str,
    data: &[u8],
    cx: &mut Context<Shell>,
) {
    // Where `zap doc` puts its PDF, once there is one.
    let docs = home.join("out/docs");
    let place = cx.prompt_for_new_path(if docs.is_dir() { &docs } else { home }, Some(name));
    let (workspace, data) = (workspace.clone(), data.to_vec());
    cx.spawn(async move |_, cx| {
        let written = match place.await {
            Ok(Ok(Some(path))) => match std::fs::write(&path, data) {
                Ok(()) => Ok(path.display().to_string()),
                Err(error) => Err(format!("{}: {error}", path.display())),
            },
            Ok(Err(error)) => Err(error.to_string()),
            Ok(Ok(None)) | Err(_) => return,
        };
        workspace.update(cx, |w, cx| w.saved(written, cx));
    })
    .detach();
}

fn import_drawing(
    workspace: &Entity<Workspace>,
    path: &std::path::Path,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // One byte more than the dialog takes: it says itself that a file is too large.
    let most = zap_ui::importing::MAX_FILE as u64 + 1;
    let data = std::fs::File::open(path).and_then(|file| {
        use std::io::Read as _;
        let mut data = Vec::new();
        file.take(most).read_to_end(&mut data)?;
        Ok(data)
    });
    workspace.update(cx, |w, cx| {
        w.import_file(&name, data.map_err(|e| e.to_string()), window, cx)
    });
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.open {
            Some((_, workspace)) => div().size_full().child(workspace.clone()).into_any_element(),
            None => self.picker(cx).into_any_element(),
        }
    }
}

fn main() {
    zap_ui::native::log_to_stderr();
    let language = option("lang").and_then(|tag| Language::parse(&tag));
    zap_ui::i18n::choose(language.unwrap_or_else(load_language));
    let appearance = option("theme")
        .and_then(|t| Appearance::from_name(&t))
        .unwrap_or(Appearance::Dark);
    gpui_platform::application()
        .with_assets(zap_ui::kit::KitAssets)
        .run(move |cx: &mut App| {
            zap_ui::init(cx, Theme::new(appearance, Density::Compact));
            zap_ui::native::quit_like_an_app("ZapDesigner", cx);
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.)));
            let window = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("ZapDesigner".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| zap_ui::kit::root(window, cx, Shell::new),
            );
            zap_ui::native::quit_unless_opened(window, cx);
            cx.activate(true);
        });
}
