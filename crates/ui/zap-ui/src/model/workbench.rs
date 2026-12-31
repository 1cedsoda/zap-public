//! The window's arrangement as data: which panels there are and on which side, and what one user keeps of it
//! per project. The desktop writes it to `.zap/workbench.json` next to `zap.toml` (never part of the design's
//! sources), the browser keeps the same text in its local storage.

use crate::i18n::Text;
use crate::kit::{AreaLayout, DockLayout, DockSide, IconName};
use zap_base::grid::ViewGrids;
use zap_base::num::Nm;
use zap_client::Canvas;
use zap_client::grid::{Grids, Guide, GuideAxis};
use zap_client::layers::{LayerSet, Layers};
use zap_client::layout::CopperSide;
use zap_protocol::{CommandId, ViewKey};

/// The file name under the project's `.zap` directory.
pub const FILE: &str = "workbench.json";

/// A panel of the left or right dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PanelId {
    Project,
    Outline,
    Search,
    Library,
    Inspector,
    Findings,
    Layers,
    Quote,
    Ready,
    Current,
    Tests,
    Session,
}

impl PanelId {
    /// The command that shows it, or hides it when it has the focus.
    pub fn command(self) -> CommandId {
        match self {
            PanelId::Project => CommandId::PanelProject,
            PanelId::Outline => CommandId::PanelOutline,
            PanelId::Search => CommandId::PanelSearch,
            PanelId::Library => CommandId::PanelLibrary,
            PanelId::Inspector => CommandId::PanelInspector,
            PanelId::Findings => CommandId::PanelFindings,
            PanelId::Layers => CommandId::PanelLayers,
            PanelId::Quote => CommandId::PanelQuote,
            PanelId::Ready => CommandId::PanelReady,
            PanelId::Current => CommandId::PanelCurrent,
            PanelId::Tests => CommandId::PanelTests,
            PanelId::Session => CommandId::PanelSession,
        }
    }
    /// In the order of the icon strips.
    pub const ALL: [PanelId; 12] = [
        PanelId::Project,
        PanelId::Outline,
        PanelId::Search,
        PanelId::Library,
        PanelId::Inspector,
        PanelId::Findings,
        PanelId::Layers,
        PanelId::Quote,
        PanelId::Ready,
        PanelId::Current,
        PanelId::Tests,
        PanelId::Session,
    ];

    /// The stable id: in the saved arrangement and the start-up option `panel`.
    pub fn id(self) -> &'static str {
        match self {
            PanelId::Project => "project",
            PanelId::Outline => "outline",
            PanelId::Search => "search",
            PanelId::Library => "library",
            PanelId::Inspector => "inspector",
            PanelId::Findings => "findings",
            PanelId::Layers => "layers",
            PanelId::Quote => "quote",
            PanelId::Ready => "ready",
            PanelId::Current => "current",
            PanelId::Tests => "tests",
            PanelId::Session => "session",
        }
    }

    pub fn from_id(id: &str) -> Option<PanelId> {
        PanelId::ALL.into_iter().find(|p| p.id() == id)
    }

    pub fn title(self) -> gpui::SharedString {
        self.text().shown()
    }

    /// Its title as a message, for views that keep it.
    pub fn text(self) -> Text {
        Text::of(match self {
            PanelId::Project => "panel-project",
            PanelId::Outline => "panel-outline",
            PanelId::Search => "panel-search",
            PanelId::Library => "panel-library",
            PanelId::Inspector => "panel-inspector",
            PanelId::Findings => "panel-findings",
            PanelId::Layers => "panel-layers",
            PanelId::Quote => "panel-quote",
            PanelId::Ready => "panel-ready",
            PanelId::Current => "panel-current",
            PanelId::Tests => "panel-tests",
            PanelId::Session => "panel-session",
        })
    }
    pub fn icon(self) -> IconName {
        match self {
            PanelId::Project => IconName::FolderOpen,
            PanelId::Outline => IconName::ListTree,
            PanelId::Search => IconName::Search,
            PanelId::Library => IconName::Library,
            PanelId::Inspector => IconName::Settings,
            PanelId::Findings => IconName::TriangleAlert,
            PanelId::Layers => IconName::Layers,
            PanelId::Quote => IconName::Tag,
            PanelId::Ready => IconName::CircleCheck,
            PanelId::Current => IconName::Lightbulb,
            PanelId::Tests => IconName::Waveform,
            PanelId::Session => IconName::Users,
        }
    }

    pub fn side(self) -> DockSide {
        match self {
            PanelId::Project | PanelId::Outline | PanelId::Search | PanelId::Library => DockSide::Left,
            PanelId::Inspector
            | PanelId::Findings
            | PanelId::Layers
            | PanelId::Quote
            | PanelId::Ready
            | PanelId::Current
            | PanelId::Tests
            | PanelId::Session => DockSide::Right,
        }
    }
}

