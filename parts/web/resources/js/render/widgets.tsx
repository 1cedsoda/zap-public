import { Link } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { artifactUrl } from '@/lib/format';
import { modelSource } from '@/lib/names';
import type { ViewMeta } from './types';

export function ToolbarButton({
    active,
    onClick,
    swatch,
    children,
}: {
    active?: boolean;
    onClick: () => void;
    swatch?: string;
    children: ReactNode;
}) {
    return (
        <button
            type="button"
            onClick={onClick}
            aria-pressed={active}
            className={`inline-flex items-center gap-1.5 rounded border px-2 py-1 ${
                active ? 'border-line-strong bg-sunken text-ink' : 'border-line text-ink-2 hover:text-ink'
            }`}
        >
            {swatch && (
                <span className="size-2 rounded-full" style={{ background: swatch, opacity: active ? 1 : 0.35 }} />
            )}
            {children}
        </button>
    );
}

/** One line of provenance under a drawing: what it is, where it came from, under which licence. */
export function MetaLine({ meta, label, colour }: { meta: ViewMeta; label?: string; colour?: string }) {
    return (
        <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-ink-3">
            {label && (
                <span className="inline-flex items-center gap-1 font-semibold text-ink">
                    <span className="size-2 rounded-full" style={{ background: colour }} />
                    {label}
                </span>
            )}
            <span className="font-medium text-ink-2">{modelSource(meta.rule)}</span>
            <span>Licence {meta.licence.replaceAll('_', ' ')}</span>
            <Link href={artifactUrl(meta.artifact)} className="underline underline-offset-2">
                Record
            </Link>
        </p>
    );
}
