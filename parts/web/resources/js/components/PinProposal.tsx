import { Form } from '@inertiajs/react';
import { useState } from 'react';

import DocumentPreview from '@/components/DocumentPreview';
import { Field, Table, Td, buttonClass, inputClass, secondaryButtonClass } from '@/components/ui';
import { PIN_TYPES } from '@/lib/names';
import { PinName } from '@/render';
import type { PinProposal as Proposal, PinView } from '@/types/engine';
import type { PinType } from '@/types/ir';

type Action = 'accept' | 'correct' | 'reject';
/** Rows get keys of their own: the number is what a person may have to correct. */
type Draft = PinView & { key: number };

/**
 * Pins that were read from the datasheet, but not surely enough. They look unlike a pinout that can be used,
 * and nothing is made from them until somebody has compared them with the datasheet beside them.
 */
export default function PinProposal({
    part,
    proposal,
    reading = false,
}: {
    part: string;
    proposal: Proposal;
    /** Whether the datasheet is open from the start. */
    reading?: boolean;
}) {
    const [open, setOpen] = useState(reading);
    const [action, setAction] = useState<Action>('accept');
    const [rows, setRows] = useState<Draft[]>(() => proposal.rows.map((row, key) => ({ ...row, key })));
    const { document, page, viewable } = proposal;
    const shown = document !== null && viewable;
    const described = proposal.rows.some((row) => row.description !== '');
    const place = page === null ? 'the datasheet' : `page ${page} of the datasheet`;
    const change = (key: number, to: Partial<PinView>) =>
        setRows((before) => before.map((row) => (row.key === key ? { ...row, ...to } : row)));

    return (
        <div className="flex flex-col gap-4 rounded-md border-2 border-dashed border-warn bg-panel p-4 text-sm">
            <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="min-w-0 max-w-prose">
                    <p className="font-semibold text-warn">Proposed pins, not confirmed</p>
                    <p className="mt-1">
                        Read from {place}. About {Math.round(proposal.confidence * 100)} % of such readings are right,
                        so no symbol is made from them until somebody has compared them.
                    </p>
                    {proposal.doubts.length > 0 && (
                        <p className="mt-1 text-ink-2">What speaks against this one: {proposal.doubts.join('; ')}.</p>
                    )}
                </div>
                {shown ? (
                    <button
                        type="button"
                        aria-expanded={open}
                        className={secondaryButtonClass}
                        onClick={() => setOpen(!open)}
                    >
                        {open ? 'Hide the datasheet' : 'Compare with the datasheet'}
                    </button>
                ) : (
                    <span className="text-ink-3">The licence of the datasheet does not allow showing it here.</span>
                )}
            </div>

            <div className={`grid gap-4 ${open ? 'xl:grid-cols-2' : ''}`}>
                <div className="flex min-w-0 flex-col gap-4">
                    {action === 'correct' ? (
                        <Rows rows={rows} page={page} onChange={change} setRows={setRows} />
                    ) : (
                        <Table
                            label="Proposed pins"
                            head={['Pin', 'Name', 'Type', ...(described ? ['Description'] : [])]}
                        >
                            {proposal.rows.map((row, i) => (
                                <tr key={i}>
                                    <Td className="tabular-nums">{row.number}</Td>
                                    <Td className="font-medium">
                                        <PinName name={row.name} />
                                    </Td>
                                    <Td className="whitespace-nowrap text-ink-2">
                                        {PIN_TYPES[row.pin_type ?? 'unspecified']}
                                    </Td>
                                    {described && <Td className="min-w-40 text-ink-2">{row.description}</Td>}
                                </tr>
                            ))}
                        </Table>
                    )}
                    <Form
                        action="/review"
                        method="post"
                        options={{ preserveScroll: true }}
                        className="flex flex-col gap-3"
                    >
                        {({ errors, processing }) => (
                            <>
                                <input type="hidden" name="subject" value={part} />
                                <input type="hidden" name="property" value="pin_table.proposal" />
                                <input type="hidden" name="claim" value={proposal.claim} />
                                {action === 'correct' && <input type="hidden" name="value" value={asValue(rows)} />}
                                <Field label="Decision" error={errors.action ?? errors.claim ?? errors.value}>
                                    <select
                                        name="action"
                                        value={action}
                                        onChange={(event) => setAction(event.target.value as Action)}
                                        className={inputClass}
                                    >
                                        <option value="accept">All pins are right</option>
                                        <option value="correct">Correct the pins</option>
                                        <option value="reject">This is not the pinout of the part</option>
                                    </select>
                                </Field>
                                <Field label="Reason" error={errors.reason}>
                                    <input
                                        name="reason"
                                        required
                                        minLength={3}
                                        className={inputClass}
                                        placeholder={`Compared with ${place}`}
                                    />
                                </Field>
                                <button type="submit" disabled={processing} className={`${buttonClass} self-start`}>
                                    {processing ? 'Saving…' : LABELS[action]}
                                </button>
                            </>
                        )}
                    </Form>
                </div>
                {open && document && (
                    <DocumentPreview hash={document} mediaType="application/pdf" page={page ?? undefined} />
                )}
            </div>
        </div>
    );
}

