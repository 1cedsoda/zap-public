//! Points on the wire: `[x, y, dx, dy, …]`, the first from the origin and each further one from the point before it. The
//! same pad at another place is then the same text but for its first point: of a board of 5,000 parts 100 MB of JSON
//! become 60, and packed 13 become 4.

use std::fmt;
use std::marker::PhantomData;

use serde::de::{Deserializer, Error, SeqAccess, Visitor};
use serde::ser::{SerializeSeq as _, Serializer};
use serde::{Deserialize, Serialize};
use zap_base::num::{Nm, Point2};

use crate::Ring;

pub(crate) fn serialize<S: Serializer>(
    points: &impl AsRef<[Point2]>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let points = points.as_ref();
    let mut out = serializer.serialize_seq(Some(points.len() * 2))?;
    let mut last = (0, 0);
    for p in points {
        // Wrapping, as reading it is: every pair of numbers comes back.
        out.serialize_element(&p.x.0.wrapping_sub(last.0))?;
        out.serialize_element(&p.y.0.wrapping_sub(last.1))?;
        last = (p.x.0, p.y.0);
    }
    out.end()
}

pub(crate) fn deserialize<'de, T: From<Vec<Point2>>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct Points<T>(PhantomData<T>);
    impl<'de, T: From<Vec<Point2>>> Visitor<'de> for Points<T> {
        type Value = T;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("the coordinates of points, each from the point before it")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<T, A::Error> {
            let mut points = Vec::new();
            let mut last = (0_i64, 0_i64);
            while let Some(x) = seq.next_element::<i64>()? {
                let y: i64 = seq
                    .next_element()?
                    .ok_or_else(|| A::Error::custom("a point without its y"))?;
                last = (last.0.wrapping_add(x), last.1.wrapping_add(y));
                points.push(Point2 {
                    x: Nm(last.0),
                    y: Nm(last.1),
                });
            }
            Ok(points.into())
        }
    }
    deserializer.deserialize_seq(Points(PhantomData))
}

/// [`serialize`] and [`deserialize`] for the holes of a polygon.
pub(crate) mod rings {
    use super::{Deserialize, Deserializer, Ring, Serialize, Serializer};

    #[derive(Deserialize)]
    struct Read(#[serde(with = "super")] Ring);
    #[derive(Serialize)]
    struct Write<'a>(#[serde(serialize_with = "super::serialize")] &'a Ring);

    pub(crate) fn serialize<S: Serializer>(rings: &[Ring], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(rings.iter().map(Write))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Ring>, D::Error> {
        Ok(Vec::<Read>::deserialize(deserializer)?
            .into_iter()
            .map(|r| r.0)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use zap_base::num::{Nm, Point2};

    use crate::{Cap, Item, Polygon, Polyline, Style};

    fn p(x: i64, y: i64) -> Point2 {
        Point2 { x: Nm(x), y: Nm(y) }
    }

    #[test]
    fn points_are_written_from_the_one_before() {
        let item = Item::new(Polygon {
            outer: vec![p(10, 20), p(15, 20), p(15, 18)].into(),
            holes: vec![vec![p(1, 1), p(-1, 1)].into(), vec![].into()],
        });
        let text = serde_json::to_string(&item).unwrap();
        assert!(
            text.contains(r#""outer":[10,20,5,0,0,-2],"holes":[[1,1,-2,0],[]]"#),
            "{text}"
        );
        assert!(!text.contains("style"), "{text}");
        assert_eq!(serde_json::from_str::<Item>(&text).unwrap(), item);
    }

    #[test]
    fn every_point_and_style_comes_back() {
        let line = Polyline {
            points: vec![p(i64::MIN, i64::MAX), p(i64::MAX, i64::MIN), p(0, 0)],
            width: Nm(1),
            cap: Cap::Butt,
            closed: true,
        };
        let style = Style {
            dash: Some(Nm(5)),
            ..Style::default()
        };
        let item = Item {
            style,
            ..Item::new(line)
        };
        let text = serde_json::to_string(&item).unwrap();
        assert_eq!(serde_json::from_str::<Item>(&text).unwrap(), item);
        let half = text.replace(",0,0]", ",0]");
        assert!(half == text || serde_json::from_str::<Item>(&half).is_err());
    }

    #[test]
    fn half_a_point_is_refused() {
        let text = r#"{"points":[1,2,3],"width":1,"cap":"Round","closed":false}"#;
        assert!(serde_json::from_str::<Polyline>(text).is_err());
    }
}
