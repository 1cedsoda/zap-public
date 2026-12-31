import type { Offer } from '@/types/views';

export type Quote = {
    quantity: number;
    unitPrice: number;
    total: number;
    raised: 'no' | 'to_minimum' | 'to_multiple' | 'to_cheaper_break';
    inStock: boolean;
};

type Priced = Pick<Offer, 'price_breaks' | 'moq' | 'order_multiple' | 'stock'>;

/**
 * The cheapest valid order of at least `wanted` pieces, as `zs_supply::price::quote` computes it; here so
 * that a changed quantity reprices without a request.
 */
export function quote(offer: Priced, wanted: number): Quote | null {
    if (wanted <= 0) return null;
    const multiple = Math.max(offer.order_multiple ?? 1, 1);
    const up = (quantity: number) => Math.ceil(quantity / multiple) * multiple;
    const breaks = offer.price_breaks
        .filter(([, price]) => Number.isFinite(price) && price > 0)
        .sort((a, b) => a[0] - b[0]);
    if (breaks.length === 0) return null;
    const at = (quantity: number, raised: Quote['raised']): Quote | null => {
        const price = breaks.filter(([from]) => from <= quantity).at(-1)?.[1];
        if (price === undefined) return null;
        return { quantity, unitPrice: price, total: price * quantity, raised, inStock: offer.stock >= quantity };
    };
    const minimum = Math.max(wanted, offer.moq, breaks[0][0]);
    const base = up(minimum);
    let best = at(base, base > minimum ? 'to_multiple' : base > wanted ? 'to_minimum' : 'no');
    if (!best) return null;
    for (const [from] of breaks) {
        const higher = up(from) > base ? at(up(from), 'to_cheaper_break') : null;
        if (higher && higher.total < best.total && (higher.inStock || !best.inStock)) best = higher;
    }
    return best;
}

/** Cheapest first among offers that can ship; then those that cannot; offers without a price last. */
export function ranked<T extends Priced & { currency: string }>(
    offers: T[],
    wanted: number,
): { offer: T; quote: Quote | null }[] {
    return offers
        .map((offer) => ({ offer, quote: quote(offer, wanted) }))
        .sort((a, b) => {
            const group = (entry: { quote: Quote | null }) => (!entry.quote ? 2 : entry.quote.inStock ? 0 : 1);
            return (
                group(a) - group(b) ||
                a.offer.currency.localeCompare(b.offer.currency) ||
                (a.quote?.total ?? 0) - (b.quote?.total ?? 0)
            );
        });
}
