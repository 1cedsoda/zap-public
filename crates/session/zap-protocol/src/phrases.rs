//! What the engine says to people about a quote, a drawing, a route or a change. It says so in English, in the lock, on
//! the command line and in the protocol; an editor in another language finds the phrase here and has its translation
//! under `said-<key>`. `tools/check_strings.py` compares the table with what the engine says.

/// The phrases with their placeholders. The first that fits counts, so the longer ones stand first.
pub const PHRASES: &[(&str, &str)] = &[
    // What the page of a part notes
    ("part-not-found", "not found: {what}"),
    ("part-unfit", "does not fit: {what}"),
    ("part-lost", "not carried over: {what}"),
    ("part-broken-why", "it does not compile by itself: {why}"),
    ("part-broken", "it does not compile by itself"),
    (
        "part-unpackaged",
        "it states no package, so there is no land pattern yet",
    ),
    ("part-model-away", "the 3D model {name} (its library is not here)"),
    ("part-model", "the 3D model {name}"),
    ("part-footprint", "the footprint {name}"),
    (
        "part-which",
        "the land pattern: the symbol names none. There are {names}: add one too, for `package: Custom(..)`",
    ),
    ("part-pin-open", "the pin {pin} has no pad"),
    ("part-pad-open", "the pad {pad} has no pin"),
    ("part-symbol", "symbol `{name}`: {what}"),
    ("part-land", "footprint `{name}`: {what}"),
    ("part-symbol-texts", "the texts in the drawing are left out"),
    (
        "part-symbol-low",
        "the signs of pins that are active low are left out",
    ),
    (
        "part-symbol-signs",
        "a box shows no signs of inverted pins and clocks",
    ),
    ("part-symbol-units", "its units are drawn as one box"),
    (
        "part-symbol-lines",
        "it is a box with the names of its pins; the lines in it are left out",
    ),
    (
        "part-symbol-pins",
        "two of its pins meet at one place of the grid of 2.54 mm; it is drawn as a box",
    ),
    (
        "part-land-area",
        "it has an area to keep free or to fill; that is left out",
    ),
    ("part-land-text", "a text on its silkscreen is left out"),
    (
        "part-land-edge",
        "it draws an edge of the board; that is left out",
    ),
    ("part-land-drawing", "a `{kind}` on {layer} is left out"),
    ("part-land-copper", "it draws copper on {layer}; that is left out"),
    (
        "part-pad-shape",
        "{pad} has a shape that no pad here has; it is drawn as its anchor",
    ),
    (
        "part-pad-ring",
        "{pad} is an unplated hole with a copper ring; the ring is dropped",
    ),
    (
        "part-pad-side",
        "{pad} has copper on one side of a plated hole; it gets it on both",
    ),
    ("part-pad-unnumbered", "an unnumbered pad"),
    ("part-pad", "pad {number}"),
    (
        "part-model-scaled",
        "the model of `{name}` is scaled; it is left out",
    ),
    (
        "part-model-stands",
        "`{name}` does not say how its 3D model stands; it is taken {how} (`zap model --on` finds its place on the pads)",
    ),
    ("part-model-drawn", "as it is drawn"),
    ("part-model-tilted", "with y up, as SnapMagic draws them"),
    // What is paid for
    ("boards-to", "{count} boards to {who}"),
    ("boards-from", "boards from {from} to {who}"),
    ("your-parts", "your parts to {who}"),
    ("not-chosen", "parts not chosen yet: {parts}"),
    ("and-more", "{names} and {count} more"),
    ("boards", "boards"),
    ("boards-special", "boards, special offer"),
    ("boards-engineering", "boards with engineering and test"),
    ("engineering", "engineering"),
    ("film", "film"),
    ("hasl", "lead-free HASL"),
    ("assembly", "assembly"),
    ("test", "test"),
    ("shipping", "shipping"),
    ("setup-economic", "setup, economic assembly"),
    ("setup-standard", "setup, standard assembly"),
    ("setup", "setup"),
    ("stencil", "stencil"),
    ("feeders-extended", "feeders for extended parts"),
    ("feeders", "feeders"),
    ("fixtures", "fixtures"),
    ("packing", "packing"),
    ("rails", "rails or panel"),
    ("designs-assembly", "assembly of further designs"),
    ("designs", "further designs"),
    ("joints-smt", "SMT joints"),
    ("joints-hand", "hand-soldered joints"),
    ("labour", "hand-soldering labour"),
    ("xray", "X-ray inspection"),
    ("large", "large board"),
    ("confirm", "confirming the placement"),
    ("order", "order"),
    ("parts-unique", "unique parts"),
    ("parts-smd", "SMD parts"),
    ("parts-fine", "fine-pitch parts"),
    ("parts-tht", "through-hole parts"),
    ("parts-placed", "parts placed"),
    ("joints", "joints"),
    // How a price comes about
    (
        "per-unique-extended",
        "{usd} per unique part that is not basic or preferred",
    ),
    ("per-unique", "{usd} per unique part"),
    ("per-side", "{usd} per side"),
    ("per-design-side", "{usd} per design and side"),
    ("per-design", "{usd} per design"),
    ("per-joint", "{usd} per joint"),
    ("if-asked", "{usd} if you ask for it"),
    ("least-board", "at least {usd} a board"),
    ("least-for", "at least {usd}, for {what}"),
    ("tiers", "{first} down to {last} each"),
    ("each", "{usd} each"),
    ("above", "above {area} cm²"),
    ("up-to-range", "{low} .. {high} for up to {count} boards"),
    ("up-to", "{usd} for up to {count} boards"),
    ("usd-for", "{usd} for {count} boards"),
    ("for-boards", "for {count} boards"),
    ("between", "between the prices of {less} and {more} boards"),
    ("per-area", "{usd} per m² × {area} m²"),
    ("per-board-area", "{usd} per cm² × {area} cm² of one board"),
    ("from-table", "from a table by size and quantity, {area} cm²"),
    ("and-least", "{rule}, at least {usd}"),
    (
        "shelf-minimum",
        "{count} more from the shelf; minimum order, {left} left over",
    ),
    ("shelf", "{count} more from the shelf"),
    ("minimum", "minimum order, {left} left over"),
    ("express", "express, {kg} kg"),
    // Why there is no price
    ("no-list", "there is no price list of {who}"),
    ("no-list-write", "there is no price list: write {what}"),
    ("test-described", "{who} prices a test only by its description"),
    ("no-flexible", "the price list of {who} has no flexible boards"),
    ("list-ends", "the price list of {who} ends at {count} boards"),
    ("no-such-board", "the price list of {who} has no such board"),
    (
        "layers-only",
        "the price list of {who} has boards of {layers} layers",
    ),
    (
        "no-finish",
        "the price list of {who} has no price for the finish {finish}",
    ),
    ("no-size", "the table of {who} has no board of {area} cm²"),
    ("own-boards", "nothing says what own boards cost"),
    ("no-freight", "no price list says what {who} pays for shipping"),
    ("freight-ends", "the shipping table ends below {kg} kg"),
    ("no-part", "no part is chosen: run {command}"),
    ("no-offer", "no offer has a price"),
    ("no-rate", "the context has no rate for {currency}: {rates}"),
    (
        "panel-unknown",
        "standard assembly needs {mm} mm a side; what a panel costs, only a quote with files tells",
    ),
    (
        "designs-unknown",
        "what several designs on one panel cost more, only the calculator of {who} tells",
    ),
    // What makes it dear
    (
        "extended",
        "{count} parts are not basic or preferred: each that can be replaced by one saves {usd}",
    ),
    (
        "both-sides",
        "parts on both sides: one side can be assembled at the economic price up to 50 boards",
    ),
    (
        "more-boards",
        "more than {count} boards are assembled the standard way",
    ),
    (
        "stated-standard",
        "the stage states the standard service; the economic one costs less for this board",
    ),
    (
        "panel",
        "put several boards on a panel: they also share the least charge per board",
    ),
    (
        "scored",
        "the economic service takes no panels with V-scores: tabs cost less to assemble",
    ),
    (
        "own-panel",
        "a panel of your own: small orders have a special price for single boards only",
    ),
    ("by-hand", "{count} through-hole parts are soldered by hand"),
    (
        "hidden",
        "parts with their joints under the body: {count} a board",
    ),
    (
        "fine",
        "{count} fine-pitch parts: without any, up to {boards} boards cost {usd} instead of {fine}",
    ),
    (
        "fine-dear",
        "a part with a fine pitch costs more to place than any other",
    ),
    (
        "side",
        "a side of {long} mm: up to {mm} mm small orders have a special price",
    ),
    (
        "enig",
        "ENIG: lead-free HASL costs less where no part needs a flat finish",
    ),
    ("layers", "{count} layers: two cost less where the routing fits"),
    (
        "holes",
        "holes of {mm} mm: below 0.3 mm {who} may move the board into a dearer class",
    ),
    (
        "minimum-order",
        "the minimum order of {usd}: the work alone comes to {sum}, more boards cost little",
    ),
    (
        "pieces",
        "{count} pieces have to be ordered for {needed}: a part with a smaller minimum order costs less",
    ),
    // What is assumed, and what nobody compared
    ("shipping-out", "shipping to you, duties and taxes are not in it"),
    ("taxes-out", "duties and taxes are not in it"),
    ("weight", "the weight of the boards without their parts"),
    ("hasl-open", "lead-free HASL: the design states no finish"),
    (
        "hasl-same",
        "lead-free HASL costs what HASL with lead does at {who}",
    ),
    (
        "usual",
        "FR-4, 1.6 mm, green mask, white print, single boards without a panel",
    ),
    (
        "usual-panel",
        "FR-4, 1.6 mm, green mask, white print, a panel of your own as one board",
    ),
    ("no-small", "no part is smaller than 0402"),
    ("fewest", "{count} boards are the fewest that are assembled"),
    (
        "class-unknown",
        "parts without a class in the library are extended",
    ),
    (
        "reviewed",
        "PCBWay reviews the final price, and names that of the parts only for a parts list",
    ),
    ("own-test", "own work at the test is not priced"),
    (
        "own-soldering",
        "own soldering is not priced: the stage has no {field}",
    ),
    ("no-spares", "no spare parts for what the feeders lose"),
    (
        "published",
        "a published fee: a quote to compare with needs the files of a board",
    ),
    ("one-side", "parts on both sides are priced as on one"),
    (
        "few-quotes",
        "few quotes were read for it, and none to compare with",
    ),
    ("stock", "the offer had fewer pieces in stock than needed"),
    (
        "freight",
        "freight changes with place and day: the table is of express parcels to the United States",
    ),
    ("copper", "{um} µm copper is priced as 35 µm"),
    ("thickness", "{mm} mm thickness is priced as 1.6 mm"),
    ("hole", "a hole of {mm} mm is priced as 0.3 mm"),
    // Why a picture gives no curves
    (
        "picture-dark",
        "nothing in the picture is darker than the threshold",
    ),
    (
        "picture-bright",
        "nothing in the picture is brighter than the threshold",
    ),
    ("picture-dots", "no dot is as large as the smallest"),
    (
        "picture-cell",
        "a cell of the halftone has no room for its smallest dot and as much of a gap",
    ),
    (
        "picture-crowded",
        "the halftone has more than {count} dots; make its pitch larger",
    ),
    (
        "picture-large",
        "the picture has more than {count} million pixels; make it smaller",
    ),
    (
        "picture-edges",
        "the edges in the picture have more than {count} points",
    ),
    ("picture-unread", "the picture cannot be read: {why}"),
    // What a drawing holds that is not taken over as it is
    ("times", "{what} ({count}×)"),
    (
        "unit-unknown",
        "the file has the unknown unit number {code}; it is read as millimetres",
    ),
    (
        "unit-inches",
        "the file names no unit; it is read as inches, by its measurement setting",
    ),
    ("unit-mm", "the file names no unit; it is read as millimetres"),
    (
        "unit-pixels",
        "the file names no size; its units are read as pixels of 1/96 inch",
    ),
    ("style-transforms", "transforms in a style are not applied"),
    (
        "style-rules",
        "style rules other than by element, class and id are not applied",
    ),
    ("texts-paths", "texts are left out; turn them into paths"),
    ("images", "images are left out"),
    ("clipping", "clipping is not applied"),
    ("masks", "masks are not applied"),
    ("transform", "a transform cannot be read and is not applied"),
    ("use", "a {element} names nothing in this file"),
    ("path", "a path is wrong; it is drawn up to there"),
    ("dashes", "dashed lines are drawn without gaps"),
    (
        "mean-width",
        "lines under a transform that is not uniform have their mean width",
    ),
    ("meshes", "meshes are left out"),
    ("splines", "splines with wrong numbers are left out"),
    ("texts", "texts are left out"),
    ("dimensions", "dimensions are left out"),
    (
        "polylines",
        "polylines that change their width have the largest one everywhere",
    ),
    ("hatches", "hatches with a pattern are left out"),
    ("left-out", "{what} is left out"),
    ("block-missing", "the block {name} is not in the file"),
    ("block-itself", "the block {name} contains itself"),
    (
        "blocks-large",
        "blocks that are too large to be read on their own",
    ),
    // Why there is no route
    ("blocked", "every way between the two is blocked"),
    ("too-large", "the board is too large to search: {cells} cells"),
    ("outside", "an end lies outside the board"),
    ("waiting", "nobody has asked for a route since the ends changed"),
    // Why copper by rule is not dragged
    (
        "by-teardrops",
        "this teardrop is made by the statement at {place} and follows its track: drag the track",
    ),
    (
        "by-fence",
        "this via is made by the fence at {place}: change that statement, or draw a track here and the via makes way",
    ),
    (
        "by-stitching",
        "this via is made by the stitching at {place}: change that statement, or draw a track here and the via makes way",
    ),
    // What a change is for
    ("change-quote", "quote {context}"),
    ("change-merge", "settle merge conflicts"),
    ("change-trust", "trust {modules}"),
    ("change-pin", "pin what was arranged"),
    ("change-lock", "write the lock"),
    ("change-part", "take {part} from {source} into the project"),
    (
        "change-mechanical-less",
        "mechanical design ({file}) changes {what}. Not taken over: {left}",
    ),
    ("change-mechanical", "mechanical design ({file}) changes {what}"),
    ("change-undo", "undo {what}"),
    ("change-redo", "redo {what}"),
    // What mechanical design changed
    ("mech-nothing", "nothing in the design"),
    ("mech-outline", "the outline"),
    ("mech-place", "the place of {part}"),
    (
        "mech-hole-new-plated",
        "a new plated hole of {d} at {at}, whose net is still to be stated",
    ),
    ("mech-hole-new", "a new hole of {d} at {at}"),
    ("mech-area-gone", "the area {name} is gone"),
    ("mech-area-new", "a new area {name}"),
    // What of it is not taken over
    ("mech-part-new", "the part {name} is new; add it to the circuit"),
    (
        "mech-part-gone",
        "the part {name} is gone; remove it from the circuit if it is not needed",
    ),
    ("mech-part-unplaced", "the part {name} has no place in the file"),
    (
        "mech-hole-owned",
        "the hole {name} belongs to a part and moves with it",
    ),
    (
        "mech-hole-width",
        "the hole {name} is {d} wide now; its statement does not say the width itself",
    ),
    (
        "mech-hole-gone",
        "the hole {name} is gone; remove its part if it is not needed",
    ),
    (
        "mech-area-other",
        "{name} is about another side or other things now",
    ),
    (
        "mech-area-unknown",
        "{name} limits something the design has no statement for",
    ),
    (
        "mech-area-inside",
        "{name} is an area to stay inside of, which the design has no statement for",
    ),
    ("mech-keepout", "a keep-out on {name} layers has no statement"),
    ("mech-section", "the file has a section {name}, which is not read"),
    (
        "mech-unit",
        "the unit {name} is unknown; its numbers are taken for millimetres",
    ),
    ("mech-rejected", "the other side rejects the change of {name}"),
    ("mech-open", "an outline of {name} is not closed; it is left out"),
    ("mech-areas", "{name} has several areas; only the first is read"),
    (
        "mech-boards",
        "the file has several boards or layers of one; the first is read",
    ),
    ("mech-curve-kind", "a curve of the kind {name}"),
    ("mech-curve", "the curve {name}"),
    ("mech-item-kind", "an item of the kind {name}"),
    ("mech-shape", "a shape that does not say what it is"),
    ("mech-item-deep", "an item inside of too many others"),
    ("mech-hole-wide", "the hole {name} to {d}"),
    ("mech-hole", "the hole {name}"),
    ("mech-area", "the area {name}"),
    // What a test measured
    ("test-time-out", "`{name}` is {time}, and the run ends at {end}"),
    (
        "test-corners-most",
        "over {count} corners of its tolerances (k = {k}, the {rest} numbers of least influence move as one) the value is {low} to {high}",
    ),
    (
        "test-corners",
        "over the {count} corners of its tolerances (k = {k}) the value is {low} to {high}",
    ),
    (
        "test-tolerances",
        "over all tolerances the value is {low} to {high}",
    ),
    (
        "test-gain",
        "`{net}` has a gain of {gain} and a phase of {phase} at {frequency}",
    ),
    (
        "test-samples-against",
        "{count} of {all} samples do not hold; this is sample {number}, in which farthest from the middle are: {numbers}",
    ),
    (
        "test-worst-typical",
        "no worst case is known of what has only a typical value: {numbers}",
    ),
    ("test-in-corner", "in the worst corner {why}"),
    (
        "test-dropout",
        "at {time} the regulator `{name}` has {volts} at its input `{input}` and needs {need}",
    ),
    (
        "test-limit",
        "at {time} the regulator `{name}` gives its limit of {limit} and that is not enough yet",
    ),
    // What a simulation takes for granted
    (
        "note-samples",
        "{count} samples with seed {seed}, each number evenly from its range",
    ),
    (
        "note-typical",
        "only a typical value is stated, and that is simulated: {numbers}",
    ),
    (
        "note-ideal",
        "no series resistance is stated and none is simulated: {parts}",
    ),
    ("note-none", "not stated, taken as none: {numbers}"),
    (
        "note-held",
        "`{net}` is at {volts} from the start: `{part}` provides it and has no model",
    ),
    (
        "note-source-out",
        "the source `{name}` is left out: others hold its nets already",
    ),
    (
        "note-maker",
        "`{part}` has the model `{name}` of its maker from {origin} ({file}), licence: {licence}",
    ),
    (
        "note-checked",
        "models of `std::model` with values checked against the datasheet of the part: {parts}",
    ),
    (
        "note-unchecked",
        "models of `std::model` with values nobody checked against a datasheet: {parts}",
    ),
    ("note-parts", "parts without a model, not simulated: {parts}"),
    ("note-pins", "pins without a model, not simulated: {parts}"),
    (
        "note-uncounted",
        "the voltage of `{net}` does not count the current of {pins}",
    ),
    ("note-rests-if", "the operating point is only true if {condition}"),
    (
        "test-rests-not",
        "the operating point is not the real one: {condition}",
    ),
    (
        "condition-headroom-open",
        "{part} regulator {from} -> {to}: input above output {need} V is not proven: {have}",
    ),
    (
        "condition-headroom",
        "{part} regulator {from} -> {to}: input above output {need} V does not hold: {have}",
    ),
    (
        "condition-current-open",
        "{part} regulator {from} -> {to}: output current {need} A is not proven: {have}",
    ),
    (
        "condition-current",
        "{part} regulator {from} -> {to}: output current {need} A does not hold: {have}",
    ),
    (
        "model-open-typical",
        "{part} has no model: its {quantity} has no bounds (typically {typical}), {place}",
    ),
    (
        "model-open",
        "{part} has no model: its {quantity} has no bounds, {place}",
    ),
    (
        "model-conflict",
        "{net} is provided at voltages that exclude each other: {places}",
    ),
    (
        "model-loop-at",
        "{part} is left out: other sources already hold its nets, {place}",
    ),
    (
        "model-loop",
        "{part} is left out: other sources already hold its nets",
    ),
    ("model-supply", "a supply"),
    ("model-root", "the root"),
    // Why a test has no answer
    (
        "test-no-model",
        "no model: the voltage of `{net}` depends on {parts}. What a part does is stated with the facts of `std::model`",
    ),
    ("test-unbounded", "{part} (its {quantity} has no bounds)"),
    (
        "test-only-typical",
        "no model: the voltage of `{net}` depends on what `{part}` takes, and only a typical value of that is known, no bound",
    ),
    (
        "test-nothing-at",
        "no model: `{net}` has no voltage, as nothing with a model connects it to the circuit (on it: {parts})",
    ),
    (
        "test-nothing",
        "no model: `{net}` has no voltage, as nothing with a model connects it to the circuit",
    ),
    (
        "test-no-return",
        "no net means `Return`, so there is nothing to measure a voltage against",
    ),
    ("test-unknown", "the voltage of `{net}` is {why}"),
    ("unknown-model", "unknown: nothing with a model is connected"),
    (
        "unknown-floating",
        "unknown: nothing holds it to a net that means `Return`",
    ),
    (
        "unknown-singular",
        "unknown: the equations have no single solution",
    ),
    (
        "unknown-range",
        "unknown: the tolerances are too wide to state a bound",
    ),
    (
        "test-no-simulator",
        "this test needs a simulator and there is none: {why}",
    ),
    ("test-without-simulator", "this program was started without one"),
    ("test-no-result", "the simulator gave no result: {why}"),
    ("test-no-points", "the simulator gave a result without points"),
    ("test-not-electrical", "`{net}` is no electrical net"),
    (
        "test-unknown-here",
        "this asks for something that a test does not know",
    ),
    ("test-value-unknown", "the value of `{name}` is not known"),
    ("test-no-bounds", "`{name}` has no bounds: a run needs a number"),
    ("test-one-value", "`{name}` is one value, this is {value}"),
    ("test-argument-net", "`{name}` is no net of the design"),
    ("test-supply", "`supply` is a list of ramps"),
    ("test-ramp-nowhere", "a ramp is at no net of the design"),
    ("test-files", "files cannot be read here"),
    (
        "test-model-missing",
        "the model of `{part}` is missing: there is no file `{file}`",
    ),
    ("test-no-subcircuit", "`{file}` has no subcircuit `{name}`"),
    (
        "test-model-pins-both",
        "the model `{name}` does not fit `{part}`: no net is stated for its pin `{pins}`; it has no pin `{unknown}`",
    ),
    (
        "test-model-pins",
        "the model `{name}` does not fit `{part}`: no net is stated for its pin `{pins}`",
    ),
    (
        "test-model-empty",
        "the model `{name}` does not fit `{part}`: it has no pins",
    ),
    (
        "test-model-no-pins",
        "the model `{name}` does not fit `{part}`: it has no pin `{pins}`",
    ),
    ("test-no-run", "this is the result of no run"),
    ("test-no-course", "this is the course of no net: write `r.v(net)`"),
    (
        "test-v-in-time",
        "`v` is about a course in time; ask `gain` or `phase` of a frequency response",
    ),
    ("test-ac-in-time", "a frequency response has no course in time"),
    ("test-ac-only", "`{name}` is about a frequency response: `ac(..)`"),
    (
        "test-frequency-out",
        "{frequency} is outside the frequencies of the run",
    ),
    ("test-worst-bounds", "`worst_case` is about a number with bounds"),
    ("test-worst-number", "`worst_case` is about a number"),
    ("test-no-argument", "`{call}` has no argument `{name}`"),
    // Whose number it is
    ("owner-ramp", "ramp of `{net}`"),
    ("owner-load", "load on {net}"),
    ("owner-source", "source on {net}"),
    ("owner-model", "model on {net}"),
    // What is measured of a voltage
    (
        "test-stays",
        "`{net}` is {value} at {time} and stays inside {band} from {from} on",
    ),
    (
        "test-outside",
        "`{net}` is {value} at {time} and still outside {band} when the run ends at {end}, with {last}",
    ),
    (
        "test-settles",
        "`{net}` ends at {value} and stays within {part} of it from {from} on",
    ),
    (
        "test-between",
        "`{net}` is between {low} (at {lowest}) and {high} (at {highest})",
    ),
    ("test-rests", "`{net}` rests at {value}"),
    ("test-level", "`{net}` is {value} at {time}"),
    ("test-moved", "it is moved most by: {numbers}"),
    ("test-no-net", "`{net}` is no net of what is tested"),
    (
        "test-no-curve",
        "`{net}` has no curve: nothing is simulated over time here",
    ),
    // What a model lacks
    (
        "model-unmeshed",
        "{count} faces could not be tessellated and are missing",
    ),
];

