//! Start-up options of a workspace, the same natively (`--view board` arguments) and in the browser
//! (`?view=board`): what to show once the first snapshot arrived. The screenshot scripts use them.

use super::Selected;
use super::commands::CommandId;
use zap_base::files::Renderer;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Script {
    /// `schematic`, `board`, `3d`, `code`.
    pub view: Option<CommandId>,
    /// An instance path, or a row id (`net:VCC`, `file:src/main.zap`).
    pub select: Option<Selected>,
    /// A file to open, with an optional zero-based line (`src/main.zap:12`), which asks for its code.
    pub open: Option<(String, Option<u32>)>,
    /// The renderer to open it in, instead of the preferred one (`zap_base::files::Renderer::name`).
    pub renderer: Option<Renderer>,
    /// Panels to show ([`super::workbench::PanelId::id`]), and `findings-table`, `conflicts` or `compare`
    /// for a view of the centre.
    pub panels: Vec<String>,
    /// Put this net or instance in focus on every canvas.
    pub focus: Option<String>,
    /// What the board's copper is colored by (`layers`, `nets`, `mixed`).
    pub copper: Option<CommandId>,
    /// Both canvases follow each other's focus.
    pub follow: bool,
    /// Open the palette and type this (`file:` prefix: the file palette).
    pub palette: Option<String>,
    /// Measure edit to screen: move this instance on the board this many times, one move after the
    /// previous one reached the screen (`r_top:20`), then report the summary through the probe and the log.
    pub bench: Option<(String, u32)>,
}

impl Script {
    /// Reads the options through `get` (an argument or query parameter by name).
    pub fn read(get: impl Fn(&str) -> Option<String>) -> Script {
        let view = get("view").and_then(|v| match v.as_str() {
            "schematic" => Some(CommandId::ShowSchematic),
            "board" => Some(CommandId::ShowBoard),
            "3d" => Some(CommandId::Toggle3d),
            "code" => Some(CommandId::ShowCode),
            _ => None,
        });
        let select = get("select")
            .filter(|s| !s.is_empty())
            .map(|s| Selected::from_row_id(&s).unwrap_or(Selected::Instance(s)));
        let open = get("open")
            .filter(|s| !s.is_empty())
            .map(|s| match s.rsplit_once(':') {
                Some((file, line)) if line.chars().all(|c| c.is_ascii_digit()) && !line.is_empty() => (
                    file.to_owned(),
                    Some(line.parse::<u32>().unwrap_or(1).saturating_sub(1)),
                ),
                _ => (s, None),
            });
        let panels = get("panel")
            .map(|p| {
                p.split(',')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Script {
            view,
            select,
            open,
            renderer: get("renderer").and_then(|r| Renderer::parse(&r)),
            panels,
            focus: get("focus").filter(|f| !f.is_empty()),
            copper: get("copper").and_then(|c| match c.as_str() {
                "layers" => Some(CommandId::CopperByLayer),
                "nets" => Some(CommandId::CopperByNet),
                "mixed" => Some(CommandId::CopperMixed),
                _ => None,
            }),
            follow: get("follow").is_some(),
            palette: get("palette"),
            bench: get("bench").and_then(|b| {
                let (instance, count) = b.rsplit_once(':').unwrap_or((b.as_str(), "20"));
                Some((instance.to_owned(), count.parse().ok()?))
            }),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Script::default()
    }
}
