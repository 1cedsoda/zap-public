import { Badge, Card, Empty, LicenceBadge, Table, Td, linkClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { formatCount, formatTime } from '@/lib/format';
import { propertyName } from '@/lib/names';
import type { SourceView, Stats } from '@/types/engine';

const CAPABILITIES: Record<string, string> = {
    list: 'part lists',
    fetch: 'single parts',
    offers: 'prices and stock',
    documents: 'datasheets and models',
};

export default function Index({ sources, stats }: { sources: SourceView[]; stats: Stats }) {
    return (
        <AppLayout
            title="Sources"
            intro={`Where parts, values and models come from: ${formatCount(stats.claims)} values so far.`}
        >
            {sources.length === 0 ? (
                <Empty>No sources are set up.</Empty>
            ) : (
                <div className="grid gap-4 lg:grid-cols-2">
                    {sources.map((source) => (
                        <Source key={source.id} source={source} />
                    ))}
                </div>
            )}
        </AppLayout>
    );
}

function Source({ source }: { source: SourceView }) {
    const { terms, last_sync: sync } = source;
    return (
        <Card title={<span className="text-base">{source.name}</span>}>
            <div className="flex flex-col gap-3 text-sm">
                <p className="text-ink-2">
                    Gives {source.capabilities.map((capability) => CAPABILITIES[capability] ?? capability).join(', ')};{' '}
                    {source.latency === 'online' ? 'asked over the network' : 'read from a local copy'}.
                </p>
                <dl className="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-5 gap-y-1.5">
                    <dt className="text-ink-3">Holds</dt>
                    <dd>
                        {formatCount(source.identities)} parts, {formatCount(source.claims)} values
                    </dd>
                    <dt className="text-ink-3">Trust</dt>
                    <dd>{Math.round(source.trust * 100)} %</dd>
                    <dt className="text-ink-3">Licence</dt>
                    <dd className="flex flex-wrap items-center gap-2">
                        <LicenceBadge licence={terms.licence} />
                        {!terms.verified && <Badge tone="warn">Terms not read yet</Badge>}
                        {terms.url && (
                            <a href={terms.url} target="_blank" rel="noreferrer" className={linkClass}>
                                Terms
                            </a>
                        )}
                    </dd>
                    <dt className="text-ink-3">Last update</dt>
                    <dd>
                        {sync
                            ? `${formatCount(sync.listed)} entries read, ${formatCount(sync.new)} new, ${formatCount(sync.changed)} changed, ${formatCount(sync.gone)} gone`
                            : 'Never'}
                    </dd>
                </dl>
                {sync && sync.errors.length > 0 && (
                    <details className="text-bad">
                        <summary>
                            {sync.errors.length} {sync.errors.length === 1 ? 'error' : 'errors'} in the last update
                        </summary>
                        <ul className="mt-1 list-disc pl-5 break-words">
                            {sync.errors.map((error, i) => (
                                <li key={i}>{error}</li>
                            ))}
                        </ul>
                    </details>
                )}
                {source.reliability.length > 0 && (
                    <Table
                        label={`How often ${source.name} is right`}
                        head={['Property', { label: 'Right in checked samples', align: 'right' }]}
                    >
                        {source.reliability.map(([property, agreed, total]) => (
                            <tr key={property}>
                                <Td>{propertyName(property)}</Td>
                                <Td right>
                                    {agreed} of {total}
                                </Td>
                            </tr>
                        ))}
                    </Table>
                )}
                {terms.note && (
                    <details className="text-ink-3">
                        <summary>Notes on the terms</summary>
                        <p className="mt-1 break-words">
                            {terms.note} Version {terms.version}, fetched {formatTime(terms.fetched)}.
                        </p>
                    </details>
                )}
            </div>
        </Card>
    );
}
