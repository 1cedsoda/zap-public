import { Link, usePage } from '@inertiajs/react';
import { useMemo } from 'react';

import DocumentPreview from '@/components/DocumentPreview';
import LineageGraph from '@/components/LineageGraph';
import { Badge, ErrorNote, LicenceBadge, Section, buttonClass, linkClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { formatBytes, formatTime, obligationText, rawUrl } from '@/lib/format';
import { artifactName, modelSource } from '@/lib/names';
import { renderers, viewMeta } from '@/render';
import type { ArtifactView, LineageView } from '@/types/engine';
import type { Body, Footprint, SymbolDef } from '@/types/ir';

type Props = { artifact: ArtifactView; lineage: LineageView; content: unknown; refusal: string | null };

export default function Show({ artifact, lineage, content, refusal }: Props) {
    const { url } = usePage();
    const page = Number(new URLSearchParams(url.split('?')[1] ?? '').get('page')) || undefined;
    const meta = useMemo(() => viewMeta(artifact), [artifact]);
    const drawing = useMemo(() => {
        if (content === null || content === undefined) return null;
        switch (artifact.kind) {
            case 'footprint':
                return <renderers.Footprint view={{ meta, footprint: content as Footprint }} />;
            case 'symbol':
                return <renderers.Symbol view={{ meta, symbol: content as SymbolDef }} />;
            case 'body':
                return <renderers.Body view={{ meta, body: content as Body }} />;
            default:
                return null;
        }
    }, [artifact.kind, content, meta]);
    const document =
        !drawing && artifact.viewable && (artifact.kind === 'document' || artifact.media_type.startsWith('image/'));

    return (
        <AppLayout
            title={artifactName(artifact.kind)}
            intro={
                <>
                    {modelSource(artifact.origin)}, {formatTime(artifact.created)}.{' '}
                    {artifact.subject && (
                        <Link href={`/parts/${artifact.subject}`} className={linkClass}>
                            Go to the part
                        </Link>
                    )}
                </>
            }
            actions={
                artifact.viewable ? (
                    <a href={rawUrl(artifact.hash, true)} className={buttonClass}>
                        Download the original
                    </a>
                ) : (
                    <Badge tone="warn">Licence allows no download</Badge>
                )
            }
        >
            {refusal && <ErrorNote>Not shown: {refusal}</ErrorNote>}
            {drawing && <div className="rounded-md border border-line bg-panel p-4">{drawing}</div>}
            {document && (
                <Section id="document" title={page ? `Page ${page}` : 'Document'}>
                    <DocumentPreview hash={artifact.hash} mediaType={artifact.media_type} page={page} />
                </Section>
            )}
            <Section id="lineage" title="How it was made">
                <div className="rounded-md border border-line bg-panel p-4">
                    <LineageGraph view={lineage} highlight={artifact.hash} />
                </div>
            </Section>
            <Section id="record" title="Record">
                <dl className="grid gap-x-6 gap-y-1 rounded-md border border-line bg-panel p-4 text-sm sm:grid-cols-[max-content_minmax(0,1fr)]">
                    <dt className="text-ink-3">Licence</dt>
                    <dd className="flex flex-wrap items-center gap-2">
                        <LicenceBadge licence={artifact.licence} />
                        {artifact.licence.obligations.map(obligationText).join('; ')}
                    </dd>
                    <dt className="text-ink-3">Size and type</dt>
                    <dd>
                        {formatBytes(artifact.size)}
                        {artifact.media_type && `, ${artifact.media_type}`}
                    </dd>
                    <dt className="text-ink-3">Made by</dt>
                    <dd className="break-all">{artifact.origin}</dd>
                    {artifact.labels.length > 0 && (
                        <>
                            <dt className="text-ink-3">Labels</dt>
                            <dd className="break-words">{artifact.labels.join(', ')}</dd>
                        </>
                    )}
                    <dt className="text-ink-3">Hash</dt>
                    <dd className="font-mono text-xs break-all">{artifact.hash}</dd>
                </dl>
            </Section>
        </AppLayout>
    );
}
