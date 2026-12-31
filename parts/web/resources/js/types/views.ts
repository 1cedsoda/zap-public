// The views of `src/views/*.rs`, as serde sends them.

import type {
    ArtifactView,
    BestOffer,
    BundleView,
    Condition,
    Hash,
    Id,
    Loss,
    MentionView,
    OfferView,
    OrderableView,
    PackageView,
    PinProposal,
    PromotionView,
    Time,
    Value,
} from './engine';
import type { PinType } from './ir';

export type Filters = {
    q: string;
    symbol: boolean;
    footprint: boolean;
    body: boolean;
    in_stock: boolean;
    manufacturer: string | null;
    package: string | null;
    licence: string | null;
};

export type Quality = 'reviewed' | 'checked' | 'failed' | 'conflicting' | 'unchecked';
export type Thumbnails = { symbol: Hash | null; footprint: Hash | null; body: Hash | null };

export type PartRow = {
    id: Id;
    mpn: string;
    manufacturer: string;
    description: string;
    package: string | null;
    category: string | null;
    models: Thumbnails;
    quality: Quality;
    stock: number | null;
    best_offer: BestOffer | null;
};

export type Mention = { id: Id; mpn: string; manufacturer: string; named_by: string | null };
/** `viewable`: the documents whose licence allows showing them here. */
export type MentionPage = { mention: MentionView; viewable: Hash[] };
export type Facet = { value: string; count: number };

export type SearchPage = {
    filters: Filters;
    rows: PartRow[];
    total: number;
    page: number;
    pages: number;
    mentions: Mention[];
    mentions_total: number;
    facets: { manufacturers: Facet[]; packages: Facet[] };
};

export type Basis = 'abs_max' | 'recommended' | 'guaranteed' | 'typical' | 'nominal';

export type Specification = {
    property: string;
    quantity: string;
    basis: Basis | null;
    value: string;
    conditions: Condition[];
    source: string;
    confirmed_by: string[];
    disagreeing: { source: string; value: string }[];
    evidence: { document: Hash; page: number } | null;
};

export type RelatedPart = {
    id: Id;
    mpn: string;
    manufacturer: string;
    package: string | null;
    stock: number | null;
    models: Thumbnails;
};

export type Grade = 'drop_in' | 'unproven' | 'board_change';
export type Verdict = 'better' | 'worse' | 'different' | 'unknown';
export type Difference = { subject: string; original: Value | null; candidate: Value | null; verdict: Verdict };
export type Alternate = { part: RelatedPart; grade: Grade; differences: Difference[] };
export type AlternatesView = {
    alternates: Alternate[];
    rejected: Alternate[];
    compared: number;
    of: number;
    not_compared: string | null;
};
export type Related = { same_number: RelatedPart[]; versions: RelatedPart[] };

export type Datasheet = { hash: Hash; size: number; fetched: Time; viewable: boolean; own: boolean };

export type PartPage = {
    id: Id;
    mpn: string;
    manufacturer: string;
    description: string | null;
    package: PackageView | null;
    category: string | null;
    quality: Quality;
    conflicts: number;
    promotion: PromotionView | null;
    pin_proposal: PinProposal | null;
    orderables: OrderableView[];
    specifications: Specification[];
    related: Related;
    datasheets: Datasheet[];
    datasheet_url: string | null;
};

export type ModelKind = 'symbol' | 'footprint' | 'body';
export type Explanation = { summary: string; datasheet_helps: boolean; pins_to_confirm: boolean; tried: string[] };
export type MissingModel = { kind: ModelKind; explanation: Explanation | null };

export type ModelProgress = { finished: string[] } & (
    | { state: 'ready'; simplified: string[] }
    | { state: 'working'; step: string }
    | { state: 'impossible'; explanation: Explanation }
);

export type PinRow = {
    number: string;
    pads: string[];
    name: string;
    pin_type: PinType | null;
    functions: string[];
    description: string;
    datasheet_name: string | null;
    in_symbol: boolean;
    in_datasheet: boolean;
};

export type CardStatus = 'passed' | 'failed' | 'not_checked' | 'assumed';

export type CardItem = {
    id: string;
    status: CardStatus;
    against: string;
    detail: string;
    numbers: { name: string; value: number; expected: number | null; unit: string }[];
    elements: string[];
};

export type Evidence = { method: 'tool' | 'schema' | 'importer' | 'round_trip' | 'golden'; with: string };

export type Format = {
    id: string;
    label: string;
    format: string;
    experimental: boolean;
    evidence: Evidence[];
    losses: Loss[];
};

export type ModelsView = {
    bundle: BundleView;
    missing: MissingModel[];
    pins: PinRow[];
    quality: { items: CardItem[] };
    formats: Format[];
};

export type Drawn<T> = [ArtifactView, T];

export type Offer = OfferView;

/** `recorded`: an older offer of this distributor is shown instead. */
export type Unanswered = {
    distributor: string;
    sku: string;
    timed_out: boolean;
    reason: string | null;
    recorded: boolean;
};
export type OffersView = { offers: Offer[]; unanswered: Unanswered[] };

export type AccountDistributor = { id: string; name: string } & (
    | { state: 'not_connected' }
    | { state: 'answered'; offers: Offer[] }
    | { state: 'no_answer'; reason: string | null }
    | { state: 'timed_out' }
);
export type AccountOffers = { distributors: AccountDistributor[] };

export type DistributorField = {
    name: string;
    label: string;
    required: boolean;
    secret: boolean;
    default: string | null;
};
export type Distributor = {
    id: string;
    name: string;
    keys_at: string;
    fields: DistributorField[];
    connected: boolean;
};

export type ModelState = { state: 'available' } | { state: 'missing' } | { state: 'impossible'; reason: string };

export type ListPart = {
    id: Id;
    mpn: string;
    manufacturer: string;
    package: string | null;
    symbol: ModelState;
    footprint: ModelState;
    body: ModelState;
};

export type LineState = 'exact' | 'confirmed' | 'probable' | 'none' | 'mention' | 'not_populated';
export type Doubt =
    | 'several_manufacturers'
    | 'other_manufacturer'
    | 'packaging_suffix'
    | 'from_value'
    | 'sku_disagrees';

export type LineWarning =
    | { warning: 'quantity_mismatch'; stated: number; designators: number }
    | { warning: 'quantity_unreadable'; text: string };

export type ListLine = {
    row: number;
    designators: string[];
    quantity: number;
    asked: string;
    asked_manufacturer: string | null;
    description: string | null;
    state: LineState;
    part: ListPart | null;
    candidates: ListPart[];
    doubt: Doubt | null;
    warnings: LineWarning[];
};

export type LinePrice = {
    row: number;
    needed: number;
    buys: { distributor: string; sku: string; quantity: number; unit_price: number; total: number }[];
    bought_with_row: number | null;
    missing: number;
    sources: string[];
    single_source: boolean;
};

export type ListPricing = {
    boards: number;
    currency: string;
    total: number;
    orders: { connection: string; parts: number; shipping: number; minimum_surcharge: number }[];
    lines: LinePrice[];
    unanswered: { mpn: string; distributor: string; timed_out: boolean; reason: string | null }[];
    rate_source: string | null;
    rate_date: string | null;
};

export type PartsList = { token: string; name: string; boards: number; created_at: Time };
