import type { Direction, Graphic, Pin, PinType, Pt, SymbolUnit } from '@/types/ir';
import { natural } from '@/types/ir';
import { emptyBox, graphicBox, grow, isEmpty, union } from '../geometry';
import type { Box } from '../geometry';

export const DIRECTION_VECTORS: Record<Direction, Pt> = {
    right: { x: 1, y: 0 },
    left: { x: -1, y: 0 },
    up: { x: 0, y: 1 },
    down: { x: 0, y: -1 },
};

/** Where the pin meets the body: `direction` points from the connection point toward the body. */
export function pinEnd(pin: Pin): Pt {
    const d = DIRECTION_VECTORS[pin.direction];
    return { x: pin.at.x + d.x * pin.length, y: pin.at.y + d.y * pin.length };
}

export function unitBox(unit: SymbolUnit, body: Graphic[] = unit.body, hidden = true): Box {
    let box = body.reduce((acc, graphic) => union(acc, graphicBox(graphic)), emptyBox());
    for (const pin of unit.pins) {
        if (pin.hidden && !hidden) continue;
        box = grow(grow(box, pin.at), pinEnd(pin));
    }
    return isEmpty(box) ? { lo: { x: -2, y: -2 }, hi: { x: 2, y: 2 } } : box;
}

export type PinChange = {
    number: string;
    change: 'only_a' | 'only_b' | 'moved' | 'renamed' | 'type' | 'direction' | 'length';
    detail: string;
};

/** Differences between two symbol units, matched by pin number. */
export function pinDiff(a: SymbolUnit, b: SymbolUnit, tolerance = 0.01): PinChange[] {
    const left = new Map(a.pins.map((pin) => [pin.number, pin]));
    const right = new Map(b.pins.map((pin) => [pin.number, pin]));
    const numbers = [...new Set([...left.keys(), ...right.keys()])].sort(natural);
    return numbers.flatMap((number): PinChange[] => {
        const x = left.get(number);
        const y = right.get(number);
        if (!x) return [{ number, change: 'only_b', detail: `${y!.name} only in B` }];
        if (!y) return [{ number, change: 'only_a', detail: `${x.name} only in A` }];
        const changes: PinChange[] = [];
        if (Math.hypot(x.at.x - y.at.x, x.at.y - y.at.y) > tolerance) {
            changes.push({ number, change: 'moved', detail: `(${x.at.x}, ${x.at.y}) → (${y.at.x}, ${y.at.y})` });
        }
        if (x.name !== y.name) changes.push({ number, change: 'renamed', detail: `${x.name} → ${y.name}` });
        if (x.pin_type !== y.pin_type) changes.push({ number, change: 'type', detail: `${x.pin_type} → ${y.pin_type}` });
        if (x.direction !== y.direction) {
            changes.push({ number, change: 'direction', detail: `${x.direction} → ${y.direction}` });
        }
        if (Math.abs(x.length - y.length) > tolerance) {
            changes.push({ number, change: 'length', detail: `${x.length} → ${y.length}` });
        }
        return changes;
    });
}

export const PIN_TYPE_LABELS: Record<PinType, string> = {
    input: 'in',
    output: 'out',
    bidirectional: 'bidi',
    tri_state: 'tri',
    passive: 'pas',
    power_in: 'pwr in',
    power_out: 'pwr out',
    open_collector: 'oc',
    open_emitter: 'oe',
    no_connect: 'nc',
    unspecified: '?',
    free: 'free',
};
