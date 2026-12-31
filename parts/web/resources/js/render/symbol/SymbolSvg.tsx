import { useEffect, useMemo, useState } from 'react';
import type { PointerEvent as ReactPointerEvent } from 'react';

import type { Graphic, Pin, PinType, SymbolUnit } from '@/types/ir';
import { CANVAS, COMPARE_A, COMPARE_B, PICKED, TEXT } from '../colours';
import { arcThrough, round, svgPoints, union, viewBoxOf } from '../geometry';
import type { RenderProps, SymbolView } from '../types';
import { useViewport } from '../useViewport';
import { CANVAS_CLASS, outline } from '../svg';
import { MetaLine, ToolbarButton } from '../widgets';
import { DIRECTION_VECTORS, PIN_TYPE_LABELS, pinDiff, pinEnd, unitBox } from './geometry';
import { NAME_SIZE, NUMBER_SIZE, nameLabels } from './labels';
import type { NameLabel } from './labels';
import { PinName, SvgMarkup } from './MarkupText';
import { plain } from './markup';

const BODY = '#fb7185';
const BODY_FILL = '#2a1520';
const PIN = '#cbd5e1';

const PIN_COLOURS: Partial<Record<PinType, string>> = {
    input: '#60a5fa',
    output: '#fb923c',
    bidirectional: '#c084fc',
    tri_state: '#c084fc',
    power_in: '#f87171',
    power_out: '#f87171',
    open_collector: '#34d399',
    open_emitter: '#34d399',
    no_connect: '#64748b',
};

