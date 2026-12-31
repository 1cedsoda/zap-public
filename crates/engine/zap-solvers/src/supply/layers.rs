//! The supply of a build as ordered layers (spec section 10.5): what lies on a shelf, what a customer has bought into
//! the account of an assembler, what the assembler and the distributors sell. Every layer has its own snapshot,
//! `supply/<layer>/<date>.json`, and every offer says which layer it is from.
//!
//! A part is looked up from the first layer on. A shelf gives what it has and the rest is looked for further on; of the
//! others the first one that can deliver all that is still needed hides those behind it. Where none can, the first one
//! that has the part at all is taken and the shortage is told.

use std::collections::BTreeMap;
use std::fmt;

use super::lock::{Lock, LockSupply, LockedOffer, LockedPart};
use super::select::Purchase;
use super::snapshot::{Lifecycle, Offer, Snapshot, mpn_matches, same_manufacturer};

#[cfg(test)]
mod tests;

/// The directory of the snapshots in a project.
pub const SUPPLY_DIR: &str = "supply";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayerKind {
    /// Parts on hand: they cost nothing, up to what is there.
    Shelf,
    /// Parts a customer has bought into the account at JLCPCB, at the price paid.
    JlcpcbPrivate,
    /// JLCPCB's public parts library.
    Jlcpcb,
    Distributors,
}

/// What a layer is called in files and messages: `jlcpcb`, `shelf/lab-berlin`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerName {
    pub kind: LayerKind,
    /// The shelf or account; empty for the kinds there is one of.
    pub name: String,
}

impl LayerName {
    pub fn new(kind: LayerKind, name: &str) -> LayerName {
        LayerName {
            kind,
            name: name.to_owned(),
        }
    }

    /// `None` for what is no layer, a name that cannot be a directory included.
    pub fn parse(text: &str) -> Option<LayerName> {
        let (kind, name) = text.split_once('/').unwrap_or((text, ""));
        let (kind, named) = match kind {
            "shelf" => (LayerKind::Shelf, true),
            "jlcpcb_private" => (LayerKind::JlcpcbPrivate, true),
            "jlcpcb" => (LayerKind::Jlcpcb, false),
            "distributors" => (LayerKind::Distributors, false),
            _ => return None,
        };
        let out = LayerName::new(kind, name);
        (named != name.is_empty() && out.is_directory()).then_some(out)
    }

    /// Whether the name can be a directory of the project.
    pub fn is_directory(&self) -> bool {
        !self.name.starts_with('.') && !self.name.contains(['/', '\\', ':'])
    }

    /// Where its snapshots lie in the project.
    pub fn dir(&self) -> String {
        format!("{SUPPLY_DIR}/{self}")
    }
}

impl fmt::Display for LayerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.kind {
            LayerKind::Shelf => "shelf",
            LayerKind::JlcpcbPrivate => "jlcpcb_private",
            LayerKind::Jlcpcb => "jlcpcb",
            LayerKind::Distributors => "distributors",
        })?;
        if !self.name.is_empty() {
            write!(f, "/{}", self.name)?;
        }
        Ok(())
    }
}

/// One layer with its data.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// `None` for the one snapshot of a build without layers.
    pub name: Option<LayerName>,
    /// The distributors whose offers count; empty for all.
    pub only: Vec<String>,
    /// The project-relative file.
    pub file: String,
    pub snapshot: Snapshot,
}

/// Who puts an instance on the board, and the layers its part may come from, the first one first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Draw {
    /// Parts of two providers are bought apart even when they come from one layer.
    pub by: String,
    pub layers: Vec<LayerName>,
}

/// Everything parts can be had from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Supply {
    layers: Vec<Layer>,
}

/// Pieces taken from a layer that has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub layer: String,
    pub quantity: u64,
}

/// What one layer has of an orderable number.
#[derive(Clone, Debug, PartialEq)]
pub enum Tier {
    Stock(Taken),
    Offers(Vec<Offer>),
}

/// A number that can be ordered, with what each layer has of it, in the order they are asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Orderable {
    pub mpn: String,
    pub tiers: Vec<Tier>,
}

impl Orderable {
    /// A number no layer has.
    pub fn unoffered(mpn: &str) -> Orderable {
        Orderable {
            mpn: mpn.to_owned(),
            tiers: Vec::new(),
        }
    }
}
/// Which offer it is, whatever its price has become.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferId {
    pub layer: String,
    pub distributor: String,
    pub sku: String,
}

