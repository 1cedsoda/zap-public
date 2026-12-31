/// Spacing by voltage (spec section 12.10): the distances of IPC-2221 for function and of IEC 60664-1 for insulation, as data,
/// and the rules that hold a board to them. The routers keep the same distances: they ask `needs` as the rules do.
///
/// The standards are not free. Each table says what it was compared with.
/// What the rules prove is a distance on the board between copper, with the values stated. They do not look at the
/// insulation inside of parts or through the laminate, and replace no test and no certification.

use std::units::*
use std::electrical::*
use std::check::*
use std::insulation::*
use std::fab::FabProfile
use std::passive::{ Resistor, Ferrite }
use std::i18n::{ Text, tr }
use std::layout::drc::{ named, involved, others }

// ---- IPC-2221 ------------------------------------------------------------------------------------------------------------------

struct IpcRow {
  to: Voltage, internal: Length, bare: Length, high: Length, mask: Length, coated: Length, lead: Length, lead_coated: Length,
  /// Revision B has no column of its own for this; there `high` counts.
  lead_high: Option<Length> = None,
}
/// By the DC or peak voltage between conductors; `above` is so much for each volt beyond the last row.
struct IpcTable { rows: [IpcRow], above: IpcRow }
/// IPC-2221B of 2012, table 6-1, "Electrical conductor spacing": B1 internal, B2 external bare up to 3050 m, B3 external bare
/// above, B4 external under a permanent polymer coating, A5 external under a conformal coating, A6 leads and terminations bare
/// up to 3050 m, A7 the same coated. From EMA Design Automation; Ground Plane Studio, Protoflow and Qodex PCB have the same
/// values.
let IPC_2221B = [
  IpcRow { to: 15V, internal: 0.05mm, bare: 0.1mm, high: 0.1mm, mask: 0.05mm, coated: 0.13mm, lead: 0.13mm, lead_coated: 0.13mm },
  IpcRow { to: 30V, internal: 0.05mm, bare: 0.1mm, high: 0.1mm, mask: 0.05mm, coated: 0.13mm, lead: 0.25mm, lead_coated: 0.13mm },
  IpcRow { to: 50V, internal: 0.1mm, bare: 0.6mm, high: 0.6mm, mask: 0.13mm, coated: 0.13mm, lead: 0.4mm, lead_coated: 0.13mm },
  IpcRow { to: 100V, internal: 0.1mm, bare: 0.6mm, high: 1.5mm, mask: 0.13mm, coated: 0.13mm, lead: 0.5mm, lead_coated: 0.13mm },
  IpcRow { to: 150V, internal: 0.2mm, bare: 0.6mm, high: 3.2mm, mask: 0.4mm, coated: 0.4mm, lead: 0.8mm, lead_coated: 0.4mm },
  IpcRow { to: 170V, internal: 0.2mm, bare: 1.25mm, high: 3.2mm, mask: 0.4mm, coated: 0.4mm, lead: 0.8mm, lead_coated: 0.4mm },
  IpcRow { to: 250V, internal: 0.2mm, bare: 1.25mm, high: 6.4mm, mask: 0.4mm, coated: 0.4mm, lead: 0.8mm, lead_coated: 0.4mm },
  IpcRow { to: 300V, internal: 0.2mm, bare: 1.25mm, high: 12.5mm, mask: 0.4mm, coated: 0.4mm, lead: 0.8mm, lead_coated: 0.8mm },
  IpcRow { to: 500V, internal: 0.25mm, bare: 2.5mm, high: 12.5mm, mask: 0.8mm, coated: 0.8mm, lead: 1.5mm, lead_coated: 0.8mm },
]
let IPC_2221B_PER_VOLT = IpcRow {
  to: 1V, internal: 0.0025mm, bare: 0.005mm, high: 0.025mm, mask: 0.00305mm, coated: 0.00305mm, lead: 0.00305mm,
  lead_coated: 0.00305mm,
}
/// IPC-2221C of December 2023, table 6-1: B1 to B3 as before, B4 external under solder mask, B5 external coated, A7 leads bare up
/// to 3050 m, A6 leads coated, A8 leads bare above 3050 m. Read from the picture of the page of the standard that Siemens shows
/// with the permission of IPC; Altium and Protoflow have the same values.
let IPC_2221C = [
  IpcRow { to: 15V, internal: 0.05mm, bare: 0.1mm, high: 0.1mm, mask: 0.075mm, coated: 0.075mm, lead: 0.13mm, lead_coated: 0.13mm, lead_high: 0.13mm },
  IpcRow { to: 30V, internal: 0.05mm, bare: 0.1mm, high: 0.1mm, mask: 0.075mm, coated: 0.075mm, lead: 0.25mm, lead_coated: 0.13mm, lead_high: 0.25mm },
  IpcRow { to: 50V, internal: 0.1mm, bare: 0.64mm, high: 0.64mm, mask: 0.3mm, coated: 0.13mm, lead: 0.4mm, lead_coated: 0.13mm, lead_high: 0.8mm },
  IpcRow { to: 100V, internal: 0.1mm, bare: 0.64mm, high: 1.5mm, mask: 0.3mm, coated: 0.13mm, lead: 0.5mm, lead_coated: 0.13mm, lead_high: 1mm },
  IpcRow { to: 150V, internal: 0.2mm, bare: 0.64mm, high: 3.2mm, mask: 0.8mm, coated: 0.4mm, lead: 0.8mm, lead_coated: 0.4mm, lead_high: 1.6mm },
  IpcRow { to: 170V, internal: 0.2mm, bare: 1.25mm, high: 3.2mm, mask: 0.8mm, coated: 0.4mm, lead: 0.8mm, lead_coated: 0.4mm, lead_high: 1.6mm },
  IpcRow { to: 250V, internal: 0.2mm, bare: 1.25mm, high: 6.4mm, mask: 0.8mm, coated: 0.4mm, lead: 0.8mm, lead_coated: 0.4mm, lead_high: 1.6mm },
  IpcRow { to: 300V, internal: 0.2mm, bare: 1.25mm, high: 12.5mm, mask: 0.8mm, coated: 0.4mm, lead: 0.8mm, lead_coated: 0.4mm, lead_high: 1.6mm },
  IpcRow { to: 500V, internal: 0.25mm, bare: 2.5mm, high: 12.5mm, mask: 1.6mm, coated: 0.8mm, lead: 1.5mm, lead_coated: 0.8mm, lead_high: 3mm },
]
let IPC_2221C_PER_VOLT = IpcRow {
  to: 1V, internal: 0.0025mm, bare: 0.005mm, high: 0.025mm, mask: 0.00305mm, coated: 0.00305mm, lead: 0.00305mm,
  lead_coated: 0.00305mm, lead_high: 0.0061mm,
}
/// Up to here the columns for bare copper and leads at low altitude hold.
let IPC_ALTITUDE = 3050m

