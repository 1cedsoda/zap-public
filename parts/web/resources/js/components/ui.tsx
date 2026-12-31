import type { ReactNode } from 'react';

import { LICENCES } from '@/lib/names';
import type { Licence, ReduceStatus } from '@/types/engine';
import type { Quality } from '@/types/views';

export type Tone = 'neutral' | 'good' | 'warn' | 'bad' | 'accent';

const TONES: Record<Tone, string> = {
    neutral: 'bg-sunken text-ink-2',
    good: 'bg-good-soft text-good',
    warn: 'bg-warn-soft text-warn',
    bad: 'bg-bad-soft text-bad',
    accent: 'bg-accent-soft text-accent',
};

export function Badge({ tone = 'neutral', title, children }: { tone?: Tone; title?: string; children: ReactNode }) {
    return (
        <span
            title={title}
            className={`inline-flex items-center rounded px-1.5 py-0.5 text-xs font-medium whitespace-nowrap ${TONES[tone]}`}
        >
            {children}
        </span>
    );
}

const STATUS: Record<ReduceStatus, [Tone, string]> = {
    single: ['neutral', 'One source'],
    agreed: ['good', 'Sources agree'],
    open: ['bad', 'Sources disagree'],
    resolved: ['accent', 'Settled'],
};

export function StatusBadge({ status }: { status: ReduceStatus }) {
    const [tone, label] = STATUS[status];
    return <Badge tone={tone}>{label}</Badge>;
}

const QUALITY: Record<Quality, { label: string; tone: string; icon: IconName; why: string }> = {
    reviewed: {
        label: 'Reviewed',
        tone: 'text-good',
        icon: 'check',
        why: 'A person confirmed the data, and nothing contradicts it.',
    },
    checked: {
        label: 'Checked',
        tone: 'text-good',
        icon: 'check',
        why: 'Symbol and footprint passed the automatic checks, and the sources agree.',
    },
    failed: {
        label: 'Check failed',
        tone: 'text-bad',
        icon: 'cross',
        why: 'At least one automatic check of the symbol, the footprint or the 3D model failed.',
    },
    conflicting: {
        label: 'Sources disagree',
        tone: 'text-warn',
        icon: 'alert',
        why: 'At least two sources state different values.',
    },
    unchecked: {
        label: 'Not checked',
        tone: 'text-ink-3',
        icon: 'dash',
        why: 'The checks have not passed, or something needed for them is missing.',
    },
};

export function QualityMark({ quality }: { quality: Quality }) {
    const { label, tone, icon, why } = QUALITY[quality];
    return (
        <span title={why} className={`inline-flex items-center gap-1 text-xs font-medium whitespace-nowrap ${tone}`}>
            <Icon name={icon} />
            {label}
        </span>
    );
}

export type IconName = 'check' | 'cross' | 'alert' | 'dash' | 'search' | 'download' | 'close' | 'arrow';

const PATHS: Record<IconName, string> = {
    check: 'M3 8.5l3.2 3.2L13 4.8',
    cross: 'M4 4l8 8M12 4l-8 8',
    alert: 'M8 2.5L14.5 13.5H1.5zM8 6.8v3M8 11.6v.2',
    dash: 'M4 8h8',
    search: 'M7 12A5 5 0 107 2a5 5 0 000 10zM10.8 10.8L14 14',
    download: 'M8 2v8M4.8 7L8 10.2 11.2 7M2.5 13.5h11',
    close: 'M4 4l8 8M12 4l-8 8',
    arrow: 'M3 8h10M9 4l4 4-4 4',
};

export function Icon({ name, className = 'size-3.5' }: { name: IconName; className?: string }) {
    return (
        <svg
            viewBox="0 0 16 16"
            className={`shrink-0 ${className}`}
            fill="none"
            stroke="currentColor"
            strokeWidth={1.75}
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden
        >
            <path d={PATHS[name]} />
        </svg>
    );
}

export function LicenceBadge({ licence }: { licence: Licence }) {
    const tone: Tone = ['open', 'attribution', 'share_alike'].includes(licence.class) ? 'neutral' : 'warn';
    return (
        <Badge tone={tone} title={LICENCES[licence.class]}>
            {licence.spdx ?? LICENCES[licence.class]}
        </Badge>
    );
}

/** A titled part of a page. The title behaves like a label; the content is what people read. */
export function Section({
    id,
    title,
    note,
    actions,
    children,
}: {
    id?: string;
    title: string;
    note?: ReactNode;
    actions?: ReactNode;
    children: ReactNode;
}) {
    return (
        <section id={id} aria-labelledby={id && `${id}-title`} className="flex min-w-0 scroll-mt-24 flex-col gap-3">
            <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
                <h2 id={id && `${id}-title`} className="text-base font-semibold">
                    {title}
                </h2>
                {note && <p className="text-sm text-ink-3">{note}</p>}
                {actions && <div className="ml-auto flex items-center gap-2">{actions}</div>}
            </div>
            {children}
        </section>
    );
}