impl OfferId {
    pub fn is(&self, offer: &Offer) -> bool {
        (&self.layer, &self.distributor, &self.sku) == (&offer.layer, &offer.distributor, &offer.sku)
    }
}

impl From<&LockedOffer> for OfferId {
    fn from(o: &LockedOffer) -> OfferId {
        OfferId {
            layer: o.layer.clone(),
            distributor: o.distributor.clone(),
            sku: o.sku.clone(),
        }
    }
}

impl From<&Offer> for OfferId {
    fn from(o: &Offer) -> OfferId {
        OfferId {
            layer: o.layer.clone(),
            distributor: o.distributor.clone(),
            sku: o.sku.clone(),
        }
    }
}

impl Layer {
    fn label(&self) -> String {
        self.name.as_ref().map(LayerName::to_string).unwrap_or_default()
    }

    fn is(&self, kind: LayerKind) -> bool {
        self.name.as_ref().is_some_and(|n| n.kind == kind)
    }

    /// The offers of a part or, for a family number, of every number it admits.
    fn offers(&self, manufacturer: &str, mpn: &str) -> Vec<&Offer> {
        // What was fetched lies under the number it was asked for; a list of parts somebody has, under its own numbers.
        if self.name.is_none() || self.is(LayerKind::Jlcpcb) {
            return self.snapshot.offers_for(manufacturer, mpn).collect();
        }
        // `DigiKey` is `Digi-Key` in the data of others.
        let plain = |text: &str| {
            let letters = text.chars().filter(|c| c.is_alphanumeric());
            letters.collect::<String>().to_lowercase()
        };
        let only: Vec<String> = self.only.iter().map(|d| plain(d)).collect();
        let fits = |o: &&Offer| {
            mpn_matches(mpn, &o.mpn)
                && (only.is_empty() || only.contains(&plain(&o.distributor)))
                && (o.manufacturer.is_empty() || same_manufacturer(manufacturer, &o.manufacturer))
        };
        self.snapshot.parts.values().flatten().filter(fits).collect()
    }
}

impl Supply {
    /// One snapshot, as a context without `supply` has it.
    pub fn flat(snapshot: Option<(String, Snapshot)>) -> Supply {
        let layer = |(file, snapshot)| Layer {
            name: None,
            only: Vec::new(),
            file,
            snapshot,
        };
        Supply {
            layers: snapshot.map(layer).into_iter().collect(),
        }
    }
    /// Every offer under a part number, those of the first layer first.
    pub fn offers_of(&self, mpn: &str) -> Vec<&Offer> {
        let all = self
            .layers
            .iter()
            .flat_map(|l| l.snapshot.parts.values().flatten());
        all.filter(|o| mpn_matches(mpn, &o.mpn)).collect()
    }
    /// The layers of a context, the first one first.
    pub fn layered(mut layers: Vec<Layer>) -> Supply {
        // The list of an account does not say who made a part; the public library does, under the same number.
        let makers: BTreeMap<(String, String), String> = layers
            .iter()
            .flat_map(|l| l.snapshot.parts.values().flatten())
            .filter(|o| !o.manufacturer.is_empty())
            .map(|o| ((o.distributor.clone(), o.sku.clone()), o.manufacturer.clone()))
            .collect();
        for layer in &mut layers {
            let label = layer.label();
            for offer in layer.snapshot.parts.values_mut().flatten() {
                offer.layer.clone_from(&label);
                let key = (offer.distributor.clone(), offer.sku.clone());
                if offer.manufacturer.is_empty()
                    && !offer.sku.is_empty()
                    && let Some(maker) = makers.get(&key)
                {
                    offer.manufacturer.clone_from(maker);
                }
            }
        }
        Supply { layers }
    }

    /// What a lock was made against, without the snapshots `read` no longer finds.
    pub fn of_lock<E>(
        lock: &Lock,
        mut read: impl FnMut(&str) -> Result<Option<Snapshot>, E>,
    ) -> Result<Supply, E> {
        let mut layers = Vec::new();
        for (name, record) in &lock.layers {
            if let (Some(name), Some(snapshot)) = (LayerName::parse(name), read(&record.snapshot)?) {
                layers.push(Layer {
                    name: Some(name),
                    only: Vec::new(),
                    file: record.snapshot.clone(),
                    snapshot,
                });
            }
        }
        let mut out = Supply::layered(layers);
        if let Some(record) = &lock.supply
            && let Some(snapshot) = read(&record.snapshot)?
        {
            let flat = Supply::flat(Some((record.snapshot.clone(), snapshot)));
            out.layers.extend(flat.layers);
        }
        Ok(out)
    }

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// The snapshot of a layer by its name, which is empty for the one of a build without layers.
    pub fn snapshot(&self, layer: &str) -> Option<&Snapshot> {
        let found = self.layers.iter().find(|l| l.label() == layer);
        found.map(|l| &l.snapshot)
    }

