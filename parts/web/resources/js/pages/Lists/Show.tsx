import { Deferred, Link, router } from '@inertiajs/react';
import { useState } from 'react';
import type { FormEvent } from 'react';

import DownloadDialog from '@/components/part/DownloadDialog';
import {
    Badge,
    Empty,
    ErrorNote,
    Icon,
    Loading,
    Table,
    Td,
    inputClass,
    linkClass,
    secondaryButtonClass,
} from '@/components/ui';
import type { Tone } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { formatCount, formatMoney } from '@/lib/format';
import { DOUBTS, MODELS, sourceName } from '@/lib/names';
import type {
    Format,
    LinePrice,
    LineState,
    LineWarning,
    ListLine,
    ListPart,
    ListPricing,
    ModelKind,
    PartsList,
} from '@/types/views';

type Props = {
    list: PartsList;
    boards: number;
    currency: string;
    currencies: string[];
    lines: ListLine[];
    skipped: [number, string][];
    formats: Format[];
    pricing?: ListPricing;
};

const STATES: Record<LineState, [Tone, string]> = {
    exact: ['good', 'Matched'],
    confirmed: ['good', 'Chosen by you'],
    probable: ['warn', 'Please choose'],
    none: ['bad', 'Not found'],
    mention: ['bad', 'Only named in a datasheet'],
    not_populated: ['neutral', 'Not fitted'],
};

const KINDS: ModelKind[] = ['symbol', 'footprint', 'body'];

type View = 'all' | 'unmatched' | 'models' | 'buying';

export default function Show({ list, boards, currency, currencies, lines, skipped, formats, pricing }: Props) {
    const [view, setView] = useState<View>('all');
    const prices = new Map(pricing?.lines.map((line) => [line.row, line]));

    const matched = lines.filter((line) => line.part);
    const open = lines.filter((line) => ['probable', 'none', 'mention'].includes(line.state));
    const incomplete = matched.filter((line) => KINDS.some((kind) => line.part![kind].state !== 'available'));
    const buying = lines.filter((line) => {
        const price = prices.get(line.row);
        return price && (price.missing > 0 || price.single_source);
    });
    const shown = { all: lines, unmatched: open, models: incomplete, buying }[view];

    const tab = (id: View, label: string, count: number) => (
        <button
            type="button"
            aria-pressed={view === id}
            onClick={() => setView(id)}
            className="inline-flex h-9 items-center gap-1.5 rounded-md border border-line-strong bg-panel px-3 text-sm whitespace-nowrap hover:bg-sunken aria-pressed:border-accent aria-pressed:bg-accent-soft aria-pressed:text-accent"
        >
            {label} <span className="tabular-nums">{count}</span>
        </button>
    );

    return (
        <AppLayout
            title={list.name}
            intro={`${matched.length} of ${lines.length} lines matched${open.length > 0 ? `, ${open.length} need a decision or another number` : ''}.`}
            actions={
                <div className="flex flex-wrap gap-2">
                    <button
                        type="button"
                        className={secondaryButtonClass}
                        onClick={() =>
                            window.confirm(`Delete “${list.name}”?`) && router.delete(`/lists/${list.token}`)
                        }
                    >
                        Delete
                    </button>
                    <DownloadDialog
                        href={`/lists/${list.token}/download`}
                        formats={formats}
                        label="Download library"
                        title="Download all parts as one library"
                        disabled={matched.length === 0}
                        note={`Holds the ${matched.length} matched ${matched.length === 1 ? 'line' : 'lines'}, each part once.${
                            incomplete.length > 0 ? ` ${incomplete.length} of them lack a model.` : ''
                        }`}
                    />
                </div>
            }
        >
            <div className="flex flex-wrap items-start justify-between gap-4 rounded-md border border-line bg-panel p-4">
                <Order token={list.token} boards={boards} currency={currency} currencies={currencies} />
                <Deferred
                    data="pricing"
                    fallback={<Loading label="Asking the distributors…" className="h-14 w-64" />}
                    rescue={<ErrorNote>The parts could not be priced.</ErrorNote>}
                >
                    {pricing && <Cost pricing={pricing} />}
                </Deferred>
            </div>
            {pricing && pricing.unanswered.length > 0 && <Unanswered pricing={pricing} />}

            <div role="group" aria-label="Show lines" className="flex flex-wrap gap-2">
                {tab('all', 'All lines', lines.length)}
                {tab('unmatched', 'To decide', open.length)}
                {tab('models', 'Missing models', incomplete.length)}
                {pricing && tab('buying', 'Short or single source', buying.length)}
            </div>

            {shown.length === 0 ? (
                <Empty>No line is left in this view.</Empty>
            ) : (
                <Table
                    label="Lines"
                    head={[
                        'Line',
                        'Asked for',
                        'Part',
                        'Models',
                        { label: 'Needed', align: 'right' },
                        'Buy',
                        { label: 'Cost', align: 'right' },
                    ]}
                >
                    {shown.map((line) => (
                        <Line
                            key={line.row}
                            token={list.token}
                            line={line}
                            boards={boards}
                            price={prices.get(line.row)}
                            currency={pricing?.currency ?? null}
                        />
                    ))}
                </Table>
            )}

            {skipped.length > 0 && (
                <details className="text-sm text-ink-2">
                    <summary>
                        {skipped.length} {skipped.length === 1 ? 'line names' : 'lines name'} no part
                    </summary>
                    <ul className="mt-2 space-y-0.5">
                        {skipped.map(([row, text]) => (
                            <li key={row} className="break-words">
                                Line {row}: <span className="font-mono text-xs">{text || 'empty'}</span>
                            </li>
                        ))}
                    </ul>
                </details>
            )}
        </AppLayout>
    );
}

