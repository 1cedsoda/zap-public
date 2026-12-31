//! The browser shell: the WebSocket adapter and the window with the workspace.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::StreamExt as _;
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, TaskExt as _, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions, div, point,
    px, size,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CloseEvent, MessageEvent, WebSocket};
use zap_client::ConnectionError;
use zap_protocol::{Hello, Role};
use zap_ui::i18n::Language;
use zap_ui::kit::{Label, SeverityBadge, color, px16, theme};
use zap_ui::model::script::Script;
use zap_ui::model::workbench::Workbench;
use zap_ui::theme::{Appearance, Density, Severity, Theme};
use zap_ui::{Endpoint, Incoming, Link, Session, SessionEvent, Workspace, WorkspaceEvent, t};

use crate::{downloads, drawings};

/// A query parameter (`?name=value`), percent-decoded.
fn option(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    search.trim_start_matches('?').split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (key == name).then(|| decode(value))
    })
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(b) => {
                        out.push(b);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn log(message: &str) {
    web_sys::console::log_1(&format!("[zap-web] {message}").into());
}

/// The editor server this page came from: its WebSocket next to the page (`wss` for a page over HTTPS, under
/// the path prefix of a gateway if there is one), and the host for display.
fn server() -> Option<(String, String)> {
    let location = web_sys::window()?.location();
    let scheme = if location.protocol().ok()? == "https:" {
        "wss"
    } else {
        "ws"
    };
    let host = location.host().ok()?;
    let path = location.pathname().ok()?;
    let directory = path.rfind('/').map_or("/", |end| &path[..=end]);
    Some((format!("{scheme}://{host}{directory}session"), host))
}

/// Opens a WebSocket to `url` and returns the session's connection to it.
fn connect(url: &str, outbox: zap_ui::Outbox) -> Result<Link, String> {
    let socket = WebSocket::new(url).map_err(|e| format!("{e:?}"))?;
    // Messages sent before the socket opened wait here.
    let queue: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let opened = Rc::new(Cell::new(false));
    let on_open = {
        let (socket, queue, opened) = (socket.clone(), queue.clone(), opened.clone());
        Closure::<dyn FnMut()>::new(move || {
            log("connected");
            opened.set(true);
            for text in queue.borrow_mut().drain(..) {
                let _ = socket.send_with_str(&text);
            }
        })
    };
    socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    on_open.forget();
    socket.set_binary_type(web_sys::BinaryType::Arraybuffer);
    let on_message = {
        let (outbox, mut pieces) = (outbox.clone(), zap_protocol::packed::Pieces::default());
        Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            let data = event.data();
            let message = match (data.as_string(), data.dyn_ref::<js_sys::ArrayBuffer>()) {
                (Some(text), _) => zap_protocol::decode_server(&text),
                (None, Some(frame)) => match pieces.take(&js_sys::Uint8Array::new(frame).to_vec()) {
                    Some(message) => message,
                    None => return,
                },
                (None, None) => return,
            };
            match message {
                Ok(message) => {
                    let _ = outbox.unbounded_send(Incoming::Message(Box::new(message)));
                }
                Err(error) => log(&format!("unreadable message: {error}")),
            }
        })
    };
    socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
    let on_close = {
        let (outbox, url) = (outbox.clone(), url.to_owned());
        Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
            let reason = match event.reason() {
                // The browser hides why a handshake failed.
                _ if !opened.get() => t!("page-unreachable").into(),
                r if r.is_empty() => t!("page-closed", code = event.code()).into(),
                r => r,
            };
            let _ = outbox.unbounded_send(Incoming::Closed(reason));
            if opened.get() {
                return_later(&url);
            }
        })
    };
    socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
    on_close.forget();
    Ok(Link::new(move |message| {
        let text = zap_protocol::encode(&message).map_err(|e| ConnectionError::closed(e.to_string()))?;
        match socket.ready_state() {
            WebSocket::CONNECTING => {
                queue.borrow_mut().push(text);
                Ok(())
            }
            WebSocket::OPEN => socket
                .send_with_str(&text)
                .map_err(|e| ConnectionError::closed(format!("{e:?}"))),
            // Untranslated: errors name their cause in English, as those of the server do.
            _ => Err(ConnectionError::closed("the WebSocket is closed".to_owned())),
        }
    }))
}

