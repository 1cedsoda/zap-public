import { formatMoney, formatTime } from '@/lib/format';
import type { Offer } from '@/types/views';

const W = 360;
const H = 120;
const PAD = { left: 44, right: 44, top: 10, bottom: 20 };

/** Stock (bars) and unit price at quantity 1 (line) per recorded fetch. */
export default function OfferHistoryChart({ offer }: { offer: Offer }) {
    const history = [...offer.history].sort((a, b) => Date.parse(a[0]) - Date.parse(b[0]));
    if (history.length < 2) {
        return (
            <p className="text-sm text-ink-3">
                Stock and price over time appear once they have been asked more than once.
            </p>
        );
    }

    const times = history.map(([time]) => Date.parse(time));
    const t0 = Math.min(...times);
    const t1 = Math.max(...times);
    const maxStock = Math.max(1, ...history.map(([, stock]) => stock));
    const prices = history.map(([, , price]) => price).filter((price): price is number => price !== null);
    const lo = prices.length ? Math.min(...prices) : 0;
    const hi = prices.length ? Math.max(...prices) : 1;
    const span = hi - lo || hi || 1;

    const x = (t: number) => PAD.left + ((t - t0) / (t1 - t0 || 1)) * (W - PAD.left - PAD.right);
    const yStock = (s: number) => H - PAD.bottom - (s / maxStock) * (H - PAD.top - PAD.bottom);
    const yPrice = (p: number) => H - PAD.bottom - ((p - lo) / span) * (H - PAD.top - PAD.bottom) * 0.9;
    const line = history
        .map(([time, , price]) =>
            price === null ? null : `${x(Date.parse(time)).toFixed(1)},${yPrice(price).toFixed(1)}`,
        )
        .filter((point): point is string => point !== null)
        .join(' ');

    return (
        <svg
            viewBox={`0 0 ${W} ${H}`}
            className="w-full max-w-md text-ink-3"
            role="img"
            aria-label={`Stock and unit price of ${offer.sku} over time`}
        >
            <line
                x1={PAD.left}
                y1={H - PAD.bottom}
                x2={W - PAD.right}
                y2={H - PAD.bottom}
                stroke="currentColor"
                strokeWidth={0.5}
            />
            {history.map(([time, stock], i) => (
                <rect
                    key={i}
                    x={x(Date.parse(time)) - 2}
                    y={yStock(stock)}
                    width={4}
                    height={H - PAD.bottom - yStock(stock)}
                    className="fill-ink-3/50"
                >
                    <title>{`${formatTime(time)}: ${stock} in stock`}</title>
                </rect>
            ))}
            <polyline points={line} fill="none" className="stroke-accent" strokeWidth={1.5} />
            <text x={4} y={PAD.top + 8} className="fill-ink-2 text-[9px]">
                {maxStock.toLocaleString()}
            </text>
            <text x={4} y={H - PAD.bottom} className="fill-ink-2 text-[9px]">
                stock
            </text>
            {prices.length > 0 && (
                <>
                    <text x={W - PAD.right + 4} y={yPrice(hi) + 3} className="fill-accent text-[9px]">
                        {formatMoney(hi, offer.currency)}
                    </text>
                    <text x={W - PAD.right + 4} y={yPrice(lo) + 3} className="fill-accent text-[9px]">
                        {formatMoney(lo, offer.currency)}
                    </text>
                </>
            )}
            <text x={PAD.left} y={H - 4} className="fill-current text-[9px]">
                {new Date(t0).toLocaleDateString()}
            </text>
            <text x={W - PAD.right} y={H - 4} textAnchor="end" className="fill-current text-[9px]">
                {new Date(t1).toLocaleDateString()}
            </text>
        </svg>
    );
}
