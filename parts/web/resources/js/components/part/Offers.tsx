import { Link } from '@inertiajs/react';
import { useEffect, useState } from 'react';

import OfferHistoryChart from '@/components/OfferHistoryChart';
import { Badge, Empty, ErrorNote, Icon, Loading, Table, Td, linkClass } from '@/components/ui';
import { formatAge, formatCount, formatMoney } from '@/lib/format';
import { requestJson } from '@/lib/http';
import { LIFECYCLES, packagingName, sourceName } from '@/lib/names';
import { ranked } from '@/lib/pricing';
import type { Quote } from '@/lib/pricing';
import type { AccountOffers as Account, Offer, OffersView } from '@/types/views';

const RAISED: Record<Quote['raised'], string | null> = {
    no: null,
    to_minimum: 'minimum order',
    to_multiple: 'next full pack',
    to_cheaper_break: 'more pieces cost less in total',
};

export function QuantityField({ quantity, onChange }: { quantity: number; onChange: (quantity: number) => void }) {
    const [text, setText] = useState(String(quantity));
    return (
        <label className="flex items-center gap-2 text-sm font-medium text-ink-2">
            Quantity
            <input
                type="number"
                inputMode="numeric"
                min={1}
                step={1}
                value={text}
                onChange={(event) => {
                    setText(event.target.value);
                    const next = Math.floor(Number(event.target.value));
                    if (next >= 1) onChange(next);
                }}
                onBlur={() => setText(String(quantity))}
                className="h-9 w-28 rounded-md border border-line-strong bg-panel px-2.5 text-base text-ink tabular-nums sm:text-sm"
            />
        </label>
    );
}

export default function Offers({ view, quantity }: { view: OffersView; quantity: number }) {
    return (
        <div className="flex flex-col gap-3">
            {view.offers.length > 0 ? (
                <OfferTable offers={view.offers} quantity={quantity} />
            ) : view.unanswered.length === 0 ? (
                <Empty title="No distributor lists this part">
                    None of the connected distributors has a product number for it.
                </Empty>
            ) : null}
            {view.unanswered.length > 0 && (
                <ul className="rounded-md border border-line bg-panel px-3 py-2 text-sm text-ink-2">
                    {view.unanswered.map((missing) => (
                        <li key={`${missing.distributor}/${missing.sku}`} className="flex items-start gap-2 py-0.5">
                            <Icon name="alert" className="mt-0.5 size-4 text-warn" />
                            <span className="min-w-0 break-words">
                                {missing.distributor} {missing.timed_out ? 'took too long to answer' : 'gave no answer'}{' '}
                                for {missing.sku}
                                {!missing.timed_out && missing.reason && `: ${missing.reason}`}.
                                {missing.recorded && ' The offer above is the one recorded last.'}
                            </span>
                        </li>
                    ))}
                </ul>
            )}
        </div>
    );
}