    /// Pieces of a part on hand in a layer.
    pub fn on_hand(&self, layer: &str, manufacturer: &str, mpn: &str) -> u64 {
        let layers = self.layers.iter().filter(|l| l.label() == layer);
        let offers = layers.flat_map(|l| l.offers(manufacturer, mpn));
        offers.map(|o| o.stock).fold(0, u64::saturating_add)
    }

    /// What the distributors say of the life of a part, the worst of it, and who says so; `None` where nobody knows.
    pub fn lifecycle(&self, manufacturer: &str, mpn: &str) -> Option<(Lifecycle, &str)> {
        let offers = self
            .layers
            .iter()
            .flat_map(|l| l.snapshot.parts.values())
            .flatten();
        // A number may lie under that of its family, so every offer is looked at.
        let of = offers.filter(|o| {
            o.lifecycle != Lifecycle::Unknown
                && mpn_matches(mpn, &o.mpn)
                && same_manufacturer(manufacturer, &o.manufacturer)
        });
        let worst = of.max_by_key(|o| o.lifecycle)?;
        Some((worst.lifecycle, &worst.distributor))
    }
    /// Whether offers say which layer they are from.
    pub fn is_layered(&self) -> bool {
        self.layers.iter().any(|l| l.name.is_some())
    }

    /// Whether there is any offer data to choose by.
    pub fn is_known(&self) -> bool {
        !self.layers.is_empty()
    }

    /// The layers that `draw` may use, in its order; without one all of them.
    fn drawn<'s>(&'s self, draw: Option<&'s Draw>) -> Box<dyn Iterator<Item = &'s Layer> + 's> {
        match draw {
            None => Box::new(self.layers.iter()),
            Some(draw) => Box::new(draw.layers.iter().filter_map(|name| {
                let mut layers = self.layers.iter();
                layers.find(|l| l.name.as_ref() == Some(name))
            })),
        }
    }

    /// The numbers under which a part can be had, in number order. `mpn` may be a family number.
    pub fn orderable(&self, draw: Option<&Draw>, manufacturer: &str, mpn: &str) -> Vec<Orderable> {
        let mut out: BTreeMap<String, Orderable> = BTreeMap::new();
        for layer in self.drawn(draw) {
            let mut here: BTreeMap<String, Vec<Offer>> = BTreeMap::new();
            for offer in layer.offers(manufacturer, mpn) {
                let number = offer.mpn.trim().to_ascii_uppercase();
                here.entry(number).or_default().push(offer.clone());
            }
            for (number, offers) in here {
                let Some(first) = offers.first() else { continue };
                let entry = out
                    .entry(number)
                    .or_insert_with(|| Orderable::unoffered(first.mpn.trim()));
                entry.tiers.push(if layer.is(LayerKind::Shelf) {
                    Tier::Stock(Taken {
                        layer: layer.label(),
                        quantity: offers.iter().map(|o| o.stock).fold(0, u64::saturating_add),
                    })
                } else {
                    Tier::Offers(offers)
                });
            }
        }
        out.into_values().collect()
    }

    /// The offer a lock names, as it is now.
    pub fn find(&self, offer: &OfferId) -> Option<&Offer> {
        let mut layers = self.layers.iter().filter(|l| l.label() == offer.layer);
        layers.find_map(|l| l.snapshot.parts.values().flatten().find(|o| offer.is(o)))
    }

    /// What a lock records of the snapshots: of the one without a layer, and by layer.
    pub fn records(&self) -> (Option<LockSupply>, BTreeMap<String, LockSupply>) {
        let mut flat = None;
        let mut layered = BTreeMap::new();
        for layer in &self.layers {
            let record = LockSupply {
                snapshot: layer.file.clone(),
                date: layer.snapshot.date.clone(),
                checksum: layer.snapshot.checksum(),
            };
            match &layer.name {
                Some(name) => {
                    layered.insert(name.to_string(), record);
                }
                None => flat = Some(record),
            }
        }
        (flat, layered)
    }

    /// `fnv1a64:<hex>` of all a selection reads here: the layers in order with their contents.
    pub fn checksum(&self) -> String {
        let mut text = String::new();
        for layer in &self.layers {
            let only = layer.only.join(",");
            text.push_str(&format!(
                "layer {} {only} {}\n",
                layer.label(),
                layer.snapshot.checksum()
            ));
        }
        format!("fnv1a64:{:016x}", zap_base::num::hash::fnv1a64(text.as_bytes()))
    }

    /// The items of a lock that count on pieces of a shelf which those before them use up, with the reason: two merged
    /// branches may both have claimed the last ones. A shelf without a snapshot is not judged.
    pub fn overclaimed<'p>(
        &self,
        items: impl IntoIterator<Item = (&'p str, &'p LockedPart)>,
    ) -> Vec<(String, String)> {
        let mut claimed: BTreeMap<(&str, String, String), u64> = BTreeMap::new();
        let mut out = Vec::new();
        for (item, part) in items {
            for (layer, &pieces) in &part.shelves {
                if self.snapshot(layer).is_none() {
                    continue;
                }
                let there = self.on_hand(layer, &part.manufacturer, &part.mpn);
                let maker = part.manufacturer.to_ascii_lowercase();
                let all = claimed
                    .entry((layer, maker, part.mpn.to_ascii_uppercase()))
                    .or_default();
                *all = all.saturating_add(pieces);
                if *all > there {
                    let mpn = &part.mpn;
                    let why =
                        format!("{layer} has {there} of {mpn}, `{item}` and those before it take {all}");
                    out.push((item.to_owned(), why));
                }
            }
        }
        out
    }

    /// Where the purchases of several providers together want more than a layer has: nobody else could deliver either.
    pub fn overdrawn(&self, purchases: &[Purchase]) -> Vec<String> {
        // By layer and number: what is wanted, by how many, and what is there.
        let mut wanted: BTreeMap<(String, String), (u64, usize, u64)> = BTreeMap::new();
        let mut add = |layer: &str, mpn: &str, quantity: u64, there: u64| {
            let key = (layer.to_owned(), mpn.to_ascii_uppercase());
            let entry = wanted.entry(key).or_insert((0, 0, there));
            entry.0 = entry.0.saturating_add(quantity);
            entry.1 += 1;
        };
        for p in purchases {
            for t in &p.taken {
                let there = self.on_hand(&t.layer, &p.manufacturer, &p.mpn);
                add(&t.layer, &p.mpn, t.quantity, there);
            }
            if let Some(offer) = p.offer.as_ref().filter(|o| !o.layer.is_empty()) {
                add(&offer.layer, &p.mpn, p.ordered, offer.stock);
            }
        }
        wanted
            .into_iter()
            // A single purchase that is too large has said so itself.
            .filter(|(_, (quantity, count, there))| *count > 1 && quantity > there)
            .map(|((layer, mpn), (quantity, _, there))| {
                format!("{layer} has {there} of {mpn}, the stages together take {quantity}")
            })
            .collect()
    }
}

