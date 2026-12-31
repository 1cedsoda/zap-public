import { Link } from '@inertiajs/react';
import { useMemo, useState } from 'react';

import { Empty, Table, Td, inputClass, linkClass, secondaryButtonClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { claimSource, decisionText, propertyName } from '@/lib/names';
import type { ConflictView } from '@/types/engine';

const PAGE = 100;

export default function Index({ conflicts }: { conflicts: ConflictView[] }) {
    const [property, setProperty] = useState('');
    const [pair, setPair] = useState('');
    const [limit, setLimit] = useState(PAGE);
    const properties = useMemo(() => counted(conflicts.map((conflict) => conflict.property)), [conflicts]);
    const pairs = useMemo(() => counted(conflicts.flatMap(pairsOf)), [conflicts]);
    const shown = conflicts.filter(
        (conflict) => (!property || conflict.property === property) && (!pair || pairsOf(conflict).includes(pair)),
    );

    return (
        <AppLayout
            title="Conflicts"
            intro="Values on which the sources of a part disagree, and the one that is used until someone decides."
        >
            {conflicts.length === 0 ? (
                <Empty title="No open conflicts">Wherever several sources state a value, they agree.</Empty>
            ) : (
                <>
                    <div className="flex flex-wrap items-center gap-2">
                        <select
                            aria-label="Property"
                            value={property}
                            onChange={(event) => setProperty(event.target.value)}
                            className={`${inputClass} max-w-full`}
                        >
                            <option value="">Property: any</option>
                            {properties.map(([name, count]) => (
                                <option key={name} value={name}>
                                    {propertyName(name)} ({count})
                                </option>
                            ))}
                        </select>
                        <select
                            aria-label="Sources"
                            value={pair}
                            onChange={(event) => setPair(event.target.value)}
                            className={`${inputClass} max-w-full`}
                        >
                            <option value="">Sources: any</option>
                            {pairs.map(([name, count]) => (
                                <option key={name} value={name}>
                                    {name} ({count})
                                </option>
                            ))}
                        </select>
                        <p role="status" className="text-sm text-ink-2">
                            {shown.length} open
                        </p>
                    </div>
                    {shown.length === 0 && <Empty>No conflict fits both choices.</Empty>}
                    {shown.length > 0 && (
                        <Table label="Conflicts" head={['Part', 'Property', 'Sources say', 'Used', 'Why']}>
                            {shown.slice(0, limit).map((conflict) => (
                                <tr key={`${conflict.subject}/${conflict.property}`}>
                                    <Td className="min-w-40 font-medium">
                                        <Link
                                            href={`/parts/${conflict.subject}/details#claims-${conflict.property}`}
                                            className={`break-words ${linkClass}`}
                                        >
                                            {conflict.label}
                                        </Link>
                                    </Td>
                                    <Td className="min-w-36">{propertyName(conflict.property)}</Td>
                                    <Td className="min-w-56">
                                        <ul className="flex flex-col gap-0.5">
                                            {conflict.values.map(([source, value], i) => (
                                                <li key={i}>
                                                    <span className="text-ink-3">{claimSource(source)}:</span> {value}
                                                </li>
                                            ))}
                                        </ul>
                                    </Td>
                                    <Td className="min-w-24 font-medium">{conflict.chosen}</Td>
                                    <Td className="min-w-64 text-ink-2">{decisionText(conflict.why)}</Td>
                                </tr>
                            ))}
                        </Table>
                    )}
                    {shown.length > limit && (
                        <button
                            type="button"
                            className={`${secondaryButtonClass} self-start`}
                            onClick={() => setLimit(limit + PAGE)}
                        >
                            Show {Math.min(PAGE, shown.length - limit)} more
                        </button>
                    )}
                </>
            )}
        </AppLayout>
    );
}

function counted(names: string[]): [string, number][] {
    const counts = new Map<string, number>();
    for (const name of names) counts.set(name, (counts.get(name) ?? 0) + 1);
    return [...counts].sort((a, b) => b[1] - a[1]);
}

/** The pairs of sources with different values, each once. */
function pairsOf(conflict: ConflictView): string[] {
    const pairs = new Set<string>();
    conflict.values.forEach(([a, valueA], i) =>
        conflict.values.slice(i + 1).forEach(([b, valueB]) => {
            const [first, second] = [claimSource(a), claimSource(b)].sort();
            if (valueA !== valueB && first !== second) pairs.add(`${first} and ${second}`);
        }),
    );
    return [...pairs];
}
