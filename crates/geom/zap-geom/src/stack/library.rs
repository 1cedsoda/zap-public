//! Materials and stackups with numbers from published pages. Copper of a finished board is thicker than its
//! foil (plating); the numbers are the finished ones where the page gives them.

use crate::layers::{CopperUse, CopperWeight};
use zap_base::num::Nm;

use super::{
    Lamination, LayerStack, Material, MaterialPoint, SheetKind, Source, Span, StackBuilder, StackKind,
};

const fn um(n: i64) -> Nm {
    Nm(n * 1_000)
}

const GHZ: u64 = 1_000_000_000;
const MHZ: u64 = 1_000_000;

/// Prepregs, core and mask as JLCPCB calculates impedances with them; the page states no frequency (entered
/// here at 1 GHz) and no loss.
const JLC_IMPEDANCE: Source = Source {
    url: "https://jlcpcb.com/impedance",
    read: "2026-12-24",
};
const JLC_FLEX: Source = Source {
    url: "https://jlcpcb.com/capabilities/flex-pcb-capabilities",
    read: "2026-12-24",
};
const MULTICB_MATERIALS: Source = Source {
    url: "https://www.multi-circuit-boards.eu/en/pcb-design-aid/layer-buildup/pcb-materials.html",
    read: "2026-12-24",
};
const THINFLEX: Source = Source {
    url: "https://www.multi-circuit-boards.eu/fileadmin/pdf/leiterplatten_material/e_thinflex_w-0505ED-polyimide_www.multi-circuit-boards.eu.pdf",
    read: "2026-12-24",
};
const OSHPARK_FLEX: Source = Source {
    url: "https://docs.oshpark.com/services/flex/",
    read: "2026-12-24",
};

/// Name, frequency, permittivity in thousandths, loss tangent in millionths, source.
type Row = (&'static str, u64, u32, Option<u32>, Source);

const MATERIALS: [Row; 11] = [
    ("Pp7628", GHZ, 4_400, None, JLC_IMPEDANCE),
    ("Pp2116", GHZ, 4_160, None, JLC_IMPEDANCE),
    ("Pp3313", GHZ, 4_100, None, JLC_IMPEDANCE),
    ("Pp1080", GHZ, 3_910, None, JLC_IMPEDANCE),
    ("Fr4", GHZ, 4_600, None, JLC_IMPEDANCE),
    ("Green", GHZ, 3_800, None, JLC_IMPEDANCE),
    ("Isola370hr", GHZ, 4_200, Some(16_000), MULTICB_MATERIALS),
    ("ThinflexW0505", GHZ, 3_300, Some(10_000), THINFLEX),
    // The page gives no frequency for either; entered at 1 GHz.
    ("Polyimide", GHZ, 3_300, None, JLC_FLEX),
    ("Coverlay", GHZ, 2_900, None, JLC_FLEX),
    ("FeliosF775", MHZ, 3_200, None, OSHPARK_FLEX),
];

/// The material called `name`.
pub fn material(name: &str) -> Option<Material> {
    MATERIALS.iter().find(|m| m.0 == name).map(known)
}

/// The names of every material.
pub fn material_names() -> Vec<&'static str> {
    MATERIALS.iter().map(|m| m.0).collect()
}

fn known(&(name, hz, er_milli, loss_ppm, source): &Row) -> Material {
    let point = MaterialPoint {
        hz,
        er_milli,
        loss_ppm,
    };
    Material::new(name, vec![point], Some(source))
}

/// A material of the table; a name that is not in it would be a material without values.
fn get(name: &str) -> Material {
    material(name).unwrap_or_else(|| Material::new(name, Vec::new(), None))
}

fn rigid(name: &str) -> StackBuilder {
    StackBuilder::new(name, StackKind::Rigid).cover(SheetKind::Mask, get("Green"), um(20))
}

