import { packageState } from '@/lib/names';
import type { PackageView } from '@/types/engine';

/** What is known of the package when no source settles it, in words: an assumption must not look like a fact. */
export default function PackageNote({ view }: { view: PackageView | null }) {
    const { title, note } = packageState(view);
    if (!note) return null;
    return (
        <p className="max-w-3xl rounded-md bg-warn-soft px-3 py-2 text-sm">
            <span className="font-medium">{title}</span> {note}
        </p>
    );
}
