//! What a board is made from, as keys for caches inside one process: fast, and blind to where a statement stands. A
//! key that outlives the process is a [`Fingerprint`](super::fingerprint::Fingerprint).

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use zap_model::{
    ArtworkSpec, AutoRouteSpec, BoardLayout, BodyGapSpec, BundleSpec, Design, GeneratedSpec, KeepinSpec,
    KeepoutSpec, LayoutConstraint, NodeKind, Path, Placed, Pose, RoomSpec, TrackNode, TrackRelation,
    TrackSpanSpec, TrackSpec, TuneSpec, ZoneSpec,
};

use super::fingerprint::Fingerprint;
use super::footprint::{PACKAGE_PARAM, PADS_PARAM, PartFootprint};
use crate::stack::{BoardStack, Region, Stiffener};

#[cfg(test)]
mod tests;

/// A [`Hasher`] of 128 bits: two lanes of folded multiplications, a word at a time.
#[derive(Clone, Copy, Debug)]
pub struct ContentHasher {
    lanes: [u64; 2],
}

const FACTORS: [u64; 2] = [0x9e37_79b9_7f4a_7c15, 0xc2b2_ae3d_27d4_eb4f];

impl Default for ContentHasher {
    fn default() -> ContentHasher {
        ContentHasher {
            lanes: [0x243f_6a88_85a3_08d3, 0x1319_8a2e_0370_7344],
        }
    }
}

fn fold(a: u64, b: u64) -> u64 {
    let product = u128::from(a) * u128::from(b);
    // Both halves, each cut to a word.
    (product as u64) ^ ((product >> 64) as u64)
}

impl ContentHasher {
    pub fn key(&self) -> u128 {
        let [a, b] = self.lanes;
        (u128::from(fold(a, FACTORS[1])) << 64) | u128::from(fold(b, FACTORS[0]))
    }

    /// The `Debug` text of `value` without its spans ([`Fingerprint::debug`]).
    pub fn debug(&mut self, value: &dyn Debug) {
        self.write_u128(Fingerprint::new().debug(value).finish());
    }
}

impl Hasher for ContentHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.write_u64(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut word = [0; 8];
            word[..rest.len()].copy_from_slice(rest);
            // At most seven bytes are left: the last one tells padding from zeros that were written.
            word[7] = rest.len() as u8;
            self.write_u64(u64::from_le_bytes(word));
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(u64::from(n));
    }
    fn write_u16(&mut self, n: u16) {
        self.write_u64(u64::from(n));
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }
    fn write_u64(&mut self, n: u64) {
        let [a, b] = self.lanes;
        // The word is added again after the product, so a factor of zero forgets nothing.
        self.lanes = [
            fold(a ^ n, FACTORS[0]).wrapping_add(n),
            fold(b.rotate_left(29) ^ n, FACTORS[1]).wrapping_add(n.rotate_left(32)),
        ];
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn finish(&self) -> u64 {
        let key = self.key();
        (key as u64) ^ ((key >> 64) as u64)
    }
}

/// The key of a hashable value, its spans included.
pub fn key_of<T: Hash + ?Sized>(value: &T) -> u128 {
    let mut h = ContentHasher::default();
    value.hash(&mut h);
    h.key()
}

/// What a value says, without where it says so.
pub trait Content {
    fn content(&self, h: &mut ContentHasher);
}

/// The key of what a value says.
pub fn content_key<T: Content + ?Sized>(value: &T) -> u128 {
    let mut h = ContentHasher::default();
    value.content(&mut h);
    h.key()
}

impl<T: Content> Content for [T] {
    fn content(&self, h: &mut ContentHasher) {
        h.write_usize(self.len());
        self.iter().for_each(|v| v.content(h));
    }
}

impl<T: Content> Content for Arc<T> {
    fn content(&self, h: &mut ContentHasher) {
        T::content(self, h);
    }
}
impl<T: Content> Content for BTreeMap<Path, T> {
    fn content(&self, h: &mut ContentHasher) {
        h.write_usize(self.len());
        for (path, value) in self {
            path.hash(h);
            value.content(h);
        }
    }
}

// Every field is named, so a new one has to be thought of here.