export default function SymbolSvg({ view, compare, mode = 'full', highlight, onPick }: RenderProps<SymbolView>) {
    const thumb = mode === 'thumb';
    const full = mode === 'full';
    const [unitIndex, setUnitIndex] = useState(0);
    const [deMorgan, setDeMorgan] = useState(false);
    const [hidden, setHidden] = useState(false);
    const [types, setTypes] = useState(true);
    const [picked, setPicked] = useState<string | null>(null);

    const units = view.symbol.units;
    const unit: SymbolUnit | undefined = units[Math.min(unitIndex, units.length - 1)];
    const other: SymbolUnit | undefined = compare?.symbol.units[Math.min(unitIndex, compare.symbol.units.length - 1)];
    // A marked pin of another unit brings its unit up.
    const marked = highlight?.join(' ');
    useEffect(() => {
        const at = units.findIndex((u) => u.pins.some((pin) => marked?.split(' ').includes(pin.number)));
        if (at >= 0) setUnitIndex(at);
    }, [marked, units]);
    const body = (u: SymbolUnit) => (deMorgan && u.alternate_body ? u.alternate_body : u.body);

    const shownPins = (u: SymbolUnit) => u.pins.filter((pin) => hidden || !pin.hidden);
    const drawnBox = (u: SymbolUnit) =>
        thumb
            ? unitBox(u, body(u), hidden)
            : nameLabels(shownPins(u), body(u)).reduce(
                  (box, label) => (label ? union(box, label.box) : box),
                  unitBox(u, body(u), hidden),
              );
    const ownBox = unit ? drawnBox(unit) : { lo: { x: -2, y: -2 }, hi: { x: 2, y: 2 } };
    const box = other ? union(ownBox, drawnBox(other)) : ownBox;
    const viewport = useViewport(viewBoxOf(box, thumb ? 0.05 : full ? 0.2 : 0.12, 4), full);
    const diff = useMemo(() => (unit && other ? pinDiff(unit, other) : []), [unit, other]);

    if (!unit) {
        return <p className="text-sm text-ink-3">This symbol has no units.</p>;
    }

    const onPointerUp = (event: ReactPointerEvent<SVGSVGElement>) => {
        const wasClick = viewport.onPointerUp(event);
        if (!wasClick || thumb) return;
        const target = (event.target as Element).closest('[data-pin]');
        const number = target?.getAttribute('data-pin') ?? null;
        // In a panel the page keeps the choice and sends it back as `highlight`.
        if (full) setPicked(number);
        if (number && onPick) onPick(number);
    };

    const draw = (u: SymbolUnit, colour: string | null, key: string) => (
        <g key={key}>
            <g transform="scale(1,-1)">
                {body(u).map((graphic, i) => (
                    <BodyGraphic key={i} graphic={graphic} colour={colour} />
                ))}
                {shownPins(u).map((pin) => (
                    <PinLine
                        key={pin.number}
                        pin={pin}
                        colour={colour ?? (types ? (PIN_COLOURS[pin.pin_type] ?? PIN) : PIN)}
                        picked={picked === pin.number || (highlight?.includes(pin.number) ?? false)}
                        mark={!thumb && types}
                    />
                ))}
            </g>
            {!thumb &&
                nameLabels(shownPins(u), body(u)).map((label, i) => (
                    <PinText key={i} pin={shownPins(u)[i]} label={label} colour={colour} />
                ))}
            {!thumb &&
                u.body.filter((g) => g.kind === 'text').map((g, i) => <BodyText key={i} graphic={g} colour={colour} />)}
        </g>
    );

    return (
        <div className={full ? 'flex flex-col gap-2' : 'relative h-full w-full'}>
            {mode === 'panel' && units.length > 1 && (
                <div className="absolute top-2 right-2">
                    <select
                        aria-label="Unit of the symbol"
                        value={unitIndex}
                        onChange={(event) => setUnitIndex(Number(event.target.value))}
                        className="h-7 rounded border border-line-strong bg-panel px-1 text-xs"
                    >
                        {units.map((u, i) => (
                            <option key={i} value={i}>
                                Unit {u.name || i + 1} of {units.length}
                            </option>
                        ))}
                    </select>
                </div>
            )}
            {full && (
                <div className="flex flex-wrap items-center gap-1.5 text-xs">
                    {units.length > 1 &&
                        units.map((u, i) => (
                            <ToolbarButton key={i} active={i === unitIndex} onClick={() => setUnitIndex(i)}>
                                unit {u.name || i + 1}
                            </ToolbarButton>
                        ))}
                    {units.length > 1 && <span className="mx-1 h-4 w-px bg-line-strong" />}
                    {unit.alternate_body && (
                        <ToolbarButton active={deMorgan} onClick={() => setDeMorgan(!deMorgan)}>
                            De Morgan
                        </ToolbarButton>
                    )}
                    <ToolbarButton active={hidden} onClick={() => setHidden(!hidden)}>
                        hidden pins
                    </ToolbarButton>
                    <ToolbarButton active={types} onClick={() => setTypes(!types)}>
                        pin types
                    </ToolbarButton>
                    <ToolbarButton onClick={() => viewport.zoom(0.8)}>+</ToolbarButton>
                    <ToolbarButton onClick={() => viewport.zoom(1.25)}>−</ToolbarButton>
                    <ToolbarButton onClick={viewport.reset}>fit</ToolbarButton>
                </div>
            )}
            <svg
                ref={viewport.svgRef}
                viewBox={viewport.viewBoxAttr}
                className={full ? `${CANVAS_CLASS} cursor-grab` : 'h-full w-full'}
                style={{ background: CANVAS }}
                onPointerDown={viewport.onPointerDown}
                onPointerMove={viewport.onPointerMove}
                onPointerUp={onPointerUp}
                role="img"
                aria-label={`Symbol ${view.symbol.name}`}
            >
                {draw(unit, other ? COMPARE_A : null, 'a')}
                {other && draw(other, COMPARE_B, 'b')}
                {full && (
                    <text
                        x={box.lo.x}
                        y={-box.hi.y - 0.6}
                        fontSize={NAME_SIZE}
                        fill={TEXT}
                        fontFamily="ui-sans-serif, system-ui, sans-serif"
                    >
                        {view.symbol.reference}? {plain(view.symbol.value || view.symbol.name)}
                    </text>
                )}
            </svg>
            {full && (
                <>
                    <MetaLine meta={view.meta} label={other ? 'A' : undefined} colour={other ? COMPARE_A : undefined} />
                    {compare && <MetaLine meta={compare.meta} label="B" colour={COMPARE_B} />}
                    {types && <PinLegend />}
                    {other && <PinDiffList unit={unit} other={other} changes={diff} />}
                </>
            )}
        </div>
    );
}