fn masked(b: StackBuilder) -> StackBuilder {
    b.cover(SheetKind::Mask, get("Green"), um(20))
}

fn signal(b: StackBuilder, thickness: Nm) -> StackBuilder {
    b.copper(CopperWeight::ONE_OZ, CopperUse::Signal, thickness)
}

fn inner(b: StackBuilder, thickness: Nm) -> StackBuilder {
    b.copper(CopperWeight::HALF_OZ, CopperUse::Mixed, thickness)
}

/// JLCPCB's four-layer 1.6 mm board JLC04161H-7628 (`https://jlcpcb.com/impedance`, read 2026-12-24).
pub fn jlc04161h_7628() -> LayerStack {
    let b = signal(rigid("Jlc04161H_7628"), um(35)).sheet(SheetKind::Prepreg, get("Pp7628"), Nm(210_400));
    let b = inner(b, Nm(15_200)).sheet(SheetKind::Core, get("Fr4"), um(1_065));
    let b = inner(b, Nm(15_200)).sheet(SheetKind::Prepreg, get("Pp7628"), Nm(210_400));
    masked(signal(b, um(35))).pressed_once()
}

/// `build_up + core_layers + build_up` around FR4 cores: 1080 build-up layers (0.0764 mm, JLCPCB's pressed
/// thickness), 2116 prepreg (0.12 mm) between the cores, and cores of equal thickness that fill the board up
/// to `thickness` without mask. `None` if `core_layers` is odd or zero, or nothing is left for the cores.
pub fn hdi(build_up: usize, core_layers: usize, thickness: Nm) -> Option<LayerStack> {
    const FOIL: Nm = Nm(15_200);
    const LASER: Nm = Nm(76_400);
    if core_layers == 0 || !core_layers.is_multiple_of(2) {
        return None;
    }
    let copper = build_up.checked_mul(2)?.checked_add(core_layers)?;
    // Two inner layers are one core; more have foils outside and a core in every other gap.
    let is_core = |gap: usize| core_layers == 2 || gap % 2 == 1;
    let gaps = core_layers - 1;
    let cores = (0..gaps).filter(|g| is_core(*g)).count();
    let count = |n: usize| i64::try_from(n).ok();
    let fixed = um(35)
        .0
        .checked_mul(2)?
        .checked_add(FOIL.0.checked_mul(count(copper.checked_sub(2)?)?)?)?
        .checked_add(LASER.0.checked_mul(count(build_up.checked_mul(2)?)?)?)?
        .checked_add(um(120).0.checked_mul(count(gaps - cores)?)?)?;
    let core = Nm(thickness.0.checked_sub(fixed)? / count(cores)?);
    if core.0 <= 0 {
        return None;
    }
    let mut b = rigid(&format!("Hdi{copper}"));
    for layer in 0..copper {
        b = if layer == 0 || layer + 1 == copper {
            signal(b, um(35))
        } else {
            inner(b, FOIL)
        };
        if layer + 1 == copper {
            break;
        }
        b = if layer < build_up || layer + 1 >= copper - build_up {
            b.sheet(SheetKind::BuildUp, get("Pp1080"), LASER)
        } else if is_core(layer - build_up) {
            b.sheet(SheetKind::Core, get("Fr4"), core)
        } else {
            b.sheet(SheetKind::Prepreg, get("Pp2116"), um(120))
        };
    }
    Some(masked(b).sequential(build_up))
}

