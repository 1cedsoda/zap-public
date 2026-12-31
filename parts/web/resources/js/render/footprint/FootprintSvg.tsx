import { useMemo, useState } from 'react';
import type { PointerEvent as ReactPointerEvent, ReactNode } from 'react';

import type { Drawn, Footprint, Pad, Pt, Role } from '@/types/ir';
import { CANVAS, COMPARE_A, COMPARE_B, GRID, HOLE, MEASURE, ORIGIN, PICKED, ROLE_COLOURS, TEXT } from '../colours';
import {
    DEFAULT_ROLES,
    arcThrough,
    cornerRadius,
    footprintBox,
    hasRole,
    measure,
    padDiff,
    padOutline,
    round,
    svgPoints,
    union,
    viewBoxOf,
} from '../geometry';
import type { RoleToggles } from '../geometry';
import type { FootprintView, RenderProps } from '../types';
import { useViewport } from '../useViewport';
import { CANVAS_CLASS, outline } from '../svg';
import { MetaLine, ToolbarButton } from '../widgets';

const ROLES: Role[] = ['copper', 'paste', 'mask', 'silkscreen', 'fabrication', 'courtyard', 'keepout', 'assembly'];
const SNAP = 0.4;

export default function FootprintSvg({ view, compare, mode = 'full', highlight, onPick }: RenderProps<FootprintView>) {
    const thumb = mode === 'thumb';
    const full = mode === 'full';
    const marked = (pad: Pad) =>
        pad.number !== '' && (picked === pad.number || (highlight?.includes(pad.number) ?? false));
    const [roles, setRoles] = useState<RoleToggles>(DEFAULT_ROLES);
    const [numbers, setNumbers] = useState(true);
    const [measuring, setMeasuring] = useState(false);
    const [points, setPoints] = useState<Pt[]>([]);
    const [picked, setPicked] = useState<string | null>(null);

    const a = view.footprint;
    const b = compare?.footprint;
    const visible = (drawn: Drawn) => roles[drawn.layer.role];
    const box = useMemo(() => {
        const own = footprintBox(a, (layer) => roles[layer.role]);
        return b
            ? union(
                  own,
                  footprintBox(b, (layer) => roles[layer.role]),
              )
            : own;
    }, [a, b, roles]);
    const viewport = useViewport(viewBoxOf(box, thumb ? 0.06 : full ? 0.25 : 0.12), full);
    const unit = viewport.viewBox[2] / 100;
    const diff = useMemo(() => (b ? padDiff(a, b) : []), [a, b]);

    const pickAt = (event: ReactPointerEvent<SVGSVGElement>) => {
        const wasClick = viewport.onPointerUp(event);
        if (!wasClick || thumb) return;
        const screen = viewport.toViewBox(event.clientX, event.clientY);
        if (!screen) return;
        const at = { x: screen.x, y: -screen.y };
        if (measuring) {
            const snapped = snap(at, [...a.pads, ...(b?.pads ?? [])]);
            setPoints((current) => (current.length >= 2 ? [snapped] : [...current, snapped]));
            return;
        }
        const pad = padAt(at, a.pads) ?? (b ? padAt(at, b.pads) : null);
        if (full) setPicked(pad?.number ?? null);
        if (pad && onPick) onPick(pad.number);
    };

    const layer = (footprint: Footprint, colour: string | null, key: string) => (
        <g key={key}>
            {ROLES.filter((role) => role !== 'copper' && roles[role]).map((role) => (
                <g key={role} opacity={role === 'mask' ? 0.6 : 1}>
                    {footprint.graphics
                        .filter((drawn) => drawn.layer.role === role && visible(drawn))
                        .map((drawn, i) => (
                            <GraphicShape key={i} drawn={drawn} colour={colour ?? ROLE_COLOURS[role]} />
                        ))}
                    {(role === 'mask' || role === 'paste') &&
                        footprint.pads
                            .filter((pad) => hasRole(pad.layers, role))
                            .map((pad, i) => (
                                <PadShape
                                    key={i}
                                    pad={pad}
                                    grow={(role === 'mask' ? pad.mask_margin : pad.paste_margin) ?? 0}
                                    fill="none"
                                    stroke={colour ?? ROLE_COLOURS[role]}
                                    strokeWidth={unit * 0.25}
                                />
                            ))}
                </g>
            ))}
            {roles.copper &&
                footprint.pads
                    .filter((pad) => hasRole(pad.layers, 'copper') || pad.kind === 'np_through_hole')
                    .map((pad, i) => (
                        <g key={i}>
                            <PadShape
                                pad={pad}
                                grow={0}
                                fill={colour ?? ROLE_COLOURS.copper}
                                fillOpacity={colour ? 0.45 : pad.layers.every((l) => l.side === 'bottom') ? 0.5 : 0.9}
                                stroke={marked(pad) ? PICKED : (colour ?? 'none')}
                                strokeWidth={unit * (marked(pad) ? 0.8 : 0.3)}
                                title={padTitle(pad)}
                            />
                            {pad.drill && <DrillShape pad={pad} />}
                        </g>
                    ))}
        </g>
    );

    return (
        <div className={full ? 'flex flex-col gap-2' : 'h-full w-full'}>
            {full && (
                <div className="flex flex-wrap items-center gap-1.5 text-xs">
                    {ROLES.map((role) => (
                        <ToolbarButton
                            key={role}
                            active={roles[role]}
                            onClick={() => setRoles({ ...roles, [role]: !roles[role] })}
                            swatch={ROLE_COLOURS[role]}
                        >
                            {role}
                        </ToolbarButton>
                    ))}
                    <span className="mx-1 h-4 w-px bg-line-strong" />
                    <ToolbarButton active={numbers} onClick={() => setNumbers(!numbers)}>
                        numbers
                    </ToolbarButton>
                    <ToolbarButton
                        active={measuring}
                        onClick={() => {
                            setMeasuring(!measuring);
                            setPoints([]);
                        }}
                    >
                        measure
                    </ToolbarButton>
                    <ToolbarButton onClick={() => viewport.zoom(0.8)}>+</ToolbarButton>
                    <ToolbarButton onClick={() => viewport.zoom(1.25)}>−</ToolbarButton>
                    <ToolbarButton onClick={viewport.reset}>fit</ToolbarButton>
                </div>
            )}
            <svg
                ref={viewport.svgRef}
                viewBox={viewport.viewBoxAttr}
                className={full ? `${CANVAS_CLASS} ${measuring ? 'cursor-crosshair' : 'cursor-grab'}` : 'h-full w-full'}
                style={{ background: CANVAS }}
                onPointerDown={viewport.onPointerDown}
                onPointerMove={viewport.onPointerMove}
                onPointerUp={pickAt}
                role="img"
                aria-label={`Footprint ${a.name}`}
            >
                {!thumb && <Grid viewBox={viewport.viewBox} />}
                <g transform="scale(1,-1)">
                    {layer(a, b ? COMPARE_A : null, 'a')}
                    {b && layer(b, COMPARE_B, 'b')}
                    {!thumb && <Origin size={unit * 3} width={unit * 0.15} />}
                    {a.pin1 && <Pin1 at={a.pin1} size={unit * 1.6} colour={b ? COMPARE_A : PICKED} />}
                    {b?.pin1 && <Pin1 at={b.pin1} size={unit * 1.6} colour={COMPARE_B} />}
                </g>
                {!thumb && numbers && roles.copper && <PadNumbers pads={a.pads} />}
                {!thumb &&
                    a.graphics
                        .filter((drawn) => drawn.graphic.kind === 'text' && visible(drawn))
                        .map((drawn, i) => (
                            <GraphicText
                                key={i}
                                drawn={drawn}
                                colour={b ? COMPARE_A : ROLE_COLOURS[drawn.layer.role]}
                            />
                        ))}
                {points.length > 0 && <Measure points={points} unit={unit} />}
            </svg>
            {full && (
                <>
                    <MetaLine meta={view.meta} label={b ? 'A' : undefined} colour={b ? COMPARE_A : undefined} />
                    {compare && <MetaLine meta={compare.meta} label="B" colour={COMPARE_B} />}
                    {points.length === 2 && <MeasureText a={points[0]} b={points[1]} />}
                    {b && <DiffList changes={diff} />}
                </>
            )}
        </div>
    );
}