function BodyGraphic({ graphic: g, colour }: { graphic: Graphic; colour: string | null }) {
    const stroke = colour ?? BODY;
    const line = outline('width' in g ? g.width : 0);
    const fill = (filled: boolean) => (filled ? (colour ? 'none' : BODY_FILL) : 'none');
    switch (g.kind) {
        case 'line':
            return <line x1={g.a.x} y1={g.a.y} x2={g.b.x} y2={g.b.y} stroke={stroke} {...line} />;
        case 'rect':
            return (
                <rect
                    x={Math.min(g.a.x, g.b.x)}
                    y={Math.min(g.a.y, g.b.y)}
                    width={Math.abs(g.b.x - g.a.x)}
                    height={Math.abs(g.b.y - g.a.y)}
                    fill={fill(g.fill)}
                    stroke={stroke}
                    {...line}
                />
            );
        case 'circle':
            return (
                <circle cx={g.center.x} cy={g.center.y} r={g.radius} fill={fill(g.fill)} stroke={stroke} {...line} />
            );
        case 'arc': {
            const arc = arcThrough(g.start, g.mid, g.end);
            if (!arc)
                return <polyline points={svgPoints([g.start, g.mid, g.end])} fill="none" stroke={stroke} {...line} />;
            const d = `M ${round(g.start.x)} ${round(g.start.y)} A ${round(arc.radius)} ${round(arc.radius)} 0 ${arc.largeArc ? 1 : 0} ${arc.sweep ? 1 : 0} ${round(g.end.x)} ${round(g.end.y)}`;
            return <path d={d} fill="none" stroke={stroke} {...line} />;
        }
        case 'poly':
            return (
                <polyline
                    points={svgPoints(g.points)}
                    fill={fill(g.fill)}
                    stroke={stroke}
                    {...line}
                    strokeLinejoin="round"
                />
            );
        case 'text':
            return null;
    }
}

function BodyText({ graphic, colour }: { graphic: Graphic; colour: string | null }) {
    if (graphic.kind !== 'text') return null;
    return (
        <text
            x={graphic.at.x}
            y={-graphic.at.y}
            fontSize={graphic.size || NAME_SIZE}
            fill={colour ?? TEXT}
            textAnchor="middle"
            dominantBaseline="central"
        >
            <SvgMarkup text={graphic.text} />
        </text>
    );
}

function PinLine({ pin, colour, picked, mark }: { pin: Pin; colour: string; picked: boolean; mark: boolean }) {
    const end = pinEnd(pin);
    const d = DIRECTION_VECTORS[pin.direction];
    const n = { x: -d.y, y: d.x };
    const s = 0.3;
    const at = (along: number, across: number) =>
        `${round(end.x + d.x * along + n.x * across)},${round(end.y + d.y * along + n.y * across)}`;
    return (
        <g data-pin={pin.number} opacity={pin.hidden ? 0.45 : 1} className="cursor-pointer">
            <title>{`${pin.number} ${plain(pin.name)} (${pin.pin_type}${pin.alternates.length ? `; alt: ${pin.alternates.map((a) => plain(a.name)).join(', ')}` : ''})`}</title>
            <line
                x1={pin.at.x}
                y1={pin.at.y}
                x2={end.x}
                y2={end.y}
                stroke={picked ? PICKED : colour}
                strokeWidth={picked ? 0.32 : 0.1}
            />
            <circle cx={pin.at.x} cy={pin.at.y} r={0.12} fill="none" stroke={colour} strokeWidth={0.05} />
            <line x1={pin.at.x} y1={pin.at.y} x2={end.x} y2={end.y} stroke="transparent" strokeWidth={0.8} />
            {mark && pin.pin_type === 'input' && (
                <polygon points={`${at(0, -s)} ${at(0, s)} ${at(s * 1.4, 0)}`} fill={colour} />
            )}
            {mark && (pin.pin_type === 'output' || pin.pin_type === 'tri_state') && (
                <polygon points={`${at(s * 1.4, -s)} ${at(s * 1.4, s)} ${at(0, 0)}`} fill={colour} />
            )}
            {mark && pin.pin_type === 'tri_state' && (
                <line
                    x1={end.x + n.x * s * 1.2}
                    y1={end.y + n.y * s * 1.2}
                    x2={end.x - n.x * s * 1.2}
                    y2={end.y - n.y * s * 1.2}
                    stroke={colour}
                    strokeWidth={0.08}
                />
            )}
            {mark && pin.pin_type === 'bidirectional' && (
                <polygon
                    points={`${at(0, 0)} ${at(s, -s)} ${at(s * 2, 0)} ${at(s, s)}`}
                    fill="none"
                    stroke={colour}
                    strokeWidth={0.07}
                />
            )}
            {mark && (pin.pin_type === 'power_in' || pin.pin_type === 'power_out') && (
                <circle
                    cx={end.x - d.x * s}
                    cy={end.y - d.y * s}
                    r={s * 0.6}
                    fill={pin.pin_type === 'power_out' ? 'none' : colour}
                    stroke={colour}
                    strokeWidth={0.07}
                />
            )}
            {mark && (pin.pin_type === 'open_collector' || pin.pin_type === 'open_emitter') && (
                <rect
                    x={end.x + d.x * s - s / 2}
                    y={end.y + d.y * s - s / 2}
                    width={s}
                    height={s}
                    fill="none"
                    stroke={colour}
                    strokeWidth={0.07}
                />
            )}
            {mark && pin.pin_type === 'no_connect' && (
                <g stroke={colour} strokeWidth={0.08}>
                    <line x1={pin.at.x - s} y1={pin.at.y - s} x2={pin.at.x + s} y2={pin.at.y + s} />
                    <line x1={pin.at.x - s} y1={pin.at.y + s} x2={pin.at.x + s} y2={pin.at.y - s} />
                </g>
            )}
        </g>
    );
}

