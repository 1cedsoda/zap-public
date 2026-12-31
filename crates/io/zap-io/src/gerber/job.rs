//! The Gerber job file (`.gbrjob`, Ucamco's JSON format, 2022): which file is which layer, the board
//! size, thickness and layer count, and the stackup from top to bottom.

use zap_geom::layers::{LayerKind, Side};

use crate::gerber::Options;
use crate::gerber::fmt::{json_str, mm};
use crate::gerber::model::FabData;

/// The job file for `data` naming the Gerber files `files` as `(file name, file function, polarity)`.
pub fn write(data: &FabData, files: &[(String, String, String)], options: &Options) -> String {
    let software = &options.software;
    let mut out = String::from("{\n  \"Header\": {\n    \"GenerationSoftware\": {\n");
    out.push_str(&format!(
        "      \"Vendor\": {},\n      \"Application\": {},\n      \"Version\": {}\n    }}",
        json_str(&software.vendor),
        json_str(&software.application),
        json_str(&software.version)
    ));
    if let Some(date) = &software.date {
        out.push_str(&format!(",\n    \"CreationDate\": {}", json_str(date)));
    }
    out.push_str("\n  },\n  \"GeneralSpecs\": {\n");
    out.push_str(&format!(
        "    \"ProjectId\": {{\n      \"Name\": {}\n    }},\n",
        json_str(&data.name)
    ));
    let (min, max) = data.extent;
    out.push_str(&format!(
        "    \"Size\": {{\n      \"X\": {},\n      \"Y\": {}\n    }},\n",
        mm(zap_base::num::Nm(max.x.0.saturating_sub(min.x.0))),
        mm(zap_base::num::Nm(max.y.0.saturating_sub(min.y.0)))
    ));
    out.push_str(&format!("    \"LayerNumber\": {},\n", data.copper_count));
    out.push_str(&format!(
        "    \"BoardThickness\": {}\n  }},\n",
        mm(data.thickness)
    ));
    out.push_str("  \"FilesAttributes\": [");
    for (i, (path, function, polarity)) in files.iter().enumerate() {
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        out.push_str(&format!(
            "    {{\n      \"Path\": {},\n      \"FileFunction\": {},\n      \"FilePolarity\": {}\n    }}",
            json_str(path),
            json_str(function),
            json_str(polarity)
        ));
    }
    out.push_str("\n  ],\n  \"MaterialStackup\": [");
    let stackup = &data.stackup;
    for (i, layer) in stackup.layers().iter().enumerate() {
        let kind = match layer.kind {
            LayerKind::Copper => "Copper",
            LayerKind::Dielectric => "Dielectric",
            LayerKind::Mask => "SolderMask",
            LayerKind::Silk => "Legend",
            LayerKind::Paste => "SolderPaste",
        };
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        out.push_str(&format!(
            "    {{\n      \"Type\": {},\n      \"Name\": {},\n      \"Thickness\": {},\n      \"Material\": {}",
            json_str(kind),
            json_str(&layer.name),
            mm(layer.thickness),
            json_str(&layer.material)
        ));
        if matches!(layer.kind, LayerKind::Mask | LayerKind::Silk) {
            out.push_str(&format!(",\n      \"Color\": {}", json_str(&layer.material)));
        }
        if layer.kind != LayerKind::Dielectric && layer.kind != LayerKind::Copper {
            let side = stackup.side_of(i).unwrap_or(Side::Top);
            out.push_str(&format!(
                ",\n      \"Notes\": {}",
                json_str(if side.is_bottom() { "Bottom" } else { "Top" })
            ));
        }
        out.push_str("\n    }");
    }
    out.push_str("\n  ]");
    if !options.findings.is_empty() {
        // No key of the format: a reader that knows only those skips it.
        out.push_str(",\n  \"Findings\": [");
        for (i, d) in options.findings.iter().enumerate() {
            out.push_str(if i == 0 { "\n" } else { ",\n" });
            out.push_str(&format!(
                "    {{\n      \"Severity\": {},\n      \"Code\": {},\n      \"Path\": {},\n      \"Message\": {}\n    }}",
                json_str(d.severity.as_str()),
                json_str(d.code.as_str()),
                json_str(d.path.as_deref().unwrap_or_default()),
                json_str(&d.message)
            ));
        }
        out.push_str("\n  ]");
    }
    out.push_str("\n}\n");
    out
}
