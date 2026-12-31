import type { Basis, CardItem, Doubt, Evidence, ModelKind } from '@/types/views';
import type { Lifecycle, PackageView, Packaging, PromotionView, Route } from '@/types/engine';
import type { PinType } from '@/types/ir';

// Words for the ids the engine uses. Ids stay out of the pages, except where a page is about them.

const SOURCES: Record<string, string> = {
    upload: 'Your datasheet',
    jlcpcb: 'JLCPCB',
    jlcparts: 'JLCPCB parts mirror',
    kicad: 'KiCad library',
    librepcb: 'LibrePCB library',
    zapsourcing: 'Datasheet',
    digikey: 'DigiKey',
    mouser: 'Mouser',
    element14: 'Farnell / element14',
    ecb: 'European Central Bank',
};

export function sourceName(id: string): string {
    if (id.startsWith('manufacturer:')) return 'the datasheet';
    return SOURCES[id] ?? id;
}

/** Where a model comes from, from its artifact's origin (`import.kicad.symbol@1`). */
export function modelSource(origin: string): string {
    if (origin.startsWith('upload.datasheet.unconfirmed')) return 'From your datasheet, pins not confirmed';
    if (origin.startsWith('upload')) return 'Drawn from your datasheet';
    if (origin.includes('librepcb')) return 'LibrePCB library';
    if (origin.includes('kicad')) return 'KiCad library';
    if (origin.startsWith('generate.footprint')) return 'Calculated from the package';
    if (origin.startsWith('generate.symbol.standard')) return 'Standard symbol';
    if (origin.startsWith('generate.symbol')) return 'Drawn from the datasheet pins';
    if (origin.startsWith('body.box')) return 'Block from the package size';
    if (origin.startsWith('body.model')) return 'Library 3D model';
    if (origin.startsWith('generate.package')) return 'Known package outline';
    if (origin.startsWith('review.pin_table')) return 'Confirmed by a person';
    if (origin.startsWith('extract')) return 'Read from the datasheet';
    if (origin.startsWith('fetch')) return 'Fetched from its source';
    if (origin.startsWith('check')) return 'Automatic checks';
    if (origin.startsWith('derive.pinmap')) return 'Matched by pin number';
    return origin;
}

const QUANTITIES: Record<string, string> = {
    package: 'Package',
    pitch: 'Pin pitch',
    vin_range: 'Supply voltage',
    vin_max: 'Supply voltage',
    vout: 'Output voltage',
    iout_max: 'Output current',
    dropout: 'Dropout voltage',
    tj_max: 'Junction temperature',
    power_supply_rejection_ratio__psrr: 'Power supply rejection (PSRR)',
    power_supply_rejection_ratio_psrr: 'Power supply rejection (PSRR)',
    outline: 'Package',
    'outline.body_x': 'Body width',
    'outline.body_y': 'Body length',
    'outline.lead_span': 'Width across the leads',
    'outline.pitch': 'Pin pitch',
    'outline.pins': 'Number of pins',
    standoff_voltage: 'Standoff voltage',
    temperature_range: 'Ambient temperature',
    // JLCPCB mounts "basic" parts without a fee for loading them; "extended" ones cost one each.
    basic_extended: 'JLCPCB assembly library',
};

export function quantityName(id: string): string {
    if (QUANTITIES[id]) return QUANTITIES[id];
    const words = id.replace(/[_.]+/g, ' ').trim();
    return words.charAt(0).toUpperCase() + words.slice(1);
}

/** A property id such as `supply_voltage.abs_max` as a reader would say it. */
export function propertyName(id: string): string {
    const [quantity, basis] = id.startsWith('attr.') ? [id.split('.').at(-1)!, undefined] : id.split('.');
    const suffix = basis && basis in BASES ? `, ${BASES[basis as Basis].toLowerCase()}` : '';
    return quantityName(suffix || !basis ? quantity : id) + suffix;
}

export const BASES: Record<Basis, string> = {
    abs_max: 'Absolute maximum',
    recommended: 'Recommended',
    guaranteed: 'Guaranteed',
    typical: 'Typical',
    nominal: 'Nominal',
};

const CONDITIONS: Record<string, string> = {
    current: 'I',
    load_current: 'I load',
    voltage: 'V',
    at: '',
    frequency: 'f',
};

export function conditionName(name: string): string {
    return CONDITIONS[name] ?? quantityName(name);
}

export const MODELS: Record<ModelKind, string> = { symbol: 'Symbol', footprint: 'Footprint', body: '3D model' };

