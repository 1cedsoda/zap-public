use crate::theme::{Appearance, Rgba};

/// Colours of board layers (KiCad-like conventions so imported designs look familiar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerColors {
    pub copper_top: Rgba,
    pub copper_bottom: Rgba,
    /// Inner copper layers in stack order; layer `n` uses `copper_inner[n % len]`.
    pub copper_inner: [Rgba; 6],
    pub silkscreen_top: Rgba,
    pub silkscreen_bottom: Rgba,
    /// Solder mask, translucent.
    pub mask_top: Rgba,
    pub mask_bottom: Rgba,
    pub paste: Rgba,
    pub courtyard: Rgba,
    pub fabrication: Rgba,
    pub edge_cuts: Rgba,
    pub drill: Rgba,
    pub keepout: Rgba,
    /// The board canvas behind all layers.
    pub canvas: Rgba,
    pub grid: Rgba,
}

/// Colours of schematic drawings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchematicColors {
    pub canvas: Rgba,
    pub grid: Rgba,
    pub wire: Rgba,
    pub bus: Rgba,
    pub junction: Rgba,
    pub pin: Rgba,
    pub body: Rgba,
    pub body_fill: Rgba,
    pub label: Rgba,
    pub power: Rgba,
    pub no_connect: Rgba,
}

/// The EDA-specific palette: per-net colours, board layers, schematic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdaPalette {
    /// Distinct, readable colours assigned to nets in turn ([`EdaPalette::net`]).
    pub nets: [Rgba; 12],
    pub layers: LayerColors,
    pub schematic: SchematicColors,
    /// Highlight of a selected or hovered item on the canvas.
    pub highlight: Rgba,
    pub selection: Rgba,
    /// Ratsnest (unrouted connections).
    pub ratsnest: Rgba,
}

impl EdaPalette {
    pub fn of(appearance: Appearance) -> EdaPalette {
        match appearance {
            Appearance::Light => light(),
            Appearance::Dark => dark(),
        }
    }

    /// The colour of the `index`-th net (wraps around).
    pub fn net(&self, index: usize) -> Rgba {
        self.nets[index % self.nets.len()]
    }

    /// The colour of the `index`-th inner copper layer (wraps around).
    pub fn inner_copper(&self, index: usize) -> Rgba {
        self.layers.copper_inner[index % self.layers.copper_inner.len()]
    }
}

fn layers(canvas: Rgba, grid: Rgba) -> LayerColors {
    LayerColors {
        copper_top: Rgba::hex(0xc83434),
        copper_bottom: Rgba::hex(0x4d7fc4),
        copper_inner: [
            Rgba::hex(0x7fc87f),
            Rgba::hex(0xce7d2c),
            Rgba::hex(0x4fcbcb),
            Rgba::hex(0xdb628b),
            Rgba::hex(0xa97fe0),
            Rgba::hex(0xc2c24f),
        ],
        silkscreen_top: Rgba::hex(0xf2eda1),
        silkscreen_bottom: Rgba::hex(0xe8b2a7),
        mask_top: Rgba::hex(0xd864ff).alpha(0x66),
        mask_bottom: Rgba::hex(0x02ffee).alpha(0x66),
        paste: Rgba::hex(0xb4a0a0).alpha(0xb3),
        courtyard: Rgba::hex(0xff26e2),
        fabrication: Rgba::hex(0xafafaf),
        edge_cuts: Rgba::hex(0xd0d2cd),
        drill: Rgba::hex(0xe3b72e),
        keepout: Rgba::hex(0xd63a3a).alpha(0x80),
        canvas,
        grid,
    }
}

fn light() -> EdaPalette {
    EdaPalette {
        nets: [
            Rgba::hex(0xd1495b),
            Rgba::hex(0x2e86ab),
            Rgba::hex(0x3c9a5f),
            Rgba::hex(0xc77d1a),
            Rgba::hex(0x7b52ab),
            Rgba::hex(0x168f8f),
            Rgba::hex(0xb5498c),
            Rgba::hex(0x5b7f1e),
            Rgba::hex(0x3d5ac8),
            Rgba::hex(0xa6521f),
            Rgba::hex(0x60708a),
            Rgba::hex(0x8f3e3e),
        ],
        // The board stays dark in both appearances: layer colours are tuned for a dark canvas.
        layers: layers(Rgba::hex(0x0f1216), Rgba::hex(0x74808f)),
        schematic: SchematicColors {
            canvas: Rgba::hex(0xfbfaf6),
            grid: Rgba::hex(0xa39f92),
            wire: Rgba::hex(0x177245),
            bus: Rgba::hex(0x1d4fb0),
            junction: Rgba::hex(0x177245),
            pin: Rgba::hex(0x8a2b2b),
            body: Rgba::hex(0x8a2b2b),
            body_fill: Rgba::hex(0xfff6d6),
            label: Rgba::hex(0x24292f),
            power: Rgba::hex(0xa3261d),
            no_connect: Rgba::hex(0x2d5fd0),
        },
        highlight: Rgba::hex(0xf5a623),
        selection: Rgba::hex(0x2563d9),
        ratsnest: Rgba::hex(0x6b7280),
    }
}

fn dark() -> EdaPalette {
    EdaPalette {
        nets: [
            Rgba::hex(0xf07178),
            Rgba::hex(0x5fb3e6),
            Rgba::hex(0x7ccf8a),
            Rgba::hex(0xf2b35e),
            Rgba::hex(0xb48ef0),
            Rgba::hex(0x4fd1c5),
            Rgba::hex(0xec7fc0),
            Rgba::hex(0xb5d465),
            Rgba::hex(0x8197f5),
            Rgba::hex(0xe8925e),
            Rgba::hex(0xa6b2c6),
            Rgba::hex(0xd98c8c),
        ],
        layers: layers(Rgba::hex(0x0b0d10), Rgba::hex(0x6d7888)),
        schematic: SchematicColors {
            canvas: Rgba::hex(0x15171c),
            grid: Rgba::hex(0x6a7484),
            wire: Rgba::hex(0x5ccf8a),
            bus: Rgba::hex(0x7ea6f2),
            junction: Rgba::hex(0x5ccf8a),
            pin: Rgba::hex(0xe07a6b),
            body: Rgba::hex(0xe07a6b),
            body_fill: Rgba::hex(0x2a2520),
            label: Rgba::hex(0xe4e7ec),
            power: Rgba::hex(0xf2766b),
            no_connect: Rgba::hex(0x7ea6f2),
        },
        highlight: Rgba::hex(0xffc857),
        selection: Rgba::hex(0x5b8fef),
        ratsnest: Rgba::hex(0x9aa1ad),
    }
}