/// Loads the page again at the person's next click or key once the server at `url` answers: a hosted session is paused
/// while nobody uses it, and a request resumes it. Not by itself, or a forgotten tab would keep the session running.
fn return_later(url: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let (asking, url) = (Rc::new(Cell::new(false)), url.to_owned());
    let on_input = Closure::<dyn FnMut()>::new(move || {
        if asking.replace(true) {
            return;
        }
        log("reconnecting");
        let Ok(socket) = WebSocket::new(&url) else {
            asking.set(false);
            return;
        };
        let answered = {
            let socket = socket.clone();
            Closure::<dyn FnMut()>::new(move || {
                let _ = socket.close();
                if let Some(window) = web_sys::window() {
                    let _ = window.location().reload();
                }
            })
        };
        socket.set_onopen(Some(answered.as_ref().unchecked_ref()));
        answered.forget();
        let asking = asking.clone();
        let refused = Closure::<dyn FnMut()>::new(move || asking.set(false));
        socket.set_onerror(Some(refused.as_ref().unchecked_ref()));
        refused.forget();
    });
    for event in ["pointerdown", "keydown"] {
        let _ = window.add_event_listener_with_callback(event, on_input.as_ref().unchecked_ref());
    }
    on_input.forget();
}
/// The browser's store of window arrangements; `None` where the user blocks it.
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

/// Where the browser keeps the language the user chose.
const LANGUAGE: &str = "zap.language";

/// The Chinese font beside the page: a subset of Noto Sans SC (`tools/cjk_font.py`), megabytes that only readers of
/// Chinese load.
const CHINESE_FONT: &str = "NotoSansSC-b3682f0327bf.ttf";

/// The language the page starts in: `?lang=`, the one the user chose before, or the browser's.
fn preferred_language() -> Language {
    let stored = || storage().and_then(|s| s.get_item(LANGUAGE).ok().flatten());
    option("lang")
        .or_else(stored)
        .and_then(|tag| Language::parse(&tag))
        .unwrap_or_else(|| {
            let locales = web_sys::window().map(|w| w.navigator().languages());
            Language::preferred(locales.into_iter().flatten().filter_map(|l| l.as_string()))
        })
}

/// Shows the editor in `language`, after its font arrived. Without the font it stays as it is: a page of boxes
/// helps nobody.
fn show_in(language: Language, workspace: WeakEntity<Workspace>, cx: &mut App) {
    thread_local!(static LOADED: Cell<bool> = const { Cell::new(false) });
    if language == zap_ui::i18n::language() {
        return;
    }
    if language == Language::English || LOADED.get() {
        let _ = workspace.update(cx, |w, cx| w.set_language(language, cx));
        return;
    }
    cx.spawn(async move |cx| {
        let font = match fetch(CHINESE_FONT).await {
            Ok(font) => font,
            Err(error) => return log(&format!("the Chinese font did not load: {error:?}")),
        };
        cx.update(|cx| {
            if let Err(error) = cx.text_system().add_fonts(vec![font.into()]) {
                return log(&format!("the Chinese font is not usable: {error}"));
            }
            LOADED.set(true);
            let _ = workspace.update(cx, |w, cx| w.set_language(language, cx));
        });
    })
    .detach();
}

/// The bytes at `url`, relative to the page.
async fn fetch(url: &str) -> Result<Vec<u8>, JsValue> {
    // Untranslated: for the browser's console.
    let window = web_sys::window().ok_or("no window")?;
    let response: web_sys::Response = JsFuture::from(window.fetch_with_str(url)).await?.dyn_into()?;
    if !response.ok() {
        return Err(format!("status {}", response.status()).into());
    }
    let buffer = JsFuture::from(response.array_buffer()?).await?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}
/// The page: the workspace, or why there is none.
enum Shell {
    /// With what restores the window's arrangement once the project is known, and then saves its changes.
    Workspace(Entity<Workspace>, Vec<Subscription>),
    Failed(SharedString),
}