const CHECKS: Record<string, string> = {
    'pads.package': 'Pads fit the package',
    'pads.library': 'Pads agree with other libraries',
    'pads.pin_1': 'Pin 1 is where it belongs',
    'pads.numbering': 'Pads are numbered like the package',
    'symbol.pins': 'Symbol has the pins of the datasheet',
    'symbol.names': 'Pin names match the datasheet',
    'symbol.types': 'Pin types match the datasheet',
    'symbol.footprint': 'Every symbol pin has a pad',
    'body.footprint': '3D model sits on the footprint',
    'body.pin_1': '3D model and footprint agree on pin 1',
    'footprint.courtyard': 'Courtyard keeps its distance',
    'footprint.silkscreen': 'Silkscreen stays off the pads',
    inputs: 'Values the models rest on',
    'inputs.assumed': 'Values that were assumed',
    'inputs.single_source': 'Values from one source only',
    'inputs.confirmed': 'Values several sources confirm',
};

export function checkName(item: CardItem): string {
    const [id, library] = item.id.split(':');
    return library && id === 'pads.library'
        ? `Pads agree with the ${library} library`
        : (CHECKS[id] ?? quantityName(id));
}

/** The pads and pins a check names, or none when its elements are properties. */
export function marks(item: CardItem): string[] {
    return item.id.startsWith('inputs') ? [] : item.elements.filter((element) => element !== '');
}

export function evidenceText(evidence: Evidence): string {
    switch (evidence.method) {
        case 'tool':
            return `Opened by the tool itself (${evidence.with})`;
        case 'schema':
            return `Valid against the published schema (${evidence.with})`;
        case 'importer':
            return `Read by another vendor's importer (${evidence.with})`;
        case 'round_trip':
            return `Reads back unchanged (${evidence.with})`;
        case 'golden':
            return `Compared with recorded files (${evidence.with})`;
    }
}

/** What is known of a package, and what to say when no source settles it. */
export function packageState(view: PackageView | null): { label: string; title: string; note: string | null } {
    if (!view) return { label: 'Package unknown', title: '', note: null };
    const { label, outline, assumed, open } = view;
    if (outline) {
        return assumed
            ? {
                  label: `${label} (assumed)`,
                  title: `The size of ${label} is assumed.`,
                  note: `${sentence(assumed)} Check it against the datasheet before you use the footprint.`,
              }
            : { label, title: '', note: null };
    }
    if (open.length > 0) {
        const some = open.length > 4 ? `${open.slice(0, 4).join(', ')} and ${open.length - 4} more` : either(open);
        return {
            label: `${label} (size open)`,
            title: `${label} can have several sizes.`,
            note: `It may be ${some}. No source says which, so nothing is assumed and no footprint is made from it.`,
        };
    }
    return {
        label: `${label} (name only)`,
        title: `Only the name ${label} is known.`,
        note: 'No dimensions are on record for it, so no footprint can be calculated; one from a library may still fit.',
    };
}

