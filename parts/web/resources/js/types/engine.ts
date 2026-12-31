// The read models of `crates/parts/zs-engine/src/view.rs` and the model types they carry, as serde sends them.

import type { Body, Footprint, PartRecord, PinMap, PinType, SymbolDef } from './ir';

export type Hash = string;
export type Id = string;
export type Time = string;

export type Unit =
    | 'volt'
    | 'ampere'
    | 'ohm'
    | 'farad'
    | 'henry'
    | 'hertz'
    | 'watt'
    | 'celsius'
    | 'metre'
    | 'second'
    | 'decibel'
    | 'percent'
    | 'one';

export type Value =
    | { type: 'text'; text: string }
    | { type: 'bool'; value: boolean }
    | { type: 'int'; value: number }
    | { type: 'quantity'; value: number; unit: Unit }
    | { type: 'range'; min: number | null; max: number | null; unit: Unit }
    | { type: 'set'; items: Value[] }
    | { type: 'json'; json: unknown };

export type Key = { namespace: string; value: string };

export type LicenceClass =
    | 'open'
    | 'attribution'
    | 'share_alike'
    | 'no_redistribution'
    | 'user_import_only'
    | 'unknown';

export type Obligation =
    | { attribute: { text: string } }
    | { share_alike: { spdx: string } }
    | 'no_bulk_export'
    | 'no_store'
    | { link_back: { url: string } };

export type Licence = { spdx: string | null; class: LicenceClass; obligations: Obligation[] };

export type TermsRef = { id: string; version: number };

export type TermsRecord = {
    id: string;
    connection: string;
    version: number;
    url: string;
    fetched: Time | null;
    text_hash: string | null;
    licence: Licence;
    verified: boolean;
    note: string;
};

export type Scope = { scope: 'public' } | { scope: 'tenant'; tenant: string };

export type Route = 'import' | 'extract' | 'derive' | 'grammar' | 'review';

export type Anchor = { document: Hash; page: number; bbox: [number, number, number, number] | null; text: string };

export type Condition = { name: string; value: Value };

export type Claim = {
    id: number;
    subject: Id;
    property: string;
    value: Value;
    source: { connection: string; record: string };
    upstream: string | null;
    route: Route;
    evidence: Anchor[];
    confidence: number;
    conditions: Condition[];
    valid_from: Time | null;
    recorded: Time;
    change_set: number;
    terms: TermsRef;
    scope: Scope;
    rule: string | null;
};

export type ReduceStatus = 'single' | 'agreed' | 'open' | 'resolved';

export type Reduced = {
    property: string;
    value: Value;
    chosen: number;
    status: ReduceStatus;
    why: string;
    conflicts: [number, number][];
    confirmations: string[];
};

export type ClaimView = { claim: Claim; licence: Licence; chosen: boolean };

export type PropertyView = { property: string; reduced: Reduced; display: string; claims: ClaimView[] };

export type ArtifactView = {
    hash: Hash;
    kind: string;
    media_type: string;
    subject: Id | null;
    origin: string;
    inputs: Hash[];
    licence: Licence;
    labels: string[];
    size: number;
    created: Time;
    viewable: boolean;
};

export type OrderableView = { id: Id; connection: string; sku: string; library: string | null };

export type CandidateView = {
    other: Id;
    other_label: string;
    score: number;
    reason: string;
    advice: string;
    resolved: string | null;
};

/**
 * `assumed`: why the outline is an assumption or left open; null when the sources settle it. `open`: what the
 * name can mean when nothing decides, and `outline` is null then. No outline and nothing open: a name nobody
 * gives dimensions for.
 */
export type PackageView = { outline: string | null; label: string; assumed: string | null; open: string[] };
/** What confirmed a number that a datasheet named. */
export type PromotedBy = 'library' | 'document' | 'distributor' | 'offer' | 'review';

export type PromotionView = {
    by: PromotedBy;
    evidence: string;
    author: string;
    reason: string;
    time: Time;
    lost: string | null;
};

export type NamedBy = {
    document: Hash;
    page: number | null;
    bbox: [number, number, number, number] | null;
    text: string;
    part: Id;
    mpn: string;
};

export type MentionView = {
    id: Id;
    number: string;
    manufacturer: string;
    package: string | null;
    named_by: NamedBy[];
    supported_by: string | null;
    confirmed_by: string[];
} & (
    | { verdict: 'plausible' }
    | { verdict: 'not_a_part'; why: string }
    | { verdict: 'rejected'; by: string; reason: string }
);

