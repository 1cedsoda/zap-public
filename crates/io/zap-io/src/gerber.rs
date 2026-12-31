//! Manufacturing outputs (`docs/06-production.typ`, `docs/13-interop.typ`): Gerber X2 per layer,
//! Excellon drill files (plated and non-plated apart), the Gerber job file, the placement file and the
//! bill of materials, from a design and its board. Pure: everything is returned as bytes, writing files
//! is the caller's business.
//!
//! ```text
//! collect   FabInput { design, board, footprints, copper, vias } -> FabData   flat, placed, in nm
//! write     rs274x::write(layer)  drill::write(set)  job::write  pnp::write  bom::write_csv/json
//! export    export(&input, &Options) -> Fab { files, diagnostics }            one call for a fab folder
//! read      read::read_gerber(text)  read::read_drill(text) -> Image          any program's files
//! zip       zip::zip(entries)                                                 stored, byte-identical
//! ```
//!
//! Copper that is not a pad (tracks, zones and constructed copper, vias) comes in as
//! [`CopperItem`]s and [`Via`]s on the input; it becomes the same flashes, strokes and regions the pads
//! are, so no writer changes when routing arrives.

pub mod aperture;
pub mod bom;
mod collect;
pub mod drill;
mod error;
pub mod fmt;
pub mod ipc2581;
pub mod ipc356;
pub mod jlcpcb;
pub mod job;
pub mod model;
pub mod pcbway;
pub mod pnp;
pub mod probe;
pub mod read;
pub mod rs274x;
pub mod value;
pub mod x3;
pub mod zip;

use std::collections::BTreeSet;

use zap_base::diag::{Diagnostic, Span};
use zap_model::{Design, Path};

use jlcpcb::Unmatched;

pub use collect::{CopperGeometry, CopperItem, FabInput, PROFILE_WIDTH, Via, collect};
pub use error::FabError;
pub use model::FabData;

#[cfg(test)]
mod tests;

/// The diagnostic codes of this crate. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    /// A part without a placement; it has no copper, no drill holes and no placement row.
    pub const UNPLACED: Code = Code("fab.unplaced");
    /// Placed geometry outside the `i64` nanometer range.
    pub const OVERFLOW: Code = Code("fab.overflow");
    /// A part that an assembler has to order and that has nothing to order it by (error): at JLCPCB the LCSC part number.
    /// JLCPCB's files leave it out, or list it without a number where a stage of the context gives it to JLCPCB.
    pub const NOT_ASSEMBLED: Code = Code("fab.not_assembled");
    /// A variant that is made on another board than the one it is to share a file with (error).
    pub const OTHER_BOARD: Code = Code("fab.other_board");
}

/// The program that wrote the files (`%TF.GenerationSoftware`, the job file's header).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Software {
    pub vendor: String,
    pub application: String,
    pub version: String,
    /// The job file's `CreationDate` (ISO 8601). `None` leaves it out, so the same input gives the same
    /// bytes; the core reads no clock.
    pub date: Option<String>,
}

impl Default for Software {
    fn default() -> Software {
        Software {
            vendor: "ZapDesigner".to_owned(),
            application: "zap".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            date: None,
        }
    }
}

/// What an export writes besides the board itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub software: Software,
    /// How the BOM prints values (`DisplayOptions::ascii()` gives `Ohm` and `+-`).
    pub display: zap_base::units::DisplayOptions,
    /// Also write the parts list and the placement file in the form of this assembler ([`jlcpcb`], [`pcbway`]).
    pub assembler: Option<Assembler>,
    /// What the files are made in spite of. The job file names it, so that nobody takes them for a board without findings.
    pub findings: Vec<Diagnostic>,
}

/// One output file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FabFile {
    /// A plain file name (`sensor-node-F_Cu.gbr`).
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Whose form the files of an assembler have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Assembler {
    /// Anybody: columns every program reads, rotations of IPC-7351.
    #[default]
    Generic,
    Jlcpcb,
    Pcbway,
}

impl Assembler {
    /// As a file name has it: `sensor-node-jlcpcb-cpl.csv`.
    pub fn name(self) -> &'static str {
        match self {
            Assembler::Generic => "generic",
            Assembler::Jlcpcb => "jlcpcb",
            Assembler::Pcbway => "pcbway",
        }
    }
}
/// The parts one assembly stage puts on the board.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageParts {
    /// Who does it, and gets files of that form.
    pub by: Assembler,
    /// Somebody solders it: whatever part is at hand, no order number is needed.
    pub by_hand: bool,
    pub parts: BTreeSet<Path>,
}