function OfferTable({ offers, quantity }: { offers: Offer[]; quantity: number }) {
    const [open, setOpen] = useState<string | null>(null);
    return (
        <Table
            label="Offers"
            head={[
                'Distributor',
                { label: 'Stock', align: 'right' },
                { label: 'Unit price', align: 'right' },
                { label: 'Total', align: 'right' },
                { label: 'Order', align: 'right' },
                { label: 'Minimum', align: 'right' },
                'Packaging',
                'Asked',
            ]}
        >
            {ranked(offers, quantity).flatMap(({ offer, quote }) => {
                const key = `${offer.connection}/${offer.sku}/${offer.currency}`;
                const stale = Date.parse(offer.expires) < Date.now();
                const row = (
                    <tr key={key}>
                        <Td className="min-w-32">
                            <span className="font-medium">{sourceName(offer.connection)}</span>
                            <span className="block text-ink-2">
                                {offer.url ? (
                                    <a href={offer.url} target="_blank" rel="noreferrer" className={linkClass}>
                                        {offer.sku}
                                    </a>
                                ) : (
                                    offer.sku
                                )}
                            </span>
                            {LIFECYCLES[offer.lifecycle] && <Badge tone="warn">{LIFECYCLES[offer.lifecycle]}</Badge>}
                        </Td>
                        <Td right className={quote?.inStock ? 'text-good' : 'text-bad'}>
                            {offer.stock > 0 ? formatCount(offer.stock) : 'None'}
                            {offer.stock > 0 && quote && !quote.inStock && (
                                <span className="block text-xs">Not enough</span>
                            )}
                        </Td>
                        <Td right className="font-medium">
                            {quote ? formatMoney(quote.unitPrice, offer.currency) : 'No price'}
                            {offer.price_breaks.length > 1 && (
                                <button
                                    type="button"
                                    aria-expanded={open === key}
                                    onClick={() => setOpen(open === key ? null : key)}
                                    className={`block w-full text-right text-xs font-normal ${linkClass}`}
                                >
                                    {open === key ? 'Hide price breaks' : 'Price breaks'}
                                </button>
                            )}
                        </Td>
                        <Td right className="font-medium">
                            {quote ? formatMoney(quote.total, offer.currency) : '–'}
                        </Td>
                        <Td right>
                            {quote ? formatCount(quote.quantity) : '–'}
                            {quote && RAISED[quote.raised] && (
                                <span className="block text-xs text-ink-3">{RAISED[quote.raised]}</span>
                            )}
                        </Td>
                        <Td right>
                            {formatCount(offer.moq)}
                            {offer.order_multiple !== null && offer.order_multiple > 1 && (
                                <span className="block text-xs text-ink-3">
                                    in steps of {formatCount(offer.order_multiple)}
                                </span>
                            )}
                        </Td>
                        <Td className="text-ink-2">
                            {offer.packaging.map(packagingName).join(', ') || (
                                <span className="text-ink-3">Not stated</span>
                            )}
                        </Td>
                        <Td className="whitespace-nowrap text-ink-2">
                            {formatAge(offer.fetched)}
                            {stale && (
                                <span className="block">
                                    <Badge tone="warn">Out of date</Badge>
                                </span>
                            )}
                        </Td>
                    </tr>
                );
                if (open !== key) return [row];
                return [
                    row,
                    <tr key={`${key}/more`}>
                        <td colSpan={8} className="bg-sunken/50 px-3 py-3">
                            <div className="flex flex-wrap gap-x-10 gap-y-4">
                                <dl className="grid grid-cols-[auto_auto] gap-x-6 gap-y-0.5 self-start text-sm tabular-nums">
                                    {offer.price_breaks.map(([from, price]) => (
                                        <div key={from} className="contents">
                                            <dt className="text-right text-ink-2">from {formatCount(from)}</dt>
                                            <dd className="text-right font-medium">
                                                {formatMoney(price, offer.currency)}
                                            </dd>
                                        </div>
                                    ))}
                                </dl>
                                <div className="min-w-0 flex-1 basis-72">
                                    <OfferHistoryChart offer={offer} />
                                </div>
                            </div>
                        </td>
                    </tr>,
                ];
            })}
        </Table>
    );
}

/** Prices under the user's own accounts. They stay in this component: their terms forbid storing them. */
export function AccountOffers({ part, quantity, signedIn }: { part: string; quantity: number; signedIn: boolean }) {
    const [account, setAccount] = useState<Account | null>(null);
    const [failed, setFailed] = useState(false);
    useEffect(() => {
        if (!signedIn) return;
        let cancelled = false;
        requestJson<Account>(`/parts/${part}/account-offers`)
            .then((answer) => !cancelled && setAccount(answer))
            .catch(() => !cancelled && setFailed(true));
        return () => {
            cancelled = true;
        };
    }, [part, signedIn]);

    if (!signedIn) {
        return (
            <p className="text-sm text-ink-2">
                Prices from DigiKey, Mouser and Farnell are only shown under your own account.{' '}
                <Link href="/login" className={linkClass}>
                    Sign in
                </Link>
            </p>
        );
    }
    if (failed) return <ErrorNote>The offers of your distributor accounts could not be loaded.</ErrorNote>;
    if (!account) return <Loading label="Asking your distributor accounts…" className="h-16" />;

    const offers = account.distributors.flatMap((distributor) =>
        distributor.state === 'answered' ? distributor.offers : [],
    );
    return (
        <div className="flex flex-col gap-2">
            <h3 className="text-sm font-semibold">Your distributor accounts</h3>
            {offers.length > 0 && <OfferTable offers={offers} quantity={quantity} />}
            <ul className="flex flex-col gap-1 text-sm text-ink-2">
                {account.distributors.map((distributor) => (
                    <li key={distributor.id}>
                        {distributor.name}:{' '}
                        {distributor.state === 'not_connected'
                            ? 'no account connected'
                            : distributor.state === 'timed_out'
                              ? 'took too long to answer'
                              : distributor.state === 'no_answer'
                                ? `gave no answer${distributor.reason ? ` (${distributor.reason})` : ''}`
                                : distributor.offers.length === 0
                                  ? 'does not list this part'
                                  : 'shown above'}
                    </li>
                ))}
            </ul>
            <Link href="/accounts" className={`self-start text-sm ${linkClass}`}>
                {account.distributors.every((distributor) => distributor.state === 'not_connected')
                    ? 'Connect an account'
                    : 'Manage your accounts'}
            </Link>
        </div>
    );
}