function PadShape({
    pad,
    grow,
    title,
    ...paint
}: {
    pad: Pad;
    grow: number;
    title?: string;
    fill: string;
    fillOpacity?: number;
    stroke: string;
    strokeWidth: number;
}) {
    const w = pad.size.x + 2 * grow;
    const h = pad.size.y + 2 * grow;
    let shape: ReactNode;
    switch (pad.shape.shape) {
        case 'rect':
        case 'round_rect':
        case 'oval': {
            const r =
                pad.shape.shape === 'oval'
                    ? Math.min(w, h) / 2
                    : pad.shape.shape === 'round_rect'
                      ? cornerRadius(pad)
                      : 0;
            shape = <rect x={-w / 2} y={-h / 2} width={w} height={h} rx={r} ry={r} {...paint} />;
            break;
        }
        case 'circle':
            shape = <circle r={Math.min(w, h) / 2} {...paint} />;
            break;
        default:
            shape = <polygon points={svgPoints(padOutline({ ...pad, size: { x: w, y: h } }))} {...paint} />;
    }
    return (
        <g transform={`translate(${round(pad.at.x)} ${round(pad.at.y)}) rotate(${pad.rotation})`}>
            {title && <title>{title}</title>}
            {shape}
        </g>
    );
}

function DrillShape({ pad }: { pad: Pad }) {
    const drill = pad.drill!;
    const d = drill.diameter;
    const transform = `translate(${round(pad.at.x)} ${round(pad.at.y)}) rotate(${pad.rotation})`;
    if (drill.slot && drill.slot > d) {
        return (
            <rect
                transform={transform}
                x={-drill.slot / 2}
                y={-d / 2}
                width={drill.slot}
                height={d}
                rx={d / 2}
                fill={HOLE}
                stroke={drill.plated ? 'none' : ORIGIN}
                strokeWidth={d * 0.06}
            />
        );
    }
    return (
        <circle
            transform={transform}
            r={d / 2}
            fill={HOLE}
            stroke={drill.plated ? 'none' : ORIGIN}
            strokeWidth={d * 0.06}
        />
    );
}

