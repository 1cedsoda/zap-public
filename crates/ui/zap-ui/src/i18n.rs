//! The languages of the UI (docs/19-next.typ, "UI languages: English and Chinese").
//!
//! Every text the editor shows is a message of `i18n/<language>.ftl` (Fluent) and read with [`t!`](crate::t);
//! `tools/check_strings.py` fails on text in view code that is not, and on keys a language lacks. Numbers and units
//! are engineering data and stay as they are in every language.
//!
//! The language is one value per process, not a GPUI global: the models and `Display`-like helpers that make texts
//! have no `App` at hand, and two windows in two languages are not wanted.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use gpui::{App, SharedString};

/// A language of the UI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    #[default]
    English,
    /// Simplified Chinese.
    Chinese,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::English, Language::Chinese];

    /// `en` or `zh`: in settings, the start-up option `lang` and requests to the editor server.
    pub fn tag(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Chinese => "zh",
        }
    }

    /// The language's name in itself, which is how someone who cannot read the current one finds it.
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Chinese => "简体中文",
        }
    }

    /// The language of a locale (`zh-CN`, `en_US.UTF-8`, `zh`), if the UI has it.
    pub fn parse(locale: &str) -> Option<Language> {
        let primary = locale.split(['-', '_', '.', '@']).next()?;
        Language::ALL
            .into_iter()
            .find(|language| language.tag().eq_ignore_ascii_case(primary))
    }

    /// The first of the reader's locales the UI has, in the order of preference; English without one.
    pub fn preferred<S: AsRef<str>>(locales: impl IntoIterator<Item = S>) -> Language {
        locales
            .into_iter()
            .find_map(|locale| Language::parse(locale.as_ref()))
            .unwrap_or_default()
    }

    /// The other language.
    pub fn next(self) -> Language {
        match self {
            Language::English => Language::Chinese,
            Language::Chinese => Language::English,
        }
    }

    fn source(self) -> &'static str {
        match self {
            Language::English => include_str!("../i18n/en.ftl"),
            Language::Chinese => include_str!("../i18n/zh.ftl"),
        }
    }

    fn texts(self) -> &'static Texts {
        static TEXTS: [OnceLock<Texts>; 2] = [OnceLock::new(), OnceLock::new()];
        TEXTS[self as usize].get_or_init(|| Texts::new(self))
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Language::English as u8);

/// The language the UI is in.
pub fn language() -> Language {
    if CURRENT.load(Ordering::Relaxed) == Language::Chinese as u8 {
        Language::Chinese
    } else {
        Language::English
    }
}

/// Switches the language and redraws every window. Texts that views made before (titles of tabs, placeholders) are
/// theirs to make again: [`crate::Workspace::set_language`] does so for the editor.
pub fn set_language(language: Language, cx: &mut App) {
    choose(language);
    cx.refresh_windows();
}

/// Sets the language without a window, before the first one opens.
pub fn choose(language: Language) {
    CURRENT.store(language as u8, Ordering::Relaxed);
}

struct Texts {
    bundle: FluentBundle<FluentResource>,
    /// The messages without arguments: most of the chrome, drawn every frame.
    fixed: HashMap<String, SharedString>,
}

impl Texts {
    fn new(language: Language) -> Texts {
        let (resource, _) = parsed(language);
        let keys: Vec<String> = resource
            .entries()
            .filter_map(|entry| match entry {
                fluent_syntax::ast::Entry::Message(m) => Some(m.id.name.to_owned()),
                _ => None,
            })
            .collect();
        let locale = language.tag().parse().unwrap_or_default();
        let mut bundle = FluentBundle::new_concurrent(vec![locale]);
        // The isolation marks around arguments are for right-to-left text; the canvas fonts draw them as boxes.
        bundle.set_use_isolating(false);
        bundle.add_resource_overriding(resource);
        let mut fixed = HashMap::new();
        for key in keys {
            let mut errors = Vec::new();
            let text = bundle
                .get_message(&key)
                .and_then(|m| m.value())
                .map(|p| bundle.format_pattern(p, None, &mut errors).into_owned());
            if let (Some(text), true) = (text, errors.is_empty()) {
                fixed.insert(key, SharedString::from(text));
            }
        }
        Texts { bundle, fixed }
    }

    fn text(&self, key: &str, arguments: &[(&'static str, FluentValue<'_>)]) -> Option<SharedString> {
        if let Some(text) = self.fixed.get(key) {
            return Some(text.clone());
        }
        let pattern = self.bundle.get_message(key)?.value()?;
        let args: FluentArgs<'_> = arguments
            .iter()
            .map(|(name, value)| (*name, value.clone()))
            .collect();
        let text = self.bundle.format_pattern(pattern, Some(&args), &mut Vec::new());
        Some(SharedString::from(text.into_owned()))
    }
}

/// The messages of a language and whether its file parsed without an error.
fn parsed(language: Language) -> (FluentResource, bool) {
    match FluentResource::try_new(language.source().to_owned()) {
        Ok(resource) => (resource, true),
        Err((resource, _)) => (resource, false),
    }
}

