//! What the native shells (desktop, gallery) share around the window: diagnostics when there is no window
//! to show them in.

use std::fmt::{Debug, Display};
use std::io::Write as _;

use gpui::{App, KeyBinding, Menu, MenuItem, QuitMode, Task, actions};

actions!(zap_app, [Quit]);

/// Ends the program with its last window on every platform, and on macOS also by the menu `name` and cmd-q,
/// which an application has to provide itself.
pub fn quit_like_an_app(name: &'static str, cx: &mut App) {
    cx.set_quit_mode(QuitMode::LastWindowClosed);
    cx.on_action(|_: &Quit, cx| cx.quit());
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([Menu::new(name).items([MenuItem::action(t!("menu-quit", name = name), Quit)])]);
    }
}

struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let _ = writeln!(
                std::io::stderr().lock(),
                "[{} {}] {}",
                record.level(),
                record.target(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

/// Prints the records of GPUI and wgpu (the GPU chosen, why a window failed) to stderr: up to the level
/// in `ZAP_LOG` (`error`, `warn`, `info`, `debug`, `trace`, `off`), errors without it.
pub fn log_to_stderr() {
    let level = std::env::var("ZAP_LOG")
        .ok()
        .and_then(|level| level.parse().ok())
        .unwrap_or(log::LevelFilter::Error);
    if log::set_logger(&Stderr).is_ok() {
        log::set_max_level(level);
    }
}

/// Ends the program with the reason on stderr when its first window cannot open (no usable GPU or
/// display); a process without a window would otherwise run on unseen.
pub fn quit_unless_opened<T: 'static, E: Display + Debug + 'static>(
    window: Task<Result<T, E>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        if let Err(error) = window.await {
            // Untranslated: a line for the terminal.
            let _ = writeln!(std::io::stderr().lock(), "the window did not open: {error:#}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
