import type { Hash, Licence, Obligation, Unit, Value } from '@/types/engine';

const UNIT_SYMBOLS: Record<Unit, string> = {
    volt: 'V',
    ampere: 'A',
    ohm: 'Ω',
    farad: 'F',
    henry: 'H',
    hertz: 'Hz',
    watt: 'W',
    celsius: '°C',
    metre: 'm',
    second: 's',
    decibel: 'dB',
    percent: '%',
    one: '',
};

const PREFIXES: [number, string][] = [
    [1e9, 'G'],
    [1e6, 'M'],
    [1e3, 'k'],
    [1, ''],
    [1e-3, 'm'],
    [1e-6, 'µ'],
    [1e-9, 'n'],
];

/** Engineering notation like `zs_model::Value`'s `Display`, so the browser and the CLI print the same. */
export function engineering(value: number): string {
    const magnitude = Math.abs(value);
    const [scale, prefix]: [number, string] =
        magnitude === 0 ? [1, ''] : (PREFIXES.find(([s]) => magnitude >= s) ?? [1e-12, 'p']);
    const digits = (value / scale).toFixed(4).replace(/\.?0+$/, '');
    return `${digits} ${prefix}`;
}

export function formatValue(value: Value): string {
    switch (value.type) {
        case 'text':
            return value.text;
        case 'bool':
        case 'int':
            return String(value.value);
        case 'quantity':
            if (value.unit === 'celsius' || value.unit === 'decibel' || value.unit === 'percent') {
                return `${value.value} ${UNIT_SYMBOLS[value.unit]}`;
            }
            return `${engineering(value.value)}${UNIT_SYMBOLS[value.unit]}`;
        case 'range': {
            const side = (v: number | null) =>
                v === null ? '…' : value.unit === 'celsius' ? String(v) : engineering(v).trimEnd();
            return plainRange(`${side(value.min)} … ${side(value.max)} ${UNIT_SYMBOLS[value.unit]}`);
        }
        case 'set':
            return `{${value.items.map(formatValue).join(', ')}}`;
        case 'json':
            return pinsText(value.json) ?? JSON.stringify(value.json);
    }
}

/** A pin table that waits for a person, as its pins. */
function pinsText(json: unknown): string | null {
    const rows = (json as { rows?: { number: string; name: string }[] } | null)?.rows;
    if (!Array.isArray(rows)) return null;
    return `${rows.length} pins: ${rows.map((row) => `${row.number} ${row.name}`).join(', ')}`;
}

/** A range with an open end in words; the engine prints `… … 5.5 V`. */
export function plainRange(text: string): string {
    return text.replace(/^… … (?=\S)/, 'up to ').replace(/^(\S+(?: [GMkmµnp])?) … … /, 'from $1 ');
}
export function licenceLabel(licence: Licence): string {
    const cls = licence.class.replaceAll('_', ' ');
    return licence.spdx ? `${licence.spdx} (${cls})` : cls;
}

export function obligationText(obligation: Obligation): string {
    if (obligation === 'no_bulk_export') return 'no bulk export';
    if (obligation === 'no_store') return 'shown live only, never stored';
    if ('attribute' in obligation) return `attribute: ${obligation.attribute.text}`;
    if ('share_alike' in obligation) return `share alike: ${obligation.share_alike.spdx}`;
    return `link back: ${obligation.link_back.url}`;
}

export function hex(hash: Hash): string {
    return hash.startsWith('sha256:') ? hash.slice('sha256:'.length) : hash;
}

export function shortHash(hash: Hash): string {
    return hex(hash).slice(0, 12);
}

export function artifactUrl(hash: Hash): string {
    return `/artifacts/${hex(hash)}`;
}

export function rawUrl(hash: Hash, download = false): string {
    return `/artifacts/${hex(hash)}/raw${download ? '?download=true' : ''}`;
}

export function formatTime(time: string | null | undefined): string {
    if (!time) return '–';
    const date = new Date(time);
    return Number.isNaN(date.getTime()) ? time : date.toLocaleString();
}

export function formatBytes(size: number): string {
    if (size < 1024) return `${size} B`;
    if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KiB`;
    return `${(size / 1024 / 1024).toFixed(1)} MiB`;
}

export function formatMoney(amount: number, currency: string): string {
    const digits = Math.abs(amount) < 1 ? 4 : 2;
    try {
        return new Intl.NumberFormat('en', {
            style: 'currency',
            currency,
            minimumFractionDigits: 2,
            maximumFractionDigits: digits,
        }).format(amount);
    } catch {
        return `${amount.toFixed(digits)} ${currency}`;
    }
}

export function formatCount(count: number): string {
    return count.toLocaleString('en');
}

/** How long ago, for data that ages: `3 h ago`. */
export function formatAge(time: string, now = Date.now()): string {
    const minutes = Math.round((now - Date.parse(time)) / 60_000);
    if (Number.isNaN(minutes)) return 'unknown';
    if (minutes < 1) return 'just now';
    if (minutes < 60) return `${minutes} min ago`;
    if (minutes < 48 * 60) return `${Math.round(minutes / 60)} h ago`;
    return `${Math.round(minutes / 1440)} days ago`;
}
