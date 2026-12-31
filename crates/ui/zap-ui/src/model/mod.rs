//! The non-visual logic of the views: what the panels show, computed from the client's replica as plain
//! data (tree nodes, inspector rows, finding rows, command routes, text diffs, highlight layers, screen
//! labels, 3D cameras). The GPUI views only draw these.

pub mod build;
pub mod commands;
pub mod compare;
pub mod contexts;
pub mod current;
pub mod document;
pub mod files;
pub mod findings;
pub mod fit;
pub mod insert;
pub mod inspector;
pub mod labels;
pub mod latency;
pub mod modules;
pub mod names;
pub mod orbit;
pub mod order;
pub mod overlay;
pub mod probe;
pub mod proposals;
pub mod quote;
pub mod ready;
pub mod ruler;
pub mod script;
pub mod search;
pub mod source;
pub mod status;
pub mod syntax;
pub mod tools;
pub mod tracks;
pub mod tree;
pub mod vcs;
pub mod waves;
pub mod workbench;

#[cfg(test)]
mod tests;

/// What is selected, as the tree, the canvases and the inspector agree on it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Selected {
    /// A design instance by path (`psu.r_hi`, `led[2]`).
    Instance(String),
    /// A net by name.
    Net(String),
    /// A project file by path (`src/main.zap`).
    File(String),
    /// A track of the board by its name (`t1`), picked by clicking its copper.
    Track(String),
}

impl Selected {
    /// The tree row id (`inst:psu.r_hi`, `net:VCC`, `file:src/main.zap`).
    pub fn row_id(&self) -> String {
        match self {
            Selected::Instance(path) => format!("{}{path}", tree::INSTANCE),
            Selected::Net(name) => format!("{}{name}", tree::NET),
            Selected::File(path) => format!("{}{path}", tree::FILE),
            Selected::Track(name) => format!("track:{name}"),
        }
    }

    /// The selection a tree row stands for; group and folder rows stand for nothing.
    pub fn from_row_id(id: &str) -> Option<Selected> {
        if let Some(path) = id.strip_prefix(tree::INSTANCE) {
            return Some(Selected::Instance(path.to_owned()));
        }
        if let Some(name) = id.strip_prefix(tree::NET) {
            return Some(Selected::Net(name.to_owned()));
        }
        id.strip_prefix(tree::FILE)
            .map(|path| Selected::File(path.to_owned()))
    }

    /// The design path or net name as `zap_client::ViewState::selection` and presence carry it.
    pub fn design_name(&self) -> Option<&str> {
        match self {
            Selected::Instance(path) | Selected::Net(path) => Some(path),
            Selected::File(_) | Selected::Track(_) => None,
        }
    }
}

/// The text of the focus chip.
pub fn focus_label(target: &zap_client::FocusTarget) -> gpui::SharedString {
    match target {
        zap_client::FocusTarget::Net(name) => t!("focus-net", name = name),
        zap_client::FocusTarget::Wiring(path) => t!("focus-wiring", path = path),
    }
}

