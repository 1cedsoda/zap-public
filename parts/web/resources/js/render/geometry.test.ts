import { describe, expect, it } from 'vite-plus/test';

import type { Footprint, Pad } from '@/types/ir';
import { natural } from '@/types/ir';
import {
    arcThrough,
    circleThrough,
    cornerRadius,
    footprintBox,
    measure,
    padBox,
    padDiff,
    padPolygon,
    rotatedSize,
    terminals,
    trapezoidPoints,
    viewBoxOf,
    zoomViewBox,
} from './geometry';
import { pinDiff, pinEnd } from './symbol/geometry';

const copper = [{ role: 'copper' as const, side: 'top' as const }];

function pad(number: string, x: number, y: number, extra: Partial<Pad> = {}): Pad {
    return {
        number,
        kind: 'smd',
        shape: { shape: 'rect' },
        at: { x, y },
        size: { x: 1, y: 0.5 },
        rotation: 0,
        layers: copper,
        drill: null,
        mask_margin: null,
        paste_margin: null,
        ...extra,
    };
}

function footprint(pads: Pad[]): Footprint {
    return { ir: 0, name: 'test', description: '', pads, graphics: [], pin1: null, generator: null, models: [] };
}

const close = (a: number, b: number) => expect(a).toBeCloseTo(b, 9);

describe('pads', () => {
    it('places a rotated rectangle in footprint coordinates', () => {
        const points = padPolygon(pad('1', 2, 0, { rotation: 90 }));
        const box = points.reduce(
            (acc, p) => ({ minX: Math.min(acc.minX, p.x), maxX: Math.max(acc.maxX, p.x), minY: Math.min(acc.minY, p.y), maxY: Math.max(acc.maxY, p.y) }),
            { minX: Infinity, maxX: -Infinity, minY: Infinity, maxY: -Infinity },
        );
        close(box.minX, 1.75);
        close(box.maxX, 2.25);
        close(box.minY, -0.5);
        close(box.maxY, 0.5);
    });

    it('takes the corner radius as a fraction of the shorter side', () => {
        expect(cornerRadius(pad('1', 0, 0, { shape: { shape: 'round_rect', ratio: 0.25 } }))).toBeCloseTo(0.125);
        expect(cornerRadius(pad('1', 0, 0, { shape: { shape: 'round_rect', ratio: 0.9 } }))).toBeCloseTo(0.25);
        expect(cornerRadius(pad('1', 0, 0))).toBe(0);
    });

    it('samples circles inside their size', () => {
        const box = padBox(pad('1', 0, 0, { shape: { shape: 'circle' }, size: { x: 1, y: 1 } }));
        expect(box.hi.x).toBeLessThanOrEqual(0.5 + 1e-9);
        expect(box.lo.y).toBeGreaterThanOrEqual(-0.5 - 1e-9);
    });

    it('widens one edge of a trapezoid and narrows the other', () => {
        const [bl, br, tr, tl] = trapezoidPoints(2, 1, { x: 0, y: 0.4 });
        close(br.x - bl.x, 1.6);
        close(tr.x - tl.x, 2.4);
    });

    it('swaps width and height for quarter turns', () => {
        expect(rotatedSize(pad('1', 0, 0, { rotation: 90 }))).toEqual([0.5, 1]);
        expect(rotatedSize(pad('1', 0, 0, { rotation: 180 }))).toEqual([1, 0.5]);
        expect(rotatedSize(pad('1', 0, 0, { rotation: -270 }))).toEqual([0.5, 1]);
    });
});

describe('footprints', () => {
    it('bounds pads and falls back to a unit box when empty', () => {
        const box = footprintBox(footprint([pad('1', -1, 0), pad('2', 1, 0)]));
        close(box.lo.x, -1.5);
        close(box.hi.x, 1.5);
        expect(footprintBox(footprint([]))).toEqual({ lo: { x: -1, y: -1 }, hi: { x: 1, y: 1 } });
    });

    it('turns a y-up box into a y-down viewBox', () => {
        const [x, y, w, h] = viewBoxOf({ lo: { x: 0, y: 1 }, hi: { x: 2, y: 3 } }, 0);
        expect([x, y, w, h]).toEqual([0, -3, 2, 2]);
    });

    it('zooms around the given point', () => {
        expect(zoomViewBox([0, 0, 10, 10], 0.5, { x: 10, y: 10 })).toEqual([5, 5, 5, 5]);
    });

    it('sorts terminals naturally and ignores mechanical pads', () => {
        const fp = footprint([pad('10', 0, 0), pad('2', 0, 0), pad('', 0, 0), pad('1', 0, 0), pad('2', 1, 0)]);
        expect(terminals(fp)).toEqual(['1', '2', '10']);
        expect(['A10', 'A2', 'EP', '1'].sort(natural)).toEqual(['1', 'A2', 'A10', 'EP']);
    });

    it('lists pad differences by number', () => {
        const a = footprint([pad('1', 0, 0), pad('2', 1, 0), pad('3', 2, 0)]);
        const b = footprint([pad('1', 0, 0), pad('2', 1.2, 0, { size: { x: 1, y: 0.6 } }), pad('4', 3, 0)]);
        const changes = padDiff(a, b).map((c) => `${c.number}:${c.change}`);
        expect(changes).toEqual(['2:moved', '2:resized', '3:only_a', '4:only_b']);
        expect(padDiff(a, a)).toEqual([]);
    });

    it('measures distance and deltas', () => {
        expect(measure({ x: 0, y: 0 }, { x: 3, y: -4 })).toEqual({ dx: 3, dy: -4, distance: 5 });
    });
});

describe('arcs', () => {
    it('finds the circle through three points', () => {
        const circle = circleThrough({ x: 1, y: 0 }, { x: 0, y: 1 }, { x: -1, y: 0 })!;
        close(circle.center.x, 0);
        close(circle.center.y, 0);
        close(circle.radius, 1);
        expect(circleThrough({ x: 0, y: 0 }, { x: 1, y: 1 }, { x: 2, y: 2 })).toBeNull();
    });

    it('sets the sweep and large-arc flags from the middle point', () => {
        const ccw = arcThrough({ x: 1, y: 0 }, { x: 0, y: 1 }, { x: -1, y: 0 })!;
        expect(ccw.sweep).toBe(true);
        expect(ccw.largeArc).toBe(false);
        const cwLong = arcThrough({ x: 1, y: 0 }, { x: 0, y: -1 }, { x: 0, y: 1 })!;
        expect(cwLong.sweep).toBe(false);
        expect(cwLong.largeArc).toBe(true);
    });
});

describe('symbols', () => {
    const pin = (number: string, name: string, x: number) => ({
        number,
        name,
        pin_type: 'input' as const,
        at: { x, y: 0 },
        direction: 'right' as const,
        length: 2,
        hidden: false,
        alternates: [],
    });

    it('ends a pin toward the body', () => {
        expect(pinEnd(pin('1', 'IN', -5))).toEqual({ x: -3, y: 0 });
        expect(pinEnd({ ...pin('1', 'IN', 0), direction: 'down' })).toEqual({ x: 0, y: -2 });
    });

    it('lists pin differences by number', () => {
        const a = { name: 'A', body: [], pins: [pin('1', 'IN', -5), pin('2', 'EN', -5)], alternate_body: null };
        const b = { name: 'A', body: [], pins: [pin('1', 'VIN', -5), pin('3', 'NC', -5)], alternate_body: null };
        expect(pinDiff(a, b).map((c) => `${c.number}:${c.change}`)).toEqual(['1:renamed', '2:only_a', '3:only_b']);
    });
});
