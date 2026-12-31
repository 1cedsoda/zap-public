import { describe, expect, it } from 'vite-plus/test';

import type { Direction, Graphic, Pin } from '@/types/ir';
import { nameLabels } from './labels';
import { plain, spans } from './markup';

const pin = (number: string, name: string, x: number, direction: Direction, y = 0): Pin => ({
    number,
    name,
    pin_type: 'passive',
    at: { x, y },
    direction,
    length: 2,
    hidden: false,
    alternates: [],
});
const rect = (half: number): Graphic => ({
    kind: 'rect',
    a: { x: -half, y: half },
    b: { x: half, y: -half },
    width: 0.2,
    fill: true,
});

describe('markup', () => {
    it('reads bars, also nested and next to plain text', () => {
        expect(spans('~{RST}/A')).toEqual([
            { text: 'RST', over: true },
            { text: '/A', over: false },
        ]);
        expect(plain('V_{CC}{slash}~{A{slash}B}')).toBe('VCC/A/B');
    });

    it('leaves broken markup as it is', () => {
        expect(plain('~{open')).toBe('~{open');
        expect(plain('a{b}')).toBe('a{b}');
    });
});

describe('name labels', () => {
    it('keeps names inside a body with room', () => {
        const [a, b] = nameLabels([pin('1', 'IN', -8, 'right'), pin('2', 'OUT', 8, 'left')], [rect(6)]);
        expect(a!.at.x).toBeGreaterThan(-6);
        expect(b!.at.x).toBeLessThan(6);
    });

    it('moves both names of a diode beside their pins', () => {
        const bar: Graphic = { kind: 'line', a: { x: -1, y: 1 }, b: { x: -1, y: -1 }, width: 0.2 };
        const [k, a] = nameLabels([pin('1', 'K', -3, 'right'), pin('2', 'A', 3, 'left')], [bar]);
        expect(k!.box.hi.x).toBeLessThanOrEqual(-1);
        expect(a!.box.lo.x).toBeGreaterThanOrEqual(1);
        expect(k!.box.hi.y).toBeLessThan(0);
    });

    it('moves only the names that collide in a chip', () => {
        const long = 'A_VERY_LONG_NAME';
        const pins = [pin('1', long, -8, 'right'), pin('2', long + '2', 8, 'left'), pin('3', 'EN', -8, 'right', 4)];
        const [a, , en] = nameLabels(pins, [rect(6)]);
        expect(a!.middle).toBe(false);
        expect(en!.middle).toBe(true);
    });

    it('has no label for a pin without a name', () => {
        expect(nameLabels([pin('1', '~', -3, 'right')], [])).toEqual([null]);
    });
});
