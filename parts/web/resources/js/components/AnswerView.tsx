import { Link } from '@inertiajs/react';

import { artifactUrl } from '@/lib/format';
import type { Answer } from '@/types/engine';
import { Badge, linkClass } from './ui';
import type { Tone } from './ui';

const ANSWERS: Record<Answer['answer'], [Tone, string]> = {
    ready: ['good', 'Ready'],
    pending: ['accent', 'In work'],
    impossible: ['bad', 'Not possible'],
    degraded: ['warn', 'Made with losses'],
};

/** An answer of the engine with everything it says, for the page that asks for one model. */
export default function AnswerView({ answer }: { answer: Answer }) {
    const [tone, label] = ANSWERS[answer.answer];
    const notes =
        answer.answer === 'impossible'
            ? answer.reasons.map((reason) => (reason.route ? `${reason.route}: ${reason.detail}` : reason.detail))
            : answer.answer === 'degraded'
              ? answer.losses
              : [];
    return (
        <div className="flex flex-col gap-2 text-sm">
            <div className="flex flex-wrap items-center gap-3">
                <Badge tone={tone}>{label}</Badge>
                {'artifact' in answer && (
                    <Link href={artifactUrl(answer.artifact)} className={linkClass}>
                        Open the result
                    </Link>
                )}
            </div>
            {notes.length > 0 && (
                <ul className="list-disc pl-5 break-words text-ink-2">
                    {notes.map((note, i) => (
                        <li key={i}>{note}</li>
                    ))}
                </ul>
            )}
            {'route' in answer && (
                <p className="text-xs text-ink-3">
                    Route {answer.route}
                    {answer.answer === 'pending' && `, job ${answer.job}`}
                </p>
            )}
        </div>
    );
}
