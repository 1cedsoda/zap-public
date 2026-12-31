//! The commands of the registry ([`zap_protocol::command`]) in the window: what the palette lists, and how a palette id
//! routes back to a command. The workspace executes [`Route`]s; nothing here touches GPUI state.

use crate::i18n::lookup;
use crate::kit::Command;
use gpui::SharedString;
use zap_protocol::Role;
pub use zap_protocol::command::CommandId;
use zap_protocol::document::TEMPLATES;
use zap_protocol::op::SYMBOL_STYLES;

/// A binding with the platform's primary modifier: cmd on macOS, ctrl elsewhere (the browser included, which
/// keeps most of a Mac's cmd keys to itself).
macro_rules! primary {
    ($keys:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $keys)
        } else {
            concat!("ctrl-", $keys)
        }
    };
}
pub(crate) use primary;

/// What the palette calls `command` in the UI's language: `command-<id>` of the Fluent files. The label of the registry
/// is English, for those without a window.
pub fn title(command: CommandId) -> SharedString {
    let id = command.id();
    lookup(&format!("command-{}", id.replace(['.', '_'], "-"))).unwrap_or_else(|| id.into())
}

/// [`title`] without the group before the colon, for a button that stands among its group: "Rotate Selection".
pub fn short_title(command: CommandId) -> SharedString {
    let title = title(command);
    match title.split_once([':', '：']) {
        Some((_, rest)) => rest.trim_start().to_owned().into(),
        None => title,
    }
}
/// [`short_title`] without the hint in brackets, for a menu.
pub fn menu_title(command: CommandId) -> SharedString {
    let title = short_title(command);
    let end = title
        .find(" (")
        .or_else(|| title.find('（'))
        .unwrap_or(title.len());
    title.get(..end).unwrap_or_default().to_owned().into()
}
/// What a palette id asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Command(CommandId),
    /// Open a project file in the code view.
    Open(String),
    /// Make a document from this template of `zap_protocol::document::TEMPLATES`.
    Document(String),
    /// Draw the standard symbols in this style of `zap_protocol::op::SYMBOL_STYLES`.
    SymbolStyle(&'static str),
    /// Make the fab folder; in spite of findings or not.
    Export(bool),
    /// Put the crosshair on copper of the board: `kind` is the argument of `board.go_to_copper` that takes `name`.
    Copper {
        kind: &'static str,
        name: String,
    },
    /// Open the "Insert Part" form for a catalog component (`Resistor`).
    Insert(String),
}

/// The prefix of the file entries of the "open file" palette.
pub const OPEN_PREFIX: &str = "open:";

/// The prefix of the entries of the "Insert Part" palette.
pub const INSERT_PREFIX: &str = "insert:";

/// The prefix of the entries of "Generate Documentation".
pub const DOCUMENT_PREFIX: &str = "document:";
/// The prefix of the entries of "Symbol Style".
pub const STYLE_PREFIX: &str = "symbol-style:";
/// The prefix of the entries of "Export for Fabrication".
pub const EXPORT_PREFIX: &str = "export:";
/// The prefix of the entries of "Go to the Net or Pad".
pub const COPPER_PREFIX: &str = "copper:";
/// The arguments of `board.go_to_copper`.
const COPPER_KINDS: [&str; 2] = ["net", "pad"];
pub fn route(id: &str) -> Option<Route> {
    if let Some(path) = id.strip_prefix(OPEN_PREFIX) {
        return (!path.is_empty()).then(|| Route::Open(path.to_owned()));
    }
    if let Some(template) = id.strip_prefix(DOCUMENT_PREFIX) {
        let known = TEMPLATES.contains(&template);
        return known.then(|| Route::Document(template.to_owned()));
    }
    if let Some(style) = id.strip_prefix(STYLE_PREFIX) {
        let known = SYMBOL_STYLES.iter().find(|s| **s == style);
        return known.map(|s| Route::SymbolStyle(s));
    }
    if let Some(with_errors) = id.strip_prefix(EXPORT_PREFIX) {
        return with_errors.parse().ok().map(Route::Export);
    }
    if let Some(copper) = id.strip_prefix(COPPER_PREFIX) {
        let (kind, name) = copper.split_once(':')?;
        let kind = COPPER_KINDS.into_iter().find(|k| *k == kind)?;
        return Some(Route::Copper {
            kind,
            name: name.to_owned(),
        });
    }
    if let Some(component) = id.strip_prefix(INSERT_PREFIX) {
        return super::build::catalog_part(component).map(|p| Route::Insert(p.component.to_owned()));
    }
    CommandId::from_id(id).map(Route::Command)
}

