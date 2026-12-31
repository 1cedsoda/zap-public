import { Form, Link, router, usePage } from '@inertiajs/react';
import { useEffect, useRef, useState } from 'react';

import { ErrorNote, Icon, buttonClass, fileClass, linkClass, secondaryButtonClass } from '@/components/ui';
import { requestJson } from '@/lib/http';
import { MODELS } from '@/lib/names';
import type { Explanation, ModelKind, ModelProgress } from '@/types/views';

type State =
    | { state: 'idle' }
    | { state: 'working'; step: string }
    | { state: 'loading' }
    | { state: 'paused' }
    | { state: 'failed'; message: string }
    | { state: 'impossible'; explanation: Explanation };

/** Another process may hold the job of a step. The page looks again after a pause, so often before it stops. */
const PATIENCE = 30;
const PAUSE = 1000;

const NAMES: Record<ModelKind, string> = { symbol: 'symbol', footprint: 'footprint', body: '3D model' };

export default function MissingModel({
    part,
    kind,
    explanation,
}: {
    part: string;
    kind: ModelKind;
    explanation: Explanation | null;
}) {
    const [state, setState] = useState<State>(explanation ? { state: 'impossible', explanation } : { state: 'idle' });
    const [finished, setFinished] = useState<string[]>([]);
    const alive = useRef(true);
    useEffect(() => {
        alive.current = true;
        return () => {
            alive.current = false;
        };
    }, []);

    const make = async () => {
        setState({ state: 'working', step: 'Looking through the libraries' });
        try {
            for (let work = false, idle = 0; idle < PATIENCE; work = true) {
                const progress = await requestJson<ModelProgress>(`/parts/${part}/models`, { kind, work });
                if (!alive.current) return;
                if (work && progress.finished.length === 0) {
                    idle++;
                    await new Promise((resolve) => setTimeout(resolve, PAUSE));
                }
                setFinished((before) => [...before, ...progress.finished]);
                if (progress.state === 'impossible') {
                    setState(progress);
                    // The pins were read just now, so the page does not show them yet.
                    if (progress.explanation.pins_to_confirm) router.reload({ only: ['part', 'models'] });
                    return;
                }
                if (progress.state === 'ready') {
                    setState({ state: 'loading' });
                    router.reload({
                        only: ['part', 'models'],
                        // Still here after the reload: the model exists, but the page may not show it.
                        onSuccess: () =>
                            alive.current &&
                            setState({
                                state: 'failed',
                                message: 'The model was made, but its licence does not allow showing it here.',
                            }),
                        onError: () =>
                            alive.current &&
                            setState({ state: 'failed', message: 'The model was made. Reload the page to see it.' }),
                    });
                    return;
                }
                setState({ state: 'working', step: progress.step });
            }
            setState({ state: 'paused' });
        } catch (error) {
            if (alive.current)
                setState({ state: 'failed', message: error instanceof Error ? error.message : 'The request failed.' });
        }
    };

    const busy = state.state === 'working' || state.state === 'loading';
    return (
        <section aria-label={MODELS[kind]} className="flex min-w-0 flex-col rounded-md border border-line bg-panel">
            <h2 className="px-3 py-2 text-sm font-semibold">{MODELS[kind]}</h2>
            <div className="flex min-h-72 flex-1 flex-col justify-center gap-3 border-t border-line px-4 py-5 text-sm">
                {state.state === 'impossible' ? (
                    <Impossible part={part} kind={kind} explanation={state.explanation} onRetry={make} />
                ) : (
                    <>
                        {!busy && <p className="font-medium">There is no {NAMES[kind]} for this part yet.</p>}
                        {state.state === 'idle' && (
                            <p className="text-ink-2">
                                It may be found in a library, or made from the package and the datasheet.
                            </p>
                        )}
                        {state.state === 'paused' && (
                            <p className="text-ink-2">
                                Another process is still working on this step. Nothing is lost if you go on later.
                            </p>
                        )}
                        {state.state === 'failed' && <ErrorNote>{state.message}</ErrorNote>}
                        <div aria-live="polite">
                            <Steps finished={finished} />
                            {busy && (
                                <p className="flex items-center gap-2 font-medium">
                                    <span className="size-3.5 animate-spin rounded-full border-2 border-line-strong border-t-transparent" />
                                    {state.state === 'working' ? `${state.step}…` : 'Loading the drawing…'}
                                </p>
                            )}
                        </div>
                        {!busy && (
                            <button type="button" onClick={make} className={`${buttonClass} self-start`}>
                                {state.state === 'idle'
                                    ? `Make the ${NAMES[kind]}`
                                    : state.state === 'paused'
                                      ? 'Go on'
                                      : 'Try again'}
                            </button>
                        )}
                    </>
                )}
            </div>
        </section>
    );
}