/// The side the track and zone tools work on.
pub fn copper_side(side: zap_client::layout::CopperSide) -> gpui::SharedString {
    match side {
        zap_client::layout::CopperSide::Top => t!("side-top"),
        zap_client::layout::CopperSide::Inner(n) => t!("side-inner", number = u32::from(n)),
        zap_client::layout::CopperSide::Bottom => t!("side-bottom"),
    }
}
/// What the layer `name` of a board is (`Silk.top`, `mask_bottom`, `Drill.plated`, copper `L1` or `top`); `None`
/// for one the project named itself.
pub fn layer_word(name: &str) -> Option<gpui::SharedString> {
    let name = name.to_lowercase().replace(['.', '_'], "-");
    let word = |kind: &str| crate::i18n::lookup(&format!("layer-{kind}"));
    let side = |of: &str| match of {
        "top" => Some(t!("side-top")),
        "bottom" => Some(t!("side-bottom")),
        _ => None,
    };
    if let Some(whole) = word(&name) {
        return Some(whole);
    }
    let (kind, of) = match name.rsplit_once('-') {
        Some((kind, of)) => (word(kind)?, side(of)?),
        // Copper layers are numbered from the top: `L1`.
        None if name.strip_prefix('l').is_some_and(|n| n.parse::<u8>().is_ok()) => {
            return Some(t!("layer-copper"));
        }
        None => (t!("layer-copper"), side(&name)?),
    };
    Some(t!("layer-on-side", kind = kind, side = of))
}
/// Why an order cannot be stated.
pub fn no_order(why: zap_protocol::order::NoOrder) -> gpui::SharedString {
    use zap_protocol::order::NoOrder;
    match why {
        NoOrder::NoFab => t!("order-no-fab"),
        NoOrder::NotAssembled => t!("order-not-assembled"),
        NoOrder::OwnStages => t!("order-own-stages"),
    }
}
/// Why a command sent nothing.
pub fn command_error(error: &zap_client::command::CommandError) -> gpui::SharedString {
    use zap_client::command::{CommandErrorKind, Nothing};
    match error.kind() {
        CommandErrorKind::Nothing { reason } => match reason {
            Nothing::ChangesNothing(id) => t!("command-changes-nothing", id = id),
            Nothing::NotFound(id) => t!("command-found-nothing", id = id),
            Nothing::NotOutline(text) => t!("log-outline", text = text),
            Nothing::NotNumbers(name, text) => t!("log-not-numbers", name = name, text = text),
            Nothing::NoText(path) => t!("format-no-text", path = path),
            Nothing::Syntax(path) => t!("format-syntax", path = path),
            Nothing::Formatted(path) => t!("format-already", path = path),
            Nothing::Notice(notice) => layout_message(notice),
            Nothing::Drawing(wrong) => drawing_message(wrong),
            Nothing::OneFile => t!("import-board-one-file"),
            Nothing::NotBase64 => t!("import-board-not-base64"),
            Nothing::NoOrder(why) => no_order(*why),
        },
        CommandErrorKind::Connection { source } => source.to_string().into(),
    }
}
/// What is wrong with the form of "import drawing".
fn drawing_message(wrong: &zap_client::drawing::Wrong) -> gpui::SharedString {
    use zap_client::drawing::Wrong;
    match wrong {
        Wrong::NotLength(text) => t!("import-not-length", text = text),
        Wrong::NotSize(text) => t!("import-not-size", text = text),
        Wrong::NotPosition(text) => t!("import-not-position", text = text),
        Wrong::ManyLines => t!("import-many-lines"),
        Wrong::TwoSizes => t!("import-two-sizes"),
        Wrong::NotSide(text) => t!("import-not-side", text = text),
        Wrong::NoSide(target) => t!("import-no-side", target = target),
        Wrong::NetOffCopper => t!("import-net-off-copper"),
        Wrong::NetOfLines => t!("import-net-of-lines"),
        Wrong::NotDrawn(text) => t!("import-not-drawn", text = text),
        Wrong::NotTarget(text) => t!("import-not-target", text = text),
        Wrong::NoSymbol => t!("import-name-symbol"),
        Wrong::NoWidth => t!("import-no-width"),
        Wrong::NotTrace(text) => t!("import-not-trace", text = text),
        Wrong::NotPercent(text) => t!("import-not-percent", text = text),
        Wrong::NotArea(text) => t!("import-not-area", text = text),
        Wrong::NotAngle(text) => t!("import-not-angle", text = text),
        Wrong::OfDrawings(name) => t!("import-of-drawings", name = name),
        Wrong::OfPictures(name) => t!("import-of-pictures", name = name),
    }
}
/// What a layout gesture has to say.
pub fn layout_message(notice: &zap_client::layout::Notice) -> gpui::SharedString {
    use zap_client::layout::Notice;
    match notice {
        Notice::NoRoute(why) => t!("notice-no-route", why = crate::i18n::said(why)),
        Notice::SelectToAlign => t!("notice-select-to-align"),
        Notice::SelectApart => t!("notice-select-apart"),
        Notice::NearPad(part) => t!("notice-near-pad", part = part),
        Notice::NearStart => t!("notice-near-start"),
        Notice::TrackStart => t!("notice-track-start"),
        Notice::BundleStart => t!("notice-bundle-start"),
        Notice::BundleLayer => t!("notice-bundle-layer"),
        Notice::TrackPick => t!("notice-track-pick"),
        Notice::NoVia(to) => t!("notice-no-via", layer = copper_side(*to)),
        Notice::NothingToWrite => t!("notice-nothing-to-write"),
        Notice::NoSwap => t!("notice-no-swap"),
        Notice::ZoneInside => t!("notice-zone-inside"),
        Notice::NameTaken(name) => t!("notice-name-taken", name = name),
    }
}

/// Why a data file could not be read or changed. The reason a parser gives stays in the parser's words.
pub fn data_error(error: &zap_client::data::DataError) -> gpui::SharedString {
    use zap_client::data::DataErrorKind;
    match error.kind() {
        DataErrorKind::Syntax { reason } => t!("data-syntax", reason = reason),
        DataErrorKind::Path { path } => t!("data-path", path = path),
        DataErrorKind::Value { value } => t!("data-value", value = value),
        DataErrorKind::ReadOnly => t!("data-read-only"),
    }
}

/// What a schema has against a value.
pub fn form_problem(problem: &zap_client::data::schema::Problem) -> gpui::SharedString {
    use zap_client::data::schema::Problem;
    match problem {
        Problem::NotOneOf(known) => t!("problem-one-of", known = known.join(", ")),
        Problem::NotText => t!("problem-text"),
        Problem::NotWhole => t!("problem-whole"),
        Problem::NotNumber => t!("problem-number"),
        Problem::NotBool => t!("problem-bool"),
        Problem::NotList => t!("problem-list"),
        Problem::NotTable => t!("problem-table"),
        Problem::UnknownKey => t!("problem-unknown-key"),
        Problem::NoVariant => t!("problem-no-variant"),
    }
}
/// Whether the design path `name` is `path` or inside it (`r1.a`, `led[2]` in `led`).
pub fn within(name: &str, path: &str) -> bool {
    name == path
        || name
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}

/// The schematic sheets of a design: the root (`""`) first, then every instance that holds instances of
/// its own (a block, drawn on a sheet of its own), by path.
pub fn sheets(instances: &[zap_protocol::query::InstanceInfo]) -> Vec<String> {
    let mut blocks: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for i in instances {
        let parent = i.path.rsplit_once('.').map(|(p, _)| p);
        if let Some(parent) = parent.filter(|p| instances.iter().any(|o| o.path == *p)) {
            blocks.insert(parent.to_owned());
        }
    }
    std::iter::once(String::new()).chain(blocks).collect()
}
