import { Link, router } from '@inertiajs/react';
import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';

import { Thumbnails } from '@/components/Thumbnail';
import { Empty, Icon, QualityMark, inputClass, linkClass, secondaryButtonClass } from '@/components/ui';
import AppLayout, { useSearchKey } from '@/layouts/AppLayout';
import { formatAge, formatCount, formatMoney } from '@/lib/format';
import { LICENCES, sourceName } from '@/lib/names';
import type { Facet, Filters, Mention, PartRow, SearchPage } from '@/types/views';

const TYPING_PAUSE = 200;

const TOGGLES = [
    ['symbol', 'With symbol'],
    ['footprint', 'With footprint'],
    ['body', 'With 3D model'],
    ['in_stock', 'In stock'],
] as const;

function params(filters: Filters, page = 1): Record<string, string> {
    const out: Record<string, string> = {};
    for (const [key, value] of Object.entries(filters)) {
        if (value === true) out[key] = 'true';
        else if (typeof value === 'string' && value !== '') out[key] = value;
    }
    if (page > 1) out.page = String(page);
    return out;
}

export default function Index({ results }: { results: SearchPage }) {
    const { rows, total, page, pages, mentions, mentions_total, facets } = results;
    const [filters, setFilters] = useState<Filters>(results.filters);
    const [busy, setBusy] = useState(false);
    const field = useRef<HTMLInputElement>(null);
    const list = useRef<HTMLUListElement>(null);
    const typing = useRef<number | undefined>(undefined);
    useSearchKey(field);
    useEffect(() => () => window.clearTimeout(typing.current), []);

    const visit = (next: Filters, to = 1, replace = true) =>
        router.get('/parts', params(next, to), {
            only: ['results'],
            preserveState: true,
            preserveScroll: to === page,
            replace,
            onStart: () => setBusy(true),
            onFinish: () => setBusy(false),
        });
    const change = (part: Partial<Filters>) => {
        window.clearTimeout(typing.current);
        const next = { ...filters, ...part };
        setFilters(next);
        visit(next, 1, false);
    };
    const type = (q: string) => {
        const next = { ...filters, q };
        setFilters(next);
        window.clearTimeout(typing.current);
        // Each letter replaces the last entry, so "back" leaves the search instead of undoing letters.
        typing.current = window.setTimeout(() => visit(next), TYPING_PAUSE);
    };

    const filtered = Object.entries(params({ ...filters, q: '' })).length > 0;
    const links = () => [...(list.current?.querySelectorAll<HTMLAnchorElement>('a[data-row]') ?? [])];
    const move = (event: KeyboardEvent) => {
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
        const all = links();
        const at = all.indexOf(document.activeElement as HTMLAnchorElement);
        event.preventDefault();
        if (event.key === 'ArrowUp' && at === 0) field.current?.focus();
        else all[Math.max(0, Math.min(all.length - 1, at + (event.key === 'ArrowDown' ? 1 : -1)))]?.focus();
    };

    return (
        <AppLayout title={results.filters.q ? `${results.filters.q} · Parts` : 'Parts'} bare search={false}>
            <h1 className="sr-only">Parts</h1>
            <div className="flex flex-col gap-3">
                <div className="relative">
                    <Icon name="search" className="absolute top-3.5 left-3 size-4 text-ink-3" />
                    <input
                        ref={field}
                        type="search"
                        value={filters.q}
                        autoFocus
                        aria-label="Search parts"
                        placeholder="Part number, manufacturer, distributor number or description"
                        onChange={(event) => type(event.target.value)}
                        onKeyDown={(event) => {
                            if (event.key === 'ArrowDown') {
                                event.preventDefault();
                                links()[0]?.focus();
                            }
                            if (event.key === 'Enter') {
                                window.clearTimeout(typing.current);
                                visit(filters);
                            }
                        }}
                        className="h-11 w-full rounded-md border border-line-strong bg-panel pr-3 pl-9 text-base placeholder:text-ink-3"
                    />
                </div>
                <div className="flex flex-wrap items-center gap-2">
                    {TOGGLES.map(([key, label]) => (
                        <button
                            key={key}
                            type="button"
                            aria-pressed={filters[key]}
                            onClick={() => change({ [key]: !filters[key] })}
                            className="inline-flex h-9 items-center gap-1.5 rounded-md border border-line-strong bg-panel px-3 text-sm hover:bg-sunken aria-pressed:border-accent aria-pressed:bg-accent-soft aria-pressed:text-accent"
                        >
                            {filters[key] && <Icon name="check" />}
                            {label}
                        </button>
                    ))}
                    <FacetSelect
                        label="Manufacturer"
                        facets={facets.manufacturers}
                        value={filters.manufacturer}
                        onChange={(manufacturer) => change({ manufacturer })}
                    />
                    <FacetSelect
                        label="Package"
                        facets={facets.packages}
                        value={filters.package}
                        onChange={(value) => change({ package: value })}
                    />
                    <FacetSelect
                        label="Licence"
                        facets={Object.keys(LICENCES).map((value) => ({ value, count: 0 }))}
                        value={filters.licence}
                        names={LICENCES}
                        onChange={(licence) => change({ licence })}
                    />
                    {filtered && (
                        <button
                            type="button"
                            className={`h-9 px-1 text-sm ${linkClass}`}
                            onClick={() =>
                                change({
                                    symbol: false,
                                    footprint: false,
                                    body: false,
                                    in_stock: false,
                                    manufacturer: null,
                                    package: null,
                                    licence: null,
                                })
                            }
                        >
                            Clear filters
                        </button>
                    )}
                </div>
            </div>

            <p role="status" className="text-sm text-ink-2">
                {busy ? 'Searching…' : `${formatCount(total)} ${total === 1 ? 'part' : 'parts'}`}
            </p>

            {rows.length === 0 ? (
                <Nothing filters={results.filters} filtered={filtered} mentions={mentions_total} />
            ) : (
                <ul
                    ref={list}
                    onKeyDown={move}
                    className={`divide-y divide-line rounded-md border border-line bg-panel ${busy ? 'opacity-60' : ''}`}
                >
                    {rows.map((row) => (
                        <Row key={row.id} row={row} />
                    ))}
                </ul>
            )}

            {pages > 1 && (
                <nav aria-label="Pages" className="flex items-center justify-between text-sm">
                    <button
                        type="button"
                        className={secondaryButtonClass}
                        disabled={page <= 1}
                        onClick={() => visit(filters, page - 1, false)}
                    >
                        Previous
                    </button>
                    <span className="text-ink-2">
                        Page {page} of {pages}
                    </span>
                    <button
                        type="button"
                        className={secondaryButtonClass}
                        disabled={page >= pages}
                        onClick={() => visit(filters, page + 1, false)}
                    >
                        Next
                    </button>
                </nav>
            )}

            {mentions.length > 0 && <Mentions mentions={mentions} total={mentions_total} />}
        </AppLayout>
    );
}

