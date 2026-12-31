import { Form, Link } from '@inertiajs/react';

import { Field, Section, buttonClass, fileClass, inputClass, linkClass, textareaClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { formatTime } from '@/lib/format';
import type { PartsList } from '@/types/views';

export default function Index({ lists }: { lists: PartsList[] }) {
    return (
        <AppLayout
            title="Parts lists"
            intro="Paste the parts list of a board to match every line, see which CAD models are missing, and price a build."
        >
            <div className="grid gap-8 lg:grid-cols-[minmax(0,1fr)_20rem]">
                <Form
                    action="/lists"
                    method="post"
                    className="flex flex-col gap-4 rounded-md border border-line bg-panel p-4"
                >
                    {({ errors, processing }) => (
                        <>
                            <Field label="Parts list" error={errors.text}>
                                <textarea
                                    name="text"
                                    rows={12}
                                    spellCheck={false}
                                    aria-describedby="list-help"
                                    placeholder={
                                        'Reference, Quantity, MPN\nU1, 1, AP2112K-3.3TRG1\nC1 C2, 2, CL10A105KB8NNNC'
                                    }
                                    className={`${textareaClass} font-mono`}
                                />
                            </Field>
                            <p id="list-help" className="-mt-2 text-sm text-ink-3">
                                Copied from a spreadsheet, or as CSV. Columns are recognised by their names; one part
                                number per line works too.
                            </p>
                            <Field label="Or choose a file (CSV, TSV or TXT, up to 1 MB)" error={errors.file}>
                                <input type="file" name="file" accept=".csv,.tsv,.txt" className={fileClass} />
                            </Field>
                            <Field label="Name (optional)" error={errors.name}>
                                <input name="name" maxLength={120} className={inputClass} />
                            </Field>
                            <button type="submit" disabled={processing} className={`${buttonClass} self-start`}>
                                {processing ? 'Matching…' : 'Match the parts'}
                            </button>
                        </>
                    )}
                </Form>
                <Section id="own" title="Lists opened here">
                    {lists.length === 0 ? (
                        <p className="text-sm text-ink-2">Lists you add in this browser appear here.</p>
                    ) : (
                        <ul className="divide-y divide-line rounded-md border border-line bg-panel text-sm">
                            {lists.map((list) => (
                                <li key={list.token} className="flex flex-col px-3 py-2">
                                    <Link
                                        href={`/lists/${list.token}`}
                                        className={`font-medium break-words ${linkClass}`}
                                    >
                                        {list.name}
                                    </Link>
                                    <span className="text-ink-3">{formatTime(list.created_at)}</span>
                                </li>
                            ))}
                        </ul>
                    )}
                </Section>
            </div>
        </AppLayout>
    );
}
