import { Link } from '@inertiajs/react';
import { useMemo, useState } from 'react';
import type { ReactNode } from 'react';

import MissingModel from '@/components/part/MissingModel';
import { LicenceBadge, linkClass } from '@/components/ui';
import { MODELS, modelSource } from '@/lib/names';
import { renderers, viewMeta } from '@/render';
import type { ArtifactView } from '@/types/engine';
import type { ModelKind, ModelsView } from '@/types/views';

type Props = { part: string; models: ModelsView; marked: string[]; onPick: (pin: string) => void };

/** Symbol, footprint and 3D model side by side, each with its source, or with the way to make it. */
export default function Models({ part, models, marked, onPick }: Props) {
    const { symbols, footprints, bodies } = models.bundle;
    const [symbol, setSymbol] = useState(0);
    const [footprint, setFootprint] = useState(0);
    const [body, setBody] = useState(0);

    // The drawings redo their work when a view changes identity, so highlighting must not make new ones.
    const symbolViews = useMemo(
        () => symbols.map(([artifact, ir]) => ({ meta: viewMeta(artifact), symbol: ir })),
        [symbols],
    );
    const footprintViews = useMemo(
        () => footprints.map(([artifact, ir]) => ({ meta: viewMeta(artifact), footprint: ir })),
        [footprints],
    );
    const bodyViews = useMemo(() => bodies.map(([artifact, ir]) => ({ meta: viewMeta(artifact), body: ir })), [bodies]);

    const missing = (kind: ModelKind) => {
        const explanation = models.missing.find((model) => model.kind === kind)?.explanation ?? null;
        // Another explanation starts it anew: once the pins are confirmed, the symbol can be made.
        return (
            <MissingModel key={`${kind} ${explanation?.summary}`} part={part} kind={kind} explanation={explanation} />
        );
    };
    const panel = (
        kind: ModelKind,
        artifacts: ArtifactView[],
        index: number,
        setIndex: (index: number) => void,
        drawing: ReactNode,
    ) => (
        <Panel key={kind} part={part} kind={kind} artifacts={artifacts} index={index} setIndex={setIndex}>
            {drawing}
        </Panel>
    );

    return (
        <div className="grid gap-4 lg:grid-cols-3">
            {symbolViews[symbol]
                ? panel(
                      'symbol',
                      symbols.map(([artifact]) => artifact),
                      symbol,
                      setSymbol,
                      <renderers.Symbol view={symbolViews[symbol]} mode="panel" highlight={marked} onPick={onPick} />,
                  )
                : missing('symbol')}
            {footprintViews[footprint]
                ? panel(
                      'footprint',
                      footprints.map(([artifact]) => artifact),
                      footprint,
                      setFootprint,
                      <renderers.Footprint
                          view={footprintViews[footprint]}
                          mode="panel"
                          highlight={marked}
                          onPick={onPick}
                      />,
                  )
                : missing('footprint')}
            {bodyViews[body]
                ? panel(
                      'body',
                      bodies.map(([artifact]) => artifact),
                      body,
                      setBody,
                      <renderers.Body view={bodyViews[body]} mode="panel" footprint={footprintViews[footprint]} />,
                  )
                : missing('body')}
        </div>
    );
}

const ANCHORS: Record<ModelKind, string> = { symbol: 'symbol', footprint: 'footprint', body: '3d' };

function Panel({
    part,
    kind,
    artifacts,
    index,
    setIndex,
    children,
}: {
    part: string;
    kind: ModelKind;
    artifacts: ArtifactView[];
    index: number;
    setIndex: (index: number) => void;
    children: ReactNode;
}) {
    return (
        <section
            aria-label={MODELS[kind]}
            className="flex min-w-0 flex-col overflow-hidden rounded-md border border-line bg-panel"
        >
            <div className="flex items-center justify-between gap-3 px-3 py-2">
                <h2 className="text-sm font-semibold">{MODELS[kind]}</h2>
                <Link href={`/parts/${part}/details#${ANCHORS[kind]}`} className={`text-sm ${linkClass}`}>
                    {artifacts.length > 1 ? 'Enlarge and compare' : 'Enlarge'}
                </Link>
            </div>
            <div className="h-72 bg-[#0b1220]">{children}</div>
            <div className="flex min-h-11 items-center justify-between gap-2 px-3 py-1.5 text-sm">
                {artifacts.length > 1 ? (
                    <select
                        aria-label={`Source of the ${MODELS[kind]}`}
                        value={index}
                        onChange={(event) => setIndex(Number(event.target.value))}
                        className="h-8 min-w-0 rounded-md border border-line-strong bg-panel px-1.5 text-base sm:text-sm"
                    >
                        {sourceLabels(artifacts).map((label, i) => (
                            <option key={artifacts[i].hash} value={i}>
                                {label}
                            </option>
                        ))}
                    </select>
                ) : (
                    <span className="min-w-0 truncate text-ink-2">{modelSource(artifacts[0].origin)}</span>
                )}
                <LicenceBadge licence={artifacts[index].licence} />
            </div>
        </section>
    );
}

/** Names of the sources, numbered where a library has several models. */
export function sourceLabels(artifacts: ArtifactView[]): string[] {
    const names = artifacts.map((artifact) => modelSource(artifact.origin));
    return names.map((name, i) => {
        if (names.filter((other) => other === name).length === 1) return name;
        return `${name} (${names.slice(0, i + 1).filter((other) => other === name).length})`;
    });
}

export function ModelsLoading() {
    return (
        <div role="status" aria-label="Loading the CAD models" className="grid gap-4 lg:grid-cols-3">
            {(['symbol', 'footprint', 'body'] as const).map((kind) => (
                <div key={kind} className="overflow-hidden rounded-md border border-line bg-panel">
                    <p className="px-3 py-2 text-sm font-semibold">{MODELS[kind]}</p>
                    <div className="h-72 animate-pulse bg-sunken" />
                    <div className="h-11" />
                </div>
            ))}
        </div>
    );
}
