import { Link } from '@inertiajs/react';

import { Badge, Empty, LicenceBadge, StatusBadge, Table, Td, linkClass } from '@/components/ui';
import { artifactUrl, formatTime, formatValue } from '@/lib/format';
import { ROUTES, conditionName, decisionText, propertyName, sourceName, upstreamName } from '@/lib/names';
import type { PartView, PropertyView } from '@/types/engine';

/** Per property every value a source states, the one that is used, and why. Disputed ones come first and open. */
export default function Claims({ part, focus }: { part: PartView; focus: string | null }) {
    if (part.properties.length === 0) return <Empty>No source states anything about this part yet.</Empty>;
    const disputed = (property: PropertyView) => property.reduced.status === 'open';
    const properties = [
        ...part.properties.filter(disputed),
        ...part.properties.filter((property) => !disputed(property)),
    ];
    return (
        <div className="divide-y divide-line rounded-md border border-line bg-panel">
            {properties.map((property) => {
                const focused = focus === property.property;
                return (
                    <details
                        key={`${property.property}/${focused}`}
                        id={`claims-${property.property}`}
                        open={focused || disputed(property)}
                        className="scroll-mt-4"
                    >
                        <summary className={`px-3 py-2 text-sm hover:bg-sunken ${focused ? 'bg-accent-soft' : ''}`}>
                            <span className="ml-1 inline-grid w-[calc(100%-1.5rem)] gap-x-4 align-top sm:grid-cols-[14rem_minmax(0,1fr)_auto]">
                                <span className="text-ink-2">{propertyName(property.property)}</span>
                                <span className="min-w-0 truncate font-medium">{property.display}</span>
                                <span>
                                    <StatusBadge status={property.reduced.status} />
                                </span>
                            </span>
                        </summary>
                        <Property property={property} />
                    </details>
                );
            })}
        </div>
    );
}

function Property({ property }: { property: PropertyView }) {
    return (
        <div className="flex flex-col gap-2 px-3 pt-1 pb-4">
            <Table
                label={propertyName(property.property)}
                head={['Value', 'Source', 'Read by', 'Conditions', 'Confidence', 'Recorded', 'Licence']}
            >
                {property.claims.map(({ claim, licence, chosen }) => (
                    <tr key={claim.id}>
                        <Td className="min-w-36 font-medium break-words">
                            {formatValue(claim.value)}{' '}
                            {chosen && property.claims.length > 1 && <Badge tone="accent">Used</Badge>}
                        </Td>
                        <Td className="min-w-40">
                            {sourceName(claim.source.connection)}
                            {claim.upstream && (
                                <span className="block text-xs text-ink-3">{upstreamName(claim.upstream)}</span>
                            )}
                            {claim.evidence.map((anchor, i) => (
                                <Link
                                    key={i}
                                    href={`${artifactUrl(anchor.document)}?page=${anchor.page}`}
                                    title={anchor.text}
                                    className={`block ${linkClass}`}
                                >
                                    Page {anchor.page}
                                </Link>
                            ))}
                        </Td>
                        <Td className="whitespace-nowrap text-ink-2">{ROUTES[claim.route]}</Td>
                        <Td className="text-ink-2">
                            {claim.conditions
                                .map((c) => `${conditionName(c.name)} ${formatValue(c.value)}`.trim())
                                .join(', ') || '–'}
                        </Td>
                        <Td className="text-ink-2 tabular-nums">{Math.round(claim.confidence * 100)} %</Td>
                        <Td className="whitespace-nowrap text-ink-2">
                            {formatTime(claim.recorded)}
                            {claim.valid_from && (
                                <span className="block text-xs text-ink-3">
                                    valid from {formatTime(claim.valid_from)}
                                </span>
                            )}
                        </Td>
                        <Td>
                            <LicenceBadge licence={licence} />
                        </Td>
                    </tr>
                ))}
            </Table>
            <p className="text-sm text-ink-2">{decisionText(property.reduced.why)}</p>
            <p className="font-mono text-xs break-all text-ink-3">
                {property.property}:{' '}
                {property.claims
                    .map(({ claim }) => `#${claim.id} ${claim.source.record}${claim.rule ? ` (${claim.rule})` : ''}`)
                    .join(', ')}
            </p>
        </div>
    );
}
