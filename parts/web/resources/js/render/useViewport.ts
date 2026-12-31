import { useCallback, useEffect, useRef, useState } from 'react';
import type { PointerEvent as ReactPointerEvent } from 'react';

import type { Pt } from '@/types/ir';
import { zoomViewBox } from './geometry';

type ViewBox = [number, number, number, number];

/**
 * Zoom (wheel) and pan (drag) of an SVG by its viewBox. Points come back in viewBox coordinates
 * (screen orientation, y down). A drag shorter than a few pixels counts as a click.
 */
export function useViewport(initial: ViewBox, enabled: boolean) {
    const svgRef = useRef<SVGSVGElement>(null);
    const [viewBox, setViewBox] = useState<ViewBox>(initial);
    const drag = useRef<{ x: number; y: number; box: ViewBox; moved: boolean } | null>(null);
    const key = initial.join(',');
    const [shownKey, setShownKey] = useState(key);

    if (key !== shownKey) {
        setShownKey(key);
        setViewBox(initial);
    }

    const toViewBox = useCallback(
        (clientX: number, clientY: number): Pt | null => {
            const svg = svgRef.current;
            const matrix = svg?.getScreenCTM();
            if (!svg || !matrix) return null;
            const point = new DOMPoint(clientX, clientY).matrixTransform(matrix.inverse());
            return { x: point.x, y: point.y };
        },
        [],
    );

    useEffect(() => {
        const svg = svgRef.current;
        if (!svg || !enabled) return;
        const onWheel = (event: WheelEvent) => {
            event.preventDefault();
            const at = toViewBox(event.clientX, event.clientY);
            if (!at) return;
            const factor = Math.exp(event.deltaY * 0.0015);
            setViewBox((box) => zoomViewBox(box, factor, at));
        };
        svg.addEventListener('wheel', onWheel, { passive: false });
        return () => svg.removeEventListener('wheel', onWheel);
    }, [enabled, toViewBox]);

    const onPointerDown = (event: ReactPointerEvent<SVGSVGElement>) => {
        if (!enabled || event.button !== 0) return;
        drag.current = { x: event.clientX, y: event.clientY, box: viewBox, moved: false };
    };

    const onPointerMove = (event: ReactPointerEvent<SVGSVGElement>) => {
        const start = drag.current;
        const svg = svgRef.current;
        if (!start || !svg) return;
        const dx = event.clientX - start.x;
        const dy = event.clientY - start.y;
        if (!start.moved && Math.hypot(dx, dy) < 4) return;
        if (!start.moved) svg.setPointerCapture(event.pointerId);
        start.moved = true;
        const scale = start.box[2] / svg.clientWidth;
        setViewBox([start.box[0] - dx * scale, start.box[1] - dy * scale, start.box[2], start.box[3]]);
    };

    /** Ends a drag; true when the pointer did not move, i.e. the gesture was a click. */
    const onPointerUp = (event: ReactPointerEvent<SVGSVGElement>): boolean => {
        const start = drag.current;
        drag.current = null;
        if (start?.moved && svgRef.current?.hasPointerCapture(event.pointerId)) {
            svgRef.current.releasePointerCapture(event.pointerId);
        }
        return !start?.moved;
    };

    const zoom = (factor: number) =>
        setViewBox((box) => zoomViewBox(box, factor, { x: box[0] + box[2] / 2, y: box[1] + box[3] / 2 }));

    return {
        svgRef,
        viewBox,
        viewBoxAttr: viewBox.join(' '),
        reset: () => setViewBox(initial),
        zoom,
        toViewBox,
        onPointerDown,
        onPointerMove,
        onPointerUp,
    };
}
