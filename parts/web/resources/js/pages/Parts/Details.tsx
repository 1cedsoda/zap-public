import { Deferred, Link } from '@inertiajs/react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';

import Claims from '@/components/part/Claims';
import { BodyDrawing, FootprintDrawing, SymbolDrawing } from '@/components/part/Drawings';
import Licences from '@/components/part/Licences';
import Lineage from '@/components/part/Lineage';
import { Badge, ErrorNote, Loading, Section, Table, Td, linkClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { sourceName } from '@/lib/names';
import type { BundleView, LineageView, Outcome, PartView } from '@/types/engine';

type Props = { part: PartView; lineage: LineageView | null; lineageRoot: string | null; bundle?: Outcome<BundleView> };

const SECTIONS = [
    ['claims', 'Values'],
    ['symbol', 'Symbol'],
    ['footprint', 'Footprint'],
    ['3d', '3D model'],
    ['lineage', 'How it was made'],
    ['licences', 'Licences'],
    ['identity', 'Numbers'],
];

export default function Details({ part, lineage, lineageRoot, bundle }: Props) {
    const [anchor, setAnchor] = useState('');
    const loaded = bundle !== undefined;
    useEffect(() => {
        // The drawings arrive late and move what is below them, so the place is looked up again then.
        const go = () => {
            const wanted = decodeURIComponent(window.location.hash.slice(1));
            setAnchor(wanted);
            if (wanted) document.getElementById(wanted)?.scrollIntoView({ block: 'start' });
        };
        go();
        window.addEventListener('hashchange', go);
        return () => window.removeEventListener('hashchange', go);
    }, [loaded]);

    const drawing = (draw: (bundle: BundleView) => ReactNode) => (
        <Deferred
            data="bundle"
            fallback={<Loading label="Loading the drawing…" className="aspect-[4/3]" />}
            rescue={<ErrorNote>The models could not be loaded.</ErrorNote>}
        >
            {bundle?.data ? draw(bundle.data) : <ErrorNote>The models could not be loaded: {bundle?.error}</ErrorNote>}
        </Deferred>
    );

    return (
        <AppLayout
            title={`${part.mpn}: sources`}
            intro={
                <>
                    Every value and model of{' '}
                    <Link href={`/parts/${part.id}`} className={linkClass}>
                        {part.mpn}
                    </Link>{' '}
                    ({part.manufacturer}) with where it comes from.
                </>
            }
        >
            <nav aria-label="On this page" className="flex flex-wrap gap-x-4 gap-y-1 border-b border-line pb-3 text-sm">
                {SECTIONS.map(([id, label]) => (
                    <a key={id} href={`#${id}`} className={linkClass}>
                        {label}
                    </a>
                ))}
            </nav>
            <div className="flex flex-col gap-10">
                <Section id="claims" title="Values and their sources">
                    <Claims part={part} focus={anchor.startsWith('claims-') ? anchor.slice('claims-'.length) : null} />
                </Section>
                <div className="grid gap-x-6 gap-y-10 xl:grid-cols-2">
                    <Section id="symbol" title="Symbol">
                        {drawing((models) => (
                            <SymbolDrawing bundle={models} />
                        ))}
                    </Section>
                    <Section id="footprint" title="Footprint">
                        {drawing((models) => (
                            <FootprintDrawing bundle={models} />
                        ))}
                    </Section>
                    <Section id="3d" title="3D model">
                        {drawing((models) => (
                            <BodyDrawing bundle={models} />
                        ))}
                    </Section>
                </div>
                <Section id="lineage" title="How it was made">
                    <Lineage artifacts={part.artifacts} lineage={lineage} root={lineageRoot} />
                </Section>
                <Section id="licences" title="Licences">
                    <Licences part={part} />
                </Section>
                <Section id="identity" title="Numbers of this part">
                    <Identity part={part} />
                </Section>
            </div>
        </AppLayout>
    );
}

function Identity({ part }: { part: PartView }) {
    return (
        <div className="flex flex-col gap-4 text-sm">
            <Table label="Numbers" head={['Named by', 'Number']}>
                {part.keys.map((key) => (
                    <tr key={`${key.namespace}:${key.value}`}>
                        <Td className="text-ink-2">{sourceName(key.namespace)}</Td>
                        <Td className="font-medium break-all">{key.value}</Td>
                    </tr>
                ))}
            </Table>
            {part.candidates.length > 0 && (
                <div className="flex flex-col gap-2">
                    <h3 className="font-semibold">May be the same part</h3>
                    <Table label="May be the same part" head={['Part', 'Likeness', 'Why', 'Decision']}>
                        {part.candidates.map((candidate) => (
                            <tr key={candidate.other}>
                                <Td>
                                    <Link href={`/parts/${candidate.other}`} className={linkClass}>
                                        {candidate.other_label}
                                    </Link>
                                </Td>
                                <Td className="tabular-nums">{Math.round(candidate.score * 100)} %</Td>
                                <Td className="min-w-56 text-ink-2">{candidate.reason}</Td>
                                <Td>{candidate.resolved ?? <Badge tone="warn">Open</Badge>}</Td>
                            </tr>
                        ))}
                    </Table>
                </div>
            )}
            <p className="text-ink-3">
                Record {part.id}.{' '}
                <Link href={`/need?part=${part.id}`} className={linkClass}>
                    Ask the engine for a single model
                </Link>
            </p>
        </div>
    );
}