/// One column of a table at a peak voltage. Above 500 V most references add the rate for each volt beyond to the last row,
/// some take it times the whole voltage; the larger of the two counts.
fn ipc_of(table: IpcTable, peak: Voltage, column: (IpcRow) -> Length) -> Length {
  let rows = table.rows.filter((r) => peak <= r.to)
  let rate = column(table.above)
  if rows.len > 0 then column(rows[0])
  else more(column(table.rows[table.rows.len - 1]) + rate * ((peak - 500V) / 1V), rate * (peak / 1V))
}
fn ipc(peak: Voltage, revision: Ipc2221, column: (IpcRow) -> Length) -> Length {
  let b = ipc_of(IpcTable { rows: IPC_2221B, above: IPC_2221B_PER_VOLT }, peak, column)
  let c = ipc_of(IpcTable { rows: IPC_2221C, above: IPC_2221C_PER_VOLT }, peak, column)
  match revision { strictest => more(b, c), revision_b => b, revision_c => c }
}
/// A lead does not need less above that altitude than below it.
fn lead_above(r: IpcRow) -> Length { r.lead_high.or(more(r.high, r.lead)) }
fn ipc_name(revision: Ipc2221) -> Text {
  match revision {
    strictest => tr("spacing.ipc.strictest"),
    revision_b => tr("spacing.ipc.revision_b"),
    revision_c => tr("spacing.ipc.revision_c"),
  }
}

// ---- IEC 60664-1 ---------------------------------------------------------------------------------------------------------------

struct ImpulseRow { to: Voltage, cat_i: Voltage, cat_ii: Voltage, cat_iii: Voltage, cat_iv: Voltage }
/// IEC 60664-1, table F.1: the rated impulse voltage of equipment fed from the mains, by the nominal voltage from line to neutral
/// and the overvoltage category. From the committee draft of edition 3 (109/166/CD) that BEAMA published for comment; the
/// rows for 50 V, 150 V, 300 V and 600 V compared with table 4 of Texas Instruments SLUP419, all with EN 60664-1:2007 (edition 2).
let RATED_IMPULSE = [
  ImpulseRow { to: 50V, cat_i: 330V, cat_ii: 500V, cat_iii: 800V, cat_iv: 1500V },
  ImpulseRow { to: 100V, cat_i: 500V, cat_ii: 800V, cat_iii: 1500V, cat_iv: 2500V },
  ImpulseRow { to: 150V, cat_i: 800V, cat_ii: 1500V, cat_iii: 2500V, cat_iv: 4000V },
  ImpulseRow { to: 300V, cat_i: 1500V, cat_ii: 2500V, cat_iii: 4000V, cat_iv: 6000V },
  ImpulseRow { to: 600V, cat_i: 2500V, cat_ii: 4000V, cat_iii: 6000V, cat_iv: 8000V },
  ImpulseRow { to: 1000V, cat_i: 4000V, cat_ii: 6000V, cat_iii: 8000V, cat_iv: 12000V },
]
/// IEC 60664-1, 4.2.2: the preferred series. Reinforced insulation takes the next one, and 1.6 times any other voltage (5.2.5).
let PREFERRED_IMPULSES = [330V, 500V, 800V, 1500V, 2500V, 4000V, 6000V, 8000V, 12000V]