/// How `needed` pieces are had from `tiers`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub taken: Vec<Taken>,
    /// What is left to buy.
    pub buy: u64,
    /// The tier to buy from.
    pub tier: Option<usize>,
}

/// Walks the tiers as the module docs say. A `pinned` offer is bought from again where it still is.
pub fn draw(tiers: &[Tier], needed: u64, pinned: Option<&OfferId>) -> Drawn {
    let has_pinned = |offers: &[Offer]| pinned.is_some_and(|p| offers.iter().any(|o| p.is(o)));
    let pinned_there = tiers
        .iter()
        .any(|t| matches!(t, Tier::Offers(offers) if has_pinned(offers)));
    let mut out = Drawn {
        buy: needed,
        ..Drawn::default()
    };
    for (i, tier) in tiers.iter().enumerate() {
        match tier {
            Tier::Stock(stock) => {
                let quantity = stock.quantity.min(out.buy);
                if quantity > 0 {
                    out.taken.push(Taken {
                        layer: stock.layer.clone(),
                        quantity,
                    });
                    out.buy -= quantity;
                }
                if out.buy == 0 {
                    return out;
                }
            }
            Tier::Offers(offers) if pinned_there => {
                if has_pinned(offers) {
                    out.tier = Some(i);
                    return out;
                }
            }
            Tier::Offers(offers) => {
                let mut priced = offers.iter().filter(|o| o.unit_price(out.buy).is_some());
                if priced.any(|o| o.in_stock(out.buy)) {
                    out.tier = Some(i);
                    return out;
                }
                if out.tier.is_none() && offers.iter().any(|o| o.unit_price(out.buy).is_some()) {
                    out.tier = Some(i);
                }
            }
        }
    }
    out
}
