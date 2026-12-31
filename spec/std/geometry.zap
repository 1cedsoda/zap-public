/// Geometry values (spec section 13). Coordinates are exact; every operation is pure.

use std::units::*
use std::package::PadId

type Point = (Length, Length)
type Point3 = (Length, Length, Length)
let origin: Point = (0mm, 0mm)

// `Curve`, `Region`, `Solid`, `Sketch`, `Pattern` and `Shape` are opaque kernel types: made and read only by functions.

// ---- curves ----------------------------------------------------------------------------------------------------

extern fn segment(a: Point, b: Point) -> Curve from kernel
extern fn arc(from: Point, to: Point, center: Point) -> Curve from kernel
extern fn polyline(points: [Point]) -> Curve from kernel
extern fn spline(points: [Point]) -> Curve from kernel
extern fn at(c: Curve, t: Ratio) -> Point from kernel
/// Marks geometry that takes part in constraints and is never manufactured.
extern fn construction<T>(x: T) -> T from kernel

// ---- areas -----------------------------------------------------------------------------------------------------------

extern fn rect(w: Length, h: Length, at: Point = origin, radius: Length = 0mm) -> Region from kernel
extern fn circle(d: Length, center: Point = origin) -> Region from kernel
extern fn polygon(points: [Point]) -> Region from kernel
extern fn slot(from: Point, to: Point, width: Length) -> Region from kernel
/// The area a closed curve encloses. Of an imported drawing: that inside its outlines, where one inside another is a hole.
extern fn closed(c: Curve) -> Region from kernel
extern fn boundary(a: Region) -> Curve from kernel
extern fn union(areas: [Region]) -> Region from kernel
extern fn offset(a: Region, by: Length) -> Region from kernel
/// The band of `width` inside the edge of `a`.
extern fn outline(a: Region, width: Length) -> Region from kernel
extern fn fillet(a: Region, radius: Length) -> Region from kernel
/// The smallest rectangle around all of `areas`, grown by `margin` on every side.
extern fn bounds(areas: [Region], margin: Length = 0mm) -> Region from kernel
/// The parts of `c` outside of `away`, in the order of `c`, each at least `least` long.
extern fn cut(c: Curve, away: [Region], least: Length = 0mm) -> [Curve] from kernel

// ---- transforms and measures --------------------------------------------------------------------------------------------

enum Axis { x, y }
extern fn translate<T>(s: T, by: Point) -> T from kernel
extern fn rotate<T>(s: T, by: Angle, about: Point = origin) -> T from kernel
extern fn mirror<T>(s: T, axis: Axis) -> T from kernel
/// Between two points, or the gap between two shapes (0 where they touch).
extern fn distance(a: Placeable, b: Placeable) -> Length from kernel
extern fn area(a: Region) -> Area from kernel
extern fn length(c: Curve) -> Length from kernel
extern fn centroid(a: Region) -> Point from kernel
/// The point `by` away from an anchor, in the frame of the anchor's part: it moves and turns with the part.
extern fn rel(anchor: Anchor, by: Point) -> Point from kernel
/// One pad of a pin that has several, by the name of the pad: `pad_of(mcu.vcc, 22)`. A relation that measures from pads
/// measures from its edge, one between points from its middle.
extern fn pad_of(pin: Pin, id: PadId) -> Point from kernel
/// The same for several pads, in their order: `near(c, pads_of(mcu.vcc, [1, 10, 22]), max: 2mm)` puts each of three
/// capacitors `c` at its own.
fn pads_of(pin: Pin, ids: [PadId]) -> [Point] { ids.map((id) => pad_of(pin, id)) }

// ---- solids -------------------------------------------------------------------------------------------------------------

extern fn cuboid(from: Point3, to: Point3) -> Solid from kernel
extern fn extrude(a: Region, height: Length) -> Solid from kernel
extern fn cylinder(d: Length, height: Length) -> Solid from kernel
/// `a` swept along an axis of the plane: along `x` its coordinates are `(y, z)`, along `y` they are `(x, z)`.
extern fn prism(a: Region, along: Axis, from: Length, to: Length) -> Solid from kernel

// ---- patterns: collections of points keyed by lattice coordinates --------------------------------------------------------

/// `n` points on a line: keys `0..n`.
extern fn axis(n: Int, pitch: Length, dir: Angle = 0deg, origin: Point = origin) -> Pattern from kernel
/// Points of a lattice, by count or by the extent they fill: keys `(Int, Int)`.
extern fn grid(pitch: Point, n: Option<(Int, Int)> = None, extent: Option<Region> = None, origin: Point = origin) -> Pattern from kernel
/// Points along a curve, by pitch or by count: keys `0..n`.
extern fn along(c: Curve, pitch: Option<Length> = None, n: Option<Int> = None) -> Pattern from kernel
/// `n` points on a circle: keys `0..n`.
extern fn polar(center: Point, d: Length, n: Int, start: Angle = 0deg) -> Pattern from kernel
/// Every point of `p` moved by every point of `q`: keys `(key of p, key of q)`, flattened to one tuple.
extern fn product(p: Pattern, q: Pattern) -> Pattern from kernel
/// The points whose anchor lies inside `inside`; the other points keep their keys.
extern fn clip(p: Pattern, inside: Region) -> Pattern from kernel
/// A variant per key, by the sum of the key's coordinates.
extern fn alternate<T>(p: Pattern, variants: [T]) -> {keys(p): T} from kernel

// ---- imported shapes --------------------------------------------------------------------------------------------------------

/// What a DXF, SVG or IDX file draws, as curves. `layer` is a layer of a DXF file or the id or label of an SVG group,
/// `block` a block of a DXF file. A drawing has the size its file states; `unit` is the length of one unit instead, and
/// `fit` scales it into a box with its lower left corner at the origin. The outline in an IDX file is its layer `BOARD`,
/// and each area where something is kept out has a layer of its name.
extern fn import_shape(path: String, layer: Option<String> = None, unit: Option<Length> = None, fit: Option<Point> = None, block: Option<String> = None) -> Curve from kernel
/// How `import_raster` turns a picture of pixels into curves. `outline` draws the edges between ink and ground.
/// `centerline` draws a line along the middle of each stroke, as wide as the stroke. `halftone` draws dots on a grid turned
/// by `angle`, for photographs: the area of a dot is proportional to the darkness of its cell. `smallest` is the diameter
/// of the smallest dot and the gap between two of the largest.
enum Trace { outline, centerline, halftone(pitch: Length, smallest: Length = 0.16mm, angle: Angle = 45deg) }
/// What a PNG or JPEG file shows, as curves. The picture is `width` wide with its lower left corner at the origin. Ink is
/// what is darker than `threshold` (0% is black, 100% white), with `invert` what is brighter. No line is farther than
/// `tolerance` from the edge in the picture, a centre line one pixel more; by default that is half a pixel, for a centre
/// line one. Spots of ink and holes in it below `min_area` are left out. For a halftone neither threshold nor these count.
extern fn import_raster(path: String, width: Length, trace: Trace = outline, threshold: Ratio = 50%, invert: Bool = false, tolerance: Option<Length> = None, min_area: Area = 0mm2) -> Curve from kernel
/// The area that an imported drawing paints: what it fills, and its lines as wide as they are drawn.
extern fn painted(c: Curve) -> Region from kernel
extern fn step(path: String) -> Solid from kernel