/// A range of amounts: `3.2 V to 3.4 V`.
const SPANS: &[(&str, &str)] = &[
    ("span-both", "{low} to {high}"),
    ("span-least", "at least {low}"),
    ("span-most", "at most {high}"),
    ("span-any", "any value"),
];

/// What the numbers of a model are called, as in `r1` resistance 990 Ω; the longer ones first.
const QUANTITIES: &[(&str, &str)] = &[
    ("quantity-series", "series resistance"),
    ("quantity-resistance", "resistance"),
    ("quantity-forward", "forward voltage"),
    ("quantity-breakdown", "breakdown voltage"),
    ("quantity-voltage", "voltage"),
    ("quantity-quiescent", "quiescent current"),
    ("quantity-limit", "current limit"),
    ("quantity-current", "current"),
    ("quantity-capacitance", "capacitance"),
    ("quantity-inductance", "inductance"),
    ("quantity-dropout", "dropout"),
    ("quantity-rise", "rise time"),
    ("quantity-start", "start"),
    ("quantity-end", "end"),
    ("quantity-delay", "delay"),
];

/// What stands between the phrases of a list or a sum.
const BETWEEN: [&str; 2] = ["; ", " + "];

/// Phrases around others: a list or a sum in one belongs to what fills it.
const AROUND: [&str; 9] = [
    "part-lost",
    "part-broken-why",
    "part-symbol",
    "part-land",
    "least-for",
    "and-least",
    "change-mechanical-less",
    "change-undo",
    "change-redo",
];