/// Eurocircuits' eight-layer HDI pool build-up: three cores in one press, the microvias `L2-L3` drilled in
/// the outer core before it (build-up editor of
/// <https://www.eurocircuits.com/technical-guidelines/hdi-pool-guidelines/designing-for-hdi-pool/>, read
/// 2026-12-24; the variant with 18 µm inner copper). The page's IS370HR values stand for all sheets.
pub fn eurocircuits_hdi8() -> LayerStack {
    let sheet = |b: StackBuilder, kind: SheetKind, t: i64| b.sheet(kind, get("Isola370hr"), um(t));
    let three_plies = |b: StackBuilder| (0..3).fold(b, |b, _| sheet(b, SheetKind::Prepreg, 120));
    let b = sheet(signal(rigid("EurocircuitsHdi8"), um(30)), SheetKind::Prepreg, 70);
    let b = sheet(inner(b, um(18)), SheetKind::Core, 100);
    let b = three_plies(inner(b, um(18)));
    let b = sheet(inner(b, um(18)), SheetKind::Core, 360);
    let b = three_plies(inner(b, um(18)));
    let b = sheet(inner(b, um(18)), SheetKind::Core, 100);
    let b = sheet(inner(b, um(18)), SheetKind::Prepreg, 70);
    masked(signal(b, um(30))).pressed_once()
}

/// A flexible circuit of one or two copper layers of 1/3 oz on 25 µm polyimide, with 12.5 µm coverlay on
/// 15 µm adhesive, as JLCPCB makes it (`https://jlcpcb.com/capabilities/flex-pcb-capabilities`, read
/// 2026-12-24). `None` for any other number of layers.
pub fn flex(copper: usize) -> Option<LayerStack> {
    let cover = |b: StackBuilder| b.cover(SheetKind::Coverlay, get("Coverlay"), Nm(27_500));
    let foil = |b: StackBuilder| b.copper(CopperWeight(333), CopperUse::Signal, um(12));
    let base = |b: StackBuilder| b.sheet(SheetKind::FlexCore, get("Polyimide"), um(25));
    let b = foil(cover(StackBuilder::new(format!("Flex{copper}"), StackKind::Flex)));
    let b = match copper {
        1 => base(b),
        2 => foil(base(b)),
        _ => return None,
    };
    Some(cover(b).pressed_once())
}

/// OSH Park's flexible two-layer board: 4 mil polyimide, 1 oz copper, clear mask (its service page, read
/// 2026-12-24).
pub fn oshpark_flex2() -> LayerStack {
    let mask = Material::new("ClearMask", Vec::new(), None);
    let cover = |b: StackBuilder| b.cover(SheetKind::Mask, mask.clone(), Nm(15_240));
    let b = signal(cover(StackBuilder::new("OshparkFlex2", StackKind::Flex)), um(35))
        .sheet(SheetKind::FlexCore, get("FeliosF775"), Nm(101_600))
        .tolerance(100);
    cover(signal(b, um(35))).pressed_once()
}

/// A four-layer rigid board around a flexible core `L2-L3`, and the two-layer tail that core becomes outside
/// the rigid part (`2F4R`). The dielectric thicknesses are chosen, not from a fab.
pub fn rigid_flex4() -> (LayerStack, LayerStack) {
    let b = signal(rigid("RigidFlex4"), um(35)).sheet(SheetKind::Prepreg, get("Pp2116"), um(120));
    let b = b
        .copper(CopperWeight(333), CopperUse::Mixed, um(12))
        .sheet(SheetKind::FlexCore, get("Polyimide"), um(25))
        .copper(CopperWeight(333), CopperUse::Mixed, um(12))
        .sheet(SheetKind::Prepreg, get("Pp2116"), um(120));
    let rigid = masked(signal(b, um(35))).laminated(Lamination {
        presses: vec![Span::new(0, 3)],
    });
    let b = StackBuilder::new("RigidFlex4Tail", StackKind::Flex)
        .cover(SheetKind::Coverlay, get("Coverlay"), Nm(27_500))
        .copper(CopperWeight(333), CopperUse::Signal, um(12))
        .sheet(SheetKind::FlexCore, get("Polyimide"), um(25))
        .copper(CopperWeight(333), CopperUse::Signal, um(12))
        .cover(SheetKind::Coverlay, get("Coverlay"), Nm(27_500));
    (rigid, b.pressed_once())
}
