# The texts of the editor in English. Every key is also in zh.ftl; tools/check_strings.py compares them.

## Words used in several places

schematic = Schematic
board = Board
board-3d = 3D
board-in-3d = Board in 3D
code = Code
ok = OK
cancel = Cancel
add = Add
required = Required
undo = Undo
redo = Redo
insert-part = Insert part
insert-named = Insert { $name }
severity-error = Error
severity-warning = Warning
severity-info = Info
severity-hint = Hint
severity-success = Success
count-errors =
    { $count ->
        [one] { $count } error
       *[other] { $count } errors
    }
count-warnings =
    { $count ->
        [one] { $count } warning
       *[other] { $count } warnings
    }
count-infos =
    { $count ->
        [one] { $count } info
       *[other] { $count } infos
    }
count-hints =
    { $count ->
        [one] { $count } hint
       *[other] { $count } hints
    }

## The kit

kit-close = Close
kit-select = Select…
kit-status-bar = Status bar
kit-suggestions = Suggestions
dock-hide = Hide this side
dock-hide-panel = Hide { $title }
dock-width-left = Width of the left dock
dock-width-right = Width of the right dock
dock-panels-left = Panels on the left
dock-panels-right = Panels on the right
number-not = Not a number
number-between = Between { $min } and { $max }
number-increase = Increase
number-decrease = Decrease
palette = Command palette
palette-type = Type a command…
palette-none = No matching commands
palette-commands = Commands
quantity-empty = Enter a value
quantity-number = Expected a number, found `{ $text }`
quantity-unit = Unknown unit `{ $unit }`
quantity-dimension = Expected { $expected }, found { $found }
quantity-syntax = Cannot read `{ $rest }`
quantity-order = The lower bound is above the upper bound
quantity-tolerance = A tolerance is at least 0 (minus side below 100%)
split-separator = Separator between panes
split-help = Arrow keys move it, Enter collapses or restores the pane beside it.
table-ascending = sorted ascending
table-descending = sorted descending
table-unsorted = not sorted
tabs-drop-here = Drop a tab here
tabs-close = Close tab
tabs-close-one = Close { $title }
tabs-none = No tabs
tabs-split-right = Split right
tabs-split-down = Split down
tabs-open = Open views
tabs-help = Left and right switch tabs; drag a tab onto another pane, or onto a pane's edge to split it.
tabs-empty = Empty pane
toast-dismiss = Dismiss

## Commands, by id

command-workspace-palette = Workspace: Command Palette
command-file-open = File: Open File…
command-design-check = Design: Check
command-design-test = Design: Run Tests
command-design-probe = Design: Probe the Selected Net / Remove Its Probe
command-design-clear-probes = Design: Remove All Probes
command-edit-undo = Edit: Undo
command-edit-redo = Edit: Redo
command-view-schematic = View: Schematic
command-view-board = View: Board
command-view-toggle-3d = View: Toggle 2D / 3D
command-view-code = View: Code
command-view-fit = View: Fit to Window
command-view-toggle-theme = View: Toggle Light / Dark Theme
command-view-language = View: Switch Language (English / Chinese)
command-dock-toggle-left = Dock: Toggle Left Dock
command-dock-toggle-right = Dock: Toggle Right Dock
command-panel-project = Panel: Project Files
command-panel-outline = Panel: Outline of the Design
command-panel-search = Panel: Search in Files
command-panel-library = Panel: Library
command-panel-inspector = Panel: Inspector
command-panel-findings = Panel: Findings
command-panel-layers = Panel: Layers
command-panel-session = Panel: Session (participants, log)
command-panel-quote = Panel: Quote (what the boards cost)
command-panel-ready = Panel: Ready to Order
command-panel-current = Panel: Currents (drop and heating of the copper)
command-panel-tests = Panel: Tests (results and waveforms)
command-pane-split-right = Pane: Split Right (moves the tab)
command-pane-split-down = Pane: Split Down (moves the tab)
command-pane-close-tab = Pane: Close Tab
command-view-code-beside = View: Code Beside the Canvas
command-view-switch-renderer = File: Show in the Next Renderer
command-view-renderer-beside = File: Show in the Next Renderer Beside
command-view-source = View: Source of the Selection, Beside the Canvas
command-view-findings-table = View: Findings as a Table
command-view-conflicts = View: Merge Conflicts
command-view-compare = View: Compare Two Revisions
command-view-context = View: Build in the Next Context
command-view-designators = View: Switch Designators (Printed / Assembly)
command-view-modules = View: WebAssembly Modules
command-view-waves = View: Waveforms of the Tests
command-view-show-layers = View: Show Every Layer
command-view-layer-set = View: Show a Layer Set…
command-view-save-layer-set = View: Save the Layers Shown as a Set…
command-view-remove-layer-set = View: Remove a Layer Set…
command-board-single-layer = Board: Single Layer (the others dimmed)
command-view-next-region = View: Focus Next Panel
command-view-prev-region = View: Focus Previous Panel
command-design-insert-part = Design: Insert Part…
command-design-find-similar = Design: Find Similar Parts…
command-design-edit-parts = Design: Edit Selected Parts Together…
command-design-add-part = Design: Take a Library Part Into the Project…
command-design-add-port = Design: Add Port…
command-design-add-net = Design: Add Net…
command-design-add-check = Design: Add Check…
command-design-import-drawing = Design: Import Drawing or Picture (DXF, SVG, PNG, JPEG)…
command-design-import-board = Design: Import Changes from Mechanical Design (IDX, IDF)…
command-design-document = Design: Generate Documentation…
command-design-export = Design: Export for Fabrication…
command-design-order = Design: Fab, Quantity and Assembly…
command-design-solve = Design: Pin Placement and Routing…
command-design-fetch-offers = Design: Fetch Offers for the Parts
command-design-choose-part = Design: Choose Package and Part…
command-schematic-wire = Schematic: Draw Wires (click a pin, corners, another pin)
command-schematic-rotate = Schematic: Rotate Selection
command-schematic-mirror = Schematic: Mirror Selection (left to right)
command-schematic-rename = Schematic: Rename Selection…
command-schematic-name-net = Schematic: Name Net…
command-schematic-join-nets = Schematic: Join Net With…
command-schematic-label-net = Schematic: Label Net As…
command-schematic-symbol-style = Schematic: Symbol Style (ANSI / IEC)…
command-schematic-expand = Schematic: Open / Close Block in Place
command-board-route = Board: Route Track (click a pad, corners, another pad)
command-board-multi-route = Board: Route Several Tracks Side by Side (click pads, corners, a pad)
command-board-drag = Board: Drag Tracks and Vias, Pushing Others Aside
command-board-tune = Board: Tune Track Lengths (click tracks, enter)
command-board-gloss = Board: Smooth Tracks (click tracks, enter)
command-board-route-mode = Board: What Routing Does About Copper in Its Way…
command-board-flip-bend = Board: Turn the First Bend of the Track the Other Way
command-board-route-width = Board: Width of New Tracks…
command-board-via-size = Board: Size of New Vias…
command-board-tune-length = Board: Length to Tune Tracks to…
command-board-tune-tolerance = Board: Tolerance of Tuned Lengths…
command-board-tune-shape = Board: Form of the Lobes of Tuned Tracks…
command-board-zone = Board: Draw Zone (drag a rectangle or click corners, enter)
command-board-near = Board: Place Near (click a part, then a pad)
command-board-switch-layer = Board: Switch Layer (a via while routing)

command-board-next-track = Board: Go to the Next Track From Here
command-board-previous-track = Board: Go to the Previous Track
command-board-next-net = Board: Go to the Copper of the Next Net From Here
command-board-previous-net = Board: Go to the Copper of the Previous Net
command-board-next-pad = Board: Go to the Next Pad From Here
command-board-previous-pad = Board: Go to the Previous Pad
command-board-go-to-copper = Board: Go to the Net or Pad…
command-board-flip = Board: Flip Selection to the Other Side
command-board-lock = Board: Lock / Unlock Selection
command-board-align-x = Board: Align Selection Vertically (same x)
command-board-align-y = Board: Align Selection Horizontally (same y)
command-board-row = Board: Distribute Selection in a Row
command-board-column = Board: Distribute Selection in a Column
command-board-route-auto = Board: Route Selected Net Automatically
command-board-remove-constraints = Board: Remove Constraints of Selection
command-board-swap-pins = Board: Swap Pins or Gates…
command-board-move-to-module = Board: Move the Layout into Its Module
command-board-outline = Board: Set Outline…
command-board-set-model = Board: 3D Model of the Part…
command-board-model-previous = Board: Previous Placement of the 3D Model
command-board-model-next = Board: Next Placement of the 3D Model
command-board-copper-layers = Board: Color Copper by Layer
command-board-copper-nets = Board: Color Copper by Net
command-board-copper-mixed = Board: Color Copper by Layer, Focused and Selected Nets by Net
command-view-focus = View: Focus on the Selection
command-view-end-focus = View: End Focus
command-view-follow-focus = View: Follow the Focus of the Other Canvas
command-view-toggle-grid = View: Show / Hide the Grid
command-view-grid-style = View: Grid as Dots / Lines
command-view-ruler-unit = View: Next Unit (mm, mil, inch)
command-view-measure = View: Measure (click one thing, then another)
command-view-clear-guides = View: Remove All Guides
command-tool-select = Tool: Select and Move
command-design-delete = Design: Delete Selection
command-schematic-no-connect = Schematic: Mark Pin as Not Connected
command-board-layer = Board: Work on Layer…
command-board-rotate = Board: Rotate Selection
command-board-remove-tracks = Board: Remove the Tracks of the Selected Net
command-view-look-from = View: Look at the Board From…
command-view-section = View: Cut the 3D Board Open
command-view-explode = View: Pull the 3D Board Apart
command-view-grid-step = View: Grid Step…
command-view-snap-step = View: Snap Step…
command-code-format = Code: Format File
command-code-go-to-view = Code: Show the Name at the Cursor in Its View

