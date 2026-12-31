/** The canvas size of full drawings: wide, but never taller than the viewport allows. */
export const CANVAS_CLASS = 'h-[min(65vh,34rem)] w-full rounded-md border border-line';

/**
 * Stroke attributes for an IR line width, drawn in the drawing's own units. A zero width (an outline the
 * source left unspecified) gets one screen pixel instead of disappearing.
 */
export function outline(width: number): { strokeWidth: number; vectorEffect?: 'non-scaling-stroke' } {
    return width > 0 ? { strokeWidth: width } : { strokeWidth: 1, vectorEffect: 'non-scaling-stroke' };
}