function Unanswered({ pricing }: { pricing: ListPricing }) {
    const reasons = new Map<string, string[]>();
    for (const { mpn, distributor, timed_out, reason } of pricing.unanswered) {
        const why = `${distributor} ${timed_out ? 'took too long to answer' : `gave no answer${reason ? ` (${reason})` : ''}`}`;
        reasons.set(why, [...(reasons.get(why) ?? []), mpn]);
    }
    return (
        <ErrorNote>
            {[...reasons].map(([why, parts]) => (
                <p key={why}>
                    {why} for{' '}
                    {parts.length > 6
                        ? `${parts.slice(0, 6).join(', ')} and ${parts.length - 6} more`
                        : parts.join(', ')}
                    .
                </p>
            ))}
            <p>The total uses the last recorded offers of these parts, if there are any.</p>
        </ErrorNote>
    );
}

type OrderProps = { token: string; boards: number; currency: string; currencies: string[] };

function Order({ token, boards, currency, currencies }: OrderProps) {
    const [text, setText] = useState(String(boards));
    const visit = (options: { boards: number; currency: string }) =>
        router.get(`/lists/${token}`, options, { preserveState: true, preserveScroll: true, replace: true });
    const wanted = () => Math.max(1, Math.floor(Number(text)) || 1);
    const submit = (event: FormEvent) => {
        event.preventDefault();
        setText(String(wanted()));
        visit({ boards: wanted(), currency });
    };
    return (
        <form onSubmit={submit} className="flex flex-wrap items-end gap-2">
            <label className="flex flex-col gap-1 text-sm font-medium text-ink-2">
                Boards to build
                <input
                    type="number"
                    inputMode="numeric"
                    min={1}
                    max={1000000}
                    value={text}
                    onChange={(event) => setText(event.target.value)}
                    className={`${inputClass} w-32 tabular-nums`}
                />
            </label>
            <label className="flex flex-col gap-1 text-sm font-medium text-ink-2">
                Currency
                <select
                    value={currency}
                    onChange={(event) => visit({ boards: wanted(), currency: event.target.value })}
                    className={inputClass}
                >
                    {currencies.map((code) => (
                        <option key={code}>{code}</option>
                    ))}
                </select>
            </label>
            <button type="submit" className={secondaryButtonClass} disabled={text === String(boards)}>
                Price it
            </button>
        </form>
    );
}