## Panels

panel-project = Project
panel-outline = Outline
panel-search = Search
panel-library = Library
panel-inspector = Inspector
panel-findings = Findings
panel-layers = Layers
panel-session = Session
panel-quote = Quote
panel-ready = Ready to order
ready-yes = Ready to order
ready-yes-hint = Nothing blocks the order, and there is nothing to look at.
ready-no = Not ready
ready-none = No verdict
ready-checking = Checking the rules
ready-blocks = { $count ->
    [one] 1 thing blocks the order
   *[other] { $count } things block the order
}
ready-looks = { $count ->
    [one] 1 thing to look at before the order
   *[other] { $count } things to look at before the order
}
ready-do = To do: { $todo }
ready-error = Broken rule
ready-error-why = The board cannot be made or will not work as it is.
ready-error-do = Change the design at the place it names.
ready-code = Untrusted code
ready-code-why = Code made a part of the design that the project does not trust: nobody else gets this board.
ready-code-do = Read what the module declares, then accept it for the project.
ready-target = No fab
ready-target-why = Without a fab no design rule was checked.
ready-target-do = Choose the fab.
ready-open = Open net
ready-open-why = Pads of one net are not joined: the finished board would not work.
ready-open-do = Route the net, then pin the routing.
ready-unrouted = Not routed
ready-unrouted-why = Connections wait for the router: the copper that is ordered has to be there and pinned.
ready-unrouted-do = Let the router do them, and pin what it made.
ready-pins = Out of date
ready-pins-why = What is pinned was made for something else: the files may not be what was checked.
ready-pins-do = See what is different now, and pin that.
ready-no-part = No such part
ready-no-part-why = There is no such part: choosing parts again or fetching offers does not help.
ready-no-part-do = Choose a value and a package that somebody makes, or name a part of your own with its data.
ready-number = No order number
ready-number-why = The assembler orders by this number, and leaves the part off without one.
ready-number-do = Fetch offers and pin the parts, or give the part to a stage by hand.
ready-ratings = Substitute without ratings
ready-ratings-why = The rules know the limits of the part that is named, not of the one that is bought.
ready-ratings-do = State the ratings of the substitute from its datasheet, or choose another part.
ready-unknown = Limits unknown
ready-unknown-why = No rule can find a wrong voltage on a part that states no limits.
ready-unknown-do = State the limits of the part from its datasheet, with the page.
ready-limits = Limits not verified
ready-limits-why = A board that keeps a limit nobody has checked may still be one the fab does not make.
ready-limits-do = Compare them with what the fab publishes, then waive fab.unverified with the source as reason.
ready-waiver = Waiver expired
ready-waiver-why = A finding was let through until a day that is past.
ready-waiver-do = Fix what it covers, or state a new date with a reason.
ready-look = Have a look
ready-look-why = It does not keep the board from being made, but somebody should have looked at it.
ready-look-do = Look at it, and waive it with a reason if it is meant.
quote-ask = Ask for a quote
quote-current = for this design
quote-stale = for an earlier design
quote-expired = prices are out of date
quote-provisional = not asked yet: an estimate
quote-reading = Reading the quote
quote-none = There is no quote
quote-no-stages = The context has no stages
quote-no-stages-hint = Say which fab makes the boards, and how many.
quote-boards =
    { $count ->
        [one] { $count } board
       *[other] { $count } boards
    }
quote-per-board = { $price } per board
quote-per-panel = { $price } per panel of { $count } boards
quote-at-least = at least { $price }
quote-expensive = What makes it expensive
quote-no-price = no price
quote-ordered = { $used } used, { $ordered } ordered
quote-pieces = { $count } pieces
quote-assumed = Assumed and not verified
quote-sources = Prices from
quote-valid = Valid until { $day }
quote-compare = Contexts side by side
panel-current = Currents
current-show = Color the copper by
current-off = Nothing
current-drop = Voltage drop
current-density = Current density
current-behind = The copper is being looked at; this is from before the last change.
current-reading = Reading the currents
current-none = No current is known
current-none-hint = State what a net carries, or what its pins draw: require(pin, current: ..)
current-unstated = not stated
current-no-copper = no copper leads there
current-to = Largest drop, to { $pin }
current-too-warm =
    { $count ->
        [one] { $count } place gets too warm
       *[other] { $count } places get too warm
    }
current-silent = These pins do not say what they draw: { $pins }
current-track = Track on { $layer }, { $width } mm
current-neck = Area on { $layer }, { $width } mm wide
current-via = Via, { $width } mm
current-legend = Colors of the copper: { $what }

## Tests, probes and waveforms
panel-tests = Tests
tests-run = Run tests
tests-not-yet = The tests have not run yet
tests-not-yet-hint = Run them once; from then on they follow every change.
tests-for = for { $module }
tests-course = Simulation { $number }
tests-notes = { $count ->
    [one] { $count } assumption of the simulation
   *[other] { $count } assumptions of the simulation
}
tests-mark = Pick out on the curves
tests-code = Show in the code
tests-word-passed = Passed
tests-word-failed = Failed
tests-word-undecided = Undecided
tests-word-not-run = Not run
probes = Probes
probe-remove = Remove the probe of { $net }
probe-no-net = No net is selected
probe-no-net-hint = Select a net in the schematic, then put the probe on it.
waves-title = Waveforms
waves-none = No waveforms
waves-none-hint = Run the tests: those that simulate over time show the voltages here.
waves-larger = Open larger
waves-at = At { $time }
waves-zoom-in = Show less time
waves-zoom-out = Show more time
waves-zoom-all = Show all of the time
waves-said = { $net }: { $low } to { $high }, at the end { $end }
waves-highest = worst corner, highest
waves-lowest = worst corner, lowest
waves-sample = a sample that fails
waves-samples = all samples
waves-of = { $net }, { $what }
waves-said-band = { $net }: at the end { $low } to { $high }
waves-help = Arrow keys move the cursor, plus and minus zoom, 0 shows all.
files-tree = Project files
outline-tree = Design outline
tree-instances = Instances
tree-nets = Nets
tree-dependencies = Dependencies
findings-none = No findings
findings-none-hint = The design checks clean.
findings-help = Enter shows the place in the source.
findings-severity = Severity
findings-code = Code
findings-message = Message
findings-location = Location
findings-path = Path
layer-shown = shown
layer-hidden = hidden
layer-on-side = { $kind }, { $side }
layer-copper = Copper
layer-dielectric = Dielectric
layer-mask = Solder mask
layer-paste = Solder paste
layer-silk = Silkscreen
layer-courtyard = Courtyard
layer-fab = Fabrication drawing
layer-assembly = Assembly drawing
layer-glue = Glue
layer-outline = Board outline
layer-drill-plated = Plated holes
layer-drill-unplated = Unplated holes
layer-route = Milling
layer-vscore = V-cuts
layer-dimension = Dimensions
layer-notes = Notes
layer-ratsnest = Missing connections
layer-affinities = What belongs close together
layer-rooms = Rooms
layer-dimensions = Dimensions
layer-frames = Frame and title block
layer-symbols = Symbols
layer-pins = Pins
layer-outlines = Outlines of symbols
layer-wires = Wires
layer-twists = Twisted pairs
layer-hops = Where wires cross
layer-bumps = Bridges over wires
layer-glows = Edges around wires
layer-junctions = Junctions
layer-labels = Labels
layer-fields = Names and values
layer-sets = Layer sets
layer-sets-none = No sets yet
layer-set-show = Show the set { $name }
layer-set-remove = Remove the set { $name }
layer-set-save = Save as a set…
layer-set-unknown = There is no layer set { $name } here
layers-unknown = No layer is called { $names }
layers-single = Single layer
layers-of-sheet = Layers of the schematic
layers-of-board = Layers of the board
layers-of-file = Layers of the image
layers-none = No layers
layers-none-hint = There is nothing on this canvas yet.
layers-hide = Hide { $name }
layers-show = Show { $name }
layers-help = Enter shows or hides the layer, or shows the set.
layers-show-all = Show all
library-hint = resistor, ap2112… or Capacitor(value: 100nF)
library-filter = Search for parts
library-list = Parts found
library-source = Source
library-everywhere = Everywhere
library-package = Package
library-package-hint = Package (SOT-23)
library-price = Highest price of one piece
library-price-hint = At most (0.05 USD)
library-in-stock = In stock
library-count = { $shown } of { $total }
library-working = Working…
library-missing = Not on this machine: { $names }. `zap library fetch` gets it.
library-use = Use
library-add-use = Take into the project and use
library-symbol = Symbol
library-footprint = Land pattern
library-body-drawing = 3D body
library-body = Body: { $size }
library-body-model = Body: { $size } (3D model)
library-notes = Notes
library-pins = Pins and pads
library-open-pads = Pads without a pin: { $pads }
library-params = Parameters
library-offers = Offers
library-no-offers = No offer in the supply data of this project
library-offer = { $distributor } { $sku }: { $stock } in stock, { $price }
library-statement = Written as
search-in-files = Search in the project's files
search-lines = Lines found
search-none = Nothing found
search-first = The first { $count } lines
search-count =
    { $count ->
        [one] { $count } line
       *[other] { $count } lines
    }