/// No waiver covers it: the assembler would leave the part off all the same. A stage by hand is how a design says so.
///
/// `fab.not_assembled` for the parts of `lines` (by instance path) in a stage that orders them and has nothing to order them
/// by: at JLCPCB an LCSC number, elsewhere an offer or a shelf. Where nothing was chosen at all, it says so once.
pub fn without_number(
    design: &Design,
    lines: &[bom::BomLine],
    stages: &[StageParts],
    designators: &zap_model::Designators,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut ordered = 0;
    for stage in stages.iter().filter(|s| !s.by_hand) {
        for line in lines {
            let by_jlcpcb = stage.by == Assembler::Jlcpcb;
            let has_number = match by_jlcpcb {
                true => jlcpcb::lcsc(line).is_some(),
                false => line.supply.as_ref().is_some_and(|s| !s.distributor.is_empty()),
            };
            let paths = line.references.iter().filter_map(|r| Path::parse(r));
            for path in paths.filter(|p| stage.parts.contains(p)) {
                ordered += 1;
                if has_number {
                    continue;
                }
                let name = designators.reference(&path);
                let (what, who) = match by_jlcpcb {
                    true => ("LCSC number", "JLCPCB"),
                    false => ("order number", "its assembler"),
                };
                let span = design.instance(&path).map_or(Span::DETACHED, |i| i.span);
                let message = format!("`{name}` (`{path}`) has no {what}, and {who} is to place it");
                out.push(
                    Diagnostic::error(codes::NOT_ASSEMBLED, span, message)
                        .with_path(path.to_string())
                        .with_hint(
                            "choose a part that has one with `zap lock` (after `zap supply fetch`), or give it to a stage by \
                             hand: `hand(InHouse, parts: [..])`",
                        ),
                );
            }
        }
    }
    if out.len() == ordered && ordered > 1 && lines.iter().all(|l| l.supply.is_none()) {
        let span = design.instance(&Path::root()).map_or(Span::DETACHED, |i| i.span);
        let message =
            format!("no part is chosen: the assembler has no order number for any of {ordered} parts");
        return vec![
            Diagnostic::error(codes::NOT_ASSEMBLED, span, message)
                .with_hint("fetch the offers with `zap supply fetch`, then choose the parts with `zap lock`"),
        ];
    }
    out
}

/// What the assembler of one stage gets: only the parts of that stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageFiles {
    pub bom: String,
    /// The placements.
    pub cpl: String,
}

/// A fab folder: the files in a fixed order (Gerbers top to bottom, profile, drills, job, netlist, placement,
/// BOM) and what collecting them found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fab {
    pub files: Vec<FabFile>,
    /// One for each stage of the input.
    pub stages: Vec<StageFiles>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Fab {
    /// The folder as one ZIP archive.
    pub fn zip(&self) -> Result<Vec<u8>, FabError> {
        zip::zip(self.files.iter().map(|f| (f.name.as_str(), f.bytes.as_slice())))
    }
}

/// The parts list, by instance path, with what each line is bought as.
fn purchase_lines(input: &FabInput, options: &Options) -> Vec<bom::BomLine> {
    let mut lines = bom::purchased(
        input.design,
        input.footprints,
        &options.display,
        input.stages,
        input.supply,
    );
    if let Some(markets) = input.markets {
        bom::mark_market(&mut lines, markets);
    }
    lines
}

/// The lines of the parts list that `stage` has, by instance path.
pub fn stage_lines(input: &FabInput, options: &Options, stage: &StageParts) -> Vec<bom::BomLine> {
    let input = FabInput {
        stages: std::slice::from_ref(stage),
        ..*input
    };
    let mut lines = purchase_lines(&input, options);
    lines.retain(|line| {
        let first = line.references.first().and_then(|r| Path::parse(r));
        first.is_some_and(|path| stage.parts.contains(&path))
    });
    lines
}

/// What `input` puts on its board, for a file that describes several variants ([`ipc2581`]), and what collecting it found.
/// `name` is that of the variant.
pub fn variant(input: &FabInput, options: &Options, name: &str) -> (ipc2581::Variant, Vec<Diagnostic>) {
    let (data, diagnostics) = collect(input);
    let variant = ipc2581::Variant {
        name: name.to_owned(),
        data,
        lines: purchase_lines(input, options),
    };
    (variant, diagnostics)
}

