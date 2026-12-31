//! The forms of an order as data: the names of fabs and solvers in the UI's language, and the packages in an answer to
//! `query.parts` with what there is of each.

use gpui::SharedString;
use zap_protocol::Query;
use zap_protocol::order::{Fab, Solvable, SolvedChange};
use zap_protocol::parts::{PartHit, PartOffer, PartsAnswer};

/// How many real parts are looked through for their packages.
const PARTS: i64 = 400;

/// The fab profile `name` as people call it.
pub fn fab(name: &str) -> SharedString {
    match Fab::find(name) {
        None => name.to_owned().into(),
        Some(fab) if fab.kind.is_empty() => {
            t!("order-fab-plain", by = fab.by, layers = u32::from(fab.layers))
        }
        Some(fab) => t!(
            "order-fab-kind",
            by = fab.by,
            kind = fab.kind,
            layers = u32::from(fab.layers)
        ),
    }
}

/// The numbers of boards in `text`: `5`, or `5 | 50`. None at all is no order.
pub fn quantity(text: &str) -> Option<Vec<u64>> {
    let numbers = text
        .split(['|', ','])
        .map(|n| n.trim().parse().ok().filter(|n| *n > 0));
    numbers.collect()
}

pub fn solvable(of: Solvable) -> SharedString {
    match of {
        Solvable::Board => t!("solve-board"),
        Solvable::Parts => t!("solve-parts"),
        Solvable::Sheets => t!("solve-sheets"),
    }
}

/// What the solver of this name does.
pub fn solver(name: &str) -> SharedString {
    match name {
        "place" => t!("solve-place"),
        "route" => t!("solve-route"),
        "designators" => t!("solve-designators"),
        "panel" => t!("solve-panel"),
        "select" => t!("solve-parts"),
        "arrange" => t!("solve-sheets"),
        other => other.to_owned().into(),
    }
}

/// `r1: 2, 3 mm → 4, 3 mm`.
pub fn change(change: &SolvedChange) -> SharedString {
    let SolvedChange { item, before, after } = change;
    let text = match (before.as_str(), after.as_str()) {
        ("", "") => item.clone(),
        ("", after) => format!("{item}: {after}"),
        (before, "") => format!("{item}: {before} → –"),
        (before, after) => format!("{item}: {before} → {after}"),
    };
    text.into()
}

/// Asks for the parts that the instance `path` can be, whatever their package.
pub fn packages_of(path: &str) -> Query {
    parts(Some(path.to_owned()), None)
}

/// The same for one that is only written down (`Capacitor(value: 1uF ± 10%)`).
pub fn packages_like(part: &str) -> Query {
    parts(None, Some(part.to_owned()))
}

fn parts(fits: Option<String>, like: Option<String>) -> Query {
    Query::Parts {
        words: None,
        any_package: fits.is_some().then_some(true),
        fits,
        like,
        what: None,
        source: None,
        available: None,
        package: None,
        pins: None,
        in_stock: None,
        price: None,
        quantity: None,
        limit: Some(PARTS),
    }
}

/// The nearest values that are made, where nobody makes the one that is asked for.
pub fn values(found: &PartsAnswer) -> impl Iterator<Item = &String> {
    let ways = found.asked.iter().flat_map(|asked| &asked.instead);
    ways.filter(|way| way.what == "value")
        .flat_map(|way| &way.instead)
}
/// A package and the part in it that is best to have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageChoice {
    /// As a source writes it (`ChipCap(I0603)`).
    pub package: String,
    /// What the part is besides (`value 1uF ± 10%, dielectric X7R`).
    pub about: String,
    pub offer: Option<PartOffer>,
}

/// The packages of the parts in `found`, those that are in stock first, else as the answer has them.
pub fn packages(found: &PartsAnswer) -> Vec<PackageChoice> {
    let mut out: Vec<PackageChoice> = Vec::new();
    for hit in &found.hits {
        let Some(package) = hit.arguments.get("package") else {
            continue;
        };
        let offer = hit.offers.iter().find(|o| o.stock > 0);
        let choice = || PackageChoice {
            package: package.clone(),
            about: about(hit),
            offer: offer.cloned(),
        };
        match out.iter_mut().find(|c| c.package == *package) {
            // The answer has the best part first; one that can be had beats it.
            Some(there) if there.offer.is_none() && offer.is_some() => *there = choice(),
            Some(_) => {}
            None => out.push(choice()),
        }
    }
    out.sort_by_key(|c| c.offer.is_none());
    out
}

fn about(hit: &PartHit) -> String {
    let of = |name: &str| hit.arguments.get(name).cloned();
    let facts = ["value", "dielectric", "v_rated"].map(of);
    facts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// `0603`, for `ChipCap(I0603)`; another package as it is written.
pub fn size(package: &str) -> &str {
    let inside = package
        .split_once("(I")
        .and_then(|(_, rest)| rest.strip_suffix(')'));
    let digits = |s: &&str| s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit());
    inside.filter(digits).unwrap_or(package)
}

pub fn package_line(choice: &PackageChoice) -> SharedString {
    let size = size(&choice.package);
    match &choice.offer {
        Some(offer) => {
            let price = offer.price.as_ref();
            let price = price.map_or_else(String::new, |p| format!("{p} {}", offer.currency));
            t!(
                "choose-offer",
                size = size,
                about = choice.about,
                sku = format!("{} {}", offer.distributor, offer.sku),
                stock = offer.stock,
                price = price
            )
        }
        None => t!("choose-no-offer", size = size, about = choice.about),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_of_boards_is_one_or_several() {
        assert_eq!(quantity("5"), Some(vec![5]));
        assert_eq!(quantity("5 | 50"), Some(vec![5, 50]));
        assert_eq!(quantity("0"), None);
        assert_eq!(quantity("many"), None);
        assert_eq!(quantity(""), None);
    }

    #[test]
    fn a_chip_is_named_by_its_size() {
        assert_eq!(size("ChipCap(I0603)"), "0603");
        assert_eq!(size("Sot23(5)"), "Sot23(5)");
    }
}