/// A pinned guide line: vertical at `x` or horizontal at `y`, in nanometers.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedGuide {
    pub view: ViewKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<Nm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<Nm>,
}

impl SavedGuide {
    /// The pinned guides of `grids`.
    pub fn pinned(grids: &Grids) -> Vec<SavedGuide> {
        grids
            .guides
            .iter()
            .flat_map(|(view, guides)| guides.iter().map(move |g| (view, g)))
            .filter(|(_, g)| g.pinned)
            .map(|(view, g)| SavedGuide {
                view: view.clone(),
                x: (g.axis == GuideAxis::X).then_some(g.at),
                y: (g.axis == GuideAxis::Y).then_some(g.at),
            })
            .collect()
    }

    /// Puts `saved` in place of the guides of `grids`.
    pub fn restore(saved: &[SavedGuide], grids: &mut Grids) {
        grids.guides.clear();
        for guide in saved {
            let axes = [(GuideAxis::X, guide.x), (GuideAxis::Y, guide.y)];
            for (axis, at) in axes.into_iter().filter_map(|(a, at)| Some((a, at?))) {
                grids.guides.entry(guide.view.clone()).or_default().push(Guide {
                    axis,
                    at,
                    pinned: true,
                });
            }
        }
    }
}
/// A named set of layers of the sheets or of the board.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedLayers {
    /// `schematic` or `board`.
    pub canvas: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// The copper layer shown alone (`top`, `inner(1)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub single: Option<String>,
}

/// The canvases whose layers have names of their own; the image of a file has those of its format.
const LAYERED: [(Canvas, &str); 3] = [
    (Canvas::Schematic, "schematic"),
    (Canvas::Board, "board"),
    (Canvas::File, "file"),
];

impl SavedLayers {
    pub fn of(layers: &Layers) -> Vec<SavedLayers> {
        let saved = |(canvas, set): (Canvas, &LayerSet)| SavedLayers {
            canvas: LAYERED
                .iter()
                .find(|(of, _)| *of == canvas)
                .map_or_else(String::new, |(_, word)| (*word).to_owned()),
            name: set.name.clone(),
            hidden: set.hidden.iter().cloned().collect(),
            single: set.single.map(CopperSide::name),
        };
        layers.all_sets().map(saved).collect()
    }

    /// Puts `saved` in place of the sets of `layers`.
    pub fn restore(saved: &[SavedLayers], layers: &mut Layers) {
        layers.clear_sets();
        for of in saved {
            let Some((canvas, _)) = LAYERED.iter().find(|(_, word)| *word == of.canvas) else {
                continue;
            };
            layers.put(
                *canvas,
                LayerSet {
                    name: of.name.clone(),
                    hidden: of.hidden.iter().cloned().collect(),
                    single: of.single.as_deref().and_then(CopperSide::parse),
                },
            );
        }
    }
}

/// What is saved; every part is optional, so a partial file still restores what it has.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Workbench {
    #[serde(default)]
    pub left: DockLayout,
    #[serde(default)]
    pub right: DockLayout,
    /// The centre's panes with their tabs (`view:schematic`, `view:board`, `file:<path>`) and splits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centre: Option<AreaLayout>,
    /// Grid and snap steps chosen in the window; what is not in here comes from the project.
    #[serde(default, skip_serializing_if = "ViewGrids::is_empty")]
    pub grids: ViewGrids,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<SavedGuide>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_sets: Vec<SavedLayers>,
    /// The inspector shows technical names alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub technical_names: bool,
}

impl Workbench {
    /// Pretty JSON, ending in a newline.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// The arrangement of a saved text; `None` for one that does not parse (it is then ignored, not fatal).
    pub fn from_json(text: &str) -> Option<Workbench> {
        serde_json::from_str(text).ok()
    }
}