session-participants = Participants
session-proposals = Proposals
session-log = Log
session-log-list = Log, newest first
participant = { $name }, { $writes }
participant-you = { $name } (you)
participant-agent = { $name }, agent
participant-you-agent = { $name } (you), agent
participant-writes = writes
participant-proposes = proposes
participant-views = views
participant-sheet = Schematic, sheet { $sheet }
participant-compares = Comparison
participant-place = { $place }: { $names }
participant-more = { $names } and { $count } more

## The inspector

inspector-named = Inspector: { $kind } { $name }
inspector-help = Up and down go through the values, right and left open and close an object, enter edits a value or shows how it came to be.
inspector-none = Nothing selected
inspector-none-hint = Select a part or a net on a canvas or in the design tree.
inspector-technical = Technical names only
kind-instance = Instance
kind-net = Net
kind-file = File
kind-track = Track
section-parameters = Parameters
section-ports = Ports
section-nets = Nets
section-content = Content
section-results = Results
section-placement = Placement
section-constraints = Constraints
section-routing = Routing
section-findings = Findings
none = none
row-type = Type
value-named = { $value } — { $label }
value-of = { $name } of { $of }
finding-text = { $headline }: { $message }
row-path = Path
row-designator = Designator
row-assembly-designator = In assembly
row-designator-of = In { $context }
row-shown-in = Shown in
row-pins = Pins and pads
row-declared = Declared
row-source = Source
row-meaning = Meaning
row-purpose = Purpose
row-limits = Limits
limits-unknown = Unknown
limits-catalogue = Catalogue: { $source }
limits-datasheet = Datasheet: { $source }
limits-open = { $known }, none for { $pins }
row-connected = Connected to
row-rotation = Rotation
row-side = Side
row-locked = Locked
row-name = Name
row-net = Net
row-width = Width
row-nodes = Nodes
row-vias = Vias
row-complete = Complete
row-lines = Lines
row-bytes = Bytes
row-router = Router
row-track = track { $name }
row-conflict = { $name } (conflict)
track-summary =
    width { $width }, { $vias ->
        [one] { $vias } via
       *[other] { $vias } vias
    }
track-incomplete = no, a span has no copper
width-from-net = from the net
not-routed = not routed automatically (shift-a)
view-schematic = schematic
view-schematic-sheet = schematic { $sheet }
view-board = board
yes = yes
no = no
side-top = top
side-inner = inner { $number }
layer-through-via = { $layer } · { $kind }, { $from } to { $to }
via-through = through via
via-blind = blind via
via-buried = buried via
via-micro = microvia
route-walkaround = Go around
route-shove = Push aside
route-hug = Follow closely
route-highlight = Go through and mark
route-width-auto = width of the net
route-via-auto = via of the target
route-length-auto = longest track
route-tolerance-auto = ± 0.1mm
route-other = Other…
route-length = { $track } { $length }
route-length-of = { $track } { $length } of { $target }
route-blocked = no way here
route-fell-back = nothing gives way, so it goes around
route-proposal = letting go writes what the router laid for { $nets } as tracks of your own
route-marker = { $count ->
    [one] { $message }
   *[other] { $count } rules broken: { $message }
}
lobe-accordion = Accordion
lobe-trombone = Trombone
lobe-sawtooth = Sawtooth
prompt-length-hint = A length with its unit (0.25mm, 42mm, 10mil), or auto
prompt-layer-set-hint = A name for the layers shown now; one of that name is replaced
edit-refused = Not possible here: { $why }
prompt-via-hint = Diameter and drill with their units (0.6mm 0.3mm), or auto
side-bottom = bottom
side-corner = corner
side-front = front
side-back = back
side-left = left
side-right = right
value-contradictory = { $value }, contradictory
value-any = any
value-help = Evaluated by the editor server; ⓘ or enter shows the statements that made it.
value-empty = Contradictory: no value fits every statement about it.
edit-locked = Locked: unlock the part to move it.
edit-place = Moves the part (a place operation).
edit-source = Rewrites this value in the source.
edit-argument = Sets this argument of the part (an operation).
edit-statement = Rewrites the length of this layout statement.
why-show = How it got this value
why-hide = Hide the derivation
why-named = How { $path } got its value
why-could-be = Could be
why-replaced = replaced by { $origin }
why-superseded = set aside: { $origin }
why-prefers = prefers
why-joined = joined with
origin-stated = stated
origin-derived = derived
origin-default = default
origin-policy = policy
origin-target = target
origin-override = override
origin-transform = transform
origin-waive = waived

## Canvases

canvas-waiting = waiting for the editor server
canvas-loading = Waiting for the view from the editor server…
canvas-bodies = Loading the 3D bodies…
canvas-no-device = this platform gives no wgpu device to draw with
canvas-prepare-failed = preparing the view failed: { $error }
canvas-render-failed = drawing failed: { $error }
canvas-pick-failed = finding what is under the pointer failed: { $error }
canvas-board = Board canvas
canvas-schematic = Schematic canvas
canvas-schematic-sheet = Schematic canvas, sheet { $sheet }
canvas-image = Image of { $path }
source-go = Go to source
source-go-inner = Go to the inner statement, { $place }
source-go-declared = Go to where it is declared, { $place }
source-go-connected = Go to where it is connected, { $place }
source-go-placed = Go to where it is placed, { $place }
source-go-default = Go to its default, { $place }
source-go-preset = Go to its preset, { $place }
source-go-transformed = Go to where it is transformed, { $place }
source-go-overridden = Go to where it is overridden, { $place }
source-routed = routed automatically for net `{ $net }`, from `{ $place }`
source-fanned-out = fanned out automatically for net `{ $net }`, from `{ $place }`
source-outlined = outlined automatically around the parts, from `{ $place }`
source-teardrop = teardrop by rule, from `{ $place }`
source-fence = via of a fence for net `{ $net }`, by rule, from `{ $place }`
source-stitching = via of a stitching for net `{ $net }`, by rule, from `{ $place }`
source-from = from `{ $place }`
source-of = `{ $path }` from `{ $place }`
source-none = Nothing selected has a source here
source-none-hint = Select a part, a net or a track on a canvas first.
canvas-help = Arrow keys move the crosshair, shift in large steps. Right and left bracket go from part to part, period and comma through its pins. Space clicks, G takes hold to move, plus and minus zoom, control and arrow keys move the view. Dragging with shift selects by a frame.
canvas-help-3d = Arrow keys turn the board, plus and minus zoom, control and arrow keys move the view.

canvas-help-board = { $canvas } C, N and P go to the nearest track, net and pad and on to the next ones, with shift back. J finds a net or a pad by name. Shift and space adds to the selection.
canvas-clicked = clicked
canvas-selected = selected { $name }
canvas-selected-none = nothing selected
canvas-holding = Holding. Arrow keys move, enter drops, escape cancels.
canvas-nothing-to-move = Nothing here to move
canvas-dropped = Dropped
canvas-cancelled = Cancelled
canvas-no-pins = No pins here
canvas-no-parts = No parts here

canvas-no-copper = No such copper here
canvas-part = part { $name }
hint-wire = wire: click a pin, corners, then a pin or a wire · esc
hint-place = place: click on the sheet · esc
hint-no-connect = not connected: click a pin · esc
hint-track-start = track on { $layer }, { $mode }: click a pad or copper · v layer · o mode · esc
hint-track = track { $net } on { $layer }, width { $width } clearance { $clearance }, { $mode }: click corners, a pad ends, enter ends here · v via · / bend · esc
hint-bundle-start = tracks side by side on { $layer }, { $mode }: click a pad of each net · esc
hint-bundle = tracks { $nets } on { $layer }, { $mode }: click more pads, corners, then a pad of one of the nets · esc
hint-drag-start = drag, { $mode }: hold a track or a via and move it · o mode · esc
hint-drag = { $net }, clearance { $clearance }, { $mode }: let go to write it
hint-tune-start = tune: click tracks, or select nets first · l length · esc
hint-tune = tune { $nets }: click more tracks, enter writes the lobes · l length · esc
hint-gloss-start = smooth: click tracks, or select nets first · esc
hint-gloss = smooth { $nets }: click more tracks, enter writes them · esc
hint-copper = keys: { $track } track, { $net } net, { $pad } pad, shift back · { $name } by name · { $take }
hint-copper-select = space selects, shift space adds
hint-copper-click = space takes it
hint-copper-hold = g takes hold, arrows move it, g lets go
hint-zone = zone on { $layer }: drag a rectangle, or click corners then enter · esc
hint-measure = measure: point at a corner, an edge or a hole, click one thing, then another · esc
measure-distance = distance { $value }
measure-gap = edge to edge { $value }
measure-step = Δx { $x }, Δy { $y }
measure-length = length { $value }
measure-diameter = diameter { $value }
measure-radius = radius { $value }
measure-angle = angle { $value }
hint-near-start = near: click a part · esc
hint-near-pad = near: click the pad `{ $part }` belongs next to · esc
notice-no-route = no route: { $why }
notice-select-to-align = select two parts or more to align
notice-select-apart = select two parts or more, apart along the axis
notice-near-pad = near: now click the pad `{ $part }` belongs next to
notice-near-start = near: click a part, then a pad of another part
notice-track-start = track: click a pad or copper to start
notice-bundle-start = several tracks: click pads of two nets or more first
notice-bundle-layer = tracks side by side stay on their layer: end them and change it one by one
notice-track-pick = here is no track and no via
notice-no-via = no via can lead to { $layer } here
notice-nothing-to-write = nothing changes
notice-no-swap = nothing to swap: no exchange of the pins or gates that `swappable(..)` names makes the connections shorter
swap-saves = {$length} shorter
notice-zone-inside = zones are drawn on the top or the bottom layer
notice-name-taken = `{ $name }` is the name of another net here: join the two instead
copper-layers = Layers
copper-nets = Nets
copper-mixed = Mixed