struct ClearanceRow { impulse: Voltage, degree_1: Length, degree_2: Length, degree_3: Length }
/// IEC 60664-1, table F.2, case A (inhomogeneous field), up to 2000 m. From 109/166/CD; the rows for 0.5 kV, 1.5 kV, 2.5 kV, 4 kV
/// and 6 kV compared with table 5 of SLUP419, all with EN 60664-1:2007 (up to 1.5 kV by eye). Its note 3 on wiring is not used.
let IMPULSE_CLEARANCE = [
  ClearanceRow { impulse: 330V, degree_1: 0.01mm, degree_2: 0.2mm, degree_3: 0.8mm },
  ClearanceRow { impulse: 400V, degree_1: 0.02mm, degree_2: 0.2mm, degree_3: 0.8mm },
  ClearanceRow { impulse: 500V, degree_1: 0.04mm, degree_2: 0.2mm, degree_3: 0.8mm },
  ClearanceRow { impulse: 600V, degree_1: 0.06mm, degree_2: 0.2mm, degree_3: 0.8mm },
  ClearanceRow { impulse: 800V, degree_1: 0.1mm, degree_2: 0.2mm, degree_3: 0.8mm },
  ClearanceRow { impulse: 1000V, degree_1: 0.15mm, degree_2: 0.2mm, degree_3: 0.8mm },
  ClearanceRow { impulse: 1200V, degree_1: 0.25mm, degree_2: 0.25mm, degree_3: 0.8mm },
  ClearanceRow { impulse: 1500V, degree_1: 0.5mm, degree_2: 0.5mm, degree_3: 0.8mm },
  ClearanceRow { impulse: 2000V, degree_1: 1mm, degree_2: 1mm, degree_3: 1mm },
  ClearanceRow { impulse: 2500V, degree_1: 1.5mm, degree_2: 1.5mm, degree_3: 1.5mm },
  ClearanceRow { impulse: 3000V, degree_1: 2mm, degree_2: 2mm, degree_3: 2mm },
  ClearanceRow { impulse: 4000V, degree_1: 3mm, degree_2: 3mm, degree_3: 3mm },
  ClearanceRow { impulse: 5000V, degree_1: 4mm, degree_2: 4mm, degree_3: 4mm },
  ClearanceRow { impulse: 6000V, degree_1: 5.5mm, degree_2: 5.5mm, degree_3: 5.5mm },
  ClearanceRow { impulse: 8000V, degree_1: 8mm, degree_2: 8mm, degree_3: 8mm },
  ClearanceRow { impulse: 10000V, degree_1: 11mm, degree_2: 11mm, degree_3: 11mm },
  ClearanceRow { impulse: 12000V, degree_1: 14mm, degree_2: 14mm, degree_3: 14mm },
  ClearanceRow { impulse: 15000V, degree_1: 18mm, degree_2: 18mm, degree_3: 18mm },
  ClearanceRow { impulse: 20000V, degree_1: 25mm, degree_2: 25mm, degree_3: 25mm },
]

struct PeakRow { peak: Voltage, clearance: Length }
/// IEC 60664-1, table F.8a (F.7a in edition 2), case A: the clearance for the peak of the working voltage, up to 2000 m. From
/// 109/166/CD; all rows compared with EN 60664-1:2007.
let PEAK_CLEARANCE = [
  PeakRow { peak: 330V, clearance: 0.01mm }, PeakRow { peak: 400V, clearance: 0.02mm },
  PeakRow { peak: 500V, clearance: 0.04mm }, PeakRow { peak: 600V, clearance: 0.06mm },
  PeakRow { peak: 800V, clearance: 0.13mm }, PeakRow { peak: 1000V, clearance: 0.26mm },
  PeakRow { peak: 1200V, clearance: 0.42mm }, PeakRow { peak: 1500V, clearance: 0.76mm },
  PeakRow { peak: 2000V, clearance: 1.27mm }, PeakRow { peak: 2500V, clearance: 1.8mm },
  PeakRow { peak: 3000V, clearance: 2.4mm }, PeakRow { peak: 4000V, clearance: 3.8mm },
]

