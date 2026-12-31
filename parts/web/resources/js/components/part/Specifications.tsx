import { Link } from '@inertiajs/react';

import { Icon, Table, Td, linkClass } from '@/components/ui';
import { artifactUrl, formatValue, plainRange } from '@/lib/format';
import { BASES, conditionName, quantityName, sourceName } from '@/lib/names';
import type { Specification } from '@/types/views';

type Props = { part: string; specifications: Specification[] };

/** One row per value. Values with a basis or conditions come first; plain attributes follow without those columns. */
export default function Specifications({ part, specifications }: Props) {
    // LibrePCB leaves attributes empty that a part does not fill in.
    const stated = specifications.filter((spec) => spec.value.trim() !== '');
    const qualified = stated.filter((spec) => spec.basis !== null || spec.conditions.length > 0);
    const plain = stated.filter((spec) => spec.basis === null && spec.conditions.length === 0);
    return (
        <div className="flex flex-col gap-4">
            {qualified.length > 0 && (
                <Table label="Ratings" head={['Quantity', 'Value', 'Basis', 'Conditions', 'Source']}>
                    {qualified.map((spec) => (
                        <tr key={spec.property}>
                            <Quantity spec={spec} />
                            <Value spec={spec} />
                            <Td className="whitespace-nowrap text-ink-2">
                                {spec.basis ? BASES[spec.basis] : <span className="text-ink-3">Not stated</span>}
                            </Td>
                            <Td className="min-w-32 text-ink-2">
                                {spec.conditions
                                    .map((condition) =>
                                        `${conditionName(condition.name)} ${formatValue(condition.value)}`.trim(),
                                    )
                                    .join(', ') || <span className="text-ink-3">None stated</span>}
                            </Td>
                            <Source part={part} spec={spec} />
                        </tr>
                    ))}
                </Table>
            )}
            {plain.length > 0 && (
                <Table label="Attributes" head={['Attribute', 'Value', 'Source']}>
                    {plain.map((spec) => (
                        <tr key={spec.property}>
                            <Quantity spec={spec} />
                            <Value spec={spec} />
                            <Source part={part} spec={spec} />
                        </tr>
                    ))}
                </Table>
            )}
        </div>
    );
}

function Quantity({ spec }: { spec: Specification }) {
    return <Td className="w-48 min-w-36 text-ink-2">{quantityName(spec.quantity)}</Td>;
}

function Value({ spec }: { spec: Specification }) {
    return (
        <Td className="min-w-28 font-medium break-words">
            {plainRange(spec.value)}
            {spec.disagreeing.length > 0 && (
                <ul className="mt-0.5 text-xs font-normal text-warn">
                    {spec.disagreeing.map((other, i) => (
                        <li key={i} className="flex items-start gap-1">
                            <Icon name="alert" className="mt-0.5 size-3" />
                            {sourceName(other.source)} says {plainRange(other.value)}
                        </li>
                    ))}
                </ul>
            )}
        </Td>
    );
}

function Source({ part, spec }: { part: string; spec: Specification }) {
    // `confirmed_by` holds the independent origins, among them the one of the value itself.
    const others = spec.confirmed_by.filter(
        (origin) => origin !== spec.source && !(spec.evidence && origin.startsWith('manufacturer:')),
    );
    return (
        <Td className="w-48 min-w-36">
            {spec.evidence ? (
                <Link href={`${artifactUrl(spec.evidence.document)}?page=${spec.evidence.page}`} className={linkClass}>
                    Datasheet, page {spec.evidence.page}
                </Link>
            ) : (
                <Link href={`/parts/${part}/details#claims-${spec.property}`} className={linkClass}>
                    {sourceName(spec.source)}
                </Link>
            )}
            {spec.confirmed_by.length > 1 && others.length > 0 && (
                <span className="block text-xs text-ink-3">Confirmed by {others.map(sourceName).join(', ')}</span>
            )}
        </Td>
    );
}
