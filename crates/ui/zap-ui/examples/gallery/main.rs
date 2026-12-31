//! The `zap_ui::kit` gallery: every component of `zap_ui::kit` in light and dark, natively and in the browser.
//!
//! Options (`--page x` arguments or `ZAP_GALLERY_PAGE`-style environment variables natively, query
//! parameters in the browser): `page` (`layout`, `data`, `inputs`, `overlays`, `dialog`, `palette`,
//! `display`), `theme` (`light`, `dark`), `density` (`compact`, `comfortable`). The screenshot scripts
//! next to this crate use them to capture each page.
#![cfg_attr(target_family = "wasm", no_main)]

mod data;
mod gallery;

#[cfg(target_family = "wasm")]
use gpui::TaskExt as _;
use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, px, size};
use zap_ui::theme::{Appearance, Density, Theme};

use gallery::{Gallery, Page};

/// Startup options of the gallery.
#[derive(Clone, Copy, Debug)]
struct Options {
    page: Page,
    appearance: Appearance,
    density: Density,
}

impl Options {
    fn read() -> Options {
        let page = option("page")
            .and_then(|p| Page::from_name(&p))
            .unwrap_or(Page::Layout);
        let appearance = option("theme")
            .and_then(|t| Appearance::from_name(&t))
            .unwrap_or(Appearance::Light);
        let density = match option("density").as_deref() {
            Some("comfortable") => Density::Comfortable,
            _ => Density::Compact,
        };
        Options {
            page,
            appearance,
            density,
        }
    }
}

/// A `--name value` argument or the environment variable `ZAP_GALLERY_<NAME>` natively; a query
/// parameter (`?name=value`) in the browser.
fn option(name: &str) -> Option<String> {
    #[cfg(not(target_family = "wasm"))]
    {
        let flag = format!("--{name}");
        let args: Vec<String> = std::env::args().collect();
        if let Some(i) = args.iter().position(|a| *a == flag) {
            return args.get(i + 1).cloned();
        }
        std::env::var(format!("ZAP_GALLERY_{}", name.to_uppercase())).ok()
    }
    #[cfg(target_family = "wasm")]
    {
        let search = web_sys::window()?.location().search().ok()?;
        search.trim_start_matches('?').split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (key == name).then(|| value.to_owned())
        })
    }
}

fn run(app: gpui::Application) {
    let options = Options::read();
    app.with_assets(zap_ui::kit::KitAssets).run(move |cx: &mut App| {
        zap_ui::kit::init(cx, Theme::new(options.appearance, options.density));
        gallery::bind_keys(cx);
        #[cfg(not(target_family = "wasm"))]
        zap_ui::native::quit_like_an_app("Zap Gallery", cx);
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.)));
        let window = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("zap-ui gallery".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                zap_ui::kit::root(window, cx, move |window, cx| {
                    Gallery::new(options.page, window, cx)
                })
            },
        );
        #[cfg(not(target_family = "wasm"))]
        zap_ui::native::quit_unless_opened(window, cx);
        #[cfg(target_family = "wasm")]
        window.detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    zap_ui::native::log_to_stderr();
    run(gpui_platform::application());
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    gpui_platform::web_init();
    run(gpui_platform::single_threaded_web());
}