impl Content for Placed {
    fn content(&self, h: &mut ContentHasher) {
        let Placed {
            position,
            rotation,
            mirror,
            bottom,
            locked,
            span: _,
        } = self;
        (position, rotation, mirror, bottom, locked).hash(h);
    }
}

impl Content for Pose {
    fn content(&self, h: &mut ContentHasher) {
        let Pose {
            rotation,
            bottom,
            locked,
            span: _,
        } = self;
        (rotation, bottom, locked).hash(h);
    }
}

impl Content for LayoutConstraint {
    fn content(&self, h: &mut ContentHasher) {
        let LayoutConstraint { rule, span: _, scope } = self;
        (rule, scope).hash(h);
    }
}

impl Content for TrackRelation {
    fn content(&self, h: &mut ContentHasher) {
        let TrackRelation {
            rule,
            between,
            within,
            span: _,
            scope,
        } = self;
        (rule, between, within, scope).hash(h);
    }
}

impl Content for TrackNode {
    fn content(&self, h: &mut ContentHasher) {
        let TrackNode {
            name,
            pos,
            grid,
            angle,
            width,
            via,
            via_size,
            via_style,
            span: _,
        } = self;
        (name, pos, grid, angle, width, via, via_size, via_style).hash(h);
    }
}

impl Content for TrackSpanSpec {
    fn content(&self, h: &mut ContentHasher) {
        let TrackSpanSpec { mode, width, span: _ } = self;
        (mode, width).hash(h);
    }
}

impl Content for TrackSpec {
    fn content(&self, h: &mut ContentHasher) {
        let TrackSpec {
            path,
            instance,
            net,
            nodes,
            spans,
            width,
            profile,
            clearance,
            layer,
            cut,
            span: _,
        } = self;
        (path, instance, net, width, profile, clearance, layer, cut).hash(h);
        nodes.content(h);
        spans.content(h);
    }
}

impl Content for BundleSpec {
    fn content(&self, h: &mut ContentHasher) {
        let BundleSpec {
            path,
            members,
            spacing,
            skew,
            span: _,
        } = self;
        (path, members, spacing, skew).hash(h);
    }
}

impl Content for AutoRouteSpec {
    fn content(&self, h: &mut ContentHasher) {
        let AutoRouteSpec {
            net,
            width,
            clearance,
            layers,
            vias,
            profile,
            span: _,
        } = self;
        (net, width, clearance, layers, vias).hash(h);
        h.debug(profile);
    }
}

impl Content for KeepoutSpec {
    fn content(&self, h: &mut ContentHasher) {
        let KeepoutSpec {
            instance,
            shape,
            layers,
            copper,
            vias,
            parts,
            span: _,
        } = self;
        (instance, shape, layers, copper, vias, parts).hash(h);
    }
}

impl Content for ZoneSpec {
    fn content(&self, h: &mut ContentHasher) {
        let ZoneSpec {
            net,
            instance,
            layer,
            shape,
            clearance,
            connect,
            priority,
            keep_islands,
            keepouts,
            span: _,
        } = self;
        (
            net,
            instance,
            layer,
            shape,
            clearance,
            connect,
            priority,
            keep_islands,
        )
            .hash(h);
        keepouts.content(h);
    }
}

impl Content for KeepinSpec {
    fn content(&self, h: &mut ContentHasher) {
        let KeepinSpec {
            instance,
            shape,
            height,
            span: _,
        } = self;
        (instance, shape, height).hash(h);
    }
}

impl Content for BodyGapSpec {
    fn content(&self, h: &mut ContentHasher) {
        let BodyGapSpec {
            a,
            b,
            min,
            board,
            span: _,
        } = self;
        (a, b, min, board).hash(h);
    }
}
impl Content for TuneSpec {
    fn content(&self, h: &mut ContentHasher) {
        let TuneSpec {
            tracks,
            to,
            tolerance,
            skew,
            shape,
            amplitude,
            spacing,
            side,
            between,
            span: _,
        } = self;
        (tracks, to, tolerance, skew, shape).hash(h);
        (amplitude, spacing, side, between).hash(h);
    }
}
impl Content for GeneratedSpec {
    fn content(&self, h: &mut ContentHasher) {
        let GeneratedSpec {
            instance,
            makes,
            span: _,
        } = self;
        (instance, makes).hash(h);
    }
}
impl Content for RoomSpec {
    fn content(&self, h: &mut ContentHasher) {
        let RoomSpec {
            subject,
            instance,
            shape,
            span: _,
        } = self;
        (subject, instance, shape).hash(h);
    }
}

