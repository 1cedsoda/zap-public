#import "lib.typ": *

= Artifacts and derivation <derivation>

== Artifacts

Everything beyond identity and plain claims is an artifact: typed, immutable, addressed by its content hash.

```
Artifact {
  kind:         Datasheet | PinTable | PackageDims | LandPattern | Footprint | Symbol
              | Body3D | SpiceModel | IbisModel | Parametrics | OfferSnapshot | Identities | ...,
  subject:      EntityId,
  content:      Hash,
  completeness: FieldMask,          // partial is normal: only body and pitch of a package
  provenance:   Derivation { rule, rule_version, inputs: [Hash] } | Ingest { connection, fetched_at },
  confidence, licence, visibility,
}
```

Several artifacts of one kind may exist for one subject (a generated footprint, a vendor footprint, a KiCad
footprint). Selection happens at query time, by the query's requirements, not at write time.

== Rules

A rule is a versioned function from typed inputs to one output, with a cost, an expected quality and the right
to fail.

#table(
  columns: (auto, auto, 1fr),
  [Output], [Rule], [Note],
  [`Datasheet`], [`fetch(url)`], [URL from an offer or the manufacturer site],
  [`PinTable`], [`extract(Datasheet)`, `parse(SpiceModel | IbisModel)`, `import(VendorFiles)`], [Extraction
    is the expensive one],
  [`PackageDims`], [`extract_drawing(Datasheet)`, `lookup(standard outline)`], [JEDEC or IPC outline fills what
    the drawing leaves open],
  [`LandPattern`], [`extract_recommended(Datasheet)`], [The manufacturer's recommended pattern],
  [`Footprint`], [`generate(PackageDims, FabProfile)`, `convert(LandPattern)`, `import(VendorFiles)`,
    `import(KiCad)`], [Generated is preferred; adapts to fab and density],
  [`Symbol`], [`generate(PinTable, grouping)`, `import(..)`], [Grouping by meanings],
  [`Body3D`], [`generate(PackageDims)`, `download(manufacturer STEP)`, `extrude(Footprint, height)`], [The
    last one is degraded],
  [`Mentions`], [`extract_ordering_table(Datasheet)`], [Discovers numbers that may be parts (@identity)],
)

== Goals, not pipelines

A consumer states a goal:

```
need(Footprint, part: P, package: RGT, fab: "jlc-4l", density: B,
     min_confidence: checked, licence: redistributable)
```

The planner chains backwards over the rules and the connections that can deliver inputs, reuses what exists,
and picks the cheapest route that meets the requirements. Dependencies are dynamic: extracting a datasheet may
reveal that the drawing is on page 31 or that there are two package variants, and the plan extends. A goal ends
in one of four answers:

#table(
  columns: (auto, 1fr),
  [Answer], [Meaning],
  [`Ready(artifact)`], [Exists or was produced within the call's budget.],
  [`Pending(job)`], [Running; the caller is notified. A compiler treats it like a missing dependency.],
  [`Impossible(reason, missing)`], [No route can satisfy the goal with the inputs that exist. Cached, keyed by
    the input set, and re-checked when a missing input appears.],
  [`Degraded(artifact, gaps)`], [A weaker result (extruded 3D body, footprint without the recommended
    pattern). The caller decides whether it is acceptable.],
)

== Memo and invalidation

The memo key is `(rule, rule_version, input_hashes, input_licences)`; the value is the output hash. Bumping a rule's version
invalidates exactly its outputs. Early cutoff: a new datasheet revision whose extracted pin table is unchanged
leaves everything downstream of the pin table alone. Negative results are memoized the same way.

== Cross-checks come from the engine

Independent routes that agree raise confidence; routes that disagree open a conflict (@claims). For a
`min_confidence: verified` goal the planner deliberately runs a second route:

- generated footprint against the recommended land pattern, within tolerance;
- pin count of the pin table against the package's terminal count;
- rendered footprint, 3D body and the datasheet drawing compared for pin 1 and orientation;
- electrical plausibility (`abs_max` contains `recommended`, units consistent);
- extracted parametrics against distributor parametrics.

#decision[No fixed pipeline][Routes, order and depth are chosen per goal. Adding a source or a rule adds routes;
no stage has to be re-plumbed.]

#risk[Unbounded work][Goal-driven planning can fan out (every route tried for every part). Each goal carries a
budget (cost and time); jobs are queued by demand and priority; the hot set is bounded.]