function FacetSelect({
    label,
    facets,
    value,
    names,
    onChange,
}: {
    label: string;
    facets: Facet[];
    value: string | null;
    names?: Record<string, string>;
    onChange: (value: string | null) => void;
}) {
    // A chosen value stays in the list even when nothing matches it any more.
    const options = value && !facets.some((facet) => facet.value === value) ? [{ value, count: 0 }, ...facets] : facets;
    return (
        <select
            aria-label={label}
            value={value ?? ''}
            onChange={(event) => onChange(event.target.value || null)}
            className={`${inputClass} max-w-48 ${value ? 'border-accent bg-accent-soft text-accent' : ''}`}
        >
            <option value="">{label}: any</option>
            {options.map((facet) => (
                <option key={facet.value} value={facet.value}>
                    {names?.[facet.value] ?? facet.value}
                    {facet.count > 0 && ` (${facet.count})`}
                </option>
            ))}
        </select>
    );
}

function Row({ row }: { row: PartRow }) {
    return (
        <li className="relative grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-2 px-3 py-2.5 hover:bg-sunken/60 lg:grid-cols-[auto_minmax(0,1fr)_9rem_9rem_11rem] lg:items-center">
            <Thumbnails models={row.models} />
            <div className="col-span-2 min-w-0 lg:col-span-1">
                <div className="flex flex-wrap items-baseline gap-x-2">
                    <Link
                        data-row
                        href={`/parts/${row.id}`}
                        className="font-semibold break-all after:absolute after:inset-0 focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-accent"
                    >
                        {row.mpn}
                    </Link>
                    <span className="min-w-0 truncate text-sm text-ink-2">{row.manufacturer}</span>
                </div>
                {row.description && <p className="truncate text-sm text-ink-3">{row.description}</p>}
            </div>
            <Cell>
                <span className="block truncate text-sm" title={row.package ?? undefined}>
                    {row.package ?? <span className="text-ink-3">Package unknown</span>}
                </span>
            </Cell>
            <Cell>
                <QualityMark quality={row.quality} />
            </Cell>
            <Cell>
                <BestOffer row={row} />
            </Cell>
        </li>
    );
}

