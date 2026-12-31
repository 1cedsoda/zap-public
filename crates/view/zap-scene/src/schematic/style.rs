//! The look of a sheet: one palette, so every color decision lives in one place. Drawings are ink,
//! hierarchy gray and part bodies a pale yellow; the nets have the colors of [`crate::NetColors`].

use zap_base::color::Rgba;

pub(crate) const BACKGROUND: Rgba = zap_model::schematic::LIGHT_BACKGROUND;
pub(crate) const GRID: Rgba = Rgba::opaque(186, 192, 201);
/// Drawn symbols, outlines of parts, rail symbols.
pub(crate) const INK: Rgba = Rgba::opaque(33, 37, 41);
/// Values and other secondary text.
pub(crate) const MUTED: Rgba = Rgba::opaque(108, 117, 125);
pub(crate) const PIN_NAME: Rgba = Rgba::opaque(52, 58, 64);
pub(crate) const PIN_NUMBER: Rgba = Rgba::opaque(173, 181, 189);
pub(crate) const PART_FILL: Rgba = Rgba::opaque(255, 249, 219);
/// Hierarchical blocks and the ports of a sheet.
pub(crate) const BLOCK: Rgba = Rgba::opaque(106, 113, 122);
pub(crate) const BLOCK_FILL: Rgba = Rgba::opaque(239, 240, 242);
/// The inside of a block drawn open around its own sheet: lighter than a closed one, its circuit lies on it.
pub(crate) const OPEN_FILL: Rgba = Rgba::opaque(250, 250, 251);
/// The mark of a pin left unconnected on purpose.
pub(crate) const NO_CONNECT: Rgba = Rgba::opaque(201, 94, 94);
/// The fill of net label shapes.
pub(crate) const LABEL_FILL: Rgba = Rgba::opaque(255, 255, 255);