function Cost({ pricing }: { pricing: ListPricing }) {
    const short = pricing.lines.filter((line) => line.missing > 0).length;
    const single = pricing.lines.filter((line) => line.single_source).length;
    return (
        <dl className="flex flex-wrap gap-x-8 gap-y-2 text-sm">
            <div>
                <dt className="text-ink-2">
                    Parts for {formatCount(pricing.boards)} {pricing.boards === 1 ? 'board' : 'boards'}
                </dt>
                <dd className="text-lg font-semibold tabular-nums">{formatMoney(pricing.total, pricing.currency)}</dd>
                {pricing.orders.length > 0 && (
                    <dd className="text-ink-3">
                        from {pricing.orders.map((order) => sourceName(order.connection)).join(', ')}
                    </dd>
                )}
                {pricing.rate_date && (
                    <dd className="text-ink-3">
                        Converted at the rates of {pricing.rate_date}
                        {pricing.rate_source && ` (${sourceName(pricing.rate_source)})`}
                    </dd>
                )}
            </div>
            <div>
                <dt className="text-ink-2">Lines short</dt>
                <dd className={`text-lg font-semibold tabular-nums ${short > 0 ? 'text-bad' : ''}`}>{short}</dd>
            </div>
            <div>
                <dt className="text-ink-2">Single source</dt>
                <dd className={`text-lg font-semibold tabular-nums ${single > 0 ? 'text-warn' : ''}`}>{single}</dd>
            </div>
        </dl>
    );
}

type LineProps = {
    token: string;
    line: ListLine;
    boards: number;
    price?: LinePrice;
    /** None while the distributors are being asked. */
    currency: string | null;
};

function Line({ token, line, boards, price, currency }: LineProps) {
    const [tone, label] = STATES[line.state];
    const idle = line.state === 'not_populated';
    return (
        <tr className={idle ? 'text-ink-3' : undefined}>
            <Td className="text-ink-3 tabular-nums">{line.row}</Td>
            <Td className="min-w-28 sm:min-w-44">
                <span className="font-medium break-all">{line.asked}</span>
                {line.asked_manufacturer && <span className="block text-ink-2">{line.asked_manufacturer}</span>}
                {line.designators.length > 0 && <Designators names={line.designators} />}
                {line.warnings.map((warning, i) => (
                    <span key={i} className="block text-xs text-warn">
                        {warningText(warning)}
                    </span>
                ))}
            </Td>
            <Td className="min-w-44 sm:min-w-56">
                {line.part && (
                    <>
                        <PartLink part={line.part} />
                        <span className="block text-ink-3">{line.part.package}</span>
                    </>
                )}
                {line.state !== 'exact' && (
                    <span className="flex flex-wrap items-center gap-2">
                        <Badge tone={tone}>{label}</Badge>
                        {line.state === 'confirmed' && <Pick token={token} row={line.row} part={null} label="Undo" />}
                    </span>
                )}
                {line.state === 'none' && (
                    <Link
                        href={`/parts?q=${encodeURIComponent(line.asked)}`}
                        className={`mt-1 inline-block ${linkClass}`}
                    >
                        Search for it
                    </Link>
                )}
                {line.doubt && <p className="mt-1 text-ink-2">{DOUBTS[line.doubt]}</p>}
                {line.candidates.length > 0 && (
                    <ul className="mt-1 flex flex-col gap-1">
                        {line.candidates.map((candidate) => (
                            <li
                                key={candidate.id}
                                className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1"
                            >
                                <span className="min-w-0">
                                    <PartLink part={candidate} />
                                    {candidate.package && <span className="text-ink-3"> {candidate.package}</span>}
                                </span>
                                <Pick token={token} row={line.row} part={candidate.id} label="Use this" />
                            </li>
                        ))}
                    </ul>
                )}
            </Td>
            <Td>{line.part && <ModelMarks part={line.part} />}</Td>
            <Td right>{idle ? '–' : formatCount(line.quantity * boards)}</Td>
            <Td className="min-w-40">
                <Buy price={price} waiting={currency === null && line.part !== null} />
            </Td>
            <Td right className="font-medium">
                {price &&
                    currency &&
                    price.buys.length > 0 &&
                    formatMoney(
                        price.buys.reduce((sum, buy) => sum + buy.total, 0),
                        currency,
                    )}
            </Td>
        </tr>
    );
}