/** Numbers above the pin line, names where `nameLabels` puts them; y flipped for the screen. */
function PinText({ pin, label, colour }: { pin: Pin; label: NameLabel | null; colour: string | null }) {
    const end = pinEnd(pin);
    const vertical = DIRECTION_VECTORS[pin.direction].x === 0;
    const mid = { x: (pin.at.x + end.x) / 2, y: (pin.at.y + end.y) / 2 };
    const turn = (p: { x: number; y: number }) => (vertical ? `rotate(-90 ${round(p.x)} ${round(-p.y)})` : undefined);
    const number = vertical ? { x: mid.x - 0.25, y: mid.y } : { x: mid.x, y: mid.y + 0.25 };
    return (
        <g pointerEvents="none" fontFamily="ui-sans-serif, system-ui, sans-serif">
            {label && (
                <text
                    x={round(label.at.x)}
                    y={round(-label.at.y)}
                    fontSize={NAME_SIZE}
                    fill={colour ?? TEXT}
                    textAnchor={label.anchor}
                    dominantBaseline={label.middle ? 'central' : undefined}
                    transform={turn(label.at)}
                >
                    <SvgMarkup text={pin.name} />
                </text>
            )}
            <text
                x={round(number.x)}
                y={round(-number.y)}
                fontSize={NUMBER_SIZE}
                fill={colour ?? '#94a3b8'}
                textAnchor="middle"
                transform={turn(number)}
                fontFamily="ui-monospace, monospace"
            >
                {pin.number}
            </text>
        </g>
    );
}

function PinLegend() {
    return (
        <p className="flex flex-wrap gap-x-3 gap-y-1 text-xs text-ink-3">
            {(Object.keys(PIN_COLOURS) as PinType[]).map((type) => (
                <span key={type} className="inline-flex items-center gap-1">
                    <span className="size-2 rounded-full" style={{ background: PIN_COLOURS[type] }} />
                    {PIN_TYPE_LABELS[type]}
                </span>
            ))}
            <span className="inline-flex items-center gap-1">
                <span className="size-2 rounded-full" style={{ background: PIN }} />
                passive / other
            </span>
        </p>
    );
}

function PinDiffList({
    unit,
    other,
    changes,
}: {
    unit: SymbolUnit;
    other: SymbolUnit;
    changes: ReturnType<typeof pinDiff>;
}) {
    if (changes.length === 0) {
        return (
            <p className="text-xs text-good">
                Unit {unit.name} and {other.name}: pins agree by number, name, type, position and direction.
            </p>
        );
    }
    return (
        <table className="w-full text-left text-xs">
            <thead className="text-ink-2">
                <tr>
                    <th className="py-1 pr-3 font-medium">Pin</th>
                    <th className="py-1 pr-3 font-medium">Change</th>
                    <th className="py-1 font-medium">Detail</th>
                </tr>
            </thead>
            <tbody className="font-mono">
                {changes.map((change, i) => (
                    <tr key={i} className="border-t border-line">
                        <td className="py-1 pr-3">{change.number}</td>
                        <td className="py-1 pr-3">{change.change.replace('_', ' ')}</td>
                        <td className="py-1">
                            <PinName name={change.detail} />
                        </td>
                    </tr>
                ))}
            </tbody>
        </table>
    );
}