function either(names: string[]): string {
    return names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} or ${names.at(-1)}`;
}

function sentence(text: string): string {
    return `${text.charAt(0).toUpperCase()}${text.slice(1)}${text.endsWith('.') ? '' : '.'}`;
}

const PACKAGINGS: Record<string, string> = {
    cut_tape: 'Cut tape',
    reel: 'Full reel',
    custom_reel: 'Reel made to order',
    tray: 'Tray',
    tube: 'Tube',
    bulk: 'Bulk',
};

export function packagingName(packaging: Packaging): string {
    return typeof packaging === 'string' ? PACKAGINGS[packaging] : packaging.other;
}

export const LIFECYCLES: Record<Lifecycle, string | null> = {
    active: null,
    not_for_new_designs: 'Not for new designs',
    end_of_life: 'End of life',
    obsolete: 'Obsolete',
    unknown: null,
};
export const PIN_TYPES: Record<PinType, string> = {
    input: 'Input',
    output: 'Output',
    bidirectional: 'Bidirectional',
    tri_state: 'Tri-state',
    passive: 'Passive',
    power_in: 'Power in',
    power_out: 'Power out',
    open_collector: 'Open collector',
    open_emitter: 'Open emitter',
    no_connect: 'Not connected',
    unspecified: 'Not stated',
    free: 'Free',
};

export const DOUBTS: Record<Doubt, string> = {
    several_manufacturers: 'Several manufacturers use this number.',
    other_manufacturer: 'The list names another manufacturer.',
    packaging_suffix: 'Same part up to the packaging suffix.',
    from_value: 'The number was read from the value column.',
    sku_disagrees: 'Part number and distributor number name different parts.',
};

export const LICENCES: Record<string, string> = {
    open: 'Open',
    attribution: 'Attribution',
    share_alike: 'Share alike',
    no_redistribution: 'No redistribution',
    user_import_only: 'Own use only',
    unknown: 'Unknown',
};

export const ROUTES: Record<Route, string> = {
    import: 'Imported',
    extract: 'Read from a document',
    derive: 'Calculated',
    grammar: 'Read from the part number',
    review: 'Decided by a person',
};

const ARTIFACTS: Record<string, string> = {
    body: '3D model',
    model3d: '3D file',
    document: 'Datasheet',
    page_text: 'Text of the datasheet',
    pin_table: 'Pin table',
    pin_map: 'Pins to pads',
};

export function artifactName(kind: string): string {
    return ARTIFACTS[kind] ?? quantityName(kind);
}

const ROUTE_WINS: Record<string, string> = {
    Import: 'the imported value takes precedence',
    Extract: 'the value read from the datasheet takes precedence',
    Derive: 'the calculated value takes precedence',
    Grammar: 'the value in the part number takes precedence',
    Review: 'a person decided',
};

/** The reducer's reason, `route Extract ranks 2 for vin_max; 1 independent root(s) agree`, as a sentence. */
export function decisionText(why: string): string {
    const [, route, agreeing] = /route (\w+) ranks \d+ for \S+; (\d+) independent root/.exec(why) ?? [];
    const wins = route && ROUTE_WINS[route];
    if (!wins) return why;
    return `For this property ${wins}. ${agreeing === '1' ? 'One independent source states it.' : `${agreeing} independent sources state it.`}`;
}

/** Why a number that a datasheet named is a part, and what of that no longer holds. */
export function promotionText({ by, evidence, author, reason, lost }: PromotionView): string {
    const why = by === 'review' ? `${author} confirmed it: ${reason}` : evidence;
    const text = `A datasheet named this number first. It is a part because ${why}.`;
    return lost ? `${text} That no longer holds: ${lost}.` : text;
}

export type Doubtful = {
    kind: 'pins' | 'uncertain' | 'disagreement' | 'same_part' | 'mention' | 'other';
    text: string;
};

/** Why a value waits for a person, from the engine's reason text. */
export function reviewReason(reason: string, property?: string): Doubtful {
    const confidence = /^extracted with confidence ([\d.]+)/.exec(reason);
    if (confidence)
        return {
            kind: property === 'pin_table.proposal' ? 'pins' : 'uncertain',
            text: `${property === 'pin_table.proposal' ? 'Pins read' : 'Read'} from the datasheet with ${Math.round(Number(confidence[1]) * 100)} % certainty`,
        };
    if (reason.startsWith('conflict')) return { kind: 'disagreement', text: 'Sources disagree' };
    const candidate = /^candidate (.+?) \(part[-_]\w+\): (.*)$/.exec(reason);
    if (candidate) return { kind: 'same_part', text: `May belong to ${candidate[1]}: ${candidate[2]}` };
    const named = /^.+? is only named (in the datasheet of .+), not confirmed(; .+)?$/.exec(reason);
    if (named) return { kind: 'mention', text: `Only named ${named[1]}${named[2] ?? ''}` };
    return { kind: 'other', text: reason };
}

/** `jlcpcb (import)` as the conflicts name a source. */
export function claimSource(text: string): string {
    return sourceName(text.replace(/ \(\w+\)$/, ''));
}

/** The detail of a check with the ids in it said in words. */
export function checkDetail(item: CardItem, hasBody: boolean): string {
    const detail = hasBody
        ? item.detail.replace('no 3D model, or its extent is not known', 'the size of the 3D model is not known')
        : item.detail;
    const plain = detail
        .replace(/~\{([^}]+)\}/g, '$1 (active low)')
        .replace(/manufacturer:[\w-]+|\bjlcpcb\b|\bjlcparts\b/g, sourceName)
        .replace(/\b[a-z]+(?:_[a-z0-9]+)+\b/g, (id) => quantityName(id).toLowerCase());
    return plain.charAt(0).toUpperCase() + plain.slice(1);
}

/** Where a source has a value from itself. */
export function upstreamName(id: string): string {
    return id.startsWith('manufacturer:') ? 'by the manufacturer' : `from ${sourceName(id)}`;
}
