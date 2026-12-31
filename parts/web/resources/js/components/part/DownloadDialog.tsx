import { useRef, useState } from 'react';

import { Badge, Icon, buttonClass, secondaryButtonClass } from '@/components/ui';
import { MODELS, evidenceText } from '@/lib/names';
import type { Loss } from '@/types/engine';
import type { Format, ModelKind } from '@/types/views';

const REMEMBERED = 'zapsourcing.cad-tool';

function remembered(formats: Format[]): string {
    const last = window.localStorage.getItem(REMEMBERED);
    return formats.find((format) => format.id === last)?.id ?? formats[0]?.id ?? '';
}

type Props = {
    /** The address of the file, without the format. */
    href: string;
    formats: Format[];
    label: string;
    title: string;
    /** Models that will not be in the file. */
    missing?: ModelKind[];
    disabled?: boolean;
    note?: string;
};

/** The one download button of a page: it asks for the CAD tool and says what the file is worth. */
export default function DownloadDialog({ href, formats, label, title, missing = [], disabled = false, note }: Props) {
    const dialog = useRef<HTMLDialogElement>(null);
    const [chosen, setChosen] = useState('');
    const format = formats.find((candidate) => candidate.id === chosen);

    const open = () => {
        setChosen(remembered(formats));
        dialog.current?.showModal();
    };
    const close = () => dialog.current?.close();

    return (
        <>
            <button type="button" onClick={open} disabled={disabled || formats.length === 0} className={buttonClass}>
                <Icon name="download" className="size-4" />
                {label}
            </button>
            <dialog
                ref={dialog}
                aria-labelledby="download-title"
                onClick={(event) => event.target === dialog.current && close()}
                className="m-auto max-h-[90vh] w-[min(34rem,calc(100vw-2rem))] rounded-lg border border-line bg-panel p-0 text-ink"
            >
                <div className="flex flex-col gap-4 p-5">
                    <div className="flex items-start justify-between gap-3">
                        <h2 id="download-title" className="min-w-0 text-lg font-semibold break-words">
                            {title}
                        </h2>
                        <button
                            type="button"
                            onClick={close}
                            aria-label="Close"
                            className="-m-1 rounded p-1 text-ink-2 hover:text-ink"
                        >
                            <Icon name="close" className="size-5" />
                        </button>
                    </div>
                    {note && <p className="text-sm text-ink-2">{note}</p>}
                    <fieldset className="min-w-0">
                        <legend className="mb-2 text-sm font-medium text-ink-2">Which CAD tool is it for?</legend>
                        <div className="divide-y divide-line overflow-hidden rounded-md border border-line">
                            {formats.map((option) => (
                                <label
                                    key={option.id}
                                    className="flex cursor-pointer items-center gap-3 px-3 py-2.5 text-sm has-checked:bg-accent-soft"
                                >
                                    <input
                                        type="radio"
                                        name="format"
                                        value={option.id}
                                        checked={option.id === chosen}
                                        onChange={() => setChosen(option.id)}
                                        className="size-4 accent-accent"
                                    />
                                    <span className="min-w-0 flex-1">
                                        <span className="font-medium">{option.label}</span>
                                        <span className="block text-ink-3">{option.format}</span>
                                    </span>
                                    <Badge tone={option.experimental ? 'warn' : 'good'}>
                                        {option.experimental ? 'Experimental' : 'Verified'}
                                    </Badge>
                                </label>
                            ))}
                        </div>
                    </fieldset>
                    {format && (
                        <div aria-live="polite" className="flex flex-col gap-3 text-sm">
                            {format.experimental && (
                                <p>
                                    No {format.label} installation has opened these files yet. Check the result before
                                    you use it.
                                </p>
                            )}
                            {format.evidence.length > 0 && (
                                <div>
                                    <h3 className="font-medium">How the format was tested</h3>
                                    <ul className="mt-1 list-disc pl-5 text-ink-2">
                                        {format.evidence.map((evidence, i) => (
                                            <li key={i}>{evidenceText(evidence)}</li>
                                        ))}
                                    </ul>
                                </div>
                            )}
                            <Losses losses={format.losses} missing={missing} />
                        </div>
                    )}
                    <div className="flex justify-end gap-2">
                        <button type="button" onClick={close} className={secondaryButtonClass}>
                            Cancel
                        </button>
                        <a
                            href={`${href}?format=${chosen}`}
                            download
                            onClick={() => {
                                window.localStorage.setItem(REMEMBERED, chosen);
                                close();
                            }}
                            className={buttonClass}
                        >
                            Download
                        </a>
                    </div>
                </div>
            </dialog>
        </>
    );
}

function Losses({ losses, missing }: { losses: Loss[]; missing: ModelKind[] }) {
    // One reason often applies to many pads or pins.
    const byReason = new Map<string, string[]>();
    for (const loss of losses) byReason.set(loss.reason, [...(byReason.get(loss.reason) ?? []), loss.element]);
    if (byReason.size === 0 && missing.length === 0) return null;
    return (
        <div>
            <h3 className="font-medium">Not in the file</h3>
            <ul className="mt-1 max-h-40 list-disc overflow-y-auto pl-5 text-ink-2">
                {missing.map((kind) => (
                    <li key={kind}>{MODELS[kind]}: there is none for this part yet</li>
                ))}
                {[...byReason].map(([reason, elements]) => (
                    <li key={reason} className="break-words">
                        {elements.length > 4
                            ? `${elements.slice(0, 3).join(', ')} and ${elements.length - 3} more`
                            : elements.join(', ')}
                        : {reason}
                    </li>
                ))}
            </ul>
        </div>
    );
}
