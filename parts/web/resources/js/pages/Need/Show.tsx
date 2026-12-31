import { Link, router, usePoll } from '@inertiajs/react';
import { useEffect, useState } from 'react';
import type { FormEvent } from 'react';

import AnswerView from '@/components/AnswerView';
import { Card, Empty, Field, buttonClass, inputClass, linkClass, secondaryButtonClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { formatBytes } from '@/lib/format';
import { artifactName, modelSource } from '@/lib/names';
import type { Answer, ArtifactView } from '@/types/engine';

type Props = {
    part: string | null;
    kind: string | null;
    kinds: string[];
    answer: Answer | null;
    artifact: ArtifactView | null;
    label: string | null;
};

const POLL_MS = 3000;

export default function Show({ part, kind, kinds, answer, artifact, label }: Props) {
    const [form, setForm] = useState({
        part: part ?? '',
        kind: kind ?? (kinds.includes('footprint') ? 'footprint' : (kinds[0] ?? '')),
    });
    const pending = answer?.answer === 'pending';
    const { start, stop } = usePoll(POLL_MS, { only: ['answer', 'artifact'] }, { autoStart: false });

    useEffect(() => {
        if (pending) start();
        else stop();
        return stop;
    }, [pending, start, stop]);

    const submit = (event: FormEvent) => {
        event.preventDefault();
        router.get('/need', { part: form.part.trim(), kind: form.kind });
    };

    return (
        <AppLayout
            title="Ask for a single model"
            intro="Shows the engine's full answer for one part, with every route it tried. The part page asks the same in fewer words."
        >
            <form
                onSubmit={submit}
                className="flex flex-wrap items-end gap-3 rounded-md border border-line bg-panel p-4"
            >
                <Field label="Record of the part">
                    <input
                        value={form.part}
                        onChange={(event) => setForm({ ...form, part: event.target.value })}
                        placeholder="part_…"
                        className={`${inputClass} w-48`}
                        required
                    />
                </Field>
                <Field label="Wanted">
                    <select
                        value={form.kind}
                        onChange={(event) => setForm({ ...form, kind: event.target.value })}
                        className={inputClass}
                    >
                        {kinds.map((k) => (
                            <option key={k} value={k}>
                                {artifactName(k)}
                            </option>
                        ))}
                    </select>
                </Field>
                <button type="submit" className={buttonClass}>
                    Ask
                </button>
            </form>

            {!answer ? (
                <Empty>The record number is at the end of a part's sources page.</Empty>
            ) : (
                <Card
                    title={
                        <>
                            {artifactName(kind ?? '')} of{' '}
                            <Link href={`/parts/${part}`} className={linkClass}>
                                {label ?? part}
                            </Link>
                        </>
                    }
                    actions={
                        pending && (
                            <button
                                type="button"
                                className={secondaryButtonClass}
                                onClick={() => router.post('/jobs', {}, { preserveScroll: true })}
                            >
                                Do the waiting work now
                            </button>
                        )
                    }
                >
                    <AnswerView answer={answer} />
                    {pending && (
                        <p role="status" className="mt-2 text-sm text-ink-3">
                            This page looks again every {POLL_MS / 1000} seconds.
                        </p>
                    )}
                    {artifact && (
                        <p className="mt-2 text-sm text-ink-2">
                            {modelSource(artifact.origin)}, {formatBytes(artifact.size)}
                        </p>
                    )}
                </Card>
            )}
        </AppLayout>
    );
}
