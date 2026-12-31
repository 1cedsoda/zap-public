import { Form, Link } from '@inertiajs/react';
import { useMemo, useState } from 'react';

import MentionDecision from '@/components/MentionDecision';
import PinProposal from '@/components/PinProposal';
import {
    Badge,
    Card,
    Empty,
    Field,
    LicenceBadge,
    Table,
    Td,
    buttonClass,
    inputClass,
    linkClass,
    secondaryButtonClass,
    textareaClass,
} from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { formatTime, formatValue, rawUrl } from '@/lib/format';
import { ROUTES, propertyName, reviewReason, sourceName, upstreamName } from '@/lib/names';
import type { Doubtful } from '@/lib/names';
import type { PinProposal as Proposal, ReviewItem } from '@/types/engine';

type Action = 'accept' | 'correct' | 'reject';

const PAGE = 25;

const KINDS: [Doubtful['kind'], string][] = [
    ['pins', 'Proposed pins'],
    ['disagreement', 'Sources disagree'],
    ['uncertain', 'Uncertain reading'],
    ['same_part', 'Same part?'],
    ['mention', 'Is this a part?'],
    ['other', 'Other'],
];

export default function Index({ items, pins }: { items: ReviewItem[]; pins: Record<string, Proposal> }) {
    const [kind, setKind] = useState<Doubtful['kind'] | null>(null);
    const [active, setActive] = useState<string | null>(null);
    const [limit, setLimit] = useState(PAGE);
    const doubtful = useMemo(
        () =>
            items.map((item) => ({
                item,
                key: `${item.subject}/${item.property}/${item.reason}`,
                why: reviewReason(item.reason, item.property),
            })),
        [items],
    );
    const shown = doubtful.filter(({ why }) => kind === null || why.kind === kind);

    return (
        <AppLayout
            title="Review"
            intro="Values that need a person: the sources disagree, or the reading was not certain. Your decision is kept with your name and reason."
        >
            {items.length === 0 ? (
                <Empty title="Nothing waits for review">
                    New doubts appear here after the next update of a source.
                </Empty>
            ) : (
                <>
                    <div role="group" aria-label="Show" className="flex flex-wrap gap-2">
                        {KINDS.map(([id, label]) => {
                            const count = doubtful.filter(({ why }) => why.kind === id).length;
                            if (count === 0) return null;
                            return (
                                <button
                                    key={id}
                                    type="button"
                                    aria-pressed={kind === id}
                                    onClick={() => {
                                        setKind(kind === id ? null : id);
                                        setLimit(PAGE);
                                    }}
                                    className="inline-flex h-9 items-center gap-1.5 rounded-md border border-line-strong bg-panel px-3 text-sm hover:bg-sunken aria-pressed:border-accent aria-pressed:bg-accent-soft aria-pressed:text-accent"
                                >
                                    {label} <span className="tabular-nums">{count}</span>
                                </button>
                            );
                        })}
                    </div>
                    {shown.slice(0, limit).map(({ item, key, why }) => (
                        <Card
                            key={key}
                            title={
                                <span className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
                                    <Link
                                        href={`/${item.property === 'mention' ? 'mentions' : 'parts'}/${item.subject}`}
                                        className={`break-all ${linkClass}`}
                                    >
                                        {item.label}
                                    </Link>
                                    {why.kind !== 'mention' && why.kind !== 'pins' && (
                                        <span>{propertyName(item.property)}</span>
                                    )}
                                    <span className="font-normal break-words text-ink-2">{why.text}</span>
                                </span>
                            }
                            actions={
                                item.claims.length > 0 && (
                                    <button
                                        type="button"
                                        aria-expanded={active === key}
                                        className={secondaryButtonClass}
                                        onClick={() => setActive(active === key ? null : key)}
                                    >
                                        {active === key ? 'Close' : 'Decide'}
                                    </button>
                                )
                            }
                        >
                            {why.kind === 'pins' && pins[item.subject] ? (
                                active === key ? (
                                    <PinProposal part={item.subject} proposal={pins[item.subject]} reading />
                                ) : (
                                    <p className="text-sm break-words text-ink-2">
                                        {formatValue(item.claims[0].claim.value)}
                                    </p>
                                )
                            ) : (
                                <div
                                    className={`grid gap-4 ${active === key ? 'lg:grid-cols-[minmax(0,1fr)_22rem]' : ''}`}
                                >
                                    <div className="flex min-w-0 flex-col gap-3">
                                        {item.claims.length > 0 && why.kind !== 'mention' && <Claims item={item} />}
                                        {item.anchor_page && <AnchorPage anchor={item.anchor_page} />}
                                    </div>
                                    {active === key &&
                                        (why.kind === 'mention' ? (
                                            <MentionDecision id={item.subject} number={item.label} />
                                        ) : (
                                            <Decision item={item} />
                                        ))}
                                </div>
                            )}
                        </Card>
                    ))}
                    {shown.length > limit && (
                        <button
                            type="button"
                            className={`${secondaryButtonClass} self-start`}
                            onClick={() => setLimit(limit + PAGE)}
                        >
                            Show {Math.min(PAGE, shown.length - limit)} more of {shown.length - limit}
                        </button>
                    )}
                </>
            )}
        </AppLayout>
    );
}