/// Every manufacturing file of `input`.
pub fn export(input: &FabInput, options: &Options) -> Fab {
    let (data, diagnostics) = collect(input);
    let name = &data.name;
    let mut files = Vec::new();
    let mut job_entries = Vec::new();
    let mut used = BTreeSet::new();
    for layer in &data.layers {
        let mut file = format!("{name}-{}.gbr", layer.function.file_suffix());
        // Two stackup layers of one function (two silk layers on top) keep apart by their names.
        if !used.insert(file.clone()) {
            file = format!("{name}-{}-{}.gbr", layer.function.file_suffix(), layer.name);
            used.insert(file.clone());
        }
        job_entries.push((
            file.clone(),
            layer.function.file_function(),
            layer.function.polarity().to_owned(),
        ));
        files.push(FabFile {
            name: file,
            bytes: rs274x::write(layer, &options.software).into_bytes(),
        });
    }
    let purchased = purchase_lines(input, options);
    for layer in x3::layers(&data, &purchased, &options.software) {
        let file = format!("{name}-{}.gbr", layer.suffix);
        job_entries.push((file.clone(), layer.function, "Positive".to_owned()));
        files.push(FabFile {
            name: file,
            bytes: layer.text.into_bytes(),
        });
    }
    for set in &data.drills {
        let file = format!("{name}-{}.drl", set.file_suffix());
        job_entries.push((file.clone(), set.file_function(), "Positive".to_owned()));
        files.push(FabFile {
            name: file,
            bytes: drill::write(set, &options.software).into_bytes(),
        });
    }
    files.push(FabFile {
        name: format!("{name}-job.gbrjob"),
        bytes: job::write(&data, &job_entries, options).into_bytes(),
    });
    files.push(FabFile {
        name: format!("{name}-netlist.ipc"),
        bytes: ipc356::write(&data, &options.software).into_bytes(),
    });
    files.push(FabFile {
        name: format!("{name}-pos.csv"),
        bytes: pnp::write(&data.parts).into_bytes(),
    });
    let designated = |mut lines: Vec<bom::BomLine>| {
        if let Some(designators) = input.designators {
            bom::designate(&mut lines, designators);
        }
        lines
    };
    let lines = designated(purchased);
    files.push(FabFile {
        name: format!("{name}-bom.csv"),
        bytes: bom::write_csv(&lines).into_bytes(),
    });
    files.push(FabFile {
        name: format!("{name}-bom.json"),
        bytes: bom::write_json(name, &lines).into_bytes(),
    });
    let of_stage = |stage: &StageParts| designated(stage_lines(input, options, stage));
    let mut stages = Vec::new();
    for stage in input.stages {
        let lines = of_stage(stage);
        stages.push(files_for(stage.by, &lines, &data, Unmatched::Keep));
    }
    if let Some(by) = options.assembler {
        let made = if input.stages.is_empty() {
            files_for(by, &lines, &data, Unmatched::LeaveOut)
        } else {
            let own = input.stages.iter().filter(|s| s.by == by && !s.by_hand);
            let lines: Vec<bom::BomLine> = own.flat_map(of_stage).collect();
            files_for(by, &lines, &data, Unmatched::Keep)
        };
        for (what, text) in [("bom", made.bom), ("cpl", made.cpl)] {
            files.push(FabFile {
                name: format!("{name}-{}-{what}.csv", by.name()),
                bytes: text.into_bytes(),
            });
        }
    }
    Fab {
        files,
        stages,
        diagnostics,
    }
}

/// What an assembler gets of `lines`, which name the parts as `data` does.
fn files_for(by: Assembler, lines: &[bom::BomLine], data: &FabData, unmatched: Unmatched) -> StageFiles {
    match by {
        Assembler::Jlcpcb => {
            let made = jlcpcb::assembly(lines, &data.parts, unmatched);
            StageFiles {
                bom: made.bom,
                cpl: made.cpl,
            }
        }
        Assembler::Pcbway => {
            let made = pcbway::assembly(lines, &data.parts);
            StageFiles {
                bom: made.bom,
                cpl: made.cpl,
            }
        }
        Assembler::Generic => {
            let of: BTreeSet<&String> = lines.iter().flat_map(|l| &l.references).collect();
            let parts = data.parts.iter().filter(|p| of.contains(&p.reference));
            StageFiles {
                bom: bom::write_csv(lines),
                cpl: pnp::write(&parts.cloned().collect::<Vec<_>>()),
            }
        }
    }
}

/// The files a fabricator takes for the bare board: the Gerbers and drill files without the component layers.
pub fn is_board_file(name: &str) -> bool {
    let is_component_layer = name.ends_with("-pnp_top.gbr") || name.ends_with("-pnp_bottom.gbr");
    name.ends_with(".gbr") && !is_component_layer || name.ends_with(".drl")
}