struct AltitudeRow { to: Length, factor: Ratio }
/// IEC 60664-1, table A.2: the factor for clearances above 2000 m. The standard forbids to interpolate, so the next row counts.
/// From 109/166/CD; the row for 5000 m compared with SLUP419, all with EN 60664-1:2007.
let ALTITUDE = [
  AltitudeRow { to: 2000m, factor: 1.0 }, AltitudeRow { to: 3000m, factor: 1.14 }, AltitudeRow { to: 4000m, factor: 1.29 },
  AltitudeRow { to: 5000m, factor: 1.48 }, AltitudeRow { to: 6000m, factor: 1.7 }, AltitudeRow { to: 7000m, factor: 1.95 },
  AltitudeRow { to: 8000m, factor: 2.25 }, AltitudeRow { to: 9000m, factor: 2.62 }, AltitudeRow { to: 10000m, factor: 3.02 },
  AltitudeRow { to: 15000m, factor: 6.67 }, AltitudeRow { to: 20000m, factor: 14.5 },
]

struct CreepageRow {
  rms: Voltage, degree_1: Length, two_i: Length, two_ii: Length, two_iii: Length, three_i: Length, three_ii: Length,
  three_iii: Length,
}
/// IEC 60664-1, table F.5 (F.4 in edition 2), by the r.m.s. working voltage, the pollution degree and the material group. From
/// 109/166/CD; the row for 400 V at degree 2 compared with SLUP419, all with EN 60664-1:2007. A voltage between rows takes the
/// higher row. The two columns for printed wiring, which are smaller and need a solder mask of high quality, are not used.
let CREEPAGE = [
  CreepageRow { rms: 10V, degree_1: 0.08mm, two_i: 0.4mm, two_ii: 0.4mm, two_iii: 0.4mm, three_i: 1mm, three_ii: 1mm, three_iii: 1mm },
  CreepageRow { rms: 12.5V, degree_1: 0.09mm, two_i: 0.42mm, two_ii: 0.42mm, two_iii: 0.42mm, three_i: 1.05mm, three_ii: 1.05mm, three_iii: 1.05mm },
  CreepageRow { rms: 16V, degree_1: 0.1mm, two_i: 0.45mm, two_ii: 0.45mm, two_iii: 0.45mm, three_i: 1.1mm, three_ii: 1.1mm, three_iii: 1.1mm },
  CreepageRow { rms: 20V, degree_1: 0.11mm, two_i: 0.48mm, two_ii: 0.48mm, two_iii: 0.48mm, three_i: 1.2mm, three_ii: 1.2mm, three_iii: 1.2mm },
  CreepageRow { rms: 25V, degree_1: 0.125mm, two_i: 0.5mm, two_ii: 0.5mm, two_iii: 0.5mm, three_i: 1.25mm, three_ii: 1.25mm, three_iii: 1.25mm },
  CreepageRow { rms: 32V, degree_1: 0.14mm, two_i: 0.53mm, two_ii: 0.53mm, two_iii: 0.53mm, three_i: 1.3mm, three_ii: 1.3mm, three_iii: 1.3mm },
  CreepageRow { rms: 40V, degree_1: 0.16mm, two_i: 0.56mm, two_ii: 0.8mm, two_iii: 1.1mm, three_i: 1.4mm, three_ii: 1.6mm, three_iii: 1.8mm },
  CreepageRow { rms: 50V, degree_1: 0.18mm, two_i: 0.6mm, two_ii: 0.85mm, two_iii: 1.2mm, three_i: 1.5mm, three_ii: 1.7mm, three_iii: 1.9mm },
  CreepageRow { rms: 63V, degree_1: 0.2mm, two_i: 0.63mm, two_ii: 0.9mm, two_iii: 1.25mm, three_i: 1.6mm, three_ii: 1.8mm, three_iii: 2mm },
  CreepageRow { rms: 80V, degree_1: 0.22mm, two_i: 0.67mm, two_ii: 0.95mm, two_iii: 1.3mm, three_i: 1.7mm, three_ii: 1.9mm, three_iii: 2.1mm },
  CreepageRow { rms: 100V, degree_1: 0.25mm, two_i: 0.71mm, two_ii: 1mm, two_iii: 1.4mm, three_i: 1.8mm, three_ii: 2mm, three_iii: 2.2mm },
  CreepageRow { rms: 125V, degree_1: 0.28mm, two_i: 0.75mm, two_ii: 1.05mm, two_iii: 1.5mm, three_i: 1.9mm, three_ii: 2.1mm, three_iii: 2.4mm },
  CreepageRow { rms: 160V, degree_1: 0.32mm, two_i: 0.8mm, two_ii: 1.1mm, two_iii: 1.6mm, three_i: 2mm, three_ii: 2.2mm, three_iii: 2.5mm },
  CreepageRow { rms: 200V, degree_1: 0.42mm, two_i: 1mm, two_ii: 1.4mm, two_iii: 2mm, three_i: 2.5mm, three_ii: 2.8mm, three_iii: 3.2mm },
  CreepageRow { rms: 250V, degree_1: 0.56mm, two_i: 1.25mm, two_ii: 1.8mm, two_iii: 2.5mm, three_i: 3.2mm, three_ii: 3.6mm, three_iii: 4mm },
  CreepageRow { rms: 320V, degree_1: 0.75mm, two_i: 1.6mm, two_ii: 2.2mm, two_iii: 3.2mm, three_i: 4mm, three_ii: 4.5mm, three_iii: 5mm },
  CreepageRow { rms: 400V, degree_1: 1mm, two_i: 2mm, two_ii: 2.8mm, two_iii: 4mm, three_i: 5mm, three_ii: 5.6mm, three_iii: 6.3mm },
  CreepageRow { rms: 500V, degree_1: 1.3mm, two_i: 2.5mm, two_ii: 3.6mm, two_iii: 5mm, three_i: 6.3mm, three_ii: 7.1mm, three_iii: 8mm },
  CreepageRow { rms: 630V, degree_1: 1.8mm, two_i: 3.2mm, two_ii: 4.5mm, two_iii: 6.3mm, three_i: 8mm, three_ii: 9mm, three_iii: 10mm },
  CreepageRow { rms: 800V, degree_1: 2.4mm, two_i: 4mm, two_ii: 5.6mm, two_iii: 8mm, three_i: 10mm, three_ii: 11mm, three_iii: 12.5mm },
  CreepageRow { rms: 1000V, degree_1: 3.2mm, two_i: 5mm, two_ii: 7.1mm, two_iii: 10mm, three_i: 12.5mm, three_ii: 14mm, three_iii: 16mm },
]