/// A phrase that fits a text, and what fills its placeholders there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said<'t> {
    pub key: &'static str,
    pub args: Vec<(&'static str, &'t str)>,
}

/// The phrase that `text` is; `None` for a text of somebody else: a name, a part number, an amount.
pub fn read(text: &str) -> Option<Said<'_>> {
    let whole = |phrase: &str| BETWEEN.iter().all(|b| !text.contains(b) || phrase.contains(b));
    let phrases = PHRASES
        .iter()
        .filter(|(key, phrase)| AROUND.contains(key) || whole(phrase));
    phrases
        .copied()
        .find_map(|(key, phrase)| fits(phrase, text).map(|args| Said { key, args }))
}

/// The message of a key with its arguments, `None` where there is none.
pub type Translate<'a> = dyn Fn(&str, &[(&'static str, String)]) -> Option<String> + 'a;
/// `text` in another language: `translate` has the message of a key with its arguments. What is no phrase stays.
pub fn say(text: &str, translate: &Translate<'_>) -> String {
    if let Some(items) = changes(text) {
        let items: Vec<String> = items.iter().map(|item| say(item, translate)).collect();
        return items.join(", ");
    }
    if text.contains(", ")
        && let Some(list) = list(text, translate)
    {
        return list;
    }
    if let Some(span) = span(text, translate) {
        return span;
    }
    if let Some(said) = read(text) {
        let args = said.args.into_iter().map(|(name, value)| {
            let own = QUANTITIES.iter().find(|(_, q)| name == "quantity" && *q == value);
            let own = own.and_then(|(key, _)| translate(key, &[]));
            (name, own.unwrap_or_else(|| say(value, translate)))
        });
        let args: Vec<(&'static str, String)> = args.collect();
        return translate(said.key, &args).unwrap_or_else(|| text.to_owned());
    }
    if let Some(item) = listed(text, translate) {
        return item;
    }
    for between in BETWEEN {
        if text.contains(between) {
            let parts = parted(text, between);
            let parts: Vec<String> = parts.iter().map(|part| say(part, translate)).collect();
            return parts.join(between);
        }
    }
    // An item with its amount: `boards 3.07 × 10`.
    let amount = text.find(|c: char| c.is_ascii_digit()).filter(|at| *at > 0);
    if let Some((item, amount)) = amount.and_then(|at| Some((text[..at].strip_suffix(' ')?, &text[at..])))
        && read(item).is_some_and(|said| said.args.is_empty())
    {
        return format!("{} {amount}", say(item, translate));
    }
    text.to_owned()
}

/// A list of parts and of numbers of models: `` `r1` resistance 990 Ω, load on v3 current ``.
fn list(text: &str, translate: &Translate<'_>) -> Option<String> {
    let items: Option<Vec<String>> = text.split(", ").map(|item| listed(item, translate)).collect();
    items.map(|items| items.join(", "))
}

/// `3.2 V to 3.4 V`, also behind its nominal: `3.3 V (3.2 V to 3.4 V)`.
fn span(text: &str, translate: &Translate<'_>) -> Option<String> {
    if let Some((nominal, range)) = text.strip_suffix(')').and_then(|t| t.split_once(" (")) {
        let range = span(range, translate).filter(|_| is_amount(nominal))?;
        return Some(format!("{nominal} ({range})"));
    }
    SPANS.iter().find_map(|(key, phrase)| {
        let args = fits(phrase, text)?;
        let is_whole = args.iter().all(|(_, value)| {
            // A longer word is no unit.
            let unit = value.split_once(' ').map_or("", |(_, unit)| unit);
            is_amount(value) && unit.chars().count() <= 3
        });
        let args: Vec<_> = args
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()))
            .collect();
        if is_whole { translate(key, &args) } else { None }
    })
}

