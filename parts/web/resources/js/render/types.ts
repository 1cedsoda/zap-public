import type { ComponentType } from 'react';

import type { ArtifactView } from '@/types/engine';
import type { Body, Footprint, SymbolDef } from '@/types/ir';

/** The provenance the web target attaches to a view artifact (docs/15-web.typ, "Renderers behind one interface"). */
export type ViewMeta = {
    artifact: string; // content hash of the view artifact
    derivedFrom: string[]; // input artifact hashes
    rule: string; // e.g. "target.web.footprint@1"
    source: string; // connection or generator
    licence: string; // licence class and SPDX id where one exists
    verification: 'unchecked' | 'checked' | 'verified';
};

export type FootprintView = { meta: ViewMeta; footprint: Footprint };
export type SymbolView = { meta: ViewMeta; symbol: SymbolDef };
export type BodyView = { meta: ViewMeta; body: Body };

/**
 * `full` is the drawing with its tools, `panel` a still view that fills its container (names, numbers and
 * picking, but no zoom, so a page scrolls over it), `thumb` shapes only.
 */
export type RenderMode = 'full' | 'panel' | 'thumb';

export type RenderProps<V> = {
    view: V;
    compare?: V;
    mode?: RenderMode;
    /** Pad or pin numbers to mark. */
    highlight?: string[];
    onPick?: (id: string) => void;
};

export interface Renderers {
    Symbol: ComponentType<RenderProps<SymbolView>>;
    Footprint: ComponentType<RenderProps<FootprintView>>;
    Body: ComponentType<RenderProps<BodyView> & { footprint?: FootprintView }>;
}

const VERIFICATION: ViewMeta['verification'][] = ['unchecked', 'checked', 'verified'];

/**
 * `ViewMeta` from the artifact the engine returned. Imports carry their connection as origin, derived
 * artifacts `rule@version`; the source of a derived artifact is the generator named by the rule.
 */
export function viewMeta(artifact: ArtifactView, verification = 'unchecked'): ViewMeta {
    const derived = artifact.origin.includes('@');
    return {
        artifact: artifact.hash,
        derivedFrom: artifact.inputs,
        rule: artifact.origin,
        source: derived ? artifact.origin.split('@')[0] : artifact.origin,
        licence: artifact.licence.spdx ? `${artifact.licence.class} ${artifact.licence.spdx}` : artifact.licence.class,
        verification: VERIFICATION.find((v) => v === verification) ?? 'unchecked',
    };
}