function Cell({ children }: { children: ReactNode }) {
    return <div className="col-span-2 min-w-0 lg:col-span-1">{children}</div>;
}

function BestOffer({ row }: { row: PartRow }) {
    const offer = row.best_offer;
    return (
        <div className="flex flex-wrap items-baseline gap-x-2 text-sm lg:flex-col lg:items-end lg:gap-x-0">
            {offer ? (
                <span title={`Price for ${offer.quantity}, ${formatAge(offer.fetched)}`}>
                    <span className="font-medium tabular-nums">{formatMoney(offer.unit_price, offer.currency)}</span>{' '}
                    <span className="text-ink-3">{sourceName(offer.connection)}</span>
                </span>
            ) : (
                <span className="text-ink-3">No price recorded</span>
            )}
            <span className={`text-xs tabular-nums ${row.stock ? 'text-good' : 'text-ink-3'}`}>
                {row.stock === null
                    ? 'Stock unknown'
                    : row.stock > 0
                      ? `${formatCount(row.stock)} in stock`
                      : 'Out of stock'}
            </span>
        </div>
    );
}

function Nothing({ filters, filtered, mentions }: { filters: Filters; filtered: boolean; mentions: number }) {
    if (!filters.q && !filtered) {
        return <Empty title="There are no parts yet">Sync a source to fill the library.</Empty>;
    }
    return (
        <Empty title={filters.q ? `No part matches “${filters.q}”` : 'No part matches these filters'}>
            {mentions > 0
                ? 'A datasheet names it, though; see below.'
                : filtered
                  ? 'Fewer filters may find more.'
                  : 'Check the spelling, or search for the beginning of the number only.'}
        </Empty>
    );
}

function Mentions({ mentions, total }: { mentions: Mention[]; total: number }) {
    return (
        <section aria-labelledby="mentions" className="flex flex-col gap-2 pt-2">
            <h2 id="mentions" className="text-sm font-medium text-ink-2">
                Only named in datasheets
            </h2>
            <p className="max-w-prose text-sm text-ink-3">
                Ordering tables list these numbers, but no library or distributor confirms them.
            </p>
            <ul className="grid gap-x-6 text-sm text-ink-2 sm:grid-cols-2">
                {mentions.map((mention) => (
                    <li key={mention.id} className="min-w-0 py-1 break-words">
                        <Link href={`/mentions/${mention.id}`} className={linkClass}>
                            {mention.mpn}
                        </Link>{' '}
                        <span>{mention.manufacturer}</span>
                        {mention.named_by && (
                            <span className="text-ink-3">, in the datasheet of {mention.named_by}</span>
                        )}
                    </li>
                ))}
            </ul>
            {total > mentions.length && (
                <p className="text-sm text-ink-3">
                    {formatCount(total - mentions.length)} more. A longer number narrows them down.
                </p>
            )}
        </section>
    );
}
