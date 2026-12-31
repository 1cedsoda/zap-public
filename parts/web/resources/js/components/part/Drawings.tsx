import { useMemo, useState } from 'react';
import type { ReactNode } from 'react';

import { sourceLabels } from '@/components/part/Models';
import { Empty, inputClass } from '@/components/ui';
import { renderers, viewMeta } from '@/render';
import type { ArtifactView, BundleView } from '@/types/engine';

/** The models of every source at full size, with a second one laid over the first. */
export function SymbolDrawing({ bundle }: { bundle: BundleView }) {
    const views = useMemo(
        () => bundle.symbols.map(([artifact, symbol]) => ({ meta: viewMeta(artifact), symbol })),
        [bundle],
    );
    return (
        <Compared artifacts={bundle.symbols.map(([artifact]) => artifact)} views={views} none="No symbol yet.">
            {(view, compare) => <renderers.Symbol view={view} compare={compare} />}
        </Compared>
    );
}

export function FootprintDrawing({ bundle }: { bundle: BundleView }) {
    const views = useFootprints(bundle);
    return (
        <Compared artifacts={bundle.footprints.map(([artifact]) => artifact)} views={views} none="No footprint yet.">
            {(view, compare) => <renderers.Footprint view={view} compare={compare} />}
        </Compared>
    );
}

export function BodyDrawing({ bundle }: { bundle: BundleView }) {
    const views = useMemo(
        () => bundle.bodies.map(([artifact, body]) => ({ meta: viewMeta(artifact), body })),
        [bundle],
    );
    const footprints = useFootprints(bundle);
    const labels = sourceLabels(bundle.footprints.map(([artifact]) => artifact));
    const [under, setUnder] = useState(0);
    return (
        <Compared
            artifacts={bundle.bodies.map(([artifact]) => artifact)}
            views={views}
            none="No 3D model yet."
            extra={
                footprints.length > 0 && (
                    <Picker label="On footprint" labels={labels} value={under} onChange={setUnder} />
                )
            }
        >
            {(view, compare) => <renderers.Body view={view} compare={compare} footprint={footprints[under]} />}
        </Compared>
    );
}

function useFootprints(bundle: BundleView) {
    return useMemo(
        () => bundle.footprints.map(([artifact, footprint]) => ({ meta: viewMeta(artifact), footprint })),
        [bundle],
    );
}

function Compared<V>({
    artifacts,
    views,
    none,
    extra,
    children,
}: {
    artifacts: ArtifactView[];
    views: V[];
    none: string;
    extra?: ReactNode;
    children: (view: V, compare: V | undefined) => ReactNode;
}) {
    const [first, setFirst] = useState(0);
    const [second, setSecond] = useState<number | null>(null);
    if (views.length === 0) return <Empty>{none}</Empty>;
    const labels = sourceLabels(artifacts);
    return (
        <div className="flex flex-col gap-3 rounded-md border border-line bg-panel p-4">
            <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
                <Picker label={second === null ? 'Source' : 'A'} labels={labels} value={first} onChange={setFirst} />
                {views.length > 1 && (
                    <Picker
                        label={second === null ? 'Compare with' : 'B'}
                        labels={labels}
                        value={second}
                        onChange={setSecond}
                        onNone={() => setSecond(null)}
                    />
                )}
                {extra}
            </div>
            {children(views[first], second === null ? undefined : views[second])}
        </div>
    );
}

function Picker({
    label,
    labels,
    value,
    onChange,
    onNone,
}: {
    label: string;
    labels: string[];
    value: number | null;
    onChange: (value: number) => void;
    onNone?: () => void;
}) {
    return (
        <label className="flex min-w-0 items-center gap-2 text-sm text-ink-2">
            <span className="whitespace-nowrap">{label}</span>
            <select
                value={value ?? ''}
                onChange={(event) => (event.target.value === '' ? onNone?.() : onChange(Number(event.target.value)))}
                className={`${inputClass} min-w-0`}
            >
                {onNone && <option value="">nothing</option>}
                {labels.map((text, i) => (
                    <option key={i} value={i}>
                        {text}
                    </option>
                ))}
            </select>
        </label>
    );
}