function GraphicShape({ drawn, colour }: { drawn: Drawn; colour: string }) {
    const g = drawn.graphic;
    const stroke = { stroke: colour, ...outline('width' in g ? g.width : 0), strokeLinecap: 'round' as const };
    switch (g.kind) {
        case 'line':
            return <line x1={g.a.x} y1={g.a.y} x2={g.b.x} y2={g.b.y} {...stroke} />;
        case 'rect':
            return (
                <rect
                    x={Math.min(g.a.x, g.b.x)}
                    y={Math.min(g.a.y, g.b.y)}
                    width={Math.abs(g.b.x - g.a.x)}
                    height={Math.abs(g.b.y - g.a.y)}
                    fill={g.fill ? colour : 'none'}
                    {...stroke}
                />
            );
        case 'circle':
            return <circle cx={g.center.x} cy={g.center.y} r={g.radius} fill={g.fill ? colour : 'none'} {...stroke} />;
        case 'arc': {
            const arc = arcThrough(g.start, g.mid, g.end);
            if (!arc) return <polyline points={svgPoints([g.start, g.mid, g.end])} fill="none" {...stroke} />;
            const d = `M ${round(g.start.x)} ${round(g.start.y)} A ${round(arc.radius)} ${round(arc.radius)} 0 ${arc.largeArc ? 1 : 0} ${arc.sweep ? 1 : 0} ${round(g.end.x)} ${round(g.end.y)}`;
            return <path d={d} fill="none" {...stroke} />;
        }
        case 'poly':
            return <polygon points={svgPoints(g.points)} fill={g.fill ? colour : 'none'} {...stroke} />;
        case 'text':
            return null;
    }
}

function GraphicText({ drawn, colour }: { drawn: Drawn; colour: string }) {
    if (drawn.graphic.kind !== 'text') return null;
    const { at, text, size } = drawn.graphic;
    return (
        <text
            x={at.x}
            y={-at.y}
            fontSize={size || 1}
            fill={colour}
            textAnchor="middle"
            dominantBaseline="central"
            opacity={0.85}
        >
            {text}
        </text>
    );
}

function PadNumbers({ pads }: { pads: Pad[] }) {
    return (
        <g pointerEvents="none">
            {pads
                .filter((pad) => pad.number !== '')
                .map((pad, i) => {
                    const size = Math.max(Math.min(pad.size.x, pad.size.y) * 0.5, 0.2);
                    return (
                        <text
                            key={i}
                            x={round(pad.at.x)}
                            y={round(-pad.at.y)}
                            fontSize={size}
                            fill={TEXT}
                            textAnchor="middle"
                            dominantBaseline="central"
                            fontFamily="ui-monospace, monospace"
                        >
                            {pad.number}
                        </text>
                    );
                })}
        </g>
    );
}

function Origin({ size, width }: { size: number; width: number }) {
    return (
        <g stroke={ORIGIN} strokeWidth={width}>
            <line x1={-size} y1={0} x2={size} y2={0} />
            <line x1={0} y1={-size} x2={0} y2={size} />
        </g>
    );
}

function Pin1({ at, size, colour }: { at: Pt; size: number; colour: string }) {
    return (
        <g transform={`translate(${round(at.x)} ${round(at.y)})`}>
            <title>pin 1</title>
            <circle r={size / 2} fill="none" stroke={colour} strokeWidth={size / 6} />
            <circle r={size / 8} fill={colour} />
        </g>
    );
}

