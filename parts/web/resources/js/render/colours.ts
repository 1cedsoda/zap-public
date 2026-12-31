import type { Role } from '@/types/ir';

// The canvases are always dark, like a CAD view, so the colours do not depend on the page theme.
export const CANVAS = '#0b1220';
export const GRID = '#1e293b';
export const TEXT = '#e2e8f0';
export const ORIGIN = '#94a3b8';
export const HOLE = '#020617';
export const MEASURE = '#facc15';
export const PICKED = '#f472b6';

export const ROLE_COLOURS: Record<Role, string> = {
    copper: '#d4a017',
    paste: '#9ca3af',
    mask: '#22c55e',
    silkscreen: '#f1f5f9',
    fabrication: '#60a5fa',
    courtyard: '#e879f9',
    keepout: '#ef4444',
    assembly: '#a78bfa',
};

/** Compare mode draws everything of A in one colour and of B in another. */
export const COMPARE_A = '#fb923c';
export const COMPARE_B = '#22d3ee';
