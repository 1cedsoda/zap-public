//! What a `check` sees of the current through the constructed board (spec section 12.8): the functions of `std::check`
//! that ask for the drop to each load and for the current in tracks, necks and vias.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::Nm;
use zap_base::units::Dim;
use zap_geom::board::current::{Conductor, Cooling};
use zap_geom::board::current::{
    ConductorKind, NetDrop, NetFlow, barrel_section, capacity, vias_for, width_for,
};
use zap_geom::board::measure::Spot;
use zap_geom::poly::Rect;

use super::super::super::program::{DefId, Space};
use super::super::select::Element;
use super::super::value::Value;
use super::Eval;
use super::board::Board;
use super::finished::plain_struct;
use super::signal::nearest;

/// Currents are told to a milliampere, voltages to ten microvolts, temperatures to a tenth of a kelvin.
const PER_AMPERE: i64 = 1_000;
const PER_VOLT: i64 = 100_000;
const PER_KELVIN: i64 = 10;

/// What is known of the direct current through a net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rail {
    /// By position in the nets of the design.
    pub net: usize,
    /// The most that it carries; `None` where nobody says.
    pub total_ua: Option<i64>,
    /// Without a case where nothing is known.
    pub flow: NetFlow,
    /// It takes back what the supplies give.
    pub is_return: bool,
    /// The pins that leave the current unknown.
    pub unstated: Vec<(Element, zap_model::Path)>,
    /// The pins the cases of `flow` name.
    pub pins: BTreeMap<zap_model::Path, Element>,
}

/// What the design says about its currents.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stated {
    /// In the order of the nets.
    pub rails: Vec<Rail>,
    /// How much warmer copper may get, in millikelvin.
    pub rise_mk: i64,
}

const NAMES: [&str; 3] = ["drops", "warm_copper", "silent_supplies"];

pub(super) fn is_about_currents(name: &str) -> bool {
    NAMES.contains(&name)
}

