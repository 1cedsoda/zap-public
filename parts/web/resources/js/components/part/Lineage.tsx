import { router } from '@inertiajs/react';

import LineageGraph from '@/components/LineageGraph';
import { Empty, inputClass } from '@/components/ui';
import { hex, shortHash } from '@/lib/format';
import { artifactName, modelSource } from '@/lib/names';
import type { ArtifactView, LineageView } from '@/types/engine';

type Props = { artifacts: ArtifactView[]; lineage: LineageView | null; root: string | null };

export default function Lineage({ artifacts, lineage, root }: Props) {
    if (artifacts.length === 0) return <Empty>Nothing has been made or imported for this part yet.</Empty>;
    const pick = (hash: string) => router.reload({ only: ['lineage', 'lineageRoot'], data: { lineage: hex(hash) } });
    return (
        <div className="flex flex-col gap-3 rounded-md border border-line bg-panel p-4">
            <label className="flex flex-wrap items-center gap-2 text-sm font-medium text-ink-2">
                History of
                <select
                    value={root ?? ''}
                    onChange={(event) => pick(event.target.value)}
                    className={`${inputClass} max-w-full min-w-0`}
                >
                    {artifacts.map((artifact) => (
                        <option key={artifact.hash} value={artifact.hash}>
                            {artifactName(artifact.kind)}, {modelSource(artifact.origin)} (
                            {shortHash(artifact.hash).slice(0, 6)})
                        </option>
                    ))}
                </select>
            </label>
            {lineage && <LineageGraph view={lineage} highlight={root} />}
        </div>
    );
}
