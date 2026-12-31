use zap_base::num::Nm;
use zap_model::{ZONE_THERMAL, ZoneConnect};

use super::*;
use crate::board::content::key_of;
use crate::board::zones::{TOLERANCE, ZONE_MIN_WIDTH};
use crate::poly::stroke_track;

const MM: i64 = 1_000_000;
const SIZE: i64 = 60 * MM;

/// A sequence of numbers that looks random and is the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        i64::try_from(self.0 % u64::try_from(n).unwrap()).unwrap()
    }

    fn point(&mut self) -> Point2 {
        Point2::new(Nm(self.below(SIZE)), Nm(self.below(SIZE)))
    }

    /// A pad, a via or a track of a few pieces in any direction, on the net of the zone or another.
    fn element(&mut self) -> (u128, Arc<Element>) {
        let at = self.point();
        let beside = |n: &mut Numbers, p: Point2, by: i64| {
            Point2::new(Nm(p.x.0 + n.below(2 * by) - by), Nm(p.y.0 + n.below(2 * by) - by))
        };
        let pad = self.below(3) == 0;
        let (shape, anchors) = match (pad, self.below(4)) {
            (true, _) => {
                let (w, h) = (300_000 + self.below(900_000), 300_000 + self.below(900_000));
                let corner = |x: i64, y: i64| Point2::new(Nm(at.x.0 + x), Nm(at.y.0 + y));
                (Shape::rect(corner(-w, -h), corner(w, h)).unwrap(), vec![at])
            }
            (false, 0) => (Shape::circle(at, Nm(300_000), TOLERANCE).unwrap(), vec![at]),
            _ => {
                let mut way = vec![at];
                for _ in 0..1 + self.below(4) {
                    way.push(beside(self, *way.last().unwrap(), 3 * MM));
                }
                (stroke_track(&way, Nm(200_000), TOLERANCE).unwrap(), way)
            }
        };
        let net = ["gnd", "a", "b"][usize::try_from(self.below(3)).unwrap()].to_owned();
        let element = Element {
            name: None,
            net: Some(net),
            layers: [0].into(),
            area: crate::board::near::area_of_shape(&shape),
            shape: Arc::new(shape),
            anchors,
            pad,
        };
        let key = key_of(&(&element.net, &element.shape, &element.anchors, element.pad));
        (key, Arc::new(element))
    }
}

fn raw(zone: &Zone<'_>, elements: &[(u128, Arc<Element>)]) -> Shape {
    let elements: Vec<Arc<Element>> = elements.iter().map(|(_, e)| Arc::clone(e)).collect();
    zone.raw(&elements, false).unwrap().shape
}

/// Copper is moved, added and taken away again and again, each time from what the edit before left.
#[test]
fn a_zone_poured_around_a_change_is_the_zone_poured_as_a_whole() {
    let outline = Shape::rect(Point2::new(Nm(0), Nm(0)), Point2::new(Nm(SIZE), Nm(SIZE))).unwrap();
    for (seed, connect, density) in [
        (1, ZONE_THERMAL, 100),
        (2, ZONE_THERMAL, 250),
        (3, ZoneConnect::Solid, 180),
    ] {
        let zone = Zone {
            net: "gnd",
            clearance: Nm(200_000),
            min_width: ZONE_MIN_WIDTH,
            connect: &connect,
            shape: &outline,
            outline: &outline,
            poured: Vec::new(),
        };
        let mut numbers = Numbers(seed);
        let mut elements: Vec<_> = (0..density).map(|_| numbers.element()).collect();
        let mut last = Last {
            raw: raw(&zone, &elements),
            elements: elements.clone(),
        };
        let mut around = 0;
        const EDITS: usize = 12;
        for edit in 0..EDITS {
            for _ in 0..1 + numbers.below(3) {
                let at = usize::try_from(numbers.below(i64::try_from(elements.len()).unwrap())).unwrap();
                match numbers.below(3) {
                    0 => elements.push(numbers.element()),
                    1 => elements[at] = numbers.element(),
                    _ => {
                        elements.remove(at);
                    }
                }
            }
            let whole = raw(&zone, &elements);
            if let Some((shape, _)) = refill(&zone, &last, &elements) {
                assert!(shape == whole, "edit {edit} of the zone {seed}");
                around += 1;
            }
            last = Last {
                raw: whole,
                elements: elements.clone(),
            };
        }
        assert!(around * 2 > EDITS, "only {around} of {EDITS} with {density}");
    }
}