impl Content for ArtworkSpec {
    fn content(&self, h: &mut ContentHasher) {
        let ArtworkSpec {
            instance,
            layer,
            net,
            contours,
            span: _,
        } = self;
        (instance, layer, net, contours).hash(h);
    }
}

impl Content for BoardLayout {
    fn content(&self, h: &mut ContentHasher) {
        let BoardLayout {
            constraints,
            implied,
            poses,
            outline,
            tracks,
            bundles,
            zones,
            autoroutes,
            artwork,
            keepouts,
            rooms,
            keepins,
            body_gaps,
            break_lines,
            tunes,
            generated,
            track_relations,
            apart,
        } = self;
        constraints.content(h);
        h.write_usize(implied.len());
        for (constraint, purpose) in implied {
            constraint.content(h);
            purpose.hash(h);
        }
        poses.content(h);
        outline.as_ref().map(|(spec, _)| spec).hash(h);
        tracks.content(h);
        bundles.content(h);
        zones.content(h);
        autoroutes.content(h);
        artwork.content(h);
        keepouts.content(h);
        rooms.content(h);
        keepins.content(h);
        body_gaps.content(h);
        h.write_usize(break_lines.len());
        for line in break_lines {
            (line.from, line.to, line.by).hash(h);
        }
        tunes.content(h);
        generated.content(h);
        track_relations.content(h);
        apart.hash(h);
    }
}

/// Hashed field by field: a stackup is large, and its `Debug` text slow.
impl Content for BoardStack {
    fn content(&self, h: &mut ContentHasher) {
        let BoardStack {
            regions,
            bends,
            states,
        } = self;
        regions.content(h);
        (bends, states).hash(h);
    }
}

impl Content for Region {
    fn content(&self, h: &mut ContentHasher) {
        let Region {
            name,
            stack,
            area,
            layers,
            stiffeners,
        } = self;
        (name, stack, area, layers, stiffeners.len()).hash(h);
        for stiffener in stiffeners {
            let Stiffener {
                side,
                area,
                material,
                thickness,
            } = stiffener;
            (side, area, material, thickness).hash(h);
        }
    }
}
impl Content for PartFootprint {
    fn content(&self, h: &mut ContentHasher) {
        let PartFootprint {
            footprint,
            pins,
            joined,
            placeholder,
            diagnostics,
        } = self;
        (footprint, pins, joined, placeholder, diagnostics.len()).hash(h);
        for found in diagnostics {
            h.debug(found);
        }
    }
}

/// What the board pipeline reads from a design: the part instances with the parameters that choose their footprint, the
/// pins, the nets and the `current` of their members. A stage that starts to read more has to add it here, or a cache
/// keeps a stale board.
impl Content for Design {
    fn content(&self, h: &mut ContentHasher) {
        h.write_usize(self.instances().len());
        for (path, instance) in self.instances() {
            (path, &instance.def, self.is_on_board(path)).hash(h);
            for name in [PACKAGE_PARAM, PADS_PARAM] {
                match instance.params.get(name) {
                    Some(value) => h.debug(value),
                    None => h.write_u8(0),
                }
            }
        }
        let pins = self.nodes().iter().filter(|(_, node)| node.kind == NodeKind::Pin);
        for (path, node) in pins {
            (path, &node.scope).hash(h);
        }
        let netlist = self.netlist();
        h.write_usize(netlist.nets().len());
        for net in netlist.nets() {
            (&net.name, &net.members, &net.pins).hash(h);
        }
        for (path, field) in self.fields() {
            let current =
                matches!(path.segments().last(), Some(zap_model::Segment::Name(n)) if *n == *"current");
            if current {
                path.hash(h);
                h.debug(&field.value());
            }
        }
    }
}