fn is_amount(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit() || c == '-')
}

fn listed(item: &str, translate: &Translate<'_>) -> Option<String> {
    let is_path =
        |s: &str| s.len() > 2 && s.starts_with('`') && s.ends_with('`') && s.matches('`').count() == 2;
    if is_path(item) {
        return Some(item.to_owned());
    }
    if read(item).is_some_and(|said| said.key == "test-unbounded") {
        return Some(say(item, translate));
    }

    QUANTITIES.iter().find_map(|(key, quantity)| {
        let at = item.rfind(quantity)?;
        let (owner, amount) = (&item[..at], &item[at + quantity.len()..]);
        let (amount, has_amount) = match amount.strip_prefix(' ') {
            Some(amount) if is_amount(amount) => (amount, true),
            None if amount.is_empty() => ("", false),
            _ => return None,
        };
        let owner = match owner.strip_suffix(' ') {
            Some(owner) if is_path(owner) => format!("{owner} "),
            Some(owner) if read(owner)?.key.starts_with("owner-") => format!("{} ", say(owner, translate)),
            // A quantity alone may be the name of a net.
            None if owner.is_empty() && has_amount => String::new(),
            _ => return None,
        };
        let quantity = translate(key, &[])?;
        let between = if has_amount { " " } else { "" };
        Some(format!("{owner}{quantity}{between}{amount}"))
    })
}

