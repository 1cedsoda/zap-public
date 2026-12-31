import { Link } from '@inertiajs/react';
import { useMemo } from 'react';

import { artifactUrl, shortHash } from '@/lib/format';
import { artifactName, modelSource, sourceName } from '@/lib/names';
import type { LineageNode, LineageView } from '@/types/engine';

const NODE_W = 190;
const NODE_H = 54;
const GAP_X = 70;
const GAP_Y = 18;

type Placed = LineageNode & { x: number; y: number };

/**
 * Layers by longest path from the roots, so every edge points right; within a layer nodes keep the
 * engine's order. Good enough for the shallow graphs lineage produces (source → import → target).
 */
export function layout(view: LineageView): { nodes: Placed[]; width: number; height: number } {
    const inputs = new Map<string, string[]>();
    for (const [from, to] of view.edges) inputs.set(to, [...(inputs.get(to) ?? []), from]);
    const depth = new Map<string, number>();
    const visit = (hash: string, seen: Set<string>): number => {
        const known = depth.get(hash);
        if (known !== undefined) return known;
        if (seen.has(hash)) return 0;
        seen.add(hash);
        const d = Math.max(-1, ...(inputs.get(hash) ?? []).map((input) => visit(input, seen))) + 1;
        depth.set(hash, d);
        return d;
    };
    view.nodes.forEach((node) => visit(node.hash, new Set()));

    const sparse: LineageNode[][] = [];
    for (const node of view.nodes) {
        const d = depth.get(node.hash) ?? 0;
        (sparse[d] ??= []).push(node);
    }
    // Inputs outside the node list leave empty depths behind...
    const layers = sparse.filter((layer) => layer !== undefined);
    const tallest = Math.max(1, ...layers.map((layer) => layer.length));
    const height = tallest * (NODE_H + GAP_Y) - GAP_Y;
    const nodes = layers.flatMap((layer, d) => {
        const offset = (height - (layer.length * (NODE_H + GAP_Y) - GAP_Y)) / 2;
        return layer.map((node, i) => ({ ...node, x: d * (NODE_W + GAP_X), y: offset + i * (NODE_H + GAP_Y) }));
    });
    return { nodes, width: Math.max(1, layers.length) * (NODE_W + GAP_X) - GAP_X, height };
}

export default function LineageGraph({ view, highlight }: { view: LineageView; highlight?: string | null }) {
    const { nodes, width, height } = useMemo(() => layout(view), [view]);
    const byHash = new Map(nodes.map((node) => [node.hash, node]));

    if (nodes.length === 0) {
        return <p className="text-sm text-ink-3">Nothing is recorded about how this was made.</p>;
    }

    return (
        <div className="flex flex-col gap-2">
            <div className="overflow-x-auto">
                <svg
                    width={width + 2}
                    height={height + 2}
                    viewBox={`-1 -1 ${width + 2} ${height + 2}`}
                    className="text-ink-3"
                >
                    <defs>
                        <marker
                            id="lineage-arrow"
                            viewBox="0 0 8 8"
                            refX="8"
                            refY="4"
                            markerWidth="8"
                            markerHeight="8"
                            orient="auto"
                        >
                            <path d="M0,0 L8,4 L0,8 z" fill="currentColor" />
                        </marker>
                    </defs>
                    {view.edges.map(([from, to], i) => {
                        const a = byHash.get(from);
                        const b = byHash.get(to);
                        if (!a || !b) return null;
                        const x1 = a.x + NODE_W;
                        const y1 = a.y + NODE_H / 2;
                        const x2 = b.x;
                        const y2 = b.y + NODE_H / 2;
                        const mx = (x1 + x2) / 2;
                        return (
                            <path
                                key={i}
                                d={`M${x1},${y1} C${mx},${y1} ${mx},${y2} ${x2},${y2}`}
                                fill="none"
                                stroke="currentColor"
                                strokeWidth={1.2}
                                markerEnd="url(#lineage-arrow)"
                            />
                        );
                    })}
                    {nodes.map((node) => (
                        <Link key={node.hash} href={artifactUrl(node.hash)}>
                            <g transform={`translate(${node.x} ${node.y})`}>
                                <rect
                                    width={NODE_W}
                                    height={NODE_H}
                                    rx={6}
                                    className={
                                        node.hash === highlight
                                            ? 'fill-accent-soft stroke-accent'
                                            : node.root
                                              ? 'fill-good-soft stroke-good'
                                              : 'fill-panel stroke-line-strong'
                                    }
                                    strokeWidth={node.root || node.hash === highlight ? 2 : 1}
                                />
                                <text x={10} y={18} className="fill-ink text-[12px] font-semibold">
                                    {artifactName(node.kind)}
                                    <tspan className="fill-ink-3 font-mono text-[10px] font-normal">
                                        {' '}
                                        {shortHash(node.hash)}
                                    </tspan>
                                </text>
                                <text x={10} y={33} className="fill-ink-2 text-[11px]">
                                    {truncate(modelSource(node.origin), 32)}
                                </text>
                                <text x={10} y={46} className="fill-ink-3 text-[10px]">
                                    {truncate(node.licence, 30)}
                                </text>
                            </g>
                        </Link>
                    ))}
                </svg>
            </div>
            {view.roots.length > 0 && (
                <p className="text-sm text-ink-2">Goes back to {view.roots.map(sourceName).join(', ')}.</p>
            )}
        </div>
    );
}

function truncate(text: string, length: number): string {
    return text.length > length ? `${text.slice(0, length - 1)}…` : text;
}