/// IEC 60664-1, 6.7, table 1: a slot narrower than this does not count, the path runs straight across it. The smaller width it
/// allows below 3 mm of clearance is not used. From 109/166/CD alone.
fn groove(degree: PollutionDegree) -> Length { match degree { degree_1 => 0.25mm, degree_2 => 1mm, degree_3 => 1.5mm } }

// ---- what a design needs -------------------------------------------------------------------------------------------------------

/// A distance between two groups of copper, with where it comes from. `by` is the statement; without one it is the voltage of
/// the nets.
struct Need { apart: Apart, class: InsulationClass, by: Option<Subject>, clearance_from: Text, creepage_from: Text }

fn more(a: Length, b: Length) -> Length { if a > b then a else b }
fn higher(a: Voltage, b: Voltage) -> Voltage { if a > b then a else b }
let ROOT_2 = 1.4142136

/// The rated impulse voltage; 0 V beyond the table.
fn rated_impulse(nominal: Voltage, category: OvervoltageCategory) -> Voltage {
  let rows = RATED_IMPULSE.filter((r) => nominal.max <= r.to)
  if rows.len == 0 then 0V else match category {
    cat_i => rows[0].cat_i, cat_ii => rows[0].cat_ii, cat_iii => rows[0].cat_iii, cat_iv => rows[0].cat_iv,
  }
}
fn reinforced_impulse(of: Voltage) -> Voltage {
  let above = PREFERRED_IMPULSES.filter((p) => p > of)
  if PREFERRED_IMPULSES.any((p) => p == of) and above.len > 0 then above[0] else 1.6 * of
}
/// The lookups give 0 mm beyond their tables, which `is_beyond` tells from a value.
fn impulse_clearance(impulse: Voltage, degree: PollutionDegree) -> Length {
  let rows = IMPULSE_CLEARANCE.filter((r) => impulse <= r.impulse)
  if rows.len == 0 then 0mm else match degree {
    degree_1 => rows[0].degree_1, degree_2 => rows[0].degree_2, degree_3 => rows[0].degree_3,
  }
}
fn peak_clearance(peak: Voltage) -> Length {
  let rows = PEAK_CLEARANCE.filter((r) => peak <= r.peak)
  if rows.len == 0 then 0mm else rows[0].clearance
}
fn creepage_distance(rms: Voltage, degree: PollutionDegree, material: MaterialGroup) -> Length {
  let rows = CREEPAGE.filter((r) => rms <= r.rms)
  if rows.len == 0 then 0mm else match degree {
    degree_1 => rows[0].degree_1,
    degree_2 => match material { group_i => rows[0].two_i, group_ii => rows[0].two_ii, _ => rows[0].two_iii },
    degree_3 => match material { group_i => rows[0].three_i, group_ii => rows[0].three_ii, _ => rows[0].three_iii },
  }
}
fn altitude_factor(altitude: Length) -> Ratio {
  let rows = ALTITUDE.filter((r) => altitude <= r.to)
  if rows.len == 0 then 0.0 else rows[0].factor
}

