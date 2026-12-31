import { describe, expect, it } from 'vite-plus/test';

import { quote, ranked } from './pricing';

const offer = (over: Partial<Parameters<typeof quote>[0]> = {}) => ({
    stock: 10_000,
    moq: 1,
    order_multiple: null,
    price_breaks: [
        [1, 0.2],
        [100, 0.1],
    ] as [number, number][],
    ...over,
});

describe('quote', () => {
    it('takes the price break of the quantity', () => {
        expect(quote(offer(), 10)).toMatchObject({ quantity: 10, unitPrice: 0.2, raised: 'no' });
        expect(quote(offer(), 100)).toMatchObject({ quantity: 100, unitPrice: 0.1 });
    });

    it('raises to the minimum order and to full packs, and says which', () => {
        expect(quote(offer({ moq: 20 }), 5)).toMatchObject({ quantity: 20, raised: 'to_minimum' });
        expect(quote(offer({ order_multiple: 25 }), 30)).toMatchObject({ quantity: 50, raised: 'to_multiple' });
    });

    it('buys more when that costs less in total', () => {
        expect(quote(offer(), 60)).toMatchObject({ quantity: 100, raised: 'to_cheaper_break' });
    });

    it('does not raise beyond the stock for a cheaper break', () => {
        expect(quote(offer({ stock: 80 }), 60)).toMatchObject({ quantity: 60, inStock: true });
    });

    it('gives nothing without a price', () => {
        expect(quote(offer({ price_breaks: [] }), 1)).toBeNull();
        expect(quote(offer(), 0)).toBeNull();
    });
});

describe('ranked', () => {
    it('puts what can ship first, then the cheapest, and offers without a price last', () => {
        const list = [
            { id: 'none', currency: 'USD', ...offer({ price_breaks: [] }) },
            { id: 'empty', currency: 'USD', ...offer({ stock: 0, price_breaks: [[1, 0.01]] }) },
            { id: 'dear', currency: 'USD', ...offer({ price_breaks: [[1, 0.5]] }) },
            { id: 'cheap', currency: 'USD', ...offer() },
        ];
        expect(ranked(list, 1).map(({ offer }) => offer.id)).toEqual(['cheap', 'dear', 'empty', 'none']);
    });
});