/// The text of `key` in the current language; for keys made at run time (`command-edit-undo`). `None` for a key
/// without a message.
pub fn lookup(key: &str) -> Option<SharedString> {
    language().texts().text(key, &[])
}

/// `text` of the engine in the current language ([`zap_protocol::phrases`]); what is no phrase of it stays.
pub fn said(text: &str) -> SharedString {
    if language() == Language::English {
        return text.to_owned().into();
    }
    let translate = |key: &str, args: &[(&'static str, String)]| {
        let args: Vec<_> = args
            .iter()
            .map(|(name, value)| (*name, value.argument()))
            .collect();
        let message = language().texts().text(&format!("said-{key}"), &args)?;
        Some(message.to_string())
    };
    zap_protocol::phrases::say(text, &translate).into()
}
/// What [`t!`](crate::t) calls. A key without a message shows as itself; the string check keeps that from shipping.
pub fn message(key: &'static str, arguments: &[(&'static str, FluentValue<'_>)]) -> SharedString {
    language()
        .texts()
        .text(key, arguments)
        .unwrap_or_else(|| SharedString::new_static(key))
}

/// A text a view keeps: a message, read in the language of the frame that draws it, or a fixed text (a file name).
/// Titles, labels and placeholders set once at construction are of this type, so a change of the language needs no
/// view to set them again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Message(&'static str),
    /// A name with a message after it: `main.zap · Form`.
    Named(SharedString, &'static str),
    Fixed(SharedString),
}

impl Text {
    /// The message `key`, which takes no arguments.
    pub const fn of(key: &'static str) -> Text {
        Text::Message(key)
    }

    pub fn shown(&self) -> SharedString {
        match self {
            Text::Message(key) => message(key, &[]),
            Text::Named(name, key) => format!("{name} · {}", message(key, &[])).into(),
            Text::Fixed(text) => text.clone(),
        }
    }
}

impl<S: Into<SharedString>> From<S> for Text {
    fn from(text: S) -> Text {
        Text::Fixed(text.into())
    }
}
/// A value a message takes: text, or a count, which picks the plural.
pub trait Argument {
    fn argument(&self) -> FluentValue<'_>;
}

macro_rules! texts {
    ($($t:ty),*) => {$(
        impl Argument for $t {
            fn argument(&self) -> FluentValue<'_> {
                FluentValue::from(AsRef::<str>::as_ref(self))
            }
        }
    )*};
}
texts!(str, String, SharedString);

macro_rules! counts {
    ($($t:ty),*) => {$(
        impl Argument for $t {
            fn argument(&self) -> FluentValue<'_> {
                FluentValue::from(*self)
            }
        }
    )*};
}
counts!(usize, u16, u32, u64, i32, i64);

impl<T: Argument + ?Sized> Argument for &T {
    fn argument(&self) -> FluentValue<'_> {
        (**self).argument()
    }
}

/// The text of a message in the UI's language, as a `SharedString`: `t!("panel-findings")`,
/// `t!("conflicts-count", count = n)`.
#[macro_export]
macro_rules! t {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::message($key, &[$((stringify!($name), $crate::i18n::Argument::argument(&$value))),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_parse_and_have_every_command_and_panel() {
        for language in Language::ALL {
            assert!(parsed(language).1, "{language:?} has a syntax error");
            choose(language);
            for command in crate::model::commands::CommandId::ALL {
                assert!(
                    !crate::model::commands::title(command).contains(command.id()),
                    "{language:?}: {}",
                    command.id()
                );
            }
            for panel in crate::model::workbench::PanelId::ALL {
                assert_ne!(panel.title().as_ref(), panel.id(), "{language:?}");
            }
        }
        choose(Language::English);
    }

    #[test]
    fn the_english_commands_are_called_as_in_the_registry() {
        choose(Language::English);
        for command in crate::model::commands::CommandId::ALL {
            assert_eq!(crate::model::commands::title(command).as_ref(), command.title());
        }
    }

    #[test]
    fn the_reader_locale_picks_the_language() {
        assert_eq!(Language::parse("zh_CN.UTF-8"), Some(Language::Chinese));
        assert_eq!(Language::parse("zh-Hans-SG"), Some(Language::Chinese));
        assert_eq!(Language::parse("C"), None);
        assert_eq!(
            Language::preferred(["de-DE", "zh-CN", "en-US"]),
            Language::Chinese
        );
        assert_eq!(Language::preferred(["de-DE"]), Language::English);
    }

    #[test]
    fn counts_pick_the_plural_and_arguments_carry_no_marks() {
        choose(Language::English);
        assert_eq!(t!("conflicts-count", count = 1usize), "1 conflict");
        assert_eq!(t!("conflicts-count", count = 1234usize), "1234 conflicts");
        assert_eq!(t!("focus-net", name = "VCC"), "Focus: net VCC");
        choose(Language::Chinese);
        assert_eq!(t!("conflicts-count", count = 1usize), "1 个冲突");
        choose(Language::English);
    }
}