function Claims({ item }: { item: ReviewItem }) {
    return (
        <Table label="Values" head={['Value', 'Source', 'Read by', 'Confidence', 'Recorded', 'Licence']}>
            {item.claims.map(({ claim, licence, chosen }) => (
                <tr key={claim.id}>
                    <Td className="min-w-32 font-medium break-words">
                        {formatValue(claim.value)} {chosen && <Badge tone="accent">Used</Badge>}
                    </Td>
                    <Td>
                        {sourceName(claim.source.connection)}
                        {claim.upstream && (
                            <span className="block text-xs text-ink-3">{upstreamName(claim.upstream)}</span>
                        )}
                    </Td>
                    <Td className="text-ink-2">{ROUTES[claim.route]}</Td>
                    <Td className="tabular-nums">{Math.round(claim.confidence * 100)} %</Td>
                    <Td className="whitespace-nowrap text-ink-2">{formatTime(claim.recorded)}</Td>
                    <Td>
                        <LicenceBadge licence={licence} />
                    </Td>
                </tr>
            ))}
        </Table>
    );
}

function Decision({ item }: { item: ReviewItem }) {
    const [action, setAction] = useState<Action>('accept');
    const chosen = item.claims.find((c) => c.chosen)?.claim.id;

    return (
        <Form
            action="/review"
            method="post"
            options={{ preserveScroll: true }}
            resetOnSuccess
            className="flex flex-col gap-3"
        >
            {({ errors, processing }) => (
                <>
                    <input type="hidden" name="subject" value={item.subject} />
                    <input type="hidden" name="property" value={item.property} />
                    <Field label="Decision" error={errors.action}>
                        <select
                            name="action"
                            value={action}
                            onChange={(event) => setAction(event.target.value as Action)}
                            className={inputClass}
                        >
                            <option value="accept">A stated value is right</option>
                            <option value="correct">Another value is right</option>
                            <option value="reject">A stated value is wrong</option>
                        </select>
                    </Field>
                    {action !== 'correct' ? (
                        <Field label="Which value" error={errors.claim}>
                            <select
                                name="claim"
                                defaultValue={chosen ?? item.claims[0]?.claim.id}
                                className={inputClass}
                            >
                                {item.claims.map(({ claim }) => (
                                    <option key={claim.id} value={claim.id}>
                                        {formatValue(claim.value)}, {sourceName(claim.source.connection)}
                                    </option>
                                ))}
                            </select>
                        </Field>
                    ) : (
                        <Field label="The right value" error={errors.value}>
                            <input
                                name="value"
                                className={inputClass}
                                placeholder='SOT-23-5 or {"type":"quantity","value":3.3,"unit":"volt"}'
                            />
                        </Field>
                    )}
                    <Field label="Reason" error={errors.reason}>
                        <textarea
                            name="reason"
                            rows={3}
                            required
                            className={textareaClass}
                            placeholder="Datasheet rev. C, table 6.3, page 4"
                        />
                    </Field>
                    <button type="submit" disabled={processing} className={buttonClass}>
                        {processing ? 'Saving…' : 'Save the decision'}
                    </button>
                </>
            )}
        </Form>
    );
}

function AnchorPage({ anchor: [hash, page] }: { anchor: NonNullable<ReviewItem['anchor_page']> }) {
    // Closed <details> still load their iframes; with hundreds of items the PDFs would all load at once.
    const [open, setOpen] = useState(false);
    return (
        <details className="text-sm" onToggle={(event) => setOpen(event.currentTarget.open)}>
            <summary className="text-ink-2">Page {page} of the datasheet</summary>
            {open && (
                <iframe
                    title={`Page ${page} of the datasheet`}
                    src={`${rawUrl(hash)}#page=${page}`}
                    className="mt-2 h-[60vh] w-full rounded border border-line"
                />
            )}
        </details>
    );
}
