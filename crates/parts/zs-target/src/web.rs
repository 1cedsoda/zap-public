//! The web target: the neutral artifacts as JSON for the interim renderers of `web/` (SVG for symbol and
//! footprint, three.js for the body). The IR is the format; this target only bundles and reports what
//! the interim renderers do not draw.

use crate::library::Library;
use crate::{Capabilities, Evidence, Fidelity, File, Method, PartBundle, Profile, Target, safe_name};

pub struct Web;

impl Target for Web {
    fn id(&self) -> &'static str {
        "web"
    }
    fn label(&self) -> &'static str {
        "Web"
    }
    fn format(&self) -> &'static str {
        "zs-ir 0 as JSON"
    }
    fn evidence(&self) -> Vec<Evidence> {
        vec![Evidence::new(
            Method::Schema,
            "the IR types themselves, which the renderers mirror",
        )]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            custom_pads: true,
            alternate_pins: false,
            parametric: false,
            models: vec!["glb".into(), "step".into()],
        }
    }
    fn plan(&self, part: &PartBundle, _: &Profile) -> Fidelity {
        let mut f = Fidelity::default();
        if let Some(s) = &part.symbol {
            if s.pins().any(|p| !p.alternates.is_empty()) {
                f.lose(
                    "alternate_pins",
                    &s.name,
                    "the interim symbol renderer shows the primary pin function only",
                );
            }
            if s.units.iter().any(|u| u.alternate_body.is_some()) {
                f.lose(
                    "de_morgan",
                    &s.name,
                    "the interim symbol renderer shows the normal body only",
                );
            }
        }
        f
    }
    fn write(&self, part: &PartBundle, _: &Profile) -> Vec<File> {
        let json = serde_json::to_vec(part).expect("bundle serializes");
        vec![File {
            path: "part.json".into(),
            media_type: "application/json".into(),
            bytes: json,
        }]
    }

    fn write_library(&self, library: &Library, _: &Profile) -> Vec<File> {
        library
            .parts
            .iter()
            .map(|p| File {
                path: format!("parts/{}.json", safe_name(&p.name)),
                media_type: "application/json".into(),
                bytes: serde_json::to_vec(&p.part).expect("bundle serializes"),
            })
            .collect()
    }
}
