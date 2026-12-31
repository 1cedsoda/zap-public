#import "lib.typ": *

= Later: the hub <hub>

#note[Postponed][No hub is built, and nothing in this concept depends on one. Projects are local folders under
Git and work with any Git host. What the hub would offer is covered today by other means: CI on any Git host
(`zap check --ci` and `zap test --ci` writing SARIF and JUnit; merges blocked by the host's required checks),
approvals through the host's code owners on the files that hold waivers, hosted sessions through the
`zap-control` gateway (@nexte2b), dependencies as Git dependencies (@nextdeps), and the diff as a local tool:
the graphical diff in the editor (@nextdiff) and `zap diff` and `zap merge` as Git drivers
(@gitmerge). This chapter sketches a possible later product.]

== Role

A hub would be a Git host that understands Zap projects. It would not be needed to work: every repository runs
with any Git server and offline. It would provide what a general Git host cannot, and would be the
business-model counterpart to the free editor.

#open[Own host or add-on][Variant A: an own Git host (e.g. based on an existing free forge, as AllSpice does with
Gitea). Variant B: an application that attaches to GitHub/GitLab (app, checks, embedded views) and hosts only
sessions and rendering itself. Recommendation, if it is built: start with B, because teams do not have to move
their repositories; A follows when companies demand a closed installation.]

== Features it would have

#table(
  columns: (auto, 1fr),
  [Area], [Content],
  [Viewing], [Schematic, layout (2D, per layer) and 3D in the browser, for every commit, without installation.
    Cross-probing between schematic, layout and source, through the same thin web client and an editor server.],
  [Diff], [See below.],
  [Review], [Pull request with comments on objects (part, net, zone, source line). Comments stay attached to the
    path even if the object moves. Approvals, mandatory reviewers per area.],
  [CI], [On every push: build, ERC, DRC per context, manufacturing data as artifacts, BOM with price and
    availability, comparison against the target branch.],
  [Live], [Hosted editor servers for people and agents (the `zap-control` setup of @nexte2b); watching via link.],
  [Registry], [Packages: parts, footprint families, circuit blocks, fab profiles, extensions. Versioned, with
    checksum, with rendered docs and preview.],
  [Tasks], [`todo` entries from the design as list and board; linking with issues.],
  [Releases], [A tagged state with frozen manufacturing data, BOM, drawings, check report; ordering from the fab
    out of the release.],
  [Purchasing], [BOM view across contexts, alternates from the lock, lifecycle warnings.],
  [Search], [Across projects: "where do we use this regulator", "which boards carry this discontinued part".],
)

== Diff

Three levels to switch between, all of which exist or are planned locally first:

+ *Source.* The ordinary text diff, already quite readable thanks to line format and sorting.
+ *Semantic.* Diff of the design by statement key (@stmtkeys): added, removed, changed instances, nets,
  parameters, rules. Phrased in design terms ("`r_hi` 24 kΩ becomes 27 kΩ", "net `fb` loses connection `c3.a`",
  "part for `c_out` changes from X to Y because stock is zero").
+ *Visual.* Schematic and layout overlaid or side by side, changes coloured, with slider and blink comparison;
  per layer; in the layout additionally "only moved" versus "rerouted" (@nextdiff).

Filters after AllSpice: only electrical changes, only placement, only population, only a subtree. Plus diff of
the outputs (Gerber against Gerber, BOM against BOM) and diff of the lock as "procurement changes".

== Structure

A hub would use the same core as everything else: its server builds with the native binary, and the browser
shows the thin web client against an editor server (@clientserver), never a compiler in the browser. Pages,
lists and forms would be an ordinary website with server rendering. Views would be cached per commit, so
viewing and diff work without a rebuild.