function Grid({ viewBox }: { viewBox: [number, number, number, number] }) {
    // The canvas is wider than the viewBox's aspect, so the grid covers well beyond it...
    const [x, y, w, h] = [viewBox[0] - viewBox[2], viewBox[1] - viewBox[3], viewBox[2] * 3, viewBox[3] * 3];
    const step = gridStep(viewBox[2]);
    const lines: ReactNode[] = [];
    for (let gx = Math.ceil(x / step) * step; gx < x + w; gx += step) {
        lines.push(<line key={`x${gx}`} x1={gx} y1={y} x2={gx} y2={y + h} />);
    }
    for (let gy = Math.ceil(y / step) * step; gy < y + h; gy += step) {
        lines.push(<line key={`y${gy}`} x1={x} y1={gy} x2={x + w} y2={gy} />);
    }
    return (
        <g stroke={GRID} strokeWidth={viewBox[2] / 800} pointerEvents="none">
            {lines}
        </g>
    );
}

/** A grid of 0.1, 0.5, 1, 5 … mm with roughly 10 to 40 lines across. */
function gridStep(width: number): number {
    const steps = [0.1, 0.25, 0.5, 1, 2.5, 5, 10, 25, 50];
    return steps.find((step) => width / step <= 40) ?? 100;
}

function Measure({ points, unit }: { points: Pt[]; unit: number }) {
    const [p, q] = points;
    return (
        <g stroke={MEASURE} strokeWidth={unit * 0.2} fill={MEASURE} pointerEvents="none">
            <circle cx={p.x} cy={-p.y} r={unit * 0.6} />
            {q && (
                <>
                    <line x1={p.x} y1={-p.y} x2={q.x} y2={-q.y} />
                    <circle cx={q.x} cy={-q.y} r={unit * 0.6} />
                    <text
                        x={(p.x + q.x) / 2}
                        y={-(p.y + q.y) / 2 - unit * 1.5}
                        fontSize={unit * 3}
                        stroke="none"
                        textAnchor="middle"
                    >
                        {measure(p, q).distance.toFixed(3)} mm
                    </text>
                </>
            )}
        </g>
    );
}

function MeasureText({ a, b }: { a: Pt; b: Pt }) {
    const m = measure(a, b);
    return (
        <p className="font-mono text-xs text-ink-2">
            ({a.x.toFixed(3)}, {a.y.toFixed(3)}) → ({b.x.toFixed(3)}, {b.y.toFixed(3)}): distance{' '}
            {m.distance.toFixed(3)} mm, Δx {m.dx.toFixed(3)}, Δy {m.dy.toFixed(3)}
        </p>
    );
}

function DiffList({ changes }: { changes: ReturnType<typeof padDiff> }) {
    if (changes.length === 0) {
        return <p className="text-xs text-good">Pads agree by number, position, size, shape and drill.</p>;
    }
    return (
        <table className="w-full text-left text-xs">
            <thead className="text-ink-2">
                <tr>
                    <th className="py-1 pr-3 font-medium">Pad</th>
                    <th className="py-1 pr-3 font-medium">Change</th>
                    <th className="py-1 font-medium">Detail</th>
                </tr>
            </thead>
            <tbody className="font-mono">
                {changes.map((change, i) => (
                    <tr key={i} className="border-t border-line">
                        <td className="py-1 pr-3">{change.number}</td>
                        <td className="py-1 pr-3">{change.change.replace('_', ' ')}</td>
                        <td className="py-1">{change.detail}</td>
                    </tr>
                ))}
            </tbody>
        </table>
    );
}

function padTitle(pad: Pad): string {
    const name = pad.number === '' ? 'mechanical pad' : `pad ${pad.number}`;
    const drill = pad.drill ? `, drill ${pad.drill.diameter} mm${pad.drill.plated ? '' : ' (npth)'}` : '';
    return `${name}: ${pad.shape.shape} ${pad.size.x}×${pad.size.y} mm at (${pad.at.x}, ${pad.at.y}), ${pad.rotation}°, ${pad.kind}${drill}`;
}

function padAt(at: Pt, pads: Pad[]): Pad | null {
    return (
        pads.find((pad) => {
            const local = { x: at.x - pad.at.x, y: at.y - pad.at.y };
            const r = (-pad.rotation * Math.PI) / 180;
            const x = local.x * Math.cos(r) - local.y * Math.sin(r);
            const y = local.x * Math.sin(r) + local.y * Math.cos(r);
            return Math.abs(x) <= pad.size.x / 2 && Math.abs(y) <= pad.size.y / 2;
        }) ?? null
    );
}

/** Measuring snaps to a pad centre near the click, since pitch and span are what one measures. */
function snap(at: Pt, pads: Pad[]): Pt {
    const nearest = pads.map((pad) => ({ pad, d: measure(at, pad.at).distance })).sort((x, y) => x.d - y.d)[0];
    return nearest && nearest.d < SNAP ? nearest.pad.at : at;
}
