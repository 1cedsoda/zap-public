import { Form, Link, usePage } from '@inertiajs/react';
import { useState } from 'react';

import DocumentPreview from '@/components/DocumentPreview';
import MentionDecision from '@/components/MentionDecision';
import { Card, ErrorNote, Section, buttonClass, linkClass, secondaryButtonClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { sourceName } from '@/lib/names';
import type { Asked, MentionView, NamedBy } from '@/types/engine';
import type { MentionPage } from '@/types/views';

export default function Show({ page }: { page: MentionPage }) {
    const { mention, viewable } = page;
    const asked = usePage().flash.asked as Asked[] | undefined;
    const plausible = mention.verdict === 'plausible';

    return (
        <AppLayout title={mention.number} bare>
            <header className="max-w-3xl">
                <h1 className="text-2xl font-semibold tracking-tight break-words">{mention.number}</h1>
                <p className="text-ink-2">{mention.manufacturer}</p>
                {mention.package && <p className="mt-2 text-sm text-ink-2">{mention.package}</p>}
            </header>
            <p className="rounded-md bg-warn-soft px-3 py-2 text-sm">{verdictText(mention)}</p>

            <div className="grid gap-x-6 gap-y-8 lg:grid-cols-[minmax(0,1fr)_22rem]">
                <Section id="documents" title="Where it is named">
                    <ul className="flex flex-col gap-3">
                        {mention.named_by.map((named, i) => (
                            <li key={i}>
                                <Place named={named} viewable={viewable.includes(named.document)} />
                            </li>
                        ))}
                    </ul>
                </Section>
                <aside className="flex min-w-0 flex-col gap-8">
                    {mention.confirmed_by.length > 0 && (
                        <Section id="confirmation" title="What would make it a part">
                            <ul className="flex list-disc flex-col gap-1 pl-5 text-sm text-ink-2">
                                {mention.confirmed_by.map((what) => (
                                    <li key={what}>{what.charAt(0).toUpperCase() + what.slice(1)}</li>
                                ))}
                            </ul>
                        </Section>
                    )}
                    {mention.supported_by && (
                        <p className="text-sm text-ink-2">
                            A library names this number, but not whose part it is: {mention.supported_by}. One more
                            confirmation is needed.
                        </p>
                    )}
                    {plausible && (
                        <Section id="look-up" title="Ask the distributors">
                            <Form action={`/mentions/${mention.id}/look-up`} method="post">
                                {({ errors, processing }) => (
                                    <div className="flex flex-col items-start gap-3">
                                        <button type="submit" disabled={processing} className={buttonClass}>
                                            {processing ? 'Asking…' : 'Look it up'}
                                        </button>
                                        {errors.look_up && <ErrorNote>{errors.look_up}</ErrorNote>}
                                    </div>
                                )}
                            </Form>
                            {asked && <Answers asked={asked} />}
                        </Section>
                    )}
                    {mention.verdict !== 'not_a_part' && (
                        <Section id="decision" title="Decide yourself">
                            <Card>
                                <MentionDecision id={mention.id} number={mention.number} />
                            </Card>
                        </Section>
                    )}
                </aside>
            </div>
        </AppLayout>
    );
}

function verdictText(mention: MentionView): string {
    switch (mention.verdict) {
        case 'plausible':
            return `Only ${mention.named_by.length > 1 ? 'datasheets name' : 'a datasheet names'} this number. Nothing else confirms that the part exists, so it has no models and no offers.`;
        case 'not_a_part':
            return mention.why === 'series stem'
                ? 'This number stands for a whole series. The parts that can be ordered have longer numbers.'
                : `This is not the number of a part: ${mention.why}.`;
        case 'rejected':
            return `${mention.by} decided that there is no such part: ${mention.reason}`;
    }
}

function Place({ named, viewable }: { named: NamedBy; viewable: boolean }) {
    const [open, setOpen] = useState(false);
    return (
        <div className="flex flex-col gap-2 rounded-md border border-line bg-panel p-4 text-sm">
            <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
                <span>
                    Datasheet of{' '}
                    <Link href={`/parts/${named.part}`} className={linkClass}>
                        {named.mpn}
                    </Link>
                    {named.page !== null && `, page ${named.page}`}
                </span>
                {viewable ? (
                    <button
                        type="button"
                        aria-expanded={open}
                        onClick={() => setOpen(!open)}
                        className={secondaryButtonClass}
                    >
                        {open ? 'Hide' : 'Read here'}
                    </button>
                ) : (
                    <span className="text-ink-3">Its licence does not allow showing it here.</span>
                )}
            </div>
            {named.text && <p className="break-words text-ink-2">“{named.text}”</p>}
            {open && (
                <DocumentPreview
                    hash={named.document}
                    mediaType="application/pdf"
                    page={named.page ?? undefined}
                />
            )}
        </div>
    );
}

function Answers({ asked }: { asked: Asked[] }) {
    if (asked.length === 0) return <p className="text-sm text-ink-2">No connected distributor can be asked.</p>;
    return (
        <ul className="flex flex-col gap-1 text-sm" role="status">
            {asked.map((one) => (
                <li key={one.connection}>
                    <span className="font-medium">{sourceName(one.connection)}</span>: {answerText(one)}
                </li>
            ))}
        </ul>
    );
}

function answerText(asked: Asked): string {
    switch (asked.answer) {
        case 'listed':
            return `lists it as ${asked.sku}`;
        case 'live_only':
            return `lists it as ${asked.sku}, but its terms do not allow recording that. You can confirm the number yourself.`;
        case 'other_manufacturer':
            return `has the number only from ${asked.manufacturers.join(', ')}`;
        case 'not_listed':
            return 'does not list it';
        case 'failed':
            return `gave no answer (${asked.reason})`;
    }
}
