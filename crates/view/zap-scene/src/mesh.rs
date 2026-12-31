use std::borrow::Cow;

use zap_base::num::{Angle, Nm};

use crate::{PickId, SourceId};
use zap_base::color::Rgba;

/// Names a mesh within one scene. A mesh id stands for one fixed content: a producer that changes a mesh
/// gives it a new id, so consumers may cache uploaded meshes by id without comparing vertices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MeshId(pub u64);

/// A triangle mesh in its own coordinates, in millimeters (tessellated part bodies, STEP models). Every three
/// indices form a triangle; winding is not relied on (consumers shade both sides). Meshes compare by the
/// bits of their positions (equal meshes from equal builds; no float `==`).
#[derive(Clone, Debug, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Mesh {
    #[cfg_attr(feature = "serde", serde(with = "packed"))]
    pub positions: Vec<[f32; 3]>,
    #[cfg_attr(feature = "serde", serde(with = "packed"))]
    pub indices: Vec<u32>,
    /// `None`: that is all of it.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub prism: Option<Prism>,
}

/// Says that a mesh is only the lower face of a shape with walls: the upper face and the walls follow from it. The copper
/// of a board of 5,000 parts takes 260 MiB with them and 100 without. [`Mesh::whole`] has them.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Prism {
    /// The height of the upper face, as the bits of an `f32`: meshes compare by bits.
    pub top: u32,
    /// The corners along each edge of the face, one edge after the other, each ended by [`Prism::END`] or [`Prism::OPEN`].
    #[cfg_attr(feature = "serde", serde(with = "packed"))]
    pub edges: Vec<u32>,
}

impl Prism {
    pub const END: u32 = u32::MAX;
    /// Ends corners of which the last has no wall to the first.
    pub const OPEN: u32 = u32::MAX - 1;
}

impl Mesh {
    /// The mesh with every triangle in it.
    pub fn whole(&self) -> Cow<'_, Mesh> {
        let Some(prism) = &self.prism else {
            return Cow::Borrowed(self);
        };
        let up = u32::try_from(self.positions.len()).unwrap_or(u32::MAX);
        let top = f32::from_bits(prism.top);
        let mut positions = Vec::with_capacity(2 * self.positions.len());
        positions.extend_from_slice(&self.positions);
        positions.extend(self.positions.iter().map(|[x, y, _]| [*x, *y, top]));
        let is_end = |i: &u32| matches!(*i, Prism::END | Prism::OPEN);
        let walls = prism.edges.iter().filter(|i| !is_end(i)).count();
        let mut indices = Vec::with_capacity(2 * self.indices.len() + 6 * walls);
        for [a, b, c] in self.indices.as_chunks::<3>().0 {
            // The lower face looks down.
            let upper = [a, c, b].map(|i| i.saturating_add(up));
            indices.extend([*a, *b, *c]);
            indices.extend(upper);
        }
        for ring in prism.edges.split_inclusive(is_end) {
            let (ring, first) = match ring.split_last() {
                Some((&Prism::OPEN, ring)) => (ring, None),
                Some((&Prism::END, ring)) => (ring, ring.first()),
                _ => (ring, ring.first()),
            };
            for (k, a) in ring.iter().enumerate() {
                let Some(b) = ring.get(k + 1).or(first) else {
                    continue;
                };
                let (above_a, above_b) = (a.saturating_add(up), b.saturating_add(up));
                indices.extend([*a, *b, above_b, *a, above_b, above_a]);
            }
        }
        Cow::Owned(Mesh {
            positions,
            indices,
            prism: None,
        })
    }
}

/// The numbers of a mesh on the wire: each entry less the one before it, so that small steps are small numbers
/// (`(d << 1) ^ (d >> 31)` of the 32 bits), then the lowest bytes of all entries, the next ones, and so on; of corners first
/// all of `x`. That as base64. Of the meshes of a board of 5,000 parts zlib leaves 9 MB so, and 27 of the plain bytes.
#[cfg(feature = "serde")]
mod packed {
    use std::fmt;
    use std::marker::PhantomData;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde::de::{Deserializer, Error, Visitor};
    use serde::ser::Serializer;

    /// Entries of `N` words.
    pub(super) trait Entry<const N: usize>: Sized {
        fn words(&self) -> [u32; N];
        fn of(words: [u32; N]) -> Self;
    }

    impl Entry<1> for u32 {
        fn words(&self) -> [u32; 1] {
            [*self]
        }
        fn of([word]: [u32; 1]) -> u32 {
            word
        }
    }