/// What a barrier has to withstand. 0 V is what nobody states.
struct Stress { impulse: Voltage, working: Voltage }

fn is_reinforced(class: InsulationClass) -> Bool { class == reinforced }
fn withstood(class: InsulationClass, s: Stress) -> Voltage {
  if is_reinforced(class) then reinforced_impulse(s.impulse) else s.impulse
}
fn peak_of(class: InsulationClass, s: Stress) -> Voltage {
  (if is_reinforced(class) then 1.6 else 1.0) * ROOT_2 * s.working
}
/// Clearance by IEC 60664-1, 5.2: for the impulse and for the peak of the working voltage, whichever is more, at the altitude.
fn iec_clearance(class: InsulationClass, s: Stress, e: Environment) -> Length {
  let sea_level = more(impulse_clearance(withstood(class, s), e.pollution.or(degree_3)), peak_clearance(peak_of(class, s)))
  sea_level * altitude_factor(e.altitude.or(2000m))
}
/// Creepage by IEC 60664-1, 5.3: twice that of basic insulation where it is reinforced, and never less than the clearance.
fn iec_creepage(class: InsulationClass, s: Stress, e: Environment) -> Length {
  let single = creepage_distance(s.working, e.pollution.or(degree_3), e.material.or(group_iiib))
  more(if is_reinforced(class) then 2 * single else single, iec_clearance(class, s, e))
}
/// Whether a table of the standard ends before what is asked.
fn is_beyond(class: InsulationClass, s: Stress, e: Environment) -> Bool {
  impulse_clearance(withstood(class, s), e.pollution.or(degree_3)) == 0mm or
    peak_clearance(peak_of(class, s)) == 0mm or
    creepage_distance(s.working, e.pollution.or(degree_3), e.material.or(group_iiib)) == 0mm or
    altitude_factor(e.altitude.or(2000m)) == 0.0
}

fn class_name(class: InsulationClass) -> Text {
  match class {
    functional => tr("spacing.class.functional"),
    basic => tr("spacing.class.basic"),
    supplementary => tr("spacing.class.supplementary"),
    reinforced => tr("spacing.class.reinforced"),
  }
}

/// A coating is not credited: IEC 60664-3 allows it only after tests of the coated board. Inside the laminate the standard gives
/// no distance and asks for tests; copper on one inner layer keeps the clearance of air, which is more than solid insulation
/// of that voltage needs.
fn iec_need(
  a: Set<Conn>, b: Option<Set<Conn>>, class: InsulationClass, s: Stress, e: Environment, by: Subject, edge: Bool, holes: Bool,
) -> Need {
  let clearance = iec_clearance(class, s, e)
  Need {
    apart: Apart {
      a, b, inner: clearance, covered: clearance, bare: clearance, lead: clearance, creepage: iec_creepage(class, s, e),
      groove: groove(e.pollution.or(degree_3)), edge, holes, solid: class != functional,
    },
    class,
    by: by,
    clearance_from: tr("spacing.from.impulse", class: class_name(class), impulse: s.impulse, working: s.working),
    creepage_from: tr("spacing.from.working", class: class_name(class), working: s.working),
  }
}

/// Whether two groups of nets have one in common.
fn overlap(a: Set<Conn>, b: Set<Conn>) -> Bool { a.values.any((x) => b.values.any((y) => net_of(x) == net_of(y))) }

fn all_mains() -> [Mains] {
  let stated: Set<Mains> = all
  stated.values
}
fn all_insulations() -> [Insulation] {
  let stated: Set<Insulation> = all
  stated.values
}

/// The mains on a side of a barrier.
fn mains_at(i: Insulation, mains: [Mains]) -> [Mains] {
  mains.filter((m) => overlap(m.nets, i.of) or (match i.others { Some(o) => overlap(m.nets, o), None => true }))
}
fn most(of: [Voltage]) -> Voltage { if of.len == 0 then 0V else of.max() }
fn stress_of(i: Insulation, mains: [Mains]) -> Stress {
  let fed = mains_at(i, mains)
  let rated = most(fed.map((m) => rated_impulse(m.nominal, m.category)))
  let nominal = most(fed.map((m) => m.nominal.max))
  Stress {
    impulse: match i.impulse { Some(v) => v.max, None => rated },
    working: match i.working { Some(v) => higher(v.max, nominal), None => nominal },
  }
}
/// Whether IEC 60664-1 says the distance. A `functional` one without an impulse voltage has the one of IPC-2221: for its
/// `working` voltage, else for those of the nets.
fn is_judged(i: Insulation) -> Bool {
  i.class != functional or (match i.impulse { Some(_) => true, None => false })
}
fn is_worked(i: Insulation) -> Bool { not is_judged(i) and (match i.working { Some(_) => true, None => false }) }
/// Those that say themselves what is between their sides.
fn telling(barriers: [Insulation]) -> [Insulation] { barriers.filter((i) => is_judged(i) or is_worked(i)) }
/// Whether a net is on a side of a barrier.
fn is_at(i: Insulation, n: Conn) -> Bool {
  overlap(i.of, [n]) or (match i.others { Some(o) => overlap(o, [n]), None => true })
}