impl Shell {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Shell {
        let Some((url, host)) = server() else {
            return Shell::Failed(t!("page-no-address"));
        };
        let (outbox, inbox) = zap_ui::inbox();
        let link = match connect(&url, outbox) {
            Ok(link) => link,
            Err(error) => return Shell::Failed(format!("{host}: {error}").into()),
        };
        let user = option("user").unwrap_or_else(|| "browser".to_owned());
        let mut hello = Hello::new(user, Role::Writer);
        hello.project = option("project").filter(|p| !p.is_empty());
        hello.packed = true;
        let session = cx.new(|cx| Session::new(link, inbox, hello, cx));
        if option("probe").is_some() {
            // One console line per frame and per edit-to-screen sample, read by scripts/e2e.mjs.
            session.update(cx, |s, _| {
                s.set_probe(|line| web_sys::console::log_1(&format!("[zap-probe] {line}").into()))
            });
        }
        session.update(cx, |s, cx| s.set_endpoint(Endpoint::Server(host), cx));
        let workspace = cx.new(|cx| Workspace::new(session.clone(), window, cx));
        let joined = cx.subscribe_in(
            &session,
            window,
            move |shell: &mut Shell, session, event: &SessionEvent, window, cx| {
                if *event == SessionEvent::Joined
                    && let Some(project) = session.read(cx).info().map(|i| i.project.clone())
                {
                    // By server too: one gateway may serve projects of the same name under different paths.
                    shell.keep_workbench(format!("zap.workbench:{url}|{project}"), window, cx);
                }
            },
        );
        let chosen = cx.subscribe(&workspace, |_, workspace, event: &WorkspaceEvent, cx| {
            if let WorkspaceEvent::LanguageChosen(language) = event {
                if !storage().is_some_and(|s| s.set_item(LANGUAGE, language.tag()).is_ok()) {
                    log("the language was not saved: the browser refused");
                }
                show_in(*language, workspace.downgrade(), cx);
            }
        });
        // The first frame is in English when the reader's language needs a font that is still to come.
        show_in(preferred_language(), workspace.downgrade(), cx);
        let script = Script::read(option);
        workspace.update(cx, |w, cx| w.set_script(script, window, cx));
        let (files, mut picked) = futures_channel::mpsc::unbounded();
        drawings::accept_drops(files.clone());
        let asked = cx.subscribe(
            &workspace,
            move |_, workspace, event: &WorkspaceEvent, cx| match event {
                WorkspaceEvent::PickDrawing => drawings::pick(".dxf,.svg,.png,.jpg,.jpeg", &files),
                WorkspaceEvent::PickBoard => drawings::pick(".idx,.xml,.emn", &files),
                WorkspaceEvent::SaveFile { name, data } => {
                    let written = downloads::save(name, &data.0);
                    workspace.update(cx, |w, cx| w.saved(written, cx));
                }
                _ => {}
            },
        );
        let target = workspace.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            while let Some((name, data)) = picked.next().await {
                let taken = target.update_in(cx, |w, window, cx| w.import_file(&name, data, window, cx));
                if taken.is_err() {
                    return;
                }
            }
        })
        .detach();
        Shell::Workspace(workspace, vec![joined, chosen, asked])
    }

    /// Takes back the arrangement stored under `key` and stores every change of it there.
    fn keep_workbench(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let Shell::Workspace(workspace, subscriptions) = self else {
            return;
        };
        let saved = storage()
            .and_then(|s| s.get_item(&key).ok().flatten())
            .and_then(|text| Workbench::from_json(&text));
        if let Some(saved) = saved {
            workspace.update(cx, |w, cx| w.restore_layout(saved, window, cx));
        }
        subscriptions.push(
            cx.subscribe(workspace, move |_, workspace, event: &WorkspaceEvent, cx| {
                if *event != WorkspaceEvent::LayoutChanged {
                    return;
                }
                let text = workspace.read(cx).layout(cx).to_json();
                let stored = storage().is_some_and(|s| s.set_item(&key, &text).is_ok());
                if !stored {
                    log("the window arrangement was not saved: the browser refused");
                }
            }),
        );
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        {
            let error = match self {
                Shell::Workspace(workspace, _) => {
                    return div().size_full().child(workspace.clone()).into_any_element();
                }
                Shell::Failed(error) => error.clone(),
            };
            let t = theme(cx);
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px16(t.spacing.sm))
                .bg(color(t.colors.background))
                .child(SeverityBadge::new(Severity::Error))
                .child(Label::new(error))
                .into_any_element()
        }
    }
}

pub fn start() {
    gpui_platform::web_init();
    let appearance = option("theme")
        .and_then(|t| Appearance::from_name(&t))
        .unwrap_or(Appearance::Dark);
    gpui_platform::single_threaded_web()
        .with_assets(zap_ui::kit::KitAssets)
        .run(move |cx: &mut App| {
            zap_ui::init(cx, Theme::new(appearance, Density::Compact));
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.)));
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("ZapDesigner".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| zap_ui::kit::root(window, cx, Shell::new),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
