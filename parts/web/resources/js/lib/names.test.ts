import { describe, expect, it } from 'vite-plus/test';

import type { CardItem } from '@/types/views';
import {
    checkDetail,
    checkName,
    decisionText,
    marks,
    modelSource,
    packageState,
    propertyName,
    reviewReason,
    sourceName,
} from './names';

const item = (over: Partial<CardItem>): CardItem => ({
    id: 'symbol.names',
    status: 'failed',
    against: '',
    detail: '',
    numbers: [],
    elements: [],
    ...over,
});

describe('names', () => {
    it('a package that is not settled says so', () => {
        const view = { outline: 'so-8', label: 'SO-8', assumed: null, open: [] };
        expect(packageState(view)).toMatchObject({ label: 'SO-8', note: null });
        expect(packageState({ ...view, assumed: 'the usual body' }).label).toBe('SO-8 (assumed)');
        const open = packageState({ ...view, outline: null, assumed: 'x', open: ['QFN-16 3x3', 'QFN-16 4x4'] });
        expect(open.note).toContain('QFN-16 3x3 or QFN-16 4x4');
        expect(packageState({ ...view, outline: null }).label).toBe('SO-8 (name only)');
    });
    it('says properties with their basis', () => {
        expect(propertyName('supply_voltage.abs_max')).toBe('Supply voltage, absolute maximum');
        expect(propertyName('attr.standby_supply_current')).toBe('Standby supply current');
    });

    it('names sources and models without rule ids', () => {
        expect(sourceName('manufacturer:diodes')).toBe('the datasheet');
        expect(modelSource('import.kicad.symbol@1')).toBe('KiCad library');
        expect(modelSource('generate.footprint@6')).toBe('Calculated from the package');
        expect(modelSource('upload.datasheet.unconfirmed@1')).toContain('not confirmed');
    });

    it('turns the engine’s reasons into sentences and keeps those it does not know', () => {
        expect(decisionText('route Extract ranks 2 for vin_max; 1 independent root(s) agree')).toMatch(
            /read from the datasheet/,
        );
        expect(decisionText('something new')).toBe('something new');
        expect(reviewReason('extracted with confidence 0.50')).toEqual({
            kind: 'uncertain',
            text: 'Read from the datasheet with 50 % certainty',
        });
        expect(reviewReason('candidate NE555DR (part-000660): listed in a table').kind).toBe('same_part');
        expect(reviewReason('candidate NE555DR (part_0rj7vqkz6m3w9x2c5e8hny4t1b): listed in a table').kind).toBe(
            'same_part',
        );
        expect(reviewReason('NE555PW is only named in the datasheet of NE555DR on page 7, not confirmed')).toEqual({
            kind: 'mention',
            text: 'Only named in the datasheet of NE555DR on page 7',
        });
    });
});

describe('checks', () => {
    it('names the library a check compares with', () => {
        expect(checkName(item({ id: 'pads.library:KiCad' }))).toBe('Pads agree with the KiCad library');
    });

    it('marks pins and pads, never properties', () => {
        expect(marks(item({ elements: ['4', ''] }))).toEqual(['4']);
        expect(marks(item({ id: 'inputs.single_source', elements: ['pitch'] }))).toEqual([]);
    });

    it('says ids and overbars in words', () => {
        expect(checkDetail(item({ detail: 'pin 4: ~{RST}, table RESET' }), true)).toBe(
            'Pin 4: RST (active low), table RESET',
        );
        expect(checkDetail(item({ detail: 'pin_count 5: only manufacturer:diodes' }), true)).toBe(
            'Pin count 5: only the datasheet',
        );
    });
});
