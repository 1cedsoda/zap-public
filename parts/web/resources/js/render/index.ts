// The only entry point pages use for drawing. Swapping renderers (later: ZapDesigner's) is one line here.

import Body from './body/Body';
import FootprintSvg from './footprint/FootprintSvg';
import SymbolSvg from './symbol/SymbolSvg';
import type { Renderers } from './types';

export type { BodyView, FootprintView, RenderMode, RenderProps, Renderers, SymbolView, ViewMeta } from './types';
export { viewMeta } from './types';
export { PinName } from './symbol/MarkupText';

const interimRenderers: Renderers = {
    Symbol: SymbolSvg,
    Footprint: FootprintSvg,
    Body,
};

export const renderers: Renderers = interimRenderers; // later: zapRenderers