/// The items of a list of what mechanical design changed; a place in one has commas too.
fn changes(text: &str) -> Option<Vec<&str>> {
    let is_item = |s: &str| ["the ", "a new "].iter().any(|start| s.starts_with(start));
    let mut items = Vec::new();
    let mut from = 0;
    for (at, between) in text.match_indices(", ") {
        let next = at + between.len();
        if is_item(&text[from..]) && is_item(&text[next..]) {
            items.push(&text[from..at]);
            from = next;
        }
    }
    items.push(&text[from..]);
    (items.len() > 1).then_some(items)
}

/// `text` cut at `between`, where that is not inside of a phrase.
fn parted<'t>(text: &'t str, between: &str) -> Vec<&'t str> {
    let mut parts = Vec::new();
    let mut rest = text;
    loop {
        let ends = rest.match_indices(between).map(|(at, _)| at).chain([rest.len()]);
        let phrase = ends.clone().find(|end| read(&rest[..*end]).is_some());
        let end = phrase.or_else(|| ends.min()).unwrap_or(rest.len());
        parts.push(&rest[..end]);
        match rest[end..].strip_prefix(between) {
            Some(after) => rest = after,
            None => return parts,
        }
    }
}

/// What fills the placeholders of `phrase` so that it is `text`, each as short as it can be.
fn fits<'t>(phrase: &'static str, text: &'t str) -> Option<Vec<(&'static str, &'t str)>> {
    let Some((before, rest)) = phrase.split_once('{') else {
        return (phrase == text).then(Vec::new);
    };
    let text = text.strip_prefix(before)?;
    let (name, after) = rest.split_once('}')?;
    if after.is_empty() {
        return (!text.is_empty()).then(|| vec![(name, text)]);
    }
    let literal = after.split('{').next().unwrap_or_default();
    let ends = text.match_indices(literal).map(|(at, _)| at).filter(|at| *at > 0);
    ends.into_iter().find_map(|at| {
        let mut args = vec![(name, &text[..at])];
        args.extend(fits(after, &text[at..])?);
        Some(args)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Marks what is translated.
    fn marked(text: &str) -> String {
        say(text, &|key, args| {
            let args: Vec<&str> = args.iter().map(|(_, value)| value.as_str()).collect();
            Some(format!(
                "<{key}{}{}>",
                if args.is_empty() { "" } else { " " },
                args.join("|")
            ))
        })
    }

    #[test]
    fn a_phrase_is_found_with_what_fills_it() {
        for (text, wanted) in [
            ("feeders for extended parts", "<feeders-extended>"),
            ("RC0603FR-0710KL", "RC0603FR-0710KL"),
            ("3.07", "3.07"),
            ("0.0017 down to 0.0016 each", "<tiers 0.0017|0.0016>"),
            (
                "1.09 + 4.5991 per m² × 0.026 m²",
                "1.09 + <per-area 4.5991|0.026>",
            ),
            (
                "5 + 2 per cm² × 3 cm² of one board, at least 9",
                "<and-least 5 + <per-board-area 2|3>|9>",
            ),
            (
                "at least 30.00, for setup 8.00 + boards 1.00 × 10",
                "<least-for 30.00|<setup> 8.00 + <boards> 1.00 × 10>",
            ),
            (
                "not carried over: footprint `SOT`: it draws copper on F.Cu; that is left out",
                "<part-lost <part-land SOT|<part-land-copper F.Cu>>>",
            ),
            (
                "not carried over: footprint `SOT`: pad 3 has a shape that no pad here has; it is drawn as its anchor",
                "<part-lost <part-land SOT|<part-pad-shape <part-pad 3>>>>",
            ),
            (
                "not found: the footprint SOT",
                "<part-not-found <part-footprint SOT>>",
            ),
            (
                "it does not compile by itself: a; b is left out",
                "<part-broken-why a; <left-out b>>",
            ),
            (
                "70 µm copper is priced as 35 µm; a hole of 0.2 mm is priced as 0.3 mm",
                "<copper 70>; <hole 0.2>",
            ),
            (
                "4 more from the shelf; minimum order, 6 left over",
                "<shelf-minimum 4|6>",
            ),
            (
                "parts not chosen yet: r1, r2 and 3 more",
                "<not-chosen <and-more r1, r2|3>>",
            ),
            ("images are left out (3×)", "<times <images>|3>"),
            (
                "it is moved most by: `r1` resistance, load on v3 current, ramp of `vin` rise time",
                "<test-moved `r1` <quantity-resistance>, <owner-load v3> <quantity-current>, \
                 <owner-ramp vin> <quantity-rise>>",
            ),
            (
                "only a typical value is stated, and that is simulated: `ldo` quiescent current 5 µA, current 0 A",
                "<note-typical `ldo` <quantity-quiescent> 5 µA, <quantity-current> 0 A>",
            ),
            (
                "in the worst corner at 1.2 ms the regulator `ldo` gives its limit of 500 mA and that is not enough yet",
                "<test-in-corner <test-limit 1.2 ms|ldo|500 mA>>",
            ),
            (
                "no model: the voltage of `v3` depends on `u1`, `u2` (its current has no bounds). What a part does is \
                 stated with the facts of `std::model`",
                "<test-no-model v3|`u1`, <test-unbounded `u2`|<quantity-current>>>",
            ),
            (
                "`v3` rests at 3.3 V (3.2 V to 3.4 V)",
                "<test-rests v3|3.3 V (<span-both 3.2 V|3.4 V>)>",
            ),
            ("way to go", "way to go"),
            // A net may be called as a number is.
            ("`end` rests at 3 V", "<test-rests end|3 V>"),
            (
                "mechanical design (case.idx) changes the outline, the place of `t`, a new hole of 3mm at (1mm, 2mm)",
                "<change-mechanical case.idx|<mech-outline>, <mech-place `t`>, <mech-hole-new 3mm|(1mm, 2mm)>>",
            ),
            (
                "mechanical design (a.idx) changes nothing in the design. Not taken over: the curve `c` is left out; \
                 the part `r9` is new; add it to the circuit",
                "<change-mechanical-less a.idx|<mech-nothing>|<left-out <mech-curve `c`>>; <mech-part-new `r9`>>",
            ),
        ] {
            assert_eq!(marked(text), wanted);
        }
    }

    #[test]
    fn every_phrase_is_its_own() {
        for (key, phrase) in PHRASES.iter().filter(|(key, _)| !key.starts_with("quantity-")) {
            let said = read(phrase).unwrap_or_else(|| panic!("{phrase} is hidden"));
            assert_eq!(said.key, *key, "`{phrase}` is read as another one");
        }
    }
}