/// The palette entries for `role` (commands it may not run are left out).
pub fn palette(role: Role) -> Vec<Command> {
    CommandId::ALL
        .into_iter()
        .filter(|c| *c != CommandId::OpenPalette && c.allowed(role))
        .map(|c| {
            let command = Command::new(c.id(), title(c));
            match c.keys().or(c.canvas_keys()) {
                Some(keys) => command.keys(keys),
                None => command,
            }
        })
        .collect()
}

/// A tooltip of `text` with the command's key (`Undo (ctrl-z)`).
pub fn tooltip(text: &str, command: CommandId) -> String {
    match command.keys() {
        Some(keys) => format!("{text} ({keys})"),
        None => text.to_owned(),
    }
}

/// The palette entries of "open file": one per project file.
pub fn files<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<Command> {
    paths
        .into_iter()
        .map(|path| Command::new(format!("{OPEN_PREFIX}{path}"), path.to_owned()))
        .collect()
}

/// The palette entries of "Generate Documentation": one per template.
pub fn documents() -> Vec<Command> {
    let entry = |template: &&str| {
        let title = lookup(&format!("document-{template}")).unwrap_or_else(|| (*template).into());
        Command::new(format!("{DOCUMENT_PREFIX}{template}"), title)
    };
    TEMPLATES.iter().map(entry).collect()
}

/// The palette entries of "Symbol Style".
pub fn symbol_styles() -> Vec<Command> {
    let entry = |style: &&str| {
        let title = lookup(&format!("symbol-style-{style}")).unwrap_or_else(|| (*style).into());
        Command::new(format!("{STYLE_PREFIX}{style}"), title)
    };
    SYMBOL_STYLES.iter().map(entry).collect()
}
/// The palette entries of "Export for Fabrication": of a board without findings, or in spite of them.
pub fn exports() -> Vec<Command> {
    let entry = |with_errors: bool, title| Command::new(format!("{EXPORT_PREFIX}{with_errors}"), title);
    vec![
        entry(false, t!("export-clean")),
        entry(true, t!("export-with-errors")),
    ]
}
/// The palette entries of "Go to the Net or Pad".
pub fn copper(mut nets: Vec<String>, mut pads: Vec<String>) -> Vec<Command> {
    let [net, pad] = COPPER_KINDS;
    let entry = |kind: &str, name: &str, title| Command::new(format!("{COPPER_PREFIX}{kind}:{name}"), title);
    for names in [&mut nets, &mut pads] {
        names.sort_by(|a, b| crate::kit::natural_cmp(a, b));
        names.dedup();
    }
    let nets = nets.iter().map(|n| entry(net, n, t!("copper-net", name = n)));
    let pads = pads.iter().map(|p| entry(pad, p, t!("copper-pad", name = p)));
    nets.chain(pads).collect()
}
/// The palette entries of "Insert Part": one per catalog part.
pub fn parts() -> Vec<Command> {
    super::build::CATALOG
        .iter()
        .map(|p| {
            Command::new(
                format!("{INSERT_PREFIX}{}", p.component),
                t!("insert-named", name = p.component),
            )
        })
        .collect()
}