const LABELS: Record<Action, string> = {
    accept: 'Confirm the pins',
    correct: 'Save the corrected pins',
    reject: 'Reject the pins',
};

function Rows({
    rows,
    page,
    onChange,
    setRows,
}: {
    rows: Draft[];
    page: number | null;
    onChange: (key: number, to: Partial<PinView>) => void;
    setRows: (change: (before: Draft[]) => Draft[]) => void;
}) {
    return (
        <div className="flex flex-col items-start gap-2">
            <ul className="flex w-full flex-col gap-2" aria-label="Corrected pins">
                {rows.map((row, i) => (
                    <li key={row.key} className="grid grid-cols-[4rem_minmax(0,1fr)] gap-2 sm:flex">
                        <input
                            aria-label={`Number of pin ${i + 1}`}
                            value={row.number}
                            onChange={(event) => onChange(row.key, { number: event.target.value })}
                            className={`${inputClass} w-16`}
                        />
                        <input
                            aria-label={`Name of pin ${i + 1}`}
                            value={row.name}
                            onChange={(event) => onChange(row.key, { name: event.target.value })}
                            className={`${inputClass} min-w-0 flex-1`}
                        />
                        <select
                            aria-label={`Type of pin ${i + 1}`}
                            value={row.pin_type ?? 'unspecified'}
                            onChange={(event) => onChange(row.key, { pin_type: event.target.value as PinType })}
                            className={`${inputClass} col-start-2 min-w-0`}
                        >
                            {Object.entries(PIN_TYPES).map(([type, label]) => (
                                <option key={type} value={type}>
                                    {label}
                                </option>
                            ))}
                        </select>
                        <button
                            type="button"
                            aria-label={`Remove pin ${i + 1}`}
                            onClick={() => setRows((before) => before.filter((other) => other.key !== row.key))}
                            className={`${secondaryButtonClass} col-start-2 justify-self-start`}
                        >
                            Remove
                        </button>
                    </li>
                ))}
            </ul>
            <button
                type="button"
                onClick={() =>
                    setRows((before) => [
                        ...before,
                        {
                            key: Math.max(-1, ...before.map((row) => row.key)) + 1,
                            number: '',
                            name: '',
                            pin_type: null,
                            description: '',
                            page,
                        },
                    ])
                }
                className={secondaryButtonClass}
            >
                Add a pin
            </button>
        </div>
    );
}

/** The rows in the engine's shape of the property `pin_table.proposal`. */
function asValue(rows: Draft[]): string {
    const plain = rows.map(({ number, name, pin_type, description, page }) => ({
        number: number.trim(),
        name: name.trim(),
        pin_type,
        description,
        page: page ?? 0,
        bbox: null,
    }));
    return JSON.stringify({ type: 'json', json: { rows: plain } });
}