export function Card({
    title,
    actions,
    children,
    className = '',
}: {
    title?: ReactNode;
    actions?: ReactNode;
    children: ReactNode;
    className?: string;
}) {
    return (
        <section className={`min-w-0 rounded-md border border-line bg-panel p-4 ${className}`}>
            {(title || actions) && (
                <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                    {title && <h2 className="text-sm font-semibold">{title}</h2>}
                    {actions}
                </div>
            )}
            {children}
        </section>
    );
}

export function Empty({ title, children }: { title?: string; children?: ReactNode }) {
    return (
        <div className="rounded-md border border-line bg-panel px-4 py-6 text-sm text-ink-2">
            {title && <p className="font-medium text-ink">{title}</p>}
            {children && <div className={`max-w-prose ${title ? 'mt-1' : ''}`}>{children}</div>}
        </div>
    );
}

export function ErrorNote({ children }: { children: ReactNode }) {
    return (
        <div role="alert" className="flex gap-2 rounded-md bg-bad-soft px-3 py-2 text-sm text-bad">
            <Icon name="alert" className="mt-0.5 size-4" />
            <div className="min-w-0 break-words">{children}</div>
        </div>
    );
}

export function Loading({ label, className = 'h-32' }: { label: string; className?: string }) {
    return (
        <div
            role="status"
            className={`grid animate-pulse place-items-center rounded-md bg-sunken text-sm text-ink-3 ${className}`}
        >
            {label}
        </div>
    );
}

export function Field({ label, error, children }: { label: string; error?: string; children: ReactNode }) {
    return (
        <label className="flex flex-col gap-1 text-sm font-medium text-ink-2">
            {label}
            {children}
            {error && <span className="text-sm font-normal text-bad">{error}</span>}
        </label>
    );
}

export const inputClass =
    'h-9 rounded-md border border-line-strong bg-panel px-2.5 text-base text-ink placeholder:text-ink-3 sm:text-sm';

export const textareaClass =
    'rounded-md border border-line-strong bg-panel px-2.5 py-2 text-base text-ink placeholder:text-ink-3 sm:text-sm';

export const fileClass =
    'w-full min-w-0 text-sm font-normal file:mr-2 file:h-9 file:cursor-pointer file:rounded-md file:border file:border-solid file:border-line-strong file:bg-panel file:px-3 file:text-sm file:font-medium file:text-ink';
export const buttonClass =
    'inline-flex h-9 items-center justify-center gap-2 rounded-md bg-accent px-3.5 text-sm font-medium whitespace-nowrap text-on-accent hover:bg-accent-strong disabled:cursor-not-allowed disabled:opacity-50';

export const secondaryButtonClass =
    'inline-flex h-9 items-center justify-center gap-2 rounded-md border border-line-strong bg-panel px-3 text-sm font-medium whitespace-nowrap text-ink hover:bg-sunken disabled:cursor-not-allowed disabled:opacity-50';

export const linkClass = 'text-accent underline-offset-2 hover:underline';

export type Column = string | { label: string; align?: 'right'; className?: string };

export function Table({ head, label, children }: { head: Column[]; label?: string; children: ReactNode }) {
    return (
        <div className="relative overflow-x-auto rounded-md border border-line bg-panel">
            <table className="w-full text-left text-sm" aria-label={label}>
                <thead className="border-b border-line bg-sunken text-xs text-ink-2">
                    <tr>
                        {head.map((column, i) => {
                            const {
                                label: text,
                                align,
                                className = '',
                            } = typeof column === 'string' ? { label: column } : column;
                            return (
                                <th
                                    key={i}
                                    scope="col"
                                    className={`px-3 py-2 font-medium whitespace-nowrap ${align === 'right' ? 'text-right' : ''} ${className}`}
                                >
                                    {text}
                                </th>
                            );
                        })}
                    </tr>
                </thead>
                <tbody className="divide-y divide-line">{children}</tbody>
            </table>
        </div>
    );
}

export function Td({
    children,
    mono,
    right,
    className = '',
}: {
    children?: ReactNode;
    mono?: boolean;
    right?: boolean;
    className?: string;
}) {
    return (
        <td
            className={`px-3 py-2 align-top ${mono ? 'font-mono text-[13px]' : ''} ${right ? 'text-right tabular-nums' : ''} ${className}`}
        >
            {children}
        </td>
    );
}