function Steps({ finished }: { finished: string[] }) {
    if (finished.length === 0) return null;
    return (
        <ul className="mb-2 flex flex-col gap-1 text-ink-2">
            {finished.map((step, i) => (
                <li key={i} className="flex items-center gap-2">
                    <Icon name="check" className="size-3.5 text-good" />
                    {step}
                </li>
            ))}
        </ul>
    );
}

function Impossible({
    part,
    kind,
    explanation,
    onRetry,
}: {
    part: string;
    kind: ModelKind;
    explanation: Explanation;
    onRetry: () => void;
}) {
    return (
        <>
            <p className="font-medium">No {NAMES[kind]} could be made.</p>
            <p className="text-ink-2">{explanation.summary}</p>
            {explanation.pins_to_confirm && (
                <a href="#pins" className={`${buttonClass} self-start`}>
                    Check the pins
                </a>
            )}
            {explanation.tried.length > 0 && (
                <details className="text-ink-2">
                    <summary>What was tried</summary>
                    <ul className="mt-1 list-disc space-y-0.5 pl-5 break-words">
                        {explanation.tried.map((reason, i) => (
                            <li key={i}>{reason}</li>
                        ))}
                    </ul>
                </details>
            )}
            {explanation.datasheet_helps && (
                <details>
                    <summary className="font-medium text-accent">Upload a datasheet</summary>
                    <div className="mt-2">
                        <DatasheetUpload part={part} />
                    </div>
                </details>
            )}
            {!explanation.pins_to_confirm && (
                <button type="button" onClick={onRetry} className={`${secondaryButtonClass} self-start`}>
                    Try again
                </button>
            )}
        </>
    );
}

export function DatasheetUpload({ part }: { part: string }) {
    const [chosen, setChosen] = useState(false);
    const { user } = usePage<{ user: string | null }>().props;
    if (!user) {
        return (
            <p className="text-ink-2">
                If you have a datasheet, the pins and the package can be read from it.{' '}
                <Link href="/login" className={linkClass}>
                    Sign in to upload it
                </Link>
                ; it stays visible to you alone.
            </p>
        );
    }
    return (
        <Form
            action={`/parts/${part}/datasheets`}
            method="post"
            options={{ preserveScroll: true }}
            resetOnSuccess
            className="flex flex-col gap-2"
        >
            {({ errors, processing }) => (
                <>
                    <label className="flex flex-col gap-1 font-medium text-ink-2">
                        PDF, up to 15 MB
                        <input
                            type="file"
                            name="datasheet"
                            accept="application/pdf,.pdf"
                            onChange={(event) =>
                                setChosen(event.target.files !== null && event.target.files.length > 0)
                            }
                            className={fileClass}
                        />
                    </label>
                    {errors.datasheet && <p className="text-bad">{errors.datasheet}</p>}
                    <p className="text-ink-3">
                        The pins and the package are read from it. The file and what is made from it are visible to you
                        alone.
                    </p>
                    {chosen && (
                        <button type="submit" disabled={processing} className={`${secondaryButtonClass} self-start`}>
                            {processing ? 'Reading it…' : 'Upload and read'}
                        </button>
                    )}
                </>
            )}
        </Form>
    );
}