function Buy({ price, waiting }: { price?: LinePrice; waiting: boolean }) {
    if (!price) return waiting ? <span className="text-ink-3">Asking…</span> : null;
    return (
        <>
            {price.buys.map((buy) => (
                <span key={`${buy.distributor}/${buy.sku}`} className="block">
                    {formatCount(buy.quantity)} from {sourceName(buy.distributor)}{' '}
                    <span className="text-ink-3">{buy.sku}</span>
                </span>
            ))}
            {price.bought_with_row !== null && (
                <span className="block text-ink-3">Bought with line {price.bought_with_row}</span>
            )}
            {price.missing > 0 && (
                <span className="block font-medium text-bad">{formatCount(price.missing)} short</span>
            )}
            {price.single_source && <span className="block text-warn">Single source</span>}
            {price.sources.length === 0 && price.bought_with_row === null && (
                <span className="block text-ink-3">No offer with a price</span>
            )}
        </>
    );
}

function PartLink({ part }: { part: ListPart }) {
    return (
        <Link href={`/parts/${part.id}`} className={linkClass}>
            <span className="font-medium break-all">{part.mpn}</span>{' '}
            <span className="text-ink-2">{part.manufacturer}</span>
        </Link>
    );
}

function Pick({ token, row, part, label }: { token: string; row: number; part: string | null; label: string }) {
    const [busy, setBusy] = useState(false);
    const pick = () =>
        router.post(
            `/lists/${token}/picks`,
            { row, part },
            { preserveScroll: true, preserveState: true, onStart: () => setBusy(true), onFinish: () => setBusy(false) },
        );
    return (
        <button
            type="button"
            disabled={busy}
            onClick={pick}
            className="h-7 rounded border border-line-strong bg-panel px-2 text-xs font-medium whitespace-nowrap text-ink hover:bg-sunken disabled:opacity-50"
        >
            {label}
        </button>
    );
}

function ModelMarks({ part }: { part: ListPart }) {
    return (
        <ul className="flex flex-col gap-0.5 whitespace-nowrap">
            {KINDS.map((kind) => {
                const model = part[kind];
                if (model.state === 'available') {
                    return (
                        <li key={kind} className="flex items-center gap-1.5 text-ink-2">
                            <Icon name="check" className="size-3.5 text-good" />
                            {MODELS[kind]}
                        </li>
                    );
                }
                const impossible = model.state === 'impossible';
                return (
                    <li key={kind} title={impossible ? model.reason : undefined} className="flex items-center gap-1.5">
                        <Icon
                            name={impossible ? 'cross' : 'dash'}
                            className={`size-3.5 ${impossible ? 'text-bad' : 'text-warn'}`}
                        />
                        <Link href={`/parts/${part.id}`} className={linkClass}>
                            {MODELS[kind]} {impossible ? 'cannot be made' : 'missing'}
                        </Link>
                    </li>
                );
            })}
        </ul>
    );
}

const FEW = 8;

function Designators({ names }: { names: string[] }) {
    return (
        <span title={names.join(', ')} className="block text-ink-3">
            {names.slice(0, FEW).join(', ')}
            {names.length > FEW && ` and ${names.length - FEW} more`}
        </span>
    );
}

function warningText(warning: LineWarning): string {
    switch (warning.warning) {
        case 'quantity_mismatch':
            return `The list says ${warning.stated} ${warning.stated === 1 ? 'piece' : 'pieces'} but names ${warning.designators} ${warning.designators === 1 ? 'place' : 'places'}.`;
        case 'quantity_unreadable':
            return `The quantity “${warning.text}” could not be read.`;
    }
}