/// Parts that carry a direct current from one ground to another: the voltage between the two is known.
fn ties() -> [Instance] { parts_of(pins).filter((p) => p.fitted and (made_from(p, Resistor) or made_from(p, Ferrite))) }
fn grounds() -> [[Conn]] {
  let returns: Set<Conn> = nets where is Return
  joined_by(returns, if returns.values.len > 1 then ties() else [])
}

/// The distance of IPC-2221 for a DC or peak voltage.
fn ipc_need(a: Set<Conn>, b: Option<Set<Conn>>, peak: Voltage, e: Environment, by: Option<Subject>) -> Need {
  let is_high = e.altitude.or(0m) > IPC_ALTITUDE
  let of = (column: (IpcRow) -> Length) => ipc(peak, e.ipc_2221, column)
  let open = if is_high then of((r) => r.high) else of((r) => r.bare)
  let lead = if is_high then of(lead_above) else of((r) => r.lead)
  let sealed_ = of((r) => r.coated)
  let kept = match e.coating.or(bare) {
    bare => (open, open, lead),
    solder_mask => (of((r) => r.mask), open, lead),
    conformal => (sealed_, sealed_, of((r) => r.lead_coated)),
  }
  let source = tr("spacing.from.ipc", revision: ipc_name(e.ipc_2221), voltage: peak)
  Need {
    apart: Apart {
      a, b, inner: of((r) => r.internal), covered: kept[0], bare: kept[1], lead: kept[2], creepage: 0mm,
      groove: 0mm, edge: false, holes: false, solid: false,
    },
    class: functional,
    by: by,
    clearance_from: source,
    creepage_from: source,
  }
}

/// Every distance the voltages of a design ask for.
fn needs(e: Environment) -> [Need] {
  let mains = all_mains()
  let barriers = all_insulations()
  let within = mains.map((m) => iec_need(m.nets, m.nets, functional,
    Stress { impulse: rated_impulse(m.nominal, m.category), working: m.between.max }, e, m, false, false))
  let across = barriers.filter((i) => is_judged(i)).map((i) =>
      iec_need(i.of, i.others, i.class, stress_of(i, mains), e, i, i.edge, i.holes))
  let worked = barriers.filter((i) => is_worked(i)).map((i) =>
      ipc_need(i.of, i.others, ROOT_2 * i.working.or(0V).max, e, i))
  let pairs = potentials(grounds(), mains, telling(barriers), 60V).pairs
  within + across + worked + pairs.map((p) => ipc_need(p.a, p.b, p.most, e, None))
}

/// Tells the routers and the pours what to keep. The kernel runs it before the board is laid out, and never as a rule.
check Keep(environment: Environment = Environment {}) for layout { keep_apart(needs(environment).map((n) => n.apart)) }

// ---- the rules -------------------------------------------------------------------------------------------------------------------

/// `spacing.clearance`, `spacing.creepage` and `spacing.solid` of what is insulated, and `spacing.function` of the rest.
check Spacing(target: FabProfile, environment: Environment = Environment {}) for layout {
  let asked = needs(environment)
  for n in too_close() {
    let need = asked[n.need]
    let s = n.spot
    let labels = others(s) + (match need.by { Some(by) => [(by, tr("spacing.stated"))], None => [] })
    let is_function = need.class == functional
    let severity = if is_function then warning else error
    let short = if is_function then "spacing.function" else "spacing.clearance"
    let creeping = if is_function then "spacing.function" else "spacing.creepage"
    match n.kind {
      clearance => finding(severity, short, at: involved(s), place: s.place, labels: labels,
        message: tr("spacing.clearance.message", a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit),
        hint: need.clearance_from),
      creepage => finding(severity, creeping, at: involved(s), place: s.place, labels: labels,
        message: tr("spacing.creepage.message", a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit),
        hint: need.creepage_from),
      border => finding(severity, short, at: involved(s), place: s.place, labels: labels,
        message: tr("spacing.clearance.border", a: named(s.items[0]), gap: s.size, limit: s.limit),
        hint: need.creepage_from),
      solid => finding(warning, "spacing.solid", at: involved(s), place: s.place, labels: labels,
        message: tr("spacing.solid.message", a: named(s.items[0]), b: named(s.items[1]), gap: s.size),
        hint: tr("spacing.solid.hint")),
    }
  }
}