export type Asked = { connection: string } & (
    | { answer: 'listed'; sku: string }
    | { answer: 'live_only'; sku: string }
    | { answer: 'other_manufacturer'; manufacturers: string[] }
    | { answer: 'not_listed' }
    | { answer: 'failed'; reason: string }
);
export type PartView = {
    id: Id;
    label: string;
    keys: Key[];
    mpn: string;
    manufacturer: string;
    verification: string;
    orderables: OrderableView[];
    properties: PropertyView[];
    package: PackageView | null;
    packages: Id[];
    symbols: Id[];
    artifacts: ArtifactView[];
    candidates: CandidateView[];
    sources: string[];
    notices: string;
    promotion: PromotionView | null;
    pin_proposal: PinProposal | null;
};

/** A row of a pin table; `page` is that of the datasheet. */
export type PinView = {
    number: string;
    name: string;
    pin_type: PinType | null;
    description: string;
    page: number | null;
};

/** Pins read from the datasheet, but not surely enough to use before a person has confirmed them. */
export type PinProposal = {
    claim: number;
    rows: PinView[];
    confidence: number;
    doubts: string[];
    document: Hash | null;
    page: number | null;
    viewable: boolean;
};

export type BestOffer = {
    connection: string;
    sku: string;
    quantity: number;
    unit_price: number;
    currency: string;
    fetched: Time;
};

export type Packaging = 'cut_tape' | 'reel' | 'custom_reel' | 'tray' | 'tube' | 'bulk' | { other: string };
export type Lifecycle = 'active' | 'not_for_new_designs' | 'end_of_life' | 'obsolete' | 'unknown';

export type OfferView = {
    connection: string;
    sku: string;
    mpn: string;
    manufacturer: string;
    stock: number;
    moq: number;
    order_multiple: number | null;
    max_quantity: number | null;
    currency: string;
    tax: 'excluded' | 'unstated';
    price_breaks: [number, number][];
    packaging: Packaging[];
    lead_time_days: number | null;
    lifecycle: Lifecycle;
    url: string | null;
    authorised: boolean | null;
    region: string | null;
    fetched: Time;
    expires: Time;
    library: string | null;
    history: [Time, number, number | null][];
};

export type Loss = { code: string; element: string; reason: string };

export type Answer =
    | { answer: 'ready'; artifact: Hash; route: string }
    | { answer: 'pending'; job: string; route: string }
    | { answer: 'impossible'; reasons: { route: string; code: string; detail: string }[] }
    | { answer: 'degraded'; artifact: Hash; route: string; losses: string[] };

export type BundleView = {
    part: Id;
    record: PartRecord;
    footprints: [ArtifactView, Footprint][];
    symbols: [ArtifactView, SymbolDef][];
    bodies: [ArtifactView, Body][];
    pin_map: PinMap | null;
    losses: Loss[];
    answers: [string, Answer][];
};

export type LineageNode = { hash: Hash; kind: string; origin: string; licence: string; root: boolean };

export type LineageView = { nodes: LineageNode[]; edges: [Hash, Hash][]; roots: string[] };

export type ReviewItem = {
    subject: Id;
    label: string;
    property: string;
    reason: string;
    claims: ClaimView[];
    anchor_page: [Hash, number, [number, number, number, number] | null] | null;
};

export type ConflictView = {
    subject: Id;
    label: string;
    property: string;
    values: [string, string][];
    chosen: string;
    why: string;
};

export type SyncReport = {
    connection: string;
    listed: number;
    new: number;
    changed: number;
    unchanged: number;
    gone: number;
    identities_created: number;
    claims_written: number;
    artifacts_written: number;
    candidates: number;
    errors: string[];
};

export type SourceView = {
    id: string;
    name: string;
    capabilities: string[];
    latency: string;
    trust: number;
    terms: TermsRecord;
    last_sync: SyncReport | null;
    identities: number;
    claims: number;
    reliability: [string, number, number][];
};

export type Stats = {
    head: number;
    identities: [string, number][];
    claims: number;
    artifacts: [string, number][];
    candidates_open: number;
    conflicts_open: number;
    jobs_queued: number;
    parts_by_verification: [string, number][];
    mentions: { plausible: number; not_a_part: number; rejected: number };
    promoted: [PromotedBy, number][];
};

/** `support::Outcome`: an engine result that may have failed without failing the page. */
export type Outcome<T> = { data: T | null; error: string | null };
