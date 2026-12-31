import { useEffect, useMemo, useState } from 'react';

import { rawUrl } from '@/lib/format';
import { MODELS } from '@/lib/names';
import { renderers } from '@/render';
import type { ViewMeta } from '@/render';
import type { Body, Footprint, SymbolDef } from '@/types/ir';
import type { ModelKind, Thumbnails as Hashes } from '@/types/views';

type Loaded = { hash: string; json: unknown };

/** Symbol, footprint and 3D model of a part next to each other. Lists show what exists and derive nothing. */
export function Thumbnails({ models }: { models: Hashes }) {
    return (
        <div className="flex gap-1.5">
            {(['symbol', 'footprint', 'body'] as const).map((kind) => (
                <Thumbnail key={kind} kind={kind} hash={models[kind]} />
            ))}
        </div>
    );
}

export default function Thumbnail({ hash, kind }: { hash: string | null; kind: ModelKind }) {
    const [loaded, setLoaded] = useState<Loaded | null>(null);
    const [failed, setFailed] = useState<string | null>(null);
    const name = MODELS[kind];

    useEffect(() => {
        if (!hash) return;
        let cancelled = false;
        fetch(rawUrl(hash))
            .then((response) => (response.ok ? response.json() : Promise.reject(new Error(String(response.status)))))
            .then((json: unknown) => !cancelled && setLoaded({ hash, json }))
            .catch(() => !cancelled && setFailed(hash));
        return () => {
            cancelled = true;
        };
    }, [hash]);

    const drawing = useMemo(() => {
        if (!loaded || loaded.hash !== hash) return null;
        const meta: ViewMeta = {
            artifact: loaded.hash,
            derivedFrom: [],
            rule: '',
            source: '',
            licence: '',
            verification: 'unchecked',
        };
        switch (kind) {
            case 'symbol':
                return <renderers.Symbol view={{ meta, symbol: loaded.json as SymbolDef }} mode="thumb" />;
            case 'footprint':
                return <renderers.Footprint view={{ meta, footprint: loaded.json as Footprint }} mode="thumb" />;
            case 'body':
                return <renderers.Body view={{ meta, body: loaded.json as Body }} mode="thumb" />;
        }
    }, [loaded, hash, kind]);

    if (!hash || failed === hash) {
        const text = hash ? `${name} could not be loaded` : `No ${kind === 'body' ? '3D model' : kind}`;
        return (
            <div
                title={text}
                aria-label={text}
                role="img"
                className="grid size-14 shrink-0 place-items-center rounded border border-dashed border-line-strong/50 text-center text-[10px] leading-tight text-ink-3"
            >
                {hash ? 'Error' : `No ${kind === 'body' ? '3D' : kind}`}
            </div>
        );
    }
    return (
        <div title={name} className="size-14 shrink-0 overflow-hidden rounded bg-[#0b1220]">
            {drawing}
        </div>
    );
}
