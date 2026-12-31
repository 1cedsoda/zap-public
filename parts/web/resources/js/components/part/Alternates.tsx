import { Deferred, Link } from '@inertiajs/react';

import { Badge, ErrorNote, Loading } from '@/components/ui';
import type { Tone } from '@/components/ui';
import { formatCount, formatValue } from '@/lib/format';
import { propertyName } from '@/lib/names';
import type { Outcome } from '@/types/engine';
import type { Alternate, AlternatesView, Difference, Grade, Related, RelatedPart, Verdict } from '@/types/views';

const GRADES: Record<Grade, [Tone, string]> = {
    drop_in: ['good', 'Drop-in'],
    unproven: ['neutral', 'Not proven'],
    board_change: ['warn', 'Board change'],
};
const VERDICTS: Record<Verdict, [string, string]> = {
    better: ['text-good', 'better'],
    worse: ['text-bad', 'worse'],
    different: ['text-warn', 'different'],
    unknown: ['text-ink-3', 'not known'],
};

/** More than this and the list hides the parts below it. */
const FEW = 5;

type Props = { related: Related; alternates?: Outcome<AlternatesView> };

export default function Alternates({ related, alternates }: Props) {
    return (
        <div className="flex flex-col gap-4 rounded-md border border-line bg-panel p-4 text-sm">
            <Deferred
                data="alternates"
                fallback={<Loading label="Comparing with similar parts…" className="h-16" />}
                rescue={<ErrorNote>The parts could not be compared.</ErrorNote>}
            >
                {alternates?.data ? (
                    <Compared view={alternates.data} />
                ) : (
                    <ErrorNote>The parts could not be compared: {alternates?.error}</ErrorNote>
                )}
            </Deferred>
            <RelatedParts title="Same number from other manufacturers" parts={related.same_number} />
            <RelatedParts title="Other versions in the datasheet" parts={related.versions} />
        </div>
    );
}

function Compared({ view }: { view: AlternatesView }) {
    if (view.not_compared) {
        return <p className="max-w-prose text-ink-2">Nothing was compared: {view.not_compared}.</p>;
    }
    const all = view.compared === view.of ? 'all' : `${formatCount(view.compared)} of`;
    return (
        <>
            <p className="text-ink-2">
                {view.alternates.length === 0
                    ? 'No part that could stand in for this one was found.'
                    : 'These parts could stand in for this one.'}{' '}
                <span className="text-ink-3">
                    Compared with {all} {formatCount(view.of)} parts of its category.
                </span>
            </p>
            <Several alternates={view.alternates} />
            {view.rejected.length > 0 && (
                <details>
                    <summary className="font-medium">
                        {formatCount(view.rejected.length)} with the same function, but worse in at least one value
                    </summary>
                    <div className="mt-2">
                        <Several alternates={view.rejected} />
                    </div>
                </details>
            )}
        </>
    );
}

function Several({ alternates }: { alternates: Alternate[] }) {
    if (alternates.length === 0) return null;
    const rest = alternates.slice(FEW);
    return (
        <>
            <ul className="divide-y divide-line">
                {alternates.slice(0, FEW).map((alternate) => (
                    <One key={alternate.part.id} alternate={alternate} />
                ))}
            </ul>
            {rest.length > 0 && (
                <details>
                    <summary className="text-accent">{formatCount(rest.length)} more</summary>
                    <ul className="mt-2 divide-y divide-line">
                        {rest.map((alternate) => (
                            <One key={alternate.part.id} alternate={alternate} />
                        ))}
                    </ul>
                </details>
            )}
        </>
    );
}

function One({ alternate: { part, grade, differences } }: { alternate: Alternate }) {
    const [tone, label] = GRADES[grade];
    // What nobody states for either part is one sentence, not a line per property. The outline itself is a
    // code; the package name and the dimensions beside it say the same.
    const known = differences.filter(({ subject, verdict }) => verdict !== 'unknown' && subject !== 'outline');
    const rest = known.slice(FEW);
    const unknown = differences.filter(({ verdict }) => verdict === 'unknown');
    return (
        <li className="flex flex-col gap-1.5 py-2.5 first:pt-0 last:pb-0">
            <div className="flex flex-wrap items-center gap-2">
                <PartLink part={part} />
                <span className="text-ink-3">{part.package ?? 'Package unknown'}</span>
                <Badge tone={tone}>{label}</Badge>
                <Stock part={part} />
            </div>
            {known.length > 0 && (
                <ul className="text-ink-2">
                    {known.slice(0, FEW).map((difference) => (
                        <li key={difference.subject}>
                            <DifferenceText difference={difference} />
                        </li>
                    ))}
                </ul>
            )}
            {rest.length > 0 && (
                <details>
                    <summary className="text-accent">
                        {rest.length === 1 ? '1 more difference' : `${formatCount(rest.length)} more differences`}
                    </summary>
                    <ul className="mt-1 text-ink-2">
                        {rest.map((difference) => (
                            <li key={difference.subject}>
                                <DifferenceText difference={difference} />
                            </li>
                        ))}
                    </ul>
                </details>
            )}
            {unknown.length > 0 && (
                <p className="text-ink-3">
                    Could not be compared: {unknown.map(({ subject }) => propertyName(subject)).join('; ')}
                </p>
            )}
        </li>
    );
}

function DifferenceText({ difference: { subject, original, candidate, verdict } }: { difference: Difference }) {
    const [tone, word] = VERDICTS[verdict];
    const value = (v: Difference['original']) => (v ? formatValue(v) : 'not known');
    return (
        <>
            {propertyName(subject)}: {value(candidate)} instead of {value(original)}{' '}
            <span className={tone}>({word})</span>
        </>
    );
}

function RelatedParts({ title, parts }: { title: string; parts: RelatedPart[] }) {
    if (parts.length === 0) return null;
    return (
        <div>
            <h3 className="font-medium">{title}</h3>
            <ul className="mt-1 divide-y divide-line">
                {parts.map((part) => (
                    <li key={part.id} className="flex flex-wrap items-baseline gap-x-3 py-1.5">
                        <PartLink part={part} />
                        <span className="text-ink-3">{part.package ?? 'Package unknown'}</span>
                        <Stock part={part} />
                    </li>
                ))}
            </ul>
        </div>
    );
}

function Stock({ part }: { part: RelatedPart }) {
    return (
        <span className={`ml-auto tabular-nums ${part.stock ? 'text-good' : 'text-ink-3'}`}>
            {part.stock === null
                ? 'Stock unknown'
                : part.stock > 0
                  ? `${formatCount(part.stock)} in stock`
                  : 'Out of stock'}
        </span>
    );
}

function PartLink({ part }: { part: RelatedPart }) {
    return (
        <Link href={`/parts/${part.id}`} className="min-w-0 break-words text-accent hover:underline">
            <span className="font-medium">{part.mpn}</span> <span className="text-ink-2">{part.manufacturer}</span>
        </Link>
    );
}