    impl Entry<3> for [f32; 3] {
        fn words(&self) -> [u32; 3] {
            self.map(f32::to_bits)
        }
        fn of(words: [u32; 3]) -> [f32; 3] {
            words.map(f32::from_bits)
        }
    }

    pub(super) fn serialize<const N: usize, T: Entry<N>, S: Serializer>(
        entries: &[T],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut bytes = Vec::with_capacity(entries.len() * N * 4);
        let mut steps = Vec::with_capacity(entries.len());
        for word in 0..N {
            let mut last = 0_u32;
            steps.clear();
            steps.extend(entries.iter().map(|entry| {
                let now = entry.words()[word];
                let step = now.wrapping_sub(std::mem::replace(&mut last, now)).cast_signed();
                ((step << 1) ^ (step >> 31)).cast_unsigned().to_le_bytes()
            }));
            for byte in 0..4 {
                bytes.extend(steps.iter().map(|step| step[byte]));
            }
        }
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub(super) fn deserialize<'de, const N: usize, T: Entry<N>, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<T>, D::Error> {
        struct Text<const N: usize, T>(PhantomData<T>);
        impl<const N: usize, T: Entry<N>> Visitor<'_> for Text<N, T> {
            type Value = Vec<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "base64 of entries of {} bytes", 4 * N)
            }
            fn visit_str<E: Error>(self, text: &str) -> Result<Vec<T>, E> {
                let bytes = STANDARD.decode(text).map_err(E::custom)?;
                if !bytes.len().is_multiple_of(4 * N) {
                    return Err(E::invalid_length(bytes.len(), &self));
                }
                let count = bytes.len() / (4 * N);
                let mut last = [0_u32; N];
                let entry = |i: usize| {
                    for (word, last) in last.iter_mut().enumerate() {
                        let step = [0, 1, 2, 3].map(|byte| bytes[(4 * word + byte) * count + i]);
                        let step = u32::from_le_bytes(step);
                        *last = last.wrapping_add((step >> 1) ^ (step & 1).wrapping_neg());
                    }
                    T::of(last)
                };
                Ok((0..count).map(entry).collect())
            }
        }
        deserializer.deserialize_str(Text::<N, T>(PhantomData))
    }

    #[cfg(test)]
    mod tests {
        use crate::{Mesh, Prism};

        #[test]
        fn a_mesh_comes_back_to_the_bit() {
            let mesh = Mesh {
                positions: vec![[0.1, -0.0, f32::MIN_POSITIVE], [1.0e9, f32::NAN, -3.25]],
                indices: vec![0, 1, u32::MAX],
                prism: Some(Prism {
                    top: 0.25_f32.to_bits(),
                    edges: vec![0, 1, Prism::END],
                }),
            };
            let text = serde_json::to_string(&mesh).unwrap();
            assert_eq!(serde_json::from_str::<Mesh>(&text).unwrap(), mesh);
        }

        #[test]
        fn half_a_corner_is_refused() {
            let text = r#"{"positions":"AAAAAAAAAAA=","indices":""}"#;
            assert!(serde_json::from_str::<Mesh>(text).is_err());
        }
    }
}

impl PartialEq for Mesh {
    fn eq(&self, other: &Mesh) -> bool {
        self.indices == other.indices
            && self.prism == other.prism
            && self.positions.len() == other.positions.len()
            && self
                .positions
                .iter()
                .zip(&other.positions)
                .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits))
    }
}

impl Eq for Mesh {}

/// Places a mesh: rotate about x, then y, then z (axes fixed in the board), then translate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Transform3 {
    pub translation: [Nm; 3],
    pub rotation: [Angle; 3],
}

impl Transform3 {
    pub const IDENTITY: Transform3 = Transform3 {
        translation: [Nm::ZERO; 3],
        rotation: [Angle::ZERO; 3],
    };

    pub const fn translation(x: Nm, y: Nm, z: Nm) -> Transform3 {
        Transform3 {
            translation: [x, y, z],
            rotation: [Angle::ZERO; 3],
        }
    }
}

/// One placed instance of a mesh, as a part body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Body {
    pub mesh: MeshId,
    pub transform: Transform3,
    pub color: Rgba,
    pub visible: bool,
    pub pick: Option<PickId>,
    /// What made the body, as [`crate::Item::source`].
    pub source: Option<SourceId>,
}
