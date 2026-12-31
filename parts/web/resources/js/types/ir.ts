// The neutral artifacts of `crates/parts/zs-ir` as they arrive in JSON (serde, snake_case, internally tagged
// enums). Footprints and bodies are in millimetres with y up, symbols in grid units of 1.27 mm with y up.

export const IR_VERSION = 0;

export type Pt = { x: number; y: number };

export type Side = 'top' | 'bottom';

export type Role = 'copper' | 'paste' | 'mask' | 'silkscreen' | 'fabrication' | 'courtyard' | 'keepout' | 'assembly';

export type Layer = { role: Role; side: Side };

export type PadShape =
    | { shape: 'rect' }
    | { shape: 'round_rect'; ratio: number }
    | { shape: 'circle' }
    | { shape: 'oval' }
    | { shape: 'trapezoid'; delta: Pt }
    | { shape: 'polygon'; points: Pt[] };

export type PadKind = 'smd' | 'through_hole' | 'np_through_hole' | 'connect';

export type Drill = { diameter: number; slot: number | null; plated: boolean };

export type Pad = {
    number: string;
    kind: PadKind;
    shape: PadShape;
    at: Pt;
    size: Pt;
    rotation: number;
    layers: Layer[];
    drill: Drill | null;
    mask_margin: number | null;
    paste_margin: number | null;
};

export type Graphic =
    | { kind: 'line'; a: Pt; b: Pt; width: number }
    | { kind: 'rect'; a: Pt; b: Pt; width: number; fill: boolean }
    | { kind: 'circle'; center: Pt; radius: number; width: number; fill: boolean }
    | { kind: 'arc'; start: Pt; mid: Pt; end: Pt; width: number }
    | { kind: 'poly'; points: Pt[]; width: number; fill: boolean }
    | { kind: 'text'; at: Pt; text: string; size: number };

export type Drawn = { layer: Layer; graphic: Graphic };

export type Generator = { name: string; version: number; params: unknown };

export type Footprint = {
    ir: number;
    name: string;
    description: string;
    pads: Pad[];
    graphics: Drawn[];
    pin1: Pt | null;
    generator: Generator | null;
    models: string[];
};

export type PinType =
    | 'input'
    | 'output'
    | 'bidirectional'
    | 'tri_state'
    | 'passive'
    | 'power_in'
    | 'power_out'
    | 'open_collector'
    | 'open_emitter'
    | 'no_connect'
    | 'unspecified'
    | 'free';

/** From the connection point toward the body: `left` sits on the right side of the body. */
export type Direction = 'left' | 'right' | 'up' | 'down';

export type AltFunction = { name: string; pin_type: PinType };

export type Pin = {
    number: string;
    name: string;
    pin_type: PinType;
    at: Pt;
    direction: Direction;
    length: number;
    hidden: boolean;
    alternates: AltFunction[];
};

export type SymbolUnit = {
    name: string;
    body: Graphic[];
    pins: Pin[];
    alternate_body: Graphic[] | null;
};

/** `zs_ir::Symbol`; renamed so it does not shadow the global `Symbol`. */
export type SymbolDef = {
    ir: number;
    name: string;
    reference: string;
    value: string;
    description: string;
    units: SymbolUnit[];
};

export type BodyShape =
    | { kind: 'model'; artifact: string; format: string }
    | { kind: 'box'; length: number; width: number; height: number; standoff: number }
    | {
          kind: 'box_with_leads';
          length: number;
          width: number;
          height: number;
          standoff: number;
          leads: [Pt, Pt, number][];
      };

export type Body = {
    ir: number;
    shape: BodyShape;
    offset: [number, number, number];
    rotation: [number, number, number];
    scale: [number, number, number];
    degraded: boolean;
};

export type PinMapEntry = { pin: string; pads: string[] };

export type PinMap = { ir: number; entries: PinMapEntry[] };

export type Package = {
    ir: number;
    name: string;
    family: string;
    terminals: number;
    pitch: number | null;
    body_length: number | null;
    body_width: number | null;
    height: number | null;
    exposed_pad: Pt | null;
    standards: string[];
};

export type PartRecord = {
    mpn: string;
    manufacturer: string;
    description: string;
    value: string;
    datasheet: string | null;
    orderables: [string, string][];
    package: string | null;
    reference: string;
    licence: string;
};

/** Natural order for pad and pin numbers, as `zs_ir::natural`: `2` before `10`, `A2` before `A10`. */
export function natural(a: string, b: string): number {
    const split = (s: string): [string, number, string] => {
        const pre = /^\D*/.exec(s)![0];
        const digits = /^\d*/.exec(s.slice(pre.length))![0];
        return [pre, digits === '' ? 0 : Number(digits), s.slice(pre.length + digits.length)];
    };
    const [pa, na, ra] = split(a);
    const [pb, nb, rb] = split(b);
    if (pa !== pb) return pa < pb ? -1 : 1;
    if (na !== nb) return na - nb;
    if (ra !== rb) return ra < rb ? -1 : 1;
    return 0;
}