copper-net = net { $name }
copper-pad = pad { $name }
focus-net = Focus: net { $name }
focus-wiring = Focus: { $path } wiring
focus-by = { $focus } · by { $by }
pointed = { $by } points at something. { $focus }
focus-end = End the focus (escape)
moved-aside = Drawn aside to make room for an open block, their stated positions stay: { $names }
moved-aside-more = Drawn aside to make room for an open block, their stated positions stay: { $names } and { $more } more
guide-at = Guide at { $axis } = { $at } { $unit }
guide-pin = Pin (locked, kept with the project's window)
guide-remove = Remove
guide-remove-all = Remove all guides
grid-step = Grid step
grid-dots = Dots
grid-lines = Lines
grid-show = Show the grid
grid-unit = Unit
grid-off = Grid off
snap-step = Snap step
section-x = Across X
section-y = Across Y
section-z = Across the height
section-off = Not cut
ruler-horizontal = Horizontal ruler
ruler-vertical = Vertical ruler
ruler-unit = Unit { $unit }: switch

## Files, forms and tables

file-gone = The file is gone.
file-generated = { $path } · written by the export, read only
file-of-dependency = { $path } · of a dependency, read only
file-menu-open = Open
file-menu-import-drawing = Import drawing…
file-menu-import-board = Import changes from mechanical design
file-reading = Reading the file…
file-not-shown = This file cannot be shown here
renderer-form = Form
renderer-tree = Tree
renderer-table = Table
renderer-image = Image
renderer-pages = Pages
renderer-one = This tab has one renderer
renderer-one-hint = Open a file with several renderers first, such as zap.toml.
export-clean = Make the fab folder
export-with-errors = Make the fab folder in spite of findings
export-made = Fab folder made
export-refused = No fab folder is made
export-findings = { $count ->
    [one] One finding is against the board.
   *[other] { $count } findings are against the board.
}
export-warnings = { $before } · { $count ->
    [one] one warning about what is made
   *[other] { $count } warnings about what is made
}
symbol-style-ansi = ANSI: zigzag resistors, triangular amplifiers
symbol-style-iec = IEC: resistors and amplifiers as boxes
document-review = Design review: schematic, layers, parts, checks
document-schematic = Schematic: framed sheets, title blocks, links between sheets
document-fab = Fabrication drawing: outline with dimensions, holes, stackup, layers
document-assembly = Assembly drawing: both sides, parts, not fitted ones, positions
document-page = Page { $page } of { $count }
document-laying-out = Laying out the document…
document-not-shown = The document cannot be laid out
document-errors = The document has errors
document-more-problems =
    { $count ->
        [one] 1 more problem
       *[other] { $count } more problems
    }
document-smaller = Smaller
document-larger = Larger
document-fit = Fit the width
document-save = Save as PDF…
document-saved = Saved
document-unsaved = The file was not saved
document-no-download = This page cannot offer a download
go-to-view-nothing = No view shows `{ $name }`
go-to-view-no-name = No name at the cursor
format-no-text = The project has no text `{ $path }`
format-syntax = `{ $path }` has syntax errors and stays as it is
format-already = `{ $path }` is formatted already
tree-keys =
    { $count ->
        [one] { $count } key
       *[other] { $count } keys
    }
tree-items =
    { $count ->
        [one] { $count } item
       *[other] { $count } items
    }
data-syntax = The file does not follow its format: { $reason }
data-path = The file has no place for this value: { $path }
data-value = The format cannot hold this value: { $value }
data-read-only = Files of this format are only shown.
problem-one-of = Must be one of { $known }
problem-text = Must be a text
problem-whole = Must be a whole number
problem-number = Must be a number
problem-bool = Must be true or false
problem-list = Must be a list
problem-table = Must be a table
problem-unknown-key = Not a known key
problem-no-variant = Fits no variant
form-no-format = Files of this format have no form.
form-no-schema = No schema is known for this file.
form-schema-unreadable = The schema cannot be read: { $error }
form-file-unreadable = The file cannot be read: { $error }
form-none = No form for this file
form-reading = Reading the schema…
form-help = Tab goes through the settings.
form-not-set = Not set
form-name = Name
form-name-of = Name of a new entry, { $label }
form-find = Find a setting
form-taken = There is one already
form-not-changed = { $path }: { $field } was not changed: { $error }
form-add-to = Add to { $label }
form-default = Back to the default
form-remove = Remove
form-section-unset = not set
form-section-entries =
    { $count ->
        [one] { $count } entry
       *[other] { $count } entries
    }
form-section-set = { $count } set
table-rows = Rows
table-count =
    { $count ->
        [one] { $count } row
       *[other] { $count } rows
    }
table-parts = Parts
table-alternates = Alternates
table-offers = Offers
table-boards = Boards
table-profile = Profile
table-snapshot = Snapshot
table-prices-of = Prices of
table-date = Date
table-sources = Sources
table-looked-up = Parts looked up
table-instance = Instance
table-manufacturer = Manufacturer
table-part-number = Part number
table-values = Values
table-package = Package
table-distributor = Distributor
table-layer = Supply layer
table-sku = SKU
table-unit-price = Unit price
table-currency = Currency
table-origin = Origin
table-why = Why
table-wanted = Wanted
table-stock = Stock
table-minimum = Minimum
table-price-breaks = Price breaks
table-lifecycle = Lifecycle
table-attributes = Attributes

## Git and proposals

vcs-added = added
vcs-changed = changed
vcs-moved = moved from { $from }
vcs-deleted = deleted
vcs-conflicted = in conflict
vcs-holds-conflicts = holds conflicts
vcs-holds-changes = holds changes
vcs-commit = commit { $commit }
conflicts-open = merge open
conflicts-count =
    { $count ->
        [one] { $count } conflict
       *[other] { $count } conflicts
    }
conflict-whole-file = the whole file
conflict-all-files = all files
diff-title = Compare revisions
diff-from = Older state
diff-to = Newer state
diff-from-context = Context of the older state
diff-to-context = Context of the newer state
diff-place = Shown sheet or board
diff-layer = Copper layer
diff-separator = Width of the older state
diff-list-height = Height of the pictures
diff-now = Working tree
diff-last-commit = Last commit (HEAD)
diff-shown-context = Shown context
diff-every-layer = All layers
diff-overlay = Overlay
diff-beside = Side by side
diff-comparing = Comparing…
diff-none = No comparison
diff-same = No difference
diff-changes = Changes
diff-count =
    { $count ->
        [one] { $count } change
       *[other] { $count } changes
    }
diff-position = { $at } of { $count }
diff-prev = Previous change
diff-next = Next change
diff-with-solved = Also { $count } only solved anew
diff-all = All
diff-parts = Parts
diff-nets = Nets
diff-bom = BOM
diff-layout = Layout
diff-kind = Change
diff-subject = What
diff-name = Name
diff-details = Difference
diff-layers = Layers
diff-added = added
diff-removed = removed
diff-moved = moved
diff-changed = changed
diff-renamed = renamed
diff-supply = other part to buy
diff-solved = solved anew
diff-part = Part
diff-net = Net
diff-board = Board
diff-placement = Place on the board
diff-copper = Copper
diff-symbol = Place on the sheet
diff-what-component = component
diff-what-parts = parts
diff-what-fitted = fitted
diff-what-footprint = footprint
diff-what-part = part
diff-what-order-number = order number
diff-what-unit-price = unit price
diff-what-quantity = quantity
diff-what-designator = designator
diff-what-path = path
diff-what-pins = pins
diff-what-pins-joined = pins joined
diff-what-pins-left = pins left
diff-what-name = name
diff-what-parts-added = parts added
diff-what-parts-removed = parts removed
diff-what-outline = outline
diff-what-layers = layers
diff-what-position = position
diff-what-rotation = rotation
diff-what-side = side
diff-what-mirror = mirrored
canvas-diff = Both states in one picture
canvas-diff-before = Older state
canvas-diff-after = Newer state
merge-conflicts = Merge conflicts
merge-text-for = Text for { $what }
merge-absent = not there
merge-undecided = not decided
merge-chosen-ours = ours
merge-chosen-theirs = theirs
merge-chosen-both = both
merge-chosen-text = edited
merge-row = { $what } in { $file }, { $chosen }
merge-ours = Ours
merge-theirs = Theirs
merge-both = Both
merge-edit = Edit
merge-before = Before
merge-nothing = Nothing to decide: the changes do not touch each other.
merge-progress = { $decided } of { $total } decided
merge-staging = Staging…
merge-resolve = Resolve and stage
merge-settled = The files are written and staged. Commit the merge with Git.
merge-none = No merge conflicts
merge-none-hint = When a merge of Git stops at a conflict, it is settled here.
merge-others = Settle these files with another tool:
merge-help = O takes ours, T theirs, B both, E edits the text. Tab goes to Resolve and stage.
merge-stopped = Git stopped a merge: { $conflicts }
merge-stopped-hint = Settle it under View: Merge Conflicts, or by a click on it in the status bar.

## WebAssembly modules

modules-title = WebAssembly modules
modules-from = From { $id }
modules-own = In this project
modules-waiting =
    { $count ->
        [one] { $count } module waits for trust
       *[other] { $count } modules wait for trust
    }
modules-waiting-hint = The design is not built without them. Decide under View: WebAssembly Modules, or by a click on it in the status bar.
modules-waiting-show = { $modules }, show
modules-trusted = Trusted
modules-personal = Preview only
modules-changed = Changed, not trusted
modules-new = New, not trusted
modules-missing = Missing or another file
modules-bytes =
    { $count ->
        [one] { $count } byte
       *[other] { $count } bytes
    }
modules-no-file = there is no such file
modules-trust-personal = Preview only
modules-trust-personal-name = Run for a preview on this machine: { $title }
modules-trust-project = Trust for the project
modules-trust-project-name = Trust for the project: { $title }
modules-none = No WebAssembly modules
modules-none-hint = Modules that an `extern` declaration names are listed here.
modules-about = A module computes a part of the design from the values it is given and reaches nothing else. Trust for the project is written to zap.toml, and everybody builds with it. A preview is for this machine, and nothing is exported from it.
proposal-disk = a change on disk
proposal-more = and { $count } more
proposal-asks = asks for a decision
proposal-conflict = someone else changed the same first
proposal-undo = the undo would take back a later change
proposal-unparseable = waits until the file parses
proposal-new = { $what }: new, { $value }
proposal-removed = { $what }: removed
proposal-accept = Accept
proposal-reject = Reject

## Dialogs

insert-place = Place
insert-search = Search parts
insert-search-hint = Search parts: resistor, capacitor, rp2040…
insert-help = Ctrl-Enter places it: the next click on the sheet puts it down.
insert-packages = Choose…
similar-title = Find similar parts
similar-title-parts = Edit parts together
similar-help = Like { $name } in what is ticked. Ctrl-Enter writes the value for all of them.
similar-help-parts = One value for all selected parts. Ctrl-Enter writes it.
similar-same-component = Kind
similar-same-value = Value
similar-same-footprint = Footprint
similar-same-meaning = Purpose
similar-same-module = Same block
similar-param = Parameter
similar-value = New value
similar-asking = Looking…
similar-count = Parts: { $count }
similar-more = and { $count } more
similar-from-default = from a default, stays
similar-computed = calculated, stays
similar-stays = These keep their value: { $defaults } from a default, { $computed } calculated.
similar-select = Select them
similar-edit = Change { $count }
similar-notes = Not everything was changed as listed
moves-alone = Only this part moves, not the same one in other copies
similar-no-part = No part is selected
similar-no-part-hint = Select a part on the schematic or the board first.

## Forms of an order

fix-set = { $param } { $value }
fix-parts = Choose the Parts…
fix-by-hand = Solder { $parts } by Hand
fix-write = Write `{ $text }`
fix-delete = Delete it
order-title = Who makes the boards
order-help = The design rules of the fab hold from now on, and the files are made for it.
order-fab = Fab
order-fab-plain = { $by }, { $layers } layers
order-fab-kind = { $by }, { $kind }, { $layers } layers
order-quantity = Boards
order-quantity-wrong = How many boards? Write 5, or 5 | 50 to compare.
order-assembled = The fab puts the parts on, too
order-by-hand = Soldered by hand: { $parts }
order-set = Set
order-no-fab = Choose a fab first.
order-not-assembled = No assembly service of this fab is known.
order-own-stages = The stages were written by hand: change them in the code.
solve-title = Pin results
solve-help = The solvers' results as they would be now. Pinned, they stay until what they were made for changes; the order is made from them.
solve-what = Results
solve-board = Board: places, copper, numbers
solve-parts = Parts to buy
solve-sheets = Schematic sheets
solve-place = Places
solve-route = Copper
solve-designators = Numbers of the parts
solve-panel = Panel
solve-result = { $what }: { $changed } of { $items } change
solve-open = { $item }: open, { $why }
solve-fetched = The offers are up to date.
solve-fetching = Asking the distributor…
solve-running = Solving…
solve-refused = Nothing can be pinned: { $why }
solve-as-pinned = Everything is pinned as it is.
solve-ready = These changes are not pinned yet.
solve-fresh = From scratch
solve-fetch = Fetch offers
solve-pin = Pin
choose-title = Package of { $names }
choose-help = Packages in which a part with these values is made, those in stock first.
choose-packages = { $count ->
    [one] One package fits.
   *[other] { $count } packages fit.
}
choose-no-value = No part has exactly this value. These come nearest:
choose-nothing = No known part has what is asked for.
choose-value = Change the value to { $value }
choose-offer = { $size }  ·  { $about }  ·  { $sku }, { $stock } in stock, { $price }
choose-no-offer = { $size }  ·  { $about }  ·  no offer fetched
add-part-hint = A new `{ $name }` in the root component, named:
add-port = Add port
add-port-hint = A port of the root component (a Net).
add-port-name = Name (vin, gnd)
add-net = Add net
add-net-hint = A net inside the root component.
add-check = Add check
add-check-about = A condition the design must meet (an assert).
add-check-condition = Condition
add-check-hint = Condition (r1.value <= 10kΩ)
add-value = Value, optional
add-value-hint = Value (10kΩ ± 1%), optional
prompt-rename = Rename { $name }
prompt-rename-net = Rename net { $net }
prompt-rename-hint = Every reference follows: the source, the schematic and the layout file.
prompt-label = Label net { $net } as
prompt-label-hint = name, input, output, bidir, power or ground: how its labels are drawn.
prompt-name-net = Name the net of { $pin }
prompt-name-net-hint = Declares `net <name>` and connects it: the net is drawn with this name.
prompt-join-nets = Join { $net } with { $name }?
prompt-join-nets-hint = Another net has this name. Joining connects the two and writes the connection into the source.
prompt-join-nets-hint-here = Another net goes by this name here. Joining connects the two and writes the connection into the source.
prompt-join-nets-answer = Join
prompt-zone = Zone for net
prompt-zone-hint = The net the zone pours copper for (`gnd`), on the layer the zone tool is on.
prompt-outline = Board outline
prompt-outline-hint = Width, height and corner radius, centered on the board as it is: `40mm 30mm 1mm`.

import = Import
import-title = Import drawing or picture
import-about = A DXF or SVG file, or the ink in a PNG or JPEG picture, becomes a shape of the design; the source names the file.
import-file = File
import-none = No DXF, SVG, PNG or JPEG file in the project
import-choose = Choose file…
import-chooser = The file dialog
import-copied = { $name } (will be copied into the project)
import-part = Part
import-part-of = Part of the drawing
import-all = Everything shown
import-layer = Layer { $name }
import-group = Group { $name }
import-object = Object { $name }
import-block = Block { $name }
import-hidden = { $part } (hidden)
import-size = Size
import-size-own = As the file states
import-size-unit = Length of one unit
import-size-fit = Fit into a box
import-length = Unit or box
import-length-hint = 1mm, or 12mm 6mm for a box
import-unit = Unit
import-box = Box
import-as = Import as
import-as-symbol = Symbol line
import-side = Side
import-top = Top
import-bottom = Bottom
import-draw = Draw
import-draw-painted = Areas as painted
import-draw-closed = Areas inside the outlines
import-draw-lines = Lines
import-at = Position
import-width = Line width
import-width-hint = The usual one
import-net = Net
import-net-hint = None: a logo without a net
import-symbol = Symbol
import-symbol-hint = The symbol it belongs to
import-name-symbol = Name the symbol the line belongs to.
import-preview = Preview, { $size }
import-preview-none = Preview, no drawing
import-extent = { $size }, one unit is { $unit }
import-extent-picture = { $size }, one pixel is { $unit }
import-picture-width = Picture width
import-trace = Trace
import-trace-outline = Outlines of the ink
import-trace-centerline = Centre lines of the strokes
import-trace-halftone = Halftone, for photographs
import-threshold = Threshold, %
import-invert = Bright is ink
import-tolerance = Tolerance
import-tolerance-hint = From the size of a pixel
import-min-area = Smallest area
import-min-area-hint = 0.05mm2; all by default
import-pitch = Dot pitch
import-smallest = Smallest dot
import-angle = Angle, °
import-no-width = Say how wide the picture becomes (`15mm`).
import-not-trace = `{ $text }` is no way to trace; there are outline, centerline and halftone
import-not-percent = `{ $text }` is no brightness from 0 to 100 percent
import-not-area = `{ $text }` is no area (`0.05mm2`)
import-not-angle = `{ $text }` is no whole number of degrees
import-of-drawings = a picture has no `{ $name }`, only a DXF or SVG file
import-of-pictures = `{ $name }` is about pictures (PNG, JPEG)
import-more =
    { $count ->
        [one] … and { $count } more remark
       *[other] … and { $count } more remarks
    }
import-cut = The preview leaves out a part of this large drawing.
import-sending = Importing…
import-file-unsent = The file could not be sent.
import-unsent = The statement could not be sent.
import-no-drawing = { $name } is no DXF, SVG, PNG or JPEG file
import-too-large = { $name } is larger than { $most } MB; copy it into the project's directory instead
import-over = the file is larger than { $most } MB
import-no-reader = the browser reads no files
import-unread = the browser could not read the file
import-no-chooser = the page has none
import-not-length = `{ $text }` is no length (`1mm`)
import-not-size = `{ $text }` is no width and height (`12mm 6mm`)
import-not-position = `{ $text }` is no position (`10mm 5mm`)
import-many-lines = a name has one line
import-two-sizes = a drawing has the size of its unit or that of a box, one of the two
import-not-side = `{ $text }` is no side; there are top and bottom
import-no-side = an import as `{ $target }` has no side
import-net-off-copper = only copper has a net
import-net-of-lines = copper with a net is an area, not lines
import-not-drawn = `{ $text }` is no way to draw; there are painted, closed and lines
import-not-target = a drawing becomes an outline, silkscreen, copper or symbol, not `{ $text }`
import-board-title = Import changes from mechanical design
import-board-proposed = Changes from mechanical design
import-board-proposed-hint = They wait as a proposal, which also names what is not taken over. Accept or reject it in the session panel.
import-board-nothing = The file changes nothing
import-board-failed = The file was not imported
import-board-one-file = either `path` or `data` names the file
import-board-not-base64 = `data` is no base64
## The workspace

workspace = Workspace
tools = Tools
tools-views = Views
tools-design = Design
tools-view = View tools
tools-pointer = Pointer tools
tools-more = More tools
tools-selection = Selection
tools-canvas = Grid and zoom
tools-focus = Focus
tools-beside = Code
tools-layer = Layer
tools-track = Track
tools-copper = Copper colors
tools-align = Align
tools-routing = Routing and outline
tools-look = Look from
tools-section = Section
tools-explode = Exploded view
tool-check = Check
tool-theme = Toggle theme
tool-language = Switch to Chinese
sheet = Schematic sheet
sheet-main = Main sheet
sheet-named = Sheet { $name }
context = Context
context-none = no context
place = Instance
place-none = instance
place-alone = { $name } on its own
designators = Designators shown
designators-print = Designators: printed
designators-assembly = Designators: assembly
designators-print-of = { $context }: printed
designators-assembly-of = { $context }: assembly
status-connecting = connecting…
status-revision = revision { $revision }
status-disconnected = disconnected
status-findings = Findings: { $errors }, { $warnings }
status-checking = checking rules…
status-branch = { $branch }, { $count } changed
status-conflicts-show = { $conflicts }, show
status-proposals =
    { $count ->
        [one] { $count } proposal
       *[other] { $count } proposals
    }
status-track = track { $name }
status-unrouted = { $count } unrouted
status-layout-conflicts =
    { $count ->
        [one] { $count } layout conflict
       *[other] { $count } layout conflicts
    }
status-layer = layer { $layer }
status-agents = agents: { $url }
status-server = server: { $host }
check-finished = Check finished
check-counts = { $errors }, { $warnings }
check-failed = Check failed
tests-running = Running the tests…
tests-passed = Tests passed
tests-not-passed = Tests did not pass
tests-undecided = Tests undecided
tests-none-ran = No test ran
tests-none = No tests
tests-none-hint = The project has none: `test Name for Module {"{ .. }"}`
tests-count-passed = { $count } passed
tests-count-failed = { $count } failed
tests-count-not-run = { $count } not run
tests-count-undecided = { $count } undecided
tests-and = { $before }, { $count }
# The counts, then the first test that did not pass.
tests-first = { $counts }: { $name }
kept = Your change is kept as a proposal
kept-hint = Someone else changed the same meanwhile. Accept or reject it in the session panel.
refused = The editor server refused
open-failed = The file cannot be shown
disconnected = Disconnected
disconnected-toast = Disconnected from the editor server
disconnected-hint = The editor server closed the connection; changes are not sent.
disconnected-hint-return = The editor server closed the connection; changes are not sent. Click or press a key to come back.
read-only = Read only
read-only-hint = You may view this session, not change it.
split-one = This pane has one tab
split-one-hint = A split moves the active tab to a new pane; open a second one here first.

## The log

log-writer = writer
log-viewer = viewer
log-joined = joined { $project } as { $name } ({ $role })
log-synced = synced at revision { $revision }
log-revision = revision { $revision }: { $by }
log-fault = server fault ({ $code }): { $message }
log-resync = out of step; resubscribed
log-refused = refused ({ $code }): { $message }
log-disconnected = disconnected: { $reason }
log-latency = edit to screen: { $what } at revision { $revision } in { $total } ms ({ $reply } ms to the reply)
log-no-focus = no net or wired instance `{ $target }`
log-text-merged = { $path }: someone else changed the text you were editing; both changes are kept, yours just after theirs: check the spot
log-outline = `{ $text }` is not `width height radius`
command-changes-nothing = `{ $id }` changes nothing in the design
command-found-nothing = `{ $id }` found nothing to change: the view shows no such object, or it is locked
commanded = { $by }: { $command }
log-bench = bench: `{ $instance }` is not on the board
log-layout-unsaved = the window arrangement was not saved: { $error }
log-language-unsaved = the language was not saved: { $error }
cause-text = text by { $by }
cause-operation = { $names } by { $by }
cause-undo = undo by { $by }
cause-redo = redo by { $by }
cause-accept = proposal of { $author }, accepted by { $by }
cause-proposals =
    { $count ->
        [one] { $count } open proposal
       *[other] { $count } open proposals
    }
cause-disk = changed on disk
cause-git = changed by Git (checkout, reset or pull)
cause-views = views drawn and findings checked
cause-board = board laid out
cause-rules = design rules checked
cause-tests = tests ran
cause-date = a new day began
cause-modules = WebAssembly modules changed
cause-asset = file of the design read

## The panel that tries a STEP file on a part
cause-build = another build chosen by { $by }
cause-designators = other designators chosen by { $by }

fit-title = 3D model of { $part }
fit-search = Search STEP files
fit-search-hint = Search STEP files of the project
fit-more = { $count } more: narrow the search
fit-no-file = The project has no such .step or .stp file.
fit-importing = Importing { $path }…
fit-previous = Previous
fit-next = Next
fit-use = Use this placement
fit-placement = Placement { $at } of { $of }
fit-pins = Pins on { $matched } of { $pads } pads of { $footprint }
fit-pins-extra = Pins on { $matched } of { $pads } pads of { $footprint }, { $extra } beside them
fit-no-pins = No side fits the pads: choose the one that lies on the board
fit-seat = Rests on: { $on }, { $size }
fit-on-contacts = contacts
fit-on-housing = housing
fit-on-lowest = lowest point
fit-pose = Turned { $turn }, at { $at }
fit-no-part = No part is selected
fit-no-part-hint = Click the part on the board or in the outline, then run the command again.
log-not-numbers = `{ $name }` is not three numbers: `{ $text }`
## The desktop's project picker and the browser page

open = Open
open-title = Open a project
open-path = Path to a project directory
open-folder = Open folder…
open-project = Open project
open-recent = Recent projects
open-recent-none = No recent projects
menu-quit = Quit { $name }
page-no-address = the page has no address
page-unreachable = the editor server is not reachable or does not know this browser; run `zap edit --web` in the project for a new link
page-closed = closed (code { $code })

# What the engine says (`zap_protocol::phrases`), in its own words.

## What the page of a part notes
said-part-not-found = not found: { $what }
said-part-unfit = does not fit: { $what }
said-part-lost = not carried over: { $what }
said-part-broken-why = it does not compile by itself: { $why }
said-part-broken = it does not compile by itself
said-part-unpackaged = it states no package, so there is no land pattern yet
said-part-model-away = the 3D model { $name } (its library is not here)
said-part-model = the 3D model { $name }
said-part-footprint = the footprint { $name }
said-part-which = the land pattern: the symbol names none. There are { $names }: add one too, for `package: Custom(..)`
said-part-pin-open = the pin { $pin } has no pad
said-part-pad-open = the pad { $pad } has no pin
said-part-symbol = symbol `{ $name }`: { $what }
said-part-land = footprint `{ $name }`: { $what }
said-part-symbol-texts = the texts in the drawing are left out
said-part-symbol-low = the signs of pins that are active low are left out
said-part-symbol-signs = a box shows no signs of inverted pins and clocks
said-part-symbol-units = its units are drawn as one box
said-part-symbol-lines = it is a box with the names of its pins; the lines in it are left out
said-part-symbol-pins = two of its pins meet at one place of the grid of 2.54 mm; it is drawn as a box
said-part-land-area = it has an area to keep free or to fill; that is left out
said-part-land-text = a text on its silkscreen is left out
said-part-land-edge = it draws an edge of the board; that is left out
said-part-land-drawing = a `{ $kind }` on { $layer } is left out
said-part-land-copper = it draws copper on { $layer }; that is left out
said-part-pad-shape = { $pad } has a shape that no pad here has; it is drawn as its anchor
said-part-pad-ring = { $pad } is an unplated hole with a copper ring; the ring is dropped
said-part-pad-side = { $pad } has copper on one side of a plated hole; it gets it on both
said-part-pad-unnumbered = an unnumbered pad
said-part-pad = pad { $number }
said-part-model-scaled = the model of `{ $name }` is scaled; it is left out
said-part-model-stands = `{ $name }` does not say how its 3D model stands; it is taken { $how } (`zap model --on` finds its place on the pads)
said-part-model-drawn = as it is drawn
said-part-model-tilted = with y up, as SnapMagic draws them
## What is paid for
said-boards-to = { $count } boards to { $who }
said-boards-from = boards from { $from } to { $who }
said-your-parts = your parts to { $who }
said-not-chosen = parts not chosen yet: { $parts }
said-and-more = { $names } and { $count } more
said-boards = boards
said-boards-special = boards, special offer
said-boards-engineering = boards with engineering and test
said-engineering = engineering
said-film = film
said-hasl = lead-free HASL
said-assembly = assembly
said-test = test
said-shipping = shipping
said-setup-economic = setup, economic assembly
said-setup-standard = setup, standard assembly
said-setup = setup
said-stencil = stencil
said-feeders-extended = feeders for extended parts
said-feeders = feeders
said-fixtures = fixtures
said-packing = packing
said-rails = rails or panel
said-designs-assembly = assembly of further designs
said-designs = further designs
said-joints-smt = SMT joints
said-joints-hand = hand-soldered joints
said-labour = hand-soldering labour
said-xray = X-ray inspection
said-large = large board
said-confirm = confirming the placement
said-order = order
said-parts-unique = unique parts
said-parts-smd = SMD parts
said-parts-fine = fine-pitch parts
said-parts-tht = through-hole parts
said-parts-placed = parts placed
said-joints = joints

## How a price comes about
said-per-unique-extended = { $usd } per unique part that is not basic or preferred
said-per-unique = { $usd } per unique part
said-per-side = { $usd } per side
said-per-design-side = { $usd } per design and side
said-per-design = { $usd } per design
said-per-joint = { $usd } per joint
said-if-asked = { $usd } if you ask for it
said-least-board = at least { $usd } a board
said-least-for = at least { $usd }, for { $what }
said-tiers = { $first } down to { $last } each
said-each = { $usd } each
said-above = above { $area } cm²
said-up-to-range = { $low } .. { $high } for up to { $count } boards
said-up-to = { $usd } for up to { $count } boards
said-usd-for = { $usd } for { $count } boards
said-for-boards = for { $count } boards
said-between = between the prices of { $less } and { $more } boards
said-per-area = { $usd } per m² × { $area } m²
said-per-board-area = { $usd } per cm² × { $area } cm² of one board
said-from-table = from a table by size and quantity, { $area } cm²
said-and-least = { $rule }, at least { $usd }
said-shelf-minimum = { $count } more from the shelf; minimum order, { $left } left over
said-shelf = { $count } more from the shelf
said-minimum = minimum order, { $left } left over
said-express = express, { $kg } kg

## Why there is no price
said-no-list = there is no price list of { $who }
said-no-list-write = there is no price list: write { $what }
said-test-described = { $who } prices a test only by its description
said-no-flexible = the price list of { $who } has no flexible boards
said-list-ends = the price list of { $who } ends at { $count } boards
said-no-such-board = the price list of { $who } has no such board
said-layers-only = the price list of { $who } has boards of { $layers } layers
said-no-finish = the price list of { $who } has no price for the finish { $finish }
said-no-size = the table of { $who } has no board of { $area } cm²
said-own-boards = nothing says what own boards cost
said-no-freight = no price list says what { $who } pays for shipping
said-freight-ends = the shipping table ends below { $kg } kg
said-no-part = no part is chosen: run { $command }
said-no-offer = no offer has a price
said-no-rate = the context has no rate for { $currency }: { $rates }
said-panel-unknown = standard assembly needs { $mm } mm a side; what a panel costs, only a quote with files tells
said-designs-unknown = what several designs on one panel cost more, only the calculator of { $who } tells

## What makes it dear
said-extended = { $count } parts are not basic or preferred: each that can be replaced by one saves { $usd }
said-both-sides = parts on both sides: one side can be assembled at the economic price up to 50 boards
said-more-boards = more than { $count } boards are assembled the standard way
said-stated-standard = the stage states the standard service; the economic one costs less for this board
said-panel = put several boards on a panel: they also share the least charge per board
said-scored = the economic service takes no panels with V-scores: tabs cost less to assemble
said-own-panel = a panel of your own: small orders have a special price for single boards only
said-by-hand = { $count } through-hole parts are soldered by hand
said-hidden = parts with their joints under the body: { $count } a board
said-fine = { $count } fine-pitch parts: without any, up to { $boards } boards cost { $usd } instead of { $fine }
said-fine-dear = a part with a fine pitch costs more to place than any other
said-side = a side of { $long } mm: up to { $mm } mm small orders have a special price
said-enig = ENIG: lead-free HASL costs less where no part needs a flat finish
said-layers = { $count } layers: two cost less where the routing fits
said-holes = holes of { $mm } mm: below 0.3 mm { $who } may move the board into a dearer class
said-minimum-order = the minimum order of { $usd }: the work alone comes to { $sum }, more boards cost little
said-pieces = { $count } pieces have to be ordered for { $needed }: a part with a smaller minimum order costs less

## What is assumed, and what nobody compared
said-shipping-out = shipping to you, duties and taxes are not in it
said-taxes-out = duties and taxes are not in it
said-weight = the weight of the boards without their parts
said-hasl-open = lead-free HASL: the design states no finish
said-hasl-same = lead-free HASL costs what HASL with lead does at { $who }
said-usual = FR-4, 1.6 mm, green mask, white print, single boards without a panel
said-usual-panel = FR-4, 1.6 mm, green mask, white print, a panel of your own as one board
said-no-small = no part is smaller than 0402
said-fewest = { $count } boards are the fewest that are assembled
said-class-unknown = parts without a class in the library are extended
said-reviewed = PCBWay reviews the final price, and names that of the parts only for a parts list
said-own-test = own work at the test is not priced
said-own-soldering = own soldering is not priced: the stage has no { $field }
said-no-spares = no spare parts for what the feeders lose
said-published = a published fee: a quote to compare with needs the files of a board
said-one-side = parts on both sides are priced as on one
said-few-quotes = few quotes were read for it, and none to compare with
said-stock = the offer had fewer pieces in stock than needed
said-freight = freight changes with place and day: the table is of express parcels to the United States
said-copper = { $um } µm copper is priced as 35 µm
said-thickness = { $mm } mm thickness is priced as 1.6 mm
said-hole = a hole of { $mm } mm is priced as 0.3 mm

## What a drawing holds that is not taken over as it is
said-times = { $what } ({ $count }×)
said-unit-unknown = the file has the unknown unit number { $code }; it is read as millimetres
said-unit-inches = the file names no unit; it is read as inches, by its measurement setting
said-unit-mm = the file names no unit; it is read as millimetres
said-unit-pixels = the file names no size; its units are read as pixels of 1/96 inch
said-style-transforms = transforms in a style are not applied
said-style-rules = style rules other than by element, class and id are not applied
said-picture-dark = nothing in the picture is darker than the threshold
said-picture-bright = nothing in the picture is brighter than the threshold
said-picture-dots = no dot is as large as the smallest
said-picture-cell = a cell of the halftone has no room for its smallest dot and as much of a gap
said-picture-crowded = the halftone has more than { $count } dots; make its pitch larger
said-picture-large = the picture has more than { $count } million pixels; make it smaller
said-picture-edges = the edges in the picture have more than { $count } points
said-picture-unread = the picture cannot be read: { $why }
said-texts-paths = texts are left out; turn them into paths
said-images = images are left out
said-clipping = clipping is not applied
said-masks = masks are not applied
said-transform = a transform cannot be read and is not applied
said-use = a { $element } names nothing in this file
said-path = a path is wrong; it is drawn up to there
said-dashes = dashed lines are drawn without gaps
said-mean-width = lines under a transform that is not uniform have their mean width
said-meshes = meshes are left out
said-splines = splines with wrong numbers are left out
said-texts = texts are left out
said-dimensions = dimensions are left out
said-polylines = polylines that change their width have the largest one everywhere
said-hatches = hatches with a pattern are left out
said-left-out = { $what } is left out
said-block-missing = the block { $name } is not in the file
said-block-itself = the block { $name } contains itself
said-blocks-large = blocks that are too large to be read on their own

## Why there is no route
said-blocked = every way between the two is blocked
said-too-large = the board is too large to search: { $cells } cells
said-outside = an end lies outside the board
said-waiting = nobody has asked for a route since the ends changed
said-by-teardrops = this teardrop is made by the statement at { $place } and follows its track: drag the track
said-by-fence = this via is made by the fence at { $place }: change that statement, or draw a track here and the via makes way
said-by-stitching = this via is made by the stitching at { $place }: change that statement, or draw a track here and the via makes way

## What a change is for
said-change-quote = quote { $context }
said-change-merge = settle merge conflicts
said-change-trust = trust { $modules }
said-change-pin = pin what was arranged
said-change-lock = write the lock
said-change-part = take { $part } from { $source } into the project
said-change-mechanical-less = mechanical design ({ $file }) changes { $what }. Not taken over: { $left }
said-change-mechanical = mechanical design ({ $file }) changes { $what }
said-change-undo = undo { $what }
said-change-redo = redo { $what }

## What mechanical design changed, and what of it is not taken over
said-mech-nothing = nothing in the design
said-mech-outline = the outline
said-mech-place = the place of { $part }
said-mech-hole-new-plated = a new plated hole of { $d } at { $at }, whose net is still to be stated
said-mech-hole-new = a new hole of { $d } at { $at }
said-mech-area-gone = the area { $name } is gone
said-mech-area-new = a new area { $name }
said-mech-part-new = the part { $name } is new; add it to the circuit
said-mech-part-gone = the part { $name } is gone; remove it from the circuit if it is not needed
said-mech-part-unplaced = the part { $name } has no place in the file
said-mech-hole-owned = the hole { $name } belongs to a part and moves with it
said-mech-hole-width = the hole { $name } is { $d } wide now; its statement does not say the width itself
said-mech-hole-gone = the hole { $name } is gone; remove its part if it is not needed
said-mech-area-other = { $name } is about another side or other things now
said-mech-area-unknown = { $name } limits something the design has no statement for
said-mech-area-inside = { $name } is an area to stay inside of, which the design has no statement for
said-mech-keepout = a keep-out on { $name } layers has no statement
said-mech-section = the file has a section { $name }, which is not read
said-mech-unit = the unit { $name } is unknown; its numbers are taken for millimetres
said-mech-rejected = the other side rejects the change of { $name }
said-mech-open = an outline of { $name } is not closed; it is left out
said-mech-areas = { $name } has several areas; only the first is read
said-mech-boards = the file has several boards or layers of one; the first is read
said-mech-curve-kind = a curve of the kind { $name }
said-mech-curve = the curve { $name }
said-mech-item-kind = an item of the kind { $name }
said-mech-shape = a shape that does not say what it is
said-mech-item-deep = an item inside of too many others
said-mech-hole-wide = the hole { $name } to { $d }
said-mech-hole = the hole { $name }
said-mech-area = the area { $name }

## What a test measured
said-test-time-out = `{ $name }` is { $time }, and the run ends at { $end }
said-test-corners-most = over { $count } corners of its tolerances (k = { $k }, the { $rest } numbers of least influence move as one) the value is { $low } to { $high }
said-test-corners = over the { $count } corners of its tolerances (k = { $k }) the value is { $low } to { $high }
said-test-tolerances = over all tolerances the value is { $low } to { $high }
said-test-gain = `{ $net }` has a gain of { $gain } and a phase of { $phase } at { $frequency }
said-test-samples-against = { $count } of { $all } samples do not hold; this is sample { $number }, in which farthest from the middle are: { $numbers }
said-test-worst-typical = no worst case is known of what has only a typical value: { $numbers }
said-test-in-corner = in the worst corner { $why }
said-test-dropout = at { $time } the regulator `{ $name }` has { $volts } at its input `{ $input }` and needs { $need }
said-test-limit = at { $time } the regulator `{ $name }` gives its limit of { $limit } and that is not enough yet
## What a simulation takes for granted
said-note-samples = { $count } samples with seed { $seed }, each number evenly from its range
said-note-typical = only a typical value is stated, and that is simulated: { $numbers }
said-note-ideal = no series resistance is stated and none is simulated: { $parts }
said-note-none = not stated, taken as none: { $numbers }
said-note-held = `{ $net }` is at { $volts } from the start: `{ $part }` provides it and has no model
said-note-source-out = the source `{ $name }` is left out: others hold its nets already
said-note-maker = `{ $part }` has the model `{ $name }` of its maker from { $origin } ({ $file }), licence: { $licence }
said-note-checked = models of `std::model` with values checked against the datasheet of the part: { $parts }
said-note-unchecked = models of `std::model` with values nobody checked against a datasheet: { $parts }
said-note-parts = parts without a model, not simulated: { $parts }
said-note-pins = pins without a model, not simulated: { $parts }
said-note-uncounted = the voltage of `{ $net }` does not count the current of { $pins }
said-note-rests-if = the operating point is only true if { $condition }
said-test-rests-not = the operating point is not the real one: { $condition }
said-condition-headroom-open = { $part } regulator { $from } -> { $to }: input above output { $need } V is not proven: { $have }
said-condition-headroom = { $part } regulator { $from } -> { $to }: input above output { $need } V does not hold: { $have }
said-condition-current-open = { $part } regulator { $from } -> { $to }: output current { $need } A is not proven: { $have }
said-condition-current = { $part } regulator { $from } -> { $to }: output current { $need } A does not hold: { $have }
said-model-open-typical = { $part } has no model: its { $quantity } has no bounds (typically { $typical }), { $place }
said-model-open = { $part } has no model: its { $quantity } has no bounds, { $place }
said-model-conflict = { $net } is provided at voltages that exclude each other: { $places }
said-model-loop-at = { $part } is left out: other sources already hold its nets, { $place }
said-model-loop = { $part } is left out: other sources already hold its nets
said-model-supply = a supply
said-model-root = the root
## Why a test has no answer
said-test-no-model = no model: the voltage of `{ $net }` depends on { $parts }. What a part does is stated with the facts of `std::model`
said-test-unbounded = { $part } (its { $quantity } has no bounds)
said-test-only-typical = no model: the voltage of `{ $net }` depends on what `{ $part }` takes, and only a typical value of that is known, no bound
said-test-nothing-at = no model: `{ $net }` has no voltage, as nothing with a model connects it to the circuit (on it: { $parts })
said-test-nothing = no model: `{ $net }` has no voltage, as nothing with a model connects it to the circuit
said-test-no-return = no net means `Return`, so there is nothing to measure a voltage against
said-test-unknown = the voltage of `{ $net }` is { $why }
said-unknown-model = unknown: nothing with a model is connected
said-unknown-floating = unknown: nothing holds it to a net that means `Return`
said-unknown-singular = unknown: the equations have no single solution
said-unknown-range = unknown: the tolerances are too wide to state a bound
said-test-no-simulator = this test needs a simulator and there is none: { $why }
said-test-without-simulator = this program was started without one
said-test-no-result = the simulator gave no result: { $why }
said-test-no-points = the simulator gave a result without points
said-test-not-electrical = `{ $net }` is no electrical net
said-test-unknown-here = this asks for something that a test does not know
said-test-value-unknown = the value of `{ $name }` is not known
said-test-no-bounds = `{ $name }` has no bounds: a run needs a number
said-test-one-value = `{ $name }` is one value, this is { $value }
said-test-argument-net = `{ $name }` is no net of the design
said-test-supply = `supply` is a list of ramps
said-test-ramp-nowhere = a ramp is at no net of the design
said-test-files = files cannot be read here
said-test-model-missing = the model of `{ $part }` is missing: there is no file `{ $file }`
said-test-no-subcircuit = `{ $file }` has no subcircuit `{ $name }`
said-test-model-pins-both = the model `{ $name }` does not fit `{ $part }`: no net is stated for its pin `{ $pins }`; it has no pin `{ $unknown }`
said-test-model-pins = the model `{ $name }` does not fit `{ $part }`: no net is stated for its pin `{ $pins }`
said-test-model-empty = the model `{ $name }` does not fit `{ $part }`: it has no pins
said-test-model-no-pins = the model `{ $name }` does not fit `{ $part }`: it has no pin `{ $pins }`
said-test-no-run = this is the result of no run
said-test-no-course = this is the course of no net: write `r.v(net)`
said-test-v-in-time = `v` is about a course in time; ask `gain` or `phase` of a frequency response
said-test-ac-in-time = a frequency response has no course in time
said-test-ac-only = `{ $name }` is about a frequency response: `ac(..)`
said-test-frequency-out = { $frequency } is outside the frequencies of the run
said-test-worst-bounds = `worst_case` is about a number with bounds
said-test-worst-number = `worst_case` is about a number
said-test-no-argument = `{ $call }` has no argument `{ $name }`
## Whose number it is
said-owner-ramp = ramp of `{ $net }`
said-owner-load = load on { $net }
said-owner-source = source on { $net }
said-owner-model = model on { $net }
## A range of amounts
said-span-both = { $low } to { $high }
said-span-least = at least { $low }
said-span-most = at most { $high }
said-span-any = any value
## What the numbers of a model are called
said-quantity-series = series resistance
said-quantity-resistance = resistance
said-quantity-forward = forward voltage
said-quantity-breakdown = breakdown voltage
said-quantity-voltage = voltage
said-quantity-quiescent = quiescent current
said-quantity-limit = current limit
said-quantity-current = current
said-quantity-capacitance = capacitance
said-quantity-inductance = inductance
said-quantity-dropout = dropout
said-quantity-rise = rise time
said-quantity-start = start
said-quantity-end = end
said-quantity-delay = delay
## What is measured of a voltage
said-test-stays = `{ $net }` is { $value } at { $time } and stays inside { $band } from { $from } on
said-test-outside = `{ $net }` is { $value } at { $time } and still outside { $band } when the run ends at { $end }, with { $last }
said-test-settles = `{ $net }` ends at { $value } and stays within { $part } of it from { $from } on
said-test-between = `{ $net }` is between { $low } (at { $lowest }) and { $high } (at { $highest })
said-test-rests = `{ $net }` rests at { $value }
said-test-level = `{ $net }` is { $value } at { $time }
said-test-moved = it is moved most by: { $numbers }
said-test-no-net = `{ $net }` is no net of what is tested
said-test-no-curve = `{ $net }` has no curve: nothing is simulated over time here
## What a model lacks
said-model-unmeshed = { $count } faces could not be tessellated and are missing
