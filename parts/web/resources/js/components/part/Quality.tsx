import { Icon } from '@/components/ui';
import type { IconName } from '@/components/ui';
import { checkDetail, checkName, marks } from '@/lib/names';
import type { CardItem, CardStatus } from '@/types/views';

const STATUS: Record<CardStatus, { label: string; icon: IconName; tone: string }> = {
    failed: { label: 'Failed', icon: 'cross', tone: 'text-bad' },
    assumed: { label: 'Assumed', icon: 'alert', tone: 'text-warn' },
    not_checked: { label: 'Not checked', icon: 'dash', tone: 'text-ink-3' },
    passed: { label: 'Passed', icon: 'check', tone: 'text-good' },
};
/** What needs a look comes first. */
const ORDER: CardStatus[] = ['failed', 'assumed', 'not_checked', 'passed'];

type Props = { items: CardItem[]; hasBody: boolean; active: string | null; onSelect: (item: CardItem | null) => void };

export default function Quality({ items, hasBody, active, onSelect }: Props) {
    const groups = ORDER.map((status) => ({ status, items: items.filter((item) => item.status === status) })).filter(
        (group) => group.items.length > 0,
    );
    return (
        <div className="overflow-hidden rounded-md border border-line bg-panel text-sm">
            {groups.map(({ status, items: of }) => (
                <details
                    key={status}
                    open={status !== 'passed' || groups.length === 1}
                    className="border-b border-line last:border-b-0"
                >
                    <summary className="bg-sunken px-3 py-2 font-medium">
                        <span className={`ml-1 inline-flex items-center gap-1.5 ${STATUS[status].tone}`}>
                            {of.length} {STATUS[status].label.toLowerCase()}
                        </span>
                    </summary>
                    <ul className="divide-y divide-line border-t border-line">
                        {of.map((item) => (
                            <Finding
                                key={item.id}
                                item={item}
                                hasBody={hasBody}
                                active={item.id === active}
                                onSelect={onSelect}
                            />
                        ))}
                    </ul>
                </details>
            ))}
        </div>
    );
}

type FindingProps = { item: CardItem; hasBody: boolean; active: boolean; onSelect: Props['onSelect'] };

function Finding({ item, hasBody, active, onSelect }: FindingProps) {
    const { icon, tone, label } = STATUS[item.status];
    const elements = marks(item);
    // The count of values is in the sentence already.
    const numbers = item.status === 'passed' || item.id.startsWith('inputs') ? [] : item.numbers;
    const body = (
        <>
            <Icon name={icon} className={`mt-0.5 size-4 ${tone}`} />
            <span className="min-w-0 flex-1">
                <span className="font-medium">
                    <span className="sr-only">{label}: </span>
                    {checkName(item)}
                </span>
                {item.detail && <span className="block break-words text-ink-2">{checkDetail(item, hasBody)}</span>}
                {numbers.length > 0 && (
                    <span className="mt-1 block text-ink-2 tabular-nums">
                        {numbers.map((number) => (
                            <span key={number.name} className="block">
                                {number.name}: {round(number.value)} {number.unit}
                                {number.expected !== null && `, expected ${round(number.expected)} ${number.unit}`}
                            </span>
                        ))}
                    </span>
                )}
                {item.against && item.status !== 'not_checked' && (
                    <span className="block text-xs break-words text-ink-3">Compared with {item.against}</span>
                )}
                {elements.length > 0 && (
                    <span className="mt-0.5 block text-xs font-medium text-accent">
                        {active
                            ? 'Marked in the drawings'
                            : `Mark ${elements.length === 1 ? 'it' : `these ${elements.length}`} in the drawings`}
                    </span>
                )}
            </span>
        </>
    );
    return (
        <li>
            {elements.length > 0 ? (
                <button
                    type="button"
                    aria-pressed={active}
                    onClick={() => onSelect(active ? null : item)}
                    className="flex w-full gap-2.5 px-3 py-2 text-left hover:bg-sunken aria-pressed:bg-accent-soft"
                >
                    {body}
                </button>
            ) : (
                <div className="flex gap-2.5 px-3 py-2">{body}</div>
            )}
        </li>
    );
}

function round(value: number): string {
    return String(Number(value.toFixed(3)));
}