impl<'w> Eval<'_, 'w> {
    pub(super) fn ask_currents(
        &mut self,
        def: DefId,
        args: &[(Arc<str>, Value)],
        board: &Board<'w>,
    ) -> Option<Value> {
        let stated = &board.stated().currents;
        if self.w.name(def) == "silent_supplies" {
            return self.silent_supplies(def, stated);
        }
        // Of pins of parts alone, if only such are asked for.
        let mut only = None;
        let of: Vec<usize> = match args.first().map(|(_, v)| v.plain()) {
            None | Some(Value::None) => stated.rails.iter().map(|r| r.net).collect(),
            Some(value) => {
                let value = value.clone();
                let elements = self.elements_of(&value);
                let finished = self.finished.as_ref()?;
                let selection = finished.selection();
                if elements.iter().all(|e| self.is_pin_of_a_part(*e)) {
                    only = Some(elements.clone());
                }
                elements.into_iter().filter_map(|e| selection.net(e)).collect()
            }
        };
        let mut out = Vec::new();
        for rail in stated
            .rails
            .iter()
            .filter(|r| of.contains(&r.net) && !r.flow.cases.is_empty())
        {
            let found = board.port().flow(&rail.flow);
            if self.w.name(def) == "drops" {
                self.drops(def, board, rail, &found, only.as_deref(), &mut out)?;
            } else {
                self.conductors(def, board, stated.rise_mk, rail, &found, &mut out)?;
            }
        }
        Some(Value::List(out.into()))
    }

    fn silent_supplies(&mut self, def: DefId, stated: &Stated) -> Option<Value> {
        let of = self.w.beside(def, Space::Value, "SilentSupply")?;
        let mut out = Vec::new();
        for rail in stated.rails.iter().filter(|r| !r.unstated.is_empty()) {
            let pins: Vec<Value> = rail.unstated.iter().map(|(p, _)| self.guest(*p)).collect();
            let fields = vec![
                ("net".into(), self.guest(Element::Net(rail.net))),
                ("pins".into(), Value::List(pins.into())),
            ];
            out.push(plain_struct(of, fields));
        }
        Some(Value::List(out.into()))
    }

    fn spot_of(&mut self, def: DefId, board: &Board<'w>, at: Rect, conductor: Option<&Conductor>) -> Value {
        let mut spot = Spot::nowhere(Some(at));
        let mut layer = None;
        if let Some(c) = conductor {
            spot.items = vec![c.item.clone()];
            spot.layer = (c.kind != ConductorKind::Via).then_some(c.layer);
            layer = spot.layer.and_then(|l| self.layer(board, l));
        }
        self.place(def, Some(at), layer, spot)
    }

    fn drops(
        &mut self,
        def: DefId,
        board: &Board<'w>,
        rail: &Rail,
        found: &NetDrop,
        only: Option<&[Element]>,
        out: &mut Vec<Value>,
    ) -> Option<()> {
        let of = self.w.beside(def, Space::Value, "Drop")?;
        for pin in &found.pins {
            let known = rail.pins.get(&pin.pin).copied();
            let Some(element) = known.filter(|e| only.is_none_or(|o| o.contains(e))) else {
                continue;
            };
            let volts = pin.nv.unwrap_or(0) as f64 * 1e-9;
            let fields = vec![
                ("net".into(), self.guest(Element::Net(rail.net))),
                ("pin".into(), self.guest(element)),
                (
                    "current".into(),
                    self.dimmed(nearest(pin.ua as f64 * 1e-6, PER_AMPERE), Dim::CURRENT),
                ),
                ("drop".into(), self.dimmed(nearest(volts, PER_VOLT), Dim::VOLTAGE)),
                ("known".into(), Value::Bool(found.solved && pin.nv.is_some())),
                ("place".into(), self.spot_of(def, board, pin.at, None)),
            ];
            out.push(plain_struct(of, fields));
        }
        Some(())
    }

    fn conductors(
        &mut self,
        def: DefId,
        board: &Board<'w>,
        rise_mk: i64,
        rail: &Rail,
        found: &NetDrop,
        out: &mut Vec<Value>,
    ) -> Option<()> {
        let of = self.w.beside(def, Space::Value, "WarmCopper")?;
        // The warmest come first.
        let warm = found.conductors.iter().take_while(|c| c.rise_mk > rise_mk);
        let mut kinds: BTreeMap<ConductorKind, (&Conductor, i64)> = BTreeMap::new();
        for c in warm {
            kinds.entry(c.kind).or_insert((c, 0)).1 += 1;
        }
        for (c, count) in kinds.into_values() {
            let kelvin = rise_mk as f64 * 1e-3;
            let amperes = c.ua as f64 * 1e-6;
            let (limit, width, vias) = if c.kind == ConductorKind::Via {
                let most = capacity(barrel_section(c.width), kelvin, Cooling::Inside);
                (most, c.width, vias_for(amperes, c.width, kelvin))
            } else {
                let thick = amperes / (c.density.max(1) as f64 * 1e3) / (c.width.0.max(1) as f64 * 1e-9);
                let inside = board.is_inside(c.layer);
                let cooling = if inside { Cooling::Inside } else { Cooling::Outside };
                let most = capacity(thick * c.width.0 as f64 * 1e-9, kelvin, cooling);
                let thick = Nm(zap_base::num::round::round_f64_to_i64(thick * 1e9).unwrap_or(1));
                (most, width_for(amperes, thick, kelvin, cooling), 0)
            };
            let kind = match c.kind {
                ConductorKind::Track => "track",
                ConductorKind::Neck => "neck",
                ConductorKind::Via => "via",
            };
            let fields = vec![
                ("net".into(), self.guest(Element::Net(rail.net))),
                ("kind".into(), self.enum_value(def, "ConductorKind", kind)?),
                ("item".into(), self.item(def, board, &c.item)),
                (
                    "current".into(),
                    self.dimmed(nearest(amperes, PER_AMPERE), Dim::CURRENT),
                ),
                (
                    "limit".into(),
                    self.dimmed(nearest(limit, PER_AMPERE), Dim::CURRENT),
                ),
                (
                    "rise".into(),
                    self.dimmed(nearest(c.rise_mk as f64 * 1e-3, PER_KELVIN), Dim::TEMPERATURE),
                ),
                (
                    "allowed".into(),
                    self.dimmed(nearest(kelvin, PER_KELVIN), Dim::TEMPERATURE),
                ),
                ("width".into(), self.length(tenth(c.width))),
                ("needed".into(), self.length(width)),
                ("vias".into(), Value::Int(i64::try_from(vias).unwrap_or(i64::MAX))),
                ("count".into(), Value::Int(count)),
                ("place".into(), self.spot_of(def, board, c.at, Some(c))),
            ];
            out.push(plain_struct(of, fields));
        }
        Some(())
    }

    fn is_pin_of_a_part(&self, element: Element) -> bool {
        let Element::Port(at, _) = element else {
            return false;
        };
        let instances = self.finished.as_ref().map(|f| &f.design().instances);
        let of = instances.and_then(|all| all.get(at));
        of.is_some_and(|i| self.w.is_component(i.fragment.module))
    }
}

/// Widths of areas are known to a pixel of their raster, so they are told to ten micrometres.
fn tenth(width: Nm) -> Nm {
    Nm((width.0 + 5_000) / 10_000 * 10_000)
}