fn subject(of: Subject) -> Subject { of }

/// What the rules above would have to know and the design does not say: `spacing.unstated` where insulation is stated and cannot
/// be judged, `spacing.assumed` where only the distance for function is, `spacing.voltage` and `spacing.unknown` of nets.
/// `spacing.unjudged` and `spacing.source` are for `zap ready` alone.
check Unstated(target: FabProfile, environment: Environment = Environment {}) for layout {
  let mains = all_mains()
  let barriers = all_insulations()
  let known = potentials(grounds(), mains, telling(barriers), 60V)
  for i in barriers where is_judged(i) {
    let s = stress_of(i, mains)
    // One finding for all: of two with one code at one place only the first is reported.
    if s.impulse == 0V or s.working == 0V {
      let missing = if s.working > 0V then "spacing.unstated.impulse" else (
        if s.impulse > 0V then "spacing.unstated.working" else "spacing.unstated.both")
      finding(error, "spacing.unstated", at: i, message: tr(missing), hint: tr("spacing.unstated.mains"))
    }
    if s.impulse > 0V and s.working > 0V and is_beyond(i.class, s, environment) {
      finding(error, "spacing.unstated", at: i, message: tr("spacing.unstated.beyond", impulse: s.impulse, working: s.working))
    }
  }
  for m in mains {
    let s = Stress { impulse: rated_impulse(m.nominal, m.category), working: m.between.max }
    if s.impulse == 0V or is_beyond(functional, s, environment) {
      finding(error, "spacing.unstated", at: m, message: tr("spacing.unstated.beyond", impulse: s.impulse, working: s.working))
    }
  }
  let judged = mains.map((m) => subject(m)) + barriers.filter((i) => is_judged(i)).map((i) => subject(i))
  let is_clean_open = match environment.pollution { None => true, _ => false }
  let is_height_open = match environment.altitude { None => true, _ => false }
  // What the context lacks is said of the whole board.
  if judged.len > 0 {
    if is_clean_open or is_height_open {
      let missing = if not is_clean_open then "spacing.unstated.altitude" else (
        if is_height_open then "spacing.unstated.surroundings" else "spacing.unstated.pollution")
      finding(error, "spacing.unstated", at: [], message: tr(missing), hint: tr("spacing.unstated.environment"))
    }
  } else {
    let of = environment.ipc_2221
    let grows = (v: Voltage) => ipc(v, of, (r) => r.high) > ipc(v, of, (r) => r.bare) or
      ipc(v, of, lead_above) > ipc(v, of, (r) => r.lead)
    if is_height_open and known.pairs.any((p) => grows(p.most)) {
      finding(warning, "spacing.assumed", at: [], message: tr("spacing.unstated.altitude"), hint: tr("spacing.unstated.environment"))
    }
  }
  let open = known.high.filter((n) => not barriers.any((i) => is_at(i, n)))
  if open.len > 0 {
    finding(warning, "spacing.assumed", at: open, message: tr("spacing.unstated.barrier", names: open),
      hint: tr("spacing.unstated.barrier_hint"))
  }
  for p in known.strangers {
    finding(warning, "spacing.voltage", at: p[0], labels: [(p[1], tr("spacing.voltage.other"))],
      message: tr("spacing.voltage.apart", a: p[0], b: p[1]), hint: tr("spacing.voltage.apart_hint"))
  }
  // Above 30 V AC and 60 V DC a voltage can hurt somebody. Below, what is not known is only told where it comes in from
  // outside, and all of it to whoever orders the board.
  let hurts = known.top > 60V or known.swing > ROOT_2 * 30V or barriers.any((i) => i.working.or(0V).max > 60V)
  let silent = known.unknown
  let leaving = known.outside
  if silent.nets.len > 0 {
    if judged.len > 0 or hurts {
      finding(warning, "spacing.voltage", at: silent.nets,
        message: tr("spacing.voltage.message", count: silent.nets.len, names: silent.shown), hint: tr("spacing.voltage.hint"))
    } else {
      if leaving.nets.len > 0 {
        finding(info, "spacing.unknown", at: leaving.nets,
          message: tr("spacing.unknown.message", count: leaving.nets.len, names: leaving.shown), hint: tr("spacing.voltage.hint"))
      }
      finding(info, "spacing.unjudged", at: silent.nets,
        message: tr("spacing.voltage.message", count: silent.nets.len, names: silent.shown), hint: tr("spacing.voltage.hint"))
    }
  }
  let read = if judged.len > 0 then "spacing.source.both" else "spacing.source.ipc"
  finding(info, "spacing.source", at: [], message: tr(read, revision: ipc_name(environment.ipc_2221)), hint: tr("spacing.source.hint"))
}
